//! Risk bearers and other enterprise roles: registration from the shared registry, product bookkeeping,
//! experience-based repricing, minimum-loss-ratio rebates, risk equalization, investment income and failure.

use crate::Coverage;
use crate::product::{Owner, Product, ProductKind, Segment, classify, needs_licence, pays_bills, spec_allowed};
use crate::state::{Advisor, Bearer, Lender, Pool};
use crate::util::money;
use hs_core::contract::{PaymentMode, Pricing, Trigger};
use hs_core::ctx::Ctx;
use hs_core::enterprise::{Capability, EnterpriseStatus, ExitReason, FinanceKind, HoldKind, PoolKind};
use hs_core::ids::{EnterpriseId, FirmId, PersonId, ProductId};
use hs_core::metrics::{LifeEventKind, MarketEvent, MarketEventKind};
use hs_core::people::People;
use hs_core::policy::PublicCoverage;
use hs_core::units::{Money, Month};
use hs_market_api::Enterprises;
use std::collections::HashMap;

/// Similar medical books supply the complement to a plan's own claims experience.
/// Primary fee-for-service designs can share experience within their group or individual market.
fn experience_pool(product: &Product) -> Option<(Segment, ProductKind)> {
    if !product.active || !matches!(product.owner, Owner::Bearer(_)) || product.segment == Segment::Public || !pays_bills(product.kind) {
        return None;
    }
    let kind = match product.kind {
        ProductKind::Hdhp | ProductKind::ReferencePriced => ProductKind::MajorMedical,
        kind => kind,
    };
    Some((product.segment, kind))
}


impl Coverage {
    /// Add a product to the registry and return its id.
    pub(crate) fn add_product(&mut self, spec: hs_core::contract::ProductSpec, owner: Owner, segment: Segment, now: Month) -> ProductId {
        let id = ProductId::from_idx(self.products.len());
        let mut prod = Product::new(id, spec, owner, segment, now, self.n_regions, &self.p, &self.grid);
        if segment != Segment::Public {
            prod.commission = if matches!(segment, Segment::Individual) && pays_bills(prod.kind) {
                self.p.rating_commission_base + self.p.rating_commission_premium_slope * (prod.av).clamp(0.0, 1.0)
            } else {
                0.0
            };
            prod.manual = self.initial_manual(&prod);
        }
        self.products.push(prod);
        id
    }

    /// Premium at rating factor one for a new product: expected claims of an average person loaded for selection,
    /// administration, commission and margin. Expected-payout products start with a multiplier of one.
    pub(crate) fn initial_manual(&self, prod: &Product) -> f64 {
        match prod.kind {
            ProductKind::MajorMedical | ProductKind::Catastrophic | ProductKind::Hdhp | ProductKind::ReferencePriced | ProductKind::ShortTerm => {
                let mean = self.p.cost_mean_annual_dollars * prod.util_mult * prod.price_mult * self.price_level;
                let mut scratch = Vec::with_capacity(32);
                let claims = self.grid.exposure(mean, self.p.cost_sigma_lognormal, &prod.terms, f64::INFINITY, &mut scratch).plan_paid;
                let level = match prod.spec.pricing {
                    Pricing::FrontLoaded { years } => self.front_load_growth(years),
                    _ => 1.0,
                };
                claims * level * self.p.rating_initial_selection_load / self.target_loss_ratio(prod, false).max(0.5)
            }
            ProductKind::Capitated => {
                let PaymentMode::Capitation { per_member_month } = prod.spec.payment else { unreachable!() };
                per_member_month.dollars() * 12.0 * self.price_level * self.p.rating_initial_selection_load
                    / self.target_loss_ratio(prod, false).max(0.5)
            }
            ProductKind::Wraparound => self.p.rating_initial_selection_load,
            ProductKind::Sharing => match prod.owner {
                Owner::Pool(b) => self.pools.get(&b).map_or(0.0, |p| p.rules.monthly_contribution.dollars() * 12.0),
                _ => 0.0,
            },
            _ => self.p.rating_initial_selection_load,
        }
    }

    /// Create role state for enterprises in the registry that this crate has not seen yet. Returns how many
    /// products were created.
    pub(crate) fn register_enterprises(&mut self, ents: &Enterprises, now: Month) -> usize {
        let before = self.products.len();
        for e in ents.items.iter().filter(|e| e.is_active()) {
            let id = e.id;
            for cap in e.model.capabilities.iter() {
                match cap {
                    Capability::BearRisk { contract } if !self.bearers.contains_key(&id) => {
                        let mut b = Bearer::new(id);
                        let tag = e.model.name.clone();
                        let mut specs = vec![contract.clone()];
                        if pays_bills(classify(contract, &self.p)) && matches!(contract.trigger, Trigger::MedicalBill) && matches!(contract.payment, PaymentMode::FeeForService) {
                            specs.extend(crate::product::standard_templates(&tag).into_iter().filter(|s| s.name != contract.name));
                        }
                        let mut group: Vec<_> = if matches!(contract.trigger, Trigger::MedicalBill) { crate::product::group_templates(&tag, &self.p) } else { Vec::new() };
                        if matches!(contract.trigger, Trigger::MedicalBill) {
                            let mut g = contract.clone();
                            g.name = format!("{} (group)", contract.name);
                            group.push(g);
                        }
                        for spec in specs {
                            if spec_allowed(&self.pol, &spec, &self.p).is_err() {
                                continue;
                            }
                            let pid = self.add_product(spec, Owner::Bearer(id), Segment::Individual, now);
                            b.products.push(pid);
                            self.limit_regions(pid, &e.regions);
                        }
                        for spec in group {
                            if spec_allowed(&self.pol, &spec, &self.p).is_err() {
                                continue;
                            }
                            let pid = self.add_product(spec, Owner::Bearer(id), Segment::Group, now);
                            b.products.push(pid);
                            self.limit_regions(pid, &e.regions);
                        }
                        b.reinsurer = self.reinsurers.get(id.idx() % self.reinsurers.len().max(1)).copied();
                        self.bearers.insert(id, b);
                    }
                    Capability::Reinsure if !self.reinsurers.contains(&id) => self.reinsurers.push(id),
                    Capability::Hold { kind: HoldKind::DeathBenefitCounterparty } if !self.counterparties.contains(&id) => self.counterparties.push(id),
                    Capability::Advise { fee_basis } if !self.advisors.contains_key(&id) => {
                        self.advisors.insert(id, Advisor { id, fee_basis: *fee_basis, clients_ytd: 0, revenue_ytd: Money::ZERO });
                    }
                    Capability::Finance { kind: FinanceKind::MedicalCredit } if !self.lenders.contains_key(&id) => {
                        self.lenders.insert(id, Lender { id, outstanding: Money::ZERO, lent_ytd: Money::ZERO, losses_ytd: Money::ZERO });
                    }
                    Capability::Pool { kind, rules } if !self.pools.contains_key(&id) => {
                        let mut pool = Pool {
                            id,
                            kind: *kind,
                            rules: rules.clone(),
                            members: 0,
                            paid_ytd: Money::ZERO,
                            requests_ytd: 0,
                            denied_ytd: 0,
                            inflow_ytd: Money::ZERO,
                            product: None,
                        };
                        if *kind == PoolKind::SharingMinistry {
                            let spec = crate::product::sharing_spec(&e.model.name);
                            let pid = self.add_product(spec, Owner::Pool(id), Segment::Individual, now);
                            self.limit_regions(pid, &e.regions);
                            pool.product = Some(pid);
                        }
                        self.pools.insert(id, pool);
                    }
                    _ => {}
                }
            }
        }
        // Bearers registered before a reinsurer existed buy from the first one.
        if let Some(r) = self.reinsurers.first().copied() {
            for b in self.bearers.values_mut().filter(|b| b.reinsurer.is_none()) {
                b.reinsurer = Some(r);
            }
        }
        self.products.len() - before
    }

    /// Restrict a product to the regions an enterprise operates in (empty means everywhere).
    pub(crate) fn limit_regions(&mut self, pid: ProductId, regions: &[hs_core::ids::RegionId]) {
        if regions.is_empty() {
            return;
        }
        let n = self.n_regions;
        let p = &mut self.products[pid.idx()];
        p.sold_in = (0..n).map(|r| regions.iter().any(|x| x.idx() == r)).collect();
    }

    /// Products of a bearer that are on sale.
    pub(crate) fn live_products(&self, b: EnterpriseId) -> impl Iterator<Item = &Product> + '_ {
        self.bearers.get(&b).into_iter().flat_map(|bear| bear.products.iter()).map(|p| &self.products[p.idx()]).filter(|p| p.active)
    }

    // ------------------------------------------------------------------ repricing

    /// Annual repricing from experience, trend, investment income and the loss-ratio floor.
    pub(crate) fn reprice_all(&mut self, ctx: &Ctx, ents: &Enterprises) {
        let y10 = ctx.macro_state().yield_10y;
        let n = self.products.len();
        let funded = self.pol.benefits.reimburse_exchange_cost_sharing;
        let mut pools = HashMap::new();
        for p in &self.products {
            let premium = p.exp.premium + p.exp.risk_transfer;
            if premium > 0.0 && let Some(key) = experience_pool(p) {
                let totals = pools.entry(key).or_insert((0.0, 0.0, 0usize));
                totals.0 += premium;
                totals.1 += p.exp.indicated_claims(funded);
                totals.2 += 1;
            }
        }
        for i in 0..n {
            let (seg, active, owner) = {
                let p = &self.products[i];
                (p.segment, p.active, p.owner)
            };
            if !active || seg == Segment::Public || !matches!(owner, Owner::Bearer(_)) {
                continue;
            }
            let mm = self.products[i].exp.member_months;
            let target = self.target_loss_ratio(&self.products[i], seg == Segment::Group);
            let (prem, claims) = (self.products[i].exp.premium + self.products[i].exp.risk_transfer, self.products[i].exp.indicated_claims(funded));
            let years = mm / 12.0;
            let z = if prem > 0.0 { (years / self.p.rating_credibility_full_member_years).sqrt().clamp(0.0, 1.0) } else { 0.0 };
            let invest = y10.max(0.0) * self.p.rating_float_months_claims / 12.0 * target;
            let obs = if prem > 0.0 { claims / prem } else { target };
            let experience = obs / (target + invest);
            let market = experience_pool(&self.products[i]).and_then(|key| {
                let &(mut premiums, mut costs, count) = pools.get(&key)?;
                if prem > 0.0 {
                    if count == 1 { return None; }
                    premiums -= prem;
                    costs -= claims;
                }
                (premiums > 0.0).then(|| costs.max(0.0) / premiums / (target + invest))
            }).unwrap_or(1.0);
            let factor = 1.0 + self.p.rating_adjust_speed * ((1.0 - z) * market + z * experience - 1.0);
            let product = &self.products[i];
            let experience_rate = product.manual * factor * self.trend;
            // The expected-cost model supplies part of the complement to the observed experience.
            // Once a book has full credibility its own rate indication takes the whole weight.
            let indicated = match product.kind {
                ProductKind::MajorMedical | ProductKind::Catastrophic | ProductKind::Hdhp | ProductKind::ReferencePriced
                | ProductKind::ShortTerm | ProductKind::Capitated => {
                    let weight = self.p.rating_model_anchor_weight.clamp(0.0, 1.0) * (1.0 - z);
                    experience_rate + weight * (self.initial_manual(product) - experience_rate)
                }
                _ => experience_rate,
            };
            let weak_capital = matches!(owner, Owner::Bearer(b) if ents.get(b).capital.dollars()
                < self.p.seed_carrier_capital_floor * self.p.rating_solvency_min_ratio);
            let min_factor = if weak_capital { 1.0 } else { 1.0 - self.p.rating_max_rate_change };
            let manual = if product.manual > 0.0 {
                indicated.clamp(product.manual * min_factor, product.manual * (1.0 + self.p.rating_max_rate_change))
            } else { indicated };
            let floor = self.mlr_floor(seg, seg == Segment::Group) as f64;
            let p = &mut self.products[i];
            p.manual = manual.max(0.0);
            // Rebate under the loss-ratio floor, as a discount on next year's premium.
            let lr_adj = (p.exp.claims - p.exp.csr_received).max(0.0) / prem.max(1.0);
            p.rebate_rate = if prem > 0.0 && lr_adj < floor && mm >= 12.0 { ((floor - lr_adj) * 1.0).min(0.2) } else { 0.0 };
            if p.rebate_rate > 0.0 {
                self.ledger.rebates += money(p.rebate_rate * prem);
            }
            p.exp.roll();
            let lr = p.exp.last_combined_ratio();
            if lr > self.p.search_retire_loss_ratio && p.exp.last_member_months > 0.0 {
                p.exp.loss_years = p.exp.loss_years.saturating_add(1);
            } else {
                p.exp.loss_years = 0;
            }
            if (p.exp.last_member_months / 12.0) < self.p.search_retire_min_enrollment {
                p.exp.small_years = p.exp.small_years.saturating_add(1);
            } else {
                p.exp.small_years = 0;
            }
        }
    }

    /// Carriers expand into regions where nobody sells a segment: the best-capitalised active carrier with a
    /// product of that segment adds the region (entry follows unserved demand).
    pub(crate) fn expand_into_unserved(&mut self, ents: &Enterprises) {
        for seg in [Segment::Group, Segment::Individual] {
            for r in 0..self.n_regions {
                let served = self.products.iter().any(|p| p.active && p.segment == seg && pays_bills(p.kind) && matches!(p.owner, Owner::Bearer(_)) && p.sold_in_region(r));
                if served {
                    continue;
                }
                let best = self
                    .bearers
                    .keys()
                    .copied()
                    .filter(|b| ents.get(*b).is_active() && self.products.iter().any(|p| p.active && p.segment == seg && p.owner == Owner::Bearer(*b) && pays_bills(p.kind)))
                    .max_by_key(|b| (ents.get(*b).capital, std::cmp::Reverse(b.0)));
                let Some(b) = best else { continue };
                for p in self.products.iter_mut().filter(|p| p.active && p.segment == seg && p.owner == Owner::Bearer(b)) {
                    if r < p.sold_in.len() {
                        p.sold_in[r] = true;
                    }
                }
            }
        }
    }

    /// Clear the individual risk pools after this month's claims and before solvency checks.
    /// This approximates annual state-level settlement with monthly national pools. The
    /// strength parameter controls how much of the risk difference insurers retain.
    pub(crate) fn risk_equalize(&mut self) {
        let strength = match self.pol.coverage {
            PublicCoverage::MandateSubsidy => self.p.public_risk_equalization_strength,
            PublicCoverage::CurrentUs { aca_subsidies: true, .. } => 0.5 * self.p.public_risk_equalization_strength,
            _ => return,
        };
        for catastrophic in [false, true] {
            let pool: Vec<_> = self.products.iter().filter_map(|p| {
                let Owner::Bearer(b) = p.owner else { return None };
                let major = matches!(p.kind, ProductKind::MajorMedical | ProductKind::Capitated |
                    ProductKind::ReferencePriced | ProductKind::Hdhp | ProductKind::Catastrophic);
                (major && p.segment == Segment::Individual && p.risk_pool_lives > 0
                    && (p.kind == ProductKind::Catastrophic) == catastrophic)
                    .then_some((p.id, b, p.risk_pool_lives as f64, p.risk_pool_score, p.exp.claims - p.opening_claims))
            }).collect();
            let (lives, risk, claims) = pool.iter().fold((0.0, 0.0, 0.0), |(m, r, c), p| (m + p.2, r + p.3, c + p.4));
            if risk <= 0.0 || claims <= 0.0 || pool.len() < 2 {
                continue;
            }
            // Difference between each plan's risk share and enrollment share. Round the
            // cumulative allocation so that the last plan closes the pool exactly to the cent.
            let mut cumulative = 0.0;
            let mut booked = Money::ZERO;
            for (i, &(pid, b, m, r, _)) in pool.iter().enumerate() {
                cumulative += strength * claims * (r / risk - m / lives);
                let next = if i + 1 == pool.len() { Money::ZERO } else { money(cumulative) };
                let transfer = next - booked;
                booked = next;
                self.credit_ent(b, transfer);
                self.products[pid.idx()].exp.risk_transfer += transfer.dollars();
                self.bearers.get_mut(&b).expect("registered risk bearer").risk_transfer_ytd += transfer;
            }
        }
    }

    // ------------------------------------------------------------------ monthly financial flows

    /// Investment income on capital and float, expense of fixed costs and reinsurance premium for one bearer.
    pub(crate) fn bearer_month(&mut self, ctx: &Ctx, ents: &Enterprises, id: EnterpriseId, lives: f64) {
        let y = ctx.macro_state().yield_10y.max(0.0);
        let capital = (ents.get(id).capital + self.pending_capital.get(&id).copied().unwrap_or(Money::ZERO)).non_negative();
        let Some(b) = self.bearers.get_mut(&id) else { return };
        let float = b.last_premium.mul_f64(self.p.rating_float_months_claims / 12.0);
        let income = (capital + float).mul_f64(y / 12.0);
        b.invest_ytd += income;
        let fixed = money(self.p.rating_fixed_cost_per_bearer / 12.0 * self.price_level);
        b.admin_ytd += fixed;
        // The administration and commission the premiums were loaded for is spent: what claim processing did not
        // use goes to underwriting, marketing, brokers and the rest of the overhead.
        let overhead = (b.overhead_target_m - b.claim_admin_m).non_negative();
        b.admin_ytd += overhead;
        let private_admin = fixed + overhead + b.claim_admin_m;
        b.overhead_target_m = Money::ZERO;
        b.claim_admin_m = Money::ZERO;
        self.private_admin_month += private_admin;
        let _ = lives;
        self.credit_ent(id, income - fixed - overhead);
    }

    // ------------------------------------------------------------------ solvency and failure

    /// Retire a failed bearer: its products close, holders lose coverage and get a special enrollment period.
    pub(crate) fn fail_bearer(&mut self, ctx: &mut Ctx, ents: &mut Enterprises, people: &mut People, id: EnterpriseId, reason: ExitReason) {
        let now = ctx.month;
        let desc = ents.get(id).model.describe();
        if !ents.get(id).is_active() {
            return;
        }
        ents.get_mut(id).status = EnterpriseStatus::Exited { month: now, reason };
        ctx.sink.enterprise_exited(now, id, reason, &desc);
        // The commercial catalog excludes separately administered products such as Medicare Advantage.
        // Every active contract with the failed payer must close, including a ministry's sharing pool.
        let pids: Vec<ProductId> = self.products.iter().filter(|p| p.active && p.risk_bearer() == Some(id)).map(|p| p.id).collect();
        let mut lost: Vec<PersonId> = Vec::new();
        for pid in pids {
            lost.extend(self.retire_product(ctx, people, pid, now, &format!("{} closed with its insurer", self.products[pid.idx()].spec.name)));
        }
        self.pending_capital.remove(&id);
        self.rehome_employers(ctx, &*people, &*ents);
        // Coverage does not lapse for a month while people wait for the next monthly step: regulators place an insolvent
        // insurer's members (a special enrollment period opens on the day the plan ends), so those who lost a plan choose
        // again now, among the products still on sale and their employer's new menu.
        lost.sort_unstable();
        lost.dedup();
        for p in lost {
            let i = p.idx();
            if !people.alive[i] || people.age_years(p, now) < 18 || matches!(self.pc.source[i], crate::state::Source::Dependent(_)) {
                continue;
            }
            let uncovered = self.pc.prem[i].product.is_none() && !people.active_holdings(p, now).any(|h| self.products[h.product.idx()].segment == Segment::Public);
            if uncovered {
                self.choose_for(ctx, people, ents, p, crate::choice::Occasion::Special);
                if self.pc.prem[i].product.is_some() {
                    self.pc.sep_until[i] = Month::ZERO;
                }
            }
        }
    }

    /// Stop selling a product and end every holding of it; holders get a special enrollment period.
    /// Returns the people whose holding ended.
    pub(crate) fn retire_product(&mut self, ctx: &mut Ctx, people: &mut People, pid: ProductId, now: Month, why: &str) -> Vec<PersonId> {
        let (was_active, firm, spec) = {
            let p = &mut self.products[pid.idx()];
            let was = p.active;
            p.active = false;
            (was, p.risk_bearer(), p.spec.clone())
        };
        if !was_active {
            return Vec::new();
        }
        if self.retiree_plan == Some(pid) {
            self.retiree_plan = None;
        }
        self.pc.ensure(people.len());
        let sep = self.p.choice_special_enrollment_days / 30.0;
        let mut lost = Vec::new();
        for id in people.alive_id_vec() {
            let i = id.idx();
            if people.coverage[i].iter().any(|h| h.product == pid && h.covers(now)) {
                lost.push(id);
                self.revoke(people, id, pid, now);
                if self.pc.prem[i].product == Some(pid) || matches!(self.pc.source[i], crate::state::Source::Dependent(_)) {
                    self.pc.source[i] = crate::state::Source::None;
                    self.pc.prem[i] = Default::default();
                }
                self.pc.sep_until[i] = now + (sep.ceil() as u32).max(1);
                ctx.sink.life_event_with(id, now, LifeEventKind::CoverageChange, None, || why.to_string());
            }
        }
        self.stat_year.retired += 1;
        ctx.sink.market_event(MarketEvent {
            month: now,
            kind: MarketEventKind::ProductExited,
            firm: firm.map(|e| FirmId(e.0)),
            product: Some(pid),
            provider: None,
            enterprise: firm,
            model: None,
            capability: None,
            description: format!("retired {}", spec.describe()),
            spec: Some(spec),
        });
        lost
    }

    /// Month-end solvency: bearers whose capital is negative (or below the solvency ratio at year end) fail.
    pub(crate) fn solvency_check(&mut self, ctx: &mut Ctx, people: &mut People, ents: &mut Enterprises, year_end: bool) {
        let ids: Vec<EnterpriseId> = self.bearers.keys().copied().collect();
        for id in ids {
            if !ents.get(id).is_active() {
                continue;
            }
            let mut cap = ents.get(id).capital;
            let prem = self.bearers[&id].last_premium.dollars().max(self.bearers[&id].premium_ytd.dollars());
            // Under an individual mandate with subsidies (Swiss and Dutch style) a guarantee fund stands behind the insurers
            // that sell the mandated plans, because an insurer's failure would leave people unable to meet the mandate. It
            // tops capital up to the solvency minimum, and the amount is public spending that the taxes pay for.
            if matches!(self.pol.coverage, hs_core::policy::PublicCoverage::MandateSubsidy) && self.bearers[&id].products.iter().any(|p| self.products[p.idx()].active && self.products[p.idx()].on_exchange) {
                let floor = money(self.p.rating_solvency_min_ratio * self.p.rating_capital_ratio * prem.max(0.0)).max(Money::ZERO);
                if cap < floor {
                    let top = floor - cap;
                    ents.get_mut(id).capital += top;
                    cap = floor;
                    self.guarantee_pending += top;
                    self.ledger.external_in += top;
                    ctx.sink.add_money("coverage.guarantee_fund", top);
                }
            }
            let thin = year_end && prem > 0.0 && cap.dollars() < self.p.rating_solvency_min_ratio * self.p.rating_capital_ratio * prem;
            if cap < Money::ZERO || thin {
                self.fail_bearer(ctx, ents, people, id, ExitReason::Insolvent);
            }
        }
        // Medical lenders fail when their capital is gone (losses on defaults and discharged debt).
        let lids: Vec<EnterpriseId> = self.lenders.keys().copied().collect();
        for id in lids {
            if ents.get(id).is_active() && ents.get(id).capital + self.pending_capital.get(&id).copied().unwrap_or(Money::ZERO) < Money::ZERO {
                self.lenders.remove(&id);
                self.fail_bearer(ctx, ents, people, id, ExitReason::Insolvent);
            }
        }
        // Pools run dry and sharing ministries that caught up with fraud are shut.
        let ids: Vec<EnterpriseId> = self.pools.keys().copied().collect();
        for id in ids {
            if ents.get(id).is_active() && ents.get(id).capital < Money::ZERO {
                self.fail_bearer(ctx, ents, people, id, ExitReason::Insolvent);
            }
        }
        let caught: Vec<EnterpriseId> = self.bearers.iter().filter(|(_, b)| b.caught as f64 >= self.p.adj_fraud_shutter_catches && b.caught as f64 >= self.p.adj_fraud_shutter_rate * b.claims_n as f64).map(|(id, _)| *id).collect();
        for id in caught {
            if ents.get(id).is_active() {
                self.fail_bearer(ctx, ents, people, id, ExitReason::Shuttered);
            }
        }
    }

    /// An insurer failure shock selects a bearer and closes it.
    pub(crate) fn apply_shocks(&mut self, ctx: &mut Ctx, people: &mut People, ents: &mut Enterprises) {
        use hs_core::macroecon::{InsurerSelector, ShockKind};
        let shocks: Vec<InsurerSelector> = ctx.shocks_now().filter_map(|s| match &s.kind {
            ShockKind::InsurerFailure { selector } => Some(*selector),
            _ => None,
        }).collect();
        for sel in shocks {
            let live: Vec<EnterpriseId> = self.bearers.keys().copied().filter(|b| ents.get(*b).is_active()).collect();
            let pick = match sel {
                InsurerSelector::ById { id } => live.contains(&id).then_some(id),
                InsurerSelector::LargestByEnrollment => live.iter().copied().max_by_key(|b| (self.bearer_members(*b), std::cmp::Reverse(b.0))),
                InsurerSelector::Random => {
                    let u = crate::util::u01(&ctx.seeds, hs_core::rng::StreamKind::Market, 0, ctx.month.0, crate::util::salt::SHOCK);
                    (!live.is_empty()).then(|| live[(u * live.len() as f64) as usize % live.len()])
                }
            };
            if let Some(b) = pick {
                self.fail_bearer(ctx, ents, people, b, ExitReason::Insolvent);
            }
        }
    }

    /// Members across a bearer's products this month (from last month's enrollment count).
    pub(crate) fn bearer_members(&self, b: EnterpriseId) -> u32 {
        self.bearers.get(&b).map_or(0, |bear| bear.products.iter().map(|p| self.products[p.idx()].members).sum())
    }

    /// Does an exotic or specialised product need the licence cost on launch?
    pub(crate) fn launch_cost(&self, spec: &hs_core::contract::ProductSpec) -> Money {
        let mut c = money(self.p.search_launch_cost * self.price_level);
        if needs_licence(&self.pol, spec) {
            c += money(self.p.search_licence_cost * self.price_level);
        }
        c
    }

    /// Book the filing or design expense when the issuer incurs it, including at startup.
    pub(crate) fn pay_launch_cost(&mut self, issuer: EnterpriseId, cost: Money) {
        self.credit_ent(issuer, -cost);
        self.ledger.external_out += cost;
        self.bearers.get_mut(&issuer).expect("product issuer is registered").admin_ytd += cost;
    }

    /// Cash benefit amount of a payout product (dollars).
    pub(crate) fn payout_amount(&self, prod: &Product) -> f64 {
        match prod.spec.payment {
            PaymentMode::CashIndemnity { amount } => amount.dollars(),
            _ => self.p.status_default_lump,
        }
    }

    /// People holding the product now, via the person tables (used by tests and diagnostics).
    pub fn members_of(&self, people: &People, now: Month, pid: ProductId) -> Vec<PersonId> {
        people.alive_ids().filter(|id| people.coverage[id.idx()].iter().any(|h| h.product == pid && h.covers(now))).collect()
    }
}
