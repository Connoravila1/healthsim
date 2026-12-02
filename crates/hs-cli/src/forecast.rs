//! One year ahead from a dated scenario and optional observations, under explicit information assumptions.
use crate::{Opts, calibrate, load_scenario, params, policy_through, write_json};
use hs_core::macroecon::{MacroMode, MacroModel, MacroState, PathMacro};
use hs_core::metrics::{RunResult, Summary};
use hs_core::params::ParamSet;
use hs_core::scenario::Scenario;
use hs_core::units::Month;
use hs_sim::{SimOptions, World, macro_path};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

const HELP: &str = "forecast SCENARIO --origin YEAR [--information unchanged|policy|outlook|supplied|all]
  --outlook FILE        selected future monthly rates, other rates held at December levels
  --observations FILE   annual metric series, units and observed levels (default calibration/annual/us.toml)
  --observed-through YEAR  last year with released outcome observations (default origin)
  --lagged-out FILE     also save forecasts withholding the latest observation year
  --out FILE            JSON output (otherwise stdout)
  --people N --runs N --seed N --set KEY=VALUE --params DIR

Forecasts the year after the origin. Unchanged holds policy and December economic rates fixed and omits new shocks.
Policy applies the supplied next-year policy schedule with the same economic assumptions. Supplied also uses the
specified macro path and shocks. All returns every available case. The forecast uses observations through the origin.
Outlook uses specified policy and partial economic assumptions without a new shock. When an observation is missing,
the forecast advances the latest observation using past trend and historically supported simulation changes. Without an anchor the raw simulation is used. Intervals describe variation between simulation seeds. See calibration/annual/README.md.";

#[derive(Debug, Copy, Clone, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum Unit {
    Fraction,
    Dollars,
    Count,
    #[serde(rename = "per_100k")]
    Per100k,
}

impl Unit {
    // A common scale makes policy contrasts comparable across simulated and observed starting levels.
    fn change(self, from: f64, to: f64) -> Option<f64> {
        match self {
            Self::Dollars if from > 0.0 && to > 0.0 => Some((to / from).ln()),
            Self::Dollars => None,
            _ => Some(to - from),
        }
    }
    fn advance(self, from: f64, change: f64) -> f64 {
        match self {
            Self::Dollars => from * change.exp(),
            Self::Per100k | Self::Count => (from + change).max(0.0),
            Self::Fraction => (from + change).clamp(0.0, 1.0),
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Panel {
    series: Vec<Series>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Series {
    metric: String,
    unit: Unit,
    source: String,
    values: BTreeMap<String, f64>,
}

impl Series {
    fn observed(&self, year: i32) -> Option<f64> {
        self.values.get(&year.to_string()).copied()
    }

    // Median of up to three completed annual changes, in log units for spending.
    // Never bridge a missing calendar year as though it were a one-year change.
    fn trend(&self, origin: i32) -> f64 {
        let mut changes: Vec<_> = (origin - 2..=origin)
            .filter_map(|y| self.unit.change(self.observed(y - 1)?, self.observed(y)?))
            .collect();
        changes.sort_by(f64::total_cmp);
        if changes.is_empty() {
            0.0
        } else {
            (changes[(changes.len() - 1) / 2] + changes[changes.len() / 2]) / 2.0
        }
    }
    // For shares, counts and death rates, extrapolate a trend only insofar as earlier
    // one-year extrapolations anticipated observed changes. A persistent demographic
    // trend can earn weight, while a short-lived spike can lose it.
    fn continuation(&self, origin: i32) -> f64 {
        let trend = self.trend(origin);
        if self.unit == Unit::Dollars {
            return trend;
        }
        let mut past = Vec::new();
        for year in origin - 4..=origin {
            if let (Some(a), Some(b)) = (self.observed(year - 1), self.observed(year)) {
                if let Some(change) = self.unit.change(a, b) {
                    let lag = self.trend(year - 1);
                    if lag.abs() > f64::EPSILON {
                        past.push((lag, change));
                    }
                }
            }
        }
        trend * slope(&past)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Case {
    Unchanged,
    Policy,
    Outlook,
    Supplied,
}

fn scenario_to(original: &Scenario, origin: i32, case: Case) -> Result<Scenario, String> {
    let start = original
        .start_year
        .ok_or("forecast needs a dated scenario")?;
    let years = i64::from(origin) - i64::from(start) + 2;
    if !(2..=100).contains(&years) {
        return Err("origin must be a measured year within the 100-year simulation horizon".into());
    }
    let target = origin.checked_add(1).ok_or("calendar year overflow")?;
    let cutoff = if case == Case::Unchanged {
        origin
    } else {
        target
    };
    let mut s = policy_through(original, cutoff)?;
    s.years = years as u32;
    let horizon = s.total_months();
    let shock_end = if case == Case::Supplied {
        horizon
    } else {
        horizon - 12
    };
    s.macro_spec.shocks.retain(|sh| sh.month.0 < shock_end);
    s.life_history_sample = 0;
    s.validate().map_err(|e| e.to_string())?;
    Ok(s)
}

/// Partial economic assumptions by calendar month. Fields persist until explicitly updated.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Outlook {
    months: BTreeMap<String, toml::Table>,
}

impl Outlook {
    fn updates(&self, year: i32, opening: MacroState) -> Result<Vec<MacroState>, String> {
        let mut table = toml::Table::try_from(opening).map_err(|e| e.to_string())?;
        if self.months.is_empty() {
            return Err("outlook contains no months".into());
        }
        for date in self.months.keys() {
            if !(1..=12).any(|m| format!("{year:04}-{m:02}") == *date) {
                return Err(format!(
                    "outlook month {date} is outside forecast year {year} or malformed"
                ));
            }
        }
        let mut states = Vec::new();
        for m in 1..=12 {
            if let Some(patch) = self.months.get(&format!("{year:04}-{m:02}")) {
                for (field, v) in patch {
                    if !table.contains_key(field) {
                        return Err(format!("unknown outlook field {field}"));
                    }
                    table.insert(field.clone(), v.clone());
                }
            }
            let state: MacroState = toml::Value::Table(table.clone())
                .try_into()
                .map_err(|e: toml::de::Error| e.to_string())?;
            if !(0.0..=1.0).contains(&state.unemployment_rate)
                || table
                    .values()
                    .filter_map(|v| v.as_float())
                    .any(|v| !v.is_finite())
            {
                return Err(format!("invalid rate in outlook month {m}"));
            }
            states.push(state);
        }
        Ok(states)
    }
}

fn economic_path(
    s: &Scenario,
    case: Case,
    outlook: Option<&Outlook>,
    base: &ParamSet,
    seed_index: u32,
) -> Result<Arc<dyn MacroModel>, String> {
    let horizon = s.total_months();
    let origin_end = Month(horizon - 13);
    if let MacroMode::Historical { path, start } = &s.macro_spec.mode {
        let rows = PathMacro::load_csv(path, *start)
            .map_err(|e| e.to_string())?
            .len();
        let needed = if case == Case::Supplied {
            horizon - 1
        } else {
            origin_end.0
        };
        if start.0 > needed || u64::from(needed - start.0) >= rows as u64 {
            return Err(format!(
                "macro path does not cover required month {needed} for {case:?}"
            ));
        }
    }
    let effective = s.effective_params(base).map_err(|e| e.to_string())?;
    let path = macro_path::realize(s, seed_index, &effective).map_err(|e| e.to_string())?;
    if case == Case::Supplied {
        return Ok(path);
    }
    let mut states: Vec<_> = (0..=origin_end.0)
        .map(|m| *path.state_at(Month(m)))
        .collect();
    let opening = states[origin_end.0 as usize];
    if case == Case::Outlook {
        let year = s.start_year.unwrap() + s.years as i32 - 1;
        states.extend(
            outlook
                .ok_or("outlook case needs --outlook FILE")?
                .updates(year, opening)?,
        );
    } else {
        states.resize(horizon as usize, opening);
    }
    Ok(Arc::new(
        PathMacro::new(states, Month::ZERO).map_err(|e| e.to_string())?,
    ))
}

/// Store one set of yearly metrics per case and seed. Only the next twelve months differ.
fn simulate(
    plans: &[(Case, Scenario)],
    base: &ParamSet,
    outlook: Option<&Outlook>,
) -> Result<Vec<Vec<RunResult>>, String> {
    let held = &plans[0].1;
    let mut results: Vec<Vec<RunResult>> = plans.iter().map(|_| Vec::new()).collect();
    for seed in 0..held.runs {
        let path = economic_path(held, Case::Unchanged, None, base, seed)?;
        let opts = SimOptions {
            macro_model: Some(path),
            ..Default::default()
        };
        let mut history = World::new(held, base, seed, &opts).map_err(|e| e.to_string())?;
        history.run_months(held.total_months() - 12);
        for (index, (case, scenario)) in plans.iter().enumerate().skip(1) {
            let path = economic_path(scenario, *case, outlook, base, seed)?;
            let mut branch = history
                .fork_forecast(scenario, path)
                .map_err(|e| e.to_string())?;
            branch.run_to_end();
            results[index].push(branch.finish());
        }
        history.run_to_end();
        results[0].push(history.finish());
    }
    Ok(results)
}

fn metric(run: &RunResult, s: &Series, index: usize, start: i32) -> Option<f64> {
    calibrate::value_of(run, &s.metric, index, usize::try_from(2019 - start).ok())
        .filter(|v| v.is_finite())
}

// A short history or constant predictor supplies no evidence for a trend adjustment.
fn slope(changes: &[(f64, f64)]) -> f64 {
    let squares: f64 = changes.iter().map(|(x, _)| x * x).sum();
    if changes.len() < 3 || squares <= f64::EPSILON {
        return 0.0;
    }
    let cross: f64 = changes.iter().map(|(x, y)| x * y).sum();
    (cross / squares).clamp(0.0, 1.0)
}

// Learn how much of the simulation's ordinary year-to-year movement transfers to the
// observations. Fit only completed transitions. Scenario contrasts are estimated separately on matched seeds.
fn drift_weight(s: &Series, history: &[RunResult], start: i32, origin: i32) -> f64 {
    let mut residuals = Vec::new();
    for year in (start + 1).max(origin - 4)..=origin {
        let i = (year - start) as usize;
        let (Some(a), Some(b)) = (s.observed(year - 1), s.observed(year)) else {
            continue;
        };
        let Some(actual) = s.unit.change(a, b) else {
            continue;
        };
        let changes: Option<Vec<_>> = history
            .iter()
            .map(|r| {
                s.unit
                    .change(metric(r, s, i - 1, start)?, metric(r, s, i, start)?)
            })
            .collect();
        let Some(changes) = changes else { continue };
        let trend = s.continuation(year - 1);
        let x = changes.iter().sum::<f64>() / changes.len() as f64 - trend;
        residuals.push((x, actual - trend));
    }
    slope(&residuals)
}

#[derive(Serialize)]
struct Prediction {
    metric: String,
    unit: Unit,
    origin_observed: Option<f64>,
    anchor_year: Option<i32>,
    anchor_value: Option<f64>,
    drift_weight: f64,
    carry_forward: Option<f64>,
    historical_trend: Option<f64>,
    raw: Option<Summary>,
    anchored_structural: Option<Summary>,
    response_weight: f64,
    unshrunk_prediction: Option<Summary>,
    unshrunk_scenario_effect: Option<Summary>,
    prediction: Option<Summary>,
    // Difference from the unchanged path on the published forecast scale, in the metric's own units.
    scenario_effect: Option<Summary>,
}

fn summarize(v: Vec<f64>, n: usize) -> Option<Summary> {
    if v.len() != n || !v.iter().all(|v| v.is_finite()) {
        return None;
    }
    Summary::from_samples(&v)
}

// The squared paired mean estimates signal squared plus sampling variance. Subtract
// the sample variance of that mean to estimate the signal share, constrained to [0, 1].
fn paired_response_weight(differences: &[f64]) -> f64 {
    if differences.len() < 2 {
        return 1.0;
    }
    let n = differences.len() as f64;
    let mean = differences.iter().sum::<f64>() / n;
    let variance_of_mean =
        differences.iter().map(|d| (d - mean).powi(2)).sum::<f64>() / (n * (n - 1.0));
    if variance_of_mean == 0.0 {
        return 1.0;
    }
    if mean == 0.0 {
        return 0.0;
    }
    (1.0 - variance_of_mean / mean.powi(2)).clamp(0.0, 1.0)
}

fn predict(
    s: &Series,
    control: &[RunResult],
    runs: &[RunResult],
    start: i32,
    origin: i32,
) -> Prediction {
    let i = (origin - start) as usize;
    let observed = s.observed(origin);
    let last = s
        .values
        .iter()
        .filter_map(|(date, &value)| {
            let year = date.parse::<i32>().ok()?;
            (year <= origin).then_some((year, value))
        })
        .max_by_key(|(year, _)| *year);
    let anchor_year = last.map_or(origin, |(year, _)| year);
    let trend = s.trend(anchor_year);
    let ordinary = s.continuation(anchor_year);
    let weight = drift_weight(s, control, start, origin);
    let (mut raw, mut anchored, mut forecasts, mut effects) =
        (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for (a, b) in runs.iter().zip(control) {
        let Some(next) = metric(a, s, i + 1, start) else {
            continue;
        };
        raw.push(next);
        let Some((anchor_year, anchor)) = last else {
            forecasts.push(next);
            if let Some(held) = metric(b, s, i + 1, start) {
                effects.push(next - held);
            }
            continue;
        };
        let (Some(open), Some(held)) = (metric(b, s, i, start), metric(b, s, i + 1, start)) else {
            continue;
        };
        let (Some(step), Some(base_step)) = (s.unit.change(open, next), s.unit.change(open, held))
        else {
            continue;
        };
        // Across an observation delay, use the same evidence for ordinary drift as in the
        // target year. Years before the first simulated observation have only trend evidence.
        let first_simulated = anchor_year.max(start);
        let Some(at_anchor) = metric(b, s, (first_simulated - start) as usize, start) else {
            continue;
        };
        let Some(simulated_gap) = s.unit.change(at_anchor, open) else {
            continue;
        };
        let before_simulation =
            ordinary * (i64::from(first_simulated) - i64::from(anchor_year)) as f64;
        let historical_gap = ordinary * f64::from(origin - first_simulated);
        let unweighted = s.unit.advance(anchor, before_simulation + simulated_gap);
        anchored.push(s.unit.advance(unweighted, step));
        let prior = s.unit.advance(
            anchor,
            before_simulation + historical_gap + weight * (simulated_gap - historical_gap),
        );
        let baseline = ordinary + weight * (base_step - ordinary);
        let f = s.unit.advance(prior, baseline + (step - base_step));
        forecasts.push(f);
        effects.push(f - s.unit.advance(prior, baseline));
    }
    let n = runs.len();
    let unshrunk_prediction = summarize(forecasts.clone(), n);
    let unshrunk_scenario_effect = summarize(effects.clone(), n);
    let response_weight = if last.is_some() && effects.len() == n {
        paired_response_weight(&effects)
    } else {
        1.0
    };
    for (forecast, effect) in forecasts.iter_mut().zip(&mut effects) {
        *forecast -= (1.0 - response_weight) * *effect;
        *effect *= response_weight;
    }
    Prediction {
        metric: s.metric.clone(),
        unit: s.unit,
        origin_observed: observed,
        anchor_year: last.map(|(y, _)| y),
        anchor_value: last.map(|(_, v)| v),
        drift_weight: weight,
        carry_forward: last.map(|(_, v)| v),
        historical_trend: last.map(|(y, v)| {
            s.unit
                .advance(v, trend * (i64::from(origin) + 1 - i64::from(y)) as f64)
        }),
        raw: summarize(raw, n),
        anchored_structural: summarize(anchored, n),
        response_weight,
        unshrunk_prediction,
        unshrunk_scenario_effect,
        prediction: summarize(forecasts, n),
        scenario_effect: summarize(effects, n),
    }
}

#[derive(Serialize)]
struct Output {
    scenario: String,
    origin: i32,
    year: i32,
    seed: u64,
    people: u32,
    runs: u32,
    observed_through: i32,
    cases: Vec<(Case, Vec<Prediction>)>,
}

pub(super) fn command(o: &Opts) -> Result<(), String> {
    if o.flag("--help") {
        println!("{HELP}");
        return Ok(());
    }
    let scenario = load_scenario(o.pos.first().ok_or("forecast needs a scenario")?, o)?;
    let origin = o
        .num::<i32>("--origin")?
        .ok_or("forecast needs --origin YEAR")?;
    let observed_through = o.num::<i32>("--observed-through")?.unwrap_or(origin);
    if observed_through > origin {
        return Err("--observed-through must be at or before the forecast origin".into());
    }
    let outlook: Option<Outlook> = o
        .get("--outlook")
        .map(|p| {
            let text = std::fs::read_to_string(p).map_err(|e| format!("{p}: {e}"))?;
            toml::from_str(&text).map_err(|e| e.to_string())
        })
        .transpose()?;
    let default = if outlook.is_some() {
        "outlook"
    } else {
        "unchanged"
    };
    let cases: &[Case] = match o.get("--information").unwrap_or(default) {
        "unchanged" => &[Case::Unchanged],
        "policy" => &[Case::Policy],
        "outlook" if outlook.is_some() => &[Case::Outlook],
        "outlook" => return Err("outlook case needs --outlook FILE".into()),
        "all" if outlook.is_some() => {
            &[Case::Unchanged, Case::Policy, Case::Outlook, Case::Supplied]
        }
        "supplied" => &[Case::Supplied],
        "all" => &[Case::Unchanged, Case::Policy, Case::Supplied],
        _ => return Err("unknown --information setting".into()),
    };
    if outlook.is_some() && !cases.contains(&Case::Outlook) {
        return Err("use --information outlook or all with --outlook".into());
    }
    let held = scenario_to(&scenario, origin, Case::Unchanged)?;
    if let Some(o) = &outlook {
        o.updates(origin + 1, MacroState::default())?;
    }
    let start = held.start_year.unwrap();
    let path = o
        .get("--observations")
        .unwrap_or("calibration/annual/us.toml");
    let mut panel: Panel =
        toml::from_str(&std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?)
            .map_err(|e| e.to_string())?;
    let mut keys = BTreeSet::new();
    if panel.series.is_empty() {
        return Err("observations file contains no series".into());
    }
    for s in &mut panel.series {
        if s.source.trim().is_empty() || !keys.insert(s.metric.clone()) {
            return Err(format!("missing source or duplicate metric {}", s.metric));
        }
        for year in s.values.keys() {
            year.parse::<i32>()
                .map_err(|_| format!("invalid observation year {year}"))?;
        }
        s.values
            .retain(|y, _| y.parse::<i32>().unwrap() <= observed_through);
        if s.values
            .values()
            .any(|&v| !v.is_finite() || v < 0.0 || s.unit == Unit::Fraction && v > 1.0)
        {
            return Err(format!("invalid observation in {}", s.metric));
        }
    }
    let base = params(o)?;
    let mut plans = vec![(Case::Unchanged, held.clone())];
    for &case in cases.iter().filter(|&&case| case != Case::Unchanged) {
        plans.push((case, scenario_to(&scenario, origin, case)?));
    }
    let all = simulate(&plans, &base, outlook.as_ref())?;
    let reference = &all[0];
    let project = |panel: &Panel, cutoff| {
        let projected = plans
            .iter()
            .zip(&all)
            .filter(|((case, _), _)| cases.contains(case))
            .map(|((case, _), runs)| {
                (
                    *case,
                    panel
                        .series
                        .iter()
                        .map(|s| predict(s, reference, runs, start, origin))
                        .collect(),
                )
            })
            .collect();
        Output {
            scenario: scenario.name.clone(),
            origin,
            year: origin + 1,
            seed: held.seed,
            people: held.population_size,
            runs: held.runs,
            observed_through: cutoff,
            cases: projected,
        }
    };
    let output = project(&panel, observed_through);
    if let Some(path) = o.get("--lagged-out") {
        let cutoff = observed_through
            .checked_sub(1)
            .ok_or("observation cutoff overflow")?;
        for s in &mut panel.series {
            s.values
                .retain(|year, _| year.parse::<i32>().unwrap() <= cutoff);
        }
        write_json(path, &project(&panel, cutoff))?;
    }
    if let Some(path) = o.get("--out") {
        write_json(path, &output)
    } else {
        println!(
            "{}",
            serde_json::to_string_pretty(&output).map_err(|e| e.to_string())?
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn policy_and_economy_are_cut_independently() {
        let s = Scenario::load(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../scenarios/history/us_2019_2023.toml"),
        )
        .unwrap();
        for case in [Case::Unchanged, Case::Policy, Case::Supplied] {
            let fork = scenario_to(&s, 2019, case).unwrap();
            assert_eq!(fork.total_months(), 48);
            assert_eq!(fork.macro_spec.shocks.is_empty(), case != Case::Supplied);
            assert_eq!(
                fork.policy.changes().iter().any(|c| c.month == Month(38)),
                case != Case::Unchanged
            );
            assert_eq!(
                fork.state_medicaid_through,
                Some(if case == Case::Unchanged { 2019 } else { 2020 })
            );
            assert!(fork.param_events().unwrap().iter().all(|(m, _)| m.0 < 48));
        }
        assert!(scenario_to(&s, 2018, Case::Policy).is_err());
    }

    #[test]
    fn shared_history_matches_an_independent_replay_through_the_pandemic() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut s = Scenario::load(root.join("scenarios/history/us_2019_2023.toml")).unwrap();
        s.population_size = 300;
        s.runs = 1;
        if let MacroMode::Historical { path, .. } = &mut s.macro_spec.mode {
            *path = root.join(&*path).to_string_lossy().into_owned();
        }
        let base = hs_sim::load_params(root.join("params")).unwrap();
        let plans: Vec<_> = [Case::Unchanged, Case::Supplied]
            .into_iter()
            .map(|case| (case, scenario_to(&s, 2019, case).unwrap()))
            .collect();
        let joined = simulate(&plans, &base, None).unwrap();
        let given = &plans[1].1;
        let opts = SimOptions {
            macro_model: Some(economic_path(given, Case::Supplied, None, &base, 0).unwrap()),
            ..Default::default()
        };
        let (independent, _) = hs_sim::run_one(given, &base, 0, &opts).unwrap();
        assert_eq!(
            serde_json::to_value(&joined[1][0]).unwrap(),
            serde_json::to_value(&independent).unwrap()
        );
        assert_eq!(joined[0][0].years[0], independent.years[0]);
        assert_ne!(joined[0][0].years[1], independent.years[1]);
    }

    #[test]
    fn national_panel_parses_and_mortality_units_round_trip() {
        let p: Panel = toml::from_str(include_str!("../../../calibration/annual/us.toml")).unwrap();
        assert!(
            p.series
                .iter()
                .any(|s| s.metric == "derived:community_hospital_operating_loss_share")
        );
        assert!(
            p.series
                .iter()
                .any(|s| s.metric == "derived:survey_coverage_medicaid")
        );
        let m = p.series.iter().find(|s| s.unit == Unit::Per100k).unwrap();
        assert_eq!(serde_json::to_value(m.unit).unwrap(), "per_100k");
    }

    #[test]
    fn partial_outlook_only_changes_specified_fields_from_effective_month() {
        let o: Outlook = toml::from_str("[months.'2021-05']\nunemployment_rate=0.1").unwrap();
        let opening = MacroState::default();
        let states = o.updates(2021, opening).unwrap();
        assert_eq!(states.len(), 12);
        assert!(states[..4].iter().all(|state| *state == opening));
        let later = MacroState {
            unemployment_rate: 0.1,
            ..opening
        };
        assert!(states[4..].iter().all(|state| *state == later));
        assert!(o.updates(2020, opening).is_err());
        for field in [
            "unknown=0.5",
            "unemployment_rate=1.05",
            "gdp_growth=nan",
            "regime='typo'",
        ] {
            let invalid: Outlook = toml::from_str(&format!("[months.'2021-01']\n{field}")).unwrap();
            assert!(invalid.updates(2021, opening).is_err());
        }
    }

    #[test]
    fn missing_observation_advances_an_earlier_anchor_without_using_target_year() {
        let run = |rates: [f64; 3]| RunResult {
            scenario_name: "test".into(),
            run_index: 0,
            seed: 0,
            years: rates
                .into_iter()
                .enumerate()
                .map(|(i, v)| {
                    let mut y = hs_core::metrics::YearMetrics::new(i as u32);
                    y.uninsured_rate = v;
                    y.population = 1000;
                    y
                })
                .collect(),
            groups: vec![],
            life_histories: vec![],
            market_history: Default::default(),
            calibration: None,
        };
        let s = Series {
            metric: "uninsured_rate".into(),
            unit: Unit::Fraction,
            source: "test".into(),
            values: [("2019".into(), 0.10), ("2021".into(), 0.98)]
                .into_iter()
                .collect(),
        };
        let result = predict(
            &s,
            &[run([0.20, 0.22, 0.24])],
            &[run([0.20, 0.22, 0.21])],
            2019,
            2020,
        );
        assert_eq!(result.anchor_year, Some(2019));
        assert_eq!(result.origin_observed, None);
        for (summary, want) in [
            (result.raw, 0.21),
            (result.anchored_structural, 0.11),
            (result.prediction, 0.07),
            (result.scenario_effect, -0.03),
        ] {
            assert!((summary.unwrap().mean - want).abs() < 1e-9);
        }
        let prior_to_simulation = Series {
            values: [("2018".into(), 0.13)].into_iter().collect(),
            metric: s.metric.clone(),
            unit: s.unit,
            source: s.source.clone(),
        };
        let delayed = predict(
            &prior_to_simulation,
            &[run([0.20, 0.22, 0.24])],
            &[run([0.20, 0.22, 0.21])],
            2019,
            2020,
        );
        assert_eq!(delayed.anchor_year, Some(2018));
        assert!((delayed.prediction.unwrap().mean - 0.10).abs() < 1e-9);
        let unknown = Series {
            values: BTreeMap::new(),
            ..s
        };
        let result = predict(
            &unknown,
            &[run([0.20, 0.22, 0.24])],
            &[run([0.20, 0.22, 0.21])],
            2019,
            2020,
        );
        assert!(result.anchor_year.is_none());
        assert!((result.prediction.unwrap().mean - 0.21).abs() < 1e-9);
        assert!((result.scenario_effect.unwrap().mean + 0.03).abs() < 1e-9);
    }

    #[test]
    fn noisy_paired_responses_get_less_weight_without_reading_health_outcomes() {
        assert_eq!(paired_response_weight(&[2.0]), 1.0);
        assert_eq!(paired_response_weight(&[2.0, 2.0, 2.0]), 1.0);
        assert_eq!(paired_response_weight(&[-2.0, 0.0, 2.0]), 0.0);
        assert!((paired_response_weight(&[1.0, 2.0, 3.0]) - 11.0 / 12.0).abs() < 1e-12);
    }

    #[test]
    fn stable_share_growth_earns_weight_using_only_previous_transitions() {
        let mut s = Series {
            metric: "share".into(),
            unit: Unit::Fraction,
            source: "test".into(),
            values: (2000..=2008)
                .map(|y| (y.to_string(), 0.20 + (y - 2000) as f64 * 0.005))
                .collect(),
        };
        assert!(s.continuation(2002).abs() < 1e-9);
        assert!((s.continuation(2007) - 0.005).abs() < 1e-9);
        s.values.insert("2008".into(), 0.99);
        assert!((s.continuation(2007) - 0.005).abs() < 1e-9);
    }

    #[test]
    fn trend_does_not_use_later_observations_or_bridge_gaps() {
        let mut s = Series {
            metric: "m".into(),
            unit: Unit::Dollars,
            source: "test".into(),
            values: [
                ("2016", 70.0),
                ("2018", 100.0),
                ("2019", 110.0),
                ("2020", 1000.0),
            ]
            .into_iter()
            .map(|(k, v)| (k.into(), v))
            .collect(),
        };
        assert!((s.unit.advance(110.0, s.trend(2019)) - 121.0).abs() < 1e-9);
        s.values.insert("2020".into(), 1.0);
        assert!((s.unit.advance(110.0, s.trend(2019)) - 121.0).abs() < 1e-9);
        s.unit = Unit::Fraction;
        assert_eq!(s.unit.advance(0.9, 0.3), 1.0);
    }
}
