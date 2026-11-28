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
            let k = sample::poisson(&mut g, lam);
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
fn insolvent_provider_exits() {
    let mut w = world(Policy::default());
    w.annual();
    let id = w.first_of(ProviderType::IndependentPractice).expect("a practice");
    w.ents.get_mut(id).capital = Money::from_whole_dollars(-50_000_000);
    w.d.provider_mut(id).unwrap().loss_years = 5;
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

#[test]
fn exp_diag() {
    for seed in [7, 8, 9] {
        let mut w = margin_world(seed);
        run_months(&mut w, 11);
        for (t, v) in margins_by_type(&w) {
            println!("seed {seed} {:>26} n {:3} median {:+.3} p10 {:+.3} p90 {:+.3} neg {:.2}", t.slug(), v.len(), median(&v), v[v.len() / 10], v[v.len() * 9 / 10], v.iter().filter(|m| **m < 0.0).count() as f64 / v.len() as f64);
        }
    }
}

#[test]
fn exp_closures() {
    let mut w = margin_world(7);
    let mut prev = (0.0, 0.0, 0.0);
    for m in 0..36 {
        run_months(&mut w, 1);
        let c = (w.ctx.sink.counter(metrics::CLOSURES), w.ctx.sink.counter(metrics::DISTRESSED_SALES), w.ctx.sink.counter(metrics::MERGERS));
        if m >= 10 && m <= 26 || c.0 > prev.0 + 2.0 {
            let mut mg = margins_by_type(&w);
            let ip = mg.remove(&ProviderType::IndependentPractice).unwrap_or_default();
            println!("month {m} providers {} closures +{} distressed +{} mergers +{} indep-practice books median {:+.3} (n {})", w.d.provider_count(), c.0 - prev.0, c.1 - prev.1, c.2 - prev.2, if ip.is_empty() { 0.0 } else { median(&ip) }, ip.len());
        }
        prev = c;
    }
}

#[test]
fn exp_hosp() {
    let mut w = margin_world(7);
    run_months(&mut w, 11);
    let mut v: Vec<(f64, String)> = vec![];
    for p in w.d.providers_iter().filter(|p| p.ptype == ProviderType::CommunityHospital) {
        let rev = p.books.revenue.dollars();
        let (mut ut, mut cw) = (0.0f64, 0.0f64);
        for s in ServiceLine::ALL.iter().copied().filter(|s| p.offers(*s)) {
            let c = p.services[s.index()].phys_cap as f64;
            ut += p.services[s.index()].year_units as f64 / (11.0 * p.services[s.index()].cap.max(1e-6) as f64) * c;
            cw += c;
        }
        let ed = &p.services[ServiceLine::Emergency.index()];
        v.push(((rev - p.books.costs().dollars()) / rev.max(1.0), format!("region {} margin {:+.2} util {:.2} rev {:.1}M labor {:.1}M cap {:.1}M nonl {:.1}M int {:.1}M admin {:.1}M baddebt {:.2}M ed_cap {:.1} ed_fill {:.2} system {:?} own {:?}", p.home.0, (rev - p.books.costs().dollars()) / rev.max(1.0), ut / cw, rev / 1e6, p.books.labor.dollars() / 1e6, p.books.capital.dollars() / 1e6, p.books.nonlabor.dollars() / 1e6, p.books.interest.dollars() / 1e6, p.books.admin.dollars() / 1e6, p.books.bad_debt.dollars() / 1e6, ed.phys_cap, crate::finance::staff_factor(&w.d, p, ServiceLine::Emergency), p.system.is_some(), p.ownership)));
    }
    v.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
    for (_, l) in v { println!("{l}"); }
}
