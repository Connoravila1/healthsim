//! The annual round: provider books, clinician supply, entry, expansion,
//! mergers and private-equity roll-ups, repricing and bargaining.
//!
//! # Order
//! 1. refresh people's regions and regional demand; rating-service intensity;
//! 2. provider books of the year just ended (support payments, payouts, quality
//!    investment, loss counters), then books reset;
//! 3. clinician pools step (retirement, graduation, entry, immigration, wages, scope, AI);
//! 4. structure: voluntary exits, expansion and contraction, entry, acquisitions
//!    and mergers, private-equity roll-ups (all skipped in the first year, which has no history);
//! 5. costs and clinician demand recomputed; public prices and participation; list prices;
//!    bargaining with private payers; price rules; price index; gauges.
//!
//! # Entry
//! For each region and type, expected entrants are
//! `n_incumbents x response x max(0, (ROC - hurdle) / hurdle)` plus a pressure term
//! from utilisation above the expansion trigger and waits above `wait_trigger_days`, where
//! ROC is the incumbents' return on assets (before interest) last year, and the hurdle is the policy
//! rate plus credit spread plus `hurdle_premium`. A type with no incumbent uses
//! `unserved_potential`. Entrants face the legal rules ([`Delivery::can_enter`]):
//! certificate of need (denied with `con_denial_prob`), the physician-owned-hospital ban,
//! AI-clinician licensing (under supervision-only licensing, entry is scaled by the supervised
//! capacity factor). The macro credit spread therefore throttles entry and expansion.
//!
//! # Consolidation
//! * A system buys an independent provider in its region when the discounted gain from
//!   higher bargaining leverage over `horizon_years` exceeds the price (a multiple of revenue),
//!   subject to an antitrust cap on the combined local share; it pays from its reserve and loads the
//!   rest as debt on the target. Merged providers take a cost synergy.
//! * Two systems in a region may merge under the same cap.
//! * Private-equity platforms buy independent practices and facilities of the roll-up types
//!   with leverage that rises as borrowing gets cheaper; the target takes on debt
//!   (`pe_lbo_debt_share` of the price), a higher markup and, over time, a quality drag.

use crate::bargain;
use crate::seed::{ai_ceiling, finalize_provider, found_provider, np_factor, restaff_region, NewProvider};
use crate::types::*;
use crate::{Delivery, System, N};
use hs_core::care::ServiceLine;
use hs_core::ctx::Ctx;
use hs_core::enterprise::{Capability, CapabilityKind, Capability as Cap, ExitReason, InformKind, Legality};
use hs_core::ids::{EnterpriseId, ProviderId, RegionId};
use hs_core::metrics::{MarketEvent, MarketEventKind};
use hs_core::people::People;
use hs_core::rng::{hash_combine, sample, StreamKind};
use hs_core::units::Money;
use hs_market_api::{CoverageView, DeliveryView, Enterprises};

fn event(ctx: &mut Ctx, kind: MarketEventKind, id: Option<EnterpriseId>, description: String) {
    ctx.sink.market_event(MarketEvent {
        month: ctx.month,
        kind,
        firm: None,
        product: None,
        provider: id.map(|e| ProviderId(e.0)),
        enterprise: id,
        model: None,
        capability: None,
        description,
        spec: None,
    });
}

/// The annual round (see the module docs).
pub(crate) fn annual(d: &mut Delivery, ctx: &mut Ctx, people: &People, ents: &mut Enterprises, coverage: &dyn CoverageView) {
    if !d.started {
        return;
    }
    let history = ctx.month.0 >= 12;
    let policy = ctx.policy().clone();
    let m = *ctx.macro_state();
    // 1. people, demand, rating services
    let mut counts = vec![0u32; d.regions.len()];
    for id in people.alive_ids() {
        let r = people.region[id.idx()].idx();
        if r < counts.len() {
            counts[r] += 1;
        }
    }
    for (r, c) in counts.iter().enumerate() {
        let reg = &mut d.regions[r];
        reg.sim_pop = *c;
        reg.ratio = *c as f64 / reg.market_pop;
        reg.abs_scale = reg.ratio / reg.thin;
        for s in ServiceLine::ALL.iter().copied() {
            reg.demand[s.index()] = *c as f64 * d.p.svc[s.index()].demand_per_1000 / 1000.0;
        }
        reg.supply = crate::seed::supply_units(&d.p, reg.urbanicity as f64, *c);
    }
    let mut auto = vec![0.0f32; d.regions.len()];
    for e in ents.active() {
        if e.model.has(CapabilityKind::Inform(InformKind::QualityRatings)) {
            for (r, a) in auto.iter_mut().enumerate() {
                if e.regions.is_empty() || e.regions.contains(&RegionId::from_idx(r)) {
                    *a += 1.0;
                }
            }
        }
    }
    d.rating_boost = (0..d.regions.len())
        .map(|r| (1.0 - 0.5f32.powf(auto[r])) * 2.0 + d.rating_manual.get(r).copied().unwrap_or(0.0))
        .collect();
    d.attempt = 0;
    // 2. books of the year just ended
    if history {
        provider_books(d, ctx, ents);
    }
    // 3. clinicians
    d.wage_index *= 1.0 + m.wage_growth;
    let ceiling = ai_ceiling(&d.p, &policy);
    for r in 0..d.regions.len() {
        let reg = &mut d.regions[r];
        reg.np_factor = np_factor(&d.p, &policy, reg.np_u);
        reg.ai_share = if reg.ai_share < ceiling { reg.ai_share + d.p.work.ai_adoption_rate * (ceiling - reg.ai_share) } else { ceiling };
        let p = &d.p;
        reg.work.annual_step(p, &policy, m.wage_growth);
    }
    {
        let mut pools: Vec<_> = d.regions.iter().map(|r| r.work.clone()).collect();
        crate::workforce::relocate(&mut pools, d.p.work.mobility);
        for (r, w) in d.regions.iter_mut().zip(pools) {
            r.work = w;
        }
    }
    for r in 0..d.regions.len() {
        restaff_region(d, ctx, r);
    }
    // 4. structure
    if history {
        voluntary_exits(d, ctx, ents);
        resize_capacity(d, ctx, ents);
        entries(d, ctx, ents);
        acquisitions(d, ctx, ents);
        pe_rollups(d, ctx, ents);
        d.rebuild_index();
        for r in 0..d.regions.len() {
            restaff_region(d, ctx, r);
        }
    }
    // 5. prices
    crate::pricing::refresh_public_rates(d, ctx, Some(coverage), None);
    anchor_costs(d);
    for r in 0..d.regions.len() {
        restaff_region(d, ctx, r);
    }
    for r in 0..d.regions.len() {
        crate::pricing::update_list_prices_region(d, ctx, r, true);
    }
    let (ok, failed) = crate::pricing::negotiate(d, ctx, ents, coverage);
    ctx.sink.add(crate::metrics::NEGOTIATIONS, ok as f64);
    ctx.sink.add(crate::metrics::NEGOTIATIONS_FAILED, failed as f64);
    crate::pricing::apply_price_rules(d, ctx);
    for r in 0..d.regions.len() {
        crate::pricing::update_list_prices_region(d, ctx, r, false);
    }
    crate::pricing::refresh_price_levels(d);
    flush_all(d, ents);
    publish_annual(d, ctx);
}

/// Real unit costs are tied to what the administered public prices imply: a Medicare-type price is a known
/// fraction of cost (`medicare_to_cost`, MedPAC), so a provider's cost level moves toward
/// `benchmark / medicare_to_cost` per unit (at each annual round). With no coverage prices the benchmark is
/// derived from cost and nothing moves.
fn anchor_costs(d: &mut Delivery) {
    for id in d.active.clone() {
        let mut pv = d.providers[id.idx()].take().expect("provider");
        let level = d.p.ty[pv.ptype.index()].cost_level;
        let r = pv.home.idx();
        let (mut num, mut den) = (0.0, 0.0);
        for s in ServiceLine::ALL.iter().copied() {
            let st = &pv.services[s.index()];
            let bench = d.regions[r].bench[s.index()];
            if !st.offered || bench <= 0.0 || st.ac <= 0.0 {
                continue;
            }
            let raw = st.ac / (pv.cost_factor as f64 * pv.cost_anchor as f64 * level).max(1e-9);
            let w = st.phys_cap as f64 * raw;
            num += w * (bench / d.p.svc[s.index()].medicare_ratio) / raw;
            den += w;
        }
        if den > 0.0 {
            let target = (num / den) / (pv.cost_factor as f64 * level).max(1e-9);
            pv.cost_anchor = target.clamp(0.8, 1.25) as f32;
        }
        d.providers[id.idx()] = Some(pv);
    }
}

fn flush_all(d: &mut Delivery, ents: &mut Enterprises) {
    for id in d.active.clone() {
        let pv = d.providers[id.idx()].as_mut().expect("provider");
        if pv.pending != Money::ZERO {
            ents.get_mut(id).capital += pv.pending;
            pv.pending = Money::ZERO;
        }
    }
}

/// Subsidies, payouts, sweeps, loss counters, quality investment; then reset the books.
fn provider_books(d: &mut Delivery, ctx: &mut Ctx, ents: &mut Enterprises) {
    let ids = d.active.clone();
    let fin = d.p.finance.clone();
    let q = d.p.quality.clone();
    for id in ids {
        let mut pv = d.providers[id.idx()].take().expect("provider");
        let months_cost = pv.labor_month + pv.capital_month;
        if pv.ownership == Ownership::Public {
            let sub = Money::from_dollars(fin.public_subsidy_share * months_cost * 12.0);
            pv.receive(sub);
            pv.books.subsidy += sub;
        }
        let profit = pv.books.profit();
        if let Some(e) = ents.items.get_mut(id.idx()) {
            e.capital += pv.pending;
        }
        pv.pending = Money::ZERO;
        let capital = ents.get(id).capital;
        // payouts to owners
        if pv.ownership.distributes() && profit > Money::ZERO {
            let ratio = match pv.ownership {
                Ownership::PrivateEquity => fin.payout_pe,
                Ownership::PhysicianOwned => fin.payout_physician,
                _ => fin.payout_forprofit,
            };
            let reserve = Money::from_dollars(fin.reserve_months * months_cost);
            let pay = profit.mul_f64(ratio).min((capital - reserve).non_negative());
            if pay > Money::ZERO {
                pv.pay(pay);
                pv.books.dividends += pay;
                ents.get_mut(id).capital -= pay;
                pv.pending += pay; // undo the pending debit: already applied to capital
                ctx.sink.add_money(crate::metrics::DIVIDENDS, pay);
            }
        }
        // system sweep of excess cash into the reserve
        if let Some(sid) = pv.system {
            let excess = (ents.get(id).capital - Money::from_dollars(2.0 * fin.reserve_months * months_cost)).non_negative();
            let sweep = excess.mul_f64(fin.system_sweep_share);
            if sweep > Money::ZERO {
                ents.get_mut(id).capital -= sweep;
                pv.ledger_out += sweep;
                d.systems[sid.0 as usize].reserve += sweep;
            }
        }
        pv.loss_years = if profit < Money::ZERO { pv.loss_years.saturating_add(1) } else { 0 };
        // quality investment
        let share_avg = {
            let mut tot = 0.0;
            let mut n = 0.0;
            for s in ServiceLine::ALL.iter().copied() {
                if pv.offers(s) {
                    tot += d.unit_share(pv.home, s, id);
                    n += 1.0;
                }
            }
            if n > 0.0 { tot / n } else { 1.0 }
        };
        let bears_risk = ents.get(id).model.has(CapabilityKind::BearRisk);
        let reward = q.reward_reputation * (1.0 - share_avg)
            + if pv.warranty_days > 0 { q.reward_warranty } else { 0.0 }
            + if bears_risk { q.reward_risk_bearing } else { 0.0 };
        let mut spend = if profit > Money::ZERO { q.spend_max * reward / (1.0 + reward) } else { 0.0 };
        if pv.ownership == Ownership::PrivateEquity {
            spend *= 1.0 - q.pe_cut;
        }
        pv.quality_spend = spend as f32;
        let pe_drag = if pv.ownership == Ownership::PrivateEquity { d.p.merger.pe_quality_effect } else { 0.0 };
        let lq = pv.latent_quality as f64;
        let new_q = lq + q.gain * spend * (1.0 - lq) - q.decay * (lq - q.floor) + pe_drag;
        pv.latent_quality = new_q.clamp(0.02, 0.99) as f32;
        ents.get_mut(id).latent_quality = pv.latent_quality;
        pv.last_books = std::mem::take(&mut pv.books);
        for s in 0..N {
            pv.services[s].year_units = 0.0;
        }
        d.providers[id.idx()] = Some(pv);
    }
}

/// Owners close practices and facilities that have lost money three years running and hold little cash
/// (hospitals leave only through insolvency or sale).
fn voluntary_exits(d: &mut Delivery, ctx: &mut Ctx, ents: &mut Enterprises) {
    let mut out = vec![];
    for pv in d.providers_iter() {
        if pv.loss_years >= 3 && !pv.ptype.is_hospital() && pv.ownership.distributes() && ents.get(pv.id).capital < Money::from_dollars(pv.labor_month + pv.capital_month) {
            out.push(pv.id);
        }
    }
    for id in out {
        d.close_provider(ctx, ents, id, ExitReason::Voluntary);
    }
    d.rebuild_index();
}

fn roc(pv: &crate::Provider) -> f64 {
    let b = &pv.last_books;
    if pv.assets <= 0.0 {
        return 0.0;
    }
    (b.profit() + b.interest).dollars() / pv.assets
}

/// Expansion of busy profitable providers and contraction of idle losing ones.
fn resize_capacity(d: &mut Delivery, ctx: &mut Ctx, ents: &Enterprises) {
    let m = *ctx.macro_state();
    let hurdle = m.policy_rate + m.credit_spread + d.p.invest.hurdle_premium;
    let ids = d.active.clone();
    let dep = d.p.finance.depreciation_rate;
    for id in ids {
        let mut pv = d.providers[id.idx()].take().expect("provider");
        if pv.ptype.is_virtual() {
            d.providers[id.idx()] = Some(pv);
            continue;
        }
        let r = pv.home.idx();
        let rid = pv.home;
        let con_region = ctx.policy().supply.certificate_of_need as f64 > d.regions[r].con_u;
        let return_ok = roc(&pv) > hurdle;
        let profitable = pv.last_books.profit() > Money::ZERO;
        let cap_ok = ents.get(id).capital > Money::ZERO;
        for s in ServiceLine::ALL.iter().copied() {
            let si = s.index();
            if !pv.services[si].offered {
                continue;
            }
            let util = pv.services[si].util as f64;
            if util > d.p.invest.expand_util && profitable && return_ok && cap_ok {
                let staffed = crate::finance::staff_factor(d, &pv, s) > 0.9;
                if !staffed {
                    continue;
                }
                if con_region && pv.ptype.needs_con() && pv.services[si].phys_cap > 0.0 {
                    let mut g = ctx.rng_at(StreamKind::Market, hash_combine(id.raw(), si as u64), ctx.year().0, 41);
                    if sample::uniform(&mut g) < d.p.invest.con_denial_prob {
                        ctx.sink.incr(crate::metrics::CON_DENIED);
                        continue;
                    }
                }
                let extra = pv.services[si].phys_cap * d.p.invest.expand_step as f32;
                let asset = 12.0 * d.p.svc[si].capital * d.cost_index / dep * extra as f64;
                pv.services[si].phys_cap += extra;
                pv.debt += Money::from_dollars(asset);
            } else if util < d.p.invest.shrink_util && !profitable && pv.services[si].phys_cap > 0.0 {
                let cut = pv.services[si].phys_cap * d.p.invest.shrink_step as f32;
                let proceeds = 0.7 * 12.0 * d.p.svc[si].capital * d.cost_index / dep * cut as f64;
                pv.services[si].phys_cap -= cut;
                pv.debt = (pv.debt - Money::from_dollars(proceeds)).non_negative();
            }
        }
        let _ = rid;
        d.providers[id.idx()] = Some(pv);
    }
}

/// Typical capacity by service for a new provider of a type in a region (units per month).
fn typical_caps(d: &Delivery, r: usize, t: ProviderType) -> [f32; N] {
    let mut out = [0.0f32; N];
    let incumbents: Vec<_> = d.providers_iter().filter(|p| p.home.idx() == r && p.ptype == t).collect();
    if !incumbents.is_empty() {
        for s in 0..N {
            let mut sum = 0.0;
            let mut n = 0.0;
            for p in &incumbents {
                if p.services[s].offered {
                    sum += p.services[s].phys_cap as f64;
                    n += 1.0;
                }
            }
            if n > 0.0 {
                out[s] = (sum / n) as f32;
            }
        }
        return out;
    }
    let reg = &d.regions[r];
    let tp = &d.p.ty[t.index()];
    let n_exp = (tp.agents_per_100k.max(0.05) * reg.market_pop / 100_000.0 * reg.thin).max(1.0);
    for s in 0..N {
        let w = d.p.share[t.index()][s];
        if w <= 0.0 {
            continue;
        }
        let mut wsum = w;
        for u in ProviderType::ALL {
            if u != t && d.providers_iter().any(|p| p.home.idx() == r && p.ptype == u) {
                wsum += d.p.share[u.index()][s];
            }
        }
        out[s] = (reg.supply[s] * w / wsum / n_exp) as f32;
    }
    out
}

fn draw_ownership(d: &Delivery, ctx: &Ctx, t: ProviderType, g: &mut hs_core::rng::StreamRng) -> Ownership {
    let mut w = d.p.own[t.index()];
    if t.is_hospital() && ctx.policy().supply.physician_owned_hospital_ban {
        w[Ownership::PhysicianOwned.index()] = 0.0;
    }
    if w.iter().sum::<f64>() <= 0.0 {
        return Ownership::ForProfit;
    }
    Ownership::ALL[sample::weighted_index(g, &w).unwrap_or(1)]
}

/// Entry by return and pressure signals.
fn entries(d: &mut Delivery, ctx: &mut Ctx, ents: &mut Enterprises) {
    let m = *ctx.macro_state();
    let hurdle = m.policy_rate + m.credit_spread + d.p.invest.hurdle_premium;
    let year = ctx.year().0;
    let ep = d.p.entry.clone();
    for r in 0..d.regions.len() {
        if d.regions[r].sim_pop == 0 {
            continue;
        }
        let rid = d.regions[r].id;
        for t in ProviderType::ALL {
            let tp = &d.p.ty[t.index()];
            if tp.agents_per_100k <= 0.0 && t != ProviderType::AiClinic {
                continue;
            }
            if t == ProviderType::CriticalAccessHospital || t == ProviderType::AcademicHospital {
                continue; // these arise from the region's character, not de novo entry
            }
            if !can_enter_type(d, ctx, rid, t).is_allowed() {
                continue;
            }
            let incumbents: Vec<&crate::Provider> = d.providers_iter().filter(|p| p.home.idx() == r && p.ptype == t).collect();
            let n_inc = incumbents.len();
            let (profit, assets): (f64, f64) = incumbents.iter().fold((0.0, 0.0), |a, p| {
                (a.0 + (p.last_books.profit() + p.last_books.interest).dollars(), a.1 + p.assets)
            });
            let services: Vec<ServiceLine> = ServiceLine::ALL.iter().copied().filter(|s| d.p.share[t.index()][s.index()] > 0.0).collect();
            let mut util = 0.0;
            let mut wait = 0.0;
            for s in &services {
                util += d.utilization(rid, *s) as f64;
                let list = d.providers(rid, *s);
                let w: f64 = list
                    .iter()
                    .filter_map(|id| d.provider(*id))
                    .map(|p| d.queue_state(ctx, p, *s, 0.0, hs_core::care::Urgency::Scheduled).1)
                    .sum::<f64>()
                    / list.len().max(1) as f64;
                wait += w;
            }
            let k = services.len().max(1) as f64;
            let (util, wait) = (util / k, wait / k);
            let rate = if n_inc > 0 && assets > 0.0 {
                profit / assets
            } else {
                let mut p = ep.unserved_potential;
                if t == ProviderType::CashSurgicalCenter && d.p.price.posted_markup_max > 0.0 {
                    p += ep.cash_surgical_extra * ep.unserved_potential;
                }
                p
            };
            let signal = ((rate - hurdle) / hurdle.max(0.03)).max(0.0);
            let pressure = (util - d.p.invest.expand_util).max(0.0) * 1.5 + (wait / ep.wait_trigger_days - 1.0).max(0.0) * 0.05;
            let mut lambda = (ep.response * signal + pressure * ep.response) * (n_inc.max(1) as f64);
            if t == ProviderType::AiClinic && !matches!(ctx.policy().supply.ai_clinician_licensing, hs_core::policy::AiLicensing::Autonomous) {
                lambda *= d.p.work.ai_supervised_capacity_factor;
            }
            lambda = lambda.min(ep.max_prob * n_inc.max(1) as f64);
            let mut g = ctx.rng_at(StreamKind::Market, hash_combine(rid.raw(), t.index() as u64), year, 51);
            let mut n = sample::poisson(&mut g, lambda).min(3);
            // Replacement entry: where a type's installed capacity has fallen well below its share of the
            // region's supply (closures, right-sizing), an entrant sized to the gap opens.
            let mut gap_size: Option<f32> = None;
            if n_inc > 0 {
                let (mut gap, mut target, mut typical_sum) = (0.0f64, 0.0f64, 0.0f64);
                let typical = typical_caps(d, r, t);
                for s in ServiceLine::ALL.iter().copied() {
                    let w = d.p.share[t.index()][s.index()];
                    if w <= 0.0 {
                        continue;
                    }
                    let wsum: f64 = ProviderType::ALL.iter().filter(|u| **u == t || d.providers_iter().any(|p| p.home.idx() == r && p.ptype == **u)).map(|u| d.p.share[u.index()][s.index()]).sum();
                    let tgt = d.regions[r].supply[s.index()] * w / wsum.max(1e-9);
                    let have: f64 = d.providers_iter().filter(|p| p.home.idx() == r && p.ptype == t).map(|p| p.services[s.index()].phys_cap as f64).sum();
                    target += tgt;
                    gap += (tgt - have).max(0.0);
                    typical_sum += typical[s.index()] as f64;
                }
                if target > 0.0 && gap / target > ep.gap_trigger && typical_sum > 0.0 {
                    gap_size = Some((gap / typical_sum).clamp(0.3, 4.0) as f32);
                    n = n.max(1);
                }
            }
            for _ in 0..n {
                let own = draw_ownership(d, ctx, t, &mut g);
                let mut spec = ProviderSpec::new(t, own, rid);
                spec.size = gap_size;
                let _ = add_provider(d, ctx, ents, spec);
            }
        }
    }
}

fn can_enter_type(d: &Delivery, ctx: &Ctx, region: RegionId, t: ProviderType) -> Legality {
    d.can_enter(ctx, region, t)
}

/// Real facilities a new agent of a type stands for: the mean over the region's incumbents of the type.
fn typical_represents(d: &Delivery, r: usize, t: ProviderType) -> f32 {
    let v: Vec<f32> = d.providers_iter().filter(|p| p.home.idx() == r && p.ptype == t).map(|p| p.represents).collect();
    if v.is_empty() { 1.0 } else { v.iter().sum::<f32>() / v.len() as f32 }
}

/// Create a provider as an entrant (internal and composer entry point).
pub(crate) fn add_provider(d: &mut Delivery, ctx: &mut Ctx, ents: &mut Enterprises, spec: ProviderSpec) -> Result<EnterpriseId, EntryError> {
    let r = spec.region.idx();
    if r >= d.regions.len() {
        return Err(EntryError::UnknownRegion(spec.region));
    }
    if let Legality::Illegal { reason } = d.can_enter(ctx, spec.region, spec.ptype) { return Err(EntryError::Illegal(reason)) }
    let policy = ctx.policy().clone();
    if spec.ptype.is_hospital() && spec.ownership == Ownership::PhysicianOwned && policy.supply.physician_owned_hospital_ban {
        return Err(EntryError::Illegal("new physician-owned hospitals are banned".into()));
    }
    if spec.ptype.needs_con() && d.region_requires_con(ctx, spec.region) {
        d.attempt += 1;
        let mut g = ctx.rng_at(StreamKind::Market, hash_combine(spec.region.raw(), spec.ptype.index() as u64), ctx.year().0, 60 + d.attempt);
        if sample::uniform(&mut g) < d.p.invest.con_denial_prob {
            ctx.sink.incr(crate::metrics::CON_DENIED);
            return Err(EntryError::CertificateDenied);
        }
    }
    let mut g = ctx.rng_at(StreamKind::Market, hash_combine(spec.region.raw(), 0x4e45_5752 + d.active.len() as u64), ctx.month.0, 52);
    let tp = &d.p.ty[spec.ptype.index()];
    let quality = spec.quality.unwrap_or_else(|| sample::normal(&mut g, tp.quality_mean, tp.quality_sd).clamp(0.05, 0.98) as f32);
    let size = spec.size.unwrap_or(d.p.entry.size_fraction as f32);
    let typical = typical_caps(d, r, spec.ptype);
    let mut caps = [0.0f32; N];
    let mut factor = size;
    if spec.ptype == ProviderType::AiClinic && !matches!(policy.supply.ai_clinician_licensing, hs_core::policy::AiLicensing::Autonomous) {
        factor *= d.p.work.ai_supervised_capacity_factor as f32;
    }
    for s in 0..N {
        caps[s] = typical[s] * factor;
    }
    if caps.iter().all(|c| *c <= 0.0) {
        return Err(EntryError::Illegal("no capacity for the type in this region".into()));
    }
    let np = NewProvider {
        ptype: spec.ptype,
        ownership: spec.ownership,
        region: spec.region,
        size,
        quality,
        taste: [sample::uniform(&mut g) as f32, sample::uniform(&mut g) as f32],
        km: ((d.p.region.urban_km * d.regions[r].urbanicity as f64 + d.p.region.rural_km * (1.0 - d.regions[r].urbanicity as f64)) * (0.7 + 0.6 * sample::uniform(&mut g))) as f32,
        aggressiveness: (0.2 + 0.6 * sample::uniform(&mut g)) as f32,
        voluntary_u: sample::uniform(&mut g),
        represents: typical_represents(d, r, spec.ptype),
        caps,
        system: spec.system,
        extra: spec.extra_capabilities,
    };
    let id = found_provider(d, ctx, ents, np, true);
    d.rebuild_index();
    restaff_region(d, ctx, r);
    finalize_provider(d, ctx, ents, id, spec.capital);
    crate::pricing::refresh_public_rates(d, ctx, None, Some(&[id]));
    crate::pricing::update_list_prices_region(d, ctx, r, false);
    if let Some(pv) = d.provider_mut(id) {
        for s in 0..N {
            if pv.services[s].offered {
                pv.default_rate[s] = Money::from_dollars(pv.services[s].ac * 1.0);
            }
        }
    }
    crate::pricing::set_default_rates(d);
    ctx.sink.incr(crate::metrics::ENTRIES);
    let desc = format!("{} entered {}", spec.ptype.label(), spec.region);
    event(ctx, MarketEventKind::ProviderEntered, Some(id), desc);
    Ok(id)
}

impl Delivery {
    /// Add a provider now (for the composer's entrepreneurs and for tests). Checks legality, the
    /// certificate of need and the physician-owned hospital ban; sizes the provider like a typical
    /// entrant of its type in the region unless `spec.size` says otherwise. Pass
    /// `Capability::BearRisk` in `spec.extra_capabilities` for an integrated delivering-and-insuring
    /// enterprise; delivery ignores the extra capability except that it raises the quality reward.
    pub fn add_provider(&mut self, ctx: &mut Ctx, ents: &mut Enterprises, spec: ProviderSpec) -> Result<EnterpriseId, EntryError> {
        add_provider(self, ctx, ents, spec)
    }
}

fn private_share(d: &Delivery, region: usize) -> f64 {
    1.0 - d.regions[region].public_share
}

/// Acquisitions and system mergers.
fn acquisitions(d: &mut Delivery, ctx: &mut Ctx, _ents: &mut Enterprises) {
    let year = ctx.year().0;
    let mp = d.p.merger.clone();
    let bp = d.p.bargain.clone();
    for sid in 0..d.systems.len() {
        if d.systems[sid].private_equity || d.systems[sid].members.is_empty() {
            continue;
        }
        let region = d.systems[sid].region;
        let r = region.idx();
        let mut g = ctx.rng_at(StreamKind::Market, 0x4d45_5247 + sid as u64, year, 71);
        if sample::uniform(&mut g) >= mp.propensity {
            continue;
        }
        // target: independent provider of the region with the biggest leverage gain per price
        let mut best: Option<(f64, EnterpriseId, Money, f64)> = None;
        let candidates: Vec<EnterpriseId> = d
            .providers_iter()
            .filter(|p| p.home.idx() == r && p.system.is_none() && !p.ptype.is_virtual() && p.ownership != Ownership::PrivateEquity)
            .map(|p| p.id)
            .collect();
        for tid in candidates {
            let t = d.provider(tid).expect("target");
            let rev = t.last_books.revenue.dollars().max(t.total_phys_cap() as f64 * 12.0 * t.services.iter().filter(|s| s.offered).map(|s| s.ac).sum::<f64>() / t.services.iter().filter(|s| s.offered).count().max(1) as f64 * 0.6);
            let price = Money::from_dollars(mp.price_revenue_multiple * rev);
            let mut gain = 0.0;
            let mut blocked = false;
            for s in ServiceLine::ALL.iter().copied() {
                if !t.offers(s) {
                    continue;
                }
                let tgt = d.cap_share(region, s, tid);
                let sys_share: f64 = d.systems[sid].members.iter().map(|m| d.cap_share(region, s, *m)).sum();
                if sys_share + tgt > mp.antitrust_max_share && tgt > 0.0 && sys_share > 0.0 {
                    blocked = true;
                    break;
                }
                let l_new = bargain::leverage_loss(&bp, sys_share + tgt);
                let l_sys = bargain::leverage_loss(&bp, sys_share);
                let l_tgt = bargain::leverage_loss(&bp, tgt);
                let bench = d.regions[r].bench[s.index()].max(1.0);
                let headroom = (bp.payer_value_multiple - 1.5).max(0.0) * bench;
                let beta = bp.provider_weight;
                let price_per_loss = beta * headroom;
                let units = |share: f64| share * d.regions[r].demand[s.index()] * 12.0 * private_share(d, r);
                gain += price_per_loss * ((l_new - l_sys).max(0.0) * units(sys_share) + (l_new - l_tgt).max(0.0) * units(tgt));
            }
            if blocked {
                continue;
            }
            let score = gain * mp.horizon_years / price.dollars().max(1.0);
            if score > 1.0 && best.is_none_or(|b| score > b.0) {
                best = Some((score, tid, price, gain));
            }
        }
        if let Some((_, tid, price, _)) = best {
            let paid = price.min(d.systems[sid].reserve.non_negative());
            d.systems[sid].reserve -= paid;
            let sys_id = d.systems[sid].id;
            let synergy = mp.synergy as f32;
            let tgt = d.provider_mut(tid).expect("target");
            tgt.debt += price - paid;
            tgt.system = Some(sys_id);
            tgt.cost_factor *= 1.0 - synergy;
            d.systems[sid].members.push(tid);
            ctx.sink.incr(crate::metrics::MERGERS);
            ctx.sink.add_money(crate::metrics::ACQUISITION_PAYMENTS, price);
            let desc = format!("system {} acquired {} in {} for {}", sys_id.0, tid, region, price);
            event(ctx, MarketEventKind::Other, Some(tid), desc);
        }
    }
    // system-system mergers (antitrust-limited)
    for a in 0..d.systems.len() {
        if d.systems[a].members.is_empty() || d.systems[a].private_equity {
            continue;
        }
        let mut g = ctx.rng_at(StreamKind::Market, 0x4d45_5233 + a as u64, year, 72);
        if sample::uniform(&mut g) >= mp.propensity * 0.5 {
            continue;
        }
        let region = d.systems[a].region;
        let Some(b) = (0..d.systems.len()).find(|b| *b != a && *b > a && d.systems[*b].region == region && !d.systems[*b].members.is_empty() && !d.systems[*b].private_equity) else {
            continue;
        };
        let worst = [ServiceLine::InpatientMedical, ServiceLine::Emergency, ServiceLine::PrimaryCare]
            .iter()
            .map(|s| {
                let sa: f64 = d.systems[a].members.iter().map(|m| d.cap_share(region, *s, *m)).sum();
                let sb: f64 = d.systems[b].members.iter().map(|m| d.cap_share(region, *s, *m)).sum();
                sa + sb
            })
            .fold(0.0, f64::max);
        if worst > mp.antitrust_max_share {
            continue;
        }
        let moved = std::mem::take(&mut d.systems[b].members);
        let reserve = std::mem::take(&mut d.systems[b].reserve);
        let aid = d.systems[a].id;
        for m in &moved {
            if let Some(p) = d.provider_mut(*m) {
                p.system = Some(aid);
                p.cost_factor *= 1.0 - mp.synergy as f32;
            }
        }
        d.systems[a].members.extend(moved);
        d.systems[a].reserve += reserve;
        ctx.sink.incr(crate::metrics::MERGERS);
        let desc = format!("systems {} and {} merged in {}", a, b, region);
        event(ctx, MarketEventKind::Other, None, desc);
    }
    let _: Option<Cap> = None;
    let _: Option<Capability> = None;
}

/// Private-equity platforms buy independent providers of the roll-up types.
fn pe_rollups(d: &mut Delivery, ctx: &mut Ctx, ents: &mut Enterprises) {
    let m = *ctx.macro_state();
    let mp = d.p.merger.clone();
    let year = ctx.year().0;
    let rate = (m.policy_rate + m.credit_spread + d.p.finance.risk_premium_pe).max(0.005);
    let leverage = mp.pe_leverage_base * (mp.pe_reference_rate / rate).powf(mp.pe_leverage_rate_elasticity);
    for r in 0..d.regions.len() {
        let rid = d.regions[r].id;
        let mut g = ctx.rng_at(StreamKind::Market, hash_combine(0x5045_0000, r as u64), year, 81);
        let platforms = sample::poisson(&mut g, mp.pe_platforms_per_region);
        if platforms == 0 {
            continue;
        }
        let sys_idx = match d.systems.iter().position(|s| s.private_equity && s.region == rid) {
            Some(i) => i,
            None => {
                let id = SystemId(d.systems.len() as u32);
                d.systems.push(System { id, region: rid, members: vec![], reserve: Money::ZERO, private_equity: true });
                d.systems.len() - 1
            }
        };
        let mut budget = platforms as f64 * mp.pe_equity * d.regions[r].abs_scale * (1.0 + leverage);
        let mut targets: Vec<(f64, EnterpriseId, Money)> = d
            .providers_iter()
            .filter(|p| p.home.idx() == r && p.system.is_none() && p.ptype.pe_target() && matches!(p.ownership, Ownership::ForProfit | Ownership::PhysicianOwned))
            .map(|p| {
                let rev = p.last_books.revenue.dollars().max(1.0);
                let margin = p.last_books.profit().dollars() / rev;
                (margin, p.id, Money::from_dollars(mp.price_revenue_multiple * rev))
            })
            .collect();
        targets.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal).then(a.1.cmp(&b.1)));
        let mut deals = 0;
        for (_, tid, price) in targets {
            if deals >= 4 || price.dollars() > budget || price <= Money::ZERO {
                continue;
            }
            budget -= price.dollars();
            deals += 1;
            let sys_id = d.systems[sys_idx].id;
            let bump = mp.pe_price_bump as f32;
            let lbo = price.mul_f64(mp.pe_lbo_debt_share);
            let tgt = d.provider_mut(tid).expect("target");
            tgt.ownership = Ownership::PrivateEquity;
            tgt.price_bump = bump;
            tgt.debt += lbo;
            tgt.system = Some(sys_id);
            d.systems[sys_idx].members.push(tid);
            ctx.sink.incr(crate::metrics::PE_ACQUISITIONS);
            ctx.sink.incr(crate::metrics::MERGERS);
            ctx.sink.add_money(crate::metrics::ACQUISITION_PAYMENTS, price);
            let desc = format!("private-equity platform acquired {} in {} for {}", tid, rid, price);
            event(ctx, MarketEventKind::Other, Some(tid), desc);
        }
    }
    let _ = ents;
}

/// Annual gauges.
fn publish_annual(d: &mut Delivery, ctx: &mut Ctx) {
    for s in ServiceLine::ALL.iter().copied() {
        let mut tot = 0.0;
        let mut n = 0.0;
        for r in 0..d.regions.len() {
            let h = d.hhi(d.regions[r].id, s);
            if h > 0.0 {
                tot += h;
                n += 1.0;
            }
        }
        if n > 0.0 {
            ctx.sink.set_gauge(crate::metrics::HHI[s.index()], tot / n);
        }
    }
    let (mut hosp, mut hosp_sys, mut all, mut pe) = (0.0, 0.0, 0.0, 0.0);
    let (mut margin_sum, mut margin_n) = (0.0, 0.0);
    for pv in d.providers_iter() {
        all += 1.0;
        if pv.ownership == Ownership::PrivateEquity {
            pe += 1.0;
        }
        if pv.ptype.is_hospital() {
            hosp += 1.0;
            if pv.system.is_some() {
                hosp_sys += 1.0;
            }
        }
        let rev = pv.last_books.revenue.dollars();
        if rev > 0.0 {
            margin_sum += pv.last_books.profit().dollars() / rev;
            margin_n += 1.0;
        }
    }
    if hosp > 0.0 {
        ctx.sink.set_gauge(crate::metrics::HOSPITAL_SYSTEM_SHARE, hosp_sys / hosp);
    }
    if all > 0.0 {
        ctx.sink.set_gauge(crate::metrics::PE_SHARE, pe / all);
    }
    if margin_n > 0.0 {
        ctx.sink.set_gauge(crate::metrics::MEAN_MARGIN, margin_sum / margin_n);
    }
    let k = d.national_scale();
    let rep_hosp: f64 = k * d.providers_iter().filter(|p| p.ptype.is_hospital()).map(|p| p.represents as f64).sum::<f64>();
    let rep_all: f64 = k * d.providers_iter().map(|p| p.represents as f64).sum::<f64>();
    ctx.sink.set_gauge(crate::metrics::REPRESENTED_HOSPITALS, rep_hosp);
    ctx.sink.set_gauge(crate::metrics::REPRESENTED_PROVIDERS, rep_all);
    ctx.sink.set_gauge(crate::metrics::MARKET_POPULATION, d.market_population());
    ctx.sink.set_gauge(crate::metrics::PRIVATE_TO_MEDICARE, crate::pricing::private_to_medicare(d));
    let nreg = d.regions.len().max(1) as f64;
    for c in 0..5 {
        let fill: f64 = d.regions.iter().map(|r| r.work.fill[c]).sum::<f64>() / nreg;
        let wage: f64 = d.regions.iter().map(|r| r.work.wage[c]).sum::<f64>() / nreg;
        ctx.sink.set_gauge(crate::metrics::WORKFORCE_FILL[c], fill);
        ctx.sink.set_gauge(crate::metrics::WORKFORCE_WAGE[c], wage);
    }
    let ai: f64 = d.regions.iter().map(|r| r.ai_share).sum::<f64>() / nreg;
    ctx.sink.set_gauge(crate::metrics::AI_SHARE, ai);
}
