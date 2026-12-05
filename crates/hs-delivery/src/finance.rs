//! Monthly cycle: capacity reset, shocks, settlement, fixed costs, interest,
//! backlog, reputation, insolvency and exit.
//!
//! # Money
//! All cash flows pass through [`Provider::receive`] and [`Provider::pay`], which keep a
//! lifetime ledger and a pending delta; the delta is added to the enterprise's `capital` at
//! settlement and at month end. Revenue arrives at [`settle`] (what was actually collected);
//! marginal costs and billing overhead are paid at booking; labour, capital, interest and
//! quality spending are paid at month end. Bad debt and charity write-offs are *not* cash flows:
//! they are the part of the bill that never arrives.
//!
//! # Insolvency
//! A provider whose capital stays below `-insolvency_floor_months` of fixed cost for
//! `insolvency_grace_months` months is rescued from its system's reserve (up to
//! `system_bailout_max_share` of it) if it belongs to a system with enough cash; otherwise it exits
//! (`Exited(Insolvent)`, `enterprise_exited` in the sink).

use crate::seed::{ai_service, risk_premium};
use crate::types::*;
use crate::{Delivery, Provider};
use hs_core::care::ServiceLine;
use hs_core::ctx::Ctx;
use hs_core::enterprise::ExitReason;
use hs_core::macroecon::ShockKind;
use hs_core::sink::keys;
use hs_core::units::Money;
use hs_market_api::{Enterprises, Settlement};

pub(super) fn flush(pv: &mut Provider, ents: &mut Enterprises) {
    if pv.pending != Money::ZERO {
        let e = ents.get_mut(pv.id);
        e.capital += pv.pending;
        pv.pending = Money::ZERO;
    }
}

/// Staffing factor of a service line at a provider: the scarcest input among its clinician categories.
pub(crate) fn staff_factor(d: &Delivery, pv: &Provider, s: ServiceLine) -> f64 {
    let reg = &d.regions[pv.home.idx()];
    let sp = &d.p.svc[s.index()];
    let np = (sp.np_sub * reg.np_factor).clamp(0.0, 0.95);
    let ai = if ai_service(s) { reg.ai_share } else { 0.0 };
    let mut f: f64 = 1.0;
    if sp.fte_phys > 0.0 && (1.0 - np - ai) > 0.0 {
        f = f.min(reg.work.fill[physician_category(s).index()]);
    }
    if sp.fte_phys > 0.0 && np > 0.0 {
        f = f.min(reg.work.fill[Clinician::NpPa.index()]);
    }
    if sp.fte_nurse > 0.0 {
        f = f.min(reg.work.fill[Clinician::Nurse.index()]);
    }
    f
}

/// Start of month: cost indices, shocks, effective capacity, charity budgets.
pub(crate) fn begin_month(d: &mut Delivery, ctx: &mut Ctx, _ents: &mut Enterprises) {
    let m = *ctx.macro_state();
    d.cost_index *= 1.0 + m.cpi_inflation / 12.0;
    let month = ctx.month.0;
    let pandemic: Vec<(f64, u32, u32)> = ctx
        .shocks_now()
        .filter_map(|s| match &s.kind {
            ShockKind::Pandemic { capacity_surge, duration_months, elective_suspension_months, .. } => {
                Some((*capacity_surge, *duration_months, *elective_suspension_months))
            }
            _ => None,
        })
        .collect();
    for (surge, dur, susp) in pandemic {
        d.surge = surge;
        d.surge_until = month + dur;
        d.suspend_until = d.suspend_until.max(month + susp);
    }
    if month >= d.surge_until {
        d.surge = 0.0;
    }
    if ctx.policy_change_now().is_some() && d.started && !ctx.is_annual_month() {
        on_policy_change(d, ctx);
    }
    let surge = d.surge;
    let share = d.p.charity.clone();
    let ids = d.active.clone();
    for id in ids {
        let mut pv = d.providers[id.idx()].take().expect("provider");
        for s in ServiceLine::ALL.iter().copied() {
            if !pv.services[s.index()].offered {
                continue;
            }
            let f = staff_factor(d, &pv, s);
            let acute = matches!(s, ServiceLine::Emergency | ServiceLine::InpatientMedical);
            let st = &mut pv.services[s.index()];
            st.cap = (st.phys_cap as f64 * f * if acute { 1.0 + surge } else { 1.0 }) as f32;
            st.used = 0.0;
            st.standing_used = 0.0;
            if !st.standing.is_empty() {
                // A standing slot lapses after two months without care (discharge, death, or a move).
                let pid = pv.id;
                let (home, si) = (&mut d.standing_home, s.index() as u8);
                let st = &mut pv.services[s.index()];
                st.standing.retain(|person, (last, _)| {
                    let keep = *last + 2 >= month;
                    if !keep && home.get(&(*person, si)) == Some(&pid) {
                        home.remove(&(*person, si));
                    }
                    keep
                });
                st.standing_units = st.standing.values().map(|(_, u)| *u).sum();
            }
        }
        let frac = match pv.ownership {
            Ownership::Nonprofit => share.nonprofit_share_of_expenses,
            Ownership::Public => share.public_share_of_expenses,
            _ => share.forprofit_share_of_expenses,
        };
        pv.charity_budget = Money::from_dollars(frac * (pv.labor_month + pv.capital_month));
        pv.charity_used = Money::ZERO;
        d.providers[id.idx()] = Some(pv);
    }
}

/// A policy change takes effect: re-derive rule-driven prices and NP scope now, and re-bargain at the next annual round.
pub(crate) fn on_policy_change(d: &mut Delivery, ctx: &mut Ctx) {
    let policy = ctx.policy().clone();
    for r in 0..d.regions.len() {
        d.regions[r].np_factor = crate::seed::np_factor(&d.p, &policy, d.regions[r].np_u);
    }
    if matches!(policy.coverage, hs_core::policy::PublicCoverage::SinglePayer) {
        for id in d.active.clone() {
            if let Some(pv) = d.provider_mut(id) {
                pv.participates = [true; PROGRAM_COUNT];
            }
        }
    }
    for r in 0..d.regions.len() {
        crate::pricing::update_list_prices_region(d, ctx, r, false);
    }
    crate::pricing::apply_price_rules(d, ctx);
    crate::pricing::refresh_price_levels(d);
}

/// Record what a booking actually yielded.
pub(crate) fn settle(d: &mut Delivery, ctx: &mut Ctx, ents: &mut Enterprises, st: &Settlement) {
    let Some(pv) = d.provider_mut(st.provider) else { return };
    let collected = st.split.collected().non_negative();
    pv.receive(collected);
    pv.books.revenue += collected;
    pv.books.revenue_public += st.split.public;
    let uncomp = st.split.uncompensated.non_negative();
    let wo = st.provider_charity.non_negative().min(uncomp);
    let bad = uncomp - wo;
    pv.books.bad_debt += bad;
    pv.books.charity += wo;
    pv.charity_used += wo;
    ctx.sink.add_money(crate::metrics::BAD_DEBT, bad);
    if wo > Money::ZERO {
        ctx.sink.add_money(crate::metrics::CHARITY_CARE, wo);
        ctx.sink.add_money(keys::CHARITY_SPEND, wo);
    }
    flush(pv, ents);
}

/// End of month: fixed costs, interest, backlog, ratings, solvency, gauges.
pub(crate) fn end_month(d: &mut Delivery, ctx: &mut Ctx, ents: &mut Enterprises) {
    let m = *ctx.macro_state();
    let safe = m.policy_rate + m.credit_spread;
    let a = d.p.queue.utilization_ewma;
    let mix_a = d.p.admin.mix_ewma;
    let rep = d.p.rep.clone();
    d.operating_support_month = Money::ZERO;
    let mut exits: Vec<EnterpriseIdExit> = vec![];
    let ids = d.active.clone();
    for id in ids {
        let mut pv = d.providers[id.idx()].take().expect("provider");
        // fixed costs
        let labor = Money::from_dollars(pv.labor_month);
        let cap = Money::from_dollars(pv.capital_month);
        let rate = (safe + risk_premium(&d.p, pv.ownership)).max(0.0);
        let interest = pv.debt.mul_f64(rate / 12.0);
        let quality = Money::from_dollars(pv.quality_spend as f64 * pv.last_books.revenue.dollars() / 12.0);
        let total = labor + cap + interest + quality;
        pv.pay(total);
        pv.books.labor += labor;
        pv.books.capital += cap;
        pv.books.interest += interest;
        pv.books.nonlabor += quality;
        pv.operating_support_month = if pv.ownership == Ownership::Public {
            (labor + cap).mul_f64(d.p.finance.public_subsidy_share)
        } else { Money::ZERO };
        pv.receive(pv.operating_support_month);
        pv.books.subsidy += pv.operating_support_month;
        d.operating_support_month += pv.operating_support_month;
        // queue
        for s in 0..crate::N {
            let st = &mut pv.services[s];
            if !st.offered {
                continue;
            }
            let ef = d.elastic_factor(ServiceLine::ALL[s]);
            let c = st.cap.max(0.0) * ef as f32;
            // Units worked above physical capacity (extra shifts) cost a premium.
            let over = (st.used - st.cap.max(0.0)).max(0.0).min(c - st.cap.max(0.0));
            if over > 0.0 {
                let extra = Money::from_dollars(st.ac * over as f64 * d.p.queue.elastic_cost_premium);
                pv.pay(extra);
                pv.books.nonlabor += extra;
            }
            let st = &mut pv.services[s];
            let load = st.used + st.backlog;
            let ratio = if c > 1e-9 { load / c } else if load > 0.0 { 3.0 } else { 0.0 };
            st.util = (1.0 - a as f32) * st.util + a as f32 * ratio.min(3.0);
            st.backlog = (load - c).max(0.0).min(c.max(1e-6) * 12.0 + st.used);
        }
        // reputation
        let (sum, n) = pv.month_ratings;
        if n > 0.0 {
            pv.rating_sum += sum;
            pv.ratings_count += n;
            if pv.ratings_count as f64 > rep.max_count {
                let k = (rep.max_count / pv.ratings_count as f64) as f32;
                pv.rating_sum *= k;
                pv.ratings_count *= k;
            }
            pv.reputation = ((rep.prior_weight * 0.5 + pv.rating_sum as f64) / (rep.prior_weight + pv.ratings_count as f64)) as f32;
            pv.month_ratings = (0.0, 0.0);
        }
        // payer mix
        let total_units: f32 = pv.month_mix.iter().map(|(_, u)| *u).sum();
        if total_units > 0.0 {
            let weight = if pv.mix.is_empty() { 1.0 } else { mix_a as f32 };
            for share in pv.mix.values_mut() {
                *share *= 1.0 - weight;
            }
            for &(payer, units) in &pv.month_mix {
                *pv.mix.entry(payer).or_default() += weight * units / total_units;
            }
        }
        pv.month_mix.clear();
        flush(&mut pv, ents);
        {
            let e = ents.get_mut(id);
            e.reputation = pv.reputation;
            e.ratings_count = pv.ratings_count.round() as u32;
            e.latent_quality = pv.latent_quality;
        }
        // solvency
        let capital = ents.get(id).capital;
        let monthly_fixed = pv.labor_month + pv.capital_month;
        let floor = Money::from_dollars(-d.p.finance.insolvency_floor_months * monthly_fixed);
        if capital < floor {
            pv.insolvent_months = pv.insolvent_months.saturating_add(1);
        } else {
            pv.insolvent_months = 0;
        }
        let insolvent = pv.insolvent_months as f64 >= d.p.finance.insolvency_grace_months;
        if insolvent {
            let need = (floor - capital).abs() + Money::from_dollars(monthly_fixed);
            let rescued = match pv.system {
                Some(sid) => {
                    let sys = &mut d.systems[sid.0 as usize];
                    if sys.reserve.mul_f64(d.p.finance.system_bailout_max_share) >= need {
                        sys.reserve -= need;
                        pv.receive(need);
                        flush(&mut pv, ents);
                        true
                    } else {
                        distressed_sale(d, ctx, &mut pv, ents, need)
                    }
                }
                None => distressed_sale(d, ctx, &mut pv, ents, need),
            };
            if rescued {
                pv.insolvent_months = 0;
            } else {
                exits.push(EnterpriseIdExit(id));
            }
        }
        d.providers[id.idx()] = Some(pv);
    }
    if !exits.is_empty() {
        for e in exits {
            d.close_provider(ctx, ents, e.0, ExitReason::Insolvent);
        }
        d.rebuild_index();
    }
    publish_monthly(d, ctx);
}

/// An insolvent provider outside a system is often bought rather than closed: practices by
/// groups and hospitals by systems (most distressed rural hospitals still close). The acquirer
/// recapitalises it with outside money (like an entrant's capital) and, if the region has a system,
/// the provider joins it.
fn distressed_sale(d: &mut Delivery, ctx: &mut Ctx, pv: &mut Provider, ents: &mut Enterprises, need: Money) -> bool {
    let f = &d.p.finance;
    let prob = match pv.ptype {
        ProviderType::CriticalAccessHospital => f.distressed_sale_rural,
        t if t.is_hospital() => f.distressed_sale_hospital,
        t if t.is_virtual() => 0.0,
        _ => f.distressed_sale_practice,
    };
    // Practices and facilities are taken over once; hospitals can be (their communities and systems keep them open).
    if pv.rescued && !pv.ptype.is_hospital() {
        return false;
    }
    let mut g = ctx.rng_at(hs_core::rng::StreamKind::Market, pv.id.raw(), ctx.month.0, 91);
    if hs_core::rng::sample::uniform(&mut g) >= prob {
        return false;
    }
    pv.rescued = true;
    pv.loss_years = 0;
    // The acquirer right-sizes the provider to the volume it actually draws before recapitalising it.
    for st in pv.services.iter_mut().filter(|s| s.offered) {
        let f = (st.util as f64 / 0.8).clamp(0.4, 1.0) as f32;
        st.retire_capacity(st.phys_cap * f);
        st.cap *= f;
    }
    let m = *ctx.macro_state();
    let rate = m.policy_rate + m.credit_spread + risk_premium(&d.p, pv.ownership);
    crate::seed::staff(&d.p, &d.regions[pv.home.idx()], d.cost_index, d.wage_index, rate, pv);
    let need = need + Money::from_dollars(d.p.finance.initial_cash_months * (pv.labor_month + pv.capital_month));
    pv.receive(need);
    flush(pv, ents);
    ctx.sink.add_money(crate::metrics::ACQUISITION_PAYMENTS, need);
    ctx.sink.incr(crate::metrics::DISTRESSED_SALES);
    ctx.sink.incr(crate::metrics::MERGERS);
    // The old owner already declined an internal rescue. A sale transfers the site
    // to another owner, including an outside buyer when no local system is available.
    let buyer = d.systems.iter().find(|s| Some(s.id) != pv.system && !s.private_equity
        && s.region == pv.home && !s.members.is_empty()).map(|s| s.id);
    if let Some(seller) = pv.system.take() {
        d.systems[seller.0 as usize].members.retain(|id| *id != pv.id);
    }
    if let Some(buyer) = buyer {
        pv.system = Some(buyer);
        d.systems[buyer.0 as usize].members.push(pv.id);
        pv.cost_factor *= 1.0 - d.p.merger.synergy as f32;
    }
    true
}

struct EnterpriseIdExit(hs_core::ids::EnterpriseId);

/// Gauges that are cheap enough to publish every month, and the price index.
fn publish_monthly(d: &mut Delivery, ctx: &mut Ctx) {
    ctx.sink.set_gauge(keys::PROVIDERS, d.active.len() as f64);
    let mut wait_num = [0.0f64; crate::N];
    let mut util_num = [0.0f64; crate::N];
    let mut den = [0.0f64; crate::N];
    for pv in d.providers_iter() {
        for s in 0..crate::N {
            let st = &pv.services[s];
            if !st.offered || st.cap <= 0.0 {
                continue;
            }
            let c = st.cap as f64;
            let rho = (st.util as f64).max((st.backlog / st.cap) as f64);
            let rc = rho.min(d.p.queue.rho_cap);
            let mut w = d.p.svc[s].base_wait * rc / (1.0 - rc);
            if rho > d.p.queue.rho_cap {
                w += 30.0 * (rho - d.p.queue.rho_cap);
            }
            wait_num[s] += c * w.min(d.p.queue.max_wait_days);
            util_num[s] += c * st.util as f64;
            den[s] += c;
        }
    }
    for s in 0..crate::N {
        if den[s] > 0.0 {
            ctx.sink.set_gauge(crate::metrics::WAIT_DAYS[s], wait_num[s] / den[s]);
            ctx.sink.set_gauge(crate::metrics::UTILIZATION[s], util_num[s] / den[s]);
        }
    }
    if d.admin_episodes > 0.0 {
        ctx.sink.set_gauge(crate::metrics::ADMIN_PER_EPISODE, d.admin_sum / d.admin_episodes);
    }
    // price index: 1.0 = first measured month
    let levels = d.price_levels;
    if levels.iter().any(|x| *x > 0.0) {
        if d.price_base.is_none() || !ctx.is_measuring() {
            d.price_base = Some(levels);
        }
        let base = d.price_base.expect("base");
        for s in ServiceLine::ALL.iter().copied() {
            let b = base[s.index()];
            ctx.sink.set_price_index(s, if b > 0.0 { levels[s.index()] / b } else { 1.0 });
        }
    }
    ctx.sink.record_price_point(ctx.month);
}
