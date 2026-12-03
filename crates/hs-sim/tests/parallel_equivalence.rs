//! The `parallel` feature changes only how the work is scheduled, never the numbers: the results of a small
//! scenario hash to the same value with it on (rayon) and off (sequential, as in the browser). Run this file
//! both ways, `cargo test -p hs-sim --test parallel_equivalence` and the same with
//! `--no-default-features --features llm`; both must pass against the one pinned hash.

use hs_core::policy::{Policy, PolicyTimeline};
use hs_core::rng::hash_str;
use hs_core::scenario::Scenario;
use hs_sim::{SimOptions, default_params_dir, load_params, run_one, run_scenario};

/// Hash of the JSON of both runs of [`scenario`], captured with rayon on.
const GOLDEN: u64 = 12026360609985393535;

fn scenario() -> Scenario {
    Scenario {
        name: "par-eq".into(),
        population_size: 1500,
        years: 2,
        warmup_years: 1,
        runs: 2,
        start_year: Some(2019),
        policy: PolicyTimeline::constant(Policy::current_us()),
        life_history_sample: 20,
        ..Scenario::default()
    }
}

#[test]
fn monte_carlo_matches_one_run_at_a_time_and_the_pinned_hash() {
    let (p, sc) = (load_params(default_params_dir()).expect("params load"), scenario());
    let (runs, _) = run_scenario(&sc, &p, &SimOptions::default(), &|_, _| true).unwrap();
    let mut all = String::new();
    for (i, r) in runs.iter().enumerate() {
        let (one, _) = run_one(&sc, &p, i as u32, &SimOptions::default()).unwrap();
        let (a, b) = (serde_json::to_string(r).unwrap(), serde_json::to_string(&one).unwrap());
        assert_eq!(a, b, "run {i}: the pool and a single run agree");
        all.push_str(&a);
    }
    let h = hash_str(&all);
    eprintln!("hash = {h}");
    assert_eq!(h, GOLDEN, "results changed: with or without rayon they must not");
}
