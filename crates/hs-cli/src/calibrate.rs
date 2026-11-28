//! Calibration targets: reading `calibration/targets_*.toml`, computing the simulated value of each
//! metric (YearMetrics fields and the `derived:` metrics), and the report.

use hs_core::metrics::{AgeBand, RunResult, Summary};
use serde::Deserialize;
use std::collections::BTreeMap;

/// One `[[target]]` of a targets file.
#[derive(Clone, Debug, Deserialize)]
pub struct Target {
    pub id: String,
    pub metric: String,
    pub year: i32,
    pub value: f64,
    #[serde(default)]
    pub low: Option<f64>,
    #[serde(default)]
    pub high: Option<f64>,
    /// Relative pass band around `value`.
    #[serde(default)]
    pub tolerance: Option<f64>,
    /// Absolute pass band (rates near zero, changes).
    #[serde(default)]
    pub abs_tolerance: Option<f64>,
    #[serde(default)]
    pub source: String,
}

#[derive(Deserialize)]
struct TargetFile {
    #[serde(default)]
    target: Vec<Target>,
}

/// Read the targets of a file.
pub fn load_targets(path: &str) -> Result<Vec<Target>, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
    toml::from_str::<TargetFile>(&text).map(|f| f.target).map_err(|e| format!("{path}: {e}"))
}

/// The `derived:` metrics the runner computes, with their definitions (shown by `calibrate --help`).
pub const DERIVED: &[(&str, &str)] = &[
    ("nhe_per_capita_usd", "(spending_total + admin_costs.total) / population, dollars; public health spending is not modelled"),
    ("phc_share_out_of_pocket", "spending_by_payer.out_of_pocket / spending_total"),
    ("phc_share_private_insurance", "spending_by_payer.private_insurance / spending_total"),
    ("phc_share_public_total", "spending_by_payer.public / spending_total"),
    ("phc_share_other_third_party", "(charity + uncompensated) / spending_total"),
    ("insurer_admin_share_of_nhe", "admin_costs.insurer_admin / (spending_total + admin_costs.total)"),
    ("medical_bankruptcies_per_100k", "medical_bankruptcies / population * 100000"),
    ("crude_death_rate_per_100k", "deaths_total / population * 100000"),
    ("deaths_ratio_to_2019", "deaths per person in the year / deaths per person in 2019 (same run)"),
    ("uninsured_rate_change_vs_2019", "uninsured_rate(year) - uninsured_rate(2019), same run"),
    ("uninsured_rate_age_0_18", "1 - coverage_rate of the age 0-17 group, averaged over the whole measured period (not per year)"),
    ("uninsured_rate_age_65_plus", "people-weighted 1 - coverage_rate of the age 65-74 and 75+ groups, over the whole measured period"),
    ("medical_debt_collections_outstanding_usd_per_capita", "medical_debt_outstanding / population, dollars (all medical debt, not only debt in collections)"),
    ("nhe_growth_rate", "growth of (spending_total + admin_costs.total) from the previous year"),
    ("self_funded_share_of_covered_workers", "self_funded_worker_share: covered workers in self-funded plans / covered workers"),
];

/// `YearMetrics` money fields are cents in targets; `scalars()` reports dollars.
const CENTS: &[&str] = &["spending_per_capita", "spending_total", "premiums_collected", "medical_debt_outstanding"];

fn alias(metric: &str) -> &str {
    match metric {
        "avg_unemployment_rate" => "macro.unemployment_rate",
        m => m,
    }
}

/// The simulated value of `metric` in measured year `y` of one run, or `None` if it cannot be computed.
pub fn value_of(r: &RunResult, metric: &str, y: usize, y2019: Option<usize>) -> Option<f64> {
    let ym = r.years.get(y)?;
    let pop = ym.population.max(1) as f64;
    let share = |x: hs_core::units::Money| x.dollars() / ym.spending_total.dollars().max(1e-9);
    let nhe = |m: &hs_core::metrics::YearMetrics| m.spending_total.dollars() + m.admin_costs.total().dollars();
    let Some(name) = metric.strip_prefix("derived:") else {
        let key = alias(metric);
        let v = ym.scalars().into_iter().find(|(k, _)| k == key)?.1;
        return Some(if CENTS.contains(&metric) { v * 100.0 } else { v });
    };
    let group_unins = |bands: &[AgeBand]| -> Option<f64> {
        let (mut n, mut u) = (0.0, 0.0);
        for g in r.groups.iter().filter(|g| g.spec.income_quintile.is_none() && g.spec.risk_band.is_none() && g.spec.employer_size.is_none() && g.spec.flag.is_none()) {
            if g.spec.age_band.is_some_and(|b| bands.contains(&b)) {
                n += g.people as f64;
                u += g.people as f64 * (1.0 - g.coverage_rate);
            }
        }
        (n > 0.0).then(|| u / n)
    };
    match name {
        "nhe_per_capita_usd" => Some(nhe(ym) / pop),
        "phc_share_out_of_pocket" => Some(share(ym.spending_by_payer.out_of_pocket)),
        "phc_share_private_insurance" => Some(share(ym.spending_by_payer.private_insurance)),
        "phc_share_public_total" => Some(share(ym.spending_by_payer.public)),
        "phc_share_other_third_party" => Some(share(ym.spending_by_payer.charity + ym.spending_by_payer.uncompensated)),
        "insurer_admin_share_of_nhe" => Some(ym.admin_costs.insurer_admin.dollars() / nhe(ym).max(1e-9)),
        "medical_bankruptcies_per_100k" => Some(ym.medical_bankruptcies as f64 / pop * 1e5),
        "crude_death_rate_per_100k" => Some(ym.deaths_total as f64 / pop * 1e5),
        "deaths_ratio_to_2019" => {
            let b = r.years.get(y2019?)?;
            Some((ym.deaths_total as f64 / pop) / (b.deaths_total as f64 / b.population.max(1) as f64).max(1e-12))
        }
        "uninsured_rate_change_vs_2019" => Some(ym.uninsured_rate - r.years.get(y2019?)?.uninsured_rate),
        "uninsured_rate_age_0_18" => group_unins(&[AgeBand::Child]),
        "uninsured_rate_age_65_plus" => group_unins(&[AgeBand::YoungOld, AgeBand::Old]),
        "medical_debt_collections_outstanding_usd_per_capita" => Some(ym.medical_debt_outstanding.dollars() / pop),
        "nhe_growth_rate" => {
            let p = r.years.get(y.checked_sub(1)?)?;
            Some(nhe(ym) / nhe(p).max(1e-9) - 1.0)
        }
        "self_funded_share_of_covered_workers" => Some(ym.self_funded_worker_share),
        _ => None,
    }
}

/// How one target fared.
pub struct Outcome {
    pub target: Target,
    /// Mean over runs; `None` = not computed.
    pub sim: Option<f64>,
    pub spread: Option<Summary>,
    pub pass: Option<bool>,
    pub reason: String,
}

/// Evaluate targets against runs (a scenario's results). `start_year` maps calendar years to measured years.
pub fn evaluate(targets: &[Target], runs: &[RunResult], start_year: Option<i32>) -> Vec<Outcome> {
    targets
        .iter()
        .map(|t| {
            let skip = |reason: &str| Outcome { target: t.clone(), sim: None, spread: None, pass: None, reason: reason.into() };
            let Some(sy) = start_year else { return skip("the scenario has no start_year") };
            let y = t.year - sy;
            if y < 0 || runs.first().is_none_or(|r| y as usize >= r.years.len()) {
                return skip("year outside the measured years");
            }
            let y2019 = (2019 - sy >= 0).then_some((2019 - sy) as usize);
            let vals: Vec<f64> = runs.iter().filter_map(|r| value_of(r, &t.metric, y as usize, y2019)).collect();
            let Some(spread) = Summary::from_samples(&vals) else {
                return skip(if t.metric.starts_with("derived:") { "derived metric not computable from the model's output" } else { "unknown metric" });
            };
            let sim = spread.mean;
            let rel = t.tolerance.map(|tol| (sim - t.value).abs() <= tol * t.value.abs());
            let abs = t.abs_tolerance.map(|tol| (sim - t.value).abs() <= tol);
            let in_band = match (t.low, t.high) {
                (Some(l), Some(h)) => Some(sim >= l.min(h) && sim <= h.max(l)),
                _ => None,
            };
            let pass = [rel, abs, in_band].into_iter().flatten().any(|b| b);
            Outcome { target: t.clone(), sim: Some(sim), spread: Some(spread), pass: Some(pass), reason: String::new() }
        })
        .collect()
}

fn fmt(x: f64) -> String {
    if x.abs() >= 1000.0 { format!("{x:.0}") } else if x.abs() >= 10.0 { format!("{x:.1}") } else { format!("{x:.4}") }
}

/// The markdown report.
pub fn report(scenario: &str, runs: usize, people: u32, outcomes: &[Outcome], date: &str) -> String {
    let computed = outcomes.iter().filter(|o| o.sim.is_some()).count();
    let passed = outcomes.iter().filter(|o| o.pass == Some(true)).count();
    let mut s = format!("# Calibration report {date}\n\nScenario `{scenario}`, {runs} runs of {people} people. {passed} of {computed} computed targets pass; {} not computed.\n\nA target passes when the mean over runs is within its `tolerance` (relative) or `abs_tolerance`, or inside `[low, high]`.\n\n", outcomes.len() - computed);
    s.push_str("| id | metric | year | target | band | simulated (mean) | p5 to p95 | result |\n|---|---|---|---|---|---|---|---|\n");
    for o in outcomes {
        let t = &o.target;
        let band = match (t.low, t.high) {
            (Some(l), Some(h)) => format!("{} to {}", fmt(l), fmt(h)),
            _ => String::new(),
        };
        let (sim, spread, res) = match (o.sim, o.spread, o.pass) {
            (Some(m), Some(sp), Some(p)) => (fmt(m), format!("{} to {}", fmt(sp.p5), fmt(sp.p95)), if p { "pass".to_string() } else { "FAIL".to_string() }),
            _ => ("not computed".into(), String::new(), format!("not computed ({})", o.reason)),
        };
        s.push_str(&format!("| {} | {} | {} | {} | {} | {} | {} | {} |\n", t.id, t.metric, t.year, fmt(t.value), band, sim, spread, res));
    }
    s.push_str("\nSources:\n\n");
    for o in outcomes {
        s.push_str(&format!("* `{}`: {}\n", o.target.id, o.target.source));
    }
    let mut by: BTreeMap<&str, usize> = BTreeMap::new();
    for o in outcomes.iter().filter(|o| o.sim.is_none()) {
        *by.entry(o.reason.as_str()).or_default() += 1;
    }
    if !by.is_empty() {
        s.push_str("\nNot computed, by reason:\n\n");
        for (r, n) in by {
            s.push_str(&format!("* {n}: {r}\n"));
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target(metric: &str, value: f64, tol: Option<f64>, abs: Option<f64>, band: Option<(f64, f64)>) -> Target {
        Target { id: "t".into(), metric: metric.into(), year: 2019, value, low: band.map(|b| b.0), high: band.map(|b| b.1), tolerance: tol, abs_tolerance: abs, source: String::new(), }
    }

    fn run(unins: f64, spend_dollars: i64) -> RunResult {
        let mut y = hs_core::metrics::YearMetrics::new(0);
        y.population = 1000;
        y.uninsured_rate = unins;
        y.spending_per_capita = hs_core::units::Money::from_whole_dollars(spend_dollars);
        y.spending_total = hs_core::units::Money::from_whole_dollars(spend_dollars * 1000);
        RunResult { scenario_name: "s".into(), run_index: 0, seed: 1, years: vec![y], groups: vec![], life_histories: vec![], market_history: Default::default(), calibration: None }
    }

    #[test]
    fn tolerance_and_band_rules() {
        let r = vec![run(0.10, 9000)];
        let t = vec![
            target("uninsured_rate", 0.092, Some(0.05), None, None),
            target("uninsured_rate", 0.092, None, Some(0.01), None),
            target("uninsured_rate", 0.05, Some(0.05), None, Some((0.09, 0.11))),
            target("spending_per_capita", 967_600.0, Some(0.08), None, None),
            target("derived:no_such_thing", 1.0, Some(0.1), None, None),
        ];
        let o = evaluate(&t, &r, Some(2019));
        assert_eq!(o[0].pass, Some(false), "10% is 8.7% away from 9.2%");
        assert_eq!(o[1].pass, Some(true));
        assert_eq!(o[2].pass, Some(true), "inside [low, high]");
        assert_eq!(o[3].pass, Some(true), "$9,000 is 900,000 cents, 7% under the target, inside the 8% band");
        assert!(o[4].sim.is_none());
    }

    #[test]
    fn no_start_year_is_not_computed() {
        let o = evaluate(&[target("uninsured_rate", 0.1, Some(0.1), None, None)], &[run(0.1, 1)], None);
        assert!(o[0].sim.is_none());
    }

    #[test]
    fn targets_files_parse() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../calibration");
        for f in ["targets_2019.toml", "targets_2020_2023.toml"] {
            let t = load_targets(dir.join(f).to_str().unwrap()).unwrap();
            assert!(t.len() > 50, "{f}: {}", t.len());
        }
    }
}
