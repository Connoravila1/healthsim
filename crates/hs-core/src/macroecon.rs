//! Macroeconomic conditions and shocks.
//!
//! **Monetary policy and the macro environment are exogenous by design.** The
//! policy rate, yields, inflation and the business cycle are *paths* (constants,
//! a historical file, or a regime-switching draw), not agents: the central bank
//! does not react to the simulated health sector. This keeps comparisons
//! between scenarios clean.
//!
//! Randomness for the stochastic model comes from
//! [`StreamKind::Macro`](crate::rng::StreamKind::Macro), which is scenario-invariant
//! like `Health`: every scenario with the same seed lives through the same
//! recessions. Shocks are dated in the scenario, so they too are identical across
//! scenarios; random details inside a shock (who gets infected) come from `Health` or
//! `Macro` streams.
//!
//! A [`MacroModel`] gives the [`MacroState`] for each month. Steady and
//! path-based (historical) models are implemented here; the stochastic model's
//! parameters and regime-transition helpers are defined here, and a simulation
//! crate realises a stochastic path (draws regimes from `Macro` streams) and
//! wraps it as a [`PathMacro`].
//!
//! All rates are **annualised fractions** (0.03 = 3% per year), and
//! `unemployment_rate` is a fraction of the labour force.

use crate::error::{Error, Result};
use crate::ids::EnterpriseId;
use crate::params::ParamSet;
use crate::units::Month;
use serde::{Deserialize, Serialize};
use std::path::Path;

/// Phase of the business cycle.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Regime {
    /// Normal growth.
    #[default]
    Expansion,
    /// Ordinary recession.
    Recession,
    /// Financial crisis: deeper and longer than a recession.
    Crisis,
    /// Recovery after a downturn.
    Recovery,
}

impl Regime {
    /// All regimes in index order.
    pub const ALL: [Regime; 4] = [Regime::Expansion, Regime::Recession, Regime::Crisis, Regime::Recovery];
    /// Number of regimes.
    pub const COUNT: usize = 4;
    /// Position in [`Regime::ALL`].
    #[inline]
    pub const fn index(self) -> usize {
        self as usize
    }
    /// Lower-case name (also the CSV spelling).
    pub const fn name(self) -> &'static str {
        match self {
            Regime::Expansion => "expansion",
            Regime::Recession => "recession",
            Regime::Crisis => "crisis",
            Regime::Recovery => "recovery",
        }
    }
    /// Parse the CSV spelling.
    pub fn parse(s: &str) -> Option<Regime> {
        Regime::ALL.into_iter().find(|r| r.name() == s.trim().to_ascii_lowercase())
    }
}

/// The macro environment in one month. Rates are annualised fractions.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct MacroState {
    /// Unemployment rate, fraction of the labour force.
    pub unemployment_rate: f64,
    /// Nominal wage growth per year.
    pub wage_growth: f64,
    /// Consumer price inflation per year.
    pub cpi_inflation: f64,
    /// Baseline medical price inflation per year, before market effects (the market crate adds its own dynamics).
    pub medical_price_inflation: f64,
    /// Central-bank policy rate per year (exogenous).
    pub policy_rate: f64,
    /// 10-year government yield per year.
    pub yield_10y: f64,
    /// Equity return, annualised.
    pub equity_return: f64,
    /// House-price return, annualised.
    pub house_price_return: f64,
    /// Real GDP growth, annualised.
    pub gdp_growth: f64,
    /// Corporate credit spread per year (cost of borrowing above the safe rate).
    pub credit_spread: f64,
    /// Business-cycle phase.
    pub regime: Regime,
}

/// Illustrative regime means, in [`Regime::ALL`] order. Mirrors `params/macro.toml`
/// (a test keeps them identical); those are rough orders of magnitude, graded `assumption`.
fn default_means() -> [MacroState; 4] {
    let mk = |regime, u, w, c, m, p, y, e, h, g, s| MacroState {
        unemployment_rate: u,
        wage_growth: w,
        cpi_inflation: c,
        medical_price_inflation: m,
        policy_rate: p,
        yield_10y: y,
        equity_return: e,
        house_price_return: h,
        gdp_growth: g,
        credit_spread: s,
        regime,
    };
    [
        mk(Regime::Expansion, 0.045, 0.035, 0.025, 0.035, 0.03, 0.04, 0.09, 0.04, 0.03, 0.015),
        mk(Regime::Recession, 0.07, 0.02, 0.015, 0.03, 0.01, 0.025, -0.10, -0.02, -0.02, 0.03),
        mk(Regime::Crisis, 0.10, 0.005, 0.0, 0.02, 0.0025, 0.02, -0.25, -0.10, -0.05, 0.06),
        mk(Regime::Recovery, 0.07, 0.03, 0.025, 0.035, 0.015, 0.03, 0.15, 0.03, 0.04, 0.025),
    ]
}

impl Default for MacroState {
    /// The illustrative expansion state.
    fn default() -> Self {
        default_means()[0]
    }
}

/// Parameters of the regime-switching stochastic model (defined here; realised by the simulation crate).
///
/// Each regime has a mean [`MacroState`] and a mean duration. A path draws the
/// regime each month from [`transition_probs`](StochasticParams::transition_probs)
/// using a `Macro` stream, then draws the variables around the regime mean with
/// relative noise `noise_sd_fraction`. Defaults are NBER durations and illustrative
/// means; the authoritative values are in `params/macro.toml`, loaded by
/// [`StochasticParams::from_params`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct StochasticParams {
    /// Mean expansion length, months.
    pub expansion_mean_months: f64,
    /// Mean ordinary-recession length, months.
    pub recession_mean_months: f64,
    /// Mean crisis length, months.
    pub crisis_mean_months: f64,
    /// Mean recovery length, months.
    pub recovery_mean_months: f64,
    /// Probability that a downturn starts as a crisis rather than an ordinary recession.
    pub crisis_share_of_downturns: f64,
    /// Month-to-month noise as a fraction of the spread between regime means.
    pub noise_sd_fraction: f64,
    /// Mean state per regime, in [`Regime::ALL`] order.
    pub regime_means: [MacroState; 4],
}

impl Default for StochasticParams {
    fn default() -> Self {
        StochasticParams {
            expansion_mean_months: 64.0,
            recession_mean_months: 11.0,
            crisis_mean_months: 24.0,
            recovery_mean_months: 12.0,
            crisis_share_of_downturns: 0.1,
            noise_sd_fraction: 0.1,
            regime_means: default_means(),
        }
    }
}

impl StochasticParams {
    /// Read from the parameter registry (`macro.*` keys). Panics if a key is missing.
    pub fn from_params(p: &ParamSet) -> StochasticParams {
        let mut regime_means = default_means();
        for r in Regime::ALL {
            let g = |v: &str| p.get(&format!("macro.{v}.{}", r.name()));
            regime_means[r.index()] = MacroState {
                unemployment_rate: g("unemployment_rate"),
                wage_growth: g("wage_growth"),
                cpi_inflation: g("cpi_inflation"),
                medical_price_inflation: g("medical_price_inflation"),
                policy_rate: g("policy_rate"),
                yield_10y: g("yield_10y"),
                equity_return: g("equity_return"),
                house_price_return: g("house_price_return"),
                gdp_growth: g("gdp_growth"),
                credit_spread: g("credit_spread"),
                regime: r,
            };
        }
        StochasticParams {
            expansion_mean_months: p.get("macro.expansion_mean_months"),
            recession_mean_months: p.get("macro.recession_mean_months"),
            crisis_mean_months: p.get("macro.crisis_mean_months"),
            recovery_mean_months: p.get("macro.recovery_mean_months"),
            crisis_share_of_downturns: p.get("macro.crisis_share_of_downturns"),
            noise_sd_fraction: p.get("macro.noise_sd_fraction"),
            regime_means,
        }
    }

    /// Monthly transition probabilities out of `from`, to each regime in [`Regime::ALL`]
    /// order (sums to 1). Expansion goes to Recession or Crisis; Recession and Crisis go
    /// to Recovery; Recovery goes to Expansion. Each leaves with probability `1 / mean duration`.
    pub fn transition_probs(&self, from: Regime) -> [f64; 4] {
        let leave = |months: f64| (1.0 / months.max(1.0)).clamp(0.0, 1.0);
        let mut p = [0.0; 4];
        let cs = self.crisis_share_of_downturns.clamp(0.0, 1.0);
        match from {
            Regime::Expansion => {
                let l = leave(self.expansion_mean_months);
                p[Regime::Expansion.index()] = 1.0 - l;
                p[Regime::Recession.index()] = l * (1.0 - cs);
                p[Regime::Crisis.index()] = l * cs;
            }
            Regime::Recession => {
                let l = leave(self.recession_mean_months);
                p[Regime::Recession.index()] = 1.0 - l;
                p[Regime::Recovery.index()] = l;
            }
            Regime::Crisis => {
                let l = leave(self.crisis_mean_months);
                p[Regime::Crisis.index()] = 1.0 - l;
                p[Regime::Recovery.index()] = l;
            }
            Regime::Recovery => {
                let l = leave(self.recovery_mean_months);
                p[Regime::Recovery.index()] = 1.0 - l;
                p[Regime::Expansion.index()] = l;
            }
        }
        p
    }

    /// The next regime given a uniform draw `u` in `[0, 1)` from a `Macro` stream.
    pub fn next_regime(&self, from: Regime, u: f64) -> Regime {
        let p = self.transition_probs(from);
        let mut acc = 0.0;
        for r in Regime::ALL {
            acc += p[r.index()];
            if u < acc {
                return r;
            }
        }
        from
    }
}

/// How the macro environment is produced.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[allow(clippy::large_enum_variant)] // a scenario holds one; boxing would complicate the plain-data schema
pub enum MacroMode {
    /// Regime-switching random path drawn from `Macro` streams (identical in all scenarios with the same seed).
    Stochastic {
        /// Model parameters; defaults are the post-war US orientation described in `params/macro.toml`.
        #[serde(default)]
        params: StochasticParams,
    },
    /// A recorded path from a CSV (see `data/macro/README.md`).
    Historical {
        /// CSV path (relative to the working directory or the scenario file's directory, caller's choice).
        path: String,
        /// Simulation month matched by the CSV's first row.
        #[serde(default)]
        start: Month,
    },
    /// The same state every month.
    Steady {
        /// The constant state.
        #[serde(default)]
        state: MacroState,
    },
}

impl Default for MacroMode {
    fn default() -> Self {
        MacroMode::Steady { state: MacroState::default() }
    }
}

/// Which insurer fails in an `InsurerFailure` shock.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum InsurerSelector {
    /// The risk-bearing enterprise with the most enrollees.
    LargestByEnrollment,
    /// One chosen at random with a `Macro` stream (same choice in every scenario for the same market state).
    Random,
    /// A specific enterprise.
    ById {
        /// Its id.
        id: EnterpriseId,
    },
}

/// What kind of shock.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ShockKind {
    /// An epidemic that starts in the shock's month.
    Pandemic {
        /// Share of the population infected over the epidemic, `0..=1`.
        attack_rate: f64,
        /// Parameter-key prefix of the age-specific infection fatality rate table in `params/`
        /// (for example `health.pandemic.ifr`); the health crate defines the age bins.
        ifr_by_age_ref: String,
        /// Months the epidemic lasts.
        duration_months: u32,
        /// Months during which elective and preventive care are suspended.
        elective_suspension_months: u32,
        /// Temporary extra acute-care capacity, as a fraction of normal (0.2 = +20%).
        capacity_surge: f64,
    },
    /// A financial crisis: forces the macro regime to `Crisis` and hits asset values and credit.
    FinancialCrisis {
        /// Severity `0..=1` (scales the depth of the crisis relative to the regime means).
        severity: f64,
    },
    /// An insurer fails.
    InsurerFailure {
        /// Who fails.
        selector: InsurerSelector,
    },
    /// Anything else, interpreted by whichever crate reads `key`.
    Custom {
        /// Key.
        key: String,
        /// Value.
        value: f64,
    },
}

/// A dated shock. Same month in every scenario, so every scenario experiences it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Shock {
    /// Simulation month (from month 0, including warm-up) in which it starts.
    pub month: Month,
    /// What happens.
    pub kind: ShockKind,
}

/// The macro part of a scenario.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct MacroSpec {
    /// How the path is produced (default: steady).
    pub mode: MacroMode,
    /// Dated shocks.
    pub shocks: Vec<Shock>,
}

impl MacroSpec {
    /// Shocks that start in `month`.
    pub fn shocks_starting(&self, month: Month) -> impl Iterator<Item = &Shock> + '_ {
        self.shocks.iter().filter(move |s| s.month == month)
    }

    /// Build the model for `Steady` and `Historical` modes (reading the CSV for the latter);
    /// `None` for `Stochastic`, which the simulation crate realises into a [`PathMacro`].
    pub fn build_deterministic(&self) -> Result<Option<std::sync::Arc<dyn MacroModel>>> {
        Ok(match &self.mode {
            MacroMode::Steady { state } => Some(std::sync::Arc::new(SteadyMacro(*state))),
            MacroMode::Historical { path, start } => Some(std::sync::Arc::new(PathMacro::load_csv(path, *start)?)),
            MacroMode::Stochastic { .. } => None,
        })
    }

    /// Check the spec; used by scenario validation. Reports problems as strings.
    pub fn problems(&self, total_months: u32) -> Vec<String> {
        let mut v = Vec::new();
        if let MacroMode::Historical { path, .. } = &self.mode
            && path.trim().is_empty() {
                v.push("macro_spec historical path is empty".to_string());
            }
        if let MacroMode::Stochastic { params } = &self.mode
            && (params.expansion_mean_months < 1.0
                || params.recession_mean_months < 1.0
                || params.crisis_mean_months < 1.0
                || params.recovery_mean_months < 1.0)
            {
                v.push("macro_spec regime durations must be >= 1 month".to_string());
            }
        for s in &self.shocks {
            if s.month.0 >= total_months {
                v.push(format!("shock at {} is after the end of the run", s.month));
            }
            if let ShockKind::Pandemic { attack_rate, .. } = &s.kind
                && !(0.0..=1.0).contains(attack_rate) {
                    v.push(format!("pandemic attack_rate {attack_rate} outside 0..=1"));
                }
            if let ShockKind::FinancialCrisis { severity } = &s.kind
                && !(0.0..=1.0).contains(severity) {
                    v.push(format!("financial crisis severity {severity} outside 0..=1"));
                }
        }
        v
    }
}

/// A source of monthly macro states. Exogenous: it never reads simulation state.
pub trait MacroModel: Send + Sync + std::fmt::Debug {
    /// The state in force during `month`.
    fn state_at(&self, month: Month) -> &MacroState;
}

/// The same state every month.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SteadyMacro(pub MacroState);

impl MacroModel for SteadyMacro {
    fn state_at(&self, _month: Month) -> &MacroState {
        &self.0
    }
}

/// A precomputed monthly path: a historical series, or a realised stochastic path.
/// Row 0 applies to month `start`; earlier months use row 0, later months the last row.
#[derive(Clone, Debug, PartialEq)]
pub struct PathMacro {
    states: Vec<MacroState>,
    start: Month,
}

impl PathMacro {
    /// Build from states. Errors if `states` is empty.
    pub fn new(states: Vec<MacroState>, start: Month) -> Result<PathMacro> {
        if states.is_empty() {
            return Err(Error::Invalid(vec!["macro path has no rows".into()]));
        }
        Ok(PathMacro { states, start })
    }

    /// Number of rows.
    pub fn len(&self) -> usize {
        self.states.len()
    }

    /// Always false (a path has at least one row).
    pub fn is_empty(&self) -> bool {
        false
    }

    /// Parse the CSV schema of `data/macro/README.md`.
    pub fn from_csv_str(text: &str, start: Month) -> Result<PathMacro> {
        let mut lines = text.lines().enumerate().filter(|(_, l)| !l.trim().is_empty() && !l.trim_start().starts_with('#'));
        let (_, header) = lines.next().ok_or_else(|| Error::Invalid(vec!["macro csv is empty".into()]))?;
        let cols: Vec<String> = header.split(',').map(|c| c.trim().to_ascii_lowercase()).collect();
        let idx = |name: &str| cols.iter().position(|c| c == name);
        let need = |name: &str| idx(name).ok_or_else(|| Error::Invalid(vec![format!("macro csv lacks column '{name}'")]));
        let (iu, iw, ic, im, ip, iy, ie, ih, ig, is) = (
            need("unemployment_rate")?,
            need("wage_growth")?,
            need("cpi_inflation")?,
            need("medical_price_inflation")?,
            need("policy_rate")?,
            need("yield_10y")?,
            need("equity_return")?,
            need("house_price_return")?,
            need("gdp_growth")?,
            need("credit_spread")?,
        );
        let ir = idx("regime");
        let mut states = Vec::new();
        for (n, line) in lines {
            let f: Vec<&str> = line.split(',').map(str::trim).collect();
            let bad = |what: &str| Error::Invalid(vec![format!("macro csv line {}: {what}", n + 1)]);
            let num = |i: usize| -> Result<f64> {
                f.get(i).and_then(|s| s.parse::<f64>().ok()).filter(|x| x.is_finite()).ok_or_else(|| bad("bad number"))
            };
            let regime = match ir.and_then(|i| f.get(i)) {
                Some(s) if !s.is_empty() => Regime::parse(s).ok_or_else(|| bad("unknown regime"))?,
                _ => Regime::Expansion,
            };
            states.push(MacroState {
                unemployment_rate: num(iu)?,
                wage_growth: num(iw)?,
                cpi_inflation: num(ic)?,
                medical_price_inflation: num(im)?,
                policy_rate: num(ip)?,
                yield_10y: num(iy)?,
                equity_return: num(ie)?,
                house_price_return: num(ih)?,
                gdp_growth: num(ig)?,
                credit_spread: num(is)?,
                regime,
            });
        }
        PathMacro::new(states, start)
    }

    /// Read a CSV file.
    pub fn load_csv(path: impl AsRef<Path>, start: Month) -> Result<PathMacro> {
        let path = path.as_ref();
        let text = match std::fs::read_to_string(path) {
            Ok(t) => t,
            // No file system (the browser) or no such file: fall back on the compiled-in macro paths.
            #[cfg(feature = "bundled")]
            Err(e) => match crate::bundled::data_file(path) {
                Some(t) => t.to_string(),
                None => return Err(Error::io(path, e)),
            },
            #[cfg(not(feature = "bundled"))]
            Err(e) => return Err(Error::io(path, e)),
        };
        PathMacro::from_csv_str(&text, start)
    }
}

impl MacroModel for PathMacro {
    fn state_at(&self, month: Month) -> &MacroState {
        let i = month.0.saturating_sub(self.start.0) as usize;
        &self.states[i.min(self.states.len() - 1)]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CSV: &str = "date,unemployment_rate,wage_growth,cpi_inflation,medical_price_inflation,policy_rate,yield_10y,equity_return,house_price_return,gdp_growth,credit_spread,regime
2008-01,0.05,0.03,0.04,0.04,0.03,0.04,-0.1,-0.05,0.0,0.02,recession
2008-02,0.06,0.03,0.03,0.04,0.02,0.035,-0.2,-0.06,-0.01,0.04,crisis
2008-03,0.07,0.02,0.02,0.03,0.01,0.03,0.1,0.0,0.01,0.03,
";

    #[test]
    fn steady_and_path_models() {
        let s = SteadyMacro::default();
        assert_eq!(s.state_at(Month(500)).regime, Regime::Expansion);
        let p = PathMacro::from_csv_str(CSV, Month(24)).unwrap();
        assert_eq!(p.len(), 3);
        assert_eq!(p.state_at(Month(0)).unemployment_rate, 0.05, "before start uses first row");
        assert_eq!(p.state_at(Month(25)).regime, Regime::Crisis);
        assert_eq!(p.state_at(Month(26)).regime, Regime::Expansion, "blank regime defaults");
        assert_eq!(p.state_at(Month(999)).unemployment_rate, 0.07, "after end uses last row");
    }

    #[test]
    fn csv_errors() {
        assert!(PathMacro::from_csv_str("", Month(0)).is_err());
        assert!(PathMacro::from_csv_str("unemployment_rate\n0.1\n", Month(0)).is_err());
        let bad = CSV.replace("0.06,0.03,0.03", "x,0.03,0.03");
        assert!(PathMacro::from_csv_str(&bad, Month(0)).is_err());
        let bad_regime = CSV.replace("recession", "boom");
        assert!(PathMacro::from_csv_str(&bad_regime, Month(0)).is_err());
    }

    #[test]
    fn transitions_are_probabilities() {
        let p = StochasticParams::default();
        for r in Regime::ALL {
            let t = p.transition_probs(r);
            assert!((t.iter().sum::<f64>() - 1.0).abs() < 1e-12, "{r:?}");
        }
        assert_eq!(p.next_regime(Regime::Expansion, 0.0), Regime::Expansion);
        assert_eq!(p.next_regime(Regime::Expansion, 0.999_999), Regime::Crisis);
        assert_eq!(p.next_regime(Regime::Recession, 0.0), Regime::Recession);
        assert_eq!(p.next_regime(Regime::Recession, 0.999_999), Regime::Recovery);
        // Long-run: an expansion lasts about 64 months on average.
        let mut rng = crate::rng::stream(1, crate::rng::StreamKind::Macro, 0, 0, 0);
        let mut r = Regime::Expansion;
        let mut months_in = [0u32; 4];
        for _ in 0..200_000 {
            months_in[r.index()] += 1;
            r = p.next_regime(r, crate::rng::sample::uniform(&mut rng));
        }
        let share_exp = months_in[0] as f64 / 200_000.0;
        assert!(share_exp > 0.55 && share_exp < 0.8, "{share_exp}");
    }

    #[test]
    fn defaults_match_params_file() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../params");
        let set = ParamSet::load_dir(dir).unwrap();
        assert_eq!(StochasticParams::from_params(&set), StochasticParams::default());
    }

    #[test]
    fn spec_round_trip_and_checks() {
        let spec = MacroSpec {
            mode: MacroMode::Historical { path: "data/macro/us.csv".into(), start: Month(36) },
            shocks: vec![
                Shock {
                    month: Month(100),
                    kind: ShockKind::Pandemic {
                        attack_rate: 0.3,
                        ifr_by_age_ref: "health.pandemic.ifr".into(),
                        duration_months: 18,
                        elective_suspension_months: 3,
                        capacity_surge: 0.2,
                    },
                },
                Shock { month: Month(30), kind: ShockKind::InsurerFailure { selector: InsurerSelector::LargestByEnrollment } },
                Shock { month: Month(40), kind: ShockKind::Custom { key: "k".into(), value: 1.0 } },
            ],
        };
        let j = serde_json::to_string(&spec).unwrap();
        assert_eq!(serde_json::from_str::<MacroSpec>(&j).unwrap(), spec);
        assert_eq!(spec.shocks_starting(Month(30)).count(), 1);
        assert!(spec.problems(180).is_empty());
        assert_eq!(spec.problems(60).len(), 1);
        assert!(spec.build_deterministic().is_err(), "missing file is an error");
        let stoch = MacroSpec { mode: MacroMode::Stochastic { params: StochasticParams::default() }, shocks: vec![] };
        assert!(stoch.build_deterministic().unwrap().is_none());
        assert!(MacroSpec::default().build_deterministic().unwrap().is_some());
        let t = toml::to_string(&stoch).unwrap();
        assert_eq!(toml::from_str::<MacroSpec>(&t).unwrap(), stoch, "{t}");
    }
}
