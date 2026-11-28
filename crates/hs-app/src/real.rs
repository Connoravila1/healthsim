//! The real simulation behind the app's [`Runner`] trait: `hs-sim` running one Monte-Carlo run per thread, or,
//! where there are no threads (the browser), one month at a time through a [`Stepper`].

use crate::runner::{Progress, Runner, StepOutcome, Stepper, cancelled};
use hs_core::metrics::RunResult;
use hs_core::params::ParamSet;
use hs_core::scenario::Scenario;
use hs_core::time::{Duration, Instant};
use hs_core::Result;
use hs_sim::{SimOptions, World, default_params_dir, load_params};
use std::sync::Arc;
use std::sync::mpsc::Sender;

/// Runs scenarios with `hs-sim`; parameters are read from the workspace `params/` directory.
pub struct SimRunner {
    params: Arc<ParamSet>,
}

impl SimRunner {
    /// Load the parameters (fails if `params/` cannot be found or is invalid).
    pub fn new() -> Result<SimRunner> {
        Ok(SimRunner { params: Arc::new(load_params(default_params_dir())?) })
    }

    /// Use parameters already loaded (the browser build passes the compiled-in set).
    pub fn with_params(params: ParamSet) -> SimRunner {
        SimRunner { params: Arc::new(params) }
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

    fn stepper(&self, scenario: &Scenario) -> Option<Box<dyn Stepper>> {
        Some(Box::new(SimStepper { scenario: scenario.clone(), params: self.params.clone(), opts: None, run: 0, world: None, done: Vec::new() }))
    }
}

/// The runs of one scenario, advanced a slice at a time on the calling thread. The runs are the same worlds
/// `hs_sim::run_scenario` builds (same seeds, same options), so a sliced job gives the same numbers.
struct SimStepper {
    scenario: Scenario,
    params: Arc<ParamSet>,
    opts: Option<SimOptions>,
    run: u32,
    world: Option<World>,
    done: Vec<RunResult>,
}

impl Stepper for SimStepper {
    fn step(&mut self, budget: Duration) -> Result<StepOutcome> {
        let t0 = Instant::now();
        if self.opts.is_none() {
            self.opts = Some(hs_sim::prepare_options(&self.scenario, &SimOptions::default())?);
        }
        let (of, total) = (self.scenario.runs, self.scenario.total_months().max(1) as f32);
        loop {
            if self.world.is_none() {
                if self.run >= of {
                    return Ok(StepOutcome::Done(std::mem::take(&mut self.done)));
                }
                let opts = self.opts.as_ref().expect("prepared above");
                self.world = Some(World::new(&self.scenario, &self.params, self.run, opts)?);
            }
            let w = self.world.as_mut().expect("built above");
            while !w.finished() {
                w.step_month();
                if t0.elapsed() >= budget && !w.finished() {
                    let message = format!("{} people", self.scenario.population_size);
                    return Ok(StepOutcome::Running(Progress { run: self.run, of, fraction: w.month().0 as f32 / total, message }));
                }
            }
            self.done.push(self.world.take().expect("present").finish());
            self.run += 1;
            if t0.elapsed() >= budget && self.run < of {
                return Ok(StepOutcome::Running(Progress { run: self.run, of, fraction: 0.0, message: format!("{} people", self.scenario.population_size) }));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hs_core::policy::{Policy, PolicyTimeline};

    fn small() -> Scenario {
        Scenario {
            name: "stepped".into(),
            population_size: 1500,
            years: 1,
            warmup_years: 1,
            runs: 2,
            start_year: Some(2019),
            policy: PolicyTimeline::constant(Policy::current_us()),
            life_history_sample: 5,
            ..Scenario::default()
        }
    }

    #[test]
    fn slices_give_the_same_results_as_the_thread_runner() {
        let runner = SimRunner::new().expect("params load");
        let sc = small();
        let (direct, _) = hs_sim::run_scenario(&sc, &runner.params, &SimOptions::default(), &|_, _| true).unwrap();
        let mut st = runner.stepper(&sc).unwrap();
        let (mut slices, mut last) = (0, 0.0);
        let sliced = loop {
            slices += 1;
            match st.step(Duration::ZERO).unwrap() {
                StepOutcome::Running(p) => {
                    assert!(p.overall() >= last, "progress never goes back");
                    last = p.overall();
                }
                StepOutcome::Done(r) => break r,
            }
        };
        assert!(slices > 10, "a zero budget gives one month per slice, got {slices} slices");
        assert_eq!(sliced.len(), 2);
        for (a, b) in direct.iter().zip(&sliced) {
            assert_eq!(a.to_json_string().unwrap(), b.to_json_string().unwrap());
        }
    }
}
