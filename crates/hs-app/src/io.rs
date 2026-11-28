//! Files: the workspace layout, scenario files, saved results, parameters.
//!
//! Results live at `runs/<scenario>/<timestamp>/run-<i>.json` next to a
//! `scenario.toml` (the exact scenario that ran) and a `meta.json` (who made
//! the numbers: demo or real runner, markers for the charts).

use hs_core::metrics::RunResult;
use hs_core::params::ParamSet;
use hs_core::scenario::Scenario;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use hs_core::time::{SystemTime, UNIX_EPOCH};

/// Error text for the UI.
pub type Res<T> = Result<T, String>;

/// A dated marker for charts (policy change or shock).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MarkerSpec {
    /// Simulation month including warm-up.
    pub month: u32,
    /// Text shown on the chart.
    pub label: String,
}

/// Provenance of a saved result set.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RunMeta {
    /// Numbers come from the synthetic demo runner.
    pub demo: bool,
    /// Name of the runner that made them.
    pub runner: String,
    /// UTC timestamp `YYYYMMDD-HHMMSS`.
    pub created: String,
    /// Warm-up years (to place markers on the measured axis).
    pub warmup_years: u32,
    /// Dated policy changes.
    pub policy_changes: Vec<MarkerSpec>,
    /// Dated shocks.
    pub shocks: Vec<MarkerSpec>,
    /// Parameter overrides in force.
    pub overrides: BTreeMap<String, f64>,
    /// Calendar year in which measurement starts (month 0 of the measured axis is January of this year), when known.
    pub start_year: Option<i32>,
}

/// The scenario's `start_year`, when the scenario type has one. Read through its
/// serialised form so the app does not depend on the field existing.
pub fn scenario_start_year(s: &Scenario) -> Option<i32> {
    let v = toml::Value::try_from(s).ok()?;
    v.get("start_year")?.as_integer().and_then(|y| i32::try_from(y).ok())
}

impl RunMeta {
    /// Provenance for a run of `scenario`.
    pub fn for_scenario(scenario: &Scenario, runner: &str, demo: bool) -> RunMeta {
        use hs_core::macroecon::ShockKind;
        RunMeta {
            demo,
            runner: runner.to_string(),
            created: timestamp_now(),
            warmup_years: scenario.warmup_years,
            start_year: scenario_start_year(scenario),
            policy_changes: scenario
                .policy
                .changes()
                .iter()
                .map(|c| MarkerSpec { month: c.month.0, label: if c.label.is_empty() { "policy change".into() } else { c.label.clone() } })
                .collect(),
            shocks: scenario
                .macro_spec
                .shocks
                .iter()
                .map(|s| MarkerSpec {
                    month: s.month.0,
                    label: match &s.kind {
                        ShockKind::Pandemic { .. } => "pandemic".to_string(),
                        ShockKind::FinancialCrisis { .. } => "financial crisis".to_string(),
                        ShockKind::InsurerFailure { .. } => "insurer failure".to_string(),
                        ShockKind::Custom { key, .. } => key.clone(),
                    },
                })
                .collect(),
            overrides: scenario.param_overrides.clone(),
        }
    }
}

/// A result directory read from disk.
#[derive(Clone, Debug)]
pub struct LoadedResults {
    /// Directory it came from.
    pub dir: PathBuf,
    /// All runs, in run-index order.
    pub runs: Vec<RunResult>,
    /// Provenance (defaults when `meta.json` is missing; such sets count as not demo, uncalibrated).
    pub meta: RunMeta,
    /// The scenario that ran, if saved alongside.
    pub scenario: Option<Scenario>,
}

/// The directory that holds `scenarios/` and `params/`: searched upward from the
/// working directory, then from where the crate was built.
pub fn workspace_root() -> PathBuf {
    let ok = |p: &Path| p.join("scenarios").is_dir() && p.join("params").is_dir();
    if let Ok(cwd) = std::env::current_dir() {
        for a in cwd.ancestors() {
            if ok(a) {
                return a.to_path_buf();
            }
        }
    }
    let built = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    if ok(&built) {
        return built.canonicalize().unwrap_or(built);
    }
    std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
}

/// UTC `YYYYMMDD-HHMMSS` of now.
pub fn timestamp_now() -> String {
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    format_timestamp(secs)
}

/// Format Unix seconds as UTC `YYYYMMDD-HHMMSS`.
pub fn format_timestamp(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    // Civil-from-days (Howard Hinnant).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}{m:02}{d:02}-{:02}{:02}{:02}", rem / 3600, (rem % 3600) / 60, rem % 60)
}

/// Where results that were never written to disk (a browser run, or precomputed results) are said to live.
pub fn memory_dir(scenario: &Scenario, meta: &RunMeta) -> PathBuf {
    PathBuf::from("browser").join(safe_name(&scenario.name)).join(&meta.created)
}

/// Scenario files in `<root>/scenarios`, sorted by name. In the browser, the scenarios compiled into the app.
pub fn list_scenarios(root: &Path) -> Vec<PathBuf> {
    #[cfg(feature = "web")]
    {
        let _ = root;
        let mut v: Vec<PathBuf> = hs_core::bundled::scenarios().iter().filter(|(p, _)| !p.contains("/history/")).map(|(p, _)| PathBuf::from(p)).collect();
        v.sort();
        v
    }
    #[cfg(not(feature = "web"))]
    {
        list_scenarios_on_disk(root)
    }
}

#[cfg(not(feature = "web"))]
fn list_scenarios_on_disk(root: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(root.join("scenarios"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "toml"))
        .collect();
    v.sort();
    v
}

/// Load a scenario listed by [`list_scenarios`]: from disk, or in the browser from the compiled-in copy.
pub fn read_scenario(path: &Path) -> Res<Scenario> {
    #[cfg(feature = "web")]
    {
        let text = hs_core::bundled::scenarios().iter().find(|(p, _)| Path::new(p) == path).map(|(_, t)| *t).ok_or_else(|| format!("no bundled scenario {}", path.display()))?;
        Scenario::from_toml_str(text).map_err(|e| e.to_string())
    }
    #[cfg(not(feature = "web"))]
    {
        Scenario::load(path).map_err(|e| e.to_string())
    }
}

/// Load the parameter registry from `<root>/params`; in the browser, the compiled-in copy.
pub fn load_params(root: &Path) -> Res<ParamSet> {
    #[cfg(feature = "web")]
    {
        let _ = root;
        ParamSet::load_bundled().map_err(|e| e.to_string())
    }
    #[cfg(not(feature = "web"))]
    {
        ParamSet::load_dir(root.join("params")).map_err(|e| e.to_string())
    }
}

/// One precomputed result set as `healthsim-cli bundle` wrote it, as if loaded from a directory called
/// `bundled/<scenario>`.
pub fn loaded_from_set(set: hs_sim::bundle::BundledSet) -> Res<LoadedResults> {
    let scenario = Scenario::from_toml_str(&set.scenario).map_err(|e| e.to_string())?;
    let mut meta = RunMeta::for_scenario(&scenario, &format!("healthsim simulation, precomputed ({} people, {} runs)", scenario.population_size, set.runs.len()), false);
    meta.created = set.created;
    Ok(LoadedResults { dir: PathBuf::from("bundled").join(safe_name(&scenario.name)), runs: set.runs, meta, scenario: Some(scenario) })
}

/// A scenario name made safe for a directory name.
pub fn safe_name(name: &str) -> String {
    let s: String = name.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect();
    if s.is_empty() { "scenario".into() } else { s }
}

/// Write results to `<root>/runs/<scenario>/<timestamp>/` and return the directory.
pub fn save_results(root: &Path, scenario: &Scenario, results: &[RunResult], meta: &RunMeta) -> Res<PathBuf> {
    let mut dir = root.join("runs").join(safe_name(&scenario.name)).join(&meta.created);
    let mut n = 1;
    while dir.exists() {
        dir = root.join("runs").join(safe_name(&scenario.name)).join(format!("{}-{n}", meta.created));
        n += 1;
    }
    std::fs::create_dir_all(&dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    for r in results {
        r.write_json(dir.join(format!("run-{}.json", r.run_index))).map_err(|e| e.to_string())?;
    }
    let toml = scenario.to_toml_string().map_err(|e| e.to_string())?;
    std::fs::write(dir.join("scenario.toml"), toml).map_err(|e| e.to_string())?;
    let meta_json = serde_json::to_string_pretty(meta).map_err(|e| e.to_string())?;
    std::fs::write(dir.join("meta.json"), meta_json).map_err(|e| e.to_string())?;
    Ok(dir)
}

fn run_files(dir: &Path) -> Vec<(u32, PathBuf)> {
    let mut v: Vec<(u32, PathBuf)> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            let n = p.file_name()?.to_str()?.to_string();
            let i = n.strip_prefix("run-")?.strip_suffix(".json")?.parse::<u32>().ok()?;
            Some((i, p))
        })
        .collect();
    v.sort();
    v
}

/// Read a result directory (or a single `run-*.json` file).
pub fn load_results(path: &Path) -> Res<LoadedResults> {
    if path.is_file() {
        let r = RunResult::read_json(path).map_err(|e| e.to_string())?;
        let dir = path.parent().map(Path::to_path_buf).unwrap_or_default();
        let meta = read_meta(&dir);
        return Ok(LoadedResults { dir, runs: vec![r], meta, scenario: None });
    }
    let files = run_files(path);
    if files.is_empty() {
        return Err(format!("no run-<i>.json files in {}", path.display()));
    }
    let mut runs = Vec::with_capacity(files.len());
    for (_, f) in files {
        runs.push(RunResult::read_json(&f).map_err(|e| format!("{}: {e}", f.display()))?);
    }
    let scenario = std::fs::read_to_string(path.join("scenario.toml")).ok().and_then(|t| Scenario::from_toml_str(&t).ok());
    Ok(LoadedResults { dir: path.to_path_buf(), runs, meta: read_meta(path), scenario })
}

fn read_meta(dir: &Path) -> RunMeta {
    std::fs::read_to_string(dir.join("meta.json")).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

/// A result directory found under `runs/`.
#[derive(Clone, Debug, PartialEq)]
pub struct SavedRun {
    /// Full path.
    pub dir: PathBuf,
    /// Scenario directory name.
    pub scenario: String,
    /// Timestamp directory name.
    pub stamp: String,
    /// Number of `run-*.json` files.
    pub runs: usize,
    /// Written by the demo runner.
    pub demo: bool,
}

/// Saved result sets under `<root>/runs`, newest first.
pub fn list_saved(root: &Path) -> Vec<SavedRun> {
    let mut out = Vec::new();
    for s in std::fs::read_dir(root.join("runs")).into_iter().flatten().flatten() {
        if !s.path().is_dir() {
            continue;
        }
        for t in std::fs::read_dir(s.path()).into_iter().flatten().flatten() {
            let dir = t.path();
            let n = run_files(&dir).len();
            if n > 0 {
                out.push(SavedRun {
                    scenario: s.file_name().to_string_lossy().into_owned(),
                    stamp: t.file_name().to_string_lossy().into_owned(),
                    runs: n,
                    demo: read_meta(&dir).demo,
                    dir,
                });
            }
        }
    }
    out.sort_by(|a, b| b.stamp.cmp(&a.stamp).then(a.scenario.cmp(&b.scenario)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timestamps_are_civil_utc() {
        assert_eq!(format_timestamp(0), "19700101-000000");
        assert_eq!(format_timestamp(951_782_400 + 3_661), "20000229-010101");
        assert_eq!(format_timestamp(1_795_000_000), "20261118-110640");
    }

    #[test]
    fn a_bundled_set_becomes_a_loadable_result_set() {
        use hs_sim::bundle::BundledSet;
        let sc = Scenario { name: "single payer".into(), population_size: 2_000, years: 2, warmup_years: 1, runs: 2, ..Scenario::default() };
        let set = BundledSet { created: "20260101-000000".into(), scenario: sc.to_toml_string().unwrap(), runs: (0..2).map(|i| crate::demo::demo_run(&sc, i)).collect() };
        let text = serde_json::to_string(&set).unwrap();
        let loaded = loaded_from_set(BundledSet::from_json(&text).unwrap()).unwrap();
        assert_eq!(loaded.runs.len(), 2);
        assert_eq!(loaded.dir, PathBuf::from("bundled/single_payer"));
        assert_eq!(loaded.meta.created, "20260101-000000");
        assert!(!loaded.meta.demo);
        let set = crate::analysis::ResultSet::from_loaded(1, loaded).unwrap();
        assert_eq!(set.runs.len(), 2);
        assert!(BundledSet::from_json("{").is_err());
    }

    #[test]
    fn names_are_made_safe() {
        assert_eq!(safe_name("free market/EMTALA off"), "free_market_EMTALA_off");
        assert_eq!(safe_name(""), "scenario");
    }
}
