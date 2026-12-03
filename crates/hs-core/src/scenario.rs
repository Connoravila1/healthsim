//! Scenario definition, loaded from TOML.
//!
//! A scenario file names the policy set, population size, horizon, number of
//! Monte-Carlo runs, parameter overrides and which decision module drives
//! each actor type. Every field has a default, so `scenarios/baseline_us.toml`
//! can be nearly empty.

use crate::error::{Error, Result};
use crate::macroecon::MacroSpec;
use crate::params::ParamSet;
use crate::policy::PolicyTimeline;
use crate::rng;
use crate::units::{MONTHS_PER_YEAR, Month};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

/// The kinds of actor that take decisions.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActorKind {
    /// Person or household.
    Consumer,
    /// Insurer (pricing, networks, reserves).
    Insurer,
    /// Care provider (prices, capacity, charity care).
    Provider,
    /// Employer (benefit offers, wages).
    Employer,
    /// Product-designing firm (may be the same entities as insurers).
    Firm,
}

impl ActorKind {
    /// All kinds.
    pub const ALL: [ActorKind; 5] =
        [ActorKind::Consumer, ActorKind::Insurer, ActorKind::Provider, ActorKind::Employer, ActorKind::Firm];
}

/// Which decision module drives an actor type.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[derive(Default)]
pub enum DeciderKind {
    /// Rules of thumb from research: inertia, choice errors, price response, present bias.
    #[default]
    RuleBased,
    /// Expected-utility maximisation given what the actor believes.
    Optimizer,
    /// Reinforcement-learning or evolutionary policy.
    Learned,
    /// A language-model agent behind the decision service.
    Llm {
        /// Number of actors (of this kind) driven by the model; `None` = all. Others stay rule-based.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sample: Option<u32>,
        /// Model name passed to the decision service.
        model: String,
    },
}


/// Decision module per actor kind. Default: rule-based everywhere.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DeciderAssignment {
    /// People and households.
    pub consumer: DeciderKind,
    /// Insurers.
    pub insurer: DeciderKind,
    /// Providers.
    pub provider: DeciderKind,
    /// Employers.
    pub employer: DeciderKind,
    /// Product firms.
    pub firm: DeciderKind,
}

impl DeciderAssignment {
    /// The module for an actor kind.
    pub fn get(&self, kind: ActorKind) -> &DeciderKind {
        match kind {
            ActorKind::Consumer => &self.consumer,
            ActorKind::Insurer => &self.insurer,
            ActorKind::Provider => &self.provider,
            ActorKind::Employer => &self.employer,
            ActorKind::Firm => &self.firm,
        }
    }
}

/// A parameter whose value changes by calendar year.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ParamSchedule {
    /// Parameter key.
    pub key: String,
    /// Value from January of each listed calendar year (the value in force before the first year is the
    /// base value). TOML keys must be quoted: `values = { "2020" = 1.0, "2021" = 0.0 }`.
    pub values: BTreeMap<String, f64>,
}

/// A complete scenario.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Scenario {
    /// Unique short name (used in file names and as a salt for scenario-dependent random streams).
    pub name: String,
    /// What the scenario is for.
    pub description: String,
    /// Calendar year of measured year 0, the first reported year (for example 2019 when the warm-up covers
    /// 2017 and 2018); output labels and calibration targets use it. `None` leaves years unlabelled.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start_year: Option<i32>,
    /// Use dated state Medicaid/CHIP rules through December of this year, then hold
    /// them fixed. Requires a calendar start; absent means use the scenario's national parameters.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub state_medicaid_through: Option<i32>,
    /// Postal abbreviation when the whole simulated market is in one historical state.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub historical_state: Option<String>,
    /// Condition a historical state market on a county in the bundled policy inventory (five-digit FIPS).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub historical_county: Option<String>,
    /// Withhold the ACA adult expansion, retaining pre-expansion adult limits in adopting states.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub without_medicaid_expansion: bool,
    /// Base seed. Scenarios with the same base seed share run seeds and therefore the same
    /// health events (see [`crate::rng`]).
    pub seed: u64,
    /// Simulated people at the start.
    pub population_size: u32,
    /// Measured years (after warm-up).
    pub years: u32,
    /// Warm-up years from the baseline state, not reported.
    pub warmup_years: u32,
    /// Monte-Carlo runs.
    pub runs: u32,
    /// Number of synthetic regions.
    pub regions: u8,
    /// How many persons to record detailed life histories for (hash-sampled).
    pub life_history_sample: u32,
    /// Policy switches over time (an initial policy plus dated changes).
    pub policy: PolicyTimeline,
    /// Macro environment (exogenous path) and dated shocks. Default: steady.
    pub macro_spec: MacroSpec,
    /// Parameter overrides by key (must lie within the parameter's range).
    pub param_overrides: BTreeMap<String, f64>,
    /// Parameters that change over time with one value per calendar year (from January of that year);
    /// needs `start_year`. Applied on top of `param_overrides` and of the policy changes' `param_overrides`.
    pub param_schedule: Vec<ParamSchedule>,
    /// Decision modules.
    pub deciders: DeciderAssignment,
}

impl Default for Scenario {
    fn default() -> Self {
        Scenario {
            name: "baseline_us".into(),
            description: "The current US system with default settings.".into(),
            start_year: None,
            state_medicaid_through: None,
            historical_state: None,
            historical_county: None,
            without_medicaid_expansion: false,
            seed: 20_261_127,
            population_size: 100_000,
            years: 10,
            warmup_years: 5,
            runs: 100,
            regions: 20,
            life_history_sample: 200,
            policy: PolicyTimeline::default(),
            macro_spec: MacroSpec::default(),
            param_overrides: BTreeMap::new(),
            param_schedule: Vec::new(),
            deciders: DeciderAssignment::default(),
        }
    }
}

impl Scenario {
    /// Parse from TOML text (also validates).
    pub fn from_toml_str(text: &str) -> Result<Scenario> {
        let s: Scenario = toml::from_str(text)
            .map_err(|e| Error::Toml { origin: "scenario".into(), message: e.to_string() })?;
        s.validate()?;
        Ok(s)
    }

    /// Serialise to TOML.
    pub fn to_toml_string(&self) -> Result<String> {
        toml::to_string(self).map_err(|e| Error::TomlSer(e.to_string()))
    }

    /// Load and validate a scenario file.
    pub fn load(path: impl AsRef<Path>) -> Result<Scenario> {
        let path = path.as_ref();
        let text = std::fs::read_to_string(path).map_err(|e| Error::io(path, e))?;
        toml::from_str::<Scenario>(&text)
            .map_err(|e| Error::Toml { origin: path.display().to_string(), message: e.to_string() })
            .and_then(|s| s.validate().map(|()| s))
    }

    /// Check ranges and the policy. Reports every problem at once.
    pub fn validate(&self) -> Result<()> {
        let mut errs = Vec::new();
        if let Some(through) = self.state_medicaid_through
            && (through < 2006 || through > 2026 || self.month0_year().is_none_or(|y| y < 2006))
        {
            errs.push("state_medicaid_through requires a dated scenario starting in 2006 or later and a policy cutoff in 2006..=2026".into());
        }
        if let Some(postal) = &self.historical_state {
            let known = include_str!("../../../data/states/population_2010.csv").lines().skip(1)
                .any(|row| row.split_once(',').is_some_and(|(state, _)| state == postal));
            if !known { errs.push(format!("unknown historical state {postal}")); }
        }
        if let Some(county) = &self.historical_county {
            let known = include_str!("../../../data/states/county_markets.csv").lines().skip(1).any(|row| {
                let mut fields = row.split(',');
                fields.next() == self.historical_state.as_deref() && fields.next() == Some(county.as_str())
            });
            if !known { errs.push(format!("county {county} requires its matching historical state and a county policy record")); }
        }
        if (self.historical_state.is_some() || self.without_medicaid_expansion) && self.state_medicaid_through.is_none() {
            errs.push("historical state or expansion override requires state_medicaid_through".into());
        }
        if self.name.trim().is_empty() {
            errs.push("name is empty".to_string());
        }
        if self.population_size == 0 {
            errs.push("population_size must be > 0".into());
        }
        if self.years == 0 {
            errs.push("years must be > 0".into());
        }
        if self.runs == 0 {
            errs.push("runs must be > 0".into());
        }
        if self.regions == 0 {
            errs.push("regions must be > 0".into());
        }
        if self.years > 100 {
            errs.push("years above 100 is not supported".into());
        }
        if let Err(Error::Invalid(v)) = self.policy.validate() {
            errs.extend(v);
        }
        if let Some(last) = self.policy.changes().last()
            && last.month.0 >= self.total_months() {
                errs.push(format!("policy change at {} is after the end of the run", last.month));
            }
        errs.extend(self.macro_spec.problems(self.total_months()));
        for kind in ActorKind::ALL {
            if let DeciderKind::Llm { model, .. } = self.deciders.get(kind)
                && model.trim().is_empty() {
                    errs.push(format!("the llm decider for {kind:?} needs a model name"));
                }
        }
        if errs.is_empty() { Ok(()) } else { Err(Error::Invalid(errs)) }
    }

    /// Total simulated months including warm-up.
    pub fn total_months(&self) -> u32 {
        (self.warmup_years + self.years) * MONTHS_PER_YEAR
    }

    /// Calendar year of the first measured month (the same as `start_year`).
    pub fn first_measured_year(&self) -> Option<i32> {
        self.start_year
    }

    /// Latest county resident count in the bundled sources published before the January origin.
    pub fn opening_county_population(&self) -> Option<u32> {
        let county = self.historical_county.as_deref()?;
        let year = self.month0_year()?;
        let column = match year {
            2012.. => 3, // County counts from the 2010 Census were released in 2011.
            2010..=2011 => 4, // The July 2008 estimates were released in March 2009.
            _ => return None,
        };
        let row = include_str!("../../../data/states/county_markets.csv").lines().skip(1)
            .find(|row| row.split(',').nth(1) == Some(county))?;
        Some(row.split(',').nth(column)?.parse().expect("embedded county population"))
    }

    /// Calendar year that simulation month 0 stands for, if `start_year` is set.
    pub fn month0_year(&self) -> Option<i32> {
        self.start_year.map(|y| y - self.warmup_years as i32)
    }

    /// Dated parameter changes: policy changes' `param_overrides` and the `param_schedule`, merged by month
    /// and sorted. A schedule entry for a year before month 0 applies from month 0.
    pub fn param_events(&self) -> Result<Vec<(Month, BTreeMap<String, f64>)>> {
        let mut by: BTreeMap<Month, BTreeMap<String, f64>> = BTreeMap::new();
        for c in self.policy.changes() {
            if !c.param_overrides.is_empty() {
                by.entry(c.month).or_default().extend(c.param_overrides.iter().map(|(k, v)| (k.clone(), *v)));
            }
        }
        if !self.param_schedule.is_empty() {
            let m0 = self.month0_year().ok_or_else(|| Error::Invalid(vec!["param_schedule needs start_year".into()]))?;
            for ps in &self.param_schedule {
                for (y, v) in &ps.values {
                    let year: i32 = y.parse().map_err(|_| Error::Invalid(vec![format!("param_schedule {}: year `{y}` is not a number", ps.key)]))?;
                    let m = Month(((year - m0).max(0) as u32) * MONTHS_PER_YEAR);
                    by.entry(m).or_default().insert(ps.key.clone(), *v);
                }
            }
        }
        Ok(by.into_iter().collect())
    }

    /// First month that is reported (end of warm-up).
    pub fn warmup_months(&self) -> Month {
        Month(self.warmup_years * MONTHS_PER_YEAR)
    }

    /// The seed of run `run_index`; identical across scenarios with the same base `seed`.
    pub fn run_seed(&self, run_index: u32) -> u64 {
        rng::run_seed(self.seed, run_index)
    }

    /// The default parameters with this scenario's overrides applied.
    pub fn effective_params(&self, base: &ParamSet) -> Result<ParamSet> {
        base.with_overrides(&self.param_overrides)
    }
}

#[cfg(test)]
#[allow(clippy::field_reassign_with_default)]
mod tests {
    use super::*;
    use crate::policy::{Policy, PublicCoverage, SafetyNet};

    #[test]
    fn default_round_trips_through_toml() {
        let s = Scenario::default();
        let text = s.to_toml_string().unwrap();
        let back = Scenario::from_toml_str(&text).unwrap();
        assert_eq!(s, back, "{text}");
    }

    #[test]
    fn rich_scenario_round_trips() {
        let mut s = Scenario::default();
        s.name = "free_market_no_emtala".into();
        let mut fm = Policy::free_market();
        fm.emergency.emtala = false;
        fm.safety_net = SafetyNet::BornSickBackstop;
        s.policy = PolicyTimeline::constant(fm);
        s.param_overrides.insert("sim.discount_rate_annual".into(), 0.05);
        s.deciders.consumer = DeciderKind::Llm { sample: Some(500), model: "some-model".into() };
        s.deciders.insurer = DeciderKind::Optimizer;
        s.deciders.firm = DeciderKind::Llm { sample: None, model: "m2".into() };
        let text = s.to_toml_string().unwrap();
        assert_eq!(Scenario::from_toml_str(&text).unwrap(), s, "{text}");
    }

    #[test]
    fn partial_file_uses_defaults() {
        let s = Scenario::from_toml_str(
            r#"
name = "tiny"
population_size = 1000
runs = 3

[policy.initial.coverage]
kind = "single_payer"

[[policy.changes]]
month = 12
label = "back to current"
[policy.changes.patch.coverage]
kind = "current_us"
medicare = true
medicaid = true
aca_subsidies = false

[deciders.consumer]
kind = "llm"
sample = 50
model = "x"
"#,
        )
        .unwrap();
        assert_eq!(s.name, "tiny");
        assert_eq!(s.years, 10);
        assert_eq!(s.policy.initial().coverage, PublicCoverage::SinglePayer);
        assert!(s.policy.initial().emergency.emtala);
        assert!(matches!(s.policy.policy_at(Month(12)).coverage, PublicCoverage::CurrentUs { aca_subsidies: false, .. }));
        assert_eq!(s.deciders.insurer, DeciderKind::RuleBased);
        assert_eq!(s.deciders.get(ActorKind::Consumer), &DeciderKind::Llm { sample: Some(50), model: "x".into() });
    }

    #[test]
    fn validation_reports_all_problems() {
        let err = Scenario::from_toml_str("population_size = 0\nruns = 0\n").unwrap_err();
        match err {
            Error::Invalid(v) => assert_eq!(v.len(), 2, "{v:?}"),
            e => panic!("{e}"),
        }
        assert!(matches!(Scenario::from_toml_str("population_sizee = 5"), Err(Error::Toml { .. })), "typos are rejected");
    }

    #[test]
    fn run_seeds_are_shared_across_scenarios_with_same_seed() {
        let a = Scenario::default();
        let mut b = Scenario::default();
        b.name = "other".into();
        assert_eq!(a.run_seed(3), b.run_seed(3));
        assert_ne!(a.run_seed(3), a.run_seed(4));
        assert_eq!(a.total_months(), 180);
        assert_eq!(a.warmup_months(), Month(60));
    }

    #[test]
    fn effective_params_apply_overrides() {
        let base = ParamSet::from_toml_str(
            "[[param]]\nkey=\"k\"\nvalue=1\nlow=0\nhigh=2\nsource=\"s\"\nevidence=\"estimated\"\n",
        )
        .unwrap();
        let mut s = Scenario::default();
        s.param_overrides.insert("k".into(), 1.5);
        assert_eq!(s.effective_params(&base).unwrap().get("k"), 1.5);
        s.param_overrides.insert("k".into(), 5.0);
        assert!(s.effective_params(&base).is_err());
    }

    #[test]
    fn baseline_file_parses() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scenarios/baseline_us.toml");
        let s = Scenario::load(path).unwrap();
        assert_eq!(s.policy.initial(), &Policy::default());
        assert!(s.policy.changes().is_empty());
    }
}
