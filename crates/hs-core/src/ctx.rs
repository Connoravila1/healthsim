//! Per-run context passed to every domain call.

use crate::decide::DeciderSet;
use crate::macroecon::{MacroMode, MacroModel, MacroSpec, MacroState, Shock, SteadyMacro};
use crate::params::ParamSet;
use crate::policy::{Policy, PolicyChange, PolicyTimeline};
use crate::rng::{RunSeeds, StreamKind, StreamRng, hash_combine, hash_str};
use crate::scenario::Scenario;
use crate::sink::Sink;
use crate::units::{Month, Year};
use std::sync::Arc;

/// Unique id of a run: a hash of the scenario name and the run seed. Keys the decision log.
pub fn run_id(scenario_name: &str, run_seed: u64) -> u64 {
    hash_combine(hash_str(scenario_name), run_seed)
}

/// Everything a domain crate needs to know about the run it is part of.
///
/// One `Ctx` per run; the simulation crate advances `month`. Domain crates
/// get `&mut Ctx` (to write to `sink`) and may borrow fields separately
/// (`&ctx.params`, `ctx.seeds` is `Copy`) when working in parallel.
#[derive(Debug, Clone)]
pub struct Ctx {
    /// Scenario name.
    pub scenario_name: String,
    /// Run number within the scenario.
    pub run_index: u32,
    /// Unique run id (see [`run_id`]).
    pub run_id: u64,
    /// Seeds for random streams (see [`crate::rng`]).
    pub seeds: RunSeeds,
    /// Calendar year at month zero and final policy year for historical state Medicaid rules.
    pub state_medicaid_years: Option<(i32, i32)>,
    /// State shared by all residents and providers in a state scenario.
    pub historical_state: Option<String>,
    /// County FIPS when the historical scenario represents one county.
    pub historical_county: Option<String>,
    /// Residents represented across all delivery regions of a dated county market.
    pub opening_county_population: Option<u32>,
    /// Known general hospitals at this county origin.
    pub opening_hospitals: &'static [crate::hospital_inventory::OpeningHospital],
    /// Suppress the historical ACA adult eligibility expansion.
    pub without_medicaid_expansion: bool,
    /// Current simulation month (month 0 = start of warm-up).
    pub month: Month,
    /// Months of warm-up before measurement starts.
    pub warmup_months: u32,
    /// Total months including warm-up.
    pub total_months: u32,
    /// Month of year (0..=11) in which annual events run.
    pub annual_month: u32,
    /// Parameters with scenario overrides applied.
    pub params: Arc<ParamSet>,
    /// Policy switches over time. Use [`Ctx::policy`] for the one in force this month.
    pub policies: Arc<PolicyTimeline>,
    /// The scenario's macro spec (shocks and mode).
    pub macro_spec: Arc<MacroSpec>,
    /// Exogenous macro path. Use [`Ctx::macro_state`].
    pub macro_model: Arc<dyn MacroModel>,
    /// External deciders by actor kind (native logic where absent).
    pub deciders: DeciderSet,
    /// Metrics and event sink.
    pub sink: Sink,
}

impl Ctx {
    /// Build the context of run `run_index`. `params` must already include the
    /// scenario's overrides ([`Scenario::effective_params`]).
    ///
    /// Works directly for `Steady` macro mode. For `Historical` build the model once per
    /// scenario with [`MacroSpec::build_deterministic`], and for `Stochastic` realise a
    /// path from `Macro` streams, then call [`Ctx::with_macro`].
    ///
    /// # Panics
    /// If the scenario's macro mode is not `Steady`.
    pub fn new(scenario: &Scenario, params: Arc<ParamSet>, run_index: u32) -> Ctx {
        let MacroMode::Steady { state } = &scenario.macro_spec.mode else {
            panic!("Ctx::new needs a Steady macro mode; build the model and use Ctx::with_macro for historical or stochastic scenarios")
        };
        Ctx::with_macro(scenario, params, run_index, Arc::new(SteadyMacro(*state)))
    }

    /// As [`Ctx::new`] with an explicit macro model (shared across runs of a scenario).
    pub fn with_macro(
        scenario: &Scenario,
        params: Arc<ParamSet>,
        run_index: u32,
        macro_model: Arc<dyn MacroModel>,
    ) -> Ctx {
        let seed = scenario.run_seed(run_index);
        let annual_month = params.try_get("sim.annual_event_month").map_or(0, |m| (m as u32).min(11));
        Ctx {
            scenario_name: scenario.name.clone(),
            run_index,
            run_id: run_id(&scenario.name, seed),
            seeds: RunSeeds::new(seed, &scenario.name),
            state_medicaid_years: scenario.month0_year().zip(scenario.state_medicaid_through),
            historical_state: scenario.historical_state.clone(),
            historical_county: scenario.historical_county.clone(),
            opening_county_population: scenario.opening_county_population(),
            opening_hospitals: crate::hospital_inventory::at_origin(scenario.historical_county.as_deref(), scenario.month0_year()),
            without_medicaid_expansion: scenario.without_medicaid_expansion,
            month: Month::ZERO,
            warmup_months: scenario.warmup_months().0,
            total_months: scenario.total_months(),
            annual_month,
            params,
            policies: Arc::new(scenario.policy.clone()),
            macro_spec: Arc::new(scenario.macro_spec.clone()),
            macro_model,
            deciders: DeciderSet::native().with_assignment(scenario.deciders.clone()),
            sink: Sink::new(seed, scenario.life_history_sample, scenario.population_size),
        }
    }

    /// The policy in force in the current month.
    #[inline]
    pub fn policy(&self) -> &Policy {
        self.policies.policy_at(self.month)
    }

    /// The policy change that takes effect this very month (the transition
    /// month), if any. Market code uses it to re-open enrollment, re-set prices and so on.
    #[inline]
    pub fn policy_change_now(&self) -> Option<&PolicyChange> {
        self.policies.change_at(self.month)
    }

    /// The macro environment this month (exogenous; includes the regime).
    #[inline]
    pub fn macro_state(&self) -> &MacroState {
        self.macro_model.state_at(self.month)
    }

    /// Shocks that start this month.
    pub fn shocks_now(&self) -> impl Iterator<Item = &Shock> + '_ {
        self.macro_spec.shocks_starting(self.month)
    }

    /// The run seed (the `world` seed used by invariant streams).
    #[inline]
    pub fn seed(&self) -> u64 {
        self.seeds.world
    }

    /// A random stream for `(kind, entity, current month, salt)`. See [`crate::rng`].
    #[inline]
    pub fn rng(&self, kind: StreamKind, entity: u64, salt: u32) -> StreamRng {
        self.seeds.stream(kind, entity, self.month.0, salt)
    }

    /// A random stream for an explicit period (e.g. a per-year stream: pass the year number).
    #[inline]
    pub fn rng_at(&self, kind: StreamKind, entity: u64, period: u32, salt: u32) -> StreamRng {
        self.seeds.stream(kind, entity, period, salt)
    }

    /// Parameter value; panics if undefined (see [`ParamSet::get`]).
    #[inline]
    #[track_caller]
    pub fn param(&self, key: &str) -> f64 {
        self.params.get(key)
    }

    /// Current simulation year (zero-based, includes warm-up).
    #[inline]
    pub fn year(&self) -> Year {
        self.month.year()
    }

    /// `true` in the month where annual events (enrollment, negotiation, entry) run.
    #[inline]
    pub fn is_annual_month(&self) -> bool {
        self.month.month_of_year() == self.annual_month
    }

    /// `true` once warm-up is over.
    #[inline]
    pub fn is_measuring(&self) -> bool {
        self.month.0 >= self.warmup_months
    }

    /// Measured year number (0-based) if past warm-up.
    #[inline]
    pub fn measured_year(&self) -> Option<u32> {
        self.is_measuring().then(|| (self.month.0 - self.warmup_months) / 12)
    }

    /// `true` when the simulation has run all its months.
    #[inline]
    pub fn finished(&self) -> bool {
        self.month.0 >= self.total_months
    }

    /// Move to the next month.
    #[inline]
    pub fn advance(&mut self) {
        self.month = self.month.next();
    }
}

#[cfg(test)]
#[allow(clippy::field_reassign_with_default)]
mod tests {
    use super::*;

    #[test]
    fn ctx_basics() {
        let mut s = Scenario::default();
        s.warmup_years = 1;
        s.years = 2;
        let mut ctx = Ctx::new(&s, Arc::new(ParamSet::new()), 3);
        assert!(ctx.is_annual_month());
        assert!(!ctx.is_measuring());
        assert_eq!(ctx.measured_year(), None);
        for _ in 0..12 {
            ctx.advance();
        }
        assert_eq!(ctx.measured_year(), Some(0));
        assert!(ctx.is_annual_month());
        assert!(!ctx.finished());
        for _ in 0..24 {
            ctx.advance();
        }
        assert!(ctx.finished());
        assert_eq!(ctx.run_id, run_id("baseline_us", s.run_seed(3)));
        // Health streams are the same in another scenario of the same seed.
        let mut other = s.clone();
        other.name = "other".into();
        let c2 = Ctx::new(&other, Arc::new(ParamSet::new()), 3);
        use rand::Rng;
        assert_eq!(
            ctx.rng_at(StreamKind::Health, 1, 2, 3).random::<u64>(),
            c2.rng_at(StreamKind::Health, 1, 2, 3).random::<u64>()
        );
        assert_ne!(ctx.run_id, c2.run_id);
    }
}
