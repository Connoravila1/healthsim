//! Long-run stability: a baseline run over many years must not drift or blow up.
//!
//! The five-year calibration against 2019 never sees what happens after year five, and three defects lived there:
//! chargemasters ratcheted by the inflation rate on every refresh (each entrant in a region refreshed them again),
//! so billed charges grew about 50 percent a year and spending per person reached $900,000; one cheap carrier took
//! every employer in a January and failed in the spring, leaving 40 percent of people uninsured for a year; and a
//! closed population aged and shrank. These tests run the baseline for 10 to 20 measured years and bound the paths.
//!
//! * [`path_is_stable_small`] runs by default (4,000 people, 10 years) with bounds loose enough for sampling noise.
//! * [`path_is_stable_20_years`] is the full check (20,000 people, 20 years, a few minutes in release):
//!   `cargo test --release -p hs-sim --test long_run -- --ignored`.

use hs_core::metrics::YearMetrics;
use hs_core::policy::{Policy, PolicyTimeline};
use hs_core::scenario::Scenario;
use hs_sim::{SimOptions, default_params_dir, load_params, run_one};

/// Bounds on a path of yearly metrics.
struct Bounds {
    /// Average nominal growth of spending per person, per year.
    max_mean_spending_growth: f64,
    /// Largest year-over-year change in spending per person.
    max_spending_jump: f64,
    /// Uninsured share range.
    uninsured: (f64, f64),
    /// Largest year-over-year change in the uninsured share, in points.
    max_uninsured_swing: f64,
    /// The same for the first year's change. The insurers seeded at the start are thinly capitalised and several fail in
    /// the first measured year (see KNOWN_GAPS.md); employers are re-homed and members choose again at once, but the
    /// individual market is left with fewer carriers until the next open enrollment, which lifts the year-end share.
    max_first_year_swing: f64,
    /// Largest year-over-year change in population.
    max_pop_change: f64,
    /// Largest average yearly change in population, up or down.
    max_mean_pop_change: f64,
}

fn baseline(people: u32, years: u32) -> Scenario {
    Scenario {
        name: "long_run".into(),
        population_size: people,
        years,
        warmup_years: 5,
        runs: 1,
        start_year: Some(2019),
        policy: PolicyTimeline::constant(Policy::current_us()),
        life_history_sample: 0,
        ..Scenario::default()
    }
}

fn check(years: &[YearMetrics], b: &Bounds) {
    let spend: Vec<f64> = years.iter().map(|y| y.spending_per_capita.dollars()).collect();
    let n = (spend.len() - 1) as f64;
    let mean_growth = (spend[spend.len() - 1] / spend[0]).powf(1.0 / n) - 1.0;
    assert!(mean_growth < b.max_mean_spending_growth, "spending per person grew {:.1}% a year on average: {spend:.0?}", mean_growth * 100.0);
    for (k, w) in spend.windows(2).enumerate() {
        let jump = w[1] / w[0] - 1.0;
        assert!(jump.abs() <= b.max_spending_jump, "spending per person moved {:.0}% in year {}: {spend:.0?}", jump * 100.0, k + 1);
    }
    let unins: Vec<f64> = years.iter().map(|y| y.uninsured_rate).collect();
    for (k, u) in unins.iter().enumerate() {
        assert!(*u >= b.uninsured.0 && *u <= b.uninsured.1, "uninsured share {:.3} in year {k} is outside {:?}: {unins:.3?}", u, b.uninsured);
    }
    for (k, w) in unins.windows(2).enumerate() {
        let limit = if k == 0 { b.max_first_year_swing } else { b.max_uninsured_swing };
        assert!((w[1] - w[0]).abs() <= limit, "uninsured share moved {:.1} points in year {}: {unins:.3?}", (w[1] - w[0]) * 100.0, k + 1);
    }
    let pop: Vec<f64> = years.iter().map(|y| y.population as f64).collect();
    for (k, w) in pop.windows(2).enumerate() {
        let c = w[1] / w[0] - 1.0;
        assert!(c.abs() <= b.max_pop_change, "population moved {:.2}% in year {}: {pop:.0?}", c * 100.0, k + 1);
    }
    let mean_pop = (pop[pop.len() - 1] / pop[0]).powf(1.0 / n) - 1.0;
    assert!(mean_pop.abs() <= b.max_mean_pop_change, "population changed {:.2}% a year on average: {pop:.0?}", mean_pop * 100.0);
}

fn run(people: u32, years: u32) -> Vec<YearMetrics> {
    let params = load_params(default_params_dir()).expect("params load");
    let (r, _) = run_one(&baseline(people, years), &params, 0, &SimOptions::default()).unwrap();
    assert_eq!(r.years.len(), years as usize);
    r.years
}

#[test]
fn path_is_stable_small() {
    let years = run(4_000, 10);
    check(
        &years,
        &Bounds { max_mean_spending_growth: 0.06, max_spending_jump: 0.40, uninsured: (0.03, 0.25), max_uninsured_swing: 0.08, max_first_year_swing: 0.10, max_pop_change: 0.03, max_mean_pop_change: 0.01 },
    );
}

#[test]
#[ignore = "20,000 people for 25 simulated years: a few minutes in release"]
fn path_is_stable_20_years() {
    let years = run(20_000, 20);
    check(
        &years,
        &Bounds { max_mean_spending_growth: 0.06, max_spending_jump: 0.25, uninsured: (0.05, 0.20), max_uninsured_swing: 0.04, max_first_year_swing: 0.09, max_pop_change: 0.01, max_mean_pop_change: 0.005 },
    );
}
