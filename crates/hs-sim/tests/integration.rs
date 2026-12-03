//! End-to-end checks of the whole simulation on small worlds.

use hs_core::care::HealthModel;
use hs_core::decide::{Action, CareChoice, DecisionRequest, DecisionResponse, FnDecider};
use hs_core::metrics::RunResult;
use hs_core::policy::{Policy, PolicyTimeline};
use hs_core::scenario::{ActorKind, ParamSchedule, Scenario};
use hs_sim::{SimOptions, World, default_params_dir, load_params, run_one, run_scenario};
use std::sync::Arc;

fn params() -> hs_core::params::ParamSet {
    load_params(default_params_dir()).expect("params load")
}

fn small(name: &str, policy: Policy) -> Scenario {
    Scenario {
        name: name.into(),
        population_size: 1500,
        years: 2,
        warmup_years: 1,
        runs: 2,
        start_year: Some(2019),
        policy: PolicyTimeline::constant(policy),
        life_history_sample: 20,
        ..Scenario::default()
    }
}

fn json(r: &RunResult) -> String {
    serde_json::to_string(r).unwrap()
}

#[test]
fn same_scenario_same_results() {
    let (p, sc) = (params(), small("det", Policy::current_us()));
    let (a, _) = run_one(&sc, &p, 0, &SimOptions::default()).unwrap();
    let (b, _) = run_one(&sc, &p, 0, &SimOptions::default()).unwrap();
    assert_eq!(json(&a), json(&b));
    let (c, _) = run_one(&sc, &p, 1, &SimOptions::default()).unwrap();
    assert_ne!(json(&a), json(&c), "different runs differ");
}

#[test]
fn money_is_conserved_every_year() {
    let (p, sc) = (params(), small("money", Policy::current_us()));
    let mut w = World::new(&sc, &p, 0, &SimOptions::default()).unwrap();
    w.run_to_end();
    assert_eq!(w.flows.len(), 3, "one flow record per simulated year, warm-up included");
    for (y, f) in w.flows.iter().enumerate() {
        assert_eq!(f.residual(), 0, "year {y}: billed = written off + split");
        assert_eq!(f.collection_gaps, 0, "year {y}: every cent due was collected or recorded");
        assert!(f.billed.cents() > 0, "year {y}: care was delivered");
    }
}

#[test]
fn people_are_accounted_for() {
    let (p, sc) = (params(), small("pop", Policy::current_us()));
    let mut w = World::new(&sc, &p, 0, &SimOptions::default()).unwrap();
    w.run_months(sc.warmup_months().0);
    let dead_before = w.people.len() - w.people.alive_count();
    let (alive_before, len_before) = (w.people.alive_count(), w.people.len());
    w.run_to_end();
    let dead_after = w.people.len() - w.people.alive_count();
    let (alive_end, len_end) = (w.people.alive_count(), w.people.len());
    let born = len_end - len_before;
    let died = dead_after - dead_before;
    assert_eq!(alive_before + born - died, alive_end, "start + births - deaths = end");
    let r = w.finish();
    let reported: u64 = r.years.iter().map(|y| y.deaths_total).sum();
    assert_eq!(reported as usize, died, "reported deaths match the people who died while measured");
    assert_eq!(r.years.last().unwrap().population as usize, alive_end);
}

#[test]
fn common_random_numbers_across_scenarios() {
    let p = params();
    let a = small("a", Policy::current_us());
    let b = small("b", Policy::single_payer());
    let (mut wa, mut wb) = (World::new(&a, &p, 0, &SimOptions::default()).unwrap(), World::new(&b, &p, 0, &SimOptions::default()).unwrap());
    assert_eq!(wa.people.len(), wb.people.len());
    assert_eq!(format!("{:?}", wa.people.birth_month), format!("{:?}", wb.people.birth_month), "same people");
    assert_eq!(format!("{:?}", wa.people.region), format!("{:?}", wb.people.region));
    // The first month's illnesses and accidents do not depend on the system.
    let na = wa.health.step_month(&mut wa.ctx, &mut wa.people);
    let nb = wb.health.step_month(&mut wb.ctx, &mut wb.people);
    assert!(!na.is_empty());
    assert_eq!(format!("{na:?}"), format!("{nb:?}"), "same needs in month 0");
}

#[test]
fn macro_path_is_shared_between_scenarios() {
    let p = params();
    let mk = |name: &str, pol: Policy| {
        let mut s = small(name, pol);
        s.macro_spec.mode = hs_core::macroecon::MacroMode::Stochastic { params: Default::default() };
        s
    };
    let a = hs_sim::macro_path::realize(&mk("a", Policy::current_us()), 0, &Arc::new(p.clone())).unwrap();
    let b = hs_sim::macro_path::realize(&mk("b", Policy::single_payer()), 0, &Arc::new(p.clone())).unwrap();
    for m in 0..36 {
        let (x, y) = (a.state_at(hs_core::units::Month(m)), b.state_at(hs_core::units::Month(m)));
        assert_eq!(x.unemployment_rate, y.unemployment_rate);
        assert_eq!(x.equity_return, y.equity_return);
    }
}

#[test]
fn fork_then_run_equals_straight_run() {
    let (p, sc) = (params(), small("fork", Policy::current_us()));
    let (straight, _) = run_one(&sc, &p, 0, &SimOptions::default()).unwrap();
    let mut w = World::new(&sc, &p, 0, &SimOptions::default()).unwrap();
    w.run_months(17);
    let mut f = w.fork();
    w.run_to_end();
    f.run_to_end();
    let (a, b) = (w.finish(), f.finish());
    assert_eq!(json(&a), json(&b), "the fork and the original agree");
    assert_eq!(json(&a), json(&straight), "forking changes nothing");
}

#[test]
fn a_fork_with_another_policy_diverges() {
    let (p, sc) = (params(), small("fork2", Policy::current_us()));
    let mut w = World::new(&sc, &p, 0, &SimOptions::default()).unwrap();
    w.run_months(sc.warmup_months().0);
    let mut f = w.fork();
    f.set_policy_timeline(PolicyTimeline::constant(Policy::single_payer()));
    w.run_to_end();
    f.run_to_end();
    let (a, b) = (w.finish(), f.finish());
    let (ua, ub) = (a.years.last().unwrap().uninsured_rate, b.years.last().unwrap().uninsured_rate);
    assert!(ub < ua, "single payer insures more people: {ua} vs {ub}");
}

#[test]
fn wages_persist_for_people_who_keep_working() {
    let (p, sc) = (params(), small("wages", Policy::current_us()));
    let mut w = World::new(&sc, &p, 0, &SimOptions::default()).unwrap();
    let share = |w: &World| {
        let (mut n, mut k) = (0, 0);
        for id in w.people.alive_ids().filter(|i| w.people.employment[i.idx()].is_employed() && w.people.hours_per_week[i.idx()] >= 35) {
            n += 1;
            k += (w.people.wage_annual[id.idx()].cents() > 0) as u32;
        }
        k as f64 / n.max(1) as f64
    };
    assert!(share(&w) > 0.99);
    w.run_months(30);
    assert!(share(&w) > 0.99, "full-time workers still earn after 30 months: {}", share(&w));
}

#[test]
fn dated_parameter_changes_reach_the_components() {
    let p = params();
    let mut sc = small("sched", Policy::current_us());
    sc.param_schedule = vec![ParamSchedule { key: "coverage.aca.enhanced_subsidies".into(), values: [("2019".to_string(), 1.0)].into() }];
    let mut w = World::new(&sc, &p, 0, &SimOptions::default()).unwrap();
    assert_eq!(w.ctx.params.get("coverage.aca.enhanced_subsidies"), 0.0);
    w.run_months(11); // month 12 is January 2019 (start_year 2019, one warm-up year)
    assert_eq!(w.ctx.params.get("coverage.aca.enhanced_subsidies"), 0.0);
    w.run_months(2);
    assert_eq!(w.ctx.params.get("coverage.aca.enhanced_subsidies"), 1.0, "from January 2019 (month 12)");
    sc.param_schedule[0].key = "no.such.param".into();
    assert!(World::new(&sc, &p, 0, &SimOptions::default()).is_err(), "unknown keys are refused up front");
}

#[test]
fn an_outside_consumer_decider_drives_care_seeking() {
    let p = params();
    let sc = small("llm", Policy::current_us());
    let (base, _) = run_one(&sc, &p, 0, &SimOptions::default()).unwrap();
    let forgo = FnDecider(|_, req: &DecisionRequest, _| match req {
        DecisionRequest::SeekCare { need, .. } => {
            let ancillary = need.service == hs_core::care::ServiceLine::SpecialistVisit
                && need.condition == hs_health::api::condition_name(hs_core::care::ConditionCode::NONE);
            assert!(!ancillary, "a patient who declines every encounter cannot incur its professional fees");
            DecisionResponse::new(Action::Care(CareChoice::Forgo))
        }
        DecisionRequest::ChooseCoverage { .. } => DecisionResponse::new(Action::Coverage { option: 0 }),
        _ => DecisionResponse::new(Action::Choice { index: 0 }),
    });
    let opts = SimOptions { externals: vec![(ActorKind::Consumer, Arc::new(forgo), None)], ..Default::default() };
    let (r, _) = run_one(&sc, &p, 0, &opts).unwrap();
    let forgone = |r: &RunResult| r.years.iter().map(|y| y.forgone_by_urgency.iter().sum::<u64>()).sum::<u64>();
    assert!(forgone(&r) * 2 > forgone(&base) * 3, "a decider that never seeks care forgoes far more (over 1.5 times): {} vs {}", forgone(&r), forgone(&base));
}

#[test]
fn monte_carlo_runs_in_run_order_with_progress() {
    let (p, sc) = (params(), small("mc", Policy::current_us()));
    let seen = std::sync::atomic::AtomicU32::new(0);
    let progress = |_: u32, _: f32| {
        seen.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        true
    };
    let (runs, _) = run_scenario(&sc, &p, &SimOptions::default(), &progress).unwrap();
    assert_eq!(runs.iter().map(|r| r.run_index).collect::<Vec<_>>(), vec![0, 1]);
    assert!(seen.load(std::sync::atomic::Ordering::Relaxed) >= 2 * 36);
    let cancel = |_: u32, f: f32| f < 0.2;
    assert!(run_scenario(&sc, &p, &SimOptions::default(), &cancel).is_err());
}

#[test]
fn the_scenario_library_loads_and_is_described() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scenarios");
    let mut n = 0;
    for entry in walk(&dir) {
        let s = Scenario::load(&entry).unwrap_or_else(|e| panic!("{}: {e}", entry.display()));
        assert!(s.description.len() > 30, "{} needs a description", entry.display());
        s.param_events().unwrap();
        n += 1;
    }
    assert!(n >= 11, "{n} scenarios");
}

fn walk(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut out = vec![];
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            out.extend(walk(&p));
        } else if p.extension().is_some_and(|x| x == "toml") {
            out.push(p);
        }
    }
    out
}

#[test]
fn regions_follow_the_sample_size() {
    let at = |n: u32, regions: u8| {
        let mut s = small("r", Policy::current_us());
        s.population_size = n;
        s.regions = regions;
        hs_sim::effective_regions(&s)
    };
    assert_eq!(at(1_500, 20), 3, "never fewer than the three classes");
    assert_eq!(at(20_000, 20), 4);
    assert_eq!(at(100_000, 20), 20);
    assert_eq!(at(1_000_000, 20), 20, "never more than the scenario asks for");
    assert_eq!(at(100_000, 2), 2);
}

/// Per-person spending should not depend on how many people are simulated. Slow (a 20,000-person world); run with
/// `cargo test -p hs-sim --test integration -- --ignored` once the capacity and need-rate fixes have landed.
#[test]
#[ignore = "needs the capacity and need-rate fixes; slow"]
fn per_person_spending_does_not_depend_on_sample_size() {
    let p = params();
    let spend = |n: u32| {
        let mut sc = small("scale", Policy::current_us());
        sc.population_size = n;
        sc.runs = 1;
        let (r, _) = run_one(&sc, &p, 0, &SimOptions::default()).unwrap();
        r.years.last().unwrap().spending_per_capita.dollars()
    };
    let (a, b, c) = (spend(3_000), spend(10_000), spend(20_000));
    for (x, y) in [(a, b), (b, c)] {
        assert!((x / y - 1.0).abs() < 0.25, "spending per person {a:.0} / {b:.0} / {c:.0} differs by more than the noise");
    }
}

#[test]
fn year_end_extras_are_consistent() {
    let (p, sc) = (params(), small("extras", Policy::current_us()));
    let (r, _) = run_one(&sc, &p, 0, &SimOptions::default()).unwrap();
    for y in &r.years {
        let e = |k: &str| *y.extras.get(k).unwrap_or_else(|| panic!("missing extra {k}"));
        // Coverage by source: shares in [0, 1], the insured share matches the uninsured rate, sources overlap.
        assert!((e("cov.insured") - (1.0 - y.uninsured_rate)).abs() < 1e-9);
        let sum = e("cov.employer") + e("cov.medicaid") + e("cov.medicare") + e("cov.direct") + e("cov.other_public");
        assert!(sum >= e("cov.insured") - 1e-9 && (sum - e("cov.insured") - 0.0) <= e("cov.multi") * 4.0 + 1e-9);
        assert!(e("cov.marketplace") <= e("cov.direct") + 1e-12);
        for k in ["unins.age_0_18", "unins.age_19_64", "unins.age_65_plus", "unins.fpl_lt100", "unins.fpl_ge400"] {
            assert!((0.0..=1.0).contains(&e(k)), "{k}");
        }
        // Spending concentration is ordered and the public programs add up to the public payer.
        assert!(e("spend.top1") <= e("spend.top5") && e("spend.top5") <= e("spend.top10") && e("spend.top10") <= 1.0);
        assert!(e("spend.bottom50") <= 0.5 + 1e-9);
        let public = e("pay.medicare") + e("pay.medicaid") + e("pay.other_public");
        assert!((public - y.spending_by_payer.public.dollars()).abs() <= 0.001 * public.max(1.0), "{public} vs {}", y.spending_by_payer.public.dollars());
        assert!(e("esi.offer_overall") > 0.0 && e("price.private_to_medicare_hospital") > 0.0);
        // The benchmark is zero when no silver plan is on sale (insurers can leave a 1,500-person market).
        assert!(e("mkt.benchmark_monthly") >= 0.0);
    }
}

#[test]
fn immigration_adds_people_at_the_set_rate_in_every_scenario() {
    let p = params();
    let arrived = |name: &str, policy: Policy, ps: &hs_core::params::ParamSet| {
        let mut sc = small(name, policy);
        sc.population_size = 4000;
        sc.years = 3;
        let mut w = World::new(&sc, ps, 0, &SimOptions::default()).unwrap();
        let n0 = w.people.alive_count();
        w.run_to_end();
        (w.immigration.arrived, n0, w.people.alive_count(), w.finish())
    };
    let (a, n0, alive, r) = arrived("imm_a", Policy::current_us(), &p);
    let (b, ..) = arrived("imm_b", Policy::single_payer(), &p);
    assert_eq!(a, b, "arrivals come from scenario-invariant streams");
    let years = 4.0; // one warm-up year and three measured
    let expected = 0.0027 * n0 as f64 * years;
    assert!((a as f64 - expected).abs() < 5.0 * expected.sqrt() + 3.0, "{a} arrivals, expected about {expected:.0}");
    assert!(alive > 0 && r.years.iter().map(|y| y.extras["pop.immigrants"]).sum::<f64>() > 0.0, "arrivals are reported in the year extras");
    let none = p.with_overrides(&std::collections::BTreeMap::from([("population.immigration.annual_rate".to_string(), 0.0)])).unwrap();
    let (z, ..) = arrived("imm_z", Policy::current_us(), &none);
    assert_eq!(z, 0, "a zero rate closes the population");
}
