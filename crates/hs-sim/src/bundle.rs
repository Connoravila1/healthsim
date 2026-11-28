//! Precomputed results shipped with the web app: every standard scenario run with the same seeds as the
//! reference (`baseline_us`), so the app can show paired comparisons the moment it opens.
//!
//! `healthsim-cli bundle` writes a [`ResultBundle`] as a directory of compact JSON files (see `docs/WEB.md`) that the
//! web app serves next to itself and fetches at startup.

use crate::montecarlo::run_scenario;
use crate::world::SimOptions;
use hs_core::error::{Error, Result};
use hs_core::metrics::RunResult;
use hs_core::params::ParamSet;
use hs_core::scenario::Scenario;
use serde::{Deserialize, Serialize};

/// Bumped when the layout of [`ResultBundle`] changes.
pub const BUNDLE_VERSION: u32 = 1;

/// The scenario every other one is compared against.
pub const REFERENCE: &str = "baseline_us";

/// Sizes of a bundle's runs.
#[derive(Clone, Debug, PartialEq)]
pub struct BundleOptions {
    /// People per run.
    pub people: u32,
    /// Monte-Carlo runs per scenario.
    pub runs: u32,
    /// Measured years.
    pub years: u32,
    /// Life histories kept per run (they dominate the file size).
    pub life_history_sample: u32,
}

impl Default for BundleOptions {
    fn default() -> Self {
        BundleOptions { people: 20_000, runs: 2, years: 20, life_history_sample: 4 }
    }
}

/// One scenario's results: a file of the bundle.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BundledSet {
    /// UTC `YYYYMMDD-HHMMSS` when the bundle was made.
    pub created: String,
    /// The scenario that ran, as TOML (with the bundle's sizes applied).
    pub scenario: String,
    /// One result per Monte-Carlo run.
    pub runs: Vec<RunResult>,
}

impl BundledSet {
    /// Parse one set's file.
    pub fn from_json(text: &str) -> Result<BundledSet> {
        Ok(serde_json::from_str(text)?)
    }
}

/// Where a scenario's results are, in the bundle's `index.json`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct IndexEntry {
    /// Scenario name.
    pub name: String,
    /// File name next to the index.
    pub file: String,
    /// Size of the file in bytes.
    pub bytes: u64,
}

/// The bundle's table of contents (`index.json`). The app fetches it first, then each set's file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BundleIndex {
    /// [`BUNDLE_VERSION`].
    pub version: u32,
    /// UTC `YYYYMMDD-HHMMSS` when it was made.
    pub created: String,
    /// People per run.
    pub people: u32,
    /// Name of the reference scenario (first in `sets`).
    pub reference: String,
    /// The files, reference first, then the rest by name.
    pub sets: Vec<IndexEntry>,
}

impl BundleIndex {
    /// Parse and check the version.
    pub fn from_json(text: &str) -> Result<BundleIndex> {
        let b: BundleIndex = serde_json::from_str(text)?;
        if b.version != BUNDLE_VERSION {
            return Err(Error::Invalid(vec![format!("result bundle version {} (this build reads {BUNDLE_VERSION})", b.version)]));
        }
        Ok(b)
    }
}

/// Paired results for a set of scenarios.
#[derive(Clone, Debug, PartialEq)]
pub struct ResultBundle {
    /// UTC `YYYYMMDD-HHMMSS` when it was made.
    pub created: String,
    /// People per run.
    pub people: u32,
    /// Name of the reference scenario (first in `sets`).
    pub reference: String,
    /// `(name, results)`, reference first, then the rest by name.
    pub sets: Vec<(String, BundledSet)>,
}

impl ResultBundle {
    /// Write `index.json` and one compact JSON file per scenario into `dir` (created if needed), and return the index.
    /// One file per scenario keeps each well under a static host's per-file limit and lets the app show the
    /// reference while the rest load.
    pub fn write_dir(&self, dir: impl AsRef<std::path::Path>) -> Result<BundleIndex> {
        let dir = dir.as_ref();
        let io = |e: std::io::Error| Error::Invalid(vec![format!("{}: {e}", dir.display())]);
        std::fs::create_dir_all(dir).map_err(io)?;
        let mut sets = Vec::with_capacity(self.sets.len());
        for (name, set) in &self.sets {
            let file = format!("{name}.json");
            let text = serde_json::to_string(set)?;
            std::fs::write(dir.join(&file), &text).map_err(io)?;
            sets.push(IndexEntry { name: name.clone(), file, bytes: text.len() as u64 });
        }
        let index = BundleIndex { version: BUNDLE_VERSION, created: self.created.clone(), people: self.people, reference: self.reference.clone(), sets };
        std::fs::write(dir.join("index.json"), serde_json::to_string(&index)?).map_err(io)?;
        Ok(index)
    }
}

/// A run without what the app never reads: market events keep their month, kind and description but lose the full
/// business model and product design (about two thirds of a run's size). Everything the pages show is unchanged.
pub fn trimmed(mut run: RunResult) -> RunResult {
    for e in &mut run.market_history.events {
        e.model = None;
        e.spec = None;
    }
    run
}

/// The scenarios directly in `dir` (not `history/`), validated, reference first, the rest by file name.
pub fn standard_scenarios(dir: impl AsRef<std::path::Path>) -> Result<Vec<Scenario>> {
    let dir = dir.as_ref();
    let mut files: Vec<_> = std::fs::read_dir(dir)
        .map_err(|e| Error::Invalid(vec![format!("cannot read {}: {e}", dir.display())]))?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file() && p.extension().is_some_and(|e| e == "toml"))
        .collect();
    files.sort();
    let mut all = files.iter().map(Scenario::load).collect::<Result<Vec<_>>>()?;
    all.sort_by_key(|s| s.name != REFERENCE);
    if all.first().is_none_or(|s| s.name != REFERENCE) {
        return Err(Error::Invalid(vec![format!("{} has no {REFERENCE}.toml", dir.display())]));
    }
    Ok(all)
}

/// Run every scenario at the bundle's sizes. All share the reference's seed, so run `i` of each sees the same
/// people, illnesses and macro path. `progress(scenario, run, fraction)` may return `false` to stop.
pub fn build(scenarios: Vec<Scenario>, params: &ParamSet, opts: &BundleOptions, progress: &(dyn Fn(&str, u32, f32) -> bool + Sync)) -> Result<ResultBundle> {
    let seed = scenarios.first().map(|s| s.seed).ok_or_else(|| Error::Invalid(vec!["no scenarios".into()]))?;
    let reference = scenarios[0].name.clone();
    let created = crate::timestamp();
    let mut sets = Vec::with_capacity(scenarios.len());
    for mut s in scenarios {
        s.seed = seed;
        s.population_size = opts.people;
        s.runs = opts.runs;
        s.years = opts.years;
        s.life_history_sample = opts.life_history_sample;
        let name = s.name.clone();
        let (runs, _) = run_scenario(&s, params, &SimOptions::default(), &|run, f| progress(&name, run, f))
            .map_err(|e| Error::Invalid(vec![format!("{name}: {e} (a scenario with dated policy changes needs enough --years to reach them)")]))?;
        let runs = runs.into_iter().map(trimmed).collect();
        sets.push((name, BundledSet { created: created.clone(), scenario: s.to_toml_string()?, runs }));
    }
    Ok(ResultBundle { created, people: opts.people, reference, sets })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::{default_params_dir, load_params};

    fn tiny() -> BundleOptions {
        BundleOptions { people: 1_500, runs: 1, years: 1, life_history_sample: 2 }
    }

    #[test]
    fn standard_scenarios_start_with_the_reference_and_skip_history() {
        let dir = default_params_dir().join("../scenarios");
        let all = standard_scenarios(dir).unwrap();
        assert_eq!(all[0].name, REFERENCE);
        assert!(all.len() >= 10);
        assert!(all.iter().all(|s| !s.name.starts_with("us_20") || s.name == "us_2008_crisis" || s.name == "us_covid"));
    }

    #[test]
    fn a_bundle_pairs_scenarios_and_survives_json() {
        let params = load_params(default_params_dir()).unwrap();
        let dir = default_params_dir().join("../scenarios");
        let mut all = standard_scenarios(dir).unwrap();
        all.truncate(1);
        let mut other = all[0].clone();
        other.name = "variant".into();
        other.seed = 7; // the bundle overrides it with the reference's
        other.policy = hs_core::policy::PolicyTimeline::constant(hs_core::policy::Policy::single_payer());
        all.push(other);
        let b = build(all, &params, &tiny(), &|_, _, _| true).unwrap();
        assert_eq!(b.sets.len(), 2);
        let (first, second) = (&b.sets[0].1, &b.sets[1].1);
        assert_eq!(first.runs[0].seed, second.runs[0].seed, "paired seeds");
        assert_eq!(first.runs[0].years.len(), 1);
        assert!(b.sets.iter().flat_map(|(_, s)| &s.runs).flat_map(|r| &r.market_history.events).all(|e| e.model.is_none() && e.spec.is_none()), "trimmed");
        let dir = std::env::temp_dir().join(format!("hs-bundle-test-{}", std::process::id()));
        let index = b.write_dir(&dir).unwrap();
        assert_eq!(index.sets.len(), 2);
        assert_eq!(index.reference, b.reference);
        let back_index = BundleIndex::from_json(&std::fs::read_to_string(dir.join("index.json")).unwrap()).unwrap();
        assert_eq!(back_index, index);
        let text = std::fs::read_to_string(dir.join(&index.sets[1].file)).unwrap();
        assert!(!text.contains('\n'), "compact");
        assert_eq!(text.len() as u64, index.sets[1].bytes);
        let back = BundledSet::from_json(&text).unwrap();
        assert_eq!(back.runs[0].years[0].spending_total, second.runs[0].years[0].spending_total);
        let bad = std::fs::read_to_string(dir.join("index.json")).unwrap().replace("\"version\":1", "\"version\":9");
        assert!(BundleIndex::from_json(&bad).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }
}
