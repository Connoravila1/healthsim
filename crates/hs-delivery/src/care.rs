//! Offers and booking: what a patient can be offered, and what happens when care is booked.
//!
//! # Queues
//! Each service line at each provider has an effective monthly capacity (physical capacity
//! x staffing fill x surge) and a backlog of units not yet worked off. With load
//! `rho = max((used + backlog + units) / cap, trailing utilisation)` the expected wait is
//! `base_wait x rho_c / (1 - rho_c)` days with `rho_c = min(rho, rho_cap)`, plus 30 days per
//! unit of load above `rho_cap` (the backlog in months). Emergent needs are refused only when
//! the load exceeds `emergent_overflow`; urgent needs when the wait exceeds
//! `urgent_max_wait_days`; others when the wait exceeds `deferrable_months` x 30 plus that window
//! (`NoCapacity`). During an elective suspension the capacity open to scheduled and preventive
//! needs in elective lines shrinks by `elective_suspension_severity`.
//!
//! Three exceptions keep the queue from stranding people it should serve. A patient who holds a standing
//! place (dialysis, chemotherapy, radiation, long-term care) waits only `standing_lag_days`: the chair is theirs,
//! and the queue is for new patients. An Emergent need waits at most `emergent_boarding_days` once booked (boarding takes
//! hours or days, not months; the offer still shows the true queue). Dialysis capacity stretches by `dialysis_elastic_share` in the short run, and
//! the units worked above physical capacity cost `elastic_cost_premium` more (see `end_month`).
//!
//! # Who treats without payment
//! * Emergent needs, with EMTALA in force and an emergency line at the provider.
//! * Emergent needs without EMTALA at providers that treat voluntarily (a fixed taste drawn
//!   by ownership).
//! * Charity-eligible patients, while the provider's monthly charity budget lasts (a share of
//!   expenses by ownership: nonprofits and public providers have larger budgets).
//!
//! Other uninsured non-emergency patients must show liquidity of `prepay_fraction` of the
//! bill, else `PaymentRequired`.
//!
//! # Billing
//! * In network: the contract price (or the provisional rate before a contract exists).
//! * Cash: posted price when prices are posted, otherwise the chargemaster.
//! * Out of network: the chargemaster (a surprise bill), unless surprise-billing protection
//!   applies (emergencies and ancillary labs and imaging), when the regional in-network
//!   price is billed.
//! * Provider administrative cost = billed x base fraction x (1 + gamma x (N_eff - 1)) x claim
//!   complexity, with `N_eff` the inverse Herfindahl of the provider's payer mix. Many small
//!   payers raise it; a single payer brings it to the base.

use crate::seed::ai_service;
use crate::types::*;
use crate::{Delivery, Provider, N};
use hs_core::care::{CareNeed, ServiceLine, Urgency};
use hs_core::ctx::Ctx;
use hs_core::ids::RegionId;
use hs_core::rng::{hash_combine, sample, StreamKind};
use hs_core::sink::keys;
use hs_core::units::Money;
use hs_market_api::{Booking, CareOffer, PayerContext, PayerKey, Refusal};
use smallvec::SmallVec;

/// Services that can stand in for the needed one when the need is not emergent.
fn substitutes(need: &CareNeed) -> SmallVec<[ServiceLine; 3]> {
    use ServiceLine::*;
    let mut v = SmallVec::new();
    match (need.service, need.urgency) {
        (Emergency, Urgency::Emergent) => {}
        (Emergency, _) => v.extend([UrgentCare, PrimaryCare, Telehealth]),
        (UrgentCare, Urgency::Urgent | Urgency::Scheduled) => v.extend([Telehealth, PrimaryCare]),
        (PrimaryCare, Urgency::Maintenance | Urgency::Scheduled) => v.push(Telehealth),
        (SpecialistVisit, Urgency::Maintenance | Urgency::Scheduled) => v.push(Telehealth),
        (MentalHealth, _) => v.push(Telehealth),
        _ => {}
    }
    v
}

fn is_ancillary(s: ServiceLine) -> bool {
    matches!(s, ServiceLine::Lab | ServiceLine::Imaging)
}

impl Delivery {
    /// Is an elective suspension in force this month?
    pub(crate) fn suspension_active(&self, ctx: &Ctx) -> bool {
        ctx.month.0 < self.suspend_until
    }

    /// Effective capacity open to a need of this urgency.
    fn open_capacity(&self, ctx: &Ctx, pv: &Provider, s: ServiceLine, urgency: Urgency) -> f64 {
        let st = &pv.services[s.index()];
        let mut c = st.cap as f64 * self.elastic_factor(s);
        if self.suspension_active(ctx) && matches!(urgency, Urgency::Scheduled | Urgency::Preventive) && is_elective_service(s) {
            c *= 1.0 - self.p.queue.elective_suspension_severity;
        }
        c
    }

    /// Short-run elasticity of a line's capacity: dialysis units add shifts and stations when demand runs ahead.
    pub(crate) fn elastic_factor(&self, s: ServiceLine) -> f64 {
        if s == ServiceLine::Dialysis { 1.0 + self.p.queue.dialysis_elastic_share } else { 1.0 }
    }

    /// Load ratio (including `extra` units) and expected wait in days.
    pub(crate) fn queue_state(&self, ctx: &Ctx, pv: &Provider, s: ServiceLine, extra: f64, urgency: Urgency) -> (f64, f64) {
        let st = &pv.services[s.index()];
        let cap = self.open_capacity(ctx, pv, s, urgency);
        if cap <= 1e-9 {
            return (f64::INFINITY, self.p.queue.max_wait_days);
        }
        // A sample carries few providers with small capacities: one need larger than a provider's whole month is
        // served over several months rather than refused, so its weight is capped at a share of the month.
        let extra = extra.min(self.p.queue.chunk_share * cap);
        let now = (st.used as f64 + st.backlog as f64 + extra) / cap;
        let rho = now.max(st.util as f64);
        let rc = rho.min(self.p.queue.rho_cap);
        let mut w = self.p.svc[s.index()].base_wait * rc / (1.0 - rc);
        if rho > self.p.queue.rho_cap {
            w += 30.0 * (rho - self.p.queue.rho_cap);
        }
        (now, w.min(self.p.queue.max_wait_days))
    }

    fn charity_left(&self, pv: &Provider) -> bool {
        pv.charity_used < pv.charity_budget
    }

    /// Does the provider treat this need without proof of payment?
    pub(crate) fn treats_without_payment(&self, ctx: &Ctx, pv: &Provider, s: ServiceLine, urgency: Urgency, payer: &PayerContext) -> bool {
        let has_ed = pv.offers(ServiceLine::Emergency);
        if urgency == Urgency::Emergent && (s == ServiceLine::Emergency || has_ed) {
            if ctx.policy().emergency.emtala {
                return true;
            }
            if pv.treats_emergent_voluntarily {
                return true;
            }
        }
        payer.charity_eligible && self.charity_left(pv)
    }

    fn distance_km(&self, pv: &Provider, person: hs_core::ids::PersonId, from: RegionId) -> f32 {
        if pv.ptype.is_virtual() {
            return 0.0;
        }
        let u = (hash_combine(person.raw(), pv.id.raw()) % 1000) as f32 / 1000.0;
        let local = pv.km * (0.4 + 1.2 * u);
        if pv.home == from {
            local
        } else {
            let hops = (pv.home.0 as i32 - from.0 as i32).unsigned_abs().clamp(1, 4) as f32;
            self.p.region.inter_region_km as f32 * (0.5 + 0.5 * hops) + local
        }
    }

    /// Price a provider quotes for `units` to `key`, plus in-network status, with surprise-billing rules.
    pub(crate) fn episode_price(&self, ctx: &Ctx, pv: &Provider, key: PayerKey, s: ServiceLine, units: f64, urgency: Urgency) -> (Money, bool) {
        let Some(q) = self.quote_unit(pv, key, s) else { return (Money::ZERO, false) };
        let mut unit = q.price;
        let mut in_net = q.in_network;
        if !in_net {
            if let PayerKey::Product(_) = key {
                let protected = ctx.policy().prices.surprise_billing_protection && (urgency == Urgency::Emergent || is_ancillary(s));
                unit = if protected { self.regional_in_network(pv, key, s) } else { unit.mul_f64(self.p.price.oon_billed_share) };
            }
            if let PayerKey::Public(_) = key {
                in_net = false;
            }
        }
        (unit.mul_f64(units), in_net)
    }

    fn regional_in_network(&self, pv: &Provider, key: PayerKey, s: ServiceLine) -> Money {
        let from_region = self.regions.get(pv.home.idx()).and_then(|r| r.payer_price.get(&key)).map(|a| a[s.index()]).filter(|x| *x > 0.0);
        match from_region {
            Some(x) => Money::from_dollars(x),
            None => pv.default_rate[s.index()],
        }
    }
}

/// Offers for a need (see the module docs).
pub(crate) fn offers(d: &Delivery, ctx: &Ctx, need: &CareNeed, payer: &PayerContext) -> SmallVec<[CareOffer; 8]> {
    let fast = offers_fast(d, ctx, need, payer);
    #[cfg(test)]
    assert_eq!(fast, offers_slow(d, ctx, need, payer), "the fast offer construction must equal the straightforward one");
    fast
}

/// The provider where the patient already holds a standing slot for the needed line, if it can still serve.
fn standing_holder(d: &Delivery, need: &CareNeed) -> Option<hs_core::ids::EnterpriseId> {
    if !is_standing_service(need.service) {
        return None;
    }
    let id = *d.standing_home.get(&(need.person.0, need.service.index() as u8))?;
    d.provider(id).filter(|p| p.active && p.offers(need.service) && p.services[need.service.index()].cap > 0.0).map(|p| p.id)
}

/// Lines where a patient holds a place continuously once admitted.
pub(crate) fn is_standing_service(s: ServiceLine) -> bool {
    matches!(s, ServiceLine::Dialysis | ServiceLine::LongTermCare | ServiceLine::Hospice | ServiceLine::OncologyChemo | ServiceLine::OncologyRadiation)
}

/// The straightforward construction (every candidate built in full, then ranked and cut): the reference the
/// fast path is tested against.
#[cfg(test)]
pub(crate) fn offers_slow(d: &Delivery, ctx: &Ctx, need: &CareNeed, payer: &PayerContext) -> SmallVec<[CareOffer; 8]> {
    let region = payer.region;
    let keys = payer.payer_keys();
    let units = need.base_units.max(0.0) as f64;
    let policy = ctx.policy();
    let posted_rule = policy.prices.posted_prices;
    let mut services: SmallVec<[ServiceLine; 4]> = SmallVec::new();
    services.push(need.service);
    services.extend(substitutes(need));
    let mut out: Vec<(f64, CareOffer)> = vec![];
    let mut best_local_cash: Option<f64> = None;
    let holder = standing_holder(d, need);
    let make = |pv: &Provider, s: ServiceLine, from: RegionId| -> Option<(f64, CareOffer)> {
        if !pv.active || !pv.offers(s) {
            return None;
        }
        let st = &pv.services[s.index()];
        if st.cap <= 0.0 {
            return None;
        }
        let (_, wait) = d.queue_state(ctx, pv, s, units, need.urgency);
        let wait = if holder == Some(pv.id) && s == need.service { wait.min(d.p.queue.standing_lag_days) } else { wait };
        let mut prices = SmallVec::new();
        let mut in_net = SmallVec::new();
        for k in &keys {
            let (p, n) = d.episode_price(ctx, pv, *k, s, units, need.urgency);
            prices.push((*k, p));
            if n {
                in_net.push(*k);
            }
        }
        let offer = CareOffer {
            provider: pv.id,
            service: s,
            region: if pv.ptype.is_virtual() { from } else { pv.home },
            prices,
            medicare_cost_based: pv.ptype.medicare_cost_based(s),
            price_posted: posted_rule || pv.posts_prices,
            in_network_for: in_net,
            expected_wait_days: wait.round().clamp(0.0, u16::MAX as f64) as u16,
            distance_km: d.distance_km(pv, need.person, from),
            reputation: pv.reputation,
            ratings_count: pv.ratings_count.round() as u32,
            warranty_days: pv.warranty_days,
            treats_without_payment: d.treats_without_payment(ctx, pv, s, need.urgency, payer),
        };
        let primary = offer.prices.first().map(|(_, m)| m.dollars()).unwrap_or(0.0);
        let cost = (units * st.ac).max(1.0);
        let score = primary / cost + wait / 60.0 - 0.5 * pv.reputation as f64 + offer.distance_km as f64 / 400.0;
        Some((score, offer))
    };
    for s in &services {
        for id in hs_market_api::DeliveryView::providers(d, region, *s) {
            if holder.is_some_and(|h| h != id || *s != need.service) {
                continue;
            }
            if let Some(pv) = d.provider(id)
                && let Some((score, o)) = make(pv, *s, region) {
                    let cash = o.price_for(PayerKey::Cash).map(|m| m.dollars());
                    if let Some(c) = cash {
                        best_local_cash = Some(best_local_cash.map_or(c, |b: f64| b.min(c)));
                    }
                    out.push((score, o));
                }
        }
    }
    if holder.is_none() && is_standing_service(need.service) {
        for (r, per_service) in d.index.iter().enumerate() {
            if r == region.idx() {
                continue;
            }
            for id in &per_service[need.service.index()] {
                if let Some(pv) = d.provider(*id)
                    && let Some((score, o)) = make(pv, need.service, region) {
                        out.push((score, o));
                    }
            }
        }
    }
    if holder.is_none() && need.shoppable && matches!(need.urgency, Urgency::Scheduled | Urgency::Preventive | Urgency::Maintenance) && d.p.tourism.max_offers >= 1.0 {
        let mut far: Vec<(f64, CareOffer)> = vec![];
        for (r, per_service) in d.index.iter().enumerate() {
            if r == region.idx() {
                continue;
            }
            for id in &per_service[need.service.index()] {
                if let Some(pv) = d.provider(*id).filter(|p| p.posts_prices)
                    && let Some((score, o)) = make(pv, need.service, region) {
                        far.push((score, o));
                    }
            }
        }
        far.sort_by(|a, b| {
            let pa = a.1.price_for(PayerKey::Cash).unwrap_or(Money::MAX);
            let pb = b.1.price_for(PayerKey::Cash).unwrap_or(Money::MAX);
            pa.cmp(&pb).then(a.1.provider.cmp(&b.1.provider))
        });
        for (score, o) in far.into_iter().take(d.p.tourism.max_offers as usize) {
            let c = o.price_for(PayerKey::Cash).map(|m| m.dollars()).unwrap_or(f64::MAX);
            if best_local_cash.is_none_or(|b| c <= b * (1.0 - d.p.tourism.min_saving)) {
                out.push((score, o));
            }
        }
    }
    out.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal).then(a.1.provider.cmp(&b.1.provider)));
    out.truncate(d.p.max_offers);
    out.into_iter().map(|(_, o)| o).collect()
}

fn facility_offer(d: &Delivery, ctx: &Ctx, need: &CareNeed, payer: &PayerContext, pv: &Provider,
                  s: ServiceLine, from: RegionId, keys: &[PayerKey], holder: Option<hs_core::ids::EnterpriseId>) -> CareOffer {
    let units = need.base_units.max(0.0) as f64;
    let (_, wait) = d.queue_state(ctx, pv, s, units, need.urgency);
    let wait = if holder == Some(pv.id) && s == need.service { wait.min(d.p.queue.standing_lag_days) } else { wait };
    let mut prices = SmallVec::new();
    let mut in_net = SmallVec::new();
    for k in keys {
        let (p, n) = d.episode_price(ctx, pv, *k, s, units, need.urgency);
        prices.push((*k, p));
        if n {
            in_net.push(*k);
        }
    }
    CareOffer {
        provider: pv.id,
        service: s,
        region: if pv.ptype.is_virtual() { from } else { pv.home },
        prices,
        medicare_cost_based: pv.ptype.medicare_cost_based(s),
        price_posted: ctx.policy().prices.posted_prices || pv.posts_prices,
        in_network_for: in_net,
        expected_wait_days: wait.round().clamp(0.0, u16::MAX as f64) as u16,
        distance_km: d.distance_km(pv, need.person, from),
        reputation: pv.reputation,
        ratings_count: pv.ratings_count.round() as u32,
        warranty_days: pv.warranty_days,
        treats_without_payment: d.treats_without_payment(ctx, pv, s, need.urgency, payer),
    }
}

/// Offers for a need, building full offers only for the candidates that survive ranking.
pub(crate) fn offers_fast(d: &Delivery, ctx: &Ctx, need: &CareNeed, payer: &PayerContext) -> SmallVec<[CareOffer; 8]> {
    let region = payer.region;
    let keys = payer.payer_keys();
    let units = need.base_units.max(0.0) as f64;
    let mut services: SmallVec<[ServiceLine; 4]> = SmallVec::new();
    services.push(need.service);
    services.extend(substitutes(need));
    let cash_key = keys.contains(&PayerKey::Cash);

    let holder = standing_holder(d, need);
    let make = |pv: &Provider, s: ServiceLine, from: RegionId| {
        facility_offer(d, ctx, need, payer, pv, s, from, &keys, holder)
    };
    // Ranking score and cash price of an offer without building it. Offers are ranked and cut to
    // `max_offers`, so only the survivors need the full construction.
    let eligible = |pv: &Provider, s: ServiceLine| pv.active && pv.offers(s) && pv.services[s.index()].cap > 0.0;
    let light = |pv: &Provider, s: ServiceLine, from: RegionId| -> (f64, Option<f64>) {
        let st = &pv.services[s.index()];
        let (_, wait) = d.queue_state(ctx, pv, s, units, need.urgency);
        let wait = if holder == Some(pv.id) && s == need.service { wait.min(d.p.queue.standing_lag_days) } else { wait };
        let primary = keys.first().map_or(0.0, |k| d.episode_price(ctx, pv, *k, s, units, need.urgency).0.dollars());
        let cost = (units * st.ac).max(1.0);
        let score = primary / cost + wait / 60.0 - 0.5 * pv.reputation as f64 + d.distance_km(pv, need.person, from) as f64 / 400.0;
        let cash = cash_key.then(|| d.episode_price(ctx, pv, PayerKey::Cash, s, units, need.urgency).0.dollars());
        (score, cash)
    };

    let mut cands: Vec<(f64, hs_core::ids::EnterpriseId, &Provider, ServiceLine, RegionId)> = vec![];
    let mut best_local_cash: Option<f64> = None;
    for s in &services {
        for id in hs_market_api::DeliveryView::providers(d, region, *s) {
            if holder.is_some_and(|h| h != id || *s != need.service) {
                continue;
            }
            if let Some(pv) = d.provider(id).filter(|pv| eligible(pv, *s)) {
                let (score, cash) = light(pv, *s, region);
                if let Some(c) = cash {
                    best_local_cash = Some(best_local_cash.map_or(c, |b: f64| b.min(c)));
                }
                cands.push((score, pv.id, pv, *s, region));
            }
        }
    }
    // A new patient of a chronic line (dialysis, nursing home, oncology) may take a place in another region
    // when the local ones are full: the distance term in the score keeps local places first.
    if holder.is_none() && is_standing_service(need.service) {
        for (r, per_service) in d.index.iter().enumerate() {
            if r == region.idx() {
                continue;
            }
            for id in &per_service[need.service.index()] {
                if let Some(pv) = d.provider(*id).filter(|pv| eligible(pv, need.service)) {
                    let (score, _) = light(pv, need.service, region);
                    cands.push((score, pv.id, pv, need.service, region));
                }
            }
        }
    }
    // Travel for scheduled, shoppable care: posted-price providers elsewhere, if clearly cheaper. Only the
    // cheapest few can be used, so rank the eligible ones by cash price first.
    if holder.is_none() && need.shoppable && matches!(need.urgency, Urgency::Scheduled | Urgency::Preventive | Urgency::Maintenance) && d.p.tourism.max_offers >= 1.0 {
        let mut far: Vec<(Money, hs_core::ids::EnterpriseId, &Provider)> = vec![];
        for (r, per_service) in d.index.iter().enumerate() {
            if r == region.idx() {
                continue;
            }
            for id in &per_service[need.service.index()] {
                if let Some(pv) = d.provider(*id).filter(|p| p.posts_prices && eligible(p, need.service)) {
                    let cash = if cash_key { d.episode_price(ctx, pv, PayerKey::Cash, need.service, units, need.urgency).0 } else { Money::MAX };
                    far.push((cash, pv.id, pv));
                }
            }
        }
        far.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)));
        for (_, _, pv) in far.into_iter().take(d.p.tourism.max_offers as usize) {
            let (score, cash) = light(pv, need.service, region);
            let c = cash.unwrap_or(f64::MAX);
            if best_local_cash.is_none_or(|b| c <= b * (1.0 - d.p.tourism.min_saving)) {
                cands.push((score, pv.id, pv, need.service, region));
            }
        }
    }
    cands.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal).then(a.1.cmp(&b.1)));
    cands.truncate(d.p.max_offers);
    cands.into_iter().map(|(_, _, pv, s, from)| make(pv, s, from)).collect()
}

fn refused(billed_to: PayerKey, r: Refusal) -> Booking {
    Booking {
        delivered: false,
        wait_days: 0,
        delay_months: 0,
        quality: 0.0,
        billed: Money::ZERO,
        diverted_offer: None,
        production_cost: Money::ZERO,
        charity_discount: Money::ZERO,
        billed_to,
        provider_admin: Money::ZERO,
        refusal: Some(r),
    }
}

/// Book an offer (see the module docs).
pub(crate) fn book(d: &mut Delivery, ctx: &mut Ctx, need: &CareNeed, offer: &CareOffer, payer: &PayerContext) -> Booking {
    let s = offer.service;
    let si = s.index();
    let units = need.base_units.max(0.0) as f64;
    let first_key = payer.coverage.first().map(|c| c.payer).unwrap_or(PayerKey::Cash);
    let Some(pv0) = d.provider(offer.provider).filter(|p| p.active && p.offers(s)) else {
        return refused(first_key, Refusal::NotOffered);
    };
    // Emergencies are never turned away for capacity: an overloaded emergency department diverts
    // the ambulance to the least loaded nearby provider of the line, and otherwise boards patients
    // (longer waits and worse quality); an emergency is never refused for capacity.
    let mut pid = offer.provider;
    let mut diverted = false;
    if need.urgency == Urgency::Emergent {
        let (now0, _) = d.queue_state(ctx, pv0, s, units, need.urgency);
        if now0 > d.p.queue.emergent_overflow {
            let mut best: Option<(f64, hs_core::ids::EnterpriseId)> = None;
            if let Some(list) = d.index.get(pv0.home.idx()) {
                for id in list[si].iter().copied().filter(|id| *id != pid) {
                    if let Some(alt) = d.provider(id).filter(|p| p.active && p.offers(s) && p.services[si].cap > 0.0) {
                        let (n, _) = d.queue_state(ctx, alt, s, units, need.urgency);
                        if best.is_none_or(|b| n < b.0) {
                            best = Some((n, id));
                        }
                    }
                }
            }
            if let Some((n, id)) = best
                && n < now0
            {
                pid = id;
                diverted = true;
                ctx.sink.incr(crate::metrics::DIVERSIONS);
            }
        }
    }
    let pv = d.provider(pid).expect("provider");
    let diverted_offer = diverted.then(|| Box::new(facility_offer(d, ctx, need, payer, pv, s, payer.region, &payer.payer_keys(), standing_holder(d, need))));
    // Who pays: the first coverage that includes the line and (for public programs) is accepted.
    let mut billed_to = PayerKey::Cash;
    let mut self_pay = true;
    for c in &payer.coverage {
        if !c.covers.contains(&s) {
            continue;
        }
        if let PayerKey::Public(p) = c.payer
            && !pv.participates[program_index(p)] {
                continue;
            }
        billed_to = c.payer;
        self_pay = false;
        break;
    }
    // Capacity. Standing patients keep their place; new patients queue behind the places held.
    let standing_line = is_standing_service(s);
    let holder = standing_line && pv.services[si].standing.contains_key(&need.person.0);
    let pending = if standing_line && !holder { (pv.services[si].standing_units - pv.services[si].standing_used).max(0.0) as f64 } else { 0.0 };
    let (_, wait) = d.queue_state(ctx, pv, s, units + pending, need.urgency);
    let q = &d.p.queue;
    let wait = if holder { wait.min(q.standing_lag_days) } else { wait };
    // The delay an emergent patient lives through is boarding, not a queue: days at most.
    let delay_days = if need.urgency == Urgency::Emergent { wait.min(q.emergent_boarding_days) } else { wait };
    let window = 30.0 * need.deferrable_months as f64 + q.urgent_max_wait_days;
    let refuse_cap = !holder
        && need.service != ServiceLine::Emergency
        && match need.urgency {
            Urgency::Emergent => false,
            Urgency::Urgent => wait > q.urgent_max_wait_days,
            _ => wait > window,
        };
    if refuse_cap {
        ctx.sink.incr(crate::metrics::REFUSED_NO_CAPACITY);
        ctx.sink.incr(crate::metrics::REFUSED_BY_LINE[si]);
        return refused(billed_to, Refusal::NoCapacity);
    }
    // Payment gate for patients paying out of pocket.
    let free = d.treats_without_payment(ctx, pv, s, need.urgency, payer);
    let (cash_total, _) = d.episode_price(ctx, pv, PayerKey::Cash, s, units, need.urgency);
    if self_pay && !free {
        let needed = cash_total.mul_f64(d.p.charity.prepay_fraction);
        if payer.liquidity < needed {
            ctx.sink.incr(crate::metrics::REFUSED_PAYMENT);
            return refused(billed_to, Refusal::PaymentRequired);
        }
    }
    // Billing.
    let posted = ctx.policy().prices.posted_prices || pv.posts_prices;
    let mut billed;
    let mut charity_given = Money::ZERO;
    if self_pay {
        billed = if posted || pv.posts_prices { cash_total } else { pv.services[si].chargemaster.mul_f64(units) };
        if payer.charity_eligible && d.charity_left(pv) {
            let disc = billed.mul_f64(d.p.charity.discount);
            charity_given = disc;
            billed -= disc;
        }
    } else {
        let (p, in_net) = d.episode_price(ctx, pv, billed_to, s, units, need.urgency);
        billed = if offer.price_posted && in_net && !diverted { offer.price_for(billed_to).unwrap_or(p) } else { p };
        if !in_net
            && let PayerKey::Product(_) = billed_to {
                let fair = pv.default_rate[si].mul_f64(units);
                if billed > fair {
                    ctx.sink.add_money(crate::metrics::SURPRISE_BILLS, billed - fair);
                }
            }
    }
    // Quality of this episode.
    let mut g = ctx.rng(StreamKind::Market, hash_combine(need.person.raw(), pv.id.raw()), (need.episode_id.0 ^ (si as u64) << 7 ^ (need.episode_id.0 >> 32)) as u32);
    let noise = sample::normal(&mut g, 0.0, q.quality_noise_sd);
    let overload = (((pv.services[si].used + pv.services[si].backlog) / pv.services[si].cap.max(1e-6)) as f64 - q.overload_start).max(0.0);
    let region_ai = if ai_service(s) { d.regions[pv.home.idx()].ai_share } else { 0.0 };
    let quality = (pv.latent_quality as f64 + noise - q.overload_quality_penalty * overload + d.p.work.ai_quality_delta * region_ai).clamp(0.0, 1.0) as f32;
    // Provider administration.
    let tp = &d.p.ty[pv.ptype.index()];
    let n_eff = pv.effective_payers();
    let mut admin_rate = tp.admin_frac * (1.0 + d.p.admin.payer_fragmentation_gamma * (n_eff - 1.0)) * d.p.svc[si].complexity;
    if billed_to == PayerKey::Cash {
        admin_rate *= d.p.admin.selfpay_collection_multiplier;
    }
    let admin = billed.mul_f64(admin_rate.min(0.5));
    // Rating observation.
    let boost = d.rating_boost.get(pv.home.idx()).copied().unwrap_or(0.0) as f64;
    let rate = (d.p.rep.rating_prob * (1.0 + boost * d.p.rep.ratings_boost)).min(1.0);
    let rated = sample::uniform(&mut g) < rate;
    let obs = (quality as f64 + sample::normal(&mut g, 0.0, d.p.rep.rating_noise_sd)).clamp(0.0, 1.0) as f32;
    let cost_of_units = pv.services[si].ac * units;
    let list_charge = pv.services[si].chargemaster.mul_f64(units);
    let mc = Money::from_dollars(pv.services[si].mc * units);
    let discount = d.p.charity.discount;
    let emergency_unpaid = self_pay && need.urgency == Urgency::Emergent && free;
    // Mutate.
    let pv = d.provider_mut(pid).expect("provider");
    let st = &mut pv.services[si];
    st.used += units as f32;
    if standing_line {
        if !holder {
            st.standing_units += units as f32;
        }
        st.standing.insert(need.person.0, (ctx.month.0, units as f32));
        st.standing_used += units as f32;
    }
    st.year_units += units as f32;
    pv.books.units += units;
    if matches!(billed_to, PayerKey::Public(_)) {
        pv.books.public_units += units;
    }
    pv.note_mix(billed_to, units as f32);
    pv.books.gross_charges += list_charge;
    pv.books.admissions += u64::from(s.is_inpatient());
    pv.books.nonlabor += mc;
    pv.books.admin += admin;
    pv.pay(mc);
    pv.pay(admin);
    if charity_given > Money::ZERO {
        pv.charity_used += Money::from_dollars(cost_of_units * discount);
        pv.books.charity += charity_given;
        ctx.sink.add_money(crate::metrics::CHARITY_CARE, charity_given);
        ctx.sink.add_money(keys::CHARITY_SPEND, charity_given);
    }
    if rated {
        pv.month_ratings.0 += obs;
        pv.month_ratings.1 += 1.0;
    }
    if emergency_unpaid {
        ctx.sink.incr(crate::metrics::EMTALA_TREATED);
    }
    if standing_line {
        d.standing_home.insert((need.person.0, si as u8), pid);
    }
    d.admin_sum += admin.dollars();
    d.admin_episodes += 1.0;
    let total_days = delay_days.round().max(0.0) as u32;
    Booking {
        delivered: true,
        wait_days: (total_days % 30) as u16,
        delay_months: (total_days / 30).min(u8::MAX as u32) as u8,
        quality,
        billed,
        diverted_offer,
        production_cost: Money::from_dollars(cost_of_units),
        charity_discount: charity_given,
        billed_to,
        provider_admin: admin,
        refusal: None,
    }
}

#[allow(dead_code)]
const _: usize = N;
