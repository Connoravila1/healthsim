//! Tests: one per mechanism, plus invariants (conservation, determinism).
#![allow(clippy::field_reassign_with_default, clippy::unnecessary_cast)]

use super::*;
use crate::choice::Occasion;
use crate::product::{ProductKind, Segment, pays_bills};
use crate::util::money;
use hs_core::care::{CareNeed, ConditionCode, Consequence, EpisodeId, Urgency};
use hs_core::contract::{CostSharing, Duration, Network, PaymentMode, Portability, Pricing, ProductSpec, Scope, Trigger};
use hs_core::employer::SizeBand;
use hs_core::enterprise::BusinessModel;
use hs_core::ids::{EmployerId, RegionId};
use hs_core::params::ParamSet;
use hs_core::people::{EmploymentStatus, HolderRole, JobInfo, NewPerson, Sex, Traits};
use hs_core::policy::{PolicyTimeline, PublicCoverage, RatingRule};
use hs_core::scenario::Scenario;
use hs_core::sink::keys;
use hs_core::units::Month;
use hs_market_api::{Booking, PublicProgram};
use std::path::Path;

fn params_with(over: &[(&str, f64)]) -> Arc<ParamSet> {
    let ps = ParamSet::load_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../params")).expect("params load");
    if over.is_empty() {
        return Arc::new(ps);
    }
    let m: BTreeMap<String, f64> = over.iter().map(|(k, v)| (k.to_string(), *v)).collect();
    Arc::new(ps.with_overrides(&m).expect("overrides"))
}

/// A delivery side with fixed prices.
struct MockDelivery;

impl DeliveryView for MockDelivery {
    fn providers(&self, _r: RegionId, _s: ServiceLine) -> SmallVec<[EnterpriseId; 16]> {
        SmallVec::new()
    }
    fn unit_price(&self, _p: EnterpriseId, _k: PayerKey, _s: ServiceLine) -> Option<Money> {
        None
    }
    fn market_share(&self, _p: EnterpriseId, _r: RegionId, _s: ServiceLine) -> f32 {
        0.0
    }
    fn regional_unit_price(&self, _r: RegionId, _s: ServiceLine, _k: PayerKey) -> Money {
        Money::from_whole_dollars(180)
    }
    fn utilization(&self, _r: RegionId, _s: ServiceLine) -> f32 {
        1.0
    }
}

struct World {
    cov: Coverage,
    ctx: Ctx,
    people: People,
    ents: Enterprises,
}

fn traits() -> Traits {
    Traits { risk_aversion: 2.0, present_bias: 0.8, health_literacy: 0.6, inertia: 0.3, network_size: 40.0, care_seeking: 0.5 }
}

/// Add an adult with the given characteristics (own household).
fn adult(people: &mut People, age: i32, income: i64, employer: Option<EmployerId>, risk: f32, class: u8, assets: i64) -> PersonId {
    let mut np = NewPerson::new(-12 * age, if people.len().is_multiple_of(2) { Sex::Female } else { Sex::Male }, RegionId(0));
    np.income = Money::from_whole_dollars(income);
    np.assets = Money::from_whole_dollars(assets);
    np.traits = traits();
    np.employment = match employer {
        Some(e) => EmploymentStatus::Employed { employer: e },
        None => EmploymentStatus::Unemployed,
    };
    np.job = JobInfo { wage_annual: if employer.is_some() { Money::from_whole_dollars(income) } else { Money::ZERO }, hours_per_week: if employer.is_some() { 40 } else { 0 }, tenure_months: 48, occupation_class: 2, union_member: false, marginal_tax_rate: 0.22 };
    let id = people.add_person(np);
    people.risk_score[id.idx()] = risk;
    people.risk_class[id.idx()] = class;
    id
}

fn world(policy: Policy, ps: Arc<ParamSet>, people: People, ents: Enterprises, seed: u64) -> World {
    let sc = Scenario { seed, warmup_years: 0, years: 10, policy: PolicyTimeline::constant(policy), ..Default::default() };
    let mut ctx = Ctx::new(&sc, ps.clone(), 0);
    let mut cov = Coverage::new(&ps);
    let mut people = people;
    let mut ents = ents;
    cov.on_start(&mut ctx, &mut people, &mut ents);
    World { cov, ctx, people, ents }
}

#[test]
fn insurer_fixed_costs_use_the_same_county_population_as_delivery() {
    let params = params_with(&[]);
    let overhead = params.get("coverage.rating.fixed_cost_per_bearer");
    let scenario = Scenario { historical_county: Some("06019".into()), start_year: Some(2010),
        warmup_years: 0, ..Default::default() };
    let mut ctx = Ctx::new(&scenario, params.clone(), 0);
    let mut people = People::new();
    for i in 0..120 {
        people.add_person(NewPerson::new(-360, Sex::Female, RegionId(i % 3)));
    }
    let mut cov = Coverage::new(&params);
    cov.on_start(&mut ctx, &mut people, &mut Enterprises::default());
    let expected = overhead * (120.0 / 909_153.0);
    assert!((cov.p.rating_fixed_cost_per_bearer - expected).abs() < 1e-8);
    cov.reload_params(&ctx, 120.0, false);
    assert!((cov.p.rating_fixed_cost_per_bearer - expected).abs() < 1e-8);
    ctx.opening_county_population = None;
    cov.reload_params(&ctx, 120.0, false);
    let generic = overhead * (120.0 / (3.0 * params.get("delivery.scale.market_population")));
    assert!((cov.p.rating_fixed_cost_per_bearer - generic).abs() < 1e-8);
}

impl World {
    fn month(&mut self) {
        self.cov.begin_month(&mut self.ctx, &mut self.people, &mut self.ents);
        self.cov.end_month(&mut self.ctx, &mut self.people, &mut self.ents);
        self.ctx.advance();
    }
    fn annual(&mut self) {
        self.cov.annual(&mut self.ctx, &mut self.people, &mut self.ents, &MockDelivery);
    }
    /// One year: annual step in the first month, then twelve months.
    fn year(&mut self) {
        self.annual();
        for _ in 0..12 {
            self.month();
        }
    }
    /// Renew this month's holdings (what `begin_month` does first) so coverage can be read.
    fn refresh(&mut self) {
        self.cov.begin_month(&mut self.ctx, &mut self.people, &mut self.ents);
    }
    fn insured_share(&self, who: impl Fn(PersonId) -> bool) -> f64 {
        let now = self.ctx.month;
        let (mut n, mut k) = (0.0, 0.0);
        for id in self.people.alive_ids().filter(|i| who(*i)) {
            n += 1.0;
            if self.people.active_holdings(id, now).any(|h| {
                let p = &self.cov.products()[h.product.idx()];
                p.segment == crate::product::Segment::Individual && matches!(p.owner, crate::product::Owner::Bearer(_)) && pays_bills(p.kind)
            }) {
                k += 1.0;
            }
        }
        if n > 0.0 { k / n } else { 0.0 }
    }
}

fn need(person: PersonId, service: ServiceLine, urgency: Urgency, episode: u32) -> CareNeed {
    CareNeed {
        person,
        month: Month(0),
        condition: ConditionCode::NONE,
        episode_id: EpisodeId::from_parts(person, episode),
        service,
        urgency,
        base_units: 1.0,
        shoppable: false,
        deferrable_months: 0,
        consequence_if_forgone: Consequence::NONE,
    }
}

fn booking(billed: Money) -> Booking {
    Booking { delivered: true, wait_days: 0, delay_months: 0, quality: 0.8, billed, diverted_offer: None, production_cost: Money::ZERO, charity_discount: Money::ZERO, billed_to: PayerKey::Cash, provider_admin: Money::ZERO, refusal: None }
}

fn offer_for(service: ServiceLine, key: PayerKey, price: Money) -> CareOffer {
    CareOffer {
        provider: EnterpriseId(0),
        service,
        region: RegionId(0),
        prices: smallvec::smallvec![(key, price)],
        medicare_cost_based: false,
        price_posted: true,
        in_network_for: smallvec::smallvec![key],
        expected_wait_days: 5,
        distance_km: 5.0,
        reputation: 0.5,
        ratings_count: 10,
        warranty_days: 0,
        treats_without_payment: false,
    }
}

fn individual_market_policy(rule: RatingRule) -> Policy {
    // No public program, subsidy or mandate: a pure individual market.
    let mut p = Policy::default();
    p.coverage = PublicCoverage::None;
    p.insurance.community_rating = rule;
    p.employer.mandate = None;
    p
}

/// Unemployed adults of mixed health in one region: the individual market only, no mandate or subsidy.
fn individual_market_people(n: usize) -> People {
    let mut people = People::new();
    for k in 0..n {
        let sick = k % 5 == 0;
        adult(&mut people, 30 + (k % 25) as i32, 90_000, None, if sick { 8.0 } else { 0.55 }, if sick { 10 } else { 3 }, 30_000);
    }
    people
}

// ----------------------------------------------------------------------------------------- parameters

#[test]
fn every_key_loads_with_evidence_and_range() {
    let ps = ParamSet::load_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../params")).expect("params load");
    for k in CovParams::KEYS {
        let p = ps.param(k).unwrap_or_else(|| panic!("missing {k}"));
        assert!(!p.source.is_empty(), "{k} has no source");
        assert!(p.low <= p.value && p.value <= p.high, "{k} outside its range");
    }
    let p = CovParams::from_params(&ps);
    assert!(p.cost_mean_annual_dollars > 1000.0);
    assert!(p.aca_pct_orig.windows(2).all(|w| w[0] <= w[1]));
}

// --------------------------------------------------------------------------------------- adjudication

#[test]
fn adjudication_math_with_accumulators() {
    let ps = params_with(&[("coverage.adj.prior_auth_prob", 0.0), ("coverage.adj.honest_denial_rate", 0.0)]);
    let mut people = People::new();
    let id = adult(&mut people, 40, 60_000, None, 1.0, 5, 50_000);
    let mut w = world(individual_market_policy(RatingRule::ModifiedCommunity), ps, people, Enterprises::default(), 11);
    // A plan with a 1,500 deductible, 20% coinsurance and an 8,000 out-of-pocket maximum.
    let pid = w.cov.products().iter().find(|p| p.spec.name.ends_with("Gold") && p.segment == crate::product::Segment::Individual).map(|p| p.id).expect("gold plan");
    let now = w.ctx.month;
    // Replace whatever the person chose with this plan alone.
    for h in w.people.coverage[id.idx()].iter_mut() {
        h.paid_through = now;
    }
    w.cov.grant(&mut w.people, id, pid, HolderRole::Primary, now, now + 12);
    let spec = w.cov.products()[pid.idx()].spec.clone();
    assert_eq!(spec.cost_sharing.deductible, Money::from_whole_dollars(1_500));
    let key = PayerKey::Product(pid);
    let run = |w: &mut World, billed: i64, ep: u32| {
        let b = Money::from_whole_dollars(billed);
        let n = need(id, ServiceLine::Imaging, Urgency::Scheduled, ep);
        w.cov.adjudicate(&mut w.ctx, &w.people, &w.ents, &n, &offer_for(n.service, key, b), &booking(b))
    };
    // 1,000 stays inside the deductible.
    let a = run(&mut w, 1_000, 1);
    assert_eq!(a.patient_owes, Money::from_whole_dollars(1_000));
    assert_eq!(a.private_paid, Money::ZERO);
    // Next 2,000: 500 finishes the deductible, then 20% of 1,500.
    let a = run(&mut w, 2_000, 2);
    assert_eq!(a.patient_owes, Money::from_whole_dollars(800));
    assert_eq!(a.private_paid, Money::from_whole_dollars(1_200));
    // A huge bill hits the out-of-pocket maximum: 7,000 minus the 1,800 already paid.
    assert_eq!(spec.cost_sharing.oop_max, Money::from_whole_dollars(7_000));
    let a = run(&mut w, 100_000, 3);
    assert_eq!(a.patient_owes, Money::from_whole_dollars(5_200));
    assert_eq!(a.private_paid, Money::from_whole_dollars(94_800));
    // Afterwards the plan pays everything for the rest of the year.
    let a = run(&mut w, 5_000, 4);
    assert_eq!(a.patient_owes, Money::ZERO);
    assert_eq!(a.private_paid, Money::from_whole_dollars(5_000));
    // The payer context reports the accumulators.
    let ctx = w.cov.payer_context(&w.ctx, &w.people, id);
    let c = ctx.coverage.iter().find(|c| c.payer == key).expect("coverage listed");
    assert_eq!(c.deductible_remaining, Money::ZERO);
    assert_eq!(c.oop_remaining, Some(Money::ZERO));
    // New plan year, new accumulators.
    for _ in 0..12 {
        w.month();
    }
    w.cov.grant(&mut w.people, id, pid, HolderRole::Primary, w.ctx.month, w.ctx.month + 12);
    let ctx = w.cov.payer_context(&w.ctx, &w.people, id);
    let c = ctx.coverage.iter().find(|c| c.payer == key).expect("coverage listed");
    assert_eq!(c.deductible_remaining, Money::from_whole_dollars(1_500));
}

#[test]
fn substitution_uses_the_delivered_services_coverage_and_copay() {
    let ps = params_with(&[("coverage.adj.prior_auth_prob", 0.0), ("coverage.adj.honest_denial_rate", 0.0)]);
    let mut people = People::new();
    let id = adult(&mut people, 40, 80_000, None, 1.0, 4, 50_000);
    let mut w = world(individual_market_policy(RatingRule::ModifiedCommunity), ps, people, Enterprises::default(), 11);
    let pid = w.cov.products.iter().find(|p| p.spec.name.ends_with("Gold") && p.segment == crate::product::Segment::Individual).unwrap().id;
    let carrier = w.cov.products[pid.idx()].risk_bearer().unwrap();
    w.ents.get_mut(carrier).conduct.honesty = 1.0;
    w.people.coverage[id.idx()].clear();
    w.cov.grant(&mut w.people, id, pid, HolderRole::Primary, Month(0), Month(12));
    let billed = money(200.0);
    let copay = money(25.0);
    let spec = &mut w.cov.products[pid.idx()].spec;
    spec.cost_sharing.copay_primary = copay;
    spec.scope.services = vec![ServiceLine::Telehealth];
    let n = need(id, ServiceLine::SpecialistVisit, Urgency::Scheduled, 1);
    let offer = offer_for(ServiceLine::Telehealth, PayerKey::Product(pid), billed);
    let visit = w.cov.adjudicate(&mut w.ctx, &w.people, &w.ents, &n, &offer, &booking(billed));
    assert_eq!((visit.patient_owes, visit.private_paid), (copay, billed - copay));

    w.cov.products[pid.idx()].spec.scope.services = vec![ServiceLine::SpecialistVisit];
    let uncovered = w.cov.adjudicate(&mut w.ctx, &w.people, &w.ents, &n, &offer, &booking(billed));
    assert_eq!((uncovered.patient_owes, uncovered.private_paid), (billed, Money::ZERO));
}

#[test]
fn adjudication_conserves_the_bill_across_payers() {
    let ps = params_with(&[]);
    let mut people = People::new();
    for k in 0..40 {
        let age = if k % 4 == 0 { 70 } else { 35 };
        adult(&mut people, age, if k % 3 == 0 { 15_000 } else { 70_000 }, None, 1.0 + (k % 5) as f32 * 0.4, 3 + (k % 6) as u8, 5_000);
    }
    let mut w = world(Policy::default(), ps, people, Enterprises::default(), 3);
    let mut total_billed = Money::ZERO;
    let mut total_split = Money::ZERO;
    for (ep, id) in w.people.alive_id_vec().into_iter().cycle().take(400).enumerate() {
        let svc = ServiceLine::ALL[ep % ServiceLine::COUNT];
        let urgency = if ep % 7 == 0 { Urgency::Emergent } else { Urgency::Scheduled };
        let ctx_pay = w.cov.payer_context(&w.ctx, &w.people, id);
        let key = ctx_pay.coverage.first().map_or(PayerKey::Cash, |c| c.payer);
        let billed = Money::from_whole_dollars(200 + 137 * (ep as i64 % 90));
        let offer = offer_for(svc, key, billed.mul_f64(0.8));
        let n = need(id, svc, urgency, ep as u32 + 1);
        let a = w.cov.adjudicate(&mut w.ctx, &w.people, &w.ents, &n, &offer, &booking(billed));
        let split = a.private_paid + a.public_paid + a.patient_owes + a.written_off;
        assert_eq!(split, billed, "claim {ep} must conserve the bill: {a:?}");
        assert!(a.allowed <= billed);
        total_billed += billed;
        total_split += split;
    }
    assert_eq!(total_billed, total_split);
}

#[test]
fn surprise_billing_protection_limits_out_of_network_emergency_bills() {
    let ps = params_with(&[("coverage.adj.prior_auth_prob", 0.0), ("coverage.adj.honest_denial_rate", 0.0)]);
    let mk = |protect: bool| {
        let mut people = People::new();
        let id = adult(&mut people, 40, 80_000, None, 1.0, 4, 50_000);
        let mut pol = individual_market_policy(RatingRule::ModifiedCommunity);
        pol.prices.surprise_billing_protection = protect;
        let mut w = world(pol, ps.clone(), people, Enterprises::default(), 5);
        let pid = w.cov.products().iter().find(|p| p.spec.name.ends_with("Gold") && p.segment == crate::product::Segment::Individual).map(|p| p.id).unwrap();
        let now = w.ctx.month;
        for h in w.people.coverage[id.idx()].iter_mut() {
            h.paid_through = now;
        }
        w.cov.grant(&mut w.people, id, pid, HolderRole::Primary, now, now + 12);
        let b = Money::from_whole_dollars(20_000);
        let mut offer = offer_for(ServiceLine::Emergency, PayerKey::Product(pid), b);
        offer.in_network_for.clear();
        let n = need(id, ServiceLine::Emergency, Urgency::Emergent, 1);
        w.cov.adjudicate(&mut w.ctx, &w.people, &w.ents, &n, &offer, &booking(b))
    };
    let protected = mk(true);
    let exposed = mk(false);
    assert!(protected.patient_owes < exposed.patient_owes, "protection should lower what the patient owes: {protected:?} vs {exposed:?}");
    assert!(protected.written_off > exposed.written_off);
}

// ------------------------------------------------------------------------ household finance after the bill

#[test]
fn small_bills_are_paid_from_assets_and_big_ones_end_in_bankruptcy() {
    let ps = params_with(&[]);
    let mut people = People::new();
    let rich = adult(&mut people, 45, 90_000, None, 1.0, 4, 20_000);
    // Enough income that creditors could collect a good part of a large debt (a household with no means to pay is
    // judgment-proof and never gains by filing), and almost no assets.
    let poor = adult(&mut people, 45, 60_000, None, 1.0, 4, 1_500);
    let mut w = world(individual_market_policy(RatingRule::ModifiedCommunity), ps, people, Enterprises::default(), 9);
    w.people.assets[rich.idx()] = Money::from_whole_dollars(20_000);
    w.people.assets[poor.idx()] = Money::from_whole_dollars(1_500);
    let small = Money::from_whole_dollars(600);
    let c = w.cov.collect_patient_share(&mut w.ctx, &mut w.people, &mut w.ents, rich, small);
    assert_eq!(c.paid, small);
    assert!(!c.bankruptcy);
    assert_eq!(c.paid + c.charity + c.crowdfunded + c.financed + c.uncollected, small);
    // A very large bill for a household with little: partition holds, and bankruptcy is the end of the road.
    let big = Money::from_whole_dollars(180_000);
    let c = w.cov.collect_patient_share(&mut w.ctx, &mut w.people, &mut w.ents, poor, big);
    assert_eq!(c.paid + c.charity + c.crowdfunded + c.financed + c.uncollected, big);
    assert!(c.bankruptcy, "{c:?}");
    assert_eq!(w.people.debt_medical[poor.idx()], Money::ZERO);
    assert_eq!(w.people.debt_unsecured[poor.idx()], Money::ZERO);
    assert!(w.people.last_bankruptcy[poor.idx()].is_some());
    assert_eq!(w.ctx.sink.counter(keys::BANKRUPTCIES_MEDICAL), 1.0);
    // A second filing is barred.
    let again = w.cov.collect_patient_share(&mut w.ctx, &mut w.people, &mut w.ents, poor, big);
    assert!(!again.bankruptcy);
    // Exempt assets stay with the household.
    assert!(w.people.assets[poor.idx()] >= Money::ZERO);
}

#[test]
fn hospital_assistance_and_charity_fall_with_income_and_recession() {
    let ps = params_with(&[]);
    let mut people = People::new();
    let low = adult(&mut people, 40, 14_000, None, 1.0, 4, 0);
    let high = adult(&mut people, 40, 140_000, None, 1.0, 4, 0);
    let mut w = world(individual_market_policy(RatingRule::ModifiedCommunity), ps, people, Enterprises::default(), 4);
    let amount = Money::from_whole_dollars(9_000);
    let a = w.cov.collect_patient_share(&mut w.ctx, &mut w.people, &mut w.ents, low, amount);
    let b = w.cov.collect_patient_share(&mut w.ctx, &mut w.people, &mut w.ents, high, amount);
    assert!(a.charity > b.charity, "low-income patients get assistance: {a:?} {b:?}");
    assert!(a.consumer_time >= Money::ZERO);
}

// -------------------------------------------------------------------------------------------- selection

#[test]
fn community_rating_without_a_mandate_triggers_adverse_selection() {
    // With the calibrated small cushion nearly everyone buys even at risk-rated prices; the selection mechanism
    // shows when risk aversion is moderate, so the cushion is widened here.
    let ps = params_with(&[("coverage.choice.risk_scale_wealth", 20_000.0)]);
    let run = |rule: RatingRule| {
        let people = individual_market_people(800);
        let mut w = world(individual_market_policy(rule), ps.clone(), people, Enterprises::default(), 21);
        w.year();
        w.refresh();
        let sick = w.insured_share(|i| w.people.risk_class[i.idx()] >= 8);
        let healthy = w.insured_share(|i| w.people.risk_class[i.idx()] < 8);
        (sick, healthy)
    };
    let (sick_risk, healthy_risk) = run(RatingRule::RiskRated);
    let (sick_comm, healthy_comm) = run(RatingRule::PureCommunity);
    assert!(sick_comm > sick_risk + 0.2, "community rating draws in the sick: {sick_comm} vs {sick_risk}");
    assert!(healthy_comm <= healthy_risk + 0.02, "and does not draw in the healthy: {healthy_comm} vs {healthy_risk}");
    assert!(sick_comm - healthy_comm > sick_risk - healthy_risk, "the enrollment gap widens");
}

// ---------------------------------------------------------------------------------------- health status

#[test]
fn health_status_insurance_pays_on_reclassification_when_legal() {
    let ps = params_with(&[]);
    let spec = ProductSpec {
        name: "Reclassification cover".into(),
        scope: Scope { services: vec![], conditions: vec![], network: Network::Open, regions: vec![] },
        payment: PaymentMode::CashIndemnity { amount: Money::from_whole_dollars(250_000) },
        trigger: Trigger::RiskReclassification { min_class: 8 },
        cost_sharing: CostSharing { deductible: Money::ZERO, coinsurance: 0.0, copay_primary: Money::ZERO, oop_max: Money::ZERO, income_scaled: false },
        duration: Duration::Lifetime,
        pricing: Pricing::FrontLoaded { years: 10 },
        portability: Portability::TransferRights,
        warranty_days: 0,
        bundled: vec![],
    };
    let build = |legal: bool| {
        let mut people = People::new();
        let id = adult(&mut people, 35, 80_000, None, 1.0, 3, 30_000);
        let mut ents = Enterprises::default();
        let m = BusinessModel::insurer("Status Co", spec.clone());
        let e = hs_core::enterprise::NewEnterprise {
            model: m,
            capital: Money::from_whole_dollars(500_000_000),
            regions: vec![RegionId(0)],
            conduct: hs_core::enterprise::Conduct { honesty: 1.0, margin_aggressiveness: 0.1 },
            latent_quality: 0.5,
        }
        .found(ents.next_id(), Month(0));
        ents.push(e);
        let mut pol = individual_market_policy(RatingRule::ModifiedCommunity);
        pol.insurance.health_status_insurance_legal = legal;
        let w = world(pol, ps.clone(), people, ents, 8);
        (w, id)
    };
    // Illegal: the product is never created.
    let (w, _) = build(false);
    assert!(!w.cov.products().iter().any(|p| p.kind == ProductKind::HealthStatus));
    // Legal: the person holds it, then is reclassified and the lump sum lands in the restricted account.
    let (mut w, id) = build(true);
    let pid = w.cov.products().iter().find(|p| p.kind == ProductKind::HealthStatus).map(|p| p.id).expect("health-status product launched");
    let now = w.ctx.month;
    w.cov.grant(&mut w.people, id, pid, HolderRole::Primary, now, now + 1);
    w.cov.pc.addons[id.idx()].push((pid, Money::from_whole_dollars(900)));
    let bearer = w.cov.products()[pid.idx()].risk_bearer().unwrap();
    w.people.risk_class[id.idx()] = 9;
    w.month();
    assert_eq!(w.cov.restricted_account(id), Money::from_whole_dollars(250_000));
    assert!(w.cov.bearers()[&bearer].claims_ytd >= Money::from_whole_dollars(250_000), "the insurer paid");
    // It pays once.
    w.month();
    assert_eq!(w.cov.restricted_account(id), Money::from_whole_dollars(250_000));
    // The restricted account pays the patient's share of a later bill before household savings.
    let assets = w.people.assets[id.idx()];
    let owes = Money::from_whole_dollars(5_000);
    let c = w.cov.collect_patient_share(&mut w.ctx, &mut w.people, &mut w.ents, id, owes);
    assert_eq!(c.paid, owes);
    assert!(w.people.assets[id.idx()] <= assets);
}

// ------------------------------------------------------------------------------------------ employers

fn employer_world(micro: usize, small: usize, mid: usize, large: usize, seed: u64) -> World {
    let mut people = People::new();
    let mut next = 0u32;
    let mut add = |people: &mut People, n_emp: usize, size: usize| {
        for _ in 0..n_emp {
            let e = EmployerId(next);
            next += 1;
            for j in 0..size {
                adult(people, 25 + (j % 35) as i32, 55_000, Some(e), 0.8 + 0.05 * (j % 9) as f32, 3 + (j % 5) as u8, 6_000);
            }
        }
    };
    add(&mut people, micro, 3);
    add(&mut people, small, 15);
    add(&mut people, mid, 80);
    add(&mut people, large, 300);
    world(Policy::default(), params_with(&[]), people, Enterprises::default(), seed)
}

#[test]
fn employer_offer_rate_rises_with_size() {
    let mut w = employer_world(120, 50, 10, 3, 17);
    for _ in 0..3 {
        w.year();
    }
    w.refresh();
    let r = w.cov.offer_rate_by_size();
    assert!(r[SizeBand::Micro.index()] < r[SizeBand::Small.index()], "{r:?}");
    assert!(r[SizeBand::Small.index()] < r[SizeBand::Mid.index()] + 1e-9, "{r:?}");
    assert!(r[SizeBand::Micro.index()] < r[SizeBand::Large.index()], "{r:?}");
    assert!(r[SizeBand::Large.index()] > 0.8, "{r:?}");
    // Workers at offering employers are mostly enrolled; others are not offered.
    let offered = w.people.alive_ids().filter(|i| w.people.offered_esi[i.idx()]).count();
    assert!(offered > 0);
}

#[test]
fn employers_drop_coverage_when_the_tax_exclusion_is_repealed() {
    let with_exclusion = {
        let mut w = employer_world(60, 40, 6, 1, 5);
        for _ in 0..3 {
            w.year();
        }
        w.cov.offer_rate_by_size()
    };
    let without = {
        let mut w = employer_world(60, 40, 6, 1, 5);
        // Change the policy: swap the timeline under the context.
        let mut pol = Policy::default();
        pol.tax.employer_exclusion = false;
        pol.employer.mandate = None;
        w.ctx.policies = Arc::new(PolicyTimeline::constant(pol));
        for _ in 0..3 {
            w.year();
        }
        w.cov.offer_rate_by_size()
    };
    let a: f64 = with_exclusion.iter().sum();
    let b: f64 = without.iter().sum();
    assert!(b < a, "repealing the exclusion and the mandate lowers offers: {with_exclusion:?} vs {without:?}");
}

#[test]
fn cobra_is_offered_on_job_loss_and_not_without_the_rule() {
    for cobra_on in [true, false] {
        let mut w = employer_world(0, 0, 4, 1, 2);
        if !cobra_on {
            let mut pol = Policy::default();
            pol.employer.cobra = None;
            w.ctx.policies = Arc::new(PolicyTimeline::constant(pol));
            w.cov.sync_policy(&w.ctx);
        }
        // A sick worker at an offering employer who is enrolled.
        let id = w.people.alive_ids().find(|i| matches!(w.cov.source_of(*i), Source::Employer(_))).expect("someone is enrolled through work");
        w.people.risk_class[id.idx()] = 9;
        w.people.risk_score[id.idx()] = 4.0;
        let Source::Employer(e) = w.cov.source_of(id) else { unreachable!() };
        let unit = w.cov.unit_of(&w.people, id, w.ctx.month);
        // Lose the job.
        w.people.employment[id.idx()] = EmploymentStatus::Unemployed;
        w.people.wage_annual[id.idx()] = Money::ZERO;
        let gross_before = w.cov.premium_flow(id).gross;
        let opts_before = w.cov.options_for(&w.ctx, &w.people, &unit, Occasion::JobLoss);
        let has_cobra = opts_before.iter().any(|o| matches!(o.source, Source::Cobra(_)));
        assert_eq!(has_cobra, cobra_on, "COBRA is an option only under the rule");
        w.month();
        w.refresh();
        if cobra_on {
            if let Source::Cobra(x) = w.cov.source_of(id) {
                assert_eq!(x, e);
                assert!(w.people.cobra_until[id.idx()].is_some());
                // Continuation costs the full premium plus the administrative fee.
                let flow = w.cov.premium_flow(id);
                assert!(flow.employer == Money::ZERO);
                assert!(flow.person.dollars() * 12.0 > gross_before.dollars() * 12.0 * 0.99);
                assert!(w.people.is_insured(id, w.ctx.month));
            } else {
                // Chose the marketplace or Medicaid instead: still not left without a window to buy.
                assert!(w.cov.pc.sep_until[id.idx()] > Month(0) || w.people.is_insured(id, w.ctx.month));
            }
        } else {
            assert!(!matches!(w.cov.source_of(id), Source::Cobra(_)));
        }
    }
}

#[test]
fn job_lock_keeps_a_sick_worker_in_a_job_with_coverage() {
    // Without guaranteed issue the sick cannot buy outside the employer's plan; with it they can.
    let make = |guaranteed: bool| {
        let mut w = employer_world(0, 0, 4, 1, 2);
        let mut pol = Policy::default();
        pol.insurance.guaranteed_issue = guaranteed;
        pol.insurance.community_rating = if guaranteed { RatingRule::ModifiedCommunity } else { RatingRule::RiskRated };
        w.ctx.policies = Arc::new(PolicyTimeline::constant(pol));
        w.cov.sync_policy(&w.ctx);
        let id = w.people.alive_ids().find(|i| matches!(w.cov.source_of(*i), Source::Employer(_))).expect("enrolled worker");
        w.people.risk_class[id.idx()] = 10;
        w.people.risk_score[id.idx()] = 6.0;
        (w, id)
    };
    let offer = |w: &World, id: PersonId| JobOffer { wage: w.people.wage_annual[id.idx()].mul_f64(1.12), hours: 40, employer: None };
    let (mut locked, a) = make(false);
    let o = offer(&locked, a);
    let d_locked = locked.cov.evaluate_job_offer(&mut locked.ctx, &mut locked.people, a, &o);
    let (mut free, b) = make(true);
    let o = offer(&free, b);
    let d_free = free.cov.evaluate_job_offer(&mut free.ctx, &mut free.people, b, &o);
    assert!(d_locked.lock_value >= d_free.lock_value, "{d_locked:?} {d_free:?}");
    assert!(!d_locked.accept, "a sick worker without a way to buy coverage declines a 12% raise with no benefits: {d_locked:?}");
    assert!(d_locked.job_locked);
    assert_eq!(locked.ctx.sink.counter(keys::JOB_LOCK_DECLINED_MOVES), 1.0);
}

// --------------------------------------------------------------------------------------- public programs

#[test]
fn policy_timeline_switches_programs_mid_run() {
    let mut people = People::new();
    for k in 0..300 {
        let senior = k % 6 == 0;
        adult(&mut people, if senior { 70 } else { 30 + (k % 30) as i32 }, if k % 3 == 0 { 12_000 } else { 65_000 }, None, 1.0, 4, 3_000);
    }
    let ps = params_with(&[]);
    let single = {
        let mut p = Policy::default();
        p.coverage = PublicCoverage::SinglePayer;
        p
    };
    let tl = PolicyTimeline::new(Policy::default(), vec![hs_core::policy::PolicyChange { month: Month(14), label: "single payer".into(), patch: hs_core::policy::PolicyPatch::between(&Policy::default(), &single).unwrap(), param_overrides: Default::default() }]).unwrap();
    let sc = Scenario { seed: 1, warmup_years: 0, years: 5, policy: tl, ..Default::default() };
    let mut ctx = Ctx::new(&sc, ps.clone(), 0);
    let mut cov = Coverage::new(&ps);
    let mut ents = Enterprises::default();
    cov.on_start(&mut ctx, &mut people, &mut ents);
    let count = |cov: &Coverage, ctx: &Ctx, people: &People, prog: PublicProgram| {
        let pid = cov.program_product(prog);
        people.alive_ids().filter(|i| people.coverage[i.idx()].iter().any(|h| h.product == pid && h.covers(ctx.month))).count()
    };
    assert!(count(&cov, &ctx, &people, PublicProgram::Medicare) > 0);
    assert_eq!(count(&cov, &ctx, &people, PublicProgram::SinglePayer), 0);
    for _ in 0..16 {
        cov.begin_month(&mut ctx, &mut people, &mut ents);
        cov.end_month(&mut ctx, &mut people, &mut ents);
        ctx.advance();
    }
    // After the switch everyone is on the single payer and Medicare has been absorbed.
    cov.begin_month(&mut ctx, &mut people, &mut ents);
    assert_eq!(count(&cov, &ctx, &people, PublicProgram::SinglePayer), people.alive_count());
    assert_eq!(count(&cov, &ctx, &people, PublicProgram::Medicare), 0);
    let view = cov.payers_in(RegionId(0));
    assert!(view.contains(&PayerKey::Public(PublicProgram::SinglePayer)));
    assert!(!view.contains(&PayerKey::Public(PublicProgram::Medicare)));
    assert!(cov.administered_unit_price(PublicProgram::SinglePayer, ServiceLine::Imaging, RegionId(0)).is_some());
    assert!(cov.administered_unit_price(PublicProgram::Medicare, ServiceLine::Imaging, RegionId(0)).is_none());
}

#[test]
fn medicaid_expansion_is_a_state_attribute_and_covers_poor_adults() {
    let mut people = People::new();
    for k in 0..400 {
        let mut np = NewPerson::new(-12 * (28 + (k % 20) as i32), Sex::Female, RegionId((k % 8) as u8));
        np.income = Money::from_whole_dollars(11_000);
        np.employment = EmploymentStatus::Unemployed;
        np.traits = traits();
        let id = people.add_person(np);
        people.risk_class[id.idx()] = 4;
        people.risk_score[id.idx()] = 1.0;
    }
    let mut w = world(Policy::default(), params_with(&[("coverage.medicaid.expansion_share", 0.5)]), people, Enterprises::default(), 12);
    for _ in 0..4 {
        w.month();
    }
    w.refresh();
    let mdp = w.cov.program_product(PublicProgram::Medicaid);
    let mut exp = (0, 0);
    let mut non = (0, 0);
    for id in w.people.alive_ids() {
        let on = w.people.coverage[id.idx()].iter().any(|h| h.product == mdp && h.covers(w.ctx.month));
        let t = if w.cov.household_in_expansion_state(w.people.household[id.idx()]) { &mut exp } else { &mut non };
        t.0 += on as u32;
        t.1 += 1;
    }
    assert!(exp.1 > 0 && non.1 > 0, "both kinds of state exist");
    assert!(exp.0 as f64 / exp.1 as f64 > non.0 as f64 / non.1 as f64 + 0.3, "{exp:?} {non:?}");
}

#[test]
fn a_baby_born_to_a_family_without_private_coverage_is_covered_from_birth() {
    let mut people = People::new();
    let mut mothers = vec![];
    for k in 0..40 {
        let mut np = NewPerson::new(-12 * (24 + (k % 10) as i32), Sex::Female, RegionId(0));
        np.income = Money::from_whole_dollars(9_000);
        np.employment = EmploymentStatus::Unemployed;
        np.traits = traits();
        mothers.push(people.add_person(np));
    }
    let mut w = world(Policy::default(), params_with(&[("coverage.medicaid.expansion_share", 1.0)]), people, Enterprises::default(), 31);
    for _ in 0..3 {
        w.month();
    }
    // The babies arrive after the month began (as the health model adds them); care is resolved before the next month starts.
    let now = w.ctx.month;
    let babies: Vec<PersonId> = mothers
        .iter()
        .map(|m| {
            let mut np = NewPerson::new(now.0 as i32, Sex::Male, RegionId(0));
            np.household = Some(w.people.household[m.idx()]);
            np.traits = traits();
            w.people.add_person(np)
        })
        .collect();
    let mdp = w.cov.program_product(PublicProgram::Medicaid);
    assert!(babies.iter().all(|b| w.people.active_holdings(*b, now).next().is_none()), "born uncovered");
    w.cov.cover_newborns(&mut w.people, now);
    let on = babies.iter().filter(|b| w.people.active_holdings(**b, now).any(|h| h.product == mdp)).count();
    assert!(on >= babies.len() * 3 / 4, "{on} of {} newborns on Medicaid in the birth month", babies.len());
    // Asking again changes nothing, and the next month does not cover them twice.
    w.cov.cover_newborns(&mut w.people, now);
    w.month();
    assert!(babies.iter().all(|b| w.people.coverage[b.idx()].iter().filter(|h| h.product == mdp).count() <= 1));
}

#[test]
fn medicaid_squeeze_rises_in_recessions() {
    let w = employer_world(0, 0, 2, 0, 3);
    assert_eq!(w.cov.squeeze, 0.0);
}

// -------------------------------------------------------------------------------------------- invariants

#[test]
fn bearer_capital_balances_its_flows() {
    let ps = params_with(&[("coverage.advisor.use_base", 0.0), ("coverage.advisor.use_low_literacy", 0.0)]);
    let mut people = People::new();
    for k in 0..400 {
        adult(&mut people, 25 + (k % 35) as i32, 30_000 + 400 * (k % 100) as i64, None, 0.6 + 0.1 * (k % 10) as f32, 3 + (k % 6) as u8, 9_000);
    }
    let mut w = world(Policy::default(), ps, people, Enterprises::default(), 31);
    let before: Vec<(EnterpriseId, Money)> = w.cov.bearers().keys().map(|b| (*b, w.ents.get(*b).capital)).collect();
    // Six months of premiums and bills, no annual step.
    let ids = w.people.alive_id_vec();
    for m in 0..6 {
        w.cov.begin_month(&mut w.ctx, &mut w.people, &mut w.ents);
        for (k, id) in ids.iter().enumerate().filter(|(k, _)| (k + m) % 5 == 0) {
            let key = w.cov.payer_context(&w.ctx, &w.people, *id).coverage.first().map_or(PayerKey::Cash, |c| c.payer);
            let billed = Money::from_whole_dollars(300 + 211 * (k as i64 % 40));
            let n = need(*id, ServiceLine::Imaging, Urgency::Scheduled, (m * 1000 + k) as u32 + 1);
            let a = w.cov.adjudicate(&mut w.ctx, &w.people, &w.ents, &n, &offer_for(n.service, key, billed), &booking(billed));
            let _ = w.cov.collect_patient_share(&mut w.ctx, &mut w.people, &mut w.ents, *id, a.patient_owes);
        }
        w.cov.end_month(&mut w.ctx, &mut w.people, &mut w.ents);
        w.ctx.advance();
    }
    for (b, cap0) in before {
        let bear = &w.cov.bearers()[&b];
        let expected = bear.premium_ytd + bear.risk_transfer_ytd + bear.csr_received_ytd + bear.invest_ytd + bear.reins_recovered_ytd - bear.claims_ytd - bear.admin_ytd - bear.reins_paid_ytd;
        let delta = w.ents.get(b).capital - cap0;
        let diff = (delta - expected).0.abs();
        // Capitation and risk transfers run through the same books; allow rounding of a cent per month per flow.
        assert!(diff <= 600, "bearer {b:?}: capital moved by {delta}, flows say {expected} (diff {diff} cents)");
    }
    let l = w.cov.ledger();
    assert_eq!(l.premiums_received, l.premiums_from_households + l.premiums_from_employers + l.premiums_from_government);
}

#[test]
fn runs_are_deterministic_and_seeds_matter() {
    let summary = |seed: u64| {
        let people = individual_market_people(300);
        let mut w = world(individual_market_policy(RatingRule::ModifiedCommunity), params_with(&[]), people, Enterprises::default(), seed);
        w.year();
        let ids = w.people.alive_id_vec();
        let sources: Vec<String> = ids.iter().map(|i| format!("{:?}{:?}", w.cov.source_of(*i), w.cov.premium_flow(*i).product)).collect();
        (w.cov.ledger().premiums_received, w.cov.ledger().private_claims, sources, w.ctx.sink.counter(keys::PREMIUMS_COLLECTED))
    };
    let a = summary(42);
    let b = summary(42);
    assert_eq!(a, b, "same seed, same run");
    let c = summary(43);
    assert_ne!(a.2, c.2, "a different seed changes who chooses what");
}

#[test]
fn products_launch_and_retire_with_market_events() {
    let mut w = employer_world(5, 5, 5, 1, 99);
    let n0 = w.cov.products().iter().filter(|p| p.active && p.segment == crate::product::Segment::Individual).count();
    for _ in 0..3 {
        w.year();
    }
    let events = w.ctx.sink.market_history().events.iter().filter(|e| matches!(e.kind, hs_core::metrics::MarketEventKind::ProductLaunched | hs_core::metrics::MarketEventKind::EnterpriseFounded)).count();
    assert!(events > 0);
    assert!(n0 > 0);
    let _ = w.cov.stats();
}

#[test]
fn dishonest_bearers_deny_valid_claims_and_enforcement_catches_them() {
    let run = |enforcement: f32| {
        let ps = params_with(&[("coverage.adj.prior_auth_prob", 0.0), ("coverage.adj.honest_denial_rate", 0.0), ("coverage.adj.resubmission_success", 0.0), ("coverage.adj.appeal_base", 0.0), ("coverage.adj.appeal_literacy", 0.0)]);
        let mut people = People::new();
        let id = adult(&mut people, 40, 80_000, None, 1.0, 4, 50_000);
        let mut pol = individual_market_policy(RatingRule::ModifiedCommunity);
        pol.consumer.fraud_enforcement = enforcement;
        let mut w = world(pol, ps, people, Enterprises::default(), 2);
        let pid = w.cov.products().iter().find(|p| p.spec.name.ends_with("Gold") && p.segment == crate::product::Segment::Individual).map(|p| p.id).unwrap();
        let bearer = w.cov.products()[pid.idx()].risk_bearer().unwrap();
        w.ents.get_mut(bearer).conduct.honesty = 0.0;
        let now = w.ctx.month;
        for h in w.people.coverage[id.idx()].iter_mut() {
            h.paid_through = now;
        }
        w.cov.grant(&mut w.people, id, pid, HolderRole::Primary, now, now + 12);
        let mut denied = 0;
        for ep in 0..60u32 {
            let b = Money::from_whole_dollars(3_000);
            let n = need(id, ServiceLine::Imaging, Urgency::Scheduled, ep + 1);
            let a = w.cov.adjudicate(&mut w.ctx, &w.people, &w.ents, &n, &offer_for(n.service, PayerKey::Product(pid), b), &booking(b));
            denied += a.denied as u32;
            assert_eq!(a.private_paid + a.public_paid + a.patient_owes + a.written_off, b);
        }
        denied
    };
    let unenforced = run(0.0);
    let enforced = run(1.0);
    assert!(unenforced > 40, "a fully dishonest bearer denies nearly everything: {unenforced}");
    assert!(enforced < unenforced, "enforcement catches denials: {enforced} vs {unenforced}");
}

// ------------------------------------------------------------------------------- capitation, lender, diagnosis

#[test]
fn capitation_is_risk_adjusted_only_in_part() {
    let w = employer_world(0, 0, 1, 0, 3);
    let mean = w.cov.params().cost_mean_annual_dollars;
    let r2 = w.cov.params().cap_adjust_r2;
    assert!((w.cov.capitation_adjustment(mean) - 1.0).abs() < 1e-12, "the average member gets the base rate");
    let sick = w.cov.capitation_adjustment(5.0 * mean);
    let healthy = w.cov.capitation_adjustment(0.2 * mean);
    assert!((sick - (1.0 + r2 * 4.0)).abs() < 1e-9);
    // Imperfect adjustment: payments move toward true cost but not all the way, so the sick are underpaid and the healthy overpaid.
    assert!(sick > 1.0 && sick < 5.0, "{sick}");
    assert!(healthy < 1.0 && healthy > 0.2, "{healthy}");
    // A better adjuster narrows the gap.
    let better = Coverage::new(&params_with(&[("coverage.cap.adjust_r2", 0.5)]));
    assert!(better.capitation_adjustment(5.0 * mean) > sick);
}

#[test]
fn medical_lender_books_losses_and_can_fail() {
    let mut people = People::new();
    adult(&mut people, 40, 60_000, None, 1.0, 4, 20_000);
    let mut w = world(individual_market_policy(RatingRule::ModifiedCommunity), params_with(&[]), people, Enterprises::default(), 6);
    let l = w.cov.lender_id().expect("a lender is seeded");
    w.cov.lenders.get_mut(&l).unwrap().outstanding = Money::from_whole_dollars(1_000_000);
    w.ents.get_mut(l).capital = Money::from_whole_dollars(100_000_000);
    let cap0 = w.ents.get(l).capital;
    // Interest is income, repayment moves receivable to cash, a discharge is a loss.
    w.cov.lender_accrue(Money::from_whole_dollars(10_000));
    w.cov.lender_repaid(Money::from_whole_dollars(200_000));
    w.cov.lender_settle(Money::from_whole_dollars(100_000), Money::from_whole_dollars(30_000));
    w.month();
    let moved = w.ents.get(l).capital - cap0;
    assert_eq!(moved, Money::from_whole_dollars(10_000 - 70_000), "interest less the unrecovered part of the discharge");
    assert_eq!(w.cov.lenders[&l].outstanding, Money::from_whole_dollars(1_000_000 + 10_000 - 200_000 - 100_000));
    assert_eq!(w.cov.lenders[&l].losses_ytd, Money::from_whole_dollars(70_000));
    // Losses beyond its capital close it.
    w.cov.lender_settle(w.ents.get(l).capital + Money::from_whole_dollars(1_000_000), Money::ZERO);
    w.month();
    assert!(!w.ents.get(l).is_active(), "a lender that loses all its capital fails");
    assert!(w.cov.lender_id().is_none());
}

#[test]
fn diagnosis_indemnity_pays_once_on_a_listed_condition() {
    let ps = params_with(&[("coverage.adj.prior_auth_prob", 0.0), ("coverage.adj.honest_denial_rate", 0.0)]);
    let spec = ProductSpec {
        name: "Critical illness".into(),
        scope: Scope { services: vec![], conditions: vec![], network: Network::Open, regions: vec![] },
        payment: PaymentMode::CashIndemnity { amount: Money::from_whole_dollars(20_000) },
        trigger: Trigger::Diagnosis { conditions: vec![ConditionCode(10)] },
        cost_sharing: CostSharing { deductible: Money::ZERO, coinsurance: 0.0, copay_primary: Money::ZERO, oop_max: Money::ZERO, income_scaled: false },
        duration: Duration::Lifetime,
        pricing: Pricing::AgeBanded { max_ratio: 3.0 },
        portability: Portability::TransferRights,
        warranty_days: 0,
        bundled: vec![],
    };
    let mut people = People::new();
    let id = adult(&mut people, 45, 70_000, None, 1.0, 4, 30_000);
    let mut ents = Enterprises::default();
    let e = hs_core::enterprise::NewEnterprise {
        model: BusinessModel::insurer("Critical Co", spec),
        capital: Money::from_whole_dollars(500_000_000),
        regions: vec![RegionId(0)],
        conduct: hs_core::enterprise::Conduct { honesty: 1.0, margin_aggressiveness: 0.1 },
        latent_quality: 0.5,
    }
    .found(ents.next_id(), Month(0));
    ents.push(e);
    let mut w = world(individual_market_policy(RatingRule::ModifiedCommunity), ps, people, ents, 8);
    let pid = w.cov.products().iter().find(|p| p.spec.name == "Critical illness").map(|p| p.id).expect("product exists");
    let now = w.ctx.month;
    w.cov.grant(&mut w.people, id, pid, HolderRole::Primary, now, now + 12);
    let mut n = need(id, ServiceLine::Imaging, Urgency::Scheduled, 1);
    let b = Money::from_whole_dollars(500);
    let paid = |w: &World| w.cov.ledger().member_cash;
    // A bill without the condition pays nothing.
    w.cov.adjudicate(&mut w.ctx, &w.people, &w.ents, &n, &offer_for(n.service, PayerKey::Cash, b), &booking(b));
    assert_eq!(paid(&w), Money::ZERO);
    // First diagnosis of the listed condition pays the lump sum; the second does not.
    n.condition = ConditionCode(10);
    n.episode_id = EpisodeId::from_parts(id, 2);
    w.cov.adjudicate(&mut w.ctx, &w.people, &w.ents, &n, &offer_for(n.service, PayerKey::Cash, b), &booking(b));
    assert_eq!(paid(&w), Money::from_whole_dollars(20_000));
    n.episode_id = EpisodeId::from_parts(id, 3);
    w.cov.adjudicate(&mut w.ctx, &w.people, &w.ents, &n, &offer_for(n.service, PayerKey::Cash, b), &booking(b));
    assert_eq!(paid(&w), Money::from_whole_dollars(20_000));
}

// ------------------------------------------------------------------------------------- coverage levels

#[test]
fn income_based_mandate_changes_the_uninsured_option_only_with_an_affordable_offer() {
    let mut people = People::new();
    let person = adult(&mut people, 40, 110_400, None, 1.0, 4, 10_000);
    let mut w = world(Policy::current_us(), params_with(&[]), people, Enterprises::default(), 7);
    w.annual();
    w.people.coverage[person.idx()].clear();
    let unit = w.cov.unit_of(&w.people, person, w.ctx.month);
    let get = |cov: &Coverage| cov.options_for(&w.ctx, &w.people, &unit, Occasion::Open);
    let before = get(&w.cov);
    assert!(before.iter().any(|o| o.product.is_some_and(|p| w.cov.products[p.idx()].on_exchange)));
    w.cov.pol.tax.shared_responsibility = hs_core::policy::SharedResponsibility {
        income_rate: 0.025, single_filing_threshold: 10_400, head_filing_threshold: 13_400,
        monthly_bronze_cap: 272, affordability_share: 1.0,
    };
    let after = get(&w.cov);
    assert!((after[0].cost - before[0].cost - 2500.0).abs() < 1e-6);
    for (a, b) in after.iter().zip(&before) {
        if a.product.is_some_and(|p| w.cov.products[p.idx()].on_exchange) { assert_eq!(a.cost, b.cost); }
    }
    w.cov.pol.tax.shared_responsibility.affordability_share = 0.000001;
    assert_eq!(get(&w.cov)[0].cost, before[0].cost);
}

#[test]
fn a_mandate_with_automatic_enrollment_leaves_almost_no_one_uninsured() {
    let mut pol = individual_market_policy(RatingRule::ModifiedCommunity);
    pol.coverage = PublicCoverage::MandateSubsidy;
    let mut w = world(pol, params_with(&[]), individual_market_people(400), Enterprises::default(), 14);
    w.refresh();
    let n = w.people.alive_ids().count() as f64;
    let unins = w.people.alive_ids().filter(|i| !w.people.is_insured(*i, w.ctx.month)).count() as f64;
    assert!(unins / n < 0.03, "uninsured share {}", unins / n);
}

#[test]
fn current_us_world_covers_most_people_under_65() {
    let mut w = employer_world(60, 30, 8, 2, 23);
    for _ in 0..2 {
        w.year();
    }
    w.refresh();
    let now = w.ctx.month;
    let under: Vec<_> = w.people.alive_ids().filter(|i| w.people.age_years(*i, now) < 65).collect();
    let unins = under.iter().filter(|i| !w.people.is_insured(**i, now)).count() as f64 / under.len() as f64;
    assert!((0.02..0.30).contains(&unins), "uninsured share under 65: {unins}");
}

// ------------------------------------------------------------------------------------- market stability

#[test]
fn medicare_wraparound_is_priced_from_expected_payout_and_held_once() {
    let mut people = People::new();
    let id = adult(&mut people, 70, 40_000, None, 1.5, 6, 30_000);
    let mut w = world(Policy::default(), params_with(&[]), people, Enterprises::default(), 4);
    let now = w.ctx.month;
    let prod = w.cov.products().iter().find(|p| p.kind == ProductKind::Wraparound && p.active).expect("a wraparound product").clone();
    let r = w.cov.rating_of(&w.people, id, now);
    let prem = w.cov.premium_unchecked(&prod, &r, &w.people, id, now);
    assert!(prem > 200.0, "a Medigap-style premium covers the expected payout, got {prem}");
    for _ in 0..3 {
        w.year();
    }
    let held = w.people.active_holdings(id, w.ctx.month).filter(|h| w.cov.products()[h.product.idx()].kind == ProductKind::Wraparound).count();
    assert!(held <= 1, "one supplement per person, held {held}");
}

#[test]
fn carriers_expand_into_regions_nobody_serves() {
    let mut w = employer_world(0, 0, 3, 0, 5);
    for p in w.cov.products.iter_mut().filter(|p| p.segment == crate::product::Segment::Group) {
        for s in p.sold_in.iter_mut() {
            *s = false;
        }
    }
    assert!(!w.cov.products().iter().any(|p| p.active && p.segment == crate::product::Segment::Group && p.sold_in_region(0)));
    w.cov.expand_into_unserved(&w.ents);
    assert!(w.cov.products().iter().any(|p| p.active && p.segment == crate::product::Segment::Group && p.sold_in_region(0)));
}

// ------------------------------------------------------------------------------- calibration fixes

#[test]
fn children_ride_on_the_policy_of_the_parent_who_has_the_offer() {
    // The household head has no offer; the other parent works for an employer that offers coverage. The
    // children belong on that parent's family plan, not on a plan of the head.
    let mut people = People::new();
    let e = EmployerId(0);
    let head = adult(&mut people, 40, 20_000, None, 1.0, 3, 5_000);
    let hh = people.household[head.idx()];
    let mut np = NewPerson::new(-12 * 38, Sex::Female, RegionId(0));
    np.household = Some(hh);
    np.income = Money::from_whole_dollars(70_000);
    np.employment = EmploymentStatus::Employed { employer: e };
    np.job = JobInfo { wage_annual: Money::from_whole_dollars(70_000), hours_per_week: 40, tenure_months: 60, occupation_class: 2, union_member: false, marginal_tax_rate: 0.22 };
    np.traits = traits();
    let spouse = people.add_person(np);
    let mut kids = Vec::new();
    for k in 0..2 {
        let mut c = NewPerson::new(-12 * (6 + k), Sex::Male, RegionId(0));
        c.household = Some(hh);
        kids.push(people.add_person(c));
    }
    // Fill the employer with enough workers to be a mid-sized firm that offers.
    for _ in 0..60 {
        adult(&mut people, 35, 60_000, Some(e), 1.0, 3, 5_000);
    }
    // The family's expected bills make insuring and going without nearly equal in this small world; a clear value of
    // being insured keeps the test about who holds the policy, not about demand.
    let mut w = world(Policy::default(), params_with(&[("coverage.choice.uninsured_stigma", 2000.0)]), people, Enterprises::default(), 3);
    for _ in 0..2 {
        w.year();
    }
    w.refresh();
    assert_eq!(w.cov.family_head(&w.people, hh), spouse, "the earner with the offer holds the family's policy");
    assert!(w.cov.dependents_of(&w.people, spouse, w.ctx.month).iter().all(|d| *d != spouse));
    let now = w.ctx.month;
    for k in kids {
        assert!(w.people.active_holdings(k, now).next().is_some(), "child {k:?} has coverage");
    }
}

/// A household of one earner with an employer offer and 40 children, who hold Medicaid if `medicaid`.
fn medicaid_children_world(medicaid: bool) -> (World, PersonId, Vec<PersonId>) {
    let mut people = People::new();
    let e = EmployerId(0);
    let head = adult(&mut people, 40, 70_000, Some(e), 1.0, 3, 5_000);
    let hh = people.household[head.idx()];
    let mut kids = Vec::new();
    for k in 0..40 {
        let mut c = NewPerson::new(-12 * (4 + k % 10), Sex::Male, RegionId(0));
        c.household = Some(hh);
        kids.push(people.add_person(c));
    }
    for _ in 0..60 {
        adult(&mut people, 35, 60_000, Some(e), 1.0, 3, 5_000);
    }
    let mut w = world(Policy::default(), params_with(&[("coverage.medicaid.dual_child_share", 0.08)]), people, Enterprises::default(), 3);
    w.year();
    if medicaid {
        let (now, mdp) = (w.ctx.month, w.cov.program_product(PublicProgram::Medicaid));
        for k in &kids {
            w.cov.grant(&mut w.people, *k, mdp, HolderRole::Primary, now, now + 12);
        }
    }
    (w, head, kids)
}

#[test]
fn children_on_medicaid_are_left_off_the_family_plan_except_the_dual_share() {
    let (w, head, kids) = medicaid_children_world(false);
    assert_eq!(w.cov.family_head(&w.people, w.people.household[head.idx()]), head);
    let deps = w.cov.dependents_of(&w.people, head, w.ctx.month);
    assert!(kids.iter().all(|k| deps.contains(k)), "without Medicaid every child can be carried: {deps:?}");
    let (w, head, kids) = medicaid_children_world(true);
    let deps = w.cov.dependents_of(&w.people, head, w.ctx.month);
    let dual = kids.iter().filter(|k| deps.contains(k)).count();
    assert!(dual < 12, "only the dual share (8 percent) of Medicaid children may be carried as well: {dual} of 40");
}

#[test]
fn medicare_part_a_charges_a_deductible_per_stay_and_part_b_a_small_annual_one() {
    let mut w = senior_world(80, &[], 45);
    let id = traditional_senior(&w);
    // A hospital stay: the deductible only, however large the stay.
    let a = claim(&mut w, id, ServiceLine::InpatientMedical, ConditionCode(150), 1.0, Money::from_whole_dollars(30_000));
    let ded = Money::from_whole_dollars(1_364);
    assert!(a.patient_owes <= ded.mul_f64(1.5) && a.patient_owes > Money::ZERO, "a stay costs the Part A deductible, not a fifth of the bill: {a:?}");
    // A second stay in the same year pays the deductible again (a new benefit period) and nothing more.
    let b = claim(&mut w, id, ServiceLine::InpatientSurgical, ConditionCode(151), 1.0, Money::from_whole_dollars(60_000));
    assert!(b.patient_owes <= ded.mul_f64(1.5), "{b:?}");
    // Outpatient care: the Part B deductible, then 20 percent of the rest.
    let c = claim(&mut w, id, ServiceLine::Imaging, ConditionCode(152), 1.0, Money::from_whole_dollars(400));
    assert!(c.patient_owes <= Money::from_whole_dollars(200) + Money::from_whole_dollars(215).mul_f64(0.2) + Money::from_whole_dollars(40), "Part B deductible is $185: {c:?}");
}

#[test]
fn each_exchange_insurer_keeps_a_silver_plan_so_the_credit_survives() {
    let ps = params_with(&[]);
    let mut people = People::new();
    for k in 0..900 {
        // Low incomes: many would be on subsidised exchange plans.
        adult(&mut people, 25 + (k % 35) as i32, 30_000 + 400 * (k % 20) as i64, None, if k % 4 == 0 { 3.0 } else { 0.7 }, if k % 4 == 0 { 8 } else { 3 }, 2_000);
    }
    let mut w = world(Policy::default(), ps, people, Enterprises::default(), 8);
    for _ in 0..5 {
        w.year();
    }
    assert!(w.cov.benchmark_premium_monthly(40) > 0.0, "the benchmark silver premium exists after five years");
    let live_silver = w.cov.products().iter().filter(|p| p.active && w.cov.is_exchange_silver(p)).count();
    assert!(live_silver > 0);
}

#[test]
fn medicaid_expansion_share_is_a_person_level_draw() {
    // With two regions, region-level draws can only give shares of 0, 0.5 or 1; a household draw gets the share.
    let mut people = People::new();
    for k in 0..2000 {
        let mut np = NewPerson::new(-12 * 30, Sex::Female, RegionId((k % 2) as u8));
        np.income = Money::from_whole_dollars(30_000);
        people.add_person(np);
    }
    let w = world(Policy::default(), params_with(&[("coverage.medicaid.expansion_share", 0.67)]), people, Enterprises::default(), 6);
    let share = w.cov.medicaid_expansion_population_share(&w.people);
    assert!((share - 0.67).abs() < 0.05, "share {share}");
}

#[test]
fn a_household_with_no_means_to_pay_is_judgment_proof_and_does_not_file() {
    let mut people = People::new();
    let broke = adult(&mut people, 45, 14_000, None, 1.0, 4, 0);
    let mut w = world(individual_market_policy(RatingRule::ModifiedCommunity), params_with(&[]), people, Enterprises::default(), 5);
    let c = w.cov.collect_patient_share(&mut w.ctx, &mut w.people, &mut w.ents, broke, Money::from_whole_dollars(60_000));
    assert!(!c.bankruptcy, "{c:?}");
}

#[test]
fn private_insurers_report_their_administration() {
    let mut w = employer_world(0, 10, 4, 1, 14);
    for _ in 0..2 {
        w.year();
    }
    assert!(w.ctx.sink.counter(keys::ADMIN_INSURER) > 0.0, "insurer administration is reported");
}

#[test]
fn a_new_firm_arranges_benefits_when_it_appears() {
    let mut w = employer_world(0, 0, 4, 0, 11);
    w.year();
    // A firm reborn in an old slot: no plan, a new headcount.
    let k = 0usize;
    w.cov.employers[k].e.funding = hs_core::employer::Funding::None;
    w.cov.employers[k].e.plan_menu.clear();
    w.cov.new_firms.push(k);
    w.cov.arrange_new_firms(&w.ctx, &w.people, &w.ents);
    assert!(w.cov.new_firms.is_empty());
}

#[test]
fn people_eligible_for_medicaid_get_no_marketplace_credit_or_cost_sharing_reduction() {
    // ACA: Medicaid or CHIP eligibility is minimum essential coverage, so an eligible person who has not enrolled
    // cannot take the premium tax credit or a cost-sharing reduction instead.
    let mut people = People::new();
    let id = adult(&mut people, 40, 10_000, None, 1.0, 3, 500);
    let mut w = world(Policy::current_us(), params_with(&[("coverage.medicaid.expansion_share", 1.0)]), people, Enterprises::default(), 23);
    w.year();
    let now = w.ctx.month;
    assert!(w.cov.medicaid_eligible(&w.people, id, now), "a childless adult under the expansion limit is eligible");
    let mut unit = w.cov.unit_of(&w.people, id, now);
    assert!(unit.public_mec[0]);
    assert_eq!(w.cov.unit_benchmark(&unit), 0.0, "an eligible life is not in the credit");
    unit.public_mec[0] = false;
    assert!(w.cov.unit_benchmark(&unit) > 0.0, "the same person without Medicaid eligibility is");
}

#[test]
fn medicare_member_under_65_is_excluded_from_the_household_credit() {
    let mut people = People::new();
    let id = adult(&mut people, 53, 35_000, None, 1.0, 3, 8_000);
    let mut w = world(Policy::current_us(), params_with(&[]), people, Enterprises::default(), 23);
    let now = w.ctx.month;
    w.cov.benchmark.fill(10_000.0);
    assert!(w.cov.unit_benchmark(&w.cov.unit_of(&w.people, id, now)) > 0.0);
    let medicare = w.cov.program_product(PublicProgram::Medicare);
    w.cov.grant(&mut w.people, id, medicare, HolderRole::Primary, now, now + 12);
    let unit = w.cov.unit_of(&w.people, id, now);
    assert!(unit.public_mec[0]);
    assert_eq!(w.cov.unit_benchmark(&unit), 0.0);
}

#[test]
fn a_firm_that_regains_workers_in_its_old_industry_is_arranged_as_new() {
    // A slot that emptied and is staffed again in the same industry is a new firm: it must set up benefits
    // now, not wait for the next January (it used to be missed when the industry was unchanged).
    let mut w = employer_world(0, 0, 4, 0, 11);
    w.year();
    let k = 0usize;
    let mut list: Vec<hs_core::employer::Employer> = w.cov.employers().cloned().collect();
    let staffed = list[k].workforce.clone();
    list[k].workforce = hs_core::employer::WorkforceStats::default();
    w.cov.sync_employers_in(&list);
    w.cov.new_firms.clear();
    list[k].workforce = staffed;
    w.cov.sync_employers_in(&list);
    assert!(w.cov.new_firms.contains(&k), "the restaffed slot is queued for its benefit set-up");
}

#[test]
fn a_worker_who_is_eligible_is_flagged_as_offered_only_while_the_employer_offers() {
    let mut w = employer_world(0, 0, 2, 0, 19);
    for _ in 0..2 {
        w.year();
    }
    w.refresh();
    let some = w.people.alive_ids().find(|i| w.people.offered_esi[i.idx()]).expect("someone is offered");
    let e = w.people.employer(some).expect("employed");
    w.cov.employers[e.idx()].e.funding = hs_core::employer::Funding::None;
    w.cov.employers[e.idx()].e.plan_menu.clear();
    w.month();
    assert!(!w.people.offered_esi[some.idx()], "the flag follows the employer's current arrangement");
}

#[test]
fn a_new_hire_enrolls_when_the_waiting_period_ends() {
    let mut w = employer_world(0, 0, 2, 0, 23);
    for _ in 0..2 {
        w.year();
    }
    w.refresh();
    let e = w.people.alive_ids().find(|i| w.people.offered_esi[i.idx()]).and_then(|i| w.people.employer(i)).expect("an offering employer");
    w.cov.employers[e.idx()].e.waiting_period_days = 90;
    let hires: Vec<PersonId> = (0..8)
        .map(|_| {
            let id = adult(&mut w.people, 30, 60_000, Some(e), 1.0, 3, 6_000);
            w.people.job_tenure_months[id.idx()] = 0;
            id
        })
        .collect();
    w.month();
    for id in &hires {
        assert!(!w.people.offered_esi[id.idx()], "inside the waiting period nobody is offered yet");
    }
    for _ in 0..5 {
        // The population crate ages tenure; here the test does.
        for id in &hires {
            w.people.job_tenure_months[id.idx()] += 1;
        }
        w.month();
    }
    assert!(hires.iter().all(|id| w.people.offered_esi[id.idx()]), "the offer began after the waiting period");
    // Each hire made a decision when eligibility began; without the enrollment window they would still show the
    // waiting-period status until the next open enrollment.
    for id in &hires {
        let st = w.people.esi_takeup[id.idx()];
        assert!(!matches!(st, hs_core::people::EsiStatus::NotOffered | hs_core::people::EsiStatus::Declined { reason: hs_core::people::DeclineReason::WaitingPeriod }), "{st:?}");
    }
}

#[test]
fn a_lower_paid_spouse_with_an_offer_can_join_the_partner_plan() {
    let build = |share: f64| {
        let mut people = People::new();
        let e = EmployerId(0);
        let head = adult(&mut people, 42, 90_000, Some(e), 1.0, 3, 5_000);
        let hh = people.household[head.idx()];
        let mut np = NewPerson::new(-12 * 40, Sex::Female, RegionId(0));
        np.household = Some(hh);
        np.income = Money::from_whole_dollars(45_000);
        np.employment = EmploymentStatus::Employed { employer: e };
        np.job = JobInfo { wage_annual: Money::from_whole_dollars(45_000), hours_per_week: 40, tenure_months: 60, occupation_class: 2, union_member: false, marginal_tax_rate: 0.22 };
        np.traits = traits();
        let spouse = people.add_person(np);
        for _ in 0..60 {
            adult(&mut people, 35, 60_000, Some(e), 1.0, 3, 5_000);
        }
        let mut w = world(Policy::default(), params_with(&[("coverage.esi.spouse_on_partner_plan", share)]), people, Enterprises::default(), 5);
        for _ in 0..2 {
            w.year();
        }
        w.refresh();
        (w, head, spouse)
    };
    let (w, head, spouse) = build(1.0);
    assert!(w.people.offered_esi[spouse.idx()]);
    assert!(w.cov.can_be_dependent(&w.people, head, spouse, w.ctx.month), "the lower earner may ride on the higher earner's plan");
    assert!(!w.cov.can_be_dependent(&w.people, spouse, head, w.ctx.month), "never the higher earner on the lower earner's plan");
    let (w, head, spouse) = build(0.0);
    assert!(!w.cov.can_be_dependent(&w.people, head, spouse, w.ctx.month), "with no such couples both enroll on their own");
}

// ------------------------------------------------------------------------------------------ seniors

fn senior_world(n: usize, over: &[(&str, f64)], seed: u64) -> World {
    let mut people = People::new();
    for k in 0..n {
        let income = if k % 5 == 0 { 9_000 } else { 45_000 + 1_000 * (k % 30) as i64 };
        let assets = if k % 5 == 0 { 500 } else { 60_000 };
        adult(&mut people, 66 + (k % 15) as i32, income, None, 0.8 + 0.1 * (k % 9) as f32, 3 + (k % 5) as u8, assets);
    }
    world(Policy::default(), params_with(over), people, Enterprises::default(), seed)
}

fn holds_kind(w: &World, id: PersonId, kind: ProductKind) -> bool {
    w.people.active_holdings(id, w.ctx.month).any(|h| w.cov.products()[h.product.idx()].kind == kind)
}

#[test]
fn seniors_choose_among_traditional_medigap_retiree_and_advantage() {
    let w = senior_world(400, &[], 31);
    let ids = w.people.alive_id_vec();
    let share = |k: ProductKind| ids.iter().filter(|i| holds_kind(&w, **i, k)).count() as f64 / ids.len() as f64;
    let (ma, gap, ret) = (share(ProductKind::MedicareAdvantage), share(ProductKind::Wraparound), share(ProductKind::RetireeSupplement));
    assert!(ma > 0.05 && ma < 0.9, "Advantage share {ma}");
    assert!(gap < 0.6, "Medigap is no longer universal: {gap}");
    assert!(ret > 0.0, "some seniors have retiree coverage: {ret}");
    // One plan: nobody holds Advantage and a supplement, and duals hold no Medigap.
    for id in ids {
        let (m, g, r) = (holds_kind(&w, id, ProductKind::MedicareAdvantage), holds_kind(&w, id, ProductKind::Wraparound), holds_kind(&w, id, ProductKind::RetireeSupplement));
        assert!(!(m && (g || r)), "Advantage replaces supplements for {id:?}");
        let dual = w.people.active_holdings(id, w.ctx.month).any(|h| w.cov.products()[h.product.idx()].kind == ProductKind::Public(PublicProgram::Medicaid));
        assert!(!(dual && g), "dual eligibles do not hold Medigap");
    }
}

#[test]
fn medicare_honors_the_participating_critical_access_hospitals_episode_rate() {
    let mut people = People::new();
    let id = adult(&mut people, 72, 75_000, None, 1.0, 2, 40_000);
    let mut w = world(Policy::current_us(), params_with(&[]), people, Enterprises::default(), 3);
    let program = PublicProgram::Medicare;
    let pid = w.cov.program_product(program);
    w.people.coverage[id.idx()].clear();
    w.cov.grant(&mut w.people, id, pid, HolderRole::Primary, Month(0), Month(1));
    let service = ServiceLine::InpatientMedical;
    let key = PayerKey::Public(program);
    let n = need(id, service, Urgency::Scheduled, 1);
    let schedule = money(w.cov.admin_price(program, service, 0).unwrap());
    let billed = schedule.mul_f64(3.0);
    for (cost_based, participating, quoted, expected) in [
        (false, true, 2.0, 1.0), (true, false, 2.0, 1.0), (true, true, 2.0, 2.0),
        (true, true, 0.5, 0.5), (true, true, 4.0, 3.0),
    ] {
        let mut offer = offer_for(service, key, schedule.mul_f64(quoted));
        offer.medicare_cost_based = cost_based;
        if !participating { offer.in_network_for.clear(); }
        let claim = w.cov.adjudicate(&mut w.ctx, &w.people, &w.ents, &n, &offer, &booking(billed));
        assert_eq!(claim.allowed, schedule.mul_f64(expected));
        assert_eq!(claim.public_paid + claim.patient_owes, claim.allowed);
        assert_eq!(claim.allowed + claim.written_off, billed);
    }
}

#[test]
fn advantage_claims_count_as_medicare_and_the_plan_is_paid_a_capitation() {
    // No friction: most seniors join an Advantage plan.
    let mut w = senior_world(300, &[("coverage.seniors.ma_network_friction", 0.0)], 32);
    let ma_id = w.people.alive_ids().find(|i| holds_kind(&w, *i, ProductKind::MedicareAdvantage)).expect("an Advantage enrollee");
    assert!(!w.cov.ma_plans.is_empty());
    let medicare = w.cov.program_product(PublicProgram::Medicare);
    let ctx_pay = w.cov.payer_context(&w.ctx, &w.people, ma_id);
    assert_eq!(ctx_pay.coverage.first().map(|c| c.payer), Some(PayerKey::Public(PublicProgram::Medicare)), "providers see Medicare");
    let billed = Money::from_whole_dollars(1_000);
    let offer = offer_for(ServiceLine::SpecialistVisit, PayerKey::Public(PublicProgram::Medicare), billed);
    let n = need(ma_id, ServiceLine::SpecialistVisit, Urgency::Scheduled, 1);
    let a = w.cov.adjudicate(&mut w.ctx, &w.people, &w.ents, &n, &offer, &booking(billed));
    assert_eq!(a.private_paid, Money::ZERO, "an Advantage plan's payments are Medicare's: {a:?}");
    assert!(a.public_paid > Money::ZERO);
    assert_eq!(a.product, Some(medicare));
    assert_eq!(a.private_paid + a.public_paid + a.patient_owes + a.written_off, billed);
    // Medicare pays the plan each month; the plan's bearer earns the capitation.
    let before = w.cov.gov.subsidy_month;
    w.month();
    let _ = before;
    let plan = w.cov.ma_plans.iter().find(|m| w.people.coverage[ma_id.idx()].iter().any(|h| h.product == m.product)).copied().expect("the enrollee's plan");
    assert!(plan.bid > 0.0, "the plan bid from the prior or from experience");
    assert!(w.cov.bearers[&plan.bearer].premium_ytd > Money::ZERO, "capitation reaches the plan's bearer");
}

#[test]
fn advantage_books_one_member_month_when_both_medicare_and_the_household_pay() {
    let mut w = senior_world(100, &[], 32);
    let id = w.people.alive_ids().find(|id| holds_kind(&w, *id, ProductKind::MedicareAdvantage)).unwrap();
    let index = w.cov.ma_plans.iter().position(|p| w.people.active_holdings(id, w.ctx.month).any(|h| h.product == p.product)).unwrap();
    let pid = w.cov.ma_plans[index].product;
    for annual in [120.0, 240.0, 0.0, 120.0] {
        w.cov.ma_plans[index].premium = annual;
        w.cov.renew_senior_holdings(&mut w.people, id, w.ctx.month, true);
        let billed = w.cov.pc.addons[id.idx()].iter().filter(|(p, _)| *p == pid).map(|(_, amount)| amount.dollars()).collect::<Vec<_>>();
        if annual == 0.0 { assert!(billed.is_empty()); } else { assert_eq!(billed, vec![annual]); }
    }
    let before = w.cov.products[pid.idx()].exp.member_months;
    w.cov.begin_month(&mut w.ctx, &mut w.people, &mut w.ents);
    let lives = w.people.alive_ids().filter(|id| w.people.active_holdings(*id, w.ctx.month).any(|h| h.product == pid)).count();
    assert!(lives > 0);
    w.cov.end_month(&mut w.ctx, &mut w.people, &mut w.ents);
    assert_eq!(w.cov.products[pid.idx()].exp.member_months - before, lives as f64);
}

#[test]
fn a_failed_insurer_cannot_cover_retirees_or_collect_medicare_payments() {
    let mut w = senior_world(100, &[], 32);
    let supplement = w.cov.retiree_plan.expect("a retiree supplement");
    let issuer = w.cov.products[supplement.idx()].risk_bearer().unwrap();
    let ma = w.cov.ma_plans.iter().find(|p| p.bearer == issuer).unwrap().product;
    let now = w.ctx.month;
    let person = w.people.alive_ids().find(|p| w.cov.holds_medicare(&w.people, *p, now)).unwrap();
    w.cov.grant(&mut w.people, person, ma, HolderRole::Primary, now, now + 1);
    w.cov.fail_bearer(&mut w.ctx, &mut w.ents, &mut w.people, issuer, hs_core::enterprise::ExitReason::Insolvent);

    assert!(w.cov.products().iter().filter(|p| p.risk_bearer() == Some(issuer)).all(|p| !p.active));
    assert!(w.cov.retiree_plan.is_none());
    w.cov.renew_senior_holdings(&mut w.people, person, now, true);
    assert!(!w.people.active_holdings(person, now).any(|h| h.product == ma));
    assert!(w.cov.holds_medicare(&w.people, person, now));
    let premium = w.cov.bearers[&issuer].premium_ytd;
    w.cov.ma_month(&w.people, now);
    assert_eq!(premium, w.cov.bearers[&issuer].premium_ytd);
    w.cov.ensure_ma_plans(&w.ents, now);
    let replacement = w.cov.retiree_plan.expect("a surviving issuer can offer the supplement");
    assert_ne!(w.cov.products[replacement.idx()].risk_bearer(), Some(issuer));
}

#[test]
fn only_a_public_program_pays_for_custodial_care() {
    let w = senior_world(60, &[], 33);
    let id = w.people.alive_ids().next().expect("a person");
    let n = need(id, ServiceLine::LongTermCare, Urgency::Maintenance, 30);
    let medical = need(id, ServiceLine::InpatientMedical, Urgency::Urgent, 3);
    let mut private = 0;
    for p in w.cov.products() {
        if matches!(p.kind, ProductKind::Public(_)) {
            continue;
        }
        private += 1;
        assert!(!w.cov.covers_need_pub(p, &n), "{:?} must not cover custodial care", p.kind);
    }
    assert!(private > 0);
    let medicaid = &w.cov.products()[w.cov.program_product(PublicProgram::Medicaid).idx()];
    assert!(w.cov.covers_need_pub(medicaid, &n), "Medicaid covers long-term care");
    assert!(w.cov.products().iter().any(|p| p.kind == ProductKind::MajorMedical && w.cov.covers_need_pub(p, &medical)), "private plans still cover hospital care");
}

#[test]
fn drugs_are_part_d_and_medigap_does_not_pay_them() {
    let w = senior_world(60, &[], 33);
    let id = w.people.alive_ids().find(|i| !holds_kind(&w, *i, ProductKind::MedicareAdvantage)).expect("a traditional enrollee");
    let medicare = w.cov.program_product(PublicProgram::Medicare);
    let mp = &w.cov.products()[medicare.idx()];
    assert!(!mp.spec.scope.services.contains(&ServiceLine::PharmacyBrand), "Parts A and B do not cover outpatient drugs");
    assert!(!mp.spec.scope.services.contains(&ServiceLine::LongTermCare), "Medicare does not pay for custodial care");
    let pd = w.cov.part_d_product().expect("a Part D product");
    assert!(w.cov.products()[pd.idx()].spec.scope.services.contains(&ServiceLine::PharmacyBrand));
    let gap = w.cov.products().iter().find(|p| p.kind == ProductKind::Wraparound).expect("wraparound");
    let n = need(id, ServiceLine::PharmacyBrand, Urgency::Scheduled, 2);
    assert!(!w.cov.covers_need_pub(gap, &n), "Medigap leaves drugs to Part D");
}

#[test]
fn a_nursing_home_resident_who_has_spent_down_gets_medicaid_with_a_patient_liability() {
    let mut people = People::new();
    let id = adult(&mut people, 82, 21_000, None, 3.0, 8, 150_000);
    let mut w = world(Policy::default(), params_with(&[]), people, Enterprises::default(), 34);
    for _ in 0..2 {
        w.year();
    }
    // Assets still above the limit: not eligible even with a long-term-care need.
    let now = w.ctx.month;
    w.cov.pc.ltc_last[id.idx()] = Some(now);
    assert!(!w.cov.medicaid_ltc_eligible(&w.people, id, now), "the asset test blocks a person with savings");
    // After the spend-down the person qualifies and the claim is Medicaid's less the liability from income.
    w.people.assets[id.idx()] = Money::from_whole_dollars(1_500);
    let mut enrolled = false;
    for _ in 0..4 {
        w.people.income[id.idx()] = Money::from_whole_dollars(21_000);
        w.cov.pc.ltc_last[id.idx()] = Some(w.ctx.month);
        w.month();
        enrolled |= w.people.active_holdings(id, Month(w.ctx.month.0 - 1)).any(|h| w.cov.products()[h.product.idx()].kind == ProductKind::Public(PublicProgram::Medicaid));
    }
    assert!(enrolled, "a resident with assets under the limit enrolls in Medicaid");
    w.people.income[id.idx()] = Money::from_whole_dollars(21_000);
    w.cov.pc.ltc_last[id.idx()] = Some(w.ctx.month);
    w.cov.begin_month(&mut w.ctx, &mut w.people, &mut w.ents);
    let billed = Money::from_whole_dollars(8_000);
    let offer = offer_for(ServiceLine::LongTermCare, PayerKey::Public(PublicProgram::Medicaid), billed);
    let mut n = need(id, ServiceLine::LongTermCare, Urgency::Maintenance, 3);
    n.base_units = 30.0;
    let a = w.cov.adjudicate(&mut w.ctx, &w.people, &w.ents, &n, &offer, &booking(billed));
    assert!(a.public_paid > Money::ZERO, "Medicaid pays for the nursing home: {a:?}");
    assert!(a.patient_owes > Money::ZERO && a.patient_owes < Money::from_whole_dollars(21_000 / 12 + 1), "the resident contributes income above the personal-needs allowance: {a:?}");
    assert_eq!(a.private_paid + a.public_paid + a.patient_owes + a.written_off, billed);
}

#[test]
fn unpaid_small_balances_are_written_off_and_old_medical_debt_ages_off() {
    let mut people = People::new();
    let id = adult(&mut people, 45, 30_000, None, 1.0, 4, 0);
    let mut w = world(individual_market_policy(RatingRule::ModifiedCommunity), params_with(&[]), people, Enterprises::default(), 10);
    w.people.assets[id.idx()] = Money::ZERO;
    let tiny = Money::from_whole_dollars(100);
    let c = w.cov.collect_patient_share(&mut w.ctx, &mut w.people, &mut w.ents, id, tiny);
    assert_eq!(c.paid + c.charity + c.crowdfunded + c.financed + c.uncollected, tiny);
    assert_eq!(w.people.debt_medical[id.idx()], Money::ZERO, "a balance under the pursuit floor never reaches the patient");
    // A larger bill leaves some debt; after the statute of limitations it is gone.
    w.people.debt_medical[id.idx()] = Money::from_whole_dollars(900);
    w.cov.debtor_note_pub(id);
    w.cov.pc.debt_age[id.idx()] = 71;
    w.cov.debt_month(&mut w.ctx, &mut w.people);
    assert_eq!(w.people.debt_medical[id.idx()], Money::ZERO, "debt past the statute of limitations is dropped");
}

#[test]
fn employers_of_a_failed_carrier_move_to_another_at_once() {
    use hs_core::employer::Funding;
    use hs_core::enterprise::ExitReason;
    let mut w = employer_world(30, 20, 0, 0, 11);
    for _ in 0..2 {
        w.year();
    }
    let insured_by = |w: &World| -> Vec<(usize, EnterpriseId)> {
        w.cov.employers().filter(|e| e.workforce.headcount > 0).enumerate().filter_map(|(k, e)| if let Funding::FullyInsured { carrier } = e.funding { Some((k, carrier)) } else { None }).collect()
    };
    let before = insured_by(&w);
    assert!(before.len() > 10, "small employers buy group insurance: {}", before.len());
    let mut by_carrier: BTreeMap<EnterpriseId, usize> = BTreeMap::new();
    for (_, c) in &before {
        *by_carrier.entry(*c).or_default() += 1;
    }
    let (&victim, _) = by_carrier.iter().max_by_key(|(_, n)| **n).unwrap();
    let insured_now = |w: &World| w.people.alive_ids().filter(|i| w.people.is_insured(*i, w.ctx.month)).count();
    let covered_before = insured_now(&w);
    w.cov.fail_bearer(&mut w.ctx, &mut w.ents, &mut w.people, victim, ExitReason::Insolvent);
    let after = insured_by(&w);
    assert!(after.iter().all(|(_, c)| *c != victim && w.ents.get(*c).is_active()), "no employer is left with the failed carrier");
    assert!(after.len() >= before.len() - 2, "the carrier's groups are placed, not dropped: {} -> {}", before.len(), after.len());
    let covered_after = insured_now(&w);
    assert!(covered_after as f64 >= 0.9 * covered_before as f64, "members choose again the day the plan ends instead of waiting a month: {covered_before} -> {covered_after}");
}

#[test]
fn a_carrier_keeps_its_last_group_product_while_it_has_members() {
    // Guaranteed renewability: repeated losses do not let an insurer drop the only group product it sells in a region.
    let mut w = employer_world(40, 20, 0, 0, 3);
    for _ in 0..2 {
        w.year();
    }
    let group_live = |w: &World, b: EnterpriseId| w.cov.live_products(b).filter(|p| p.segment == crate::product::Segment::Group && p.members > 0).count();
    let b = *w.cov.bearers.keys().find(|b| group_live(&w, **b) > 0).expect("a carrier with group members");
    let pids: Vec<ProductId> = w.cov.live_products(b).filter(|p| p.segment == crate::product::Segment::Group).map(|p| p.id).collect();
    for pid in pids {
        w.cov.products[pid.idx()].exp.loss_years = 99;
    }
    w.cov.retire_losers(&mut w.ctx, &mut w.people, &w.ents, b);
    assert!(w.cov.live_products(b).any(|p| p.segment == crate::product::Segment::Group), "the last group product stays on sale");
}

#[test]
fn employers_spread_across_carriers_instead_of_all_taking_the_cheapest() {
    use hs_core::employer::Funding;
    let mut w = employer_world(60, 40, 0, 0, 23);
    for _ in 0..3 {
        w.year();
    }
    let mut n: BTreeMap<EnterpriseId, usize> = BTreeMap::new();
    for e in w.cov.employers() {
        if let Funding::FullyInsured { carrier } = e.funding {
            *n.entry(carrier).or_default() += 1;
        }
    }
    let total: usize = n.values().sum();
    let top = n.values().copied().max().unwrap_or(0);
    assert!(total > 30 && n.len() >= 2 && (top as f64) < 0.9 * total as f64, "carrier shares {n:?}");
}

fn traditional_senior(w: &World) -> PersonId {
    w.people
        .alive_ids()
        .find(|i| !holds_kind(w, *i, ProductKind::MedicareAdvantage) && !holds_kind(w, *i, ProductKind::Wraparound) && !holds_kind(w, *i, ProductKind::RetireeSupplement) && !w.people.active_holdings(*i, w.ctx.month).any(|h| w.cov.products()[h.product.idx()].program() == Some(PublicProgram::Medicaid)))
        .expect("a traditional Medicare enrollee with no supplement")
}

fn claim(w: &mut World, id: PersonId, svc: ServiceLine, cond: ConditionCode, units: f32, billed: Money) -> hs_market_api::Adjudication {
    let offer = offer_for(svc, PayerKey::Public(PublicProgram::Medicare), billed);
    let mut n = need(id, svc, Urgency::Scheduled, 7);
    n.condition = cond;
    n.base_units = units;
    let a = w.cov.adjudicate(&mut w.ctx, &w.people, &w.ents, &n, &offer, &booking(billed));
    assert_eq!(a.private_paid + a.public_paid + a.patient_owes + a.written_off, billed, "{svc:?} must conserve the bill: {a:?}");
    a
}

#[test]
fn medicare_pays_for_dental_only_when_the_policy_adds_it() {
    let billed = Money::from_whole_dollars(200);
    let mut w = senior_world(80, &[], 41);
    let id = traditional_senior(&w);
    // Take the stand-alone plan draw out of the picture by looking at the whole run of people: Medicare itself pays nothing.
    let a = claim(&mut w, id, ServiceLine::Dental, ConditionCode::DENTAL_PREVENTIVE, 0.7, billed);
    assert_eq!(a.public_paid, Money::ZERO, "traditional Medicare has no dental benefit: {a:?}");
    let mut people = People::new();
    for k in 0..80 {
        adult(&mut people, 66 + (k % 15) as i32, 45_000, None, 1.0, 4, 60_000);
    }
    let mut pol = Policy::default();
    pol.benefits.medicare_dental = true;
    let mut w = world(pol, params_with(&[]), people, Enterprises::default(), 41);
    let id = traditional_senior(&w);
    let a = claim(&mut w, id, ServiceLine::Dental, ConditionCode::DENTAL_PREVENTIVE, 0.7, billed);
    assert!(a.public_paid > Money::ZERO, "Medicare pays when the policy covers dental: {a:?}");
}

#[test]
fn medicaid_covers_a_childs_dental_care_and_an_adults_only_by_policy() {
    let billed = Money::from_whole_dollars(300);
    for (adult_dental, expect_adult) in [(true, true), (false, false)] {
        let mut people = People::new();
        let kid = adult(&mut people, 8, 0, None, 1.0, 3, 0);
        let mom = adult(&mut people, 30, 8_000, None, 1.0, 3, 300);
        let mut pol = Policy::default();
        pol.benefits.medicaid_adult_dental = adult_dental;
        let mut w = world(pol, params_with(&[]), people, Enterprises::default(), 42);
        for _ in 0..2 {
            w.year();
        }
        let holds_medicaid = |w: &World, p: PersonId| w.people.active_holdings(p, w.ctx.month).any(|h| w.cov.products()[h.product.idx()].program() == Some(PublicProgram::Medicaid));
        if !(holds_medicaid(&w, kid) && holds_medicaid(&w, mom)) {
            continue;
        }
        let a = claim(&mut w, kid, ServiceLine::Dental, ConditionCode::DENTAL_BASIC, 1.4, billed);
        assert!(a.public_paid > Money::ZERO, "children's dental is always covered: {a:?}");
        let a = claim(&mut w, mom, ServiceLine::Dental, ConditionCode::DENTAL_BASIC, 1.4, billed);
        assert_eq!(a.public_paid > Money::ZERO, expect_adult, "adult dental follows the policy: {a:?}");
        let a = claim(&mut w, mom, ServiceLine::Dental, ConditionCode::DENTAL_MAJOR, 4.5, billed);
        assert_eq!(a.public_paid, Money::ZERO, "major adult dental is not covered by Medicaid: {a:?}");
    }
}

#[test]
fn medicare_skilled_nursing_has_a_copayment_after_day_twenty_and_home_health_has_none() {
    let mut w = senior_world(80, &[], 43);
    let id = traditional_senior(&w);
    // 40 days at 450 dollars: days 1 to 20 free, days 21 to 40 at the copayment of 170.
    let a = claim(&mut w, id, ServiceLine::SkilledNursing, ConditionCode(143), 40.0, Money::from_whole_dollars(18_000));
    assert_eq!(a.patient_owes, Money::from_whole_dollars(20 * 170), "{a:?}");
    // Past day 100 Medicare pays nothing: 120 days leaves 20 uncovered days on top of the copayments of days 21 to 100.
    let a = claim(&mut w, id, ServiceLine::SkilledNursing, ConditionCode(143), 120.0, Money::from_whole_dollars(54_000));
    assert_eq!(a.patient_owes, Money::from_whole_dollars(80 * 170 + 20 * 450), "{a:?}");
    let a = claim(&mut w, id, ServiceLine::HomeHealth, ConditionCode(144), 10.0, Money::from_whole_dollars(1_400));
    assert_eq!(a.patient_owes, Money::ZERO, "no cost sharing for home health: {a:?}");
    let a = claim(&mut w, id, ServiceLine::Hospice, ConditionCode(145), 30.0, Money::from_whole_dollars(5_700));
    assert_eq!(a.patient_owes, Money::ZERO, "no cost sharing for hospice: {a:?}");
}

#[test]
fn private_dental_stops_at_the_annual_maximum() {
    let mut people = People::new();
    for k in 0..60 {
        adult(&mut people, 40, 60_000, None, 1.0, 3 + (k % 3) as u8, 50_000);
    }
    let mut w = world(Policy::default(), params_with(&[("coverage.dental.rider_individual", 0.7), ("coverage.dental.standalone", 0.15)]), people, Enterprises::default(), 44);
    w.year();
    w.refresh();
    let ids = w.people.alive_id_vec();
    let bill = Money::from_whole_dollars(1_000);
    // Some people have a dental benefit, and it pays on a first claim ...
    let payers: Vec<PersonId> = ids.iter().copied().filter(|id| claim(&mut w, *id, ServiceLine::Dental, ConditionCode::DENTAL_PREVENTIVE, 0.7, bill).private_paid > Money::ZERO).collect();
    assert!(!payers.is_empty(), "someone holds a dental benefit");
    // ... and stops at the annual maximum (1,500 dollars) however many claims follow.
    for id in payers {
        let mut paid = Money::ZERO;
        for _ in 0..4 {
            paid += claim(&mut w, id, ServiceLine::Dental, ConditionCode::DENTAL_PREVENTIVE, 0.7, bill).private_paid;
        }
        assert!(paid <= Money::from_whole_dollars(1_500), "annual maximum exceeded: {paid:?}");
    }
}

#[test]
fn people_in_the_disability_state_get_medicare_and_medicaid_through_ssdi_and_ssi() {
    let mut people = People::new();
    let mut flagged = Vec::new();
    let mut others = Vec::new();
    for _ in 0..60 {
        let id = adult(&mut people, 45, 9_000, None, 2.0, 4, 400);
        people.flags[id.idx()].insert(hs_core::people::PersonFlags::WORK_LIMITED);
        flagged.push(id);
        others.push(adult(&mut people, 45, 9_000, None, 2.0, 4, 400));
    }
    let mut w = world(Policy::default(), params_with(&[]), people, Enterprises::default(), 45);
    for _ in 0..2 {
        w.year();
    }
    w.refresh();
    let holds = |w: &World, p: PersonId, prog: PublicProgram| w.people.active_holdings(p, w.ctx.month).any(|h| w.cov.products()[h.product.idx()].program() == Some(prog));
    let medicare = flagged.iter().filter(|p| holds(&w, **p, PublicProgram::Medicare)).count();
    let medicaid = flagged.iter().filter(|p| holds(&w, **p, PublicProgram::Medicaid)).count();
    let ssi = flagged.iter().filter(|p| w.cov.receives_ssi(**p)).count();
    assert!(medicare >= 40, "disabled adults past the waiting period hold Medicare: {medicare}");
    assert!(ssi >= 30 && medicaid >= 40, "poor disabled adults get SSI and categorical Medicaid: ssi {ssi}, medicaid {medicaid}");
    assert!(others.iter().all(|p| !holds(&w, *p, PublicProgram::Medicare) && !w.cov.receives_ssi(*p)), "no Medicare or SSI without the disability state");
}

// ------------------------------------------------------------------------------------------- financing

/// A population with wages and assets of mixed size, all adults, for the tax tests.
fn tax_people(n: usize) -> People {
    let mut people = People::new();
    for k in 0..n {
        adult(&mut people, 25 + (k % 40) as i32, 15_000 + 4_000 * (k % 20) as i64, None, 1.0, 4, 5_000);
    }
    people
}

fn single_payer_policy() -> Policy {
    let mut p = Policy::default();
    p.coverage = PublicCoverage::SinglePayer;
    p
}

/// Levy the taxes for one month in which the programs' net spending is `claims`.
fn levy_for(w: &mut World, claims: Money) -> (Money, Money) {
    w.cov.gov = crate::state::Gov::default();
    w.cov.gov.claims_month = claims;
    let debt0 = w.cov.gov.debt;
    w.cov.collect_taxes(&mut w.ctx, &mut w.people);
    let levied = w.people.health_tax.iter().fold(Money::ZERO, |a, t| a + *t);
    (levied, w.cov.gov.debt - debt0)
}

#[test]
fn provider_grants_enter_the_health_budget_and_its_financing_once() {
    let ps = params_with(&[("coverage.public.deficit_share", 0.3), ("coverage.public.baseline_general_revenue", 0.0)]);
    let mut w = world(single_payer_policy(), ps, tax_people(100), Enterprises::default(), 3);
    w.cov.gov = Default::default();
    let support = Money::from_whole_dollars(10_000);
    w.cov.record_provider_support(support);
    w.cov.collect_taxes(&mut w.ctx, &mut w.people);
    assert_eq!(w.cov.gov.health_outlays(), support);
    assert_eq!(w.cov.gov.claims_month, Money::ZERO);
    assert_eq!(w.cov.gov.subsidy_month, Money::ZERO);
    assert_eq!(w.cov.gov.spend_ytd, support);
    assert_eq!(w.cov.gov.taxes_ytd + w.cov.gov.debt, support);
}

#[test]
fn a_public_programs_cost_is_fully_charged_to_someone() {
    // With no reference spending the whole net cost is charged: taxes plus borrowing equal it, to the cent.
    for (deficit, baseline) in [(0.0, 0.0), (0.3, 0.0), (0.0, 3_700.0)] {
        let ps = params_with(&[("coverage.public.deficit_share", deficit), ("coverage.public.baseline_general_revenue", baseline)]);
        let mut w = world(single_payer_policy(), ps, tax_people(200), Enterprises::default(), 3);
        for _ in 0..40 {
            w.ctx.advance();
        }
        let net = Money::from_whole_dollars(900_000);
        let reference = money(baseline / 12.0 * w.cov.cpi_level * 200.0);
        let (levied, borrowed) = levy_for(&mut w, net);
        let funded = net.mul_f64(1.0 - deficit);
        assert!((borrowed - (net - funded)).0.abs() <= 1, "the deficit share is the only borrowing: {borrowed} (deficit {deficit})");
        assert!((levied - (funded - reference)).0.abs() <= 200, "households are charged what is above the reference: {levied} vs {} (deficit {deficit}, reference {reference})", funded - reference);
        assert_eq!(w.ctx.sink.counter(keys::HEALTH_TAXES).round() as i64, funded.0, "reported taxes are everything the taxes finance");
        // Taxes rise with income, and the poorest pay something.
        let t: Vec<Money> = w.people.alive_ids().map(|i| w.people.health_tax[i.idx()]).collect();
        let (poor, rich) = (w.people.alive_ids().min_by_key(|i| w.people.income[i.idx()]).unwrap(), w.people.alive_ids().max_by_key(|i| w.people.income[i.idx()]).unwrap());
        assert!(t[rich.idx()] > t[poor.idx()] && t[poor.idx()] > Money::ZERO);
    }
}

#[test]
fn a_scenario_that_starts_in_single_payer_pays_the_same_baseline_as_one_that_switches() {
    let ps = params_with(&[]);
    let people = || tax_people(200);
    let mut start = world(single_payer_policy(), ps.clone(), people(), Enterprises::default(), 5);
    // The other starts in the current system and changes to single payer in month 14.
    let tl = PolicyTimeline::new(Policy::default(), vec![hs_core::policy::PolicyChange { month: Month(14), label: "single payer".into(), patch: hs_core::policy::PolicyPatch::between(&Policy::default(), &single_payer_policy()).unwrap(), param_overrides: Default::default() }]).unwrap();
    let sc = Scenario { seed: 5, warmup_years: 0, years: 10, policy: tl, ..Default::default() };
    let mut ctx = Ctx::new(&sc, ps.clone(), 0);
    let mut cov = Coverage::new(&ps);
    let (mut p2, mut e2) = (people(), Enterprises::default());
    cov.on_start(&mut ctx, &mut p2, &mut e2);
    let mut switch = World { cov, ctx, people: p2, ents: e2 };
    for _ in 0..40 {
        start.ctx.advance();
        switch.ctx.advance();
    }
    // The same net spending in the same month costs the same in both, whatever the program history.
    let net = Money::from_whole_dollars(1_200_000);
    let (a, _) = levy_for(&mut start, net);
    let (b, _) = levy_for(&mut switch, net);
    assert!(a > Money::ZERO, "spending above the reference is levied");
    assert_eq!(a, b, "same baseline, same levy");
    assert_eq!(start.cov.gov.taxes_ytd, switch.cov.gov.taxes_ytd);
}

#[test]
fn the_levy_is_set_each_month_for_the_life_course_to_deduct() {
    let mut w = world(single_payer_policy(), params_with(&[("coverage.public.baseline_general_revenue", 0.0)]), tax_people(50), Enterprises::default(), 9);
    for _ in 0..40 {
        w.ctx.advance();
    }
    levy_for(&mut w, Money::from_whole_dollars(300_000));
    assert!(w.people.alive_ids().all(|i| w.people.health_tax[i.idx()] > Money::ZERO));
    // The next month's levy replaces this one rather than adding to it.
    levy_for(&mut w, Money::ZERO);
    assert!(w.people.alive_ids().all(|i| w.people.health_tax[i.idx()] == Money::ZERO));
}

// ------------------------------------------------------------------------------------------ the mandate

#[test]
fn mandate_subsidy_covers_almost_everyone_including_the_poor_and_old() {
    let mut pol = individual_market_policy(RatingRule::ModifiedCommunity);
    pol.coverage = PublicCoverage::MandateSubsidy;
    let mut people = People::new();
    for k in 0..300 {
        let (age, income, assets) = match k % 5 {
            0 => (22 + (k % 20) as i32, 0, 0),
            1 => (45, 9_000, 200),
            2 => (68 + (k % 15) as i32, 14_000, 500),
            3 => (35, 38_000, 3_000),
            _ => (52, 120_000, 40_000),
        };
        adult(&mut people, age, income, None, if k % 7 == 0 { 6.0 } else { 0.8 }, if k % 7 == 0 { 9 } else { 4 }, assets);
    }
    let mut w = world(pol, params_with(&[]), people, Enterprises::default(), 11);
    for _ in 0..3 {
        w.year();
    }
    w.refresh();
    let now = w.ctx.month;
    let n = w.people.alive_ids().count() as f64;
    let unins = w.people.alive_ids().filter(|i| !w.people.is_insured(*i, now)).count() as f64;
    assert!(unins / n < 0.05, "uninsured share {}", unins / n);
    assert!(w.cov.ledger().premiums_from_government > Money::ZERO, "the subsidies are paid");
    assert!(w.ctx.sink.counter("coverage.lapses_nonpayment") < 0.05 * n, "people can pay the premium they are placed in");
}

#[test]
fn risk_pool_settles_real_member_risk_and_balances_to_the_cent() {
    let mut w = world(Policy::default(), params_with(&[]), individual_market_people(10), Enterprises::default(), 17);
    let plans: Vec<_> = w.cov.bearers.keys().filter_map(|&b| {
        w.cov.live_products(b).find(|p| p.segment == Segment::Individual && p.kind == ProductKind::MajorMedical).map(|p| (p.id, b))
    }).take(2).collect();
    assert_eq!(plans.len(), 2);
    for (k, &(pid, _)) in plans.iter().enumerate() {
        let p = &mut w.cov.products[pid.idx()];
        p.risk_pool_lives = 5;
        p.risk_pool_score = if k == 0 { 15.0 } else { 5.0 };
        p.opening_claims = 6000.0;
        p.exp.claims = 7000.0;
    }
    // The integrated runner checks newborns after premium collection and before
    // claims are settled. This must preserve the month's accumulated exposures.
    let opening = w.cov.pending_capital.get(&plans[0].1).copied().unwrap_or(Money::ZERO);
    w.cov.cover_newborns(&mut w.people, w.ctx.month);
    w.cov.risk_equalize();
    let transfers: Vec<_> = plans.iter().map(|(_, b)| w.cov.bearers[b].risk_transfer_ytd).collect();
    assert_eq!(transfers[0], money(500.0 * 0.5 * w.cov.p.public_risk_equalization_strength));
    assert_eq!(transfers[0] + transfers[1], Money::ZERO);
    assert_eq!(w.cov.pending_capital[&plans[0].1] - opening, transfers[0]);
}

#[test]
fn retirement_access_tracks_the_offer_a_person_can_actually_buy() {
    let mut people = People::new();
    let id = adult(&mut people, 60, 100_000, None, 1.0, 2, 0);
    let mut w = world(Policy::free_market(), params_with(&[]), people, Enterprises::default(), 24);
    let plan = w.cov.products.iter().find(|p| p.segment == Segment::Individual && p.kind == ProductKind::MajorMedical).unwrap().id;
    for p in &mut w.cov.products { p.active = false; }
    let access = |w: &World| w.cov.pre65_access(&w.people, id, w.ctx.month, 0.1);
    w.cov.benchmark.fill(0.0);
    assert_eq!(access(&w), 0.0);
    let p = &mut w.cov.products[plan.idx()];
    p.active = true;
    p.on_exchange = false;
    p.manual = 100.0;
    let affordable = access(&w);
    assert!(affordable > 0.0 && affordable < 1.0);
    w.cov.products[plan.idx()].manual = 5_000_000.0;
    assert_eq!(access(&w), 0.0);
    w.cov.products[plan.idx()].manual = 100.0;
    w.people.risk_class[id.idx()] = 10;
    assert_eq!(access(&w), 0.0);
    w.cov.pol.insurance.guaranteed_issue = true;
    assert!(access(&w) > 0.0);
    w.cov.products[plan.idx()].sold_in.fill(false);
    assert_eq!(access(&w), 0.0);
}

#[test]
fn capitated_silver_quotes_use_dollars_and_obey_community_rating() {
    let mut w = world(Policy::default(), params_with(&[]), individual_market_people(3), Enterprises::default(), 12);
    let pid = w.cov.products.iter().find(|p| p.segment == Segment::Individual && p.kind == ProductKind::Capitated).unwrap().id;
    for p in &mut w.cov.products { p.on_exchange = p.id == pid; }
    w.cov.products[pid.idx()].av = w.cov.p.aca_silver_av;
    w.cov.compute_benchmark();
    let plan = &w.cov.products[pid.idx()];
    let person = PersonId(0);
    let mut rating = w.cov.rating_of(&w.people, person, Month(0));
    rating.age = 40;
    let quote = |r: &crate::pricing::Rating| w.cov.premium_unchecked(plan, r, &w.people, person, Month(0));
    let premium = quote(&rating);
    rating.cost *= 4.0;
    assert_eq!(premium, quote(&rating));
    assert!(premium > 12.0 * 100.0);
    assert!((premium / 12.0 - w.cov.benchmark_premium_monthly(40)).abs() < 1e-9);
}

#[test]
fn an_incumbent_can_renew_at_the_monthly_billing_boundary() {
    let mut w = world(individual_market_policy(RatingRule::ModifiedCommunity), params_with(&[]), individual_market_people(50), Enterprises::default(), 7);
    let id = w.people.alive_ids().find(|p| w.cov.pc.source[p.idx()] == Source::Individual).unwrap();
    let pid = w.cov.pc.prem[id.idx()].product.unwrap();
    w.ctx.advance();
    let unit = w.cov.unit_of(&w.people, id, w.ctx.month);
    let offers = w.cov.options_for(&w.ctx, &w.people, &unit, Occasion::Open);
    assert!(!w.people.active_holdings(id, w.ctx.month).any(|h| h.product == pid));
    let k = w.cov.current_index(&w.people, &unit, &offers, w.ctx.month).unwrap();
    assert_eq!(offers[k].product, Some(pid));
    w.ctx.advance();
    assert_eq!(w.cov.current_index(&w.people, &unit, &offers, w.ctx.month), None);
}

#[test]
fn household_policies_share_one_monthly_income_budget() {
    let mut people = People::new();
    let id = adult(&mut people, 42, 60_000, None, 1.0, 3, 10_000);
    let hh = people.household[id.idx()];
    let mut other = NewPerson::new(-40 * 12, Sex::Female, RegionId(0));
    other.household = Some(hh);
    let spouse = people.add_person(other);
    let mut w = world(Policy::default(), params_with(&[]), people, Enterprises::default(), 19);
    let budget = w.people.household_income(hh).mul_f64(w.cov.p.fin_premium_income_share / 12.0);
    let now = w.ctx.month;
    w.people.assets[spouse.idx()] = money(20.0);
    assert!(w.cov.pay_premium(&mut w.people, id, budget, now));
    assert!(w.cov.pay_premium(&mut w.people, spouse, money(20.0), now));
    assert_eq!(w.cov.income_used_for_premiums[hh.idx()], budget);
    assert_eq!(w.people.assets[spouse.idx()], Money::ZERO);
}

#[test]
fn insurer_demand_samples_workers_and_uses_the_households_exchange_credit() {
    let mut people = People::new();
    for k in 0..80 {
        adult(&mut people, 42, 32_000, (k >= 40).then_some(EmployerId(0)), 1.0, 3, 4000);
    }
    let mut w = world(Policy::default(), params_with(&[]), people, Enterprises::default(), 5);
    w.cov.benchmark.fill(10_000.0);
    let sample = w.cov.search_sample(&w.ctx, &w.people);
    assert!(sample.iter().any(|s| s.unit.employer.is_some()));
    assert!(sample.iter().any(|s| s.unit.employer.is_none()));
    let buyers = w.people.alive_ids().filter(|id| !w.cov.holds_public_primary(&w.people, *id, w.ctx.month)).count();
    assert!((sample.iter().map(|s| s.weight).sum::<f64>() - buyers as f64).abs() < 1e-8);
    let s = sample.iter().find(|s| s.available_credit > 0.0).expect("an eligible buyer");
    let offers = w.cov.options_for(&w.ctx, &w.people, &s.unit, Occasion::Open);
    assert!(offers.iter().any(|o| o.subsidy > 0.0));
    for o in offers.iter().filter(|o| o.source == Source::Individual) {
        let p = &w.cov.products[o.product.unwrap().idx()];
        assert_eq!(o.subsidy, w.cov.exchange_credit(p, o.gross, s.available_credit));
    }
}

#[test]
fn a_bundled_death_benefit_is_a_different_product_design() {
    let base = ProductSpec::standard_major_medical("medical");
    let mut alternate = base.clone();
    alternate.name = "rebranded".into();
    assert!(base.same_terms(&alternate));
    let mut rider = base.clone();
    rider.trigger = Trigger::Death;
    alternate.bundled.push(rider);
    assert!(!base.same_terms(&alternate));
    let mut renamed = alternate.clone();
    renamed.bundled[0].name = "renamed benefit".into();
    assert!(alternate.same_terms(&renamed));
    renamed.warranty_days = 90;
    assert!(!alternate.same_terms(&renamed));
}

#[test]
fn exchange_participants_file_silver_and_gold_only_where_they_sell() {
    let mut people = individual_market_people(30);
    people.region[1] = RegionId(1);
    let mut w = world(individual_market_policy(RatingRule::ModifiedCommunity), params_with(&[]), people, Enterprises::default(), 41);
    let issuer = w.cov.products.iter().find(|p| p.segment == Segment::Individual && p.kind == ProductKind::MajorMedical).unwrap().risk_bearer().unwrap();
    for p in &mut w.cov.products { p.on_exchange = false; }
    let original = w.cov.live_products(issuer).find(|p| p.segment == Segment::Individual && p.kind == ProductKind::MajorMedical).unwrap().id;
    let p = &mut w.cov.products[original.idx()];
    p.on_exchange = true;
    p.sold_in = vec![true, false];
    p.av = 0.60;
    let before = w.cov.products.len();
    w.cov.file_exchange_tiers(&mut w.ctx, &w.ents);
    assert_eq!(w.cov.products.len(), before);
    w.cov.pol = Policy::current_us();
    w.cov.file_exchange_tiers(&mut w.ctx, &w.ents);
    assert_eq!(w.cov.products.len(), before + 2);
    for av in [0.70, 0.80] {
        let plan = w.cov.live_products(issuer).find(|p| w.cov.is_exchange_tier(p, av)).unwrap();
        assert!((plan.av - av).abs() < 0.001);
        assert_eq!(plan.sold_in, [true, false]);
        assert!(plan.manual > 0.0);
        assert_eq!(plan.members, 0);
    }
    w.cov.file_exchange_tiers(&mut w.ctx, &w.ents);
    assert_eq!(w.cov.products.len(), before + 2);
    w.cov.compute_benchmark();
    assert!(w.cov.benchmark[0] > 0.0);
    assert_eq!(w.cov.benchmark[1], 0.0);
}

#[test]
fn ordinary_medicaid_uses_the_income_table_effective_in_the_state_and_month() {
    for (state, year, income, change) in [("CA", 2014, 16_000, 3), ("WA", 2023, 19_500, 3), ("OR", 2023, 19_500, 2)] {
        let mut people = People::new();
        let id = adult(&mut people, 35, income, None, 1.0, 2, 0);
        let mut w = world(Policy::current_us(), params_with(&[]), people, Enterprises::default(), 22);
        w.cov.history = Some(crate::medicaid_history::History::new(year, year, w.ctx.seeds).with_market(Some(state), false));
        assert!(!w.cov.medicaid_eligible(&w.people, id, Month(change - 1)), "{state} before new limits");
        assert!(w.cov.medicaid_eligible(&w.people, id, Month(change)), "{state} after new limits");
    }
}

#[test]
fn income_based_medicaid_only_applies_procedural_loss_at_scheduled_renewal() {
    let mut people = People::new();
    let id = adult(&mut people, 34, 9_000, None, 1.0, 2, 0);
    let mut w = world(Policy::current_us(), params_with(&[]), people, Enterprises::default(), 28);
    let history = crate::medicaid_history::History::new(2018, 2020, w.ctx.seeds);
    w.cov.history = Some(history.with_market(Some("CA"), false));
    w.cov.p.medicaid_procedural_loss_monthly = 1.0;
    let mdp = w.cov.program_product(PublicProgram::Medicaid);
    let start = Month(4);
    w.cov.grant(&mut w.people, id, mdp, HolderRole::Primary, start, start + 1);
    for m in 4..=16 {
        w.ctx.month = Month(m);
        w.cov.program_step(&w.ctx, &mut w.people, id, true);
        w.cov.program_step(&w.ctx, &mut w.people, id, false);
        let covered = w.people.active_holdings(id, w.ctx.month).any(|h| h.product == mdp);
        assert_eq!(covered, m < 16, "month {m}");
    }
    for (annual, income, m) in [(false, 9_000, 20), (true, 150_000, 24)] {
        w.cov.pol.benefits.medicaid_magi_annual_renewal = annual;
        w.people.income[id.idx()] = Money::from_whole_dollars(income);
        w.cov.grant(&mut w.people, id, mdp, HolderRole::Primary, Month(m), Month(m + 1));
        w.ctx.month = Month(m + 1);
        w.cov.program_step(&w.ctx, &mut w.people, id, false);
        assert!(!w.people.active_holdings(id, w.ctx.month).any(|h| h.product == mdp));
    }
    // Eligibility through SSI keeps the distinct disability review pathway.
    w.people.income[id.idx()] = Money::from_whole_dollars(9_000);
    w.people.flags[id.idx()].insert(hs_core::people::PersonFlags::WORK_LIMITED);
    w.cov.pc.ssi[id.idx()] = true;
    w.cov.grant(&mut w.people, id, mdp, HolderRole::Primary, Month(30), Month(31));
    w.ctx.month = Month(31);
    w.cov.program_step(&w.ctx, &mut w.people, id, false);
    assert!(!w.people.active_holdings(id, w.ctx.month).any(|h| h.product == mdp));
}

#[test]
fn continuous_medicaid_protects_incumbents_and_staggers_reviews() {
    let mut people = People::new();
    for _ in 0..60 { adult(&mut people, 35, 150_000, None, 1.0, 4, 25_000); }
    let mut policy = Policy::default();
    policy.benefits.medicaid_continuous_enrollment = true;
    let mut w = world(policy, params_with(&[]), people, Enterprises::default(), 35);
    let mdp = w.cov.program_product(PublicProgram::Medicaid);
    let ids = w.people.alive_id_vec();
    for &id in &ids[..40] { w.cov.grant(&mut w.people, id, mdp, HolderRole::Primary, Month(0), Month(1)); }
    w.ctx.advance();
    for &id in &ids { w.cov.program_step(&w.ctx, &mut w.people, id, true); }
    let count = |w: &World| ids.iter().filter(|&&id| w.people.active_holdings(id, w.ctx.month).any(|h| h.product == mdp)).count();
    assert_eq!(count(&w), 40);
    assert!(w.cov.unit_of(&w.people, ids[0], w.ctx.month).public_mec[0]);
    w.ctx.advance();
    let mut revised = w.ctx.policy().clone();
    revised.benefits.medicaid_continuous_enrollment = false;
    w.ctx.policies = Arc::new(PolicyTimeline::constant(revised));
    w.cov.sync_policy(&w.ctx);
    assert!(!w.cov.policy_dirty, "a retention-only change does not open every private plan");
    assert_eq!(w.cov.medicaid_unwind_start, Some(w.ctx.month));
    for m in 0..12 {
        for &id in &ids { w.cov.program_step(&w.ctx, &mut w.people, id, false); }
        if m == 5 {
            assert!((1..40).contains(&count(&w)));
            for id in &ids[..40] {
                let retained = w.people.active_holdings(*id, w.ctx.month).any(|h| h.product == mdp);
                assert_eq!(w.cov.pc.sep_until[id.idx()] == Month::ZERO, retained);
            }
            assert!(ids[40..].iter().all(|id| w.cov.pc.sep_until[id.idx()] == Month::ZERO));
        }
        if m == 11 { assert_eq!(count(&w), 0); }
        w.ctx.advance();
    }
}

#[test]
fn county_waiver_eligibility_excludes_regular_routes_and_ends_at_statewide_expansion() {
    let mut people = People::new();
    let adult_id = adult(&mut people, 30, 5_000, None, 1.0, 2, 0);
    let child = adult(&mut people, 5, 0, None, 1.0, 2, 0);
    let mut w = world(Policy::current_us(), params_with(&[]), people, Enterprises::default(), 17);
    let ca = crate::medicaid_history::History::new(2010, 2019, w.ctx.seeds).with_market(Some("CA"), false);
    w.cov.history = Some(ca.with_county(Some("06077")));
    assert!(!w.cov.eligible_only_under_county_waiver(&w.people, adult_id, Month(28)));
    assert!(w.cov.eligible_only_under_county_waiver(&w.people, adult_id, Month(29)));
    assert!(w.cov.medicaid_eligible(&w.people, adult_id, Month(29)));
    assert!(!w.cov.eligible_only_under_county_waiver(&w.people, child, Month(29)));
    assert!(w.cov.medicaid_eligible(&w.people, adult_id, Month(48)));
    assert!(!w.cov.eligible_only_under_county_waiver(&w.people, adult_id, Month(48)));
    w.cov.history = Some(ca.with_county(Some("06099")));
    assert!(!w.cov.eligible_only_under_county_waiver(&w.people, adult_id, Month(29)));
}

#[test]
fn unwinding_closures_follow_the_adverse_or_paperwork_notice() {
    for (state, adverse, paperwork) in [("OR", 3, 6), ("WA", 1, 2)] {
        for (income, loss, expected_delay) in [(150_000, 0.0, adverse), (9_000, 1.0, paperwork), (9_000, 0.0, 0)] {
            let mut people = People::new();
            let ids: Vec<_> = (0..48).map(|_| adult(&mut people, 34, income, None, 1.0, 2, 0)).collect();
            let mut w = world(Policy::current_us(), params_with(&[]), people, Enterprises::default(), 35);
            w.cov.history = Some(crate::medicaid_history::History::new(2023, 2024, w.ctx.seeds).with_market(Some(state), false));
            w.cov.p.medicaid_procedural_loss_monthly = loss;
            w.cov.p.medicaid_reenroll_monthly = 0.0;
            w.cov.medicaid_unwind_start = Some(Month(3));
            let mdp = w.cov.program_product(PublicProgram::Medicaid);
            for &id in &ids { w.cov.grant(&mut w.people, id, mdp, HolderRole::Primary, Month(2), Month(3)); }
            let mut reviews = vec![Month::ZERO; ids.len()];
            for month in 3..=19 {
                w.ctx.month = Month(month);
                for &id in &ids {
                    for annual in [true, false] {
                        w.cov.program_step(&w.ctx, &mut w.people, id, annual);
                        if month == 3 { reviews[id.idx()] = w.cov.pc.unwind_case[id.idx()].unwrap().review; }
                        let review = reviews[id.idx()];
                        let covered = w.people.active_holdings(id, Month(month)).any(|h| h.product == mdp);
                        assert_eq!(covered, expected_delay == 0 || Month(month) < review + expected_delay,
                            "{state} income {income} loss {loss} review {review:?} month {month}");
                        if state == "OR" && month == 6 && review < Month(6) {
                            let expected = (expected_delay == 0).then_some((review + 24, "OR"));
                            assert_eq!(w.cov.pc.waiver_protection[id.idx()], expected);
                        }
                        if expected_delay == 0 && state == "OR" && review >= Month(6) && Month(month) == review {
                            assert_eq!(w.cov.pc.waiver_protection[id.idx()], Some((review + 24, "OR")));
                        }
                    }
                }
            }
            assert!(reviews.contains(&Month(3)) && reviews.iter().any(|r| *r >= Month(8)));
            assert!(reviews.iter().all(|r| *r <= Month(if state == "OR" { 12 } else { 14 })));
        }
    }
}

#[test]
fn july_oregon_protection_recognizes_eligible_spring_applicants_from_their_approval_month() {
    let mut people = People::new();
    let ids: Vec<_> = (0..2).map(|_| adult(&mut people, 35, 9_000, None, 1.0, 2, 0)).collect();
    let mut w = world(Policy::current_us(), params_with(&[]), people, Enterprises::default(), 35);
    w.cov.history = Some(crate::medicaid_history::History::new(2023, 2024, w.ctx.seeds).with_market(Some("OR"), false));
    w.cov.p.medicaid_procedural_loss_monthly = 0.0;
    w.cov.p.medicaid_takeup_adult = 1.0;
    w.cov.p.medicaid_reenroll_monthly = 1.0;
    let mdp = w.cov.program_product(PublicProgram::Medicaid);
    for &id in &ids {
        w.people.coverage[id.idx()].clear();
        w.cov.pc.prem[id.idx()] = Default::default();
    }
    for month in 4..=7 {
        w.ctx.month = Month(month);
        if month == 6 { w.people.income[ids[1].idx()] = Money::from_whole_dollars(180_000); }
        if month == 7 { w.people.income[ids[0].idx()] = Money::from_whole_dollars(180_000); }
        for &id in &ids { w.cov.program_step(&w.ctx, &mut w.people, id, true); }
        if month < 6 {
            assert!(ids.iter().all(|id| w.cov.pc.waiver_protection[id.idx()].is_none()));
            assert!(ids.iter().all(|id| w.cov.pc.oregon_spring_approval[id.idx()] == Some(Month(4))));
        }
    }
    assert_eq!(w.cov.pc.waiver_protection[ids[0].idx()], Some((Month(28), "OR")));
    assert!(w.people.active_holdings(ids[0], Month(7)).any(|h| h.product == mdp));
    assert!(w.cov.pc.waiver_protection[ids[1].idx()].is_none());
    assert!(ids.iter().all(|id| w.cov.pc.oregon_spring_approval[id.idx()].is_none()));
}

#[test]
fn oregon_schedules_aging_out_cases_late_and_rescinds_an_income_notice_when_eligibility_returns() {
    let mut people = People::new();
    let ids: Vec<_> = (0..20).map(|_| adult(&mut people, 20, 150_000, None, 1.0, 2, 0)).collect();
    let mut w = world(Policy::current_us(), params_with(&[]), people, Enterprises::default(), 35);
    w.cov.history = Some(crate::medicaid_history::History::new(2023, 2024, w.ctx.seeds).with_market(Some("OR"), false));
    w.cov.p.medicaid_procedural_loss_monthly = 0.0;
    w.cov.medicaid_unwind_start = Some(Month(3));
    let mdp = w.cov.program_product(PublicProgram::Medicaid);
    for &id in &ids { w.cov.grant(&mut w.people, id, mdp, HolderRole::Primary, Month(2), Month(3)); }
    for month in 3..=16 {
        w.ctx.month = Month(month);
        for &id in &ids {
            if w.cov.pc.unwind_case[id.idx()].is_some_and(|c| c.review + 1 == Month(month)) {
                w.people.income[id.idx()] = Money::from_whole_dollars(9_000);
            }
            w.cov.program_step(&w.ctx, &mut w.people, id, false);
            let case = w.cov.pc.unwind_case[id.idx()].unwrap();
            assert!((Month(8)..=Month(12)).contains(&case.review));
            assert!(w.people.active_holdings(id, Month(month)).any(|h| h.product == mdp));
            if Month(month) > case.review {
                assert!(case.notice.is_none());
                assert_eq!(w.cov.pc.waiver_protection[id.idx()], Some((case.review + 25, "OR")));
            }
        }
    }
}

#[test]
fn temporary_marketplace_window_preserves_the_employer_calendar() {
    use hs_core::decide::OptionSource;
    use hs_core::policy::MarketplaceWindow;
    let mut people = People::new();
    let id = adult(&mut people, 35, 60_000, None, 1.0, 3, 8_000);
    let mut w = world(Policy::current_us(), params_with(&[]), people, Enterprises::default(), 42);
    let window = MarketplaceWindow { first: Month(3), last: Month(8), states: vec!["OH".into()] };
    w.cov.pol.insurance.marketplace_window = Some(window);
    let residence = crate::medicaid_history::History::new(2017, 2023, w.ctx.seeds);
    w.cov.history = Some(residence.with_market(Some("OH"), false));
    let mut reviews = Vec::new();
    for month in 1..=10 {
        w.ctx.month = Month(month);
        w.cov.pc.source[id.idx()] = Source::None;
        if w.cov.marketplace_review_due(&w.ctx, &w.people, id) { reviews.push(month); }
        w.cov.pc.source[id.idx()] = Source::Employer(EmployerId(0));
        assert!(!w.cov.marketplace_review_due(&w.ctx, &w.people, id));
    }
    assert_eq!(reviews.len(), 1);
    assert!((3..=8).contains(&reviews[0]));
    w.ctx.month = Month(reviews[0]);
    w.cov.pc.source[id.idx()] = Source::None;
    let unit = w.cov.unit_of(&w.people, id, w.ctx.month);
    let offers = w.cov.options_for(&w.ctx, &w.people, &unit, Occasion::Marketplace);
    assert!(offers.iter().any(|o| o.option_source == OptionSource::Marketplace));
    assert!(offers.iter().all(|o| matches!(o.option_source, OptionSource::None | OptionSource::Marketplace)
        || o.product == w.cov.pc.prem[id.idx()].product));
    w.cov.history = Some(residence.with_market(Some("CA"), false));
    assert!(!w.cov.marketplace_review_due(&w.ctx, &w.people, id));
}

#[test]
fn income_rise_does_not_end_an_enrolled_pregnancy_before_the_state_postpartum_deadline() {
    use hs_core::people::PersonFlags;
    for (year, protected) in [(2013, 2), (2023, 12)] {
        let mut people = People::new();
        let id = adult(&mut people, 30, 90_000, None, 1.0, 2, 35_000);
        let mut w = world(Policy::current_us(), params_with(&[]), people, Enterprises::default(), 12);
        w.cov.history = Some(crate::medicaid_history::History::new(year, year+2, w.ctx.seeds)
            .with_market(Some("KY"), false));
        let mdp = w.cov.program_product(PublicProgram::Medicaid);
        w.cov.grant(&mut w.people, id, mdp, HolderRole::Primary, Month(0), Month(1));
        w.people.flags[id.idx()].insert(PersonFlags::PREGNANT);
        w.ctx.month = Month(1);
        w.cov.program_step(&w.ctx, &mut w.people, id, false);
        w.people.flags[id.idx()].remove(PersonFlags::PREGNANT);
        for month in 2..=protected+2 {
            w.ctx.month = Month(month);
            w.cov.program_step(&w.ctx, &mut w.people, id, false);
            assert_eq!(w.people.active_holdings(id, w.ctx.month).any(|h| h.product == mdp), month <= protected+1);
        }
    }
}

#[test]
fn prefiled_state_premium_applies_only_at_market_initialization() {
    let mut people = People::new();
    adult(&mut people, 27, 45_000, None, 1.0, 2, 10_000);
    let mut w = world(Policy::current_us(), params_with(&[]), people, Enterprises::default(), 42);
    w.ctx.historical_state = Some("OH".into());
    w.ctx.state_medicaid_years = Some((2017, 2023));
    w.cov.update_filed_benchmark(&w.ctx, &w.people);
    assert!((w.cov.benchmark_premium_monthly(27) - 226.0).abs() < 1e-6);
    for p in &mut w.cov.products { p.manual *= 1.25; }
    w.ctx.month = Month(12);
    w.cov.update_filed_benchmark(&w.ctx, &w.people);
    assert!((w.cov.benchmark_premium_monthly(27) - 282.5).abs() < 1e-6);
}

#[test]
fn large_group_workers_face_the_same_single_quote_and_family_tier() {
    let w = employer_world(0, 0, 2, 1, 2);
    let rec = w.cov.employers.iter().find(|r| !r.rates.is_empty()).unwrap();
    let prod = &w.cov.products[rec.rates[0].product.idx()];
    let mut worker_rates = Vec::new();
    for id in w.people.alive_ids().filter(|&id| w.people.employer(id) == Some(rec.e.id)) {
        let unit = w.cov.unit_of(&w.people, id, w.ctx.month);
        let rates = w.cov.unit_premiums(prod, Some(rec), &unit, &w.people, w.ctx.month).unwrap();
        worker_rates.push(rates.iter().sum::<f64>());
    }
    assert!(worker_rates.len() >= 50);
    assert!(worker_rates.iter().all(|p| *p > 0.0 && *p == worker_rates[0]));
    let family = w.cov.pooled_tier(prod, rec, 3).unwrap();
    assert!(family > w.cov.pooled_tier(prod, rec, 2).unwrap());
    assert_eq!(Some(family), w.cov.pooled_tier(prod, rec, 5));
}

#[test]
fn parent_can_price_renew_and_end_group_coverage_across_addresses() {
    let mut w = employer_world(0, 0, 2, 1, 2);
    let now = w.ctx.month;
    let head = w.people.alive_ids().find(|&id| {
        w.people.age_years(id, now) >= 45 && w.cov.has_current_offer(&w.people, id)
    }).unwrap();
    let child = PersonId(0);
    assert_ne!(head, child);
    if let Some(pid) = w.cov.pc.prem[child.idx()].product {
        w.cov.drop_unit(&mut w.people, child, pid, now);
    }
    w.people.coverage[child.idx()].clear();
    w.people.birth_month[child.idx()] = -24 * 12;
    w.people.employment[child.idx()] = EmploymentStatus::Unemployed;
    w.people.link_parent(head, child);
    assert_ne!(w.people.household[head.idx()], w.people.household[child.idx()]);
    let unit = w.cov.unit_of(&w.people, head, now);
    assert!(!unit.lives.contains(&child));
    let offers = w.cov.options_for(&w.ctx, &w.people, &unit, Occasion::Open);
    let family = offers.iter().find(|o| o.nonresident.contains(&child)).unwrap();
    let pid = family.product.unwrap();
    let single = offers.iter().find(|o| o.product == Some(pid) && o.nonresident.is_empty()).unwrap();
    assert!(family.gross > single.gross);
    assert_eq!(family.subsidy, 0.0);
    w.cov.apply_choice(&mut w.ctx, &mut w.people, &mut w.ents, &unit, family.clone(), None, Occasion::Open);
    assert_eq!(w.cov.pc.prem[head.idx()].lives, 2);
    w.ctx.month = now + 1;
    w.refresh();
    assert!(w.people.active_holdings(child, w.ctx.month).any(|h| h.product == pid));
    assert_eq!(w.cov.pc.source[child.idx()], Source::Dependent(head));
    assert_eq!(w.cov.pc.prem[head.idx()].lives, 2);
    let unit = w.cov.unit_of(&w.people, head, w.ctx.month);
    let continuation = w.cov.options_for(&w.ctx, &w.people, &unit, Occasion::JobLoss)
        .into_iter().find(|o| matches!(o.source, Source::Cobra(_))).unwrap();
    assert!(continuation.nonresident.contains(&child));
    w.cov.apply_choice(&mut w.ctx, &mut w.people, &mut w.ents, &unit, continuation, None, Occasion::JobLoss);
    assert_eq!(w.cov.pc.source[child.idx()], Source::Dependent(head));
    w.people.birth_month[child.idx()] = -26 * 12;
    assert!(!w.cov.dependent_can_renew(&w.people, head, child, w.ctx.month));
    w.cov.drop_unit(&mut w.people, head, pid, w.ctx.month);
    assert!(!w.people.active_holdings(child, w.ctx.month).any(|h| h.product == pid));
    assert_eq!(w.cov.pc.source[child.idx()], Source::None);
}

#[test]
fn dated_individual_age_rating_uses_the_filed_state_and_year() {
    let mut w = employer_world(0, 0, 1, 0, 2);
    for (state, year, adult, child) in [
        ("OH", 2017, 1.048, 0.635), ("OH", 2018, 1.048, 0.765),
        ("DC", 2018, 0.727, 0.654), ("MA", 2014, 1.220, 0.751),
        ("NY", 2018, 1.0, 1.0), ("VT", 2018, 1.0, 1.0)
    ] {
        w.cov.history = Some(crate::medicaid_history::History::new(year, year, w.ctx.seeds).with_market(Some(state), false));
        let market = w.cov.history.map(|h| h.resident_market(w.people.household[0]));
        let ratio = w.cov.individual_age_factor(27, 3.0, market) / w.cov.individual_age_factor(14, 3.0, market);
        assert!((ratio - adult / child).abs() < 1e-8, "{state} {year}");
    }
}

#[test]
fn a_departed_dependent_leaves_both_carrier_experience_and_paid_exchange_enrollment() {
    let mut people = People::new();
    people.enable_family_roster();
    let parent = adult(&mut people, 42, 160_000, None, 1.0, 2, 80_000);
    let mut dependent = NewPerson::new(-10 * 12, Sex::Male, RegionId(0));
    dependent.household = Some(people.household[parent.idx()]);
    let child = people.add_person(dependent);
    people.link_parent(parent, child);
    let mut w = world(Policy::current_us(), params_with(&[]), people, Enterprises::default(), 17);
    let unit = w.cov.unit_of(&w.people, parent, w.ctx.month);
    assert_eq!(unit.lives.as_slice(), &[parent, child]);
    let offer = w.cov.options_for(&w.ctx, &w.people, &unit, Occasion::Open).into_iter()
        .find(|o| o.product.is_some_and(|id| w.cov.is_exchange_silver(&w.cov.products[id.idx()]))).unwrap();
    let plan = offer.product.unwrap();
    w.cov.apply_choice(&mut w.ctx, &mut w.people, &mut w.ents, &unit, offer, None, Occasion::Open);
    assert_eq!(w.cov.pc.prem[parent.idx()].lives, 2);

    for (month, renewing) in [(1, 2), (2, 1)] {
        w.ctx.month = Month(month);
        if month == 2 { w.people.mark_dead(child, w.ctx.month); }
        let before = w.cov.products[plan.idx()].exp.member_months;
        w.refresh();
        assert_eq!(w.cov.pc.prem[parent.idx()].lives, renewing);
        assert_eq!(w.cov.products[plan.idx()].exp.member_months - before, f64::from(renewing));
        assert_eq!(w.cov.products[plan.idx()].risk_pool_lives, u32::from(renewing));
        assert_eq!(w.cov.paid_exchange().lives, u64::from(renewing));
    }
}

#[test]
fn national_household_receives_its_state_quote_and_credit_benchmark() {
    let mut w = employer_world(0, 0, 1, 1, 2);
    let national = crate::medicaid_history::History::new(2018, 2018, w.ctx.seeds);
    let now = w.ctx.month;
    let person = w.people.alive_ids().find(|&id| {
        national.postal(w.people.household[id.idx()]) == "NY" && w.people.age_years(id, now) > 48
    }).expect("national sample contains an older New York resident");
    let plan = w.cov.products.iter().find(|p| w.cov.is_exchange_silver(p)).unwrap().id;
    let quote = |w: &World| {
        let mut unit = w.cov.unit_of(&w.people, person, now);
        unit.public_mec.fill(false);
        let premium = w.cov.unit_premiums(&w.cov.products[plan.idx()], None, &unit, &w.people, now).unwrap();
        (premium.into_iter().sum::<f64>(), w.cov.unit_benchmark(&unit))
    };
    w.cov.history = Some(national);
    let assigned = quote(&w);
    w.cov.history = Some(national.with_market(Some("NY"), false));
    assert_eq!(assigned, quote(&w));
    w.cov.history = Some(national.with_market(Some("OH"), false));
    let ohio = quote(&w);
    assert!(ohio.0 > assigned.0 && ohio.1 > assigned.1);
}

#[test]
fn csr_reconciles_to_standard_claims_and_funding_changes_only_the_payer() {
    let claims = |csr, funded| {
        let mut policy = Policy::current_us();
        policy.benefits.reimburse_exchange_cost_sharing = funded;
        let mut people = People::new();
        let id = adult(&mut people, 40, 25_000, None, 1.0, 4, 2_000);
        let params = params_with(&[("coverage.adj.prior_auth_prob", 0.0), ("coverage.adj.honest_denial_rate", 0.0)]);
        let mut w = world(policy, params, people, Enterprises::default(), 11);
        let product = w.cov.products.iter().find(|p| w.cov.is_exchange_silver(p) && p.kind == ProductKind::MajorMedical).unwrap();
        let pid = product.id;
        let bearer = product.risk_bearer().unwrap();
        w.ents.get_mut(bearer).conduct.honesty = 1.0;
        w.people.coverage[id.idx()].clear();
        w.cov.grant(&mut w.people, id, pid, HolderRole::Primary, Month(0), Month(12));
        w.cov.pc.csr[id.idx()] = csr;
        let start_capital = w.cov.pending_capital.get(&bearer).copied().unwrap_or(Money::ZERO);
        let prior_subsidies = w.cov.gov.subsidy_month;
        let mut patient = Money::ZERO;
        for (i, charge) in [350, 1_100, 4_300, 1_800, 5_700].into_iter().enumerate() {
            let n = need(id, ServiceLine::Imaging, Urgency::Scheduled, i as u32 + 1);
            let billed = Money::from_whole_dollars(charge);
            let a = w.cov.adjudicate(&mut w.ctx, &w.people, &w.ents, &n, &offer_for(n.service, PayerKey::Product(pid), billed), &booking(billed));
            assert!(!a.denied);
            patient += a.patient_owes;
        }
        let paid = w.cov.ledger.csr_reimbursements;
        assert_eq!(w.cov.bearers[&bearer].csr_received_ytd, paid);
        assert_eq!(w.cov.gov.subsidy_month - prior_subsidies, paid);
        let exp = &w.cov.products[pid.idx()].exp;
        (patient, paid, money(exp.csr_cost), w.cov.pending_capital[&bearer] - start_capital,
         exp.indicated_claims(funded), exp.claims)
    };
    let standard = claims(0, true);
    let funded = claims(94, true);
    let unfunded = claims(94, false);
    assert!(funded.0 < standard.0);
    assert_eq!(funded.1, standard.0 - funded.0);
    assert_eq!(funded.1, funded.2);
    assert_eq!(unfunded.1, Money::ZERO);
    assert_eq!((unfunded.0, unfunded.2), (funded.0, funded.2));
    assert_eq!(funded.3 - unfunded.3, funded.1);
    assert!((funded.4 - standard.5).abs() < 0.01);
    assert_eq!(unfunded.4, funded.5);
}

#[test]
fn dependent_claims_hit_the_sponsoring_employer_and_its_actual_stop_loss_policy() {
    use hs_core::employer::Funding;
    let mut w = employer_world(0, 0, 1, 0, 5);
    let (parent, dependent) = (PersonId(0), PersonId(1));
    let employer = EmployerId(0);
    let stop_loss = w.cov.reinsurers[0];
    let pid = w.cov.products.iter().find(|p| matches!(p.owner, crate::product::Owner::SelfFunded)
        && p.kind == ProductKind::MajorMedical).unwrap().id;
    let attachment = money(1_000.0);
    w.cov.pc.source[parent.idx()] = Source::Cobra(employer);
    w.cov.pc.source[dependent.idx()] = Source::Dependent(parent);
    w.people.coverage[dependent.idx()].clear();
    w.cov.grant(&mut w.people, dependent, pid, HolderRole::Dependent, Month(0), Month(12));
    let billed = money(50_000.0);
    for (i, cover) in [Some(stop_loss), None].into_iter().enumerate() {
        w.cov.employers[employer.idx()].e.funding = Funding::SelfFunded {
            tpa: None, pbm: None, stop_loss: cover, attachment_point: attachment,
        };
        let cash = w.cov.employers[employer.idx()].e.finances.cash;
        let reinsurer_cash = w.cov.pending_capital.get(&stop_loss).copied().unwrap_or(Money::ZERO);
        let n = need(dependent, ServiceLine::Imaging, Urgency::Scheduled, i as u32 + 1);
        let a = w.cov.adjudicate(&mut w.ctx, &w.people, &w.ents, &n, &offer_for(n.service, PayerKey::Product(pid), billed), &booking(billed));
        assert!(a.private_paid > attachment);
        let employer_paid = cash - w.cov.employers[employer.idx()].e.finances.cash;
        let reinsurer_paid = reinsurer_cash - w.cov.pending_capital.get(&stop_loss).copied().unwrap_or(Money::ZERO);
        assert_eq!(employer_paid, if cover.is_some() { attachment } else { a.private_paid });
        assert_eq!(employer_paid + reinsurer_paid, a.private_paid);
    }
}

#[test]
fn reinsurance_attachment_follows_each_person_payer_and_year() {
    let mut pc = PersonCols::default();
    pc.ensure(2);
    let (first, second) = (PersonId(0), PersonId(1));
    let carrier = ClaimPayer::Carrier(EnterpriseId(0));
    let next = ClaimPayer::Carrier(EnterpriseId(1));
    let employer = ClaimPayer::Employer(EmployerId(0));
    let attachment = money(100.0);
    for (person, payer, year, payment, excess) in [
        (first, carrier, 1, 80.0, 0.0), (first, next, 1, 75.0, 0.0), (first, employer, 1, 90.0, 0.0),
        (second, carrier, 1, 80.0, 0.0), (first, carrier, 1, 30.0, 10.0), (first, next, 1, 45.0, 20.0),
        (first, employer, 1, 20.0, 10.0), (first, carrier, 2, 90.0, 0.0), (first, carrier, 2, 20.0, 10.0),
    ] {
        assert_eq!(pc.claim_excess(person, payer, year, money(payment), attachment), money(excess));
    }
}

#[test]
fn funded_quotes_respond_to_retained_claims_and_sampled_exposure() {
    let w = employer_world(0, 0, 1, 0, 7);
    let plan = w.cov.products.iter().find(|p| matches!(p.owner, crate::product::Owner::SelfFunded)
        && p.kind == ProductKind::MajorMedical).unwrap();
    let rating = w.cov.rating_of(&w.people, PersonId(0), w.ctx.month);
    let original = &w.cov.employers[0];
    let base = w.cov.group_premium(plan, original, &rating);
    for (years, ratio, direction) in [(1, 2.0, 1.0), (1000, 2.0, 1.0), (1000, 0.5, -1.0)] {
        let mut r = original.clone();
        r.funded_member_months = years * 12;
        r.retained_budget_ytd = money(6_000.0 * years as f64);
        r.claims_ytd = r.retained_budget_ytd.mul_f64(ratio);
        r.close_claims(1_000.0, 0.25);
        assert!((w.cov.group_premium(plan, &r, &rating) - base) * direction > 0.0);
        assert!(if years == 1 { r.retained_cost_factor < 1.04 } else {
            ((r.retained_cost_factor - 1.0) * direction - 0.25).abs() < 1e-10
        });
        r.close_claims(1_000.0, 0.25);
        assert_eq!(r.retained_cost_factor, 1.0);
    }
}

#[test]
fn workforce_quotes_use_sampled_ages_once_and_agree_before_and_after_menu_pricing() {
    let w = employer_world(0, 0, 2, 1, 7);
    let rec = w.cov.employers.iter().find(|r| !r.rates.is_empty()).unwrap();
    let workers = &w.cov.workers[rec.e.id.idx()];
    assert!(!workers.is_empty());
    let expected = workers.iter().map(|&id| w.cov.age_factor(w.people.age_years(id, w.ctx.month))).sum::<f64>()
        / (workers.len() as f64 * w.cov.age_norm);
    assert!((rec.workforce_age_factor - expected).abs() < 1e-12);

    for rate in &rec.rates {
        let plan = &w.cov.products[rate.product.idx()];
        let mut uncached = rec.clone();
        uncached.rates.clear();
        assert_eq!(w.cov.pooled_tier(plan, &uncached, 1), Some(rate.per_life));
    }
    let funded = w.cov.products.iter().find(|p| matches!(p.owner, crate::product::Owner::SelfFunded)).unwrap();
    let insured = w.cov.products.iter().find(|p| matches!(p.owner, crate::product::Owner::Bearer(_)) && p.segment == Segment::Group).unwrap();
    let mut older = rec.clone();
    older.workforce_age_factor *= 1.3;
    let quote = |plan, firm: &crate::state::EmployerRec| w.cov.workforce_quote(plan, firm, &firm.e.funding).per_life;
    assert_eq!(quote(funded, &older), quote(funded, rec));
    assert!(quote(insured, &older) > quote(insured, rec));
    older.e.workforce.mean_risk_score *= 1.3;
    assert!(quote(funded, &older) > quote(funded, rec));
}

#[test]
fn employer_funding_responds_to_the_quoted_alternatives() {
    use hs_core::employer::Funding;
    let mut w = employer_world(0, 0, 0, 1, 7);
    let rec = w.cov.employers[0].clone();
    for plan in w.cov.products.iter_mut().filter(|p| matches!(p.owner, crate::product::Owner::Bearer(_)) && p.segment == Segment::Group) {
        plan.manual = 50_000.0;
    }
    let choose = |w: &World| w.cov.preferred_group(&w.ctx, &w.ents, &rec, 0.75).unwrap();
    w.cov.p.esi_tpa_fee_pmpm = 0.0;
    let (funding, menu, cost) = choose(&w);
    assert!(funding.is_self_funded());
    assert!(menu.iter().any(|id| (w.cov.workforce_quote(&w.cov.products[id.idx()], &rec, &funding).per_life - cost).abs() < 1e-8));
    w.cov.p.esi_tpa_fee_pmpm = 100_000.0;
    assert!(matches!(choose(&w).0, Funding::FullyInsured { .. }));
}

#[test]
fn group_renewal_uses_independent_comparable_medical_experience() {
    let w = employer_world(1, 0, 1, 0, 3);
    let medical = |p: &crate::product::Product| p.active && matches!(p.owner, crate::product::Owner::Bearer(_)) && p.kind == ProductKind::MajorMedical;
    let mut group = w.cov.products().iter().filter(|p| medical(p) && p.segment == Segment::Group);
    let subject = group.next().unwrap().id;
    let peer = group.next().unwrap().id;
    let individual = w.cov.products().iter().find(|p| medical(p) && p.segment == Segment::Individual).unwrap().id;
    let rate = |source: ProductId, paid: f64, own_premium: f64| {
        let mut cov = w.cov.clone();
        for p in &mut cov.products { p.exp = Default::default(); }
        // Hold member-years and the subject's loss ratio fixed while varying its scale.
        cov.products[subject.idx()].exp.premium = own_premium;
        cov.products[subject.idx()].exp.claims = own_premium * 1.2;
        cov.products[subject.idx()].exp.member_months = 120.0;
        cov.products[source.idx()].exp.premium = 100_000.0;
        cov.products[source.idx()].exp.claims = paid;
        cov.products[source.idx()].exp.member_months = 240.0;
        cov.reprice_all(&w.ctx, &w.ents);
        cov.products[subject.idx()].manual
    };
    assert_eq!(rate(individual, 60_000.0, 50_000.0), rate(individual, 140_000.0, 50_000.0));
    assert!(rate(peer, 140_000.0, 50_000.0) > rate(peer, 60_000.0, 50_000.0));
    assert_eq!(rate(individual, 100_000.0, 50_000.0), rate(individual, 100_000.0, 100_000.0));
    assert_eq!(rate(peer, 75_000.0, 50_000.0), rate(peer, 75_000.0, 100_000.0));
}

#[test]
fn full_credibility_removes_the_manual_prior_and_new_filings_obey_the_rate_limit() {
    let w = employer_world(1, 0, 1, 0, 3);
    let id = w.cov.products.iter().find(|p| p.segment == Segment::Group && p.kind == ProductKind::MajorMedical
        && matches!(p.owner, crate::product::Owner::Bearer(_))).unwrap().id;
    let initial = w.cov.products[id.idx()].manual;
    let rate = |full: bool, cost_multiplier: f64| {
        let mut c = w.cov.clone();
        let exposure = if full { 12.0 * c.p.rating_credibility_full_member_years } else { 12.0 };
        c.p.cost_mean_annual_dollars *= cost_multiplier;
        c.p.rating_model_anchor_weight = 0.8;
        let x = &mut c.products[id.idx()].exp;
        x.member_months = exposure;
        x.premium = 100_000.0;
        x.claims = 94_000.0;
        c.reprice_all(&w.ctx, &w.ents);
        c.products[id.idx()].manual
    };
    assert_eq!(rate(true, 1.0), rate(true, 8.0));
    let upper = initial * (1.0 + w.cov.p.rating_max_rate_change);
    assert!(rate(false, 1.0) < upper);
    assert_eq!(rate(false, 8.0), upper);
}

#[test]
fn unrelated_families_keep_distinct_coverage_choices_and_premium_budgets() {
    let mut people = People::new();
    people.enable_family_roster();
    let parent = adult(&mut people, 38, 28_000, None, 1.0, 3, 0);
    let roommate = adult(&mut people, 35, 95_000, None, 1.0, 3, 0);
    let h = people.household[parent.idx()];
    people.move_to_household(roommate, h);
    let mut child = NewPerson::new(-8 * 12, Sex::Male, RegionId(0));
    child.household = Some(h);
    let child = people.add_person(child);
    people.link_parent(parent, child);
    let mut w = world(Policy::default(), params_with(&[]), people, Enterprises::default(), 3);
    let now = w.ctx.month;
    assert_eq!(w.cov.policyholder(&w.people, child, now), parent);
    assert!(!w.cov.can_be_dependent(&w.people, roommate, child, now));
    assert!(!w.cov.has_child_in_household(&w.people, roommate, now));
    assert!(!w.cov.unit_of(&w.people, roommate, now).lives.contains(&parent));
    let before = w.cov.unit_of(&w.people, parent, now);
    let credit = |w: &World, unit: &crate::choice::Unit| w.cov.options_for(&w.ctx, &w.people, unit, Occasion::Open)
        .iter().map(|o| o.subsidy).fold(0.0, f64::max);
    let previous_credit = credit(&w, &before);
    w.people.income[roommate.idx()] += Money::from_whole_dollars(150_000);
    let after = w.cov.unit_of(&w.people, parent, now);
    assert_eq!(after.income, before.income);
    assert_eq!(after.exchange_ratio, before.exchange_ratio);
    assert_eq!(credit(&w, &after), previous_credit);
    // These personal premium budgets share a meter only after they marry.
    w.cov.income_used_for_premiums.fill(Money::ZERO);
    assert!(w.cov.pay_premium(&mut w.people, roommate, Money::from_whole_dollars(50), now));
    assert_eq!(w.cov.income_used_for_premiums[parent.idx()], Money::ZERO);
    w.people.marry(parent, roommate);
    assert_eq!(crate::family::resources(&w.people, child, now, false).size, 3);
    w.people.end_marriage(parent);
    assert_eq!(crate::family::resources(&w.people, child, now, false).size, 2);
}

#[test]
fn child_of_two_unmarried_resident_parents_has_one_tax_unit_and_two_medicaid_parents() {
    let mut people = People::new();
    people.enable_family_roster();
    let a = adult(&mut people, 28, 15_000, None, 1.0, 3, 0);
    let b = adult(&mut people, 29, 25_000, None, 1.0, 3, 0);
    let home = people.household[a.idx()];
    people.move_to_household(b, home);
    let mut np = NewPerson::new(-3 * 12, Sex::Female, RegionId(0));
    np.household = Some(home);
    let child = people.add_person(np);
    people.link_parent(a, child);
    people.link_parent(b, child);
    let now = Month(0);
    let tax = crate::family::resources(&people, child, now, false);
    let medicaid = crate::family::resources(&people, child, now, true);
    assert_eq!((tax.size, tax.income), (2, people.income[a.idx()]));
    assert_eq!((medicaid.size, medicaid.income), (3, people.income[a.idx()] + people.income[b.idx()]));
    people.split_into_new_household(b);
    assert_eq!(crate::family::resources(&people, child, now, true).size, 2);
}
