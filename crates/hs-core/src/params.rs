//! Parameter registry with provenance.
//!
//! **Every numeric assumption of the model lives in `params/*.toml`**, with a
//! source and an evidence grade. Code must never hard-code a modelling
//! number; it asks the [`ParamSet`] by key. See `params/README.md`.
//!
//! Parameters are read once per scenario into a [`ParamSet`] (a `BTreeMap`
//! keyed by dotted names such as `"health.diabetes.incidence_per_1000"`).
//! Lookups hash/compare strings, so domain crates should resolve the numbers
//! they need into plain struct fields at construction time, not call
//! [`ParamSet::get`] inside per-person loops.

use crate::error::{Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// How well a parameter value is supported.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Evidence {
    /// Taken directly from a published statistic or statute for the quantity itself.
    Measured,
    /// Derived or fitted from data that is related but not the same quantity
    /// (a transformation, a meta-analysis, calibration output).
    Estimated,
    /// No good source; a modelling guess. The range must be wide.
    Assumption,
}

/// One named, sourced model parameter.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Param {
    /// Unique dotted key, e.g. `sim.discount_rate_annual`.
    pub key: String,
    /// Default value used when a scenario does not override it.
    pub value: f64,
    /// Lowest plausible value (lower bound for sensitivity sweeps).
    pub low: f64,
    /// Highest plausible value (upper bound for sensitivity sweeps).
    pub high: f64,
    /// Unit of the value, free text (`"fraction"`, `"USD/year"`, `"per 1000 person-years"`).
    #[serde(default)]
    pub unit: String,
    /// Citation or `"none; guess"`.
    pub source: String,
    /// Evidence grade.
    pub evidence: Evidence,
    /// Anything a reader needs to interpret the number.
    #[serde(default)]
    pub note: String,
}

impl Param {
    /// Check `low <= value <= high`, finiteness and non-empty key/source.
    pub fn validate(&self) -> Result<()> {
        let bad = |reason: &str| Error::Param { key: self.key.clone(), reason: reason.to_string() };
        if self.key.trim().is_empty() {
            return Err(bad("empty key"));
        }
        if !(self.value.is_finite() && self.low.is_finite() && self.high.is_finite()) {
            return Err(bad("value, low and high must be finite"));
        }
        if self.low > self.high {
            return Err(bad(&format!("low ({}) > high ({})", self.low, self.high)));
        }
        if self.value < self.low || self.value > self.high {
            return Err(bad(&format!(
                "value {} outside range [{}, {}]",
                self.value, self.low, self.high
            )));
        }
        if self.source.trim().is_empty() {
            return Err(bad("empty source (write \"none; guess\" if there is none)"));
        }
        if self.evidence == Evidence::Assumption && self.low == self.high {
            return Err(bad("an Assumption must have a range (low < high)"));
        }
        Ok(())
    }
}

/// A parameter and its sweep bounds, as used by sensitivity analysis.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SweepRange {
    /// Parameter key.
    pub key: String,
    /// Lower bound.
    pub low: f64,
    /// Upper bound.
    pub high: f64,
    /// Current (default or overridden) value.
    pub value: f64,
}

#[derive(Deserialize)]
struct ParamFile {
    #[serde(default)]
    param: Vec<Param>,
}

/// The full set of parameters for a run, after scenario overrides.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ParamSet {
    params: BTreeMap<String, Param>,
    /// Keys whose value was replaced by an override, with the default they replaced.
    overridden: BTreeMap<String, f64>,
}

impl ParamSet {
    /// An empty set.
    pub fn new() -> Self {
        Self::default()
    }

    /// Build from already-parsed parameters, validating each and rejecting duplicates.
    pub fn from_params(params: impl IntoIterator<Item = Param>) -> Result<Self> {
        let mut set = ParamSet::new();
        for p in params {
            set.insert(p)?;
        }
        Ok(set)
    }

    /// Add one parameter (validated; duplicate keys are an error).
    pub fn insert(&mut self, p: Param) -> Result<()> {
        p.validate()?;
        if self.params.contains_key(&p.key) {
            return Err(Error::Param { key: p.key, reason: "defined more than once".into() });
        }
        self.params.insert(p.key.clone(), p);
        Ok(())
    }

    /// Parse one TOML document (an array of `[[param]]` tables) and add its entries.
    /// `origin` is only used in error messages.
    pub fn add_toml_str(&mut self, origin: &str, text: &str) -> Result<()> {
        let file: ParamFile = toml::from_str(text)
            .map_err(|e| Error::Toml { origin: origin.to_string(), message: e.to_string() })?;
        for p in file.param {
            self.insert(p)?;
        }
        Ok(())
    }

    /// Parse a single TOML document into a new set.
    pub fn from_toml_str(text: &str) -> Result<Self> {
        let mut set = ParamSet::new();
        set.add_toml_str("<string>", text)?;
        Ok(set)
    }

    /// Load every `*.toml` file under `dir`, recursively, in sorted path order.
    /// Pass the repo's `params/` directory. A key defined in two files is an error.
    pub fn load_dir(dir: impl AsRef<Path>) -> Result<Self> {
        let dir = dir.as_ref();
        let mut files = Vec::new();
        collect_toml(dir, &mut files)?;
        files.sort();
        let mut set = ParamSet::new();
        for f in files {
            let text = std::fs::read_to_string(&f).map_err(|e| Error::io(&f, e))?;
            set.add_toml_str(&f.display().to_string(), &text)?;
        }
        Ok(set)
    }

    /// The parameters compiled into the binary (the `bundled` feature): the same files `load_dir` reads
    /// from the workspace `params/` directory, in the same order.
    #[cfg(feature = "bundled")]
    pub fn load_bundled() -> Result<Self> {
        let mut set = ParamSet::new();
        for (name, text) in crate::bundled::params() {
            set.add_toml_str(name, text)?;
        }
        Ok(set)
    }

    /// Number of parameters.
    pub fn len(&self) -> usize {
        self.params.len()
    }

    /// `true` if there are no parameters.
    pub fn is_empty(&self) -> bool {
        self.params.is_empty()
    }

    /// `true` if `key` is defined.
    pub fn contains(&self, key: &str) -> bool {
        self.params.contains_key(key)
    }

    /// Value of `key`, or `None` if undefined.
    pub fn try_get(&self, key: &str) -> Option<f64> {
        self.params.get(key).map(|p| p.value)
    }

    /// Value of `key`.
    ///
    /// # Panics
    /// If `key` is not defined, with a message that names the key and lists
    /// defined keys sharing its first segment. A missing parameter is a
    /// programming error (the code asks for a number nobody documented).
    #[track_caller]
    pub fn get(&self, key: &str) -> f64 {
        match self.params.get(key) {
            Some(p) => p.value,
            None => {
                let prefix = key.split('.').next().unwrap_or(key);
                let near: Vec<&str> =
                    self.params.keys().filter(|k| k.starts_with(prefix)).take(8).map(String::as_str).collect();
                panic!(
                    "parameter '{key}' is not defined in params/*.toml (defined keys starting with '{prefix}': {near:?}). \
                     Add it with a source and evidence grade; do not hard-code the number."
                )
            }
        }
    }

    /// Full definition (range, unit, source) of `key`.
    pub fn param(&self, key: &str) -> Option<&Param> {
        self.params.get(key)
    }

    /// All parameters in key order.
    pub fn iter(&self) -> impl Iterator<Item = &Param> {
        self.params.values()
    }

    /// All keys in order.
    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.params.keys().map(String::as_str)
    }

    /// Replace the value of `key`. Errors if the key is unknown or the new
    /// value lies outside the parameter's `[low, high]` range (widen the range
    /// in the TOML file if you really mean it, or use [`set_unchecked`](Self::set_unchecked)).
    pub fn set(&mut self, key: &str, value: f64) -> Result<()> {
        let p = self.params.get(key).ok_or_else(|| Error::UnknownParam(key.to_string()))?;
        if !value.is_finite() || value < p.low || value > p.high {
            return Err(Error::Param {
                key: key.to_string(),
                reason: format!("override {value} outside range [{}, {}]", p.low, p.high),
            });
        }
        self.set_unchecked(key, value)
    }

    /// Replace the value of `key` without range checking (still must be finite and known).
    pub fn set_unchecked(&mut self, key: &str, value: f64) -> Result<()> {
        if !value.is_finite() {
            return Err(Error::Param { key: key.to_string(), reason: "override must be finite".into() });
        }
        let p = self.params.get_mut(key).ok_or_else(|| Error::UnknownParam(key.to_string()))?;
        self.overridden.entry(key.to_string()).or_insert(p.value);
        p.value = value;
        Ok(())
    }

    /// Apply scenario overrides (range-checked, see [`set`](Self::set)); returns the new set.
    pub fn with_overrides(&self, overrides: &BTreeMap<String, f64>) -> Result<ParamSet> {
        let mut out = self.clone();
        for (k, v) in overrides {
            out.set(k, *v)?;
        }
        Ok(out)
    }

    /// Overridden keys mapped to the default they replaced (for the run manifest).
    pub fn overridden(&self) -> &BTreeMap<String, f64> {
        &self.overridden
    }

    /// Ranges of every parameter that can vary (`low < high`), in key order.
    pub fn sweep_ranges(&self) -> Vec<SweepRange> {
        self.params
            .values()
            .filter(|p| p.low < p.high)
            .map(|p| SweepRange { key: p.key.clone(), low: p.low, high: p.high, value: p.value })
            .collect()
    }

    /// As [`sweep_ranges`](Self::sweep_ranges) but only keys starting with `prefix`.
    pub fn sweep_ranges_with_prefix(&self, prefix: &str) -> Vec<SweepRange> {
        self.sweep_ranges().into_iter().filter(|r| r.key.starts_with(prefix)).collect()
    }

    /// Count of parameters per evidence grade `(measured, estimated, assumption)`.
    pub fn evidence_counts(&self) -> (usize, usize, usize) {
        let mut c = (0, 0, 0);
        for p in self.params.values() {
            match p.evidence {
                Evidence::Measured => c.0 += 1,
                Evidence::Estimated => c.1 += 1,
                Evidence::Assumption => c.2 += 1,
            }
        }
        c
    }

    /// Stable 64-bit fingerprint of every key and current value, recorded in
    /// run manifests so a replay can verify it uses the same parameters.
    pub fn fingerprint(&self) -> u64 {
        let mut h = 0x70_61_72_61_6d_73u64;
        for (k, p) in &self.params {
            h = crate::rng::hash_combine(h, crate::rng::hash_str(k));
            h = crate::rng::hash_combine(h, p.value.to_bits());
        }
        h
    }
}

fn collect_toml(dir: &Path, out: &mut Vec<PathBuf>) -> Result<()> {
    let rd = std::fs::read_dir(dir).map_err(|e| Error::io(dir, e))?;
    for entry in rd {
        let entry = entry.map_err(|e| Error::io(dir, e))?;
        let path = entry.path();
        if path.is_dir() {
            collect_toml(&path, out)?;
        } else if path.extension().is_some_and(|e| e == "toml") {
            out.push(path);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"
[[param]]
key = "a.x"
value = 0.5
low = 0.1
high = 0.9
unit = "fraction"
source = "test"
evidence = "estimated"

[[param]]
key = "a.fixed"
value = 65
low = 65
high = 65
source = "statute"
evidence = "measured"
note = "constant"
"#;

    #[test]
    fn loads_and_gets() {
        let s = ParamSet::from_toml_str(SAMPLE).unwrap();
        assert_eq!(s.len(), 2);
        assert_eq!(s.get("a.x"), 0.5);
        assert_eq!(s.try_get("a.fixed"), Some(65.0));
        assert_eq!(s.try_get("nope"), None);
        assert_eq!(s.param("a.x").unwrap().evidence, Evidence::Estimated);
        assert_eq!(s.evidence_counts(), (1, 1, 0));
    }

    #[test]
    #[should_panic(expected = "parameter 'a.missing' is not defined")]
    fn get_panics_with_clear_message() {
        ParamSet::from_toml_str(SAMPLE).unwrap().get("a.missing");
    }

    #[test]
    fn validation_rejects_bad_ranges() {
        let bad_range = SAMPLE.replace("high = 0.9", "high = 0.4");
        assert!(matches!(ParamSet::from_toml_str(&bad_range), Err(Error::Param { .. })));
        let bad_value = SAMPLE.replace("value = 0.5", "value = 0.95");
        assert!(matches!(ParamSet::from_toml_str(&bad_value), Err(Error::Param { .. })));
        let no_source = SAMPLE.replace("source = \"test\"", "source = \"\"");
        assert!(ParamSet::from_toml_str(&no_source).is_err());
        let fixed_assumption = SAMPLE.replace("evidence = \"measured\"", "evidence = \"assumption\"");
        assert!(ParamSet::from_toml_str(&fixed_assumption).is_err());
        let dup = format!("{SAMPLE}\n{SAMPLE}");
        assert!(ParamSet::from_toml_str(&dup).is_err());
    }

    #[test]
    fn overrides_and_sweeps() {
        let s = ParamSet::from_toml_str(SAMPLE).unwrap();
        let mut ov = BTreeMap::new();
        ov.insert("a.x".to_string(), 0.8);
        let t = s.with_overrides(&ov).unwrap();
        assert_eq!(t.get("a.x"), 0.8);
        assert_eq!(s.get("a.x"), 0.5, "original untouched");
        assert_eq!(t.overridden().get("a.x"), Some(&0.5));
        assert_ne!(s.fingerprint(), t.fingerprint());
        ov.insert("a.x".to_string(), 2.0);
        assert!(s.with_overrides(&ov).is_err());
        ov.clear();
        ov.insert("zzz".to_string(), 1.0);
        assert!(matches!(s.with_overrides(&ov), Err(Error::UnknownParam(_))));
        let ranges = s.sweep_ranges();
        assert_eq!(ranges.len(), 1, "fixed parameters are not swept");
        assert_eq!(ranges[0].key, "a.x");
        assert_eq!((ranges[0].low, ranges[0].high), (0.1, 0.9));
    }

    #[test]
    fn repo_params_directory_is_valid() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../params");
        let s = ParamSet::load_dir(&dir).unwrap();
        assert!(!s.is_empty());
        assert!(s.contains("sim.discount_rate_annual"));
    }

    #[test]
    fn duplicate_across_files_is_an_error() {
        let dir = std::env::temp_dir().join(format!("hs-params-test-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(dir.join("one.toml"), SAMPLE).unwrap();
        std::fs::write(dir.join("sub").join("two.toml"), SAMPLE).unwrap();
        assert!(ParamSet::load_dir(&dir).is_err());
        std::fs::remove_file(dir.join("sub").join("two.toml")).unwrap();
        assert_eq!(ParamSet::load_dir(&dir).unwrap().len(), 2);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
