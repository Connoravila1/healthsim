//! Seeding the initial market, staffing and cost computation, and the
//! creation of provider enterprises (used by seeding and by entry).
//!
//! # Sizing
//! A region represents `scale.market_population` people (scaled by its share of the
//! simulated people); the simulated people are a sample. Real provider counts per
//! 100,000 (`delivery.type.*.agents_per_100k`) are multiplied by the represented
//! population, by an urbanicity skew, and thinned so each agent serves at least
//! `scale.min_people_per_agent` simulated people on average. Each service line's capacity
//! is the region's supply (`supply_per_1000_month` x simulated people, from clinician, bed,
//! station and pharmacy counts per capita, tilted toward urban regions by `rural_supply_ratio`),
//! split among the types present by their relative volume weights and among a type's agents by
//! lognormal size draws. Capacity does not depend on how many agents a thin sample carries.
//! Every service line is given at least one provider type in every region, so that small
//! samples do not manufacture shortages.
//!
//! # Hospital systems
//! The initial affiliation rate sets how many hospitals belong to a system. Regional dominance
//! sets how many of the largest affiliated hospitals belong to one organization. Other affiliated
//! hospitals form smaller systems. A system
//! bargains for all its members in the region together (see [`crate::bargain`]).
//!
//! All initial draws come from `Population` streams (the initial world is the same in every scenario).

use crate::params::DeliveryParams;
use crate::provider::Provider;
use crate::types::*;
use crate::{Delivery, RegionState, System, N};
use hs_core::care::ServiceLine;
use hs_core::hospital_inventory::OpeningHospital;
use hs_core::ctx::Ctx;
use hs_core::enterprise::{BusinessModel, Capability, Conduct, LegalForm, NewEnterprise, RevenueBasis, SegmentSpec};
use hs_core::ids::{EnterpriseId, RegionId};
use hs_core::people::People;
use hs_core::policy::{AiLicensing, NpScope, Policy};
use hs_core::rng::{hash_combine, sample, StreamKind};
use hs_core::units::Money;
use hs_market_api::Enterprises;
use smallvec::SmallVec;
use std::collections::BTreeMap;

/// Services where AI can substitute for physician work.
pub(crate) const fn ai_service(s: ServiceLine) -> bool {
    matches!(s, ServiceLine::PrimaryCare | ServiceLine::UrgentCare | ServiceLine::Telehealth | ServiceLine::MentalHealth)
}

/// Interest premium over the safe rate plus credit spread, by ownership.
pub(crate) fn risk_premium(p: &DeliveryParams, own: Ownership) -> f64 {
    match own {
        Ownership::Nonprofit | Ownership::Public => p.finance.risk_premium_nonprofit,
        Ownership::PrivateEquity => p.finance.risk_premium_pe,
        _ => p.finance.risk_premium_forprofit,
    }
}

/// Share of NP-substitutable physician work NPs can do in a region under a policy.
pub(crate) fn np_factor(p: &DeliveryParams, policy: &Policy, np_u: f64) -> f64 {
    match policy.supply.np_scope {
        NpScope::Restricted => p.work.np_scope_restricted,
        NpScope::Reduced => p.work.np_scope_reduced,
        NpScope::Full => p.work.np_scope_full,
        NpScope::Mixed { full_share } => {
            if np_u < full_share as f64 { p.work.np_scope_full } else { p.work.np_scope_restricted }
        }
    }
}

/// Largest AI share of primary-care physician work the licensing rule allows.
pub(crate) fn ai_ceiling(p: &DeliveryParams, policy: &Policy) -> f64 {
    match policy.supply.ai_clinician_licensing {
        AiLicensing::Prohibited => 0.0,
        AiLicensing::SupervisedOnly => p.work.ai_max_share_supervised,
        AiLicensing::Autonomous => p.work.ai_max_share_autonomous,
    }
}

/// Staffing, cost and capital of one provider from its capacities and the region's wages.
/// Sets `fte_demand`, `labor_month`, `capital_month`, `assets` and each service's `ac`, `mc`.
pub(crate) fn staff(p: &DeliveryParams, reg: &RegionState, cost_index: f64, wage_index: f64, interest_rate: f64, pv: &mut Provider) {
    let w = &reg.work.wage;
    let dep = p.finance.depreciation_rate;
    let dta = p.ty[pv.ptype.index()].debt_to_assets;
    let facility_scale = pv.facility_scale(reg);
    // Allocate a reporting hospital's interest on its outstanding principal across the
    // services that use its capital. Other providers start with the type's financing mix.
    let level = pv.cost_factor as f64 * pv.cost_anchor as f64 * p.ty[pv.ptype.index()].cost_level;
    let financing = if pv.filed_debt {
        let monthly_capital: f64 = pv.services.iter().zip(&p.svc).filter(|(st, _)| st.offered)
            .map(|(st, sp)| f64::from(st.phys_cap) * sp.capital * cost_index * level).sum();
        if monthly_capital > 0.0 { pv.debt.dollars() * interest_rate.max(0.0) / (12.0 * monthly_capital) } else { 0.0 }
    } else {
        dta * interest_rate / dep
    };
    let ed_floor = pv.ptype.is_hospital() && pv.services[ServiceLine::Emergency.index()].offered;
    let (mut fte, mut labor, mut capital, mut assets) = ([0.0f64; 5], 0.0, 0.0, 0.0);
    for s in ServiceLine::ALL.iter().copied() {
        let st = &mut pv.services[s.index()];
        if !st.offered {
            continue;
        }
        let sp = &p.svc[s.index()];
        let c = st.phys_cap as f64;
        let np_share = (sp.np_sub * reg.np_factor).clamp(0.0, 0.95);
        let ai = if ai_service(s) { reg.ai_share } else { 0.0 };
        let base = sp.fte_phys * c / 1000.0;
        let mut phys = base * (1.0 - np_share - ai).max(0.0);
        let np = base * np_share * p.work.np_per_physician_fte;
        let mut nurse = sp.fte_nurse * c / 1000.0;
        if s == ServiceLine::Emergency && ed_floor {
            phys = phys.max(p.work.ed_min_fte_phys * facility_scale);
            nurse = nurse.max(p.work.ed_min_fte_nurse * facility_scale);
        }
        let cat = physician_category(s).index();
        fte[cat] += phys;
        fte[Clinician::NpPa.index()] += np;
        fte[Clinician::Nurse.index()] += nurse;
        let ai_cost = base * ai * w[Clinician::Pcp.index()] * p.work.ai_cost_fraction / 12.0;
        let labor_s = (phys * w[cat] + np * w[Clinician::NpPa.index()] + nurse * w[Clinician::Nurse.index()]) / 12.0
            + c * sp.support * wage_index
            + ai_cost;
        let replacement = c * sp.capital * cost_index;
        let opening_adjustment = f64::from(st.opening_capacity) * sp.capital * cost_index * (pv.opening_plant_factor - 1.0);
        let cap_s = replacement + opening_adjustment;
        labor += labor_s;
        capital += cap_s;
        assets += 12.0 * replacement / dep;
        // Financing follows physical replacement value, independently of occupancy expense.
        let occupancy_and_finance = replacement * (1.0 + financing) + opening_adjustment;
        let fixed_per_unit = if c > 1e-9 { (labor_s + occupancy_and_finance) / c } else { 0.0 };
        st.ac = fixed_per_unit * level / p.ty[pv.ptype.index()].target_util + sp.nonlabor * cost_index * level;
        st.mc = sp.nonlabor * cost_index * level;
    }
    pv.fte_demand = fte;
    pv.labor_month = labor * level;
    pv.capital_month = capital * level;
    pv.assets = assets;
}

/// Recompute staffing and costs for every active provider homed in region `r`, refresh the
/// region's clinician demand and its average cost per unit.
pub(crate) fn restaff_region(d: &mut Delivery, ctx: &Ctx, r: usize) {
    let m = ctx.macro_state();
    let base_rate = m.policy_rate + m.credit_spread;
    let ids: Vec<EnterpriseId> = d.active.iter().copied().filter(|id| d.providers[id.idx()].as_ref().is_some_and(|p| p.home.idx() == r)).collect();
    let mut demand = [0.0f64; 5];
    let (mut num, mut den) = ([0.0f64; N], [0.0f64; N]);
    for id in ids {
        let mut pv = d.providers[id.idx()].take().expect("active provider");
        let rate = base_rate + risk_premium(&d.p, pv.ownership);
        staff(&d.p, &d.regions[r], d.cost_index, d.wage_index, rate, &mut pv);
        for c in 0..5 {
            demand[c] += pv.fte_demand[c];
        }
        for s in 0..N {
            let st = &pv.services[s];
            if st.offered {
                num[s] += st.ac * st.phys_cap as f64;
                den[s] += st.phys_cap as f64;
            }
        }
        d.providers[id.idx()] = Some(pv);
    }
    let reg = &mut d.regions[r];
    reg.work.set_demand(demand);
    for s in 0..N {
        reg.avg_ac[s] = if den[s] > 0.0 { num[s] / den[s] } else { reg.avg_ac[s] };
    }
}

/// Everything needed to create a provider.
pub(crate) struct NewProvider {
    pub ptype: ProviderType,
    pub ownership: Ownership,
    pub region: RegionId,
    pub size: f32,
    pub quality: f32,
    pub taste: [f32; 2],
    pub km: f32,
    pub aggressiveness: f32,
    pub voluntary_u: f64,
    /// Real facilities this agent stands for.
    pub represents: f32,
    pub caps: [f32; N],
    pub system: Option<SystemId>,
    pub extra: Vec<Capability>,
}

/// Found the enterprise and its role state. Costs, prices and capital are set by [`finalize_provider`].
pub(crate) fn found_provider(d: &mut Delivery, ctx: &mut Ctx, ents: &mut Enterprises, np: NewProvider, announce: bool) -> EnterpriseId {
    let id = ents.next_id();
    let tp = &d.p.ty[np.ptype.index()];
    let mut pv = Provider::new(id, np.ptype, np.ownership, np.region, ctx.month);
    pv.size = np.size;
    pv.latent_quality = np.quality.clamp(0.0, 1.0);
    pv.taste = np.taste;
    pv.km = if np.ptype.is_virtual() { 0.0 } else { np.km };
    pv.warranty_days = tp.warranty_days.round() as u16;
    pv.posts_prices = tp.posts_prices || np.ptype == ProviderType::CashSurgicalCenter;
    let vol_p = match np.ownership {
        Ownership::Nonprofit => d.p.charity.emergent_voluntary_nonprofit,
        Ownership::Public => d.p.charity.emergent_voluntary_public,
        _ => d.p.charity.emergent_voluntary_forprofit,
    };
    pv.treats_emergent_voluntarily = np.voluntary_u < vol_p;
    pv.represents = np.represents;
    if np.ownership == Ownership::PrivateEquity {
        pv.price_bump = d.p.merger.pe_price_bump as f32;
    }
    let mut services = vec![];
    let mut total = 0.0;
    for s in ServiceLine::ALL.iter().copied() {
        let c = np.caps[s.index()];
        if c > 0.0 {
            let st = &mut pv.services[s.index()];
            st.offered = true;
            st.phys_cap = c;
            st.cap = c;
            services.push(s);
            total += c;
        }
    }
    let mut caps = SmallVec::new();
    caps.push(Capability::DeliverCare { services, capacity_units: total });
    caps.push(Capability::Employ);
    caps.extend(np.extra.iter().cloned());
    let legal_form = if matches!(np.ownership, Ownership::Nonprofit | Ownership::Public) { LegalForm::Nonprofit } else { LegalForm::ForProfit };
    let regions = if np.ptype.is_virtual() { vec![] } else { vec![np.region] };
    let model = BusinessModel {
        name: format!("{} in {}", np.ptype.label(), np.region),
        capabilities: caps,
        target_segment: SegmentSpec { regions: regions.clone(), ..Default::default() },
        revenue_basis: RevenueBasis::FeesForService,
        legal_form,
    };
    let conduct = Conduct { honesty: 1.0, margin_aggressiveness: np.aggressiveness.clamp(0.0, 1.0) };
    let ne = NewEnterprise { model, capital: Money::ZERO, regions, conduct, latent_quality: np.quality };
    let e = ne.found(id, ctx.month);
    if announce {
        ctx.sink.enterprise_founded(ctx.month, &e);
    }
    ents.push(e);
    if d.providers.len() <= id.idx() {
        d.providers.resize_with(id.idx() + 1, || None);
    }
    pv.system = np.system;
    if let Some(s) = np.system {
        d.systems[s.0 as usize].members.push(id);
    }
    d.providers[id.idx()] = Some(pv);
    d.active.push(id);
    id
}

/// Costs, prices, public participation, debt and initial capital of a freshly founded provider.
pub(crate) fn finalize_provider(d: &mut Delivery, ctx: &Ctx, ents: &mut Enterprises, id: EnterpriseId, capital: Option<Money>) {
    let r = d.providers[id.idx()].as_ref().expect("provider").home.idx();
    let m = ctx.macro_state();
    let mut pv = d.providers[id.idx()].take().expect("provider");
    let rate = m.policy_rate + m.credit_spread + risk_premium(&d.p, pv.ownership);
    let filing = pv.opening_facility.and_then(|id| ctx.opening_hospitals.iter().find(|h| h.facility == id));
    let scaled = |usd| Money::from_whole_dollars(usd).mul_f64(d.regions[r].ratio);
    if let Some(debt) = filing.and_then(|h| h.long_term_debt_usd) {
        pv.debt = scaled(debt);
        pv.filed_debt = true;
    }
    staff(&d.p, &d.regions[r], d.cost_index, d.wage_index, rate, &mut pv);
    if let Some((lower, upper)) = filing.and_then(|h| h.monthly_plant_range())
        && pv.capital_month > 0.0 {
        let scale = d.regions[r].ratio;
        let filed = pv.capital_month.clamp(lower * scale, upper * scale);
        pv.opening_plant_factor = filed / pv.capital_month;
        for service in &mut pv.services { service.opening_capacity = service.phys_cap; }
        staff(&d.p, &d.regions[r], d.cost_index, d.wage_index, rate, &mut pv);
    }
    if !pv.filed_debt {
        let dta = d.p.ty[pv.ptype.index()].debt_to_assets;
        let lbo = if pv.ownership == Ownership::PrivateEquity { 0.15 } else { 0.0 };
        pv.debt = Money::from_dollars(pv.assets * (dta + lbo).min(0.9));
    }
    let monthly = pv.labor_month + pv.capital_month + pv.debt.dollars() * rate / 12.0;
    let cash = filing.and_then(|h| h.cash_usd).map(scaled).or(capital).unwrap_or_else(|| Money::from_dollars(monthly * d.p.finance.initial_cash_months));
    ents.get_mut(id).capital = cash;
    d.providers[id.idx()] = Some(pv);
}

fn stoch_round(x: f64, u: f64) -> usize {
    let f = x.floor();
    (f + if u < x - f { 1.0 } else { 0.0 }) as usize
}

/// Capacity of a region's supply per service line (units per month): national density per capita,
/// scaled by how supply density falls with rurality for the line.
pub(crate) fn supply_units(p: &DeliveryParams, urbanicity: f64, sim_pop: u32) -> [f64; N] {
    std::array::from_fn(|s| {
        let sp = &p.svc[s];
        let r = sp.rural_ratio.clamp(0.05, 1.0);
        let tilt = (r + (1.0 - r) * urbanicity.clamp(0.0, 1.0)) / (r + (1.0 - r) * p.region.urbanicity_mean);
        sim_pop as f64 * sp.supply_per_1000 / 1000.0 * tilt
    })
}

/// Seed the initial market (see the module docs).
pub(crate) fn on_start(d: &mut Delivery, ctx: &mut Ctx, people: &People, ents: &mut Enterprises) {
    let policy = ctx.policy().clone();
    let mut counts: Vec<u32> = vec![];
    for id in people.alive_ids() {
        let r = people.region[id.idx()].idx();
        if r >= counts.len() {
            counts.resize(r + 1, 0);
        }
        counts[r] += 1;
    }
    let nreg = counts.len().max(d.supplies.iter().map(|s| s.region.idx() + 1).max().unwrap_or(0)).max(1);
    counts.resize(nreg, 0);
    let total_pop: u64 = counts.iter().map(|c| *c as u64).sum();
    let mean_pop = (total_pop as f64 / nreg as f64).max(1.0);
    // Preserve a small represented catchment for currently empty regions. In a
    // named county all subdivisions together represent its one resident population.
    let market_weight = |count: u32| (f64::from(count) / mean_pop).max(0.05);
    let population_per_weight = ctx.opening_county_population.map_or(d.p.scale.market_population, |population| {
        f64::from(population) / counts.iter().map(|&n| market_weight(n)).sum::<f64>()
    });
    d.rating_boost = vec![0.0; nreg];
    d.rating_manual.resize(nreg, 0.0);
    d.regions.clear();
    d.systems.clear();
    d.providers.clear();
    d.active.clear();

    for r in 0..nreg {
        let rid = RegionId::from_idx(r);
        let mut rng = ctx.rng_at(StreamKind::Population, 0x5245_0000 + r as u64, 0, 1);
        let supply = d.supplies.iter().find(|s| s.region == rid).copied();
        let urb = supply.map_or_else(
            || sample::normal(&mut rng, d.p.region.urbanicity_mean, d.p.region.urbanicity_sd).clamp(0.02, 0.98) as f32,
            |s| s.urbanicity.clamp(0.0, 1.0),
        );
        let dom = supply.map_or_else(
            || sample::normal(&mut rng, d.p.region.dominance_mean, d.p.region.dominance_sd).clamp(0.0, 1.0) as f32,
            |s| s.hospital_dominance.clamp(0.0, 1.0),
        );
        let con_u = sample::uniform(&mut rng);
        let np_u = sample::uniform(&mut rng);
        let sim_pop = counts[r];
        let market_pop = population_per_weight * market_weight(sim_pop);
        let ratio = sim_pop as f64 / market_pop;
        let mut demand = [0.0; N];
        for s in ServiceLine::ALL.iter().copied() {
            demand[s.index()] = sim_pop as f64 * d.p.svc[s.index()].demand_per_1000 / 1000.0;
        }
        let supply = supply_units(&d.p, urb as f64, sim_pop);
        d.regions.push(RegionState {
            id: rid,
            sim_pop,
            market_pop,
            ratio,
            thin: 1.0,
            abs_scale: ratio,
            urbanicity: urb,
            dominance: dom,
            con_u,
            np_u,
            np_factor: np_factor(&d.p, &policy, np_u),
            ai_share: 0.0,
            work: crate::Workforce::new(&d.p, [0.0; 5]),
            avg_ac: [0.0; N],
            bench: [0.0; N],
            demand,
            supply,
            payer_price: BTreeMap::new(),
            public_share: 0.4,
        });
    }

    let mut pool = [[0.0f64; N]; ProviderType::COUNT];
    let roster = county_hospitals_by_region(ctx.opening_hospitals, &d.regions);
    let affiliations = county_hospital_systems(d, &roster);
    for (r, hospitals) in roster.iter().enumerate() {
        let p = seed_region(d, ctx, ents, r, hospitals, &affiliations);
        for (a, b) in pool.iter_mut().zip(p.iter()) {
            for s in 0..N {
                a[s] += b[s];
            }
        }
    }
    // Virtual care is pooled across regions: regions without a virtual provider add their share to those that exist.
    for t in ProviderType::ALL.iter().copied().filter(|t| t.is_virtual()) {
        for s in 0..N {
            let ids: Vec<usize> = d.providers.iter().enumerate().filter(|(_, p)| p.as_ref().is_some_and(|p| p.ptype == t && p.services[s].offered)).map(|(i, _)| i).collect();
            let total: f64 = ids.iter().map(|i| d.providers[*i].as_ref().map_or(0.0, |p| p.services[s].phys_cap as f64)).sum();
            if ids.is_empty() || total <= 0.0 || pool[t.index()][s] <= 0.0 {
                continue;
            }
            for i in ids {
                if let Some(p) = d.providers[i].as_mut() {
                    let w = p.services[s].phys_cap as f64 / total;
                    p.services[s].phys_cap += (pool[t.index()][s] * w) as f32;
                    p.services[s].cap = p.services[s].phys_cap;
                }
            }
        }
    }
    d.rebuild_index();
    // Clinician pools from the demand the providers generate, then costs at the pool's wages.
    for r in 0..nreg {
        restaff_region(d, ctx, r);
        let demand = d.regions[r].work.demand;
        d.regions[r].work = crate::Workforce::new(&d.p, demand);
        restaff_region(d, ctx, r);
    }
    let ids: Vec<EnterpriseId> = d.active.clone();
    for id in ids {
        finalize_provider(d, ctx, ents, id, None);
    }
    for r in 0..nreg {
        crate::pricing::update_list_prices_region(d, ctx, r, false);
    }
    crate::pricing::refresh_public_rates(d, ctx, None, None);
    crate::pricing::set_default_rates(d);
    for sys in d.systems.iter_mut() {
        // The observed members' individual deposits already supply this group's opening liquidity.
        if sys.members.iter().any(|m| d.providers[m.idx()].as_ref().is_some_and(|p| p.opening_facility.is_some())) {
            continue;
        }
        let mut reserve = 0.0;
        for m in &sys.members {
            if let Some(pv) = d.providers[m.idx()].as_ref() {
                reserve += (pv.labor_month + pv.capital_month) * d.p.finance.reserve_months;
            }
        }
        sys.reserve = Money::from_dollars(reserve * 0.5);
    }
    d.started = true;
}

/// Recombine the smallest catchments if a very small simulation has an empty region.
fn county_hospitals_by_region<'a>(opening: &'a [OpeningHospital], regions: &[RegionState]) -> Vec<Vec<&'a OpeningHospital>> {
    let mut matched = vec![Vec::new(); regions.len()];
    let inhabited: Vec<_> = (0..regions.len()).filter(|&r| regions[r].sim_pop > 0).collect();
    for (region, group) in inhabited.iter().zip(hs_core::hospital_inventory::catchments(opening, inhabited.len())) {
        matched[*region] = group.hospitals;
    }
    matched
}

fn hospital_kind(h: &OpeningHospital) -> ProviderType {
    match h.kind {
        "community" => ProviderType::CommunityHospital,
        "academic" => ProviderType::AcademicHospital,
        "critical_access" => ProviderType::CriticalAccessHospital,
        _ => unreachable!("validated hospital roster"),
    }
}

fn new_system(d: &mut Delivery, region: RegionId) -> SystemId {
    let id = SystemId(d.systems.len() as u32);
    d.systems.push(System { id, region, members: vec![], reserve: Money::ZERO, private_equity: false });
    id
}

/// Common licensed ownership pools bargaining and rescue capacity across all local member hospitals.
fn county_hospital_systems(d: &mut Delivery, roster: &[Vec<&OpeningHospital>]) -> BTreeMap<u32, SystemId> {
    let mut owners = BTreeMap::<_, Vec<_>>::new();
    for (region, hospitals) in roster.iter().enumerate() {
        for &h in hospitals {
            owners.entry(h.licensee).or_default().push((h, RegionId::from_idx(region)));
        }
    }
    let mut affiliations = BTreeMap::new();
    for members in owners.values().filter(|group| group.len() > 1) {
        let (_, home) = members.iter().max_by_key(|(h, _)| (h.beds, h.facility)).unwrap();
        let id = new_system(d, *home);
        for (h, _) in members { affiliations.insert(h.facility, id); }
    }
    affiliations
}

/// Create the providers of one region and assign systems.
/// Returns the capacity (per virtual type and line) that the region's share of virtual care adds to the pooled
/// virtual providers elsewhere, when it has none of its own.
fn seed_region(d: &mut Delivery, ctx: &mut Ctx, ents: &mut Enterprises, r: usize, roster: &[&OpeningHospital], affiliations: &BTreeMap<u32, SystemId>) -> [[f64; N]; ProviderType::COUNT] {
    let mut pool = [[0.0f64; N]; ProviderType::COUNT];
    let rid = RegionId::from_idx(r);
    let (urb, dom, sim_pop, market_pop, ratio) = {
        let reg = &d.regions[r];
        (reg.urbanicity as f64, reg.dominance as f64, reg.sim_pop, reg.market_pop, reg.ratio)
    };
    if sim_pop == 0 {
        return pool;
    }
    let mut rng = ctx.rng_at(StreamKind::Population, 0x5245_0000 + r as u64, 0, 2);
    // Expected agents per type.
    let mut n_exp = [0.0f64; ProviderType::COUNT];
    for t in ProviderType::ALL {
        let tp = &d.p.ty[t.index()];
        let mut x = tp.agents_per_100k * market_pop / 100_000.0 * (2.0 * tp.urban_bias * (urb - 0.5)).exp();
        if t == ProviderType::CriticalAccessHospital && urb >= d.p.region.rural_urbanicity_below {
            x = 0.0;
        }
        if t == ProviderType::AcademicHospital && urb < d.p.region.academic_urbanicity_above {
            x = 0.0;
        }
        n_exp[t.index()] = if !roster.is_empty() && t.is_hospital() {
            roster.iter().filter(|h| hospital_kind(h) == t).count() as f64
        } else { x };
    }
    let total_exp: f64 = n_exp.iter().sum();
    let thin = (sim_pop as f64 / (d.p.scale.min_people_per_agent * total_exp.max(1.0))).clamp(0.02, 1.0);
    {
        let reg = &mut d.regions[r];
        reg.thin = thin;
        reg.abs_scale = ratio / thin;
    }
    let mut counts = [0usize; ProviderType::COUNT];
    for t in ProviderType::ALL {
        let u = sample::uniform(&mut rng);
        counts[t.index()] = if !roster.is_empty() && t.is_hospital() { n_exp[t.index()] as usize }
            else { stoch_round(n_exp[t.index()] * thin, u) };
    }
    let has_hospital = counts[ProviderType::CommunityHospital.index()] + counts[ProviderType::CriticalAccessHospital.index()] + counts[ProviderType::AcademicHospital.index()] > 0;
    if !has_hospital {
        let t = if urb < d.p.region.rural_urbanicity_below { ProviderType::CriticalAccessHospital } else { ProviderType::CommunityHospital };
        counts[t.index()] = 1;
    }
    if counts[ProviderType::IndependentPractice.index()] + counts[ProviderType::GroupPractice.index()] == 0 {
        counts[ProviderType::GroupPractice.index()] = 1;
    }
    // Every service line needs a provider type in the region (pooled supply for small samples).
    for s in ServiceLine::ALL.iter().copied() {
        let covered = ProviderType::ALL.iter().any(|t| counts[t.index()] > 0 && d.p.share[t.index()][s.index()] > 0.0);
        if covered || d.regions[r].supply[s.index()] <= 0.0 {
            continue;
        }
        let best = ProviderType::ALL
            .iter()
            .copied()
            .filter(|t| !t.is_virtual() && n_exp[t.index()] > 0.0 && d.p.share[t.index()][s.index()] > 0.0)
            .max_by(|a, b| (d.p.share[a.index()][s.index()] * n_exp[a.index()]).total_cmp(&(d.p.share[b.index()][s.index()] * n_exp[b.index()])));
        if let Some(t) = best {
            counts[t.index()] = 1;
        }
    }
    // Draw each agent's attributes.
    struct Draft<'a> {
        t: ProviderType,
        own: Ownership,
        size: f64,
        quality: f32,
        taste: [f32; 2],
        km: f32,
        aggr: f32,
        vol_u: f64,
        home_system: Option<usize>,
        hospital: Option<&'a OpeningHospital>,
    }
    let mut drafts: Vec<Draft<'_>> = vec![];
    let mean_beds = roster.iter().map(|h| f64::from(h.beds)).sum::<f64>() / roster.len().max(1) as f64;
    for t in ProviderType::ALL {
        let tp = &d.p.ty[t.index()];
        for k in 0..counts[t.index()] {
            let mut g = ctx.rng_at(StreamKind::Population, hash_combine(0x5052_4f56, ((r as u64) << 24) | ((t.index() as u64) << 16) | k as u64), 0, 3);
            let oi = sample::weighted_index(&mut g, &d.p.own[t.index()]).unwrap_or(1);
            let historical = if t.is_hospital() { roster.iter().copied().filter(|h| hospital_kind(h) == t).nth(k) } else { None };
            let own = historical.map_or(Ownership::ALL[oi], |h| match h.ownership {
                "public" => Ownership::Public, "for_profit" => Ownership::ForProfit, "nonprofit" => Ownership::Nonprofit,
                _ => unreachable!("validated hospital ownership"),
            });
            let sg = tp.size_sigma;
            let size = sample::lognormal(&mut g, -0.5 * sg * sg, sg);
            let size = historical.map_or(size, |h| f64::from(h.beds) / mean_beds);
            let quality = sample::normal(&mut g, tp.quality_mean, tp.quality_sd).clamp(0.05, 0.98) as f32;
            let taste = [sample::uniform(&mut g) as f32, sample::uniform(&mut g) as f32];
            let km = ((d.p.region.urban_km * urb + d.p.region.rural_km * (1.0 - urb)) * (0.7 + 0.6 * sample::uniform(&mut g))) as f32;
            let aggr = (0.2 + 0.6 * sample::uniform(&mut g) + if own.distributes() { 0.1 } else { 0.0 }).min(1.0) as f32;
            let vol_u = sample::uniform(&mut g);
            drafts.push(Draft { t, own, size, quality, taste, km, aggr, vol_u, home_system: None, hospital: historical });
        }
    }
    // In unobserved markets, dominance controls how many of the largest hospitals share an owner.
    let mut hospitals: Vec<usize> = (0..drafts.len()).filter(|i| drafts[*i].t.is_hospital()).collect();
    hospitals.sort_by(|a, b| drafts[*b].size.partial_cmp(&drafts[*a].size).unwrap().then(a.cmp(b)));
    let mut sys_local: Vec<SystemId> = vec![];
    let mut sys_index: Vec<Option<SystemId>> = vec![None; drafts.len()];
    let mut dominant = None;
    if roster.is_empty() {
        let n_h = hospitals.len();
        // Bound regional rounding error to one hospital. Dominance controls the
        // largest system's size within the affiliated total, preserving the tendency
        // of dominant systems to own the largest hospitals in the local market.
        let n_affiliated = stoch_round(d.p.merger.hospital_system_share * n_h as f64, sample::uniform(&mut rng));
        let n_dom = (dom * d.p.merger.max_dominant_share * n_h as f64).round() as usize;
        let (largest, candidates) = hospitals.split_at(n_dom.min(n_affiliated));
        let mut remaining = Vec::new();
        let mut needed = n_affiliated - largest.len();
        for (index, &hospital) in candidates.iter().enumerate() {
            if sample::uniform(&mut rng) < needed as f64 / (candidates.len() - index) as f64 {
                remaining.push(hospital);
                needed -= 1;
            }
        }
        if !largest.is_empty() {
            let system = new_system(d, rid);
            sys_local.push(system);
            dominant = Some(system);
            for &hospital in largest {
                sys_index[hospital] = Some(system);
            }
        }
        for group in remaining.chunks(3) {
            let system = new_system(d, rid);
            sys_local.push(system);
            for &hospital in group {
                sys_index[hospital] = Some(system);
            }
        }
    } else {
        for i in hospitals {
            let facility = drafts[i].hospital.expect("rostered hospital").facility;
            if let Some(&system) = affiliations.get(&facility) {
                sys_index[i] = Some(system);
                if !sys_local.contains(&system) { sys_local.push(system); }
            }
        }
    }
    for i in 0..drafts.len() {
        if drafts[i].t.is_hospital() || sys_local.is_empty() {
            continue;
        }
        let f = match drafts[i].t {
            ProviderType::GroupPractice => 1.0,
            ProviderType::IndependentPractice => 0.4,
            ProviderType::AmbulatorySurgeryCenter | ProviderType::ImagingLabCenter => 0.5,
            ProviderType::UrgentCare => 0.3,
            _ => 0.0,
        };
        if sample::uniform(&mut rng) < d.p.merger.practice_system_share * f * (0.5 + dom) {
            let pick = match dominant {
                Some(s) if sample::uniform(&mut rng) < dom => s,
                _ => sys_local[(sample::uniform(&mut rng) * sys_local.len() as f64) as usize % sys_local.len()],
            };
            sys_index[i] = Some(pick);
        }
    }
    for (i, s) in sys_index.iter().enumerate() {
        drafts[i].home_system = s.map(|x| x.0 as usize);
    }
    // Capacities: regional demand x slack x type weight / sum of sizes.
    let present: Vec<bool> = counts.iter().map(|c| *c > 0).collect();
    let mut wsum = [0.0f64; N];
    for t in ProviderType::ALL {
        if present[t.index()] || t.is_virtual() {
            for s in 0..N {
                wsum[s] += d.p.share[t.index()][s];
            }
        }
    }
    let mut size_sum = [0.0f64; ProviderType::COUNT];
    for dr in &drafts {
        size_sum[dr.t.index()] += dr.size;
    }
    // Retain the overall hospital share of each service. In a reported market,
    // allocate it among hospitals using acute beds and the type's service mix.
    let mut hospital_share = [0.0; N];
    let mut hospital_size_share = [0.0; N];
    if !roster.is_empty() {
        for t in ProviderType::ALL.into_iter().filter(|t| t.is_hospital() && present[t.index()]) {
            for s in 0..N {
                hospital_share[s] += d.p.share[t.index()][s];
                hospital_size_share[s] += size_sum[t.index()] * d.p.share[t.index()][s];
            }
        }
    }
    // Use opening activity only to allocate the regional hospital capacity. With
    // incomplete activity or no volume, retain the bed and type allocation.
    let activity: [Option<f64>; N] = std::array::from_fn(|i| {
        roster.iter().map(|h| h.service_per_day(ServiceLine::ALL[i])).sum::<Option<f64>>().filter(|v| *v > 0.0)
    });
    let supply = d.regions[r].supply;
    for t in ProviderType::ALL.iter().copied().filter(|t| t.is_virtual() && !present[t.index()]) {
        for s in 0..N {
            if wsum[s] > 0.0 {
                pool[t.index()][s] += supply[s] * d.p.share[t.index()][s] / wsum[s];
            }
        }
    }
    for dr in &drafts {
        let mut caps = [0.0f32; N];
        for s in 0..N {
            let w = d.p.share[dr.t.index()][s];
            if wsum[s] <= 0.0 || supply[s] <= 0.0 { continue; }
            caps[s] = if let Some(hospital) = dr.hospital {
                let fraction = if let Some(total) = activity[s] {
                    hospital.service_per_day(ServiceLine::ALL[s]).expect("complete line activity") / total
                } else if w > 0.0 {
                    w * dr.size / hospital_size_share[s]
                } else { 0.0 };
                (supply[s] * (hospital_share[s] / wsum[s]) * fraction) as f32
            } else {
                (supply[s] * (w / wsum[s]) * dr.size / size_sum[dr.t.index()]) as f32
            };
        }
        let np = NewProvider {
            ptype: dr.t,
            ownership: dr.own,
            region: rid,
            size: dr.size as f32,
            quality: dr.quality,
            taste: dr.taste,
            km: dr.km,
            aggressiveness: dr.aggr,
            voluntary_u: dr.vol_u,
            represents: (n_exp[dr.t.index()] / counts[dr.t.index()].max(1) as f64).max(0.05) as f32,
            caps,
            system: dr.home_system.map(|i| SystemId(i as u32)),
            extra: vec![],
        };
        let id = found_provider(d, ctx, ents, np, false);
        d.provider_mut(id).expect("new provider").opening_facility = dr.hospital.map(|h| h.facility);
    }
    pool
}
