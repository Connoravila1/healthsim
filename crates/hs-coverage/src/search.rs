//! Annual product search by risk bearers.
//!
//! Each bearer retires products that lose money for years or never attract members, then looks for one new
//! design. Candidates come from an evolutionary search over the contract's building blocks: the pool starts
//! from the products on the market and the standard templates, and each generation mutates (cost sharing,
//! network, payment mode, pricing rule, trigger, bundled benefits) and recombines (cost sharing from one
//! parent, network and payment from another). Fitness is expected profit over a horizon on a fixed sample of
//! households, each of which takes the product with a probability that depends on how it compares with what
//! the household can already buy; premiums respond to the rating rule, so a community-rated product that
//! attracts the sick loses money. Designs that are illegal under the policy (`capability_legal`) are dropped
//! and launching costs money (plus the licence). Insurers with an outside decider are asked to design instead
//! (`DesignProduct`).

use crate::Coverage;
use crate::choice::{Occasion, Unit};
use crate::product::{Owner, Product, ProductKind, Segment, classify, pays_bills, spec_allowed, standard_templates};
use crate::util::{logistic, money, salt, u01};
use hs_core::contract::{CostSharing, Duration, Network, PaymentMode, Portability, Pricing, ProductSpec, Trigger};
use hs_core::ctx::Ctx;
use hs_core::decide::{Action, ActorRef, DecisionPoint, DecisionRequest, FirmView, ProductAction, ProductSummary};
use hs_core::ids::{EnterpriseId, FirmId, ProductId};
use hs_core::metrics::MarketEvent;
use hs_core::people::People;
use hs_core::rng::{StreamKind, sample};
use hs_core::scenario::ActorKind;
use hs_core::units::{Money, Month};
use hs_market_api::Enterprises;
use smallvec::SmallVec;

/// A household sampled for fitness evaluation.
pub(super) struct Sampled {
    pub(super) unit: Unit,
    pub(super) available_credit: f64,
    cheapest_premium: f64,
    incumbent_carriers: usize,
    /// Certainty-equivalent cost of the best alternative on the market today (dollars).
    reference: f64,
    pub(super) weight: f64,
}

impl Coverage {
    /// Run product search for every active bearer.
    pub(crate) fn search_all(&mut self, ctx: &mut Ctx, people: &mut People, ents: &mut Enterprises) {
        let now = ctx.month;
        let ids: Vec<EnterpriseId> = self.bearers.keys().copied().filter(|b| ents.get(*b).is_active()).collect();
        if ids.is_empty() {
            return;
        }
        for b in ids.iter() {
            self.retire_losers(ctx, people, ents, *b);
        }
        let sample = self.search_sample(ctx, people);
        if sample.is_empty() {
            return;
        }
        for b in ids {
            if !ents.get(b).is_active() {
                continue;
            }
            if let Some(last) = self.bearers[&b].last_search
                && last == now.year().0
            {
                continue;
            }
            if let Some(bear) = self.bearers.get_mut(&b) {
                bear.last_search = Some(now.year().0);
            }
            if self.live_products(b).count() as f64 >= self.p.search_max_products_per_bearer {
                continue;
            }
            if let Some(d) = ctx.deciders.external(ActorKind::Insurer).cloned() {
                if self.search_external(ctx, people, ents, b, d.as_ref()) {
                    continue;
                }
            }
            self.search_one(ctx, people, ents, b, &sample);
        }
    }

    /// Retire a bearer's products that have lost money for too long or have too few members.
    pub(crate) fn retire_losers(&mut self, ctx: &mut Ctx, people: &mut People, ents: &Enterprises, b: EnterpriseId) {
        let now = ctx.month;
        let live: Vec<ProductId> = self.live_products(b).map(|p| p.id).collect();
        if live.len() <= 1 {
            return;
        }
        let _ = ents;
        let has_group_members = live.iter().any(|q| self.products[q.idx()].segment == Segment::Group && self.products[q.idx()].members > 0);
        for pid in live {
            let (loss, small) = {
                let p = &self.products[pid.idx()];
                (p.exp.loss_years as f64 >= self.p.search_retire_loss_years, p.exp.small_years >= 2)
            };
            // An insurer on the exchange must keep a silver plan on sale: the benchmark that fixes the tax credit
            // is the silver premium, so dropping it ends the subsidy for the whole market. Under an individual mandate with
            // subsidies the silver plan is the standard basic plan every insurer must sell.
            let plan = &self.products[pid.idx()];
            let required_metal = if self.aca_on() {
                [self.p.aca_silver_av, 0.80].into_iter().any(|av| self.is_exchange_tier(plan, av)
                    && (0..plan.sold_in.len()).any(|r| plan.sold_in_region(r) && !self.live_products(b)
                        .any(|q| q.id != pid && q.sold_in_region(r) && self.is_exchange_tier(q, av))))
            } else {
                matches!(self.pol.coverage, hs_core::policy::PublicCoverage::MandateSubsidy) && self.is_exchange_silver(plan)
                    && self.live_products(b).filter(|q| self.is_exchange_silver(q)).count() <= 1
            };
            // Guaranteed renewability (PHSA section 2703): an insurer with group members cannot drop the last group product it
            // sells in a region; leaving the group market takes 180 days' notice and a five-year bar on re-entry.
            let required_group = {
                let p = &self.products[pid.idx()];
                p.segment == Segment::Group
                    && has_group_members
                    && (0..p.sold_in.len()).any(|r| {
                        p.sold_in_region(r) && !self.live_products(b).any(|q| q.id != pid && q.segment == Segment::Group && q.sold_in_region(r) && !matches!(q.kind, ProductKind::Capitated | ProductKind::RetireeSupplement))
                    })
            };
            if (loss || small) && !required_metal && !required_group {
                let why = if loss { "retired after repeated losses" } else { "retired for lack of members" };
                self.retire_product(ctx, people, pid, now, why);
            }
        }
    }

    /// A deterministic sample of decision units with their reference cost.
    pub(super) fn search_sample(&self, ctx: &Ctx, people: &People) -> Vec<Sampled> {
        let now = ctx.month;
        // Workers, including those with employer offers, can buy individual coverage.
        // A dependent already represented by a policyholder is not another buyer.
        let pool: Vec<_> = people.alive_ids().filter(|id| {
            (18..65).contains(&people.age_years(*id, now))
                && !matches!(self.pc.source[id.idx()], crate::state::Source::Dependent(head) if people.is_alive(head) && self.pc.prem[head.idx()].product.is_some())
                && !self.holds_public_primary(people, *id, now)
        }).collect();
        if pool.is_empty() {
            return Vec::new();
        }
        let n = (self.p.search_sample_people as usize).clamp(1, pool.len());
        let step = pool.len() as f64 / n as f64;
        let weight = step;
        let mut out = Vec::with_capacity(n);
        for k in 0..n {
            let id = pool[((k as f64 + 0.5) * step) as usize % pool.len()];
            let unit = self.unit_of(people, id, now);
            let (opts, available_credit) = self.options_and_credit(ctx, people, &unit, Occasion::Open);
            let cheapest_premium = opts.iter().filter(|o| o.product.is_some()).map(|o| self.after_tax_premium(o, &unit)).fold(f64::INFINITY, f64::min);
            let incumbent_carriers = opts.iter().filter_map(|o| {
                let p = &self.products[o.product?.idx()];
                (p.segment == Segment::Individual).then(|| p.risk_bearer()).flatten()
            }).collect::<std::collections::BTreeSet<_>>().len();
            let mut costs: Vec<f64> = opts.iter().filter(|o| o.product.is_some()).map(|o| o.cost).collect();
            costs.sort_by(|a, b| a.total_cmp(b));
            let unins = opts.iter().find(|o| o.product.is_none()).map_or(f64::INFINITY, |o| o.cost);
            let reference = if costs.is_empty() { unins } else { costs.iter().take(3).sum::<f64>() / costs.len().min(3) as f64 };
            out.push(Sampled { unit, available_credit, cheapest_premium, incumbent_carriers, reference: reference.min(unins + 2000.0), weight });
        }
        out
    }

    // ------------------------------------------------------------------ candidate generation

    fn mutate(&self, ctx: &Ctx, spec: &ProductSpec, key: u64, salt_k: u32) -> ProductSpec {
        let mut rng = ctx.rng(StreamKind::Market, key, salt::SEARCH + salt_k);
        let mut s = spec.clone();
        let sd = self.p.search_mutation_sd;
        let scale = |rng: &mut hs_core::rng::StreamRng, x: f64| x * sample::lognormal(rng, 0.0, sd);
        let n_changes = 1 + (sample::uniform(&mut rng) * 3.0) as u32;
        for _ in 0..n_changes {
            match (sample::uniform(&mut rng) * 11.0) as u32 {
                0 => s.cost_sharing.deductible = money(scale(&mut rng, s.cost_sharing.deductible.dollars().max(250.0))),
                1 => s.cost_sharing.coinsurance = (s.cost_sharing.coinsurance as f64 + sample::normal(&mut rng, 0.0, 0.1)).clamp(0.0, 0.6) as f32,
                2 => s.cost_sharing.oop_max = money(scale(&mut rng, s.cost_sharing.oop_max.dollars().max(1000.0)).clamp(1000.0, 20_000.0)),
                3 => s.cost_sharing.copay_primary = money((s.cost_sharing.copay_primary.dollars() + sample::normal(&mut rng, 0.0, 15.0)).clamp(0.0, 80.0)),
                4 => {
                    s.scope.network = match s.scope.network {
                        Network::Broad => Network::Narrow,
                        Network::Narrow => Network::Broad,
                        Network::Open => Network::Broad,
                        ref n => n.clone(),
                    }
                }
                5 => {
                    s.payment = match s.payment {
                        PaymentMode::FeeForService => PaymentMode::ReferencePrice { fraction: (1.3 + sample::uniform(&mut rng) * 0.6) as f32 },
                        PaymentMode::ReferencePrice { .. } => PaymentMode::Capitation { per_member_month: money(400.0 + 80.0 * sample::uniform(&mut rng)) },
                        _ => PaymentMode::FeeForService,
                    }
                }
                6 => {
                    s.pricing = match (s.pricing, sample::uniform(&mut rng) < 0.5) {
                        (Pricing::AgeBanded { .. }, true) => Pricing::RiskRated,
                        (Pricing::AgeBanded { .. }, false) => Pricing::CommunityRated,
                        (Pricing::RiskRated, _) => Pricing::AgeBanded { max_ratio: 3.0 },
                        (Pricing::CommunityRated, true) => Pricing::AgeBanded { max_ratio: 3.0 },
                        (Pricing::CommunityRated, false) => Pricing::FrontLoaded { years: 5 },
                        (Pricing::FrontLoaded { .. }, _) => Pricing::AgeBanded { max_ratio: 3.0 },
                    }
                }
                7 => s.warranty_days = if s.warranty_days == 0 { 90 } else { 0 },
                8 => s.duration = if matches!(s.duration, Duration::Annual) { Duration::GuaranteedRenewable } else { Duration::Annual },
                9 => {
                    // A health-status contract (Cochrane): pays a lump sum when the person is reclassified.
                    if matches!(s.trigger, Trigger::MedicalBill) && sample::uniform(&mut rng) < 0.12 {
                        s.trigger = Trigger::RiskReclassification { min_class: 6 + (sample::uniform(&mut rng) * 3.0) as u8 };
                        s.payment = PaymentMode::CashIndemnity { amount: money(100_000.0 + 200_000.0 * sample::uniform(&mut rng)) };
                        s.duration = Duration::Lifetime;
                        s.pricing = Pricing::FrontLoaded { years: 10 };
                        s.portability = Portability::TransferRights;
                    } else if !matches!(s.trigger, Trigger::MedicalBill) {
                        s.trigger = Trigger::MedicalBill;
                        s.payment = PaymentMode::FeeForService;
                    }
                }
                _ => {
                    // A life-maintenance bundle (Hanson): function-restoring care plus a death benefit held by a counterparty.
                    if matches!(s.trigger, Trigger::MedicalBill) && s.bundled.is_empty() && sample::uniform(&mut rng) < 0.12 {
                        let mut death = s.clone();
                        death.name = format!("{} death benefit", s.name);
                        death.trigger = Trigger::Death;
                        death.payment = PaymentMode::CashIndemnity { amount: money(self.p.lmo_death_benefit) };
                        death.bundled.clear();
                        s.trigger = Trigger::FunctionMeasure { threshold: 0.2 };
                        s.bundled.push(death);
                        s.duration = Duration::Lifetime;
                    }
                }
            }
        }
        s.name = format!("{} v{}", s.name.split(" v").next().unwrap_or(&s.name), ctx.year().0);
        s
    }

    fn recombine(&self, a: &ProductSpec, b: &ProductSpec) -> ProductSpec {
        let mut s = a.clone();
        s.scope.network = b.scope.network.clone();
        s.payment = b.payment.clone();
        s.pricing = b.pricing;
        s.name = format!("{} x {}", a.name.split(" v").next().unwrap_or(&a.name), b.name.split(' ').next_back().unwrap_or(""));
        s.cost_sharing = CostSharing { ..a.cost_sharing.clone() };
        s
    }

    // ------------------------------------------------------------------ fitness

    /// Expected annual profit (dollars, scaled to the market) of selling `spec` as an individual product.
    fn fitness(&self, spec: &ProductSpec, owner: EnterpriseId, sample: &[&Sampled], people: &People, now: Month) -> f64 {
        if spec_allowed(&self.pol, spec, &self.p).is_err() {
            return f64::NEG_INFINITY;
        }
        let mut prod = Product::new(ProductId(u32::MAX - 1), spec.clone(), Owner::Bearer(owner), Segment::Individual, now, self.n_regions, &self.p, &self.grid);
        prod.commission = self.p.rating_commission_base;
        prod.manual = self.initial_manual(&prod);
        let kind = prod.kind;
        if !(pays_bills(kind) || matches!(kind, ProductKind::HealthStatus)) {
            return f64::NEG_INFINITY;
        }
        let mut scratch = Vec::with_capacity(32);
        let mut profit = 0.0;
        for s in sample {
            let u = &s.unit;
            let Some(prem) = self.unit_premiums(&prod, None, u, people, now) else { continue };
            let gross: f64 = prem.iter().sum();
            let (cost, claims) = if kind == ProductKind::HealthStatus {
                // Valued as an add-on: willingness equals the expected payout plus a risk premium.
                let exp: f64 = u.lives.iter().enumerate().map(|(k, l)| self.expected_claims(&prod, &u.ratings[k], people, *l, now)).sum();
                let amount = self.payout_amount(&prod).max(1.0);
                let k = (0.5 * u.lambda * amount).clamp(0.0, 0.5);
                (self.p.choice_premium_weight * 0.5 * gross - exp / (1.0 + self.p.status_load) * (1.0 + k), exp)
            } else {
                let terms = self.unit_terms(&prod, u);
                let rc = self.risk_cost(u, Some((&prod, terms, prod.spec.cost_sharing.copay_primary.dollars())), None, &mut scratch);
                let exp: f64 = u.lives.iter().enumerate().map(|(k, l)| self.expected_claims_with(&prod, &u.ratings[k], people, *l, now, &mut scratch)).sum();
                let household_premium = gross - self.exchange_credit(&prod, gross, s.available_credit);
                let price_difference = (household_premium - s.cheapest_premium).max(0.0);
                (household_premium + (self.p.choice_premium_weight - 1.0) * price_difference + rc, exp)
            };
            let diff = if kind == ProductKind::HealthStatus { -cost } else { s.reference - cost };
            let take = logistic(diff / self.p.choice_logit_scale);
            let margin = gross * (1.0 - self.loads(&prod) + self.p.rating_target_margin) - claims;
            profit += take * margin * s.weight / (1 + s.incumbent_carriers) as f64;
        }
        profit
    }

    /// Search for one product for a bearer and launch it if worthwhile.
    fn search_one(&mut self, ctx: &mut Ctx, people: &mut People, ents: &mut Enterprises, b: EnterpriseId, sample: &[Sampled]) {
        let now = ctx.month;
        let capital = ents.get(b).capital + self.pending_capital.get(&b).copied().unwrap_or(Money::ZERO);
        let regions = &ents.get(b).regions;
        let local_sample: Vec<_> = sample.iter().filter(|s| regions.is_empty() || regions.iter().any(|r| r.idx() == s.unit.region)).collect();
        if local_sample.is_empty() {
            return;
        }
        // Parents: the bearer's own live specs, a few from competitors, and the standard templates.
        let mut parents: Vec<ProductSpec> = self.live_products(b).filter(|p| p.segment == Segment::Individual).map(|p| p.spec.clone()).collect();
        let others: Vec<ProductSpec> = self.products.iter().filter(|p| p.active && p.segment == Segment::Individual && p.owner != Owner::Bearer(b) && pays_bills(p.kind) && p.program().is_none() && !matches!(p.owner, Owner::Pool(_))).map(|p| p.spec.clone()).collect();
        let mut rng = ctx.rng(StreamKind::Market, b.raw(), salt::SEARCH_SAMPLE);
        for _ in 0..3.min(others.len()) {
            parents.push(others[(sample::uniform(&mut rng) * others.len() as f64) as usize % others.len()].clone());
        }
        parents.extend(standard_templates(&ents.get(b).model.name).into_iter().take(6));
        if parents.is_empty() {
            return;
        }
        let n = self.p.search_candidates as usize;
        let mut pop: Vec<(ProductSpec, f64)> = Vec::new();
        for s in parents.iter().take(n) {
            let f = self.fitness(s, b, &local_sample, people, now);
            pop.push((s.clone(), f));
        }
        for g in 0..self.p.search_generations as u32 {
            let mut kids: Vec<(ProductSpec, f64)> = Vec::new();
            for k in 0..n {
                let key = b.raw() ^ ((g as u64) << 24) ^ ((k as u64) << 40);
                let pa = &pop[(u01(&ctx.seeds, StreamKind::Market, key, now.0, salt::SEARCH) * pop.len() as f64) as usize % pop.len()].0;
                let child = if u01(&ctx.seeds, StreamKind::Market, key, now.0, salt::SEARCH + 1) < 0.35 {
                    let pb = &pop[(u01(&ctx.seeds, StreamKind::Market, key, now.0, salt::SEARCH + 2) * pop.len() as f64) as usize % pop.len()].0;
                    self.recombine(pa, pb)
                } else {
                    self.mutate(ctx, pa, key, 10 + k as u32)
                };
                let f = self.fitness(&child, b, &local_sample, people, now);
                kids.push((child, f));
            }
            pop.extend(kids);
            pop.sort_by(|a, b| b.1.total_cmp(&a.1));
            if g + 1 < self.p.search_generations as u32 {
                pop.truncate(n.max(4));
            }
        }
        // An existing bestseller can seed a design. Its own profit is already
        // earned, so it cannot be counted as the return from launching a new plan.
        let mut best = None;
        let mut best_gain = f64::NEG_INFINITY;
        for (spec, fit) in pop {
            if !fit.is_finite() || self.live_products(b).any(|p| p.segment == Segment::Individual && p.spec.same_terms(&spec)) {
                continue;
            }
            let cost = self.launch_cost(&spec);
            let profit = fit * self.p.search_profit_horizon_years;
            let gain = profit - cost.dollars();
            if profit > self.p.search_hurdle_multiple * cost.dollars() && capital > cost.mul_f64(2.0) && gain > best_gain {
                best = Some((spec, cost));
                best_gain = gain;
            }
        }
        if let Some((spec, cost)) = best {
            self.launch(ctx, ents, b, spec, cost, now);
        }
    }

    /// Launch a design for a bearer (individual, and group where it pays medical bills).
    pub(crate) fn launch(&mut self, ctx: &mut Ctx, ents: &mut Enterprises, b: EnterpriseId, spec: ProductSpec, cost: Money, now: Month) -> Option<ProductId> {
        if spec_allowed(&self.pol, &spec, &self.p).is_err() {
            return None;
        }
        let kind = classify(&spec, &self.p);
        let regions = ents.get(b).regions.clone();
        self.credit_ent(b, -cost);
        self.ledger.external_out += cost;
        let pid = self.add_product(spec.clone(), Owner::Bearer(b), Segment::Individual, now);
        self.limit_regions(pid, &regions);
        if let Some(bear) = self.bearers.get_mut(&b) {
            bear.products.push(pid);
        }
        if matches!(spec.trigger, Trigger::MedicalBill) && pays_bills(kind) && !matches!(kind, ProductKind::Wraparound) {
            let mut g = spec.clone();
            g.name = format!("{} (group)", spec.name);
            if spec_allowed(&self.pol, &g, &self.p).is_ok() {
                let gid = self.add_product(g, Owner::Bearer(b), Segment::Group, now);
                self.limit_regions(gid, &regions);
                if let Some(bear) = self.bearers.get_mut(&b) {
                    bear.products.push(gid);
                }
            }
        }
        if kind == ProductKind::Lmo {
            let cp = self.counterparties.first().copied();
            self.products[pid.idx()].counterparty = cp;
        }
        self.stat_year.launched += 1;
        ctx.sink.market_event(MarketEvent::product_launched(now, FirmId(b.0), pid, spec));
        Some(pid)
    }

    /// Ask the insurer decider to design (`DesignProduct`); returns `true` if it answered.
    fn search_external(&mut self, ctx: &mut Ctx, people: &mut People, ents: &mut Enterprises, b: EnterpriseId, d: &dyn hs_core::decide::Decider) -> bool {
        let now = ctx.month;
        let summaries: Vec<ProductSummary> = self
            .live_products(b)
            .map(|p| ProductSummary {
                id: p.id,
                terms: p.spec.describe(),
                enrollees: p.members,
                annual_premium: money(p.manual),
                loss_ratio: p.exp.last_loss_ratio() as f32,
                profit: money(p.exp.last_premium - p.exp.last_claims - p.exp.last_admin),
            })
            .collect();
        let template = self.live_products(b).next().map(|p| p.spec.clone()).unwrap_or_else(|| ProductSpec::standard_major_medical(&ents.get(b).model.name));
        let legal_notes: Vec<String> = [Trigger::RiskReclassification { min_class: 8 }, Trigger::MedicalBill]
            .iter()
            .map(|t| {
                let mut s = template.clone();
                s.trigger = t.clone();
                match spec_allowed(&self.pol, &s, &self.p) {
                    Ok(()) => format!("{} contracts are allowed", s.describe().split('.').next().unwrap_or("")),
                    Err(r) => r,
                }
            })
            .collect();
        let req = DecisionRequest::DesignProduct {
            firm: FirmView {
                id: FirmId(b.0),
                capital: ents.get(b).capital,
                products: summaries,
                launch_cost: self.launch_cost(&template),
                competitors: self.bearers.len() as u32 - 1,
            },
            legal_notes,
            template,
        };
        let at = DecisionPoint { run_id: ctx.run_id, actor: ActorRef { kind: ActorKind::Insurer, id: b.raw() }, period: now };
        let mut rng = ctx.rng(StreamKind::Decision, b.raw(), salt::DECIDE_FIRM);
        let Action::Product(action) = d.decide(&at, &req, &mut rng).action else { return false };
        match action {
            ProductAction::Keep => {}
            ProductAction::Launch { spec, annual_premium } => {
                let cost = self.launch_cost(&spec);
                if let Some(pid) = self.launch(ctx, ents, b, spec, cost, now) {
                    if self.products[pid.idx()].kind != ProductKind::MajorMedical {
                        let _ = annual_premium;
                    } else {
                        self.products[pid.idx()].manual = annual_premium.dollars().max(1.0);
                    }
                }
            }
            ProductAction::Retire { product } => {
                if self.products.get(product.idx()).is_some_and(|p| p.risk_bearer() == Some(b)) {
                    self.retire_product(ctx, people, product, now, "retired by its insurer");
                }
            }
            ProductAction::Reprice { product, annual_premium } => {
                if let Some(p) = self.products.get_mut(product.idx()).filter(|p| p.risk_bearer() == Some(b) && p.kind == ProductKind::MajorMedical) {
                    p.manual = annual_premium.dollars().max(1.0);
                }
            }
        }
        true
    }
}

#[allow(dead_code)]
fn _s(_: SmallVec<[u8; 1]>) {}
