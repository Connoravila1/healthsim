//! The senior choice set: traditional Medicare, Medigap, employer retiree coverage, Medicare Advantage, Part D, and
//! the Medicaid wraparound of dual eligibles, including the nursing-home route.
//!
//! * Traditional Medicare (Parts A and B) is the program product, scoped to everything except outpatient drugs and
//!   custodial long-term care. Drugs are Part D: a stand-alone plan product (program-paid, so its claims count as
//!   Medicare) or the drug benefit inside an Advantage plan or retiree coverage.
//! * Medigap is the wraparound product of an ordinary bearer, newly bought only in the guaranteed-issue window around
//!   65, then kept or dropped. Retiree coverage is a bearer-run supplement whose premium the former employer mostly
//!   pays; whether a person has an offer is a stable draw that falls year by year.
//! * Medicare Advantage plans are run by private bearers. Each year Medicare sets a benchmark from fee-for-service
//!   spending in the region and each plan bids what an average enrollee costs it (own experience, credibility
//!   weighted, administration and margin on top). A plan bidding below the benchmark keeps the bid plus a rebate share
//!   of the gap, which it must give back as extra benefits; one bidding above charges the difference as a premium.
//!   Monthly capitations are risk adjusted around the plan's average enrollee. The plan pays claims at Medicare's
//!   prices and those claims are reported as Medicare spending, because Medicare pays for them.
//! * Dual eligibles (Medicaid and Medicare) get Medicaid as the last payer of cost sharing and cannot hold Medigap or
//!   retiree coverage. A person with a recent long-term-care need who has spent down to the asset limit qualifies for
//!   Medicaid nursing-home coverage if income is under the cap or the state allows spending down; the person's income
//!   above a personal-needs allowance goes toward the cost of care (patient liability).
//!
//! Simplifications: one retiree supplement product; Medigap plans are the bearers' single wraparound design (no
//! lettered plans); the low-income Part D subsidy and Medicare Savings Programs are not modelled (duals' cost sharing is
//! paid by Medicaid, which has the same effect on who pays); long-term-care insurance is not modelled; estate recovery
//! and the look-back for asset transfers enter only through `coverage.seniors.ltc_takeup`; MA network restrictions and
//! prior authorization enter as a flat friction, not as provider exclusion; Advantage enrollees are paid on a plan-wide
//! base with one regional benchmark factor.

use crate::Coverage;
use crate::actuarial::Terms;
use crate::choice::Occasion;
use crate::product::{Owner, ProductKind, Segment, medicare_advantage_spec, retiree_spec};
use crate::state::{MaPlan, Source};
use crate::util::{money, salt, u01};
use hs_core::care::ServiceLine;
use hs_core::contract::ProductSpec;
use hs_core::ctx::Ctx;
use hs_core::ids::{EnterpriseId, PersonId, ProductId};
use hs_core::people::{HolderRole, People};
use hs_core::rng::StreamKind;
use hs_core::units::{Money, Month};
use hs_market_api::{Enterprises, PublicProgram};

/// Outpatient drug lines (covered by Part D, not by Parts A and B).
pub(crate) fn is_drug(s: ServiceLine) -> bool {
    matches!(s, ServiceLine::PharmacyGeneric | ServiceLine::PharmacyBrand | ServiceLine::PharmacySpecialty)
}

/// What a senior chose among the plan options.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Pick {
    Traditional,
    Medigap(ProductId),
    Retiree(ProductId),
    Advantage(usize),
}

struct SOpt {
    pick: Pick,
    /// Premium the person pays per year (dollars).
    premium: f64,
    /// Certainty-equivalent cost (dollars, lower is better).
    cost: f64,
}

impl Coverage {
    /// Create the Medicare scope split and the Part D product (called when the public programs are created).
    pub(crate) fn seed_senior_products(&mut self, now: Month) {
        let mp = self.program_product(PublicProgram::Medicare);
        self.products[mp.idx()].spec.scope.services = ServiceLine::ALL.iter().copied().filter(|s| !is_drug(*s) && *s != ServiceLine::LongTermCare).collect();
        let mut spec = ProductSpec::standard_major_medical("Medicare Part D");
        spec.scope.services = ServiceLine::ALL.iter().copied().filter(|s| is_drug(*s)).collect();
        let pid = self.add_product(spec, Owner::Program(PublicProgram::Medicare), Segment::Public, now);
        self.part_d = Some(pid);
    }

    /// End a senior plan holding for good: unlike `revoke`, the holding is not renewable afterwards.
    fn end_plan(&self, people: &mut People, id: PersonId, pid: ProductId) {
        for h in people.coverage[id.idx()].iter_mut().filter(|h| h.product == pid) {
            h.paid_through = h.start;
        }
    }

    /// Does the person currently hold Medicare (traditional entitlement)?
    pub(crate) fn holds_medicare(&self, people: &People, person: PersonId, now: Month) -> bool {
        let mp = self.program_product(PublicProgram::Medicare);
        people.coverage[person.idx()].iter().any(|h| h.product == mp && h.covers(now))
    }

    fn holds_medicaid(&self, people: &People, person: PersonId, now: Month) -> bool {
        let md = self.program_product(PublicProgram::Medicaid);
        people.coverage[person.idx()].iter().any(|h| h.product == md && h.covers(now))
    }

    /// Terms of Part D for a person (the coverage gap and catastrophic tiers collapsed into a stop-loss).
    pub(crate) fn part_d_terms(&self) -> Terms {
        Terms { ded: self.p.seniors_partd_deductible * self.cpi_level, coins: self.p.seniors_partd_coinsurance, oop_max: self.p.seniors_partd_oop_max * self.cpi_level }
    }

    // ------------------------------------------------------------------ Advantage plans

    /// Give every carrier with an ordinary individual product a Medicare Advantage plan.
    pub(crate) fn ensure_ma_plans(&mut self, ents: &Enterprises, now: Month) {
        if !self.program_active(PublicProgram::Medicare) {
            return;
        }
        let carriers: Vec<EnterpriseId> = self
            .bearers
            .iter()
            .filter(|(id, b)| {
                ents.get(**id).is_active()
                    && !self.ma_plans.iter().any(|m| m.bearer == **id)
                    && b.products.iter().any(|p| self.products[p.idx()].kind == ProductKind::MajorMedical && self.products[p.idx()].segment == Segment::Individual)
            })
            .map(|(id, _)| *id)
            .collect();
        for b in carriers {
            let spec = medicare_advantage_spec(&ents.get(b).model.name, self.p.seniors_ma_coinsurance as f32, self.p.seniors_ma_oop_max);
            let pid = self.add_product(spec, Owner::Bearer(b), Segment::Public, now);
            self.products[pid.idx()].kind = ProductKind::MedicareAdvantage;
            let regions = ents.get(b).regions.clone();
            self.limit_regions(pid, &regions);
            self.ma_plans.push(MaPlan { product: pid, bearer: b, bid: 0.0, rebate: 0.0, premium: 0.0, mean_cost: 0.0 });
        }
        if self.retiree_plan.is_none()
            && let Some(b) = self.bearers.keys().copied().find(|id| ents.get(*id).is_active() && self.bearers[id].products.iter().any(|p| self.products[p.idx()].kind == ProductKind::MajorMedical))
        {
            let spec = retiree_spec(&ents.get(b).model.name);
            let pid = self.add_product(spec, Owner::Bearer(b), Segment::Group, now);
            self.products[pid.idx()].kind = ProductKind::RetireeSupplement;
            self.products[pid.idx()].commission = 0.0;
            self.retiree_plan = Some(pid);
        }
    }

    /// Terms of the Advantage plans (no deductible).
    pub(crate) fn ma_terms(&self) -> Terms {
        Terms { ded: 0.0, coins: self.p.seniors_ma_coinsurance, oop_max: self.p.seniors_ma_oop_max * self.cpi_level }
    }

    /// Benchmark for a region (dollars per member-year).
    fn ma_benchmark(&self, region: usize) -> f64 {
        let geo = self.geo.get(region).copied().unwrap_or(1.0);
        self.p.seniors_ma_benchmark_ratio * (1.0 + self.p.seniors_ma_coding_intensity) * self.ffs_spend * geo
    }

    /// Yearly step: fee-for-service spending, benchmarks, and each plan's bid from its experience.
    pub(crate) fn ma_annual(&mut self, people: &People, ents: &Enterprises, now: Month) {
        self.ensure_ma_plans(ents, now);
        if self.ma_plans.is_empty() {
            return;
        }
        let model = self.expected.clone().expect("started");
        let (mut sum, mut n) = (0.0, 0.0);
        for id in people.alive_ids() {
            if self.medicare_eligible(people, id, now) {
                sum += model.annual_cost(people, id, now);
                n += 1.0;
            }
        }
        if n > 0.0 {
            // Medicare pays the share of allowed spending the program's cost sharing leaves.
            self.ffs_spend = sum / n * self.medicare_allowed_ratio() * self.price_level * (1.0 - self.p.medicare_coinsurance) * 0.9;
        }
        let ref_cost = if n > 0.0 { sum / n } else { self.p.cost_mean_annual_dollars };
        for k in 0..self.ma_plans.len() {
            let pid = self.ma_plans[k].product;
            if !self.products[pid.idx()].active { continue; }
            let (mut enrolled_cost, mut enrolled) = (0.0, 0.0);
            for id in people.alive_ids() {
                if people.coverage[id.idx()].iter().any(|h| h.product == pid && h.covers(now)) {
                    enrolled_cost += model.annual_cost(people, id, now);
                    enrolled += 1.0;
                }
            }
            let e = &mut self.products[pid.idx()].exp;
            e.roll();
            let years = e.last_member_months / 12.0;
            let prior = self.ffs_spend * self.p.seniors_ma_cost_prior;
            let cred = (years / 2000.0).min(1.0);
            let claims = if years > 0.0 { cred * e.last_claims / years + (1.0 - cred) * prior } else { prior };
            let bid = claims / (1.0 - self.p.seniors_ma_admin_ratio - self.p.seniors_ma_margin).max(0.3);
            let bench = self.ma_benchmark(0);
            let plan = &mut self.ma_plans[k];
            plan.bid = bid;
            plan.rebate = if bid < bench { self.p.seniors_ma_rebate_share * (bench - bid) } else { 0.0 };
            plan.premium = (bid - bench).max(0.0);
            plan.mean_cost = if enrolled > 0.0 { enrolled_cost / enrolled } else { ref_cost };
        }
    }

    /// Monthly capitation from Medicare to each Advantage plan for its enrollees, risk adjusted around the plan's average.
    pub(crate) fn ma_month(&mut self, people: &People, now: Month) {
        if self.ma_plans.is_empty() {
            return;
        }
        let model = self.expected.clone().expect("started");
        for k in 0..self.ma_plans.len() {
            let plan = self.ma_plans[k];
            if !self.products[plan.product.idx()].active { continue; }
            let pay_year = plan.bid.min(self.ma_benchmark(0)) + plan.rebate;
            let (mut cap, mut rebate_cost, mut lives) = (0.0, 0.0, 0.0);
            for id in people.alive_ids() {
                if !people.coverage[id.idx()].iter().any(|h| h.product == plan.product && h.covers(now)) {
                    continue;
                }
                let rel = model.annual_cost(people, id, now) / plan.mean_cost.max(1.0);
                let adj = (1.0 + self.p.seniors_ma_risk_adjust_r2 * (rel - 1.0)).clamp(0.3, 4.0);
                cap += pay_year / 12.0 * adj;
                rebate_cost += plan.rebate / 12.0;
                lives += 1.0;
            }
            if lives == 0.0 {
                continue;
            }
            let cap = money(cap);
            let rebate_cost = money(rebate_cost);
            self.credit_ent(plan.bearer, cap - rebate_cost);
            if let Some(b) = self.bearers.get_mut(&plan.bearer) {
                b.premium_ytd += cap;
            }
            self.gov.subsidy_month += cap;
            self.ledger.premiums_received += cap;
            self.ledger.premiums_from_government += cap;
            self.ledger.external_out += rebate_cost;
            let e = &mut self.products[plan.product.idx()].exp;
            e.premium += cap.dollars();
            e.member_months += lives;
        }
    }

    // ------------------------------------------------------------------ retiree offers

    /// Does the person's former employer offer retiree coverage? A stable draw that rises with income and falls by year.
    fn retiree_offer(&self, ctx: &Ctx, people: &People, person: PersonId) -> bool {
        if self.retiree_plan.is_none() {
            return false;
        }
        let years = (ctx.year().0 as f64 - self.p.seniors_retiree_base_year).max(0.0);
        let income = (self.fpl_ratio(people, person) / 3.0).clamp(0.2, 1.8);
        let p = self.p.seniors_retiree_offer_share * income * (1.0 - self.p.seniors_retiree_offer_decline).powf(years);
        u01(&ctx.seeds, StreamKind::Population, person.raw(), 0, salt::RETIREE_OFFER) < p
    }

    // ------------------------------------------------------------------ the choice

    /// Choose among the senior options (traditional alone, Medigap, retiree coverage, Advantage) and Part D, and apply it.
    pub(crate) fn senior_choose(&mut self, ctx: &mut Ctx, people: &mut People, id: PersonId, occasion: Occasion) {
        let now = ctx.month;
        let i = id.idx();
        if !self.holds_medicare(people, id, now) {
            return;
        }
        let first = !self.pc.senior_decided[i];
        self.pc.senior_decided[i] = true;
        // Still working with the employer's plan as the main coverage: Medicare is secondary and no supplement is shopped for.
        if matches!(self.pc.source[i], Source::Employer(_)) {
            self.drop_senior_plans(people, id, now, None);
            return;
        }
        let lit = people.health_literacy[i] as f64;
        let attend = first || self.initial_pass || occasion != Occasion::Open || u01(&ctx.seeds, StreamKind::Decision, id.raw(), now.0, salt::CHOICE_ATTEND) < self.p.choice_attention_base + self.p.choice_attention_literacy * lit;
        let current = self.current_senior(people, id, now);
        if !attend {
            return;
        }
        let dual = self.holds_medicaid(people, id, now);
        let unit0 = self.unit_of(people, id, now);
        let unit = self.single_unit(&unit0);
        let Some((_, base, mult)) = self.primary_program(people, id, now) else { return };
        let beta = 1.0 - self.p.choice_present_bias_weight * (1.0 - people.present_bias[i] as f64).clamp(0.0, 1.0) * 0.5;
        let mut scratch = Vec::with_capacity(32);
        let dual_scale = if dual { 0.0 } else { 1.0 };
        let mut opts: Vec<SOpt> = Vec::with_capacity(8);
        let trad_rc = self.risk_cost(&unit, None, Some((&base, mult)), &mut scratch) * dual_scale;
        opts.push(SOpt { pick: Pick::Traditional, premium: 0.0, cost: beta * trad_rc });
        let r = &unit.ratings[0];
        let region = unit.region;
        if !dual {
            // Medigap: the cheapest wraparound on sale, if the person may still buy one (or already holds one).
            let may_buy = first && people.age_years(id, now) <= self.p.seniors_medigap_open_age as u32 || self.initial_pass || matches!(current, Some(Pick::Medigap(_)));
            if may_buy {
                let mut best: Option<(ProductId, f64)> = None;
                for prod in self.products.iter().filter(|p| p.active && p.kind == ProductKind::Wraparound && p.segment == Segment::Individual && p.sold_in_region(region)) {
                    let held = matches!(current, Some(Pick::Medigap(h)) if h == prod.id);
                    if matches!(current, Some(Pick::Medigap(_))) && !held {
                        continue;
                    }
                    if let Some(prem) = self.premium_for(prod, r, people, id, now)
                        && best.is_none_or(|(_, b)| prem < b)
                    {
                        best = Some((prod.id, prem));
                    }
                }
                if let Some((pid, prem)) = best {
                    let prod = &self.products[pid.idx()];
                    let rc = self.risk_cost(&unit, Some((prod, Terms::from_spec(&prod.spec.cost_sharing, 1.0), 0.0)), Some((&base, mult)), &mut scratch);
                    opts.push(SOpt { pick: Pick::Medigap(pid), premium: prem, cost: prem + beta * rc });
                }
            }
            // Employer retiree coverage.
            if let Some(rp) = self.retiree_plan
                && self.retiree_offer(ctx, people, id)
                && let Some(gross) = self.premium_for(&self.products[rp.idx()], r, people, id, now)
            {
                let prem = gross * (1.0 - self.p.seniors_retiree_employer_share);
                let prod = &self.products[rp.idx()];
                let rc = self.risk_cost(&unit, Some((prod, Terms::from_spec(&prod.spec.cost_sharing, 1.0), 0.0)), Some((&base, mult)), &mut scratch);
                opts.push(SOpt { pick: Pick::Retiree(rp), premium: prem, cost: prem * (1.0 - unit.mtr * 0.0) + beta * rc });
            }
        }
        // Advantage plans.
        if self.program_active(PublicProgram::Medicare) {
            let ma_terms = self.ma_terms();
            let rc_ma = self.risk_cost(&unit, None, Some((&ma_terms, mult)), &mut scratch) * dual_scale;
            for (k, plan) in self.ma_plans.iter().enumerate() {
                if !self.products[plan.product.idx()].active || !self.products[plan.product.idx()].sold_in_region(region) {
                    continue;
                }
                let value = self.p.seniors_ma_benefit_value_share * plan.rebate * if dual { 0.5 } else { 1.0 };
                opts.push(SOpt { pick: Pick::Advantage(k), premium: plan.premium, cost: plan.premium + beta * rc_ma - value + self.p.seniors_ma_network_friction });
            }
        }
        // Frictions: noise that falls with literacy, and a cost of leaving the current plan.
        let noise_scale = self.p.choice_logit_scale * (1.2 - lit).max(0.2);
        let switch = self.p.choice_switch_cost * (0.5 + people.inertia[i] as f64);
        let mut best = 0usize;
        let mut best_u = f64::NEG_INFINITY;
        for (k, o) in opts.iter().enumerate() {
            let u = u01(&ctx.seeds, StreamKind::Decision, id.raw(), now.0, salt::CHOICE_NOISE + 400 + k as u32).clamp(1e-9, 1.0 - 1e-9);
            let mut util = -o.cost + noise_scale * -(-u.ln()).ln();
            if !self.initial_pass && !first && current.is_some() && current != Some(o.pick) {
                util -= switch;
            }
            if util > best_u {
                best_u = util;
                best = k;
            }
        }
        let chosen = &opts[best];
        let (pick, premium) = (chosen.pick, chosen.premium);
        self.drop_senior_plans(people, id, now, Some(pick));
        let through = now + 1;
        match pick {
            Pick::Traditional => {}
            Pick::Medigap(pid) | Pick::Retiree(pid) => {
                self.grant(people, id, pid, HolderRole::Primary, now, through);
                if let Some((_, annual)) = self.pc.addons[i].iter_mut().find(|(p, _)| *p == pid) {
                    *annual = money(premium);
                } else {
                    self.pc.addons[i].push((pid, money(premium)));
                    self.pc.class_seen[i] = people.risk_class[i];
                }
            }
            Pick::Advantage(k) => {
                let pid = self.ma_plans[k].product;
                self.grant(people, id, pid, HolderRole::Primary, now, through);
                self.update_advantage_premium(id, pid, premium);
            }
        }
        self.choose_part_d(ctx, people, id, pick, dual);
    }

    /// Drug coverage: inside Advantage or retiree coverage, otherwise a stand-alone plan for most (everyone on Medicaid).
    fn choose_part_d(&mut self, ctx: &Ctx, people: &mut People, id: PersonId, pick: Pick, dual: bool) {
        let Some(pd) = self.part_d else { return };
        let now = ctx.month;
        let want = match pick {
            Pick::Advantage(_) | Pick::Retiree(_) => false,
            _ if dual => true,
            _ => {
                let rel = self.model().annual_cost(people, id, now) / self.p.cost_mean_annual_dollars.max(1.0);
                let p = (self.p.seniors_partd_standalone_takeup + 0.2 * (rel - 1.0)).clamp(0.0, 1.0);
                u01(&ctx.seeds, StreamKind::Decision, id.raw(), now.year().0, salt::SENIOR_PDP) < p
            }
        };
        let held = people.coverage[id.idx()].iter().any(|h| h.product == pd && h.covers(now));
        if want && !held {
            self.grant(people, id, pd, HolderRole::Primary, now, now + 1);
        } else if !want && held {
            self.end_plan(people, id, pd);
        }
    }

    /// The plan the person holds now among the senior options.
    fn current_senior(&self, people: &People, id: PersonId, now: Month) -> Option<Pick> {
        for h in people.coverage[id.idx()].iter().filter(|h| h.start <= now && h.paid_through >= now && h.paid_through > h.start && self.products[h.product.idx()].active) {
            let p = &self.products[h.product.idx()];
            match p.kind {
                ProductKind::Wraparound => return Some(Pick::Medigap(p.id)),
                ProductKind::RetireeSupplement => return Some(Pick::Retiree(p.id)),
                ProductKind::MedicareAdvantage => return self.ma_plans.iter().position(|m| m.product == p.id).map(Pick::Advantage),
                _ => {}
            }
        }
        if self.pc.senior_decided[id.idx()] { Some(Pick::Traditional) } else { None }
    }

    /// End the senior supplements, Advantage and drug plans the person holds (except the one kept).
    fn drop_senior_plans(&mut self, people: &mut People, id: PersonId, now: Month, keep: Option<Pick>) {
        let held: Vec<ProductId> = people.coverage[id.idx()].iter()
            .filter(|h| h.start <= now && h.paid_through >= now && h.paid_through > h.start)
            .map(|h| h.product)
            .filter(|p| matches!(self.products[p.idx()].kind, ProductKind::Wraparound | ProductKind::RetireeSupplement | ProductKind::MedicareAdvantage))
            .collect();
        for pid in held {
            let kept = match keep {
                Some(Pick::Medigap(k) | Pick::Retiree(k)) => k == pid,
                Some(Pick::Advantage(k)) => self.ma_plans.get(k).is_some_and(|m| m.product == pid),
                _ => false,
            };
            if !kept {
                self.end_plan(people, id, pid);
                self.pc.addons[id.idx()].retain(|(p, _)| *p != pid);
            }
        }
    }

    fn single_unit(&self, unit: &crate::choice::Unit) -> crate::choice::Unit {
        crate::choice::Unit {
            head: unit.head,
            lives: smallvec::SmallVec::from_slice(&unit.lives[..1]),
            ratings: smallvec::SmallVec::from_slice(&unit.ratings[..1]),
            public_mec: smallvec::SmallVec::from_slice(&unit.public_mec[..1]),
            income: unit.income,
            assets: unit.assets,
            ratio: unit.ratio,
            exchange_ratio: unit.exchange_ratio,
            lambda: unit.lambda,
            cap_per_life: unit.cap_per_life * unit.lives.len() as f64,
            mtr: unit.mtr,
            region: unit.region,
            employer: unit.employer,
            tenure: unit.tenure,
            hours: unit.hours,
        }
    }

    fn update_advantage_premium(&mut self, id: PersonId, pid: ProductId, annual: f64) {
        let addons = &mut self.pc.addons[id.idx()];
        if annual <= 0.0 {
            addons.retain(|(p, _)| *p != pid);
        } else if let Some((_, amount)) = addons.iter_mut().find(|(p, _)| *p == pid) {
            *amount = money(annual);
        } else {
            addons.push((pid, money(annual)));
        }
    }

    /// Renew Advantage at the current bid even when an enrollee passively keeps the plan.
    /// Renew drug coverage for as long as Medicare entitlement holds.
    pub(crate) fn renew_senior_holdings(&mut self, people: &mut People, id: PersonId, now: Month, entitled: bool) {
        let next = now + 1;
        let mut plans: smallvec::SmallVec<[_; 8]> = self.ma_plans.iter().map(|m| (m.product, Some(m.premium))).collect();
        plans.extend(self.part_d.map(|pid| (pid, None)));
        for (pid, annual) in plans {
            if self.renewable(people, id, pid, now) {
                if entitled && self.products[pid.idx()].active {
                    if let Some(annual) = annual {
                        self.update_advantage_premium(id, pid, annual);
                    }
                    self.grant(people, id, pid, HolderRole::Primary, now, next);
                } else {
                    self.pc.addons[id.idx()].retain(|(p, _)| *p != pid);
                    self.end_plan(people, id, pid);
                }
            }
        }
    }

    // ------------------------------------------------------------------ Part D premium

    /// Part D premium withheld from a non-dual stand-alone enrollee each month.
    pub(crate) fn part_d_premium(&mut self, people: &mut People, id: PersonId, now: Month) {
        let Some(pd) = self.part_d else { return };
        let i = id.idx();
        if !people.coverage[i].iter().any(|h| h.product == pd && h.covers(now)) || self.holds_medicaid(people, id, now) {
            return;
        }
        let prem = money(self.p.seniors_partd_premium_monthly * self.cpi_level);
        let pay = people.assets[i].non_negative().min(prem);
        people.assets[i] -= pay;
        let rest = (prem - pay).min(people.income[i].non_negative());
        people.income[i] -= rest;
        self.gov.premium_rev_month += pay;
    }

    // ------------------------------------------------------------------ Medicaid long-term care

    /// Does the person qualify for Medicaid nursing-home coverage: a recent long-term-care need, assets at or under the
    /// limit, and income under the cap (or a state that lets the person spend down)?
    pub(crate) fn medicaid_ltc_eligible(&self, people: &People, person: PersonId, now: Month) -> bool {
        let i = person.idx();
        // A recent long-term-care claim, or (for needs that were forgone and so never reached a claim) a disability at
        // the level that qualifies a person for institutional care.
        let recent = self.pc.ltc_last.get(i).copied().flatten().is_some_and(|last| now.since(last) as f64 <= self.p.seniors_ltc_recent_months);
        let frail = people.age_years(person, now) >= 65 && people.disability[i] as f64 >= self.p.medicare_disability_threshold;
        if !recent && !frail {
            return false;
        }
        if people.assets[i].dollars() > self.p.medicaid_aged_disabled_asset_limit {
            return false;
        }
        let income = people.income[i].dollars();
        let spend_down = match self.seeds {
            Some(s) => u01(&s, StreamKind::Market, people.household[i].raw(), 2, salt::EXPANSION) < self.p.seniors_ltc_medically_needy_share,
            None => false,
        };
        income <= self.p.seniors_ltc_income_cap * self.cpi_level || spend_down
    }

    /// Patient liability on a Medicaid long-term-care claim: income above the personal-needs allowance, once per month.
    pub(crate) fn ltc_liability(&mut self, people: &People, person: PersonId, allowed: Money, now: Month) -> Money {
        let i = person.idx();
        let monthly = (people.income[i].dollars() - self.p.seniors_ltc_personal_needs * self.cpi_level).max(0.0) / 12.0;
        let (m, used) = self.pc.ltc_month[i];
        let used = if m == now.0 { used } else { Money::ZERO };
        let due = (money(monthly) - used).non_negative().min(allowed);
        self.pc.ltc_month[i] = (now.0, used + due);
        self.pc.ltc_liab[i] += due;
        due
    }
}
