//! Adjudication: how a booked episode is split among payers and the patient.
//!
//! For each payer, in coordination-of-benefits order, the allowed amount comes from network status, administered
//! schedules, reference prices and surprise-billing protection; cost sharing follows deductible, coinsurance, copay
//! and out-of-pocket-maximum accumulators that reset each plan year; secondary payers pay what the primary left
//! within the allowed amount (never more than they would have paid as primary). Private bearers can deny claims
//! (prior authorization, administrative denials, and, for dishonest bearers, valid claims), the patient can appeal,
//! and enforcement can catch the dishonest.
//!
//! The invariant (tested): `billed = private_paid + public_paid + patient_owes + written_off`.

use crate::Coverage;
use crate::state::{ClaimPayer, Source};
use crate::actuarial::Terms;
use crate::product::{Product, ProductKind, Segment, pays_bills};
use crate::util::{money, salt, u01};
use hs_core::care::{CareNeed, ServiceLine, Urgency};
use hs_core::contract::{Network, PaymentMode, Trigger};
use hs_core::ctx::Ctx;
use hs_core::ids::{EnterpriseId, PersonId, ProductId};
use hs_core::people::{HolderRole, People};
use hs_core::rng::{StreamKind, hash_combine};
use hs_core::units::{Money, Month};
use hs_market_api::{Adjudication, Booking, CareOffer, CoverageRef, Enterprises, PayerContext, PayerKey, PublicProgram};
use smallvec::SmallVec;

/// A holding in coordination-of-benefits order.

#[derive(Clone, Copy, Debug)]
pub(crate) struct Held {
    pub product: ProductId,
    pub order: u8,
}

/// Services that need prior authorization when the need is not an emergency.
fn needs_prior_auth(s: ServiceLine) -> bool {
    matches!(
        s,
        ServiceLine::Imaging
            | ServiceLine::InpatientSurgical
            | ServiceLine::OutpatientSurgery
            | ServiceLine::PharmacyBrand
            | ServiceLine::PharmacySpecialty
            | ServiceLine::OncologyChemo
            | ServiceLine::Rehab
    )
}

/// Lines whose Medicare cost sharing follows its own rules (skilled nursing days, home health, hospice).
fn is_post_acute_medicare(s: ServiceLine) -> bool {
    s.is_post_acute()
}

/// Hospital stays are Medicare Part A: a deductible per benefit period and no coinsurance in the first 60 days.
fn is_medicare_part_a(s: ServiceLine) -> bool {
    matches!(s, ServiceLine::InpatientMedical | ServiceLine::InpatientSurgical | ServiceLine::Maternity | ServiceLine::Neonatal)
}

/// The small, copyable facts about a product the claim path needs while it mutates state.
#[derive(Clone, Copy)]
pub(crate) struct PInfo {
    pub id: ProductId,
    pub kind: ProductKind,
    pub owner: crate::product::Owner,
    pub program: Option<PublicProgram>,
}

/// Advantage plans are paid by Medicare, so to providers and in the spending split they are Medicare.
fn effective_program(p: &Product) -> Option<PublicProgram> {
    p.program().or(if p.kind == ProductKind::MedicareAdvantage { Some(PublicProgram::Medicare) } else { None })
}

impl PInfo {
    pub(crate) fn of(p: &Product) -> PInfo {
        PInfo { id: p.id, kind: p.kind, owner: p.owner, program: effective_program(p) }
    }
    pub(crate) fn bearer(&self) -> Option<EnterpriseId> {
        match self.owner {
            crate::product::Owner::Bearer(e) | crate::product::Owner::Pool(e) => Some(e),
            _ => None,
        }
    }
}

struct Allowed {
    amount: Money,
    /// Provider writes this off (contractual or protected).
    written_off: Money,
    /// Patient owes this on top (balance bill, amount above a reference price).
    extra: Money,
    /// Cost sharing uses out-of-network rates.
    oon: bool,
}

impl Coverage {
    /// Active bill-paying holdings in coordination-of-benefits order (lower pays first).
    pub(crate) fn ordered_payers(&self, people: &People, person: PersonId, now: Month) -> SmallVec<[Held; 4]> {
        let employed_large = people
            .employer(person)
            .and_then(|e| self.employers.get(e.idx()))
            .is_some_and(|r| r.e.workforce.headcount as f64 >= self.p.esi_cobra_min_headcount);
        let has_employer_plan = people.active_holdings(person, now).any(|h| self.products[h.product.idx()].segment == Segment::Group);
        let mut v: SmallVec<[Held; 4]> = SmallVec::new();
        let in_ma = people.active_holdings(person, now).any(|h| self.products[h.product.idx()].kind == ProductKind::MedicareAdvantage);
        let mp = self.program_product(PublicProgram::Medicare);
        for h in people.active_holdings(person, now) {
            let prod = &self.products[h.product.idx()];
            if !pays_bills(prod.kind) {
                continue;
            }
            // An Advantage plan replaces traditional Medicare, its drug plan and any supplement.
            if in_ma && (h.product == mp || Some(h.product) == self.part_d || matches!(prod.kind, ProductKind::Wraparound | ProductKind::RetireeSupplement)) {
                continue;
            }
            let order = match prod.kind {
                ProductKind::Public(PublicProgram::UniversalCatastrophic) => 0,
                ProductKind::Public(PublicProgram::OtherDirect) => 1,
                ProductKind::Public(PublicProgram::Medicare) => {
                    if employed_large && has_employer_plan { 5 } else { 2 }
                }
                ProductKind::Public(PublicProgram::SinglePayer | PublicProgram::UniversalBasic) => 2,
                ProductKind::Public(PublicProgram::Medicaid) => 9,
                ProductKind::Public(PublicProgram::Backstop) => 10,
                ProductKind::MedicareAdvantage => 2,
                ProductKind::Wraparound | ProductKind::RetireeSupplement => 6,
                ProductKind::Sharing => 7,
                ProductKind::Lmo => 4,
                _ => {
                    if h.holder_role == HolderRole::Primary { 2 } else { 3 }
                }
            };
            v.push(Held { product: h.product, order });
        }
        v.sort_by_key(|h| (h.order, h.product.0));
        v
    }

    /// Cost-sharing terms and the primary-care copay (dollars) that apply to this person on this product.
    pub(crate) fn plan_terms(&self, people: &People, person: PersonId, prod: &Product) -> (Terms, f64) {
        if Some(prod.id) == self.part_d {
            return (self.part_d_terms(), 0.0);
        }
        if let Some(program) = prod.program() {
            let hh = people.household[person.idx()];
            return self.program_terms(program, self.fpl_ratio(people, person), people.household_income(hh));
        }
        let hh_income = people.household_income(people.household[person.idx()]).dollars();
        let scale = hh_income.max(0.0) / self.p.fin_median_income;
        let mut t = Terms::from_spec(&prod.spec.cost_sharing, scale);
        let csr = self.pc.csr[person.idx()];
        if csr > 0 && self.is_exchange_silver(prod) {
            let s = ((1.0 - csr as f64 / 100.0) / (1.0 - prod.av).max(0.01)).clamp(0.0, 1.0);
            t = t.scaled(s);
        }
        (t, prod.spec.cost_sharing.copay_primary.dollars())
    }

    /// Does the product cover this need at all? (For tests.)
    #[cfg(test)]
    pub(crate) fn covers_need_pub(&self, prod: &Product, need: &CareNeed) -> bool {
        self.covers_need(prod, need)
    }

    /// Does the product cover this need at all?
    fn covers_need(&self, prod: &Product, need: &CareNeed) -> bool {
        let s = &prod.spec.scope;
        if !s.services.is_empty() && !s.services.contains(&need.service) {
            return false;
        }
        // Supplements fill Medicare's gaps in medical care: no drugs (Part D) and no custodial care; Advantage plans
        // cover drugs but not custodial care.
        let drug = crate::seniors::is_drug(need.service);
        let custodial = need.service == ServiceLine::LongTermCare;
        match prod.kind {
            ProductKind::Wraparound if drug || custodial => return false,
            // Custodial care is not a benefit of private health insurance (employer, individual-market, Advantage,
            // supplements, ministries); only a public program can pay for it.
            k if custodial && !matches!(k, ProductKind::Public(_)) => return false,
            _ => {}
        }
        if need.service == ServiceLine::LongTermCare
            && matches!(prod.kind, ProductKind::Public(PublicProgram::SinglePayer | PublicProgram::UniversalBasic | PublicProgram::UniversalCatastrophic))
            && !self.pol.benefits.universal_long_term_care
        {
            return false;
        }
        if !s.conditions.is_empty() && need.condition.0 != 0 && !s.conditions.contains(&need.condition) {
            return false;
        }
        if prod.kind == ProductKind::Lmo {
            let c = &need.consequence_if_forgone;
            return c.added_mortality_hazard as f64 >= self.p.adj_lmo_function_hazard || c.added_disability as f64 >= self.p.adj_lmo_function_hazard;
        }
        true
    }

    /// The unit cap of a reference-pricing rule for this claim (per resource unit), if one applies.
    fn reference_cap(&self, prod: &Product, need: &CareNeed, region: usize) -> Option<Money> {
        let m = self.medicare_unit(need.service, region) * need.base_units as f64;
        if let PaymentMode::ReferencePrice { fraction } = prod.spec.payment {
            return Some(money(m * fraction as f64));
        }
        if self.pol.prices.reference_pricing && need.shoppable && prod.program().is_none() {
            return Some(money(m * self.p.adj_policy_reference_multiple));
        }
        None
    }

    fn allowed_amount(&self, prod: &Product, key: PayerKey, need: &CareNeed, offer: &CareOffer, billed: Money, region: usize) -> Allowed {
        if let Some(program) = effective_program(prod) {
            // A participating critical-access facility quotes its own cost-based Medicare amount.
            let facility_rate = if program == PublicProgram::Medicare && offer.medicare_cost_based
                && offer.in_network_for.contains(&key) { offer.price_for(key) } else { None };
            let cap = facility_rate.or_else(|| self.admin_price(program, need.service, region)
                .map(|u| money(u * need.base_units as f64)));
            let amount = cap.map_or(billed, |c| c.min(billed));
            return Allowed { amount, written_off: billed - amount, extra: Money::ZERO, oon: false };
        }
        let quoted = offer.price_for(key).unwrap_or(billed).min(billed);
        let open = matches!(prod.spec.scope.network, Network::Open);
        let in_net = open || offer.in_network_for.contains(&key) || prod.kind == ProductKind::Sharing;
        let mut a = Allowed { amount: quoted, written_off: billed - quoted, extra: Money::ZERO, oon: false };
        if !in_net {
            let protected = self.pol.prices.surprise_billing_protection && matches!(need.urgency, Urgency::Emergent);
            if protected {
                let qpa = self.snap.private_unit.get(region * ServiceLine::COUNT + need.service.index()).copied().unwrap_or(Money::ZERO);
                let qpa = if qpa.0 > 0 { qpa.mul_f64(need.base_units as f64) } else { billed.mul_f64(self.p.adj_oon_allowed_share) };
                a.amount = qpa.min(billed);
                a.written_off = billed - a.amount;
            } else {
                match prod.spec.scope.network {
                    Network::Broad => {
                        a.amount = billed.mul_f64(self.p.adj_oon_allowed_share);
                        a.extra = billed - a.amount;
                        a.written_off = Money::ZERO;
                        a.oon = true;
                    }
                    _ => {
                        // Narrow and exclusive networks pay nothing outside the network except emergencies.
                        a.amount = Money::ZERO;
                        a.extra = billed;
                        a.written_off = Money::ZERO;
                        a.oon = true;
                    }
                }
            }
        }
        if let Some(cap) = self.reference_cap(prod, need, region)
            && a.amount > cap {
                a.extra += a.amount - cap;
                a.amount = cap;
            }
        a
    }

    /// Member cost and deductible credit for one claim under a given schedule.
    fn member_bill(&self, terms: &Terms, copay: f64, allowed: Money, need: &CareNeed, oon: bool, paid: (Money, Money)) -> (Money, Money) {
        let (ded_paid, oop_paid) = paid;
        let ded_cap = money(terms.ded);
        let ded_rem = (ded_cap - ded_paid).non_negative();
        let preventive_free = self.pol.insurance.essential_benefits && need.urgency == Urgency::Preventive && self.p.adj_hdhp_preventive_free >= 0.5;
        let mut part_ded = Money::ZERO;
        let member = if preventive_free {
            Money::ZERO
        } else if copay > 0.0 && matches!(need.service, ServiceLine::PrimaryCare | ServiceLine::Telehealth) && !oon {
            money(copay * need.base_units.ceil().max(1.0) as f64).min(allowed)
        } else {
            part_ded = allowed.min(ded_rem);
            let coins = if oon { terms.coins.max(self.p.adj_oon_coinsurance_floor) } else { terms.coins };
            part_ded + (allowed - part_ded).mul_f64(coins)
        };
        let room = if terms.oop_max.is_finite() { (money(terms.oop_max) - oop_paid).non_negative() } else { Money::MAX };
        let member = member.min(room).min(allowed);
        (member, part_ded.min(member))
    }

    /// The member faces the variant. The standard schedule has its own year-to-date
    /// deductible and OOP maximum for reconciling the insurer's incremental liability.
    #[allow(clippy::too_many_arguments)]
    fn cost_share(&mut self, person: PersonId, product: ProductId, terms: &Terms, standard: Option<&Terms>,
                  copay: f64, allowed: Money, need: &CareNeed, oon: bool, year: u32) -> (Money, Money) {
        let paid = self.pc.accum_of(person, product, year);
        let (member, ded) = self.member_bill(terms, copay, allowed, need, oon, paid);
        let standard_bill = standard.map(|t| {
            let prior = self.pc.accum_mut(person, product, year);
            let paid = (prior.standard_ded, prior.standard_oop);
            self.member_bill(t, copay, allowed, need, oon, paid)
        });
        let a = self.pc.accum_mut(person, product, year);
        a.ded += ded;
        a.oop += member;
        if let Some((base_member, base_ded)) = standard_bill {
            a.standard_ded += base_ded;
            a.standard_oop += base_member;
            (member, base_member)
        } else {
            (member, member)
        }
    }

    /// The claim settlement already includes the member benefit. Only its financing
    /// changes here. A later claim can offset an earlier reduction as deductibles fill.
    fn reconcile_csr(&mut self, plan: PInfo, difference: Money) {
        if difference == Money::ZERO { return; }
        let Some(b) = plan.bearer() else { return; };
        // A capitated provider already receives the contracted PMPM for standard
        // benefits. The issuer finances the additional member cost it waives.
        if plan.kind == ProductKind::Capitated {
            self.products[plan.id.idx()].exp.claims += difference.dollars();
            self.bearers.get_mut(&b).expect("registered exchange issuer").claims_ytd += difference;
            self.ledger.private_claims += difference;
            self.credit_ent(b, -difference);
        }
        let exp = &mut self.products[plan.id.idx()].exp;
        exp.csr_cost += difference.dollars();
        if self.pol.benefits.reimburse_exchange_cost_sharing {
            exp.csr_received += difference.dollars();
            self.gov.subsidy_month += difference;
            self.ledger.csr_reimbursements += difference;
            self.bearers.get_mut(&b).expect("registered exchange issuer").csr_received_ytd += difference;
            self.credit_ent(b, difference);
        }
    }

    /// Denial machinery for a private bearer's claim. Returns `(denied, extra admin cost, consumer time)`.
    #[allow(clippy::too_many_arguments)]
    fn denial(&mut self, ctx: &Ctx, ents: &Enterprises, people: &People, need: &CareNeed, bearer: Option<EnterpriseId>, plan_pay: Money, admin: &mut Money, time: &mut Money) -> bool {
        if plan_pay <= Money::ZERO {
            return false;
        }
        let key = hash_combine(need.person.raw(), need.episode_id.0 ^ ((need.service.index() as u64) << 56));
        let u = |k: u32| u01(&ctx.seeds, StreamKind::Market, key, ctx.month.0, salt::DENIAL + k);
        let tv = self.hot_time_value();
        let mut initial = false;
        let mut administrative = true;
        if self.p.adj_pa_services >= 0.5 && needs_prior_auth(need.service) && need.urgency != Urgency::Emergent && u(1) < self.p.adj_prior_auth_prob {
            *admin += money(self.p.adj_prior_auth_admin_cost);
            *time += tv.mul_f64(self.p.adj_prior_auth_hours);
            if u(2) < self.p.adj_prior_auth_denial {
                initial = true;
            }
        }
        if u(3) < self.p.adj_honest_denial_rate {
            initial = true;
        }
        if let Some(b) = bearer {
            let honesty = ents.get(b).conduct.honesty as f64;
            if u(4) >= honesty {
                // A valid claim is denied dishonestly; enforcement may catch it.
                if u(5) < self.pol.consumer.fraud_enforcement as f64 * self.p.rating_dishonesty_catch_scale {
                    self.record_catch(ctx, b, plan_pay);
                    return false;
                }
                initial = true;
                administrative = false;
            }
        }
        if !initial {
            return false;
        }
        if administrative && u(6) < self.p.adj_resubmission_success {
            return false;
        }
        let lit = people.health_literacy[need.person.idx()] as f64;
        if u(7) < self.p.adj_appeal_base + self.p.adj_appeal_literacy * lit {
            *time += tv.mul_f64(self.p.adj_appeal_hours);
            if u(8) < self.p.adj_appeal_success {
                return false;
            }
        }
        true
    }

    fn record_catch(&mut self, ctx: &Ctx, b: EnterpriseId, claim: Money) {
        let fine = claim.mul_f64(self.p.adj_fraud_fine_multiple);
        self.credit_ent(b, -fine);
        self.gov.fines_month += fine;
        self.ledger.fines += fine;
        if let Some(bear) = self.bearers.get_mut(&b) {
            bear.caught = bear.caught.saturating_add(1);
        }
        let _ = ctx;
    }

    /// Time value per hour in cents.
    pub(crate) fn hot_time_value(&self) -> Money {
        money(self.p.adj_time_value)
    }

    /// Queue a change of an enterprise's capital, applied at the end of the month (adjudication only reads `Enterprises`).
    pub(crate) fn credit_ent(&mut self, e: EnterpriseId, m: Money) {
        *self.pending_capital.entry(e).or_insert(Money::ZERO) += m;
    }

    /// Admin cost multiplier from payer fragmentation in the region.
    fn frag_multiplier(&self, region: usize) -> f64 {
        let n = self.payers_region.get(region).copied().unwrap_or(1).max(1) as f64;
        1.0 + self.p.adj_fragmentation_elasticity * n.ln()
    }

    // ------------------------------------------------------------------ payer context

    /// How a person could pay for a need right now.
    pub(crate) fn payer_context_impl(&self, people: &People, person: PersonId, now: Month) -> PayerContext {
        let year = now.year().0;
        let mut coverage: SmallVec<[CoverageRef; 3]> = SmallVec::new();
        for h in self.ordered_payers(people, person, now) {
            let prod = &self.products[h.product.idx()];
            let (terms, _) = self.plan_terms(people, person, prod);
            let (ded_paid, oop_paid) = self.pc.accum_of(person, h.product, year);
            let covers: SmallVec<[ServiceLine; 8]> =
                if prod.spec.scope.services.is_empty() { ServiceLine::ALL.iter().copied().collect() } else { prod.spec.scope.services.iter().copied().collect() };
            let payer = match effective_program(prod) {
                Some(p) => PayerKey::Public(p),
                None => PayerKey::Product(prod.id),
            };
            let mut covers = covers;
            if covers.contains(&ServiceLine::Dental) && !self.dental_benefit(prod, person, people.age_years(person, now), year) {
                covers.retain(|s| *s != ServiceLine::Dental);
            }
            // The drug plan joins the Medicare entry (same payer to providers) instead of listing it twice.
            if Some(prod.id) == self.part_d
                && let Some(c) = coverage.iter_mut().find(|c| c.payer == payer)
            {
                for s in covers.iter() {
                    if !c.covers.contains(s) {
                        c.covers.push(*s);
                    }
                }
                continue;
            }
            coverage.push(CoverageRef {
                payer,
                risk_bearer: prod.risk_bearer(),
                order: h.order,
                deductible_remaining: (money(terms.ded) - ded_paid).non_negative(),
                oop_remaining: if terms.oop_max.is_finite() { Some((money(terms.oop_max) - oop_paid).non_negative()) } else { None },
                covers,
                has_network: !matches!(prod.spec.scope.network, Network::Open) && prod.program().is_none_or(|p| p == PublicProgram::UniversalBasic),
            });
        }
        PayerContext {
            person,
            region: people.region[person.idx()],
            coverage,
            liquidity: self.liquidity(people, person, now),
            charity_eligible: self.charity_eligible(people, person),
            advisor: self.pc.advisor.get(person.idx()).copied().flatten(),
        }
    }

    // ------------------------------------------------------------------ the main routine

    /// Adjudicate a booked episode (see the module docs).
    pub(crate) fn adjudicate_impl(&mut self, ctx: &mut Ctx, people: &People, ents: &Enterprises, need: &CareNeed, offer: &CareOffer, booking: &Booking) -> Adjudication {
        let now = ctx.month;
        let year = now.year().0;
        let person = need.person;
        self.pc.ensure(people.len());
        let mut out = Adjudication {
            allowed: Money::ZERO,
            private_paid: Money::ZERO,
            public_paid: Money::ZERO,
            medicaid_paid: Money::ZERO,
            patient_owes: Money::ZERO,
            written_off: Money::ZERO,
            denied: false,
            product: None,
            payer_admin: Money::ZERO,
        };
        if !booking.delivered {
            return out;
        }
        self.stat_year.claims += 1;
        let billed = booking.billed.non_negative();
        let region = (offer.region.idx()).min(self.n_regions - 1);
        if need.service == ServiceLine::Dental {
            return self.adjudicate_dental(ctx, people, need, offer, billed, region, out);
        }
        let mut held = self.ordered_payers(people, person, now);
        // The state may cover maternity care retroactively. An existing private payer
        // remains liable first, including when Medicaid covers the residual cost sharing.
        if matches!(need.service, ServiceLine::Maternity | ServiceLine::Neonatal) && self.medicaid_on() {
            let medicaid = self.program_product(PublicProgram::Medicaid);
            let household = people.household[person.idx()];
            let limit = self.history.map_or(self.p.medicaid_pregnancy_fpl * (1.0 - self.squeeze),
                |h| h.limits(people.households.residence(household), now).0.maternity);
            let family_size = people.living_members(household).count() + usize::from(need.service == ServiceLine::Maternity);
            let qualifies = people.household_income(household).dollars() <= limit * self.fpl(family_size);
            if qualifies && !held.iter().any(|h| h.product == medicaid)
                && (held.is_empty() || self.medicaid_takes_up(ctx, people, person, year + 7000)) {
                held.push(Held { product: medicaid, order: 9 });
                held.sort_by_key(|h| (h.order, h.product.0));
            }
        }
        let mut time = Money::ZERO;
        let mut cs_resp = Money::ZERO;
        let mut extra = Money::ZERO;
        let mut wo = Money::ZERO;
        let mut primary_allowed: Option<Money> = None;
        let mut total_paid = Money::ZERO;
        let frag = self.frag_multiplier(region);
        let medicaid_holder = held.iter().any(|h| matches!(self.products[h.product.idx()].kind, ProductKind::Public(PublicProgram::Medicaid)));
        for h in held.iter() {
            let idx = h.product.idx();
            if !self.covers_need(&self.products[idx], need) {
                continue;
            }
            let pi = PInfo::of(&self.products[idx]);
            let key = match pi.program {
                Some(p) => PayerKey::Public(p),
                None => PayerKey::Product(pi.id),
            };
            let (terms, copay) = self.plan_terms(people, person, &self.products[idx]);
            let silver = self.is_exchange_silver(&self.products[idx]);
            let csr = silver && self.pc.csr[person.idx()] > 0;
            let standard = silver.then(|| {
                if !csr { return terms; }
                let income = people.household_income(people.household[person.idx()]).dollars().max(0.0);
                Terms::from_spec(&self.products[idx].spec.cost_sharing, income / self.p.fin_median_income)
            });
            // Sharing ministries pay a share of what is left after insurance, at their discretion.
            if pi.kind == ProductKind::Sharing {
                if let Some(a0) = primary_allowed {
                    let pay = self.sharing_pay(ctx, ents, people, idx, need, cs_resp.min(a0));
                    if pay > Money::ZERO {
                        cs_resp -= pay;
                        out.private_paid += pay;
                        total_paid += pay;
                        out.product.get_or_insert(pi.id);
                        self.products[idx].exp.claims += pay.dollars();
                    }
                } else {
                    let a = self.allowed_amount(&self.products[idx], key, need, offer, billed, region);
                    let pay = self.sharing_pay(ctx, ents, people, idx, need, a.amount);
                    primary_allowed = Some(a.amount);
                    cs_resp = a.amount - pay;
                    extra += a.extra;
                    wo += a.written_off;
                    out.allowed = a.amount;
                    out.private_paid += pay;
                    total_paid += pay;
                    out.product = Some(pi.id);
                    self.products[idx].exp.claims += pay.dollars();
                }
                continue;
            }
            match primary_allowed {
                None => {
                    let a = self.allowed_amount(&self.products[idx], key, need, offer, billed, region);
                    if a.amount.is_zero() && a.extra == billed && billed > Money::ZERO {
                        // Not covered here (outside an exclusive network); the next payer may still be primary.
                        continue;
                    }
                    let (mut member, standard_member) = if pi.program == Some(PublicProgram::Medicare) && is_post_acute_medicare(need.service) {
                        (self.medicare_post_acute_member(need, a.amount), Money::ZERO)
                    } else if pi.program == Some(PublicProgram::Medicare) && is_medicare_part_a(need.service) {
                        (a.amount.min(money(self.p.medicare_part_a_deductible * self.cpi_level)), Money::ZERO)
                    } else {
                        self.cost_share(person, pi.id, &terms, standard.as_ref(), copay, a.amount, need, a.oon, year)
                    };
                    // Medicaid nursing-home care: the resident's income above the personal-needs allowance goes to the cost
                    // of care. Home and community care under a waiver carries no such liability.
                    if pi.program == Some(PublicProgram::Medicaid) && need.service == ServiceLine::LongTermCare {
                        member = if need.base_units as f64 >= self.p.seniors_ltc_facility_days { self.ltc_liability(people, person, a.amount, now) } else { Money::ZERO };
                    }
                    let mut plan_pay = a.amount - member;
                    let mut admin = money(self.p.adj_claim_admin_cost * frag);
                    if pi.kind == ProductKind::MedicareAdvantage {
                        admin = plan_pay.mul_f64(self.p.seniors_ma_admin_ratio / (1.0 - self.p.seniors_ma_admin_ratio));
                        if self.denial(ctx, ents, people, need, pi.bearer(), plan_pay, &mut admin, &mut time) {
                            out.denied = true;
                            self.stat_year.denied += 1;
                            extra += plan_pay;
                            plan_pay = Money::ZERO;
                        }
                    } else if let Some(pr) = pi.program {
                        admin = plan_pay.mul_f64(self.program_admin_ratio(pr));
                    } else if self.denial(ctx, ents, people, need, pi.bearer(), plan_pay, &mut admin, &mut time) {
                        out.denied = true;
                        self.stat_year.denied += 1;
                        extra += plan_pay;
                        plan_pay = Money::ZERO;
                    }
                    primary_allowed = Some(a.amount);
                    cs_resp = member;
                    extra += a.extra;
                    wo += a.written_off;
                    out.allowed = a.amount;
                    out.product = Some(self.reported_product(&pi));
                    out.payer_admin += admin;
                    if csr && plan_pay == a.amount - member {
                        self.reconcile_csr(pi, standard_member - member);
                    }
                    self.book_payment(ctx, pi, plan_pay, admin, person);
                    self.note_payment(&mut out, pi, plan_pay);
                    total_paid += plan_pay;
                }
                Some(a0) => {
                    if cs_resp <= Money::ZERO {
                        // Still advance accumulators as if primary so deductibles progress.
                        let _ = self.cost_share(person, pi.id, &terms, standard.as_ref(), copay, a0, need, false, year);
                        continue;
                    }
                    let own = self.allowed_amount(&self.products[idx], key, need, offer, billed, region);
                    let a2 = a0.min(if own.amount.is_zero() { a0 } else { own.amount });
                    let (member2, standard_member) = if pi.program == Some(PublicProgram::Medicare) && is_medicare_part_a(need.service) {
                        (a2.min(money(self.p.medicare_part_a_deductible * self.cpi_level)), Money::ZERO)
                    } else {
                        self.cost_share(person, pi.id, &terms, standard.as_ref(), copay, a2, need, false, year)
                    };
                    let would_pay = a2 - member2;
                    let mut pay = cs_resp.min(would_pay);
                    if let Some(pr) = pi.program {
                        if pr == PublicProgram::Medicaid {
                            // Lesser-of: Medicaid pays up to its own rate less what others paid.
                            pay = pay.min((a2 - total_paid).non_negative());
                        }
                        let admin = pay.mul_f64(self.program_admin_ratio(pr));
                        out.payer_admin += admin;
                        self.book_payment(ctx, pi, pay, admin, person);
                        self.note_payment(&mut out, pi, pay);
                    } else {
                        let mut admin = money(self.p.adj_claim_admin_cost * frag * 0.5);
                        if self.denial(ctx, ents, people, need, pi.bearer(), pay, &mut admin, &mut time) {
                            out.denied = true;
                            self.stat_year.denied += 1;
                            pay = Money::ZERO;
                        }
                        out.payer_admin += admin;
                        self.book_payment(ctx, pi, pay, admin, person);
                        self.note_payment(&mut out, pi, pay);
                    }
                    if csr && pay == cs_resp.min(would_pay) {
                        self.reconcile_csr(pi, pay - cs_resp.min(a2 - standard_member));
                    }
                    cs_resp -= pay;
                    total_paid += pay;
                }
            }
        }
        if primary_allowed.is_none() {
            // Uninsured, or only cash-type or unusable coverage: the patient owes the whole bill.
            out.allowed = billed;
            cs_resp = billed;
            extra = Money::ZERO;
            wo = Money::ZERO;
        }
        // Providers cannot bill Medicaid enrollees for the rest of the allowed amount.
        if medicaid_holder && primary_allowed.is_some() && need.service != ServiceLine::LongTermCare {
            wo += cs_resp;
            cs_resp = Money::ZERO;
        }
        // Restricted accounts pay what is left of the patient's share (health-status payouts, then backstop funds).
        let i = person.idx();
        if cs_resp > Money::ZERO {
            let bs = self.pc.backstop_acct[i];
            if bs > Money::ZERO && self.program_active(PublicProgram::Backstop) {
                let pay = bs.min(cs_resp);
                self.pc.backstop_acct[i] -= pay;
                cs_resp -= pay;
                out.public_paid += pay;
                self.ledger.public_claims += pay;
                self.gov.claims_month += Money::ZERO;
            }
            let acct = self.pc.status_acct[i];
            if acct > Money::ZERO {
                let pay = acct.min(cs_resp);
                self.pc.status_acct[i] -= pay;
                cs_resp -= pay;
                out.private_paid += pay;
            }
        }
        self.pay_indemnity(ctx, people, need);
        // Everything the person is told they owe, with the reported split.
        out.patient_owes = cs_resp + extra;
        out.written_off = wo;
        out.allowed = out.allowed.min(billed);
        debug_assert_eq!(out.private_paid + out.public_paid + out.patient_owes + out.written_off, billed, "adjudication must conserve the bill");
        self.pc.time_pending[i] += time;
        out
    }

    /// The product a claim is reported under: Advantage plans report as Medicare, which pays for them.
    fn reported_product(&self, pi: &PInfo) -> ProductId {
        if pi.kind == ProductKind::MedicareAdvantage { self.program_product(PublicProgram::Medicare) } else { pi.id }
    }

    fn note_payment(&mut self, out: &mut Adjudication, prod: PInfo, pay: Money) {
        if prod.program.is_some() {
            out.public_paid += pay;
            if prod.program == Some(PublicProgram::Medicaid) {
                out.medicaid_paid += pay;
            }
        } else {
            out.private_paid += pay;
        }
    }

    /// Book a payment on a product's and a bearer's books.
    fn book_payment(&mut self, ctx: &Ctx, prod: PInfo, pay: Money, admin: Money, person: PersonId) {
        let pi = prod.id.idx();
        self.products[pi].exp.admin += admin.dollars();
        if prod.program.is_some() && prod.kind != ProductKind::MedicareAdvantage {
            self.products[pi].exp.claims += pay.dollars();
            self.gov.claims_month += pay;
            self.gov.admin_month += admin;
            self.ledger.public_claims += pay;
            return;
        }
        match prod.owner {
            crate::product::Owner::Bearer(b) => {
                if let Some(bear) = self.bearers.get_mut(&b) {
                    bear.admin_ytd += admin;
                    bear.claim_admin_m += admin;
                }
                // Capitated products cost the insurer the monthly capitation, booked monthly, not the claim.
                if prod.kind != ProductKind::Capitated {
                    self.products[pi].exp.claims += pay.dollars();
                    if prod.kind == ProductKind::MedicareAdvantage {
                        self.ledger.public_claims += pay;
                    } else {
                        self.ledger.private_claims += pay;
                    }
                    if let Some(bear) = self.bearers.get_mut(&b) {
                        bear.claims_ytd += pay;
                        bear.claims_n = bear.claims_n.saturating_add(1);
                    }
                    self.credit_ent(b, -(pay + admin));
                    if prod.kind != ProductKind::MedicareAdvantage {
                        self.reinsure(ctx, b, pay, person);
                    }
                } else {
                    self.credit_ent(b, -admin);
                }
            }
            crate::product::Owner::SelfFunded => {
                self.products[pi].exp.claims += pay.dollars();
                self.ledger.private_claims += pay;
                self.self_funded_claim(ctx, person, pay);
            }
            _ => {}
        }
    }

    /// Sharing ministry payment on a request, with the ministry's rules and conduct.
    fn sharing_pay(&mut self, ctx: &Ctx, ents: &Enterprises, people: &People, idx: usize, need: &CareNeed, amount: Money) -> Money {
        let Some(b) = self.products[idx].risk_bearer() else { return Money::ZERO };
        let Some(pool) = self.pools.get(&b).map(|p| (p.rules.clone(), p.product)) else { return Money::ZERO };
        let rules = pool.0;
        let key = hash_combine(need.person.raw(), need.episode_id.0);
        let u = |k: u32| u01(&ctx.seeds, StreamKind::Market, key, ctx.month.0, salt::SHARING_PAY + k);
        if let Some(p) = self.pools.get_mut(&b) {
            p.requests_ytd += 1;
        }
        // Pre-existing conditions are excluded for the first three years of membership (proxy: high risk class at joining).
        let joined = self.pc.joined_class[need.person.idx()];
        let preexisting = rules.excludes_preexisting && joined as f64 >= self.p.choice_high_cost_class && need.condition.0 != 0;
        let honesty = ents.get(b).conduct.honesty as f64;
        let promised = rules.promised_share_paid as f64;
        let pays = !preexisting && u(1) < promised && u(2) < honesty.clamp(0.0, 1.0);
        let _ = people;
        if !pays {
            if let Some(p) = self.pools.get_mut(&b) {
                p.denied_ytd += 1;
            }
            return Money::ZERO;
        }
        let cap = rules.max_grant.unwrap_or(Money::MAX);
        let funds = (ents.get(b).capital + self.pending_capital.get(&b).copied().unwrap_or(Money::ZERO)).non_negative();
        let pay = amount.min(cap).min(funds);
        if pay > Money::ZERO {
            self.credit_ent(b, -pay);
            self.ledger.private_claims += pay;
            if let Some(p) = self.pools.get_mut(&b) {
                p.paid_ytd += pay;
            }
        }
        pay
    }

    /// Reinsurance: the bearer's annual claims for one person above the attachment point are recovered.
    fn reinsure(&mut self, ctx: &Ctx, bearer: EnterpriseId, pay: Money, person: PersonId) {
        let Some(r) = self.bearers.get(&bearer).and_then(|b| b.reinsurer) else { return };
        let attach = money(self.p.rating_reinsurance_attachment * self.price_level);
        let excess = self.pc.claim_excess(person, ClaimPayer::Carrier(bearer), ctx.year().0, pay, attach);
        if excess > Money::ZERO {
            self.credit_ent(r, -excess);
            self.credit_ent(bearer, excess);
            if let Some(b) = self.bearers.get_mut(&bearer) {
                b.reins_recovered_ytd += excess;
            }
        }
    }

    /// Charge the sponsoring employer for a covered member, including dependents and former employees on COBRA.
    fn self_funded_claim(&mut self, ctx: &Ctx, person: PersonId, pay: Money) {
        let holder = match self.pc.source[person.idx()] {
            Source::Dependent(head) => head,
            _ => person,
        };
        let Some(e) = self.pc.source[holder.idx()].employer_id() else { return };
        let Some(rec) = self.employers.get_mut(e.idx()) else { return };
        let stop_loss = match rec.e.funding {
            hs_core::employer::Funding::SelfFunded { stop_loss: Some(sl), attachment_point, .. } => Some((sl, attachment_point)),
            _ => None,
        };
        let stop_paid = stop_loss.map_or(Money::ZERO, |(_, attach)| {
            self.pc.claim_excess(person, ClaimPayer::Employer(e), ctx.year().0, pay, attach)
        });
        let own = pay - stop_paid;
        rec.claims_ytd += own;
        rec.e.finances.cash -= own;
        rec.e.finances.health_cost_ytd += own;
        self.pending_employer_cost += own;
        if let Some((sl, _)) = stop_loss && stop_paid > Money::ZERO {
            self.credit_ent(sl, -stop_paid);
        }
    }

    /// Cash indemnity: pays the member once per episode when the trigger is a medical bill.
    fn pay_indemnity(&mut self, ctx: &Ctx, people: &People, need: &CareNeed) {
        let person = need.person;
        let i = person.idx();
        let eps = need.episode_id.0.wrapping_add(1);
        let episode_paid = self.pc.indem_episode[i] == eps && self.p.adj_indemnity_per_episode >= 0.5;
        let mut total = Money::ZERO;
        let mut payers: SmallVec<[(EnterpriseId, Money); 2]> = SmallVec::new();
        let mut first_dx: SmallVec<[ProductId; 2]> = SmallVec::new();
        for h in people.active_holdings(person, ctx.month) {
            let prod = &self.products[h.product.idx()];
            if prod.kind != ProductKind::CashIndemnity {
                continue;
            }
            let pays = match &prod.spec.trigger {
                Trigger::MedicalBill => !episode_paid,
                // Critical-illness style: pays once, on the first diagnosis of a listed condition.
                Trigger::Diagnosis { conditions } => {
                    let hit = need.condition != hs_core::care::ConditionCode::NONE && conditions.contains(&need.condition) && !self.dx_paid.contains(&(person, h.product));
                    if hit {
                        first_dx.push(h.product);
                    }
                    hit
                }
                _ => false,
            };
            if !pays {
                continue;
            }
            if let PaymentMode::CashIndemnity { amount } = prod.spec.payment
                && let crate::product::Owner::Bearer(b) = prod.owner
            {
                total += amount;
                payers.push((b, amount));
            }
        }
        for p in first_dx {
            self.dx_paid.insert((person, p));
        }
        if total > Money::ZERO {
            self.pc.indem_episode[i] = eps;
            self.pc.cash_pending[i] += total;
            self.ledger.member_cash += total;
            for (b, amt) in payers {
                self.credit_ent(b, -amt);
                if let Some(bear) = self.bearers.get_mut(&b) {
                    bear.claims_ytd += amt;
                }
            }
        }
    }

    /// Remember dialysis (for Medicare ESRD entitlement).
    pub(crate) fn note_condition(&mut self, need: &CareNeed, now: Month) {
        if need.service == ServiceLine::Dialysis && self.pc.esrd_since[need.person.idx()].is_none() {
            self.pc.esrd_since[need.person.idx()] = Some(now);
        }
        if need.service == ServiceLine::LongTermCare {
            self.pc.ltc_last.resize(self.pc.ltc_last.len().max(need.person.idx() + 1), None);
            self.pc.ltc_last[need.person.idx()] = Some(now);
        }
    }
}

// ---------------------------------------------------------------------- post-acute and dental care

impl Coverage {
    /// What a Medicare patient owes for skilled nursing (days 1 to 20 free, copayment on days 21 to 100, nothing
    /// after day 100), home health and hospice (no cost sharing).
    fn medicare_post_acute_member(&self, need: &CareNeed, allowed: Money) -> Money {
        match need.service {
            ServiceLine::SkilledNursing => {
                let days = (need.base_units as f64).max(1.0);
                let per_day = allowed.dollars() / days;
                let covered = days.min(self.p.snf_covered_days);
                let copay_days = (covered - self.p.snf_free_days).max(0.0);
                money(copay_days * self.p.snf_copay_day.min(per_day) + (days - covered) * per_day).min(allowed)
            }
            _ => Money::ZERO,
        }
    }

    /// The share of the allowed amount of a dental claim of `tier` (1 preventive, 2 basic, 3 major) that this
    /// product pays for this person; zero if the product has no dental benefit for them.
    fn dental_share(&self, prod: &Product, person: PersonId, age: u32, tier: u8, year: u32) -> f64 {
        let b = &self.pol.benefits;
        let tier = tier.clamp(1, 3);
        let draw = |k: u32| self.seeds.map_or(1.0, |s| u01(&s, StreamKind::Decision, person.raw(), year, salt::DENTAL + k));
        let private = |rider: f64, k: u32| {
            if draw(k) < rider { [1.0, 1.0 - self.p.dental_coins_basic, 1.0 - self.p.dental_coins_major][tier as usize - 1] } else { 0.0 }
        };
        match prod.kind {
            ProductKind::Public(PublicProgram::Medicaid) => {
                if age < 21 || (b.medicaid_adult_dental && tier <= 2) {
                    1.0
                } else {
                    0.0
                }
            }
            ProductKind::Public(PublicProgram::Medicare) => {
                if !b.medicare_dental {
                    0.0
                } else {
                    [1.0, 1.0 - self.p.dental_coins_basic, self.p.dental_public_coins_major][tier as usize - 1]
                }
            }
            ProductKind::Public(PublicProgram::SinglePayer | PublicProgram::UniversalBasic | PublicProgram::UniversalCatastrophic) => {
                if b.universal_dental {
                    1.0
                } else {
                    0.0
                }
            }
            ProductKind::Public(_) => 0.0,
            ProductKind::MedicareAdvantage => private(self.p.dental_rider_ma, 1),
            ProductKind::RetireeSupplement => private(self.p.dental_rider_retiree, 2),
            ProductKind::MajorMedical | ProductKind::Catastrophic | ProductKind::Hdhp | ProductKind::Capitated | ProductKind::ReferencePriced => match prod.segment {
                Segment::Group => private(self.p.dental_rider_esi, 3),
                Segment::Individual => private(self.p.dental_rider_individual, 4),
                Segment::Public => 0.0,
            },
            _ => 0.0,
        }
    }

    /// Does this product pay anything toward dental care for this person?
    fn dental_benefit(&self, prod: &Product, person: PersonId, age: u32, year: u32) -> bool {
        (1..=3u8).any(|t| self.dental_share(prod, person, age, t, year) > 0.0)
    }

    /// A dental claim. Dental benefits are not part of the medical plan's deductible: each payer that has a dental
    /// benefit pays its share by tier (preventive in full, basic and major with coinsurance), private plans stop at
    /// the annual maximum, and a stand-alone dental plan (claims paid outside the modelled insurers, premiums not
    /// charged) covers some people with no other dental benefit.
    #[allow(clippy::too_many_arguments)]
    fn adjudicate_dental(&mut self, ctx: &mut Ctx, people: &People, need: &CareNeed, offer: &CareOffer, billed: Money, region: usize, mut out: Adjudication) -> Adjudication {
        let now = ctx.month;
        let year = now.year().0;
        let person = need.person;
        let i = person.idx();
        let age = people.age_years(person, now);
        let tier = need.condition.dental_tier().max(1);
        let held = self.ordered_payers(people, person, now);
        let (cy, cp) = self.pc.dental_paid[i];
        let mut max_left = if cy as u32 == year { (self.p.dental_annual_max - cp as f64).max(0.0) } else { self.p.dental_annual_max };
        let max_start = max_left;
        let frag = self.frag_multiplier(region);
        let mut cs = Money::ZERO;
        let mut extra = Money::ZERO;
        let mut wo = Money::ZERO;
        let mut primary: Option<Money> = None;
        let mut medicaid_paid = false;
        for h in held.iter() {
            let idx = h.product.idx();
            let share = self.dental_share(&self.products[idx], person, age, tier, year);
            if share <= 0.0 {
                continue;
            }
            let pi = PInfo::of(&self.products[idx]);
            let capped = self.products[idx].program().is_none();
            let key = match pi.program {
                Some(p) => PayerKey::Public(p),
                None => PayerKey::Product(pi.id),
            };
            let pay = match primary {
                None => {
                    let mut a = self.allowed_amount(&self.products[idx], key, need, offer, billed, region);
                    if a.amount.is_zero() && a.extra == billed && billed > Money::ZERO {
                        continue;
                    }
                    // Plan holders see the dentist's network fee schedule even where no price was negotiated.
                    if capped && a.extra.is_zero() && a.written_off.is_zero() {
                        a.amount = billed.mul_f64(1.0 - self.p.dental_network_discount);
                        a.written_off = billed - a.amount;
                    }
                    let mut pay = a.amount.mul_f64(share);
                    if capped {
                        pay = pay.min(money(max_left));
                        max_left -= pay.dollars();
                    }
                    primary = Some(a.amount);
                    cs = a.amount - pay;
                    extra += a.extra;
                    wo += a.written_off;
                    out.allowed = a.amount;
                    out.product = Some(if pi.kind == ProductKind::MedicareAdvantage { self.program_product(PublicProgram::Medicare) } else { pi.id });
                    pay
                }
                Some(a0) => {
                    if cs <= Money::ZERO {
                        break;
                    }
                    let mut pay = cs.min(a0.mul_f64(share));
                    if capped {
                        pay = pay.min(money(max_left));
                        max_left -= pay.dollars();
                    }
                    cs -= pay;
                    pay
                }
            };
            let admin = match pi.program {
                Some(pr) => pay.mul_f64(self.program_admin_ratio(pr)),
                None => money(self.p.adj_claim_admin_cost * frag),
            };
            out.payer_admin += admin;
            self.book_payment(ctx, pi, pay, admin, person);
            self.note_payment(&mut out, pi, pay);
            medicaid_paid |= pi.program == Some(PublicProgram::Medicaid);
        }
        if primary.is_none() {
            // No dental benefit: the patient owes the whole bill, unless a stand-alone dental plan pays a share.
            let u = self.seeds.map_or(1.0, |s| u01(&s, StreamKind::Decision, person.raw(), year, salt::DENTAL + 5));
            let rate = if age < 19 { self.p.dental_standalone_children } else { self.p.dental_standalone };
            let share = [1.0, 1.0 - self.p.dental_coins_basic, 1.0 - self.p.dental_coins_major][tier as usize - 1];
            if u < rate && max_left > 0.0 {
                let amount = billed.mul_f64(1.0 - self.p.dental_network_discount);
                let pay = amount.mul_f64(share).min(money(max_left));
                max_left -= pay.dollars();
                out.allowed = amount;
                out.private_paid += pay;
                self.ledger.private_claims += pay;
                cs = amount - pay;
                wo += billed - amount;
            } else {
                out.allowed = billed;
                cs = billed;
            }
        }
        // Providers cannot bill Medicaid enrollees for the rest of the allowed amount.
        if medicaid_paid {
            wo += cs;
            cs = Money::ZERO;
        }
        self.pc.dental_paid[i] = (year as u16, (self.p.dental_annual_max - max_left).max(0.0).min(max_start.max(self.p.dental_annual_max)) as f32);
        out.patient_owes = cs + extra;
        out.written_off = wo;
        out.allowed = out.allowed.min(billed);
        debug_assert_eq!(out.private_paid + out.public_paid + out.patient_owes + out.written_off, billed, "dental adjudication must conserve the bill");
        out
    }
}
