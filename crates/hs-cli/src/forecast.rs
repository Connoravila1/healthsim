//! One year ahead from a dated scenario and optional observations, under explicit information assumptions.
use crate::{Opts, calibrate, load_scenario, params, policy_through, write_json};
use hs_core::macroecon::{MacroMode, MacroModel, MacroState, PathMacro};
use hs_core::metrics::{RunResult, Summary};
use hs_core::params::ParamSet;
use hs_core::scenario::Scenario;
use hs_core::units::Month;
use hs_sim::{SimOptions, macro_path, run_one};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

const HELP: &str = "forecast SCENARIO --origin YEAR [--information unchanged|policy|outlook|supplied|all]
  --outlook FILE        selected future monthly rates, other rates held at December levels
  --observations FILE   annual metric series, units and observed levels (default calibration/annual/us.toml)
  --out FILE            JSON output (otherwise stdout)
  --people N --runs N --seed N --set KEY=VALUE --params DIR

Forecasts the year after the origin. Unchanged holds policy and December economic rates fixed and omits new shocks.
Policy applies the supplied next-year policy schedule with the same economic assumptions. Supplied also uses the
specified macro path and shocks. All returns every available case. The forecast uses observations through the origin.
Outlook uses specified policy and partial economic assumptions without a new shock. When an observation is missing,
the last observed level advances by the simulated movement to the origin. Without an anchor the raw simulation is used. Intervals describe variation between simulation seeds. See calibration/annual/README.md.";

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

fn simulate(
    s: &Scenario,
    base: &ParamSet,
    case: Case,
    outlook: Option<&Outlook>,
) -> Result<Vec<RunResult>, String> {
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
    (0..s.runs)
        .map(|i| {
            let path = macro_path::realize(s, i, &effective).map_err(|e| e.to_string())?;
            let economic_path: Arc<dyn MacroModel> = if case == Case::Supplied {
                path
            } else {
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
                Arc::new(PathMacro::new(states, Month::ZERO).map_err(|e| e.to_string())?)
            };
            let opts = SimOptions {
                macro_model: Some(economic_path),
                ..Default::default()
            };
            run_one(s, base, i, &opts)
                .map(|v| v.0)
                .map_err(|e| e.to_string())
        })
        .collect()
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
// observations. Fit only completed transitions. Policy/economic contrasts stay in full.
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

fn predict(
    s: &Series,
    control: &[RunResult],
    runs: &[RunResult],
    start: i32,
    origin: i32,
) -> Prediction {
    let i = (origin - start) as usize;
    let observed = s.observed(origin);
    let last = (start..=origin)
        .rev()
        .find_map(|year| s.observed(year).map(|v| (year, v)));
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
        let Some(at_anchor) = metric(b, s, (anchor_year - start) as usize, start) else {
            continue;
        };
        let Some(to_origin) = s.unit.change(at_anchor, open) else {
            continue;
        };
        let prior = s.unit.advance(anchor, to_origin);
        anchored.push(s.unit.advance(prior, step));
        let baseline = ordinary + weight * (base_step - ordinary);
        let f = s.unit.advance(prior, baseline + (step - base_step));
        forecasts.push(f);
        effects.push(f - s.unit.advance(prior, baseline));
    }
    let n = runs.len();
    Prediction {
        metric: s.metric.clone(),
        unit: s.unit,
        origin_observed: observed,
        anchor_year: last.map(|(y, _)| y),
        anchor_value: last.map(|(_, v)| v),
        drift_weight: weight,
        carry_forward: last.map(|(_, v)| v),
        historical_trend: last.map(|(y, v)| s.unit.advance(v, trend * f64::from(origin + 1 - y))),
        raw: summarize(raw, n),
        anchored_structural: summarize(anchored, n),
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
        s.values.retain(|y, _| y.parse::<i32>().unwrap() <= origin);
        if s.values
            .values()
            .any(|&v| !v.is_finite() || v < 0.0 || s.unit == Unit::Fraction && v > 1.0)
        {
            return Err(format!("invalid observation in {}", s.metric));
        }
    }
    let base = params(o)?;
    let reference = simulate(&held, &base, Case::Unchanged, None)?;
    let mut output = Output {
        scenario: scenario.name.clone(),
        origin,
        year: origin + 1,
        seed: held.seed,
        people: held.population_size,
        runs: held.runs,
        cases: Vec::new(),
    };
    for &case in cases {
        let conditioned;
        let runs = if case == Case::Unchanged {
            &reference
        } else {
            conditioned = simulate(
                &scenario_to(&scenario, origin, case)?,
                &base,
                case,
                outlook.as_ref(),
            )?;
            &conditioned
        };
        let prefix = (origin - start + 1) as usize;
        for (a, b) in runs.iter().zip(&reference) {
            if a.seed != b.seed || a.years[..prefix] != b.years[..prefix] {
                return Err(format!(
                    "scenario paths diverged before forecast year for run {}",
                    a.run_index
                ));
            }
        }
        output.cases.push((
            case,
            panel
                .series
                .iter()
                .map(|s| predict(s, &reference, runs, start, origin))
                .collect(),
        ));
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
    fn national_panel_parses_and_mortality_units_round_trip() {
        let p: Panel = toml::from_str(include_str!("../../../calibration/annual/us.toml")).unwrap();
        assert_eq!(p.series.len(), 14);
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
            (result.prediction, 0.09),
            (result.scenario_effect, -0.03),
        ] {
            assert!((summary.unwrap().mean - want).abs() < 1e-9);
        }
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
