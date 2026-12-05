//! List prices, public-program prices, annual bargaining with private
//! payers, and the policy price rules.
//!
//! # List and cash prices
//! * Chargemaster = `max(chargemaster_mult x average cost, over_max x highest negotiated rate,
//!   last year's chargemaster x (1 + ratchet x medical inflation))`. The ratchet applies once per annual round
//!   (see `update_list_prices_region`); other refreshes of list prices do not ratchet.
//! * Self-pay (cash) price: `chargemaster x (1 - cash_discount)`. Where posted prices are
//!   required, it is pulled toward the competitive cost-plus price
//!   `ac x (1 + cash_markup_base + market_power_markup x system_share)` with weight `posted_discipline`.
//! * Providers that post prices by choice (cash-price surgical centers, retail, telehealth)
//!   set `ac x (1 + markup)` with `markup = posted_markup_max / (1 + beta x rival posters)`, floored:
//!   more posting rivals lower posted prices.
//!
//! # Public programs
//! Prices come from `CoverageView::administered_unit_price`; when coverage supplies none,
//! a Medicare-like fallback (`medicare_to_cost x` regional average cost, times
//! `medicaid_to_medicare` for Medicaid) is used. Critical-access hospitals are paid at
//! least `critical_access_cost_multiple x` their own cost by Medicare. Participation of providers in
//! each program follows a fixed idiosyncratic taste against an acceptance probability that
//! scales with the rate relative to cost; hospitals take Medicare and (when nonprofit or public) Medicaid; under a single-payer
//! policy everyone participates.
//!
//! # Private payers
//! Annual Nash bargaining per (provider, payer) over a bundle of service lines (see
//! [`crate::bargain`]); a contract with no zone of agreement leaves the provider out of
//! that payer's network (narrow networks emerge).
//!
//! # Policy rules applied after bargaining
//! all-payer rate setting (Medicare multiple), single price for all payers, site-neutral caps
//! for hospital outpatient sites. Reference pricing caps the payer's walk-away price.

use crate::bargain::{self, PriceInputs};
use crate::types::*;
use crate::{Delivery, N};
use hs_core::care::ServiceLine;
use hs_core::ctx::Ctx;
use hs_core::policy::RateSetting;
use hs_core::rng::{hash_combine, sample, StreamKind};
use hs_core::units::Money;
use hs_market_api::{CoverageView, Enterprises, PayerKey, PublicProgram};
use std::collections::BTreeMap;

/// A unit price and whether it applies in network.
#[derive(Clone, Copy, Debug)]
pub struct Quote {
    /// Price per unit.
    pub price: Money,
    /// The provider is in network for this payer.
    pub in_network: bool,
}

impl Delivery {
    /// Unit price quoted to a payer (ignoring surprise-billing rules, which need the policy).
    /// Out-of-network quotes carry the chargemaster.
    pub(crate) fn quote_unit(&self, pv: &crate::Provider, payer: PayerKey, s: ServiceLine) -> Option<Quote> {
        let st = &pv.services[s.index()];
        if !st.offered {
            return None;
        }
        match payer {
            PayerKey::Cash => Some(Quote { price: st.cash_price, in_network: true }),
            PayerKey::Public(prog) => {
                let i = program_index(prog);
                let rate = pv.public_rate[i][s.index()];
                if pv.participates[i] && rate > Money::ZERO {
                    Some(Quote { price: rate, in_network: true })
                } else {
                    Some(Quote { price: st.cash_price, in_network: false })
                }
            }
            PayerKey::Product(_) => match pv.contracts.get(&payer) {
                Some(c) if c.in_network => Some(Quote { price: c.eff[s.index()], in_network: true }),
                Some(_) => Some(Quote { price: st.chargemaster, in_network: false }),
                None => Some(Quote { price: pv.default_rate[s.index()], in_network: true }),
            },
        }
    }
}

fn ratchet_floor(old: Money, infl: f64, ratchet: f64) -> Money {
    old.mul_f64(1.0 + ratchet * infl.max(0.0))
}

/// Chargemaster and cash prices for the providers homed in region `r`.
///
/// `annual_step` is `true` for exactly one call per annual round (the one before bargaining): only that call applies
/// the inflation ratchet. Other refreshes (after bargaining, an entrant opening, a policy change) re-derive prices
/// from costs and contracts but must not ratchet again; every extra ratchet is another year of inflation, and with
/// an entrant or two per region each year the chargemasters compounded at about 50% a year.
pub(crate) fn update_list_prices_region(d: &mut Delivery, ctx: &Ctx, r: usize, annual_step: bool) {
    let policy = ctx.policy();
    let infl = if annual_step { ctx.macro_state().medical_price_inflation } else { 0.0 };
    let ids: Vec<_> = d.active.iter().copied().filter(|id| d.providers[id.idx()].as_ref().is_some_and(|p| p.home.idx() == r)).collect();
    // Posting rivals per service (all providers visible in the region).
    let mut posters = [0usize; N];
    for s in 0..N {
        let l = d.index[r][s].iter().chain(d.virtual_index[s].iter());
        posters[s] = l.filter(|id| d.providers[id.idx()].as_ref().is_some_and(|p| p.posts_prices)).count();
    }
    let rid = d.regions[r].id;
    for id in ids {
        let mut pv = d.providers[id.idx()].take().expect("provider");
        let mult = d.p.ty[pv.ptype.index()].chargemaster_mult;
        for s in ServiceLine::ALL.iter().copied() {
            if !pv.services[s.index()].offered {
                continue;
            }
            let share = d.unit_share(rid, s, id);
            let st = &mut pv.services[s.index()];
            let max_rate = pv.contracts.values().filter(|c| c.in_network).map(|c| c.raw[s.index()]).max().unwrap_or(Money::ZERO);
            let mut cm = Money::from_dollars(st.ac * mult)
                .max(max_rate.mul_f64(d.p.price.chargemaster_over_max_rate))
                .max(ratchet_floor(st.chargemaster, infl, d.p.price.chargemaster_ratchet));
            let comp = st.ac * (1.0 + d.p.price.cash_markup_base + d.p.price.market_power_markup * share);
            let cash = if pv.posts_prices {
                let rivals = posters[s.index()].saturating_sub(1) as f64;
                let m = (d.p.price.posted_markup_max / (1.0 + d.p.price.posted_competition_beta * rivals))
                    .clamp(d.p.price.posted_markup_min, d.p.price.posted_markup_max);
                cm = Money::from_dollars(st.ac * (1.0 + m));
                st.ac * (1.0 + m)
            } else {
                let base = cm.dollars() * (1.0 - d.p.price.cash_discount);
                if policy.prices.posted_prices {
                    let w = d.p.price.posted_discipline;
                    base * (1.0 - w) + comp * w
                } else {
                    base
                }
            };
            st.chargemaster = cm;
            st.cash_price = Money::from_dollars(cash.min(cm.dollars()));
        }
        d.providers[id.idx()] = Some(pv);
    }
}

/// Medicare-type benchmark for a region and service from coverage (Medicare, else single payer, else Medicaid grossed up), or the cost-based fallback.
fn benchmark(d: &Delivery, coverage: Option<&dyn CoverageView>, r: usize, s: ServiceLine) -> f64 {
    let fallback = d.regions[r].avg_ac[s.index()] * d.p.svc[s.index()].medicare_ratio;
    let Some(cv) = coverage else { return fallback };
    let rid = d.regions[r].id;
    for prog in [PublicProgram::Medicare, PublicProgram::SinglePayer, PublicProgram::UniversalBasic] {
        if let Some(m) = cv.administered_unit_price(prog, s, rid)
            && m > Money::ZERO {
                return m.dollars();
            }
    }
    if let Some(m) = cv.administered_unit_price(PublicProgram::Medicaid, s, rid)
        && m > Money::ZERO {
            return m.dollars() / d.p.price.medicaid_to_medicare;
        }
    fallback
}

/// Refresh administered public prices, benchmarks and public-program participation.
/// With `only = None` every active provider is refreshed and the regional benchmarks are recomputed
/// from `coverage` (or from cost when there is none); with a subset, existing benchmarks are kept.
pub(crate) fn refresh_public_rates(d: &mut Delivery, ctx: &Ctx, coverage: Option<&dyn CoverageView>, only: Option<&[hs_core::ids::EnterpriseId]>) {
    let single_payer = matches!(ctx.policy().coverage, hs_core::policy::PublicCoverage::SinglePayer);
    if only.is_none() {
        for r in 0..d.regions.len() {
            for s in ServiceLine::ALL.iter().copied() {
                let b = benchmark(d, coverage, r, s);
                d.regions[r].bench[s.index()] = b;
            }
        }
    }
    let ids: Vec<_> = only.map_or_else(|| d.active.clone(), |o| o.to_vec());
    for id in ids {
        let mut pv = d.providers[id.idx()].take().expect("provider");
        let r = pv.home.idx();
        let rid = d.regions[r].id;
        for (i, prog) in PROGRAMS.iter().enumerate() {
            let medicaid_factor = if *prog == PublicProgram::Medicaid { d.p.price.medicaid_to_medicare } else { 1.0 };
            let (mut rr_sum, mut ref_sum, mut n_s) = (0.0, 0.0, 0.0);
            for s in ServiceLine::ALL.iter().copied() {
                let st = &pv.services[s.index()];
                if !st.offered {
                    pv.public_rate[i][s.index()] = Money::ZERO;
                    continue;
                }
                let reference = d.regions[r].avg_ac[s.index()] * d.p.svc[s.index()].medicare_ratio * medicaid_factor;
                let fallback = d.regions[r].bench[s.index()] * medicaid_factor;
                let admin = coverage.and_then(|c| c.administered_unit_price(*prog, s, rid)).filter(|m| *m > Money::ZERO);
                let mut price = admin.map_or(fallback, |m| m.dollars());
                if *prog == PublicProgram::Medicare && pv.ptype == ProviderType::CriticalAccessHospital {
                    price = price.max(d.p.price.critical_access_cost_multiple * st.ac);
                }
                pv.public_rate[i][s.index()] = Money::from_dollars(price);
                if st.ac > 0.0 {
                    rr_sum += price / st.ac * st.phys_cap as f64;
                    ref_sum += reference / st.ac * st.phys_cap as f64;
                    n_s += st.phys_cap as f64;
                }
            }
            let (rr, rf) = if n_s > 0.0 { (rr_sum / n_s, ref_sum / n_s) } else { (1.0, 1.0) };
            let f = if rf > 0.0 { (rr / rf).clamp(0.2, 1.25) } else { 1.0 };
            let tp = &d.p.ty[pv.ptype.index()];
            pv.participates[i] = if single_payer {
                true
            } else if *prog == PublicProgram::Medicaid {
                (pv.ptype.is_hospital() && pv.ownership.charitable()) || (pv.taste[1] as f64) < tp.medicaid_accept * f
            } else {
                pv.ptype.is_hospital() || (pv.taste[0] as f64) < tp.medicare_accept * f
            };
        }
        d.providers[id.idx()] = Some(pv);
    }
}

/// Provisional rate for payers with no contract: the mean negotiated rate when there is one,
/// else a markup over cost.
pub(crate) fn set_default_rates(d: &mut Delivery) {
    let ids = d.active.clone();
    for id in ids {
        let pv = d.providers[id.idx()].as_mut().expect("provider");
        for s in 0..N {
            if !pv.services[s].offered {
                continue;
            }
            let rates: Vec<Money> = pv.contracts.values().filter(|c| c.in_network).map(|c| c.eff[s]).filter(|m| *m > Money::ZERO).collect();
            let base = if rates.is_empty() {
                Money::from_dollars(pv.services[s].ac * d.p.price.initial_private_over_cost)
            } else {
                Money::from_cents(rates.iter().map(|m| m.cents()).sum::<i64>() / rates.len() as i64)
            };
            pv.default_rate[s] = base.mul_f64(d.p.bargain.provisional_new_payer);
        }
    }
}

/// Annual bargaining with every private payer. Returns `(contracts negotiated, failed)`.
pub(crate) fn negotiate(d: &mut Delivery, ctx: &mut Ctx, ents: &Enterprises, coverage: &dyn CoverageView) -> (u32, u32) {
    let policy = ctx.policy().clone();
    let protected = policy.prices.surprise_billing_protection;
    let year = ctx.year().0;
    let (mut n_ok, mut n_fail) = (0u32, 0u32);
    for r in 0..d.regions.len() {
        let rid = d.regions[r].id;
        let payers = coverage.payers_in(rid);
        let mut enroll_total = 0.0;
        let mut public_enroll = 0.0;
        let mut w_medicare = 0.0;
        let mut w_medicaid = 0.0;
        for q in &payers {
            let e = coverage.enrollment(*q, rid) as f64;
            enroll_total += e;
            if let PayerKey::Public(p) = q {
                public_enroll += e;
                match p {
                    PublicProgram::Medicaid => w_medicaid += e,
                    _ => w_medicare += e,
                }
            }
        }
        let enroll_total = enroll_total.max(1.0);
        d.regions[r].public_share = (public_enroll / enroll_total).clamp(0.0, 1.0);
        let products: Vec<PayerKey> = payers.iter().copied().filter(|q| matches!(q, PayerKey::Product(_))).collect();
        let ids: Vec<_> = d.active.iter().copied().filter(|id| d.providers[id.idx()].as_ref().is_some_and(|p| p.home.idx() == r)).collect();
        // Shares of bargaining units, by provider and service.
        let mut unit_shares: BTreeMap<_, [f64; N]> = BTreeMap::new();
        for id in &ids {
            let mut a = [0.0; N];
            for s in ServiceLine::ALL.iter().copied() {
                if d.providers[id.idx()].as_ref().is_some_and(|p| p.offers(s)) {
                    a[s.index()] = d.unit_share(rid, s, *id);
                }
            }
            unit_shares.insert(*id, a);
        }
        for id in ids {
            let mut pv = d.providers[id.idx()].take().expect("provider");
            let aggr = ents.get(id).conduct.margin_aggressiveness as f64;
            let margin = bargain::required_margin(&d.p.bargain, pv.ownership) + pv.price_bump as f64;
            let public_share = pv.public_share().unwrap_or(d.regions[r].public_share).clamp(0.0, 0.97);
            let rep_adj = d.p.bargain.quality_premium * (pv.reputation as f64 - 0.5);
            // public average price by service
            let mut public_avg = [0.0f64; N];
            for s in 0..N {
                let (a, b) = (pv.public_rate[program_index(PublicProgram::Medicare)][s].dollars(), pv.public_rate[program_index(PublicProgram::Medicaid)][s].dollars());
                let wsum = w_medicare + w_medicaid;
                public_avg[s] = if wsum > 0.0 { (a * w_medicare + b * w_medicaid) / wsum } else { a };
            }
            let shares = unit_shares.get(&id).copied().unwrap_or([0.0; N]);
            pv.contracts.retain(|k, _| products.contains(k));
            for q in &products {
                let s_q = coverage.enrollment(*q, rid) as f64 / enroll_total;
                let beta = bargain::provider_weight(&d.p.bargain, pv.ownership, aggr, s_q, pv.price_bump as f64);
                let key = match q { PayerKey::Product(p) => p.0, _ => 0 };
                let mut g = ctx.rng_at(StreamKind::Market, hash_combine(id.raw(), key as u64), year, 11);
                let noise = sample::normal(&mut g, 0.0, d.p.bargain.noise_sd).exp();
                let mut surplus = 0.0;
                let mut price = [0.0f64; N];
                let mut any = false;
                for s in ServiceLine::ALL.iter().copied() {
                    let st = &pv.services[s.index()];
                    if !st.offered {
                        continue;
                    }
                    any = true;
                    let reg = &d.regions[r];
                    let p_sub = reg.payer_price.get(q).map(|a| a[s.index()]).filter(|x| *x > 0.0).unwrap_or(reg.avg_ac[s.index()] * d.p.price.initial_private_over_cost);
                    let bench = reg.bench[s.index()];
                    let ref_cap = if policy.prices.reference_pricing && is_shoppable_service(s) {
                        coverage.reference_price(*q, s, rid).filter(|m| *m > Money::ZERO).map(|m| m.dollars() * (1.0 + d.p.price.reference_tolerance))
                    } else {
                        None
                    };
                    let inp = PriceInputs {
                        ac: st.ac,
                        margin,
                        oon_pay: if protected { p_sub } else { st.chargemaster.dollars() * d.p.bargain.oon_collect_rate },
                        public_shortfall: (st.ac - public_avg[s.index()]).max(0.0),
                        public_share,
                        util: st.util as f64,
                        p_sub,
                        value: d.p.bargain.payer_value_multiple * bench,
                        loss: bargain::leverage_loss(&d.p.bargain, shares[s.index()]),
                        noise,
                        quality_adj: rep_adj,
                        ref_cap,
                    };
                    let rsv = bargain::reservation(&d.p.bargain, &inp);
                    let t = bargain::walk_away(&d.p.bargain, &inp);
                    surplus += st.phys_cap as f64 * (t - rsv);
                    price[s.index()] = (beta * t + (1.0 - beta) * rsv).max(st.mc);
                }
                if !any {
                    continue;
                }
                let ok = surplus >= 0.0;
                let mut raw = [Money::ZERO; N];
                for s in 0..N {
                    raw[s] = Money::from_dollars(price[s]);
                }
                pv.contracts.insert(*q, crate::Contract { in_network: ok, raw, eff: raw });
                if ok { n_ok += 1 } else { n_fail += 1 }
            }
            // Contracting overhead (real-scale amount x abs_scale), once per year.
            let scale = if pv.opening_facility.is_some() { d.regions[r].ratio } else { d.regions[r].abs_scale };
            let overhead = Money::from_dollars(d.p.ty[pv.ptype.index()].contract_cost * scale * products.len() as f64);
            pv.pay(overhead);
            pv.books.contracting += overhead;
            ctx.sink.add_money(hs_core::sink::keys::ADMIN_PROVIDER, overhead);
            d.providers[id.idx()] = Some(pv);
        }
    }
    (n_ok, n_fail)
}

/// Apply the policy price rules to negotiated prices (`raw` to `eff`), cash prices and defaults.
pub(crate) fn apply_price_rules(d: &mut Delivery, ctx: &Ctx) {
    let policy = ctx.policy();
    let ids = d.active.clone();
    // Non-hospital benchmarks for site-neutral payment: per region, service, payer.
    let mut neutral: BTreeMap<(usize, usize, PayerKey), (f64, f64)> = BTreeMap::new();
    if policy.prices.site_neutral {
        for id in &ids {
            let pv = d.providers[id.idx()].as_ref().expect("provider");
            if pv.ptype.is_hospital_outpatient_site() || pv.ptype.is_virtual() {
                continue;
            }
            for s in ServiceLine::ALL.iter().copied() {
                if !is_site_neutral_service(s) || !pv.offers(s) {
                    continue;
                }
                let w = pv.services[s.index()].phys_cap as f64;
                let mut add = |k: PayerKey, price: Money| {
                    if price > Money::ZERO {
                        let e = neutral.entry((pv.home.idx(), s.index(), k)).or_insert((0.0, 0.0));
                        e.0 += w * price.dollars();
                        e.1 += w;
                    }
                };
                add(PayerKey::Cash, pv.services[s.index()].cash_price);
                for (k, c) in &pv.contracts {
                    if c.in_network {
                        add(*k, c.raw[s.index()]);
                    }
                }
                add(PayerKey::Public(PublicProgram::Medicare), pv.public_rate[0][s.index()]);
            }
        }
    }
    for id in ids {
        let mut pv = d.providers[id.idx()].take().expect("provider");
        let r = pv.home.idx();
        for s in ServiceLine::ALL.iter().copied() {
            let si = s.index();
            if !pv.services[si].offered {
                continue;
            }
            for c in pv.contracts.values_mut() {
                c.eff[si] = c.raw[si];
            }
            // all-payer rate setting
            if let RateSetting::MedicareMultiple { multiple } = policy.prices.all_payer_rate_setting {
                let reg_price = Money::from_dollars(d.regions[r].bench[si] * multiple as f64);
                for c in pv.contracts.values_mut() {
                    c.eff[si] = reg_price;
                    c.in_network = true;
                }
                pv.services[si].cash_price = reg_price.min(pv.services[si].chargemaster.max(reg_price));
                pv.default_rate[si] = reg_price;
            } else if policy.prices.single_price_all_payers {
                let mut num = 0.0;
                let mut den = 0.0;
                for (k, c) in &pv.contracts {
                    if c.in_network {
                        let w = pv.mix.get(k).copied().unwrap_or(1.0).max(0.05) as f64;
                        num += w * c.raw[si].dollars();
                        den += w;
                    }
                }
                if den > 0.0 {
                    let one = Money::from_dollars(num / den);
                    for c in pv.contracts.values_mut().filter(|c| c.in_network) {
                        c.eff[si] = one;
                    }
                    pv.services[si].cash_price = one;
                }
            }
            // site-neutral cap for hospital sites
            if policy.prices.site_neutral && pv.ptype.is_hospital_outpatient_site() && is_site_neutral_service(s) {
                let tol = 1.0 + d.p.price.site_neutral_tolerance;
                let cap = |k: PayerKey| neutral.get(&(r, si, k)).filter(|e| e.1 > 0.0).map(|e| Money::from_dollars(e.0 / e.1 * tol));
                if let Some(c) = cap(PayerKey::Cash) {
                    pv.services[si].cash_price = pv.services[si].cash_price.min(c);
                }
                let keys: Vec<PayerKey> = pv.contracts.keys().copied().collect();
                for k in keys {
                    if let Some(c) = cap(k).or_else(|| cap(PayerKey::Cash)) {
                        let ct = pv.contracts.get_mut(&k).expect("contract");
                        ct.eff[si] = ct.eff[si].min(c);
                    }
                }
                if let Some(c) = cap(PayerKey::Public(PublicProgram::Medicare)) {
                    for i in 0..PROGRAM_COUNT {
                        if pv.public_rate[i][si] > c {
                            pv.public_rate[i][si] = c;
                        }
                    }
                }
            }
        }
        d.providers[id.idx()] = Some(pv);
    }
    set_default_rates_keep_apr(d, policy.prices.all_payer_rate_setting);
    update_region_payer_prices(d);
}

fn set_default_rates_keep_apr(d: &mut Delivery, apr: RateSetting) {
    if matches!(apr, RateSetting::Off) {
        set_default_rates(d);
    }
}

/// Regional mean unit price by payer (capacity weighted, in-network contracts), the substitutes' price in next year's bargaining.
pub(crate) fn update_region_payer_prices(d: &mut Delivery) {
    for r in 0..d.regions.len() {
        let mut acc: BTreeMap<PayerKey, ([f64; N], [f64; N])> = BTreeMap::new();
        for id in &d.active {
            let pv = d.providers[id.idx()].as_ref().expect("provider");
            if pv.home.idx() != r {
                continue;
            }
            for (k, c) in &pv.contracts {
                if !c.in_network {
                    continue;
                }
                let e = acc.entry(*k).or_insert(([0.0; N], [0.0; N]));
                for s in 0..N {
                    if pv.services[s].offered && c.eff[s] > Money::ZERO {
                        let w = pv.services[s].phys_cap as f64;
                        e.0[s] += w * c.eff[s].dollars();
                        e.1[s] += w;
                    }
                }
            }
        }
        d.regions[r].payer_price = acc
            .into_iter()
            .map(|(k, (num, den))| {
                let mut a = [0.0; N];
                for s in 0..N {
                    a[s] = if den[s] > 0.0 { num[s] / den[s] } else { 0.0 };
                }
                (k, a)
            })
            .collect();
    }
}

/// Capacity-weighted mean private price per unit by service (contract average, provisional rate when no contract).
pub fn private_price_levels(d: &Delivery) -> [f64; N] {
    let mut num = [0.0f64; N];
    let mut den = [0.0f64; N];
    for pv in d.providers_iter() {
        for s in 0..N {
            let st = &pv.services[s];
            if !st.offered {
                continue;
            }
            let rates: Vec<f64> = pv.contracts.values().filter(|c| c.in_network).map(|c| c.eff[s].dollars()).collect();
            let p = if rates.is_empty() { pv.default_rate[s].dollars() } else { rates.iter().sum::<f64>() / rates.len() as f64 };
            num[s] += st.phys_cap as f64 * p;
            den[s] += st.phys_cap as f64;
        }
    }
    std::array::from_fn(|s| if den[s] > 0.0 { num[s] / den[s] } else { 0.0 })
}

/// Update `d.price_levels` as a **chained** index: the level moves by the capacity-weighted change in the
/// rates of providers present at both the previous and this refresh, so openings, closures and the mix of
/// cheap and dear providers do not move it (a plain weighted mean over the providers alive jumps whenever the
/// set of providers changes, which in a small sample is every year).
pub fn refresh_price_levels(d: &mut Delivery) {
    let plain = private_price_levels(d);
    if d.price_levels.iter().all(|x| *x <= 0.0) {
        d.price_levels = plain;
    }
    let mut num_new = [0.0f64; N];
    let mut num_old = [0.0f64; N];
    let mut cur: Vec<(usize, [f64; N])> = Vec::new();
    for pv in d.providers_iter() {
        let mut rates = [0.0f64; N];
        for s in 0..N {
            let st = &pv.services[s];
            if !st.offered {
                continue;
            }
            let r: Vec<f64> = pv.contracts.values().filter(|c| c.in_network).map(|c| c.eff[s].dollars()).collect();
            let p = if r.is_empty() { pv.default_rate[s].dollars() } else { r.iter().sum::<f64>() / r.len() as f64 };
            rates[s] = p;
            let old = d.price_prev.get(pv.id.idx()).map_or(0.0, |x| x[s]);
            if old > 0.0 && p > 0.0 {
                num_new[s] += st.phys_cap as f64 * p;
                num_old[s] += st.phys_cap as f64 * old;
            }
        }
        cur.push((pv.id.idx(), rates));
    }
    for s in 0..N {
        if num_old[s] > 0.0 && d.price_levels[s] > 0.0 {
            d.price_levels[s] *= num_new[s] / num_old[s];
        } else if d.price_levels[s] <= 0.0 {
            d.price_levels[s] = plain[s];
        }
    }
    d.price_prev.iter_mut().for_each(|x| *x = [0.0; N]);
    for (i, r) in cur {
        if d.price_prev.len() <= i {
            d.price_prev.resize(i + 1, [0.0; N]);
        }
        d.price_prev[i] = r;
    }
}

/// Capacity-weighted mean of private price over the Medicare-type benchmark, for hospital providers.
pub fn private_to_medicare(d: &Delivery) -> f64 {
    let (mut num, mut den) = (0.0, 0.0);
    for pv in d.providers_iter() {
        if !pv.ptype.is_hospital() {
            continue;
        }
        for s in 0..N {
            let st = &pv.services[s];
            let m = pv.public_rate[0][s].dollars();
            if !st.offered || m <= 0.0 {
                continue;
            }
            let rates: Vec<f64> = pv.contracts.values().filter(|c| c.in_network).map(|c| c.eff[s].dollars()).collect();
            let p = if rates.is_empty() { pv.default_rate[s].dollars() } else { rates.iter().sum::<f64>() / rates.len() as f64 };
            let w = st.phys_cap as f64 * m;
            num += w * (p / m);
            den += w;
        }
    }
    if den > 0.0 { num / den } else { 0.0 }
}
