//! The annual step: indices, repricing, employer decisions, product search, donations and open enrollment.
//!
//! Order within the annual month (delivery has already run its own annual step): refresh the delivery snapshot and
//! price indices; close the year's books; reprice products from experience; compute the
//! premium benchmark; employer decisions; product search; donations to charity pools; public program
//! re-determination and open enrollment for everyone.

use crate::Coverage;
use hs_core::policy::PublicCoverage;
use crate::choice::Occasion;
use crate::product::{Segment, exchange_medical};
use crate::state::Source;
use hs_core::care::ServiceLine;
use hs_core::ctx::Ctx;
use hs_core::ids::{PersonId, RegionId};
use hs_core::people::People;
use hs_core::units::{Money, Month};
use hs_market_api::{DeliveryView, Enterprises, PayerKey};

impl Coverage {
    pub(crate) fn annual_impl(&mut self, ctx: &mut Ctx, people: &mut People, ents: &mut Enterprises, delivery: &dyn DeliveryView) {
        self.sync_policy(ctx);
        self.grow_tables(people);
        let m = *ctx.macro_state();
        // Indices: market prices follow the medical price inflation of the year just ended; schedules lag.
        self.price_level *= 1.0 + m.medical_price_inflation;
        self.cpi_level *= 1.0 + m.cpi_inflation;
        self.drag_level *= 1.0 - self.p.sched_update_drag;
        self.trend = 1.0 + m.medical_price_inflation + self.p.cost_age_growth * 0.0;
        self.update_squeeze(ctx);
        self.register_enterprises(ents, ctx.month);
        if self.policy_dirty { self.retire_illegal(ctx, people); }
        self.update_snapshot(delivery);
        self.close_books(ctx, ents);
        self.reprice_all(ctx, ents);
        self.expand_into_unserved(ents);
        self.file_exchange_tiers(ctx, ents);
        self.update_filed_benchmark(ctx, people);
        let first = !self.started_employers;
        self.started_employers = true;
        self.employers_annual(ctx, people, ents, first && false);
        self.search_all(ctx, people, ents);
        self.donations(ctx, people, ents);
        self.ma_annual(people, ents, ctx.month);
        // New exchange sellers also need their qualifying menu before enrollment.
        self.file_exchange_tiers(ctx, ents);
        self.update_filed_benchmark(ctx, people);
        self.open_enrollment(ctx, people, ents);
        self.stat_year = crate::Stats::default();
    }

    /// Read what delivery charges, by region and service (private market), for price indices and surprise-billing benchmarks.
    pub(crate) fn update_snapshot(&mut self, delivery: &dyn DeliveryView) {
        let s = ServiceLine::COUNT;
        let n = self.n_regions;
        self.snap.private_unit.resize(n * s, Money::ZERO);
        self.snap.util.resize(n * s, 0.0);
        let mut rel = vec![0.0f64; n];
        let mut counted = vec![0u32; n];
        for r in 0..n {
            for (k, svc) in ServiceLine::ALL.iter().enumerate() {
                let price = delivery.regional_unit_price(RegionId(r as u8), *svc, PayerKey::Cash);
                self.snap.private_unit[r * s + k] = price;
                self.snap.util[r * s + k] = delivery.utilization(RegionId(r as u8), *svc);
                if price > Money::ZERO {
                    rel[r] += price.dollars() / self.p.sched_medicare[k].max(1.0);
                    counted[r] += 1;
                }
            }
        }
        // Premium index by region: the delivery price level relative to the average region, blended with the structural draw.
        let means: Vec<f64> = (0..n).map(|r| if counted[r] > 0 { rel[r] / counted[r] as f64 } else { 0.0 }).collect();
        let avg = means.iter().filter(|v| **v > 0.0).sum::<f64>() / means.iter().filter(|v| **v > 0.0).count().max(1) as f64;
        if avg > 0.0 {
            for r in 0..n {
                if means[r] > 0.0 {
                    let observed = means[r] / avg;
                    self.snap.price_rel[r] = 0.5 * self.structural_price[r] + 0.5 * observed * self.structural_price[r];
                }
            }
        }
    }

    /// Close the year: bearer profit and premium, reset year-to-date accumulators.
    fn close_books(&mut self, ctx: &mut Ctx, ents: &Enterprises) {
        let _ = (ctx, ents);
        for b in self.bearers.values_mut() {
            b.last_premium = b.premium_ytd;
            b.last_profit = b.premium_ytd + b.risk_transfer_ytd + b.csr_received_ytd + b.invest_ytd + b.reins_recovered_ytd - b.claims_ytd - b.admin_ytd - b.reins_paid_ytd;
            b.premium_ytd = Money::ZERO;
            b.risk_transfer_ytd = Money::ZERO;
            b.csr_received_ytd = Money::ZERO;
            b.claims_ytd = Money::ZERO;
            b.caught = 0;
            b.claims_n = 0;
            b.admin_ytd = Money::ZERO;
            b.invest_ytd = Money::ZERO;
            b.reins_paid_ytd = Money::ZERO;
            b.reins_recovered_ytd = Money::ZERO;
        }
        for p in self.pools.values_mut() {
            p.paid_ytd = Money::ZERO;
            p.requests_ytd = 0;
            p.denied_ytd = 0;
            p.inflow_ytd = Money::ZERO;
        }
        for a in self.advisors.values_mut() {
            a.clients_ytd = 0;
            a.revenue_ytd = Money::ZERO;
        }
        for l in self.lenders.values_mut() {
            l.lent_ytd = Money::ZERO;
            l.losses_ytd = Money::ZERO;
        }
        for r in self.employers.iter_mut() {
            r.close_claims(self.p.rating_credibility_full_member_years, self.p.rating_max_rate_change);
            r.e.finances.health_cost_ytd = Money::ZERO;
        }
    }

    /// 45 CFR 156.200(c). An issuer offering individual exchange coverage files a
    /// silver and a gold option. Provider regions approximate exchange service areas.
    /// A region with no participating issuer receives no plan or imputed benchmark.
    pub(crate) fn file_exchange_tiers(&mut self, ctx: &mut Ctx, ents: &Enterprises) {
        if !self.aca_on() { return; }
        let issuers: Vec<_> = self.bearers.keys().copied().filter(|b| ents.get(*b).is_active()).collect();
        for b in issuers {
            let areas: Vec<_> = (0..self.n_regions).filter(|&r| {
                self.live_products(b).any(|p| p.on_exchange && p.segment == Segment::Individual && p.sold_in_region(r))
            }).collect();
            for (name, av) in [("Silver", self.p.aca_silver_av), ("Gold", 0.80)] {
                let missing: Vec<_> = areas.iter().copied().filter(|&r| {
                    !self.live_products(b).any(|p| self.is_exchange_tier(p, av) && p.sold_in_region(r))
                }).collect();
                if missing.is_empty() { continue; }
                let existing = self.live_products(b).find(|p| self.is_exchange_tier(p, av)).map(|p| p.id);
                if let Some(id) = existing {
                    for r in missing { self.products[id.idx()].sold_in[r] = true; }
                    continue;
                }
                let spec = self.metal_filing(&format!("{} {name}", ents.get(b).model.name), av);
                if crate::product::spec_allowed(&self.pol, &spec, &self.p).is_err() { continue; }
                let cost = self.launch_cost(&spec);
                self.pay_launch_cost(b, cost);
                let id = self.add_product(spec.clone(), crate::product::Owner::Bearer(b), Segment::Individual, ctx.month);
                let p = &mut self.products[id.idx()];
                p.sold_in.fill(false);
                for r in missing { p.sold_in[r] = true; }
                self.bearers.get_mut(&b).unwrap().products.push(id);
                self.stat_year.launched += 1;
                ctx.sink.market_event(hs_core::metrics::MarketEvent::product_launched(ctx.month, hs_core::ids::FirmId(b.0), id, spec));
            }
        }
    }

    /// Adjust a comprehensive contract's cost sharing on the same standard-risk
    /// spending grid used for other designs. Its premium is set by normal pricing.
    fn metal_filing(&self, name: &str, target: f64) -> hs_core::contract::ProductSpec {
        use crate::actuarial::{Terms, actuarial_value};
        let mut spec = hs_core::contract::ProductSpec::standard_major_medical(name);
        let base = spec.cost_sharing.clone();
        let terms = Terms::from_spec(&base, 1.0);
        let mut low = 0.0;
        let mut high = 1.0;
        let av = |scale| actuarial_value(&self.grid, self.p.cost_mean_annual_dollars, self.p.cost_sigma_lognormal, &terms.scaled(scale));
        while av(high) > target { high *= 2.0; }
        for _ in 0..24 {
            let mid = (low + high) * 0.5;
            if av(mid) > target { low = mid; } else { high = mid; }
        }
        spec.cost_sharing.deductible = base.deductible.mul_f64(high);
        spec.cost_sharing.coinsurance = (base.coinsurance as f64 * high).min(1.0) as f32;
        spec.cost_sharing.oop_max = base.oop_max.mul_f64(high);
        spec.cost_sharing.copay_primary = base.copay_primary.mul_f64(high);
        spec
    }

    pub(crate) fn is_exchange_tier(&self, p: &crate::product::Product, av: f64) -> bool {
        p.segment == Segment::Individual && p.on_exchange && exchange_medical(p.kind) && (p.av - av).abs() <= 0.02 + 1e-8
    }

    /// Is the product an exchange silver plan (the tier that sets the premium tax credit)?
    pub(crate) fn is_exchange_silver(&self, p: &crate::product::Product) -> bool {
        if self.aca_on() { return self.is_exchange_tier(p, self.p.aca_silver_av); }
        p.segment == Segment::Individual && p.on_exchange && exchange_medical(p.kind) && (p.av - self.p.aca_silver_av).abs() <= 0.06
    }

    /// Second-lowest-cost silver premium by region (the benchmark for tax credits), at the average age relativity.
    pub(crate) fn compute_benchmark(&mut self) {
        let n = self.n_regions;
        self.benchmark = (0..n)
            .map(|r| {
                let mut v: Vec<f64> = self
                    .products
                    .iter()
                    .filter(|p| p.active && self.is_exchange_silver(p) && p.sold_in_region(r))
                    .map(|p| p.manual * self.region_factor(r))
                    .collect();
                v.sort_by(|a, b| a.total_cmp(b));
                v.get(1).or(v.first()).copied().unwrap_or(0.0)
            })
            .collect();
    }

    /// Initialize an existing state exchange from rates filed before the replay began.
    /// Each subsequent plan year is priced using the simulated risk pool and competition.
    pub(crate) fn update_filed_benchmark(&mut self, ctx: &Ctx, people: &People) {
        self.compute_benchmark();
        if ctx.month != Month::ZERO || !self.aca_on() { return; }
        let (Some(state), Some((first, _))) = (ctx.historical_state.as_deref(), ctx.state_medicaid_years) else { return; };
        let opening = include_str!("../../../data/states/marketplace_opening_premiums.csv").lines().skip(1)
            .find_map(|line| {
                let mut fields = line.split(',');
                let postal = fields.next()?;
                let year: i32 = fields.next()?.parse().ok()?;
                if state != postal || first != year { return None; }
                Some((fields.next()?.parse::<u32>().ok()?, fields.next()?.parse::<f64>().ok()?))
            });
        let Some((age, filed)) = opening else { return; };
        let mut lives = 0;
        let mut total = 0.0;
        for id in people.alive_ids() {
            let price = self.benchmark[self.region_of(people, id)];
            if price > 0.0 {
                lives += 1;
                total += price;
            }
        }
        if total == 0.0 { return; }
        let monthly = total / f64::from(lives) * self.reference_age_factor(age) / self.age_norm / 12.0;
        let factor = filed / monthly;
        for p in &mut self.products {
            if p.active && p.segment == Segment::Individual && p.on_exchange && exchange_medical(p.kind) {
                p.manual *= factor;
            }
        }
        self.compute_benchmark();
    }

    /// Donors give a share of income to charity pools; gifts fall in recessions (outside inflow).
    fn donations(&mut self, ctx: &mut Ctx, people: &People, ents: &Enterprises) {
        let pools: Vec<_> = self.pools.iter().filter(|(id, p)| matches!(p.kind, hs_core::enterprise::PoolKind::Charity | hs_core::enterprise::PoolKind::MutualAid) && ents.get(**id).is_active()).map(|(id, _)| *id).collect();
        if pools.is_empty() {
            return;
        }
        let u = ctx.macro_state().unemployment_rate;
        let slump = (1.0 - self.p.charity_recession_sensitivity * (u - self.p.charity_normal_unemployment)).clamp(0.3, 1.2);
        let income: f64 = people.alive_ids().map(|i| people.income[i.idx()].dollars().max(0.0)).sum();
        let total = Money::from_dollars(income * self.p.charity_donation_share_income * slump);
        let each = total.mul_f64(1.0 / pools.len() as f64);
        for p in pools {
            self.credit_ent(p, each);
            self.ledger.external_in += each;
            if let Some(pool) = self.pools.get_mut(&p) {
                pool.inflow_ytd += each;
            }
        }
    }

    /// Re-determine public coverage and let everyone choose (heads of household first).
    pub(crate) fn open_enrollment(&mut self, ctx: &mut Ctx, people: &mut People, ents: &mut Enterprises) {
        let now = ctx.month;
        self.last_open = Some(now);
        let ids = people.alive_id_vec();
        self.refresh_age_mean_cost(people, &ids, now);
        // Learn the share of patient bills people end up paying from last year's collections (half-weight update;
        // cells with less than $20,000 of bills keep their value).
        for g in 0..2 {
            for b in 0..6 {
                let (owed, paid) = self.paid_acc[g][b];
                if owed >= 20_000.0 {
                    let x = (paid / owed).clamp(0.0, 1.0);
                    let o = &mut self.paid_share[g][b];
                    *o = if *o < 0.0 { x } else { 0.5 * *o + 0.5 * x };
                }
            }
        }
        self.paid_acc = [[(0.0, 0.0); 6]; 2];
        for id in ids.iter().copied() {
            self.program_step(ctx, people, id, true);
        }
        // Heads first (they decide for dependents), then everyone left without a plan of their own.
        let mut heads: Vec<PersonId> = Vec::new();
        let mut others: Vec<PersonId> = Vec::new();
        for id in ids.iter().copied() {
            if people.age_years(id, now) < 18 {
                continue;
            }
            if self.policyholder(people, id, now) == id { heads.push(id) } else { others.push(id) }
        }
        for id in heads.into_iter().chain(others) {
            let i = id.idx();
            if matches!(self.pc.source[i], Source::Dependent(h) if self.dependent_can_renew(people, h, id, now)) {
                continue;
            }
            // Public enrollees (Medicaid, universal programs) are not shopping; Medicare holders buy supplements.
            if self.holds_public_primary(people, id, now) && self.primary_program(people, id, now).is_none() {
                continue;
            }
            self.choose_for(ctx, people, ents, id, Occasion::Open);
            self.senior_choose(ctx, people, id, Occasion::Open);
        }
        self.cover_children_of_insured_adults(people, &ids, now);
        // Children still uninsured after their family chose (typically because the parents went without) get a decision
        // of their own: child-only individual plans paid from household income. Families often insure the children
        // while the adults go uninsured; deciding for the whole family at once left children as bare as their parents.
        if !matches!(self.pol.coverage, PublicCoverage::SinglePayer) {
            for &id in &ids {
                if people.is_alive(id) && people.age_years(id, now) < 19 && !people.is_insured(id, now) {
                    self.choose_for(ctx, people, ents, id, Occasion::Open);
                }
            }
        }
    }

    /// Parents who hold a private policy put their uninsured children on it: leaving children bare while covering
    /// oneself is rare, and the family-head rule leaves children out when the policyholder is another adult. The
    /// child's premium is added to the policy's flows at the usual employer share.
    pub(crate) fn cover_children_of_insured_adults(&mut self, people: &mut People, ids: &[PersonId], now: hs_core::units::Month) {
        for &id in ids {
            if people.age_years(id, now) >= 19 || people.is_insured(id, now) {
                continue;
            }
            let h = people.household[id.idx()];
            let parent = people.living_members(h).find(|m| {
                *m != id
                    && (!people.has_family_roster() || crate::family::parent_of(people, *m, id))
                    && people.age_years(*m, now) >= 19
                    && matches!(self.pc.source[m.idx()], Source::Employer(_) | Source::Individual)
                    && self.pc.prem[m.idx()].product.is_some_and(|p| self.products[p.idx()].active)
            });
            let Some(parent) = parent else { continue };
            let pid = self.pc.prem[parent.idx()].product.expect("checked");
            let unit = self.unit_of(people, id, now);
            let rec = match self.pc.source[parent.idx()] {
                Source::Employer(e) => self.employers.get(e.idx()),
                _ => None,
            };
            let Some(prem) = self.unit_premiums(&self.products[pid.idx()], rec, &unit, people, now) else { continue };
            let gross: f64 = prem.iter().sum();
            let employer = rec.map_or(0.0, |r| r.e.contribution.employer_pays(crate::util::money(gross), true).dollars().clamp(0.0, gross));
            self.grant(people, id, pid, hs_core::people::HolderRole::Dependent, now, now + 1);
            self.pc.source[id.idx()] = Source::Dependent(parent);
            let flow = &mut self.pc.prem[parent.idx()];
            flow.gross += crate::util::money(gross / 12.0);
            flow.employer += crate::util::money(employer / 12.0);
            flow.person += crate::util::money((gross - employer) / 12.0);
            flow.lives = flow.lives.saturating_add(1);
            let lives = usize::from(flow.lives);
            self.refresh_group_tier(parent, pid, lives);
        }
    }

    /// Does the person hold Medicaid, the single payer or a backstop (coverage they do not shop around)?
    pub(crate) fn holds_public_primary(&self, people: &People, id: PersonId, now: hs_core::units::Month) -> bool {
        people.active_holdings(id, now).any(|h| {
            matches!(
                self.products[h.product.idx()].program(),
                Some(hs_market_api::PublicProgram::Medicaid | hs_market_api::PublicProgram::SinglePayer | hs_market_api::PublicProgram::Backstop | hs_market_api::PublicProgram::OtherDirect)
            )
        })
    }
}
