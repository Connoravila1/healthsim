//! Scenario editing without UI: a draft that keeps one full policy per regime
//! (initial plus each dated change) so forms can edit plain `Policy` values,
//! and turns them back into a validated `Scenario` with minimal patches.

use hs_core::error::Error;
use hs_core::macroecon::{InsurerSelector, Shock, ShockKind};
use hs_core::params::ParamSet;
use hs_core::policy::{Deductible, Policy, PolicyChange, PolicyPatch, PolicyTimeline, PublicCoverage};
use hs_core::scenario::{DeciderKind, Scenario};
use hs_core::units::{Money, Month};
use std::collections::BTreeMap;

/// One policy regime: in force from `month` (stage 0 is the initial policy, month 0).
#[derive(Clone, Debug, PartialEq)]
pub struct Stage {
    /// Simulation month including warm-up.
    pub month: u32,
    /// Label (empty for the initial stage).
    pub label: String,
    /// The complete policy in force.
    pub policy: Policy,
}

/// A scenario being edited.
#[derive(Clone, Debug, PartialEq)]
pub struct ScenarioDraft {
    /// Everything except the policy (its timeline field is rebuilt from `stages`).
    pub scenario: Scenario,
    /// Initial policy and dated changes, as complete policies.
    pub stages: Vec<Stage>,
}

impl ScenarioDraft {
    /// Start editing `s`.
    pub fn from_scenario(s: &Scenario) -> ScenarioDraft {
        let mut stages = vec![Stage { month: 0, label: String::new(), policy: s.policy.initial().clone() }];
        for c in s.policy.changes() {
            stages.push(Stage { month: c.month.0, label: c.label.clone(), policy: s.policy.policy_at(c.month).clone() });
        }
        ScenarioDraft { scenario: s.clone(), stages }
    }

    /// A draft with a different policy from the start (for presets).
    pub fn with_policy(name: &str, description: &str, policy: Policy) -> ScenarioDraft {
        let scenario = Scenario { name: name.into(), description: description.into(), ..Scenario::default() };
        ScenarioDraft {
            scenario,
            stages: vec![Stage { month: 0, label: String::new(), policy }],
        }
    }

    /// Add a regime change at `month` that starts from the policy in force there.
    pub fn add_change(&mut self, month: u32, label: &str) -> usize {
        let base = self.policy_at(month).clone();
        self.stages.push(Stage { month, label: label.to_string(), policy: base });
        self.sort_stages();
        self.stages.iter().position(|s| s.month == month && s.label == label).unwrap_or(self.stages.len() - 1)
    }

    /// Remove change `i` (the initial stage cannot be removed).
    pub fn remove_stage(&mut self, i: usize) {
        if i > 0 && i < self.stages.len() {
            self.stages.remove(i);
        }
    }

    /// Keep changes sorted by month (stable); stage 0 stays first.
    pub fn sort_stages(&mut self) {
        self.stages[1..].sort_by_key(|s| s.month);
    }

    /// The policy in force during `month` according to the draft.
    pub fn policy_at(&self, month: u32) -> &Policy {
        let mut cur = &self.stages[0].policy;
        for s in &self.stages[1..] {
            if s.month <= month {
                cur = &s.policy;
            }
        }
        cur
    }

    /// Build the scenario (validated). Errors list every problem.
    pub fn to_scenario(&self) -> Result<Scenario, Vec<String>> {
        let mut changes = Vec::new();
        let mut sorted = self.stages.clone();
        sorted[1..].sort_by_key(|s| s.month);
        for w in sorted.windows(2) {
            let patch = PolicyPatch::between(&w[0].policy, &w[1].policy).map_err(|e| vec![e.to_string()])?;
            changes.push(PolicyChange { month: Month(w[1].month), patch, label: w[1].label.clone(), param_overrides: Default::default() });
        }
        let mut s = self.scenario.clone();
        s.policy = PolicyTimeline::new(sorted[0].policy.clone(), changes).map_err(errors_of)?;
        s.validate().map_err(errors_of)?;
        Ok(s)
    }

    /// Validation messages (empty when the draft is runnable).
    pub fn problems(&self) -> Vec<String> {
        self.to_scenario().err().unwrap_or_default()
    }

    /// TOML text of the scenario, or the validation problems.
    pub fn to_toml(&self) -> Result<String, Vec<String>> {
        self.to_scenario()?.to_toml_string().map_err(|e| vec![e.to_string()])
    }

    /// Override a parameter (range-checked against the registry). Returns an error text if refused.
    pub fn set_override(&mut self, params: &ParamSet, key: &str, value: f64) -> Result<(), String> {
        let p = params.param(key).ok_or_else(|| format!("unknown parameter '{key}'"))?;
        if !value.is_finite() || value < p.low || value > p.high {
            return Err(format!("{value} is outside the plausible range [{}, {}]", p.low, p.high));
        }
        self.scenario.param_overrides.insert(key.to_string(), value);
        Ok(())
    }

    /// Drop an override.
    pub fn remove_override(&mut self, key: &str) {
        self.scenario.param_overrides.remove(key);
    }
}

fn errors_of(e: Error) -> Vec<String> {
    match e {
        Error::Invalid(v) => v,
        other => vec![other.to_string()],
    }
}

/// Built-in policy starting points: `(name, description, policy)`.
pub fn policy_presets() -> Vec<(&'static str, &'static str, Policy)> {
    let mut no_emtala = Policy::free_market();
    no_emtala.emergency.emtala = false;
    let cat = Policy {
        coverage: PublicCoverage::UniversalCatastrophic {
            deductible: Deductible::IncomeScaled { threshold: Money::from_whole_dollars(2_000), rate: 0.1 },
        },
        ..Policy::default()
    };
    vec![
        ("Current US", "Medicare, Medicaid and ACA subsidies as they are", Policy::current_us()),
        ("Mostly free market", "No public programs, no tax preferences, minimal rules; EMTALA stays on", Policy::free_market()),
        ("Free market, no EMTALA", "As above with the emergency-care obligation removed", no_emtala),
        ("Single payer", "One public insurer, all-payer rates at Medicare level", Policy::single_payer()),
        (
            "Universal basic",
            "A basic benefit for everyone with private top-ups",
            Policy { coverage: PublicCoverage::UniversalBasic, ..Policy::default() },
        ),
        ("Universal catastrophic", "Public cover above an income-scaled deductible", cat),
        (
            "Mandate with subsidies",
            "Individual mandate with income-scaled subsidies (Swiss or Dutch style)",
            Policy { coverage: PublicCoverage::MandateSubsidy, ..Policy::default() },
        ),
    ]
}

/// Number of differing leaf settings per top-level policy section, against the current US policy.
pub fn changes_from_current_us(p: &Policy) -> BTreeMap<String, usize> {
    let (Ok(a), Ok(b)) = (toml::Table::try_from(p), toml::Table::try_from(Policy::default())) else {
        return BTreeMap::new();
    };
    a.iter()
        .map(|(k, v)| (k.clone(), b.get(k).map(|d| diff_count(v, d)).unwrap_or(1)))
        .collect()
}

fn diff_count(a: &toml::Value, b: &toml::Value) -> usize {
    match (a, b) {
        (toml::Value::Table(x), toml::Value::Table(y)) => {
            let mut keys: Vec<&String> = x.keys().chain(y.keys()).collect();
            keys.sort();
            keys.dedup();
            keys.into_iter()
                .map(|k| match (x.get(k), y.get(k)) {
                    (Some(p), Some(q)) => diff_count(p, q),
                    _ => 1,
                })
                .sum()
        }
        _ => usize::from(a != b),
    }
}

/// Model assigned to new LLM deciders.
pub const DEFAULT_MODEL: &str = hs_llm::DEFAULT_MODEL;

/// The pick-list of models, as `(menu label, model id)`.
pub fn supported_models() -> Vec<(&'static str, &'static str)> {
    hs_llm::SUPPORTED_MODELS.iter().map(|(id, label)| (*label, *id)).collect()
}

/// Menu label for a model id (`None` when it is not in the pick-list, i.e. "Other").
pub fn model_label(id: &str) -> Option<&'static str> {
    hs_llm::SUPPORTED_MODELS.iter().find(|(m, _)| *m == id).map(|(_, l)| *l)
}

/// The name of a decider's variant.
pub fn decider_name(k: &DeciderKind) -> &'static str {
    match k {
        DeciderKind::RuleBased => "Rule-based",
        DeciderKind::Optimizer => "Optimizer",
        DeciderKind::Learned => "Learned",
        DeciderKind::Llm { .. } => "LLM",
    }
}

/// Variant names in menu order.
pub const DECIDER_NAMES: [&str; 4] = ["Rule-based", "Optimizer", "Learned", "LLM"];

/// A decider of the named variant, keeping LLM settings when the variant stays LLM.
pub fn decider_from_name(name: &str, previous: &DeciderKind) -> DeciderKind {
    match name {
        "Optimizer" => DeciderKind::Optimizer,
        "Learned" => DeciderKind::Learned,
        "LLM" => match previous {
            DeciderKind::Llm { .. } => previous.clone(),
            _ => DeciderKind::Llm { sample: Some(500), model: DEFAULT_MODEL.to_string() },
        },
        _ => DeciderKind::RuleBased,
    }
}

/// Names of the shock types the editor can add.
pub const SHOCK_NAMES: [&str; 4] = ["Pandemic", "Financial crisis", "Insurer failure", "Custom"];

/// A new shock of the named type at `month`, with illustrative settings the user then edits.
pub fn new_shock(name: &str, month: u32) -> Shock {
    let kind = match name {
        "Pandemic" => ShockKind::Pandemic {
            attack_rate: 0.3,
            ifr_by_age_ref: "health.pandemic.ifr".into(),
            duration_months: 12,
            elective_suspension_months: 3,
            capacity_surge: 0.2,
        },
        "Financial crisis" => ShockKind::FinancialCrisis { severity: 0.5 },
        "Insurer failure" => ShockKind::InsurerFailure { selector: InsurerSelector::LargestByEnrollment },
        _ => ShockKind::Custom { key: "custom".into(), value: 1.0 },
    };
    Shock { month: Month(month), kind }
}

/// Name of a shock type.
pub fn shock_name(k: &ShockKind) -> &'static str {
    match k {
        ShockKind::Pandemic { .. } => "Pandemic",
        ShockKind::FinancialCrisis { .. } => "Financial crisis",
        ShockKind::InsurerFailure { .. } => "Insurer failure",
        ShockKind::Custom { .. } => "Custom",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hs_core::policy::SafetyNet;

    #[test]
    fn draft_round_trips_a_scenario_with_changes() {
        let mut d = ScenarioDraft::with_policy("transition", "10 years then single payer", Policy::default());
        let i = d.add_change(120, "switch to single payer");
        d.stages[i].policy = Policy::single_payer();
        let j = d.add_change(150, "back to current");
        d.stages[j].policy = Policy::default();
        d.scenario.warmup_years = 5;
        d.scenario.years = 20;
        let s = d.to_scenario().unwrap();
        assert_eq!(s.policy.changes().len(), 2);
        assert_eq!(s.policy.policy_at(Month(130)), &Policy::single_payer());
        assert_eq!(s.policy.policy_at(Month(200)), &Policy::default());
        // Through TOML text and back into a draft.
        let text = d.to_toml().unwrap();
        let back = ScenarioDraft::from_scenario(&Scenario::from_toml_str(&text).unwrap());
        assert_eq!(back.stages.len(), 3);
        assert_eq!(back.stages[1].policy, Policy::single_payer());
        assert_eq!(back.stages[1].month, 120);
        assert_eq!(back.to_scenario().unwrap(), s);
    }

    #[test]
    fn stage_edits_do_not_leak_between_regimes() {
        let mut d = ScenarioDraft::with_policy("x", "", Policy::default());
        let i = d.add_change(60, "c");
        d.stages[i].policy.emergency.emtala = false;
        assert!(d.policy_at(59).emergency.emtala);
        assert!(!d.policy_at(60).emergency.emtala);
        d.remove_stage(0);
        assert_eq!(d.stages.len(), 2, "the initial stage stays");
        d.remove_stage(1);
        assert_eq!(d.stages.len(), 1);
    }

    #[test]
    fn invalid_drafts_report_problems() {
        let mut d = ScenarioDraft::with_policy("x", "", Policy::default());
        d.scenario.runs = 0;
        d.scenario.deciders.consumer = DeciderKind::Llm { sample: None, model: " ".into() };
        d.add_change(100_000, "too late");
        let p = d.problems();
        assert!(p.iter().any(|m| m.contains("runs")), "{p:?}");
        assert!(p.iter().any(|m| m.contains("model")), "{p:?}");
        assert!(p.iter().any(|m| m.contains("after the end")), "{p:?}");
        d.stages[0].policy.insurance.mlr_min = 4.0;
        assert!(d.to_toml().is_err());
    }

    #[test]
    fn overrides_are_range_checked() {
        let params = ParamSet::from_toml_str(
            "[[param]]\nkey=\"k\"\nvalue=1\nlow=0\nhigh=2\nsource=\"s\"\nevidence=\"estimated\"\n",
        )
        .unwrap();
        let mut d = ScenarioDraft::with_policy("x", "", Policy::default());
        d.set_override(&params, "k", 1.5).unwrap();
        assert!(d.set_override(&params, "k", 3.0).is_err());
        assert!(d.set_override(&params, "nope", 1.0).is_err());
        assert_eq!(d.to_scenario().unwrap().param_overrides["k"], 1.5);
        d.remove_override("k");
        assert!(d.scenario.param_overrides.is_empty());
    }

    #[test]
    fn presets_are_valid_and_counted() {
        for (name, _, p) in policy_presets() {
            p.validate().unwrap_or_else(|e| panic!("{name}: {e}"));
            let d = ScenarioDraft::with_policy("p", "", p);
            d.to_scenario().unwrap();
        }
        let none: usize = changes_from_current_us(&Policy::default()).values().sum();
        assert_eq!(none, 0);
        let fm = changes_from_current_us(&Policy::free_market());
        assert!(fm["coverage"] >= 1 && fm["insurance"] >= 5 && fm["emergency"] == 0);
        let sn = Policy { safety_net: SafetyNet::None, ..Policy::default() };
        assert_eq!(changes_from_current_us(&sn)["safety_net"], 1);
    }

    #[test]
    fn decider_variants() {
        let llm = DeciderKind::Llm { sample: Some(10), model: "m".into() };
        assert_eq!(decider_from_name("LLM", &llm), llm);
        assert_eq!(decider_from_name("Optimizer", &llm), DeciderKind::Optimizer);
        assert_eq!(decider_name(&llm), "LLM");
        assert!(matches!(new_shock("Pandemic", 3).kind, ShockKind::Pandemic { .. }));
        match decider_from_name("LLM", &DeciderKind::RuleBased) {
            DeciderKind::Llm { model, .. } => assert_eq!(model, "claude-sonnet-5-5"),
            other => panic!("{other:?}"),
        }
        assert_eq!(model_label("claude-opus-5-5"), Some("Claude Opus 5.5"));
        assert_eq!(model_label("something-else"), None);
    }
}
