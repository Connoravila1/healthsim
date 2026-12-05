//! Tests: one per mechanism, plus invariants (money conservation, determinism, capacity bounds).

use super::*;
use hs_core::care::{CareNeed, ConditionCode, Consequence, EpisodeId, PayerSplit, Urgency};
use crate::bargain;
use hs_core::ids::{PersonId, ProductId};
use hs_core::people::{NewPerson, Sex};
use hs_core::policy::{Policy, PolicyTimeline};
use hs_core::scenario::Scenario;
use hs_core::units::Month;
use hs_market_api::{CoverageRef, CoverageView, PublicProgram};
use std::path::Path;
use std::sync::Arc;

fn params() -> Arc<ParamSet> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../params/delivery");
    Arc::new(ParamSet::load_dir(dir).expect("delivery params load"))
}

struct Mock {
    payers: Vec<PayerKey>,
    enroll: BTreeMap<PayerKey, u32>,
}

impl Mock {
    fn standard() -> Mock {
        let mut enroll = BTreeMap::new();
        let mut payers = vec![];
        for (k, n) in [
            (PayerKey::Product(ProductId(1)), 3000),
            (PayerKey::Product(ProductId(2)), 1500),
            (PayerKey::Product(ProductId(3)), 500),
            (PayerKey::Public(PublicProgram::Medicare), 1500),
            (PayerKey::Public(PublicProgram::Medicaid), 1200),
        ] {
            payers.push(k);
            enroll.insert(k, n);
        }
        Mock { payers, enroll }
    }
}

impl CoverageView for Mock {
    fn payers_in(&self, _region: RegionId) -> SmallVec<[PayerKey; 16]> {
        self.payers.iter().copied().collect()
    }
    fn enrollment(&self, payer: PayerKey, _region: RegionId) -> u32 {
        self.enroll.get(&payer).copied().unwrap_or(0)
    }
    fn administered_unit_price(&self, _p: PublicProgram, _s: ServiceLine, _r: RegionId) -> Option<Money> {
        None
    }
    fn reference_price(&self, _p: PayerKey, _s: ServiceLine, _r: RegionId) -> Option<Money> {
        None
    }
}

struct World {
    d: Delivery,
    ctx: Ctx,
    ents: Enterprises,
    people: People,
    cov: Mock,
}

fn world_with(policy: Policy, regions: u8, per_region: usize, supply: Vec<RegionSupply>, seed: u64) -> World {
    let pr = params();
    let sc = Scenario { seed, warmup_years: 0, policy: PolicyTimeline::constant(policy), ..Default::default() };
    let mut ctx = Ctx::new(&sc, pr.clone(), 0);
    let mut people = People::new();
    for r in 0..regions {
        for i in 0..per_region {
            let mut np = NewPerson::new(-12 * (20 + (i % 50) as i32), if i % 2 == 0 { Sex::Female } else { Sex::Male }, RegionId(r));
            np.income = Money::from_whole_dollars(50_000);
            people.add_person(np);
        }
    }
    let mut ents = Enterprises::default();
    let mut d = Delivery::new(&pr).with_region_supply(supply);
    d.on_start(&mut ctx, &people, &mut ents);
    World { d, ctx, ents, people, cov: Mock::standard() }
}

fn world(policy: Policy) -> World {
    world_with(policy, 2, 4000, vec![], 7)
}

impl World {
    fn annual(&mut self) {
        let cov = std::mem::replace(&mut self.cov, Mock { payers: vec![], enroll: BTreeMap::new() });
        self.d.annual(&mut self.ctx, &self.people, &mut self.ents, &cov);
        self.cov = cov;
    }
    fn month(&mut self) {
        self.d.begin_month(&mut self.ctx, &mut self.ents);
        self.d.end_month(&mut self.ctx, &mut self.ents);
        self.ctx.advance();
    }
    fn first_of(&self, t: ProviderType) -> Option<EnterpriseId> {
        self.d.providers_iter().find(|p| p.ptype == t).map(|p| p.id)
    }
}

fn need(person: u32, s: ServiceLine, u: Urgency, units: f32) -> CareNeed {
    CareNeed {
        person: PersonId(person),
        month: Month(0),
        condition: ConditionCode::NONE,
        episode_id: EpisodeId::from_parts(PersonId(person), 1),
        service: s,
        urgency: u,
        base_units: units,
        shoppable: false,
        deferrable_months: 0,
        consequence_if_forgone: Consequence::NONE,
    }
}

fn uninsured(person: u32, liquidity: i64, charity: bool) -> PayerContext {
    PayerContext { person: PersonId(person), region: RegionId(0), coverage: SmallVec::new(), liquidity: Money::from_whole_dollars(liquidity), charity_eligible: charity, advisor: None }
}

fn insured(person: u32, key: PayerKey) -> PayerContext {
    let covers: SmallVec<[ServiceLine; 8]> = ServiceLine::ALL.iter().copied().collect();
    PayerContext {
        person: PersonId(person),
        region: RegionId(0),
        coverage: smallvec::smallvec![CoverageRef { payer: key, risk_bearer: None, order: 0, deductible_remaining: Money::ZERO, oop_remaining: None, covers, has_network: true }],
        liquidity: Money::from_whole_dollars(10_000),
        charity_eligible: false,
        advisor: None,
    }
}

/// Drive one month of demand through offers, booking and a stylised settlement.
/// Coverage mix by person index: 8% uninsured, 12% Medicaid, 25% Medicare, 55% private (three products).
struct Flow {
    booked: u32,
    refused: u32,
    billed: i64,
    collected: i64,
    uncompensated: i64,
}

fn payer_for(person: u32) -> PayerContext {
    match person % 100 {
        0..=7 => uninsured(person, 200, person.is_multiple_of(3)),
        8..=19 => insured(person, PayerKey::Public(PublicProgram::Medicaid)),
        20..=44 => insured(person, PayerKey::Public(PublicProgram::Medicare)),
        45..=71 => insured(person, PayerKey::Product(ProductId(1))),
        72..=88 => insured(person, PayerKey::Product(ProductId(2))),
        _ => insured(person, PayerKey::Product(ProductId(3))),
    }
}

fn drive_month(w: &mut World, scale: f64) -> Flow {
    use hs_core::rng::{sample, StreamKind};
    let mut f = Flow { booked: 0, refused: 0, billed: 0, collected: 0, uncompensated: 0 };
    let n = w.people.len() as u32;
    for p in 0..n {
        let mut g = w.ctx.rng(StreamKind::Decision, p as u64, 99);
        let mut payer = payer_for(p);
        payer.region = w.people.region[p as usize];
        for s in ServiceLine::ALL.iter().copied() {
            let lam = w.d.params().svc[s.index()].demand_per_1000 / 1000.0 * scale;
            // Chronic lines recur for the same people every month (a prevalence), the rest are fresh draws.
            let k = if care::is_standing_service(s) {
                let u = (hs_core::rng::hash_combine(p as u64, s.index() as u64 + 17) % 100_000) as f64 / 100_000.0;
                u32::from(u < lam)
            } else {
                sample::poisson(&mut g, lam)
            };
            for j in 0..k {
                let urgency = if s == ServiceLine::Emergency { Urgency::Emergent } else if j % 4 == 0 { Urgency::Urgent } else { Urgency::Scheduled };
                let mut nd = need(p, s, urgency, 1.0);
                nd.deferrable_months = 1;
                nd.episode_id = EpisodeId::from_parts(PersonId(p), (s.index() * 8 + j as usize) as u32);
                let offers = w.d.offers(&w.ctx, &nd, &payer);
                if offers.is_empty() {
                    f.refused += 1;
                    continue;
                }
                let weights: Vec<f64> = offers.iter().map(|o| w.d.provider(o.provider).map_or(0.0, |p| p.services[o.service.index()].phys_cap as f64) / (1.0 + (o.expected_wait_days as f64 / 2.0).powi(2))).collect();
                let pick = sample::weighted_index(&mut g, &weights).unwrap_or(0);
                let offer = offers[pick].clone();
                let b = w.d.book(&mut w.ctx, &nd, &offer, &payer);
                if !b.delivered {
                    f.refused += 1;
                    continue;
                }
                f.booked += 1;
                f.billed += b.billed.cents();
                let (mut split, mut pc) = (PayerSplit::ZERO, Money::ZERO);
                match b.billed_to {
                    PayerKey::Cash => {
                        split.out_of_pocket = b.billed.mul_f64(0.6);
                        split.uncompensated = b.billed - split.out_of_pocket;
                    }
                    PayerKey::Public(_) => split.public = b.billed,
                    PayerKey::Product(_) => {
                        split.private_insurance = b.billed.mul_f64(0.8);
                        split.out_of_pocket = b.billed - split.private_insurance;
                    }
                }
                let _ = &mut pc;
                f.collected += split.collected().cents();
                f.uncompensated += split.uncompensated.cents();
                w.d.settle(&mut w.ctx, &mut w.ents, &Settlement { provider: offer.provider, service: offer.service, split, provider_charity: Money::ZERO });
            }
        }
    }
    f
}

fn run_months(w: &mut World, months: u32) -> Flow {
    let mut tot = Flow { booked: 0, refused: 0, billed: 0, collected: 0, uncompensated: 0 };
    for _ in 0..months {
        if w.ctx.is_annual_month() {
            w.annual();
        }
        w.d.begin_month(&mut w.ctx, &mut w.ents);
        let f = drive_month(w, 1.0);
        tot.booked += f.booked;
        tot.refused += f.refused;
        tot.billed += f.billed;
        tot.collected += f.collected;
        tot.uncompensated += f.uncompensated;
        w.d.end_month(&mut w.ctx, &mut w.ents);
        w.ctx.advance();
    }
    tot
}

fn sample_inputs(loss: f64, oon_pay: f64) -> bargain::PriceInputs {
    bargain::PriceInputs { ac: 100.0, margin: 0.05, oon_pay, public_shortfall: 0.0, public_share: 0.0, util: 0.5, p_sub: 150.0, value: 600.0, loss, noise: 1.0, quality_adj: 0.0, ref_cap: None }
}

#[test]
fn higher_provider_share_gives_higher_negotiated_rate() {
    let w = world(Policy::default());
    let p = &w.d.p.bargain;
    let price = |share: f64| {
        let i = sample_inputs(bargain::leverage_loss(p, share), 150.0);
        bargain::nash_price(p, &i, 0.5).expect("agreement")
    };
    assert!(price(0.10) < price(0.35));
    assert!(price(0.35) < price(0.70));
}

#[test]
fn bigger_payer_bargains_the_rate_down() {
    let w = world(Policy::default());
    let p = &w.d.p.bargain;
    let small = bargain::provider_weight(p, Ownership::ForProfit, 0.5, 0.05, 0.0);
    let big = bargain::provider_weight(p, Ownership::ForProfit, 0.5, 0.6, 0.0);
    assert!(big < small);
}

fn mean_private_raw(w: &World, hospitals: bool) -> f64 {
    let (mut tot, mut n) = (0.0f64, 0.0f64);
    for pv in w.d.providers_iter().filter(|p| p.ptype.is_hospital() == hospitals) {
        for (k, c) in &pv.contracts {
            if matches!(k, PayerKey::Product(_)) && c.in_network {
                for s in ServiceLine::ALL.iter().copied().filter(|s| pv.offers(*s)) {
                    tot += c.raw[s.index()].dollars() / pv.services[s.index()].ac.max(1.0);
                    n += 1.0;
                }
            }
        }
    }
    tot / n.max(1.0)
}

#[test]
fn surprise_billing_protection_lowers_out_of_network_option_and_rates() {
    // Unit: protection replaces the billed-charge outside option with the in-network price.
    let w = world(Policy::default());
    let p = &w.d.p.bargain;
    let open = sample_inputs(0.2, 600.0);
    let protected = sample_inputs(0.2, 150.0);
    assert!(bargain::reservation(p, &protected) < bargain::reservation(p, &open));
    assert!(bargain::nash_price(p, &protected, 0.5).unwrap() < bargain::nash_price(p, &open, 0.5).unwrap());
    // World: same seed, with and without the protection.
    let mut off = Policy::default();
    off.prices.surprise_billing_protection = false;
    let mut on = Policy::default();
    on.prices.surprise_billing_protection = true;
    let (mut a, mut b) = (world(off), world(on));
    a.annual();
    b.annual();
    assert!(mean_private_raw(&b, true) <= mean_private_raw(&a, true) + 1e-9);
}

#[test]
fn single_price_rule_equalizes_rates_across_payers() {
    let mut pol = Policy::default();
    pol.prices.single_price_all_payers = true;
    let mut w = world(pol);
    w.annual();
    let mut checked = 0;
    for pv in w.d.providers_iter() {
        for s in ServiceLine::ALL.iter().copied().filter(|s| pv.offers(*s)) {
            let rates: Vec<Money> = pv.contracts.values().filter(|c| c.in_network).map(|c| c.eff[s.index()]).collect();
            if rates.len() >= 2 {
                checked += 1;
                assert!(rates.windows(2).all(|r| r[0] == r[1]), "rates differ for {:?} {:?}", pv.ptype, s);
            }
        }
    }
    assert!(checked > 0);
    // Without the rule, negotiated rates differ across payers somewhere.
    let mut w2 = world(Policy::default());
    w2.annual();
    let differ = w2.d.providers_iter().any(|pv| {
        ServiceLine::ALL.iter().copied().filter(|s| pv.offers(*s)).any(|s| {
            let r: Vec<Money> = pv.contracts.values().filter(|c| c.in_network).map(|c| c.eff[s.index()]).collect();
            r.windows(2).any(|x| x[0] != x[1])
        })
    });
    assert!(differ);
}

#[test]
fn queues_form_when_demand_exceeds_capacity() {
    let mut low = world(Policy::default());
    low.annual();
    low.d.begin_month(&mut low.ctx, &mut low.ents);
    let f_low = drive_month(&mut low, 0.3);
    let mut high = world(Policy::default());
    high.annual();
    high.d.begin_month(&mut high.ctx, &mut high.ents);
    let f_high = drive_month(&mut high, 6.0);
    let rate = |f: &Flow| f.refused as f64 / (f.booked + f.refused).max(1) as f64;
    assert!(f_high.refused > 0);
    assert!(rate(&f_high) > rate(&f_low));
    high.d.end_month(&mut high.ctx, &mut high.ents);
    let backlog: f64 = high.d.providers_iter().flat_map(|p| p.services.iter()).map(|s| s.backlog as f64).sum();
    assert!(backlog > 0.0, "unserved demand carries as backlog");
    low.d.end_month(&mut low.ctx, &mut low.ents);
    let low_backlog: f64 = low.d.providers_iter().flat_map(|p| p.services.iter()).map(|s| s.backlog as f64).sum();
    assert!(backlog > low_backlog);
}

fn er_visit(w: &mut World, person: u32) -> Option<bool> {
    let nd = need(person, ServiceLine::Emergency, Urgency::Emergent, 1.0);
    let payer = uninsured(person, 0, false);
    let offers = w.d.offers(&w.ctx, &nd, &payer);
    let o = offers.first()?.clone();
    Some(w.d.book(&mut w.ctx, &nd, &o, &payer).delivered)
}

#[test]
fn county_provider_regions_share_one_origin_vintage_population() {
    let mut sc = Scenario { historical_county: Some("06019".into()), warmup_years: 0, ..Default::default() };
    sc.start_year = Some(2009);
    assert_eq!(sc.opening_county_population(), None);
    sc.start_year = Some(2012);
    assert_eq!(sc.opening_county_population(), Some(930_450));
    sc.start_year = Some(2010);
    let pr = params();
    let mut ctx = Ctx::new(&sc, pr.clone(), 0);
    let mut people = People::new();
    for n in 0..120 {
        people.add_person(NewPerson::new(-360, Sex::Female, RegionId(if n < 80 { 0 } else { 1 })));
    }
    let mut d = Delivery::new(&pr);
    let mut ents = Enterprises::default();
    d.on_start(&mut ctx, &people, &mut ents);
    assert!((d.market_population() - 909_153.0).abs() < 1e-6);
    assert!((d.regions[0].market_pop / d.regions[1].market_pop - 2.0).abs() < 1e-10);
    let hospitals: BTreeMap<_, _> = d.providers_iter().filter(|pv| pv.ptype.is_hospital())
        .map(|pv| (pv.opening_facility.expect("all opening general hospitals have IDs"), pv)).collect();
    assert_eq!(hospitals.len(), 8);
    let fresno = hospitals[&106100717];
    let clovis = hospitals[&106100005];
    assert_eq!(fresno.ptype, ProviderType::AcademicHospital);
    assert_eq!(clovis.ptype, ProviderType::CommunityHospital);
    assert_eq!(fresno.home, clovis.home);
    let emergency = ServiceLine::Emergency.index();
    let expected = 92_719.0 / 35_301.0;
    assert!((fresno.services[emergency].phys_cap / clovis.services[emergency].phys_cap - expected).abs() < 1e-5);
    let specialty = hospitals[&106105029];
    assert!(!specialty.services[emergency].offered);
    assert!(!specialty.services[ServiceLine::Maternity.index()].offered);
    assert!(specialty.services[ServiceLine::InpatientSurgical.index()].offered);
    assert_eq!(hospitals[&106100697].ownership, Ownership::Public);
    assert_eq!(fresno.system, clovis.system);
    assert_eq!(fresno.system, hospitals[&106105029].system);
    assert_eq!(d.systems[fresno.system.expect("common owner").0 as usize].reserve, Money::ZERO);
    assert_eq!(hospitals[&106100899].system, None);
    assert_eq!(fresno.represents, 1.0);
    let region = &d.regions[fresno.home.idx()];
    assert_eq!(fresno.debt, Money::from_whole_dollars(259_652_995).mul_f64(region.ratio));
    assert_eq!(clovis.debt, Money::from_whole_dollars(58_792_625).mul_f64(region.ratio));
    assert!(fresno.filed_debt && clovis.filed_debt);
    let filing = ctx.opening_hospitals.iter().find(|h| Some(h.facility) == fresno.opening_facility).unwrap();
    let (low, high) = filing.monthly_plant_range().unwrap();
    assert!(fresno.capital_month >= low * region.ratio - 1e-6);
    assert!(fresno.capital_month <= high * region.ratio + 1e-6);
    assert!(fresno.services.iter().all(|st| st.opening_capacity == st.phys_cap));
    assert_eq!(hospitals[&106104062].opening_plant_factor, 1.0);
    let mut without_debt = (*fresno).clone();
    without_debt.debt = Money::ZERO;
    let m = ctx.macro_state();
    let rate = m.policy_rate + m.credit_spread + crate::seed::risk_premium(&d.p, fresno.ownership);
    crate::seed::staff(&d.p, region, d.cost_index, d.wage_index, rate, &mut without_debt);
    let interest: f64 = fresno.services.iter().zip(&without_debt.services).filter(|(s, _)| s.offered)
        .map(|(s, z)| (s.ac - z.ac) * f64::from(s.phys_cap) * d.p.ty[fresno.ptype.index()].target_util).sum();
    assert!((interest - fresno.debt.dollars() * rate / 12.0).abs() < 1e-6);
    // New capacity is purchased at the current cost for that line.
    let mut expanded = (*fresno).clone();
    let si = ServiceLine::Emergency.index();
    expanded.services[si].phys_cap += 1.0;
    let extra = f64::from(expanded.services[si].phys_cap - fresno.services[si].phys_cap);
    crate::seed::staff(&d.p, region, d.cost_index, d.wage_index, rate, &mut expanded);
    let unit = d.p.svc[si].capital * d.cost_index * f64::from(fresno.cost_factor)
        * f64::from(fresno.cost_anchor) * d.p.ty[fresno.ptype.index()].cost_level;
    assert!((expanded.capital_month - fresno.capital_month - extra * unit).abs() < 1e-6);
    let line = &mut expanded.services[si];
    let old = line.opening_capacity;
    line.retire_capacity(line.phys_cap / 2.0);
    line.phys_cap *= 2.0;
    assert_eq!(line.opening_capacity, old / 2.0);
    assert!(region.abs_scale > region.ratio);
    assert_eq!(fresno.facility_scale(region), region.ratio);
    for (hospital, deposit) in [(fresno, 20_551_921), (clovis, 3_930), (hospitals[&106100797], 0)] {
        let scale = d.regions[hospital.home.idx()].ratio;
        assert_eq!(ents.get(hospital.id).capital, Money::from_whole_dollars(deposit).mul_f64(scale));
    }
    assert!(ents.get(hospitals[&106104062].id).capital > Money::ZERO, "missing financial statement uses the default");
    let synthetic = d.providers_iter().find(|p| !p.ptype.is_hospital() && p.home == fresno.home).unwrap();
    assert_eq!(synthetic.facility_scale(region), region.abs_scale);
    assert!((fresno.size / clovis.size - 500.0 / 109.0).abs() < 1e-5);
    let service = ServiceLine::InpatientMedical.index();
    let st_agnes = hospitals[&106100899];
    assert!((st_agnes.services[service].phys_cap / clovis.services[service].phys_cap - 4.0).abs() < 1e-5);
}

#[test]
fn hospital_gross_charges_use_full_established_rates_before_payer_discounts() {
    let mut w = world(Policy::default());
    w.annual();
    let s = ServiceLine::InpatientMedical;
    let need = need(0, s, Urgency::Emergent, 1.0);
    let payer = insured(0, PayerKey::Public(PublicProgram::Medicare));
    let offer = w.d.offers(&w.ctx, &need, &payer).into_iter()
        .find(|o| w.d.provider(o.provider).is_some_and(|p| p.ptype.is_hospital()) && o.price_for(payer.coverage[0].payer).is_some()).unwrap();
    let list = Money::from_whole_dollars(100_000);
    w.d.provider_mut(offer.provider).unwrap().services[s.index()].chargemaster = list;
    let before = w.d.provider(offer.provider).unwrap().books.clone();
    let b = w.d.book(&mut w.ctx, &need, &offer, &payer);
    assert!(b.delivered && b.diverted_offer.is_none());
    assert!(b.billed < list);
    let after = &w.d.provider(offer.provider).unwrap().books;
    assert_eq!(after.gross_charges - before.gross_charges, list);
    assert_eq!(after.admissions - before.admissions, 1);
}

#[test]
fn emtala_on_treats_emergent_uninsured_and_off_may_refuse() {
    let mut on = Policy::default();
    on.emergency.emtala = true;
    let mut w = world(on);
    w.annual();
    for pv in w.d.providers.iter_mut().flatten() {
        pv.treats_emergent_voluntarily = false;
    }
    assert_eq!(er_visit(&mut w, 1), Some(true));
    let mut off = Policy::default();
    off.emergency.emtala = false;
    let mut w = world(off);
    w.annual();
    for pv in w.d.providers.iter_mut().flatten() {
        pv.treats_emergent_voluntarily = false;
    }
    let result = er_visit(&mut w, 1);
    assert!(result != Some(true), "with no duty and no voluntary care the uninsured emergent patient is turned away");
}

#[test]
fn historical_payroll_sets_opening_clinician_and_support_pay() {
    let base = params();
    let ratio = 113.2 / 160.0;
    let historical = base.with_overrides(&BTreeMap::from([("delivery.workforce.initial_wage_index".into(), ratio)])).unwrap();
    let d = Delivery::new(&historical);
    let workforce = Workforce::new(&d.p, [1.0; 5]);
    for (i, c) in Clinician::ALL.iter().enumerate() {
        assert_eq!(workforce.wage[i], base.get(&format!("delivery.workforce.{}.wage", c.slug())) * ratio);
        assert_eq!(workforce.wage0[i], workforce.wage[i]);
    }
    assert_eq!(d.wage_index, ratio * base.get("delivery.workforce.support_wage_index"));
}

#[test]
fn monthly_payer_shares_count_each_payer_once() {
    let mut w = world(Policy::default());
    let id = w.first_of(ProviderType::CommunityHospital).unwrap();
    let public = PayerKey::Public(PublicProgram::Medicaid);
    let private = PayerKey::Product(ProductId(1));
    let weight = w.d.p.admin.mix_ewma as f32;
    w.d.provider_mut(id).unwrap().note_mix(private, 12.0);
    w.month();
    let pv = w.d.provider_mut(id).unwrap();
    pv.note_mix(private, 3.0);
    pv.note_mix(public, 9.0);
    w.month();
    let pv = w.d.provider(id).unwrap();
    assert!((pv.mix[&public] - 0.75 * weight).abs() < 1e-6);
    assert!((pv.mix[&private] - (1.0 - 0.75 * weight)).abs() < 1e-6);
    w.d.provider_mut(id).unwrap().note_mix(public, 1.0);
    w.month();
    let mix = &w.d.provider(id).unwrap().mix;
    assert!((mix.values().sum::<f32>() - 1.0).abs() < 1e-6);
    assert!((mix[&private] - (1.0 - 0.75 * weight) * (1.0 - weight)).abs() < 1e-6);
}

#[test]
fn distressed_sale_transfers_hospital_membership_once() {
    let mut w = world(Policy::default());
    let id = w.first_of(ProviderType::CommunityHospital).unwrap();
    let home = w.d.provider(id).unwrap().home;
    // Start with a distressed system-owned site and an unrelated local buyer.
    for sys in &mut w.d.systems {
        sys.members.retain(|member| *member != id);
    }
    let seller = SystemId(w.d.systems.len() as u32);
    w.d.systems.push(System { id: seller, region: home, members: vec![id], reserve: Money::ZERO, private_equity: false });
    let buyer = SystemId(w.d.systems.len() as u32);
    let other = w.d.providers_iter().find(|p| p.id != id && p.home == home && p.system.is_none()).unwrap().id;
    w.d.systems.push(System { id: buyer, region: home, members: vec![other], reserve: Money::ZERO, private_equity: false });
    w.d.provider_mut(other).unwrap().system = Some(buyer);
    w.d.provider_mut(id).unwrap().system = Some(seller);
    w.d.p.finance.distressed_sale_hospital = 1.0;
    w.d.p.finance.insolvency_grace_months = 1.0;
    w.ents.get_mut(id).capital = Money::from_whole_dollars(-50_000_000);
    w.month();
    let new_owner = w.d.provider(id).unwrap().system.unwrap();
    assert_ne!(new_owner, seller);
    assert!(w.d.systems[new_owner.0 as usize].members.contains(&id));
    assert_eq!(w.d.systems.iter().flat_map(|s| &s.members).filter(|&&m| m == id).count(), 1);
}

#[test]
fn selling_idle_capacity_settles_debt_then_supplies_cash_without_patient_revenue() {
    let usd = Money::from_whole_dollars;
    let mut p = Provider::new(EnterpriseId(0), ProviderType::CommunityHospital, Ownership::Nonprofit, RegionId(0), Month(0));
    p.debt = usd(100);
    p.settle_asset_sale(usd(70));
    assert_eq!((p.debt, p.pending), (usd(30), Money::ZERO));
    p.settle_asset_sale(usd(80));
    assert_eq!((p.debt, p.pending), (Money::ZERO, usd(50)));
    p.settle_asset_sale(usd(10));
    assert_eq!((p.ledger_in, p.ledger_out, p.pending), (usd(160), usd(100), usd(60)));
    assert_eq!(p.books.revenue, Money::ZERO);
    assert_eq!(p.books.profit(), Money::ZERO);
}

#[test]
fn insolvent_provider_exits() {
    let mut w = world(Policy::default());
    w.annual();
    let id = w.first_of(ProviderType::IndependentPractice).expect("a practice");
    w.ents.get_mut(id).capital = Money::from_whole_dollars(-50_000_000);
    w.d.provider_mut(id).unwrap().loss_years = 5;
    w.d.provider_mut(id).unwrap().rescued = true;
    for _ in 0..14 {
        w.month();
    }
    assert!(!w.d.provider(id).is_some_and(|p| p.active), "provider should have exited");
    assert!(w.ctx.sink.counter(metrics::CLOSURES) >= 1.0);
}

#[test]
fn settlement_conserves_money() {
    let mut w = world(Policy::default());
    w.annual();
    w.d.begin_month(&mut w.ctx, &mut w.ents);
    let cap_before: i64 = w.ents.items.iter().map(|e| e.capital.cents()).sum();
    let ids: Vec<EnterpriseId> = w.d.providers_iter().map(|p| p.id).take(10).collect();
    let mut paid = 0i64;
    for (i, id) in ids.iter().enumerate() {
        let split = PayerSplit {
            out_of_pocket: Money::from_whole_dollars(10 + i as i64),
            private_insurance: Money::from_whole_dollars(100 * (i as i64 + 1)),
            public: Money::from_whole_dollars(30),
            charity: Money::ZERO,
            uncompensated: Money::from_whole_dollars(7),
        };
        paid += split.collected().cents();
        let s = Settlement { provider: *id, service: ServiceLine::PrimaryCare, split, provider_charity: Money::from_whole_dollars(3) };
        w.d.settle(&mut w.ctx, &mut w.ents, &s);
    }
    let cap_after: i64 = w.ents.items.iter().map(|e| e.capital.cents()).sum();
    assert_eq!(cap_after - cap_before, paid, "provider cash rises by exactly what was collected");
    let revenue: i64 = w.d.providers_iter().map(|p| p.books.revenue.cents()).sum();
    assert_eq!(revenue, paid);
}

fn fingerprint(seed: u64) -> (Vec<(u32, i64, i64)>, usize) {
    let mut w = world_with(Policy::default(), 2, 3000, vec![], seed);
    run_months(&mut w, 26);
    let v = w.d.providers_iter().map(|p| (p.id.0, w.ents.get(p.id).capital.cents(), p.last_books.revenue.cents())).collect();
    (v, w.d.provider_count())
}

#[test]
fn deterministic_for_a_seed() {
    assert_eq!(fingerprint(11), fingerprint(11));
    assert_ne!(fingerprint(11), fingerprint(12));
}

#[test]
fn capacity_never_negative_and_prices_positive() {
    let mut w = world(Policy::default());
    run_months(&mut w, 30);
    for pv in w.d.providers_iter() {
        for s in &pv.services {
            assert!(s.phys_cap >= 0.0 && s.cap >= 0.0 && s.cap.is_finite());
            assert!(s.backlog >= 0.0);
        }
    }
    assert!(w.d.price_levels.iter().all(|p| p.is_finite() && *p >= 0.0));
}

#[test]
fn entry_respects_legal_rules() {
    let mut pol = Policy::default();
    pol.supply.physician_owned_hospital_ban = true;
    let mut w = world(pol);
    let r = RegionId(0);
    let spec = ProviderSpec::new(ProviderType::CommunityHospital, Ownership::PhysicianOwned, r);
    assert!(w.d.add_provider(&mut w.ctx, &mut w.ents, spec).is_err());
    let before = w.d.provider_count();
    let spec = ProviderSpec::new(ProviderType::RetailClinic, Ownership::ForProfit, r);
    let id = w.d.add_provider(&mut w.ctx, &mut w.ents, spec).expect("retail clinic may enter");
    assert_eq!(w.d.provider_count(), before + 1);
    assert!(w.d.provider(id).is_some());
}

#[test]
fn reputation_moves_with_ratings_and_rating_service_boost() {
    let mut w = world(Policy::default());
    let id = w.first_of(ProviderType::GroupPractice).expect("group practice");
    let before = w.d.provider(id).unwrap().reputation;
    w.d.provider_mut(id).unwrap().month_ratings = (50.0, 50.0);
    w.d.begin_month(&mut w.ctx, &mut w.ents);
    w.d.end_month(&mut w.ctx, &mut w.ents);
    assert!(w.d.provider(id).unwrap().reputation > before);
    w.d.set_rating_boost(None, 3.0);
    assert!(w.d.rating_boost[0] >= 3.0);
}

fn margins_by_type(w: &World) -> BTreeMap<ProviderType, Vec<f64>> {
    let mut by: BTreeMap<ProviderType, Vec<f64>> = BTreeMap::new();
    for p in w.d.providers_iter() {
        let rev = p.books.revenue.dollars();
        if rev > 0.0 {
            by.entry(p.ptype).or_default().push((rev - p.books.costs().dollars()) / rev);
        }
    }
    for v in by.values_mut() {
        v.sort_by(|a, b| a.partial_cmp(b).expect("finite margin"));
    }
    by
}

fn median(v: &[f64]) -> f64 {
    v[v.len() / 2]
}

fn margin_world(seed: u64) -> World {
    let supply = vec![
        RegionSupply { region: RegionId(0), urbanicity: 0.9, hospital_dominance: 0.5 },
        RegionSupply { region: RegionId(1), urbanicity: 0.5, hospital_dominance: 0.5 },
        RegionSupply { region: RegionId(2), urbanicity: 0.1, hospital_dominance: 0.5 },
    ];
    world_with(Policy::default(), 3, 6000, supply, seed)
}


fn margin_pool(seeds: &[u64]) -> BTreeMap<ProviderType, Vec<f64>> {
    let mut all: BTreeMap<ProviderType, Vec<f64>> = BTreeMap::new();
    for seed in seeds {
        let mut w = margin_world(*seed);
        run_months(&mut w, 11);
        for (t, v) in margins_by_type(&w) {
            all.entry(t).or_default().extend(v);
        }
    }
    for v in all.values_mut() {
        v.sort_by(|a, b| a.partial_cmp(b).expect("finite margin"));
    }
    all
}

#[test]
fn year_one_margins_by_type_are_in_published_bands() {
    let m = margin_pool(&[7, 8, 9]);
    let med = |t: ProviderType| median(&m[&t]);
    let neg = |t: ProviderType| m[&t].iter().filter(|x| **x < 0.0).count() as f64 / m[&t].len() as f64;
    // AHA/KFF: median community hospital operating margin a few percent.
    assert!((0.0..=0.09).contains(&med(ProviderType::CommunityHospital)), "community hospital {}", med(ProviderType::CommunityHospital));
    // MGMA: independent practices near breakeven to single digits.
    assert!((-0.08..=0.10).contains(&med(ProviderType::IndependentPractice)), "independent practice {}", med(ProviderType::IndependentPractice));
    assert!((-0.03..=0.12).contains(&med(ProviderType::GroupPractice)), "group practice {}", med(ProviderType::GroupPractice));
    // ASC Association: ambulatory surgery centers are profitable.
    assert!((0.02..=0.25).contains(&med(ProviderType::AmbulatorySurgeryCenter)), "asc {}", med(ProviderType::AmbulatorySurgeryCenter));
    // Rural hospitals earn less and a meaningful share lose money (Sheps: about 40%).
    if let Some(v) = m.get(&ProviderType::CriticalAccessHospital) {
        assert!(v.len() >= 5);
        assert!(neg(ProviderType::CriticalAccessHospital) >= 0.25, "rural losing share {}", neg(ProviderType::CriticalAccessHospital));
    }
    // Every type is below a 30% median margin and nothing is wildly insolvent on average.
    for (t, v) in m.iter().filter(|(_, v)| v.len() >= 5) {
        assert!(median(v) < 0.30, "{t:?} median {}", median(v));
        assert!(neg(*t) < 0.75, "{t:?} loses money in {:.0}% of cases", neg(*t) * 100.0);
    }
}

#[test]
fn closures_are_rare_and_practices_leave_by_acquisition() {
    let mut w = margin_world(8);
    let start = w.d.provider_count() as f64;
    run_months(&mut w, 36);
    let closures = w.ctx.sink.counter(metrics::CLOSURES);
    let sales = w.ctx.sink.counter(metrics::DISTRESSED_SALES);
    assert!(closures / start / 3.0 < 0.06, "closures {closures} of {start}");
    assert!(sales > closures, "distressed sales {sales} should exceed closures {closures}");
    let hospitals = w.d.providers.iter().flatten().filter(|p| p.ptype.is_hospital()).count() as f64;
    let hospitals_closed = w.d.providers.iter().flatten().filter(|p| p.ptype.is_hospital() && !p.active).count() as f64;
    assert!(hospitals_closed / hospitals / 3.0 < 0.05, "hospital closures {hospitals_closed} of {hospitals}");
}

#[test]
fn capacity_follows_supply_per_capita_not_demand() {
    let w = margin_world(7);
    for s in ServiceLine::ALL.iter().copied() {
        let sup: f64 = w.d.regions.iter().map(|r| r.supply[s.index()]).sum();
        let cap: f64 = w.d.providers_iter().filter(|p| p.services[s.index()].offered).map(|p| p.services[s.index()].phys_cap as f64).sum();
        assert!(sup > 0.0);
        assert!((cap / sup - 1.0).abs() < 0.2, "{s:?}: capacity {cap:.1} vs supply {sup:.1}");
    }
    // Rural primary care is tighter per capita than urban.
    let pc = |r: usize| w.d.regions[r].supply[ServiceLine::PrimaryCare.index()] / w.d.regions[r].sim_pop as f64;
    assert!(pc(2) < pc(0));
    // Small samples still cover every line in every region (pooled supply).
    let small = world_with(Policy::default(), 20, 150, vec![], 5);
    for s in ServiceLine::ALL.iter().copied() {
        for r in 0..20 {
            assert!(!small.d.providers(RegionId(r), s).is_empty(), "{s:?} has no provider in region {r}");
        }
    }
}

#[test]
fn overloaded_emergency_diverts_and_is_not_refused_for_capacity() {
    let mut w = world(Policy::default());
    w.annual();
    w.d.begin_month(&mut w.ctx, &mut w.ents);
    let payer = {
        let mut p = insured(1, PayerKey::Public(PublicProgram::Medicaid));
        p.region = RegionId(0);
        p
    };
    let ed_cap: f64 = w.d.providers(RegionId(0), ServiceLine::Emergency).iter().filter_map(|id| w.d.provider(*id)).map(|p| p.services[ServiceLine::Emergency.index()].cap as f64).sum();
    let total = (1.6 * ed_cap) as u32;
    let (mut delivered, mut refused) = (0, 0);
    for i in 0..total {
        let mut nd = need(i % 3000, ServiceLine::Emergency, Urgency::Emergent, 1.0);
        nd.episode_id = EpisodeId::from_parts(PersonId(i % 3000), i + 1);
        let offers = w.d.offers(&w.ctx, &nd, &payer);
        let Some(o) = offers.first().cloned() else { continue };
        if w.d.book(&mut w.ctx, &nd, &o, &payer).delivered { delivered += 1 } else { refused += 1 }
    }
    assert!(total > 20 && refused == 0, "delivered {delivered}, refused {refused} of {total}");
    assert!(w.ctx.sink.counter(metrics::DIVERSIONS) > 0.0, "an overloaded ED sends ambulances to another hospital");
    assert_eq!(w.ctx.sink.counter(metrics::REFUSED_BY_LINE[ServiceLine::Emergency.index()]), 0.0);
}

#[test]
fn standing_slots_keep_dialysis_patients_and_queue_new_ones() {
    let mut w = world(Policy::default());
    w.annual();
    w.d.begin_month(&mut w.ctx, &mut w.ents);
    let mut payer = insured(1, PayerKey::Public(PublicProgram::Medicare));
    payer.region = RegionId(0);
    let mut nd = need(1, ServiceLine::Dialysis, Urgency::Scheduled, 1.0);
    nd.deferrable_months = 0;
    let o = w.d.offers(&w.ctx, &nd, &payer).first().cloned().expect("a dialysis offer");
    let pid = o.provider;
    {
        let st = &mut w.d.provider_mut(pid).unwrap().services[ServiceLine::Dialysis.index()];
        st.phys_cap = 5.0;
        st.cap = 5.0;
    }
    assert!(w.d.book(&mut w.ctx, &nd, &o, &payer).delivered, "the first patient is admitted");
    // Next month the chair is still held even though the line is now flooded.
    w.d.end_month(&mut w.ctx, &mut w.ents);
    w.ctx.advance();
    w.d.begin_month(&mut w.ctx, &mut w.ents);
    {
        let st = &mut w.d.provider_mut(pid).unwrap().services[ServiceLine::Dialysis.index()];
        st.cap = 5.0;
        st.used = 500.0;
        st.backlog = 500.0;
        st.util = 5.0;
    }
    let again = w.d.offers(&w.ctx, &nd, &payer);
    assert_eq!(again.len(), 1, "a standing patient is offered only their own provider");
    assert!(w.d.book(&mut w.ctx, &nd, &again[0], &payer).delivered, "the established patient keeps the slot");
    let mut newcomer = need(2, ServiceLine::Dialysis, Urgency::Scheduled, 1.0);
    newcomer.deferrable_months = 0;
    let mut p2 = insured(2, PayerKey::Public(PublicProgram::Medicare));
    p2.region = RegionId(0);
    let b = w.d.book(&mut w.ctx, &newcomer, &o, &p2);
    assert!(!b.delivered && b.refusal == Some(hs_market_api::Refusal::NoCapacity), "a new patient waits for a place");
}

#[test]
fn standing_holders_and_emergencies_are_not_delayed_by_months() {
    let mut w = world_with(Policy::default(), 2, 6000, vec![], 5);
    let mut payer = insured(1, PayerKey::Public(PublicProgram::Medicare));
    payer.region = RegionId(0);
    let mut nd = need(1, ServiceLine::Dialysis, Urgency::Scheduled, 1.0);
    nd.deferrable_months = 0;
    let o = w.d.offers(&w.ctx, &nd, &payer).first().cloned().expect("a dialysis offer");
    let pid = o.provider;
    assert!(w.d.book(&mut w.ctx, &nd, &o, &payer).delivered);
    w.d.end_month(&mut w.ctx, &mut w.ents);
    w.ctx.advance();
    w.d.begin_month(&mut w.ctx, &mut w.ents);
    {
        let st = &mut w.d.provider_mut(pid).unwrap().services[ServiceLine::Dialysis.index()];
        st.used = 500.0;
        st.backlog = 500.0;
        st.util = 5.0;
    }
    let again = w.d.offers(&w.ctx, &nd, &payer);
    assert!(f64::from(again[0].expected_wait_days) <= w.d.p.queue.standing_lag_days.ceil(), "a holder is offered the scheduling lag");
    let b = w.d.book(&mut w.ctx, &nd, &again[0], &payer);
    assert!(b.delivered && b.delay_months == 0, "a holder is served on schedule even on a flooded line");
    // An emergency at a flooded emergency department is delayed by boarding days at most.
    let ne = need(3, ServiceLine::Emergency, Urgency::Emergent, 1.0);
    let eo = w.d.offers(&w.ctx, &ne, &payer).first().cloned().expect("an ED offer");
    {
        let st = &mut w.d.provider_mut(eo.provider).unwrap().services[ServiceLine::Emergency.index()];
        st.used = 1e4;
        st.backlog = 1e4;
        st.util = 5.0;
    }
    let b = w.d.book(&mut w.ctx, &ne, &eo, &payer);
    assert!(b.delivered && b.delay_months == 0, "emergent care is delivered the same month");
}

#[test]
fn dialysis_capacity_stretches_and_overflow_costs_more() {
    let mut w = world_with(Policy::default(), 2, 6000, vec![], 5);
    let mut payer = insured(1, PayerKey::Public(PublicProgram::Medicare));
    payer.region = RegionId(0);
    let nd = need(1, ServiceLine::Dialysis, Urgency::Scheduled, 1.0);
    let o = w.d.offers(&w.ctx, &nd, &payer).first().cloned().expect("a dialysis offer");
    let pv = w.d.provider(o.provider).unwrap();
    assert!(w.d.elastic_factor(ServiceLine::Dialysis) > 1.0 && w.d.elastic_factor(ServiceLine::Rehab) == 1.0);
    let cap = pv.services[ServiceLine::Dialysis.index()].cap as f64;
    let (a, _) = w.d.queue_state(&w.ctx, pv, ServiceLine::Dialysis, cap, Urgency::Scheduled);
    let (b, _) = w.d.queue_state(&w.ctx, pv, ServiceLine::Rehab, 0.0, Urgency::Scheduled);
    assert!(a < 1.0 + b + 1e-9 && a < 1.0, "the load ratio is measured against the stretched capacity");
    let pid = o.provider;
    let before = w.d.provider(pid).unwrap().books.nonlabor;
    {
        let st = &mut w.d.provider_mut(pid).unwrap().services[ServiceLine::Dialysis.index()];
        st.used = st.cap * 1.1;
    }
    w.d.end_month(&mut w.ctx, &mut w.ents);
    let st = &w.d.provider(pid).unwrap().services[ServiceLine::Dialysis.index()];
    assert!(st.backlog < 1e-3, "work within the stretched capacity leaves no backlog");
    assert!(w.d.provider(pid).unwrap().books.nonlabor > before, "units above physical capacity cost a premium");
}

#[test]
fn agents_represent_real_facilities_at_any_sample_size() {
    let small = world_with(Policy::default(), 2, 3000, vec![], 5);
    let big = world_with(Policy::default(), 2, 9000, vec![], 5);
    for t in [ProviderType::CommunityHospital, ProviderType::IndependentPractice] {
        let (a, b) = (small.d.represented(t), big.d.represented(t));
        assert!(a > 0.0 && b > 0.0);
        assert!((0.5..2.0).contains(&(a / b)), "{t:?}: represented {a:.1} vs {b:.1}");
    }
    assert!(small.d.provider_count() < big.d.provider_count());
    assert!(small.d.market_population() > 0.0);
}

#[test]
fn chargemaster_ratchet_applies_once_per_annual_round() {
    // Every extra refresh of list prices (after bargaining, an entrant opening, a policy change) used to ratchet again,
    // so chargemasters compounded at several times the inflation rate.
    let mut w = world(Policy::default());
    run_months(&mut w, 2);
    let cm = |w: &World| w.d.providers_iter().map(|p| p.services.iter().map(|s| s.chargemaster.cents() as f64).sum::<f64>()).sum::<f64>();
    let before = cm(&w);
    for _ in 0..5 {
        for r in 0..w.d.regions.len() {
            crate::pricing::update_list_prices_region(&mut w.d, &w.ctx, r, false);
        }
    }
    let after_plain = cm(&w);
    assert!((after_plain / before - 1.0).abs() < 1e-9, "refreshes without the annual step leave chargemasters alone: {before} -> {after_plain}");
    for r in 0..w.d.regions.len() {
        crate::pricing::update_list_prices_region(&mut w.d, &w.ctx, r, true);
    }
    let infl = w.ctx.macro_state().medical_price_inflation;
    let grown = cm(&w) / after_plain - 1.0;
    assert!(grown > 0.0 && grown <= infl * 1.01 + 1e-6, "one annual step raises chargemasters by at most the inflation rate: {grown} vs {infl}");
}

#[test]
fn affiliation_total_and_regional_dominance_are_distinct_at_initialization() {
    let region = |dominance| RegionSupply { region: RegionId(0), urbanicity: 0.85, hospital_dominance: dominance };
    let counts = |dominance| {
        let w = world_with(Policy::current_us(), 1, 4000, vec![region(dominance)], 7);
        let totals = w.d.providers_iter().filter(|p| p.ptype.is_hospital())
            .fold((0usize, 0usize), |(n, m), p| (n + 1, m + usize::from(p.system.is_some())));
        assert!(totals.0 > 0);
        assert!((totals.1 as f64 - totals.0 as f64 * w.d.p.merger.hospital_system_share).abs() < 1.0);
        totals
    };
    assert_eq!(counts(0.0), counts(1.0));
}

#[test]
fn public_operating_support_credits_each_month_of_service_once() {
    let mut w = world(Policy::current_us());
    let hospital = w.d.providers_iter().find(|p| p.ptype.is_hospital()).unwrap().id;
    for p in w.d.providers.iter_mut().flatten() {
        p.ownership = if p.id == hospital { Ownership::Public } else { Ownership::Nonprofit };
    }
    let rate = w.d.p.finance.public_subsidy_share;
    let mut sum = Money::ZERO;
    for _ in 0..2 {
        let before = w.d.provider(hospital).unwrap().ledger_in;
        w.month();
        let p = w.d.provider(hospital).unwrap();
        let expected = (Money::from_dollars(p.labor_month) + Money::from_dollars(p.capital_month)).mul_f64(rate);
        sum += expected;
        assert!(expected > Money::ZERO);
        assert_eq!(p.books.subsidy, sum);
        assert_eq!(p.ledger_in - before, expected);
        assert_eq!(w.d.take_operating_support(), expected);
        assert_eq!(w.d.take_operating_support(), Money::ZERO);
    }
}

#[test]
fn hospital_operating_losses_weight_facilities_and_include_earned_support() {
    let mut w = world(Policy::current_us());
    let mut hospitals = 0;
    for p in w.d.providers.iter_mut().flatten().filter(|p| p.ptype.is_hospital()) {
        p.books = Books::default();
        p.ownership = types::Ownership::Nonprofit;
        p.represents = 1.0;
        if hospitals < 2 {
            p.books.revenue = Money::from_whole_dollars(100);
            p.books.labor = Money::from_whole_dollars(110);
            if hospitals == 0 {
                p.represents = 4.0;
            } else {
                p.ownership = types::Ownership::Public;
                p.books.subsidy = Money::from_whole_dollars(30);
            }
        }
        hospitals += 1;
    }
    assert!(hospitals >= 2);
    assert_eq!(w.d.hospital_operating_loss_share(), Some(0.8));
}
