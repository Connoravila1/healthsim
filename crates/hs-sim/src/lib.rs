//! `hs-sim`: the simulation runner.
//!
//! * [`world::World`]: one run as a value. Build it (synthesize the population, seed health, coverage and
//!   delivery, snapshot the baseline), step it month by month in the order documented in
//!   `hs_core::care`, **clone it at a month boundary** (snapshot/fork), and finish it into a
//!   [`hs_core::metrics::RunResult`].
//! * [`macro_path`]: the stochastic macro path (the `Macro` stream, identical across scenarios) and
//!   crisis shocks.
//! * [`collect`]: yearly metrics, groups and the "left behind" accumulators.
//! * [`montecarlo`]: runs in parallel (one per thread, capped by memory), common random numbers.
//! * [`search`]: shared warm-up and branches for policy search.
//! * [`SimRunner`]: runs scenarios and writes nothing; the CLI and the app wrap it.
//!
//! Scenarios with the same `seed` share run seeds, so run `i` of any two scenarios sees the same people,
//! the same illnesses and the same macro path until their decisions make the histories diverge.

pub mod bundle;
pub mod collect;
pub mod immigration;
pub mod macro_path;
pub mod montecarlo;
pub mod noteworthy;
pub mod search;
pub mod sweep;
pub mod world;

pub use montecarlo::{ProgressFn, max_concurrent_runs, prepare_options, run_scenario};
pub use world::{effective_regions, Diag, DiagRow, PhaseTimes, SimOptions, World, default_params_dir, load_params, run_one};

use hs_core::error::Result;
use hs_core::metrics::RunResult;
use hs_core::params::ParamSet;
use hs_core::scenario::Scenario;

/// A ready-to-use simulator: the parameters loaded once, scenarios run on demand.
pub struct SimRunner {
    /// Parameters.
    pub params: ParamSet,
    /// Options for every run.
    pub opts: SimOptions,
}

impl SimRunner {
    /// Load the parameters from `params_dir` (or the workspace default).
    pub fn new(params_dir: Option<&std::path::Path>) -> Result<SimRunner> {
        let dir = params_dir.map(|p| p.to_path_buf()).unwrap_or_else(default_params_dir);
        Ok(SimRunner { params: load_params(dir)?, opts: SimOptions::default() })
    }

    /// A runner on the parameters compiled into the binary (the `bundled` feature), for targets with no file system.
    #[cfg(feature = "bundled")]
    pub fn bundled() -> Result<SimRunner> {
        Ok(SimRunner { params: ParamSet::load_bundled()?, opts: SimOptions::default() })
    }

    /// Run a scenario with progress `(run, fraction)`.
    pub fn run(&self, scenario: &Scenario, progress: ProgressFn<'_>) -> Result<(Vec<RunResult>, PhaseTimes)> {
        run_scenario(scenario, &self.params, &self.opts, progress)
    }
}

/// Local time-stamp for file names and result headers, `YYYYMMDD-HHMMSS` (UTC).
pub fn timestamp() -> String {
    let secs = hs_core::time::SystemTime::now().duration_since(hs_core::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
    let (days, rem) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}{m:02}{d:02}-{:02}{:02}{:02}", rem / 3600, rem % 3600 / 60, rem % 60)
}
