//! Non-UI logic of the Explore page: objectives, dominance, policy differences.

use crate::analysis::{format_value, Fmt};
use crate::explore_model::{Candidate, KeyNumber, SearchResults};
use hs_core::policy::Policy;
use serde_json::Value;
use std::path::Path;

/// An objective the search can minimise.
#[derive(Clone, Copy, Debug)]
pub struct Objective {
    /// Key in `Candidate::objectives`.
    pub key: &'static str,
    /// Short label.
    pub label: &'static str,
    /// Axis label with the unit.
    pub axis: &'static str,
    /// Number format.
    pub fmt: Fmt,
}

/// The objectives the page knows how to label, in menu order.
pub const OBJECTIVES: [Objective; 6] = [
    Objective { key: "spending_per_capita", label: "Spending per person", axis: "Spending per person ($ per year)", fmt: Fmt::Dollars },
    Objective { key: "deaths_per_100k", label: "Deaths from forgone care", axis: "Deaths from forgone care (per 100,000 people)", fmt: Fmt::Number },
    Objective { key: "uninsured_rate", label: "Uninsured rate", axis: "Uninsured rate (share of people)", fmt: Fmt::Rate },
    Objective { key: "forgone_needs_per_100k", label: "Forgone needs", axis: "Needs forgone (per 100,000 people)", fmt: Fmt::Count },
    Objective { key: "medical_bankruptcies_per_100k", label: "Medical bankruptcies", axis: "Medical bankruptcies (per 100,000 people)", fmt: Fmt::Number },
    Objective { key: "admin_share", label: "Admin share", axis: "Administrative share of all cost", fmt: Fmt::Rate },
];

/// What is known about an objective key (unknown keys are shown by key).
pub fn objective(key: &str) -> Objective {
    OBJECTIVES.iter().find(|o| o.key == key).copied().unwrap_or(Objective { key: "", label: "Other objective", axis: "Other objective", fmt: Fmt::Number })
}

/// The shown name of a candidate.
pub fn candidate_name(c: &Candidate) -> String {
    c.name.clone().unwrap_or_else(|| format!("Candidate {}", c.id))
}

/// Value of an objective, `NaN` when the candidate lacks it.
pub fn value_of(c: &Candidate, key: &str) -> f64 {
    c.objectives.get(key).copied().unwrap_or(f64::NAN)
}

/// Which points are not dominated when every coordinate is minimised.
pub fn non_dominated(points: &[Vec<f64>]) -> Vec<bool> {
    (0..points.len())
        .map(|i| {
            !(0..points.len()).any(|j| {
                j != i && points[j].iter().zip(&points[i]).all(|(a, b)| a <= b) && points[j].iter().zip(&points[i]).any(|(a, b)| a < b)
            })
        })
        .collect()
}

/// The reference candidate (Current US), when the file names one.
pub fn reference(r: &SearchResults) -> Option<&Candidate> {
    r.reference.as_ref().and_then(|id| r.candidates.iter().find(|c| &c.id == id))
}

/// Read a search-results file.
pub fn load(path: &Path) -> Result<SearchResults, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("Cannot read {}: {e}", path.display()))?;
    serde_json::from_str(&text).map_err(|e| format!("{} is not a search result file: {e}", path.display()))
}

/// One difference between two policies.
#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    /// Readable name of the setting.
    pub setting: String,
    /// Value in the base policy.
    pub from: String,
    /// Value in the candidate.
    pub to: String,
}

/// Readable form of a setting path such as `employer.mandate_penalty`.
pub fn humanize_path(path: &str) -> String {
    let parts: Vec<String> = path.split('.').map(|p| p.replace('_', " ")).collect();
    let mut it = parts.into_iter();
    let first = it.next().unwrap_or_default();
    let head: String = first.chars().next().map(|c| c.to_uppercase().collect::<String>() + &first[c.len_utf8()..]).unwrap_or_default();
    let rest: Vec<String> = it.collect();
    if rest.is_empty() { head } else { format!("{head}: {}", rest.join(" ")) }
}

fn show_value(v: &Value) -> String {
    match v {
        Value::Bool(true) => "on".into(),
        Value::Bool(false) => "off".into(),
        Value::Null => "none".into(),
        Value::String(s) => s.replace('_', " "),
        Value::Number(n) => match n.as_f64() {
            Some(x) if x.fract() == 0.0 && x.abs() < 1e15 => format!("{}", x as i64),
            Some(x) if x.abs() >= 100.0 => format!("{x:.0}"),
            Some(x) => format!("{x:.3}").trim_end_matches('0').trim_end_matches('.').to_string(),
            None => n.to_string(),
        },
        other => other.to_string(),
    }
}

fn flatten(prefix: &str, v: &Value, out: &mut Vec<(String, Value)>) {
    match v {
        Value::Object(m) => {
            for (k, x) in m {
                flatten(&if prefix.is_empty() { k.clone() } else { format!("{prefix}.{k}") }, x, out);
            }
        }
        other => out.push((prefix.to_string(), other.clone())),
    }
}

/// Every setting that differs between `base` and `p`, with readable names.
pub fn policy_diff(base: &Policy, p: &Policy) -> Vec<Change> {
    let (mut a, mut b) = (Vec::new(), Vec::new());
    flatten("", &serde_json::to_value(base).unwrap_or(Value::Null), &mut a);
    flatten("", &serde_json::to_value(p).unwrap_or(Value::Null), &mut b);
    let mut out = Vec::new();
    for (k, vb) in &b {
        let va = a.iter().find(|(ka, _)| ka == k).map(|(_, v)| v);
        if va != Some(vb) {
            out.push(Change { setting: humanize_path(k), from: va.map(show_value).unwrap_or_else(|| "none".into()), to: show_value(vb) });
        }
    }
    for (k, va) in &a {
        if !b.iter().any(|(kb, _)| kb == k) {
            out.push(Change { setting: humanize_path(k), from: show_value(va), to: "none".into() });
        }
    }
    out
}

/// A key number as text.
pub fn format_key_number(n: &KeyNumber) -> String {
    let fmt = match n.unit.as_str() {
        "dollars" => Fmt::Dollars,
        "share" => Fmt::Rate,
        "count" => Fmt::Count,
        _ => Fmt::Number,
    };
    format_value(fmt, n.value)
}

/// A short summary of the main differences, for table cells.
pub fn change_summary(changes: &[Change], max: usize) -> String {
    if changes.is_empty() {
        return "Same as Current US".into();
    }
    let mut s: Vec<String> = changes.iter().take(max).map(|c| format!("{} {}", c.setting.to_lowercase(), c.to)).collect();
    if changes.len() > max {
        s.push(format!("and {} more", changes.len() - max));
    }
    s.join("; ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dominance() {
        let pts = vec![vec![1.0, 5.0], vec![2.0, 2.0], vec![3.0, 3.0], vec![5.0, 1.0], vec![2.0, 2.0]];
        // (3,3) is dominated by (2,2); equal points do not dominate each other.
        assert_eq!(non_dominated(&pts), vec![true, true, false, true, true]);
    }

    #[test]
    fn policy_differences_are_readable() {
        let base = Policy::current_us();
        assert!(policy_diff(&base, &base).is_empty());
        let d = policy_diff(&base, &Policy::single_payer());
        assert!(!d.is_empty());
        assert!(d.iter().all(|c| !c.setting.contains('_') && c.from != c.to));
        assert_eq!(humanize_path("employer.mandate_penalty"), "Employer: mandate penalty");
    }

    #[test]
    fn results_round_trip() {
        let r = SearchResults {
            candidates: vec![Candidate {
                id: "a".into(),
                name: None,
                policy: Policy::current_us(),
                objectives: [("admin_share".to_string(), 0.1)].into(),
                non_dominated: true,
                robustness: Some(0.5),
            }],
            ..Default::default()
        };
        let back: SearchResults = serde_json::from_str(&serde_json::to_string(&r).unwrap_or_default()).unwrap_or_default();
        assert_eq!(back.candidates.len(), 1);
        assert_eq!(candidate_name(&back.candidates[0]), "Candidate a");
    }
}
