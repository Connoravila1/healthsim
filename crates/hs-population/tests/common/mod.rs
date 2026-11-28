//! Shared helpers for the integration tests.
#![allow(dead_code)]

use hs_core::ctx::Ctx;
use hs_core::macroecon::{MacroState, Regime, SteadyMacro};
use hs_core::params::ParamSet;
use hs_core::rng::RunSeeds;
use hs_core::scenario::Scenario;
use hs_population::{Synthesized, synthesize};
use std::sync::Arc;

pub fn params() -> ParamSet {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../params/population");
    ParamSet::load_dir(dir).unwrap()
}

pub fn scenario(name: &str, n: u32) -> Scenario {
    Scenario { name: name.into(), population_size: n, ..Default::default() }
}

pub fn synth(name: &str, n: u32, seed: u64) -> (Synthesized, ParamSet, Scenario) {
    let p = params();
    let sc = scenario(name, n);
    let s = synthesize(&sc, &p, &RunSeeds::new(seed, name));
    (s, p, sc)
}

/// A context whose macro state is constant.
pub fn ctx(sc: &Scenario, p: &ParamSet, state: MacroState, run: u32) -> Ctx {
    Ctx::with_macro(sc, Arc::new(p.clone()), run, Arc::new(SteadyMacro(state)))
}

/// The default regime means of the stochastic macro model, as steady states.
pub fn regime_state(r: Regime) -> MacroState {
    hs_core::macroecon::StochasticParams::default().regime_means[r.index()]
}
