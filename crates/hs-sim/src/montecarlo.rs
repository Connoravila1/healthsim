//! Monte Carlo over runs: one run per thread, a cap on concurrent runs from the population size and
//! the memory available, and common random numbers (run `i` of every scenario with the same base
//! seed uses the same run seed, hence the same people, illnesses, accidents and macro path).

use crate::world::{PhaseTimes, SimOptions};
use hs_core::error::{Error, Result};
use hs_core::metrics::RunResult;
use hs_core::params::ParamSet;
use hs_core::scenario::Scenario;
use hs_core::par::*;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

/// Rough bytes of memory per simulated person over a run (people columns, health state, coverage
/// columns, history), measured on 20,000 people over 20 years and rounded up.
pub const BYTES_PER_PERSON: u64 = 6_000;
/// Fixed memory per run (parameters, market tables, sinks) in bytes.
pub const BYTES_PER_RUN_FIXED: u64 = 150_000_000;

/// Memory available to the process in bytes: `HS_MEM_GB` if set, else 60% of `MemAvailable`.
pub fn memory_budget() -> u64 {
    if let Some(g) = std::env::var("HS_MEM_GB").ok().and_then(|v| v.parse::<f64>().ok()) {
        return (g * 1e9) as u64;
    }
    let avail = std::fs::read_to_string("/proc/meminfo").ok().and_then(|t| {
        t.lines().find(|l| l.starts_with("MemAvailable")).and_then(|l| l.split_whitespace().nth(1)).and_then(|v| v.parse::<u64>().ok())
    });
    (avail.unwrap_or(8_000_000) * 1024) * 6 / 10
}

/// How many runs of `population` people may run at once: limited by cores and by memory.
pub fn max_concurrent_runs(population: u32, memory_bytes: u64, cores: usize) -> usize {
    let per_run = BYTES_PER_RUN_FIXED + BYTES_PER_PERSON * population as u64;
    ((memory_bytes / per_run.max(1)) as usize).clamp(1, cores.max(1))
}

/// Progress callback: `(run index, fraction of the run done)`. Return `false` to cancel.
pub type ProgressFn<'a> = &'a (dyn Fn(u32, f32) -> bool + Sync);

/// Validate `scenario` and share its deterministic macro model (read once) across runs, as [`run_scenario`] does.
/// Callers that drive worlds themselves (one month at a time, as the browser does) start from these options.
pub fn prepare_options(scenario: &Scenario, opts: &SimOptions) -> Result<SimOptions> {
    scenario.validate()?;
    let mut opts = opts.clone();
    if opts.macro_model.is_none()
        && let Some(m) = scenario.macro_spec.build_deterministic()?
        && !scenario.macro_spec.shocks.iter().any(|s| matches!(s.kind, hs_core::macroecon::ShockKind::FinancialCrisis { .. }))
    {
        opts.macro_model = Some(m);
    }
    Ok(opts)
}

/// Run every Monte-Carlo run of `scenario`.
///
/// For `Historical` and `Steady` macro modes the macro model is built once and shared. Results come
/// back in run-index order. A cancelled run (progress returned `false`) yields an error whose message is
/// `"cancelled"`.
pub fn run_scenario(scenario: &Scenario, base: &ParamSet, opts: &SimOptions, progress: ProgressFn<'_>) -> Result<(Vec<RunResult>, PhaseTimes)> {
    let opts = prepare_options(scenario, opts)?;
    let n_threads = max_concurrent_runs(scenario.population_size, memory_budget(), hs_core::par::cores()).min(scenario.runs as usize);
    let cancelled = AtomicU32::new(0);
    let opts = Arc::new(opts);
    let results: Vec<Result<(RunResult, PhaseTimes)>> = hs_core::par::install(n_threads, || {
        (0..scenario.runs)
            .into_par_iter()
            .map(|i| {
                if cancelled.load(Ordering::Relaxed) > 0 {
                    return Err(Error::Invalid(vec!["cancelled".into()]));
                }
                let mut w = crate::world::World::new(scenario, base, i, &opts)?;
                let ok = w.run_with(|f| {
                    let go = progress(i, f);
                    if !go {
                        cancelled.fetch_add(1, Ordering::Relaxed);
                    }
                    go
                });
                if !ok {
                    return Err(Error::Invalid(vec!["cancelled".into()]));
                }
                let times = w.phase_times();
                Ok((w.finish(), times))
            })
            .collect()
    })?;
    let mut runs = Vec::with_capacity(results.len());
    let mut times = PhaseTimes::default();
    for r in results {
        let (run, t) = r?;
        times.merge(&t);
        runs.push(run);
    }
    Ok((runs, times))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn concurrency_cap_follows_memory_and_cores() {
        assert_eq!(max_concurrent_runs(20_000, 100_000_000_000, 8), 8);
        assert_eq!(max_concurrent_runs(1_000_000, 8_000_000_000, 16), 1);
        let c = max_concurrent_runs(200_000, 16_000_000_000, 32);
        assert!((1..=32).contains(&c) && c < 32, "{c}");
        assert_eq!(max_concurrent_runs(10, 1, 4), 1, "never zero");
    }
}
