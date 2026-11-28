//! The real simulation behind the app's [`Runner`] trait: `hs-sim` running one Monte-Carlo run per thread.

use crate::runner::{Progress, Runner, cancelled};
use hs_core::metrics::RunResult;
use hs_core::scenario::Scenario;
use hs_core::Result;
use hs_sim::{SimOptions, default_params_dir, load_params};
use std::sync::mpsc::Sender;

/// Runs scenarios with `hs-sim`; parameters are read from the workspace `params/` directory.
pub struct SimRunner {
    params: hs_core::params::ParamSet,
}

impl SimRunner {
    /// Load the parameters (fails if `params/` cannot be found or is invalid).
    pub fn new() -> Result<SimRunner> {
        Ok(SimRunner { params: load_params(default_params_dir())? })
    }
}

impl Runner for SimRunner {
    fn run(&self, scenario: &Scenario, progress: Sender<Progress>) -> Result<Vec<RunResult>> {
        let of = scenario.runs;
        let report = |run: u32, fraction: f32| {
            Progress { run, of, fraction, message: format!("run {} of {} ({} people, {} regions)", run + 1, of, scenario.population_size, hs_sim::effective_regions(scenario)) }.report(&progress).is_ok()
        };
        let (runs, _) = hs_sim::run_scenario(scenario, &self.params, &SimOptions::default(), &report)?;
        Progress { run: of.saturating_sub(1), of, fraction: 1.0, message: "saving".into() }.report(&progress).map_err(|_| cancelled())?;
        Ok(runs)
    }

    fn name(&self) -> &str {
        "healthsim simulation"
    }
}
