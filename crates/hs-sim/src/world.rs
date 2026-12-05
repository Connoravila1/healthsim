//! One run of one scenario as a value: [`World`] holds everything that changes during a run, can be
//! stepped month by month, **cloned at a month boundary** (snapshot/fork) and finished into a
//! [`RunResult`].
//!
//! # The monthly loop (order of `hs_core::care`)
//! 1. annual month: `market.annual` (negotiation, premiums, plans, enrollment, entrepreneurs);
//! 2. `market.begin_month` (life course with health work capacity and the pre-65 access signal, job
//!    offers, premiums, coverage changes, provider capacity);
//! 3. `health.step_month` -> needs; 4. `market.resolve`; 5. `health.apply_results`;
//! 6. `market.end_month`; 7. metrics (and the year closes in December).
//!
//! # Fork
//! `World` is `Clone`. Everything a run mutates is inside it (people, health, market with its
//! delivery, coverage, enterprises, life course and employers; the context with its sink; the
//! collector). Randomness is counter-based, so a clone continues exactly as the original would.
//! [`World::set_policy_timeline`] changes the rules of a branch.

use crate::collect::Collector;
use crate::immigration::Immigration;
use crate::macro_path;
use hs_core::care::{CareSystem, HealthModel};
use hs_core::ctx::Ctx;
use hs_core::decide::Decider;
use hs_core::error::{Error, Result};
use hs_core::metrics::{MarketHistory, RunResult};
use hs_core::params::ParamSet;
use hs_core::people::People;
use hs_core::policy::PolicyTimeline;
use hs_core::scenario::{ActorKind, DeciderKind, Scenario};
use hs_core::sink::keys;
use hs_core::units::Month;
use hs_health::HealthSystem;
use hs_llm::LlmDecider;
#[cfg(feature = "llm")]
use hs_llm::ServiceConfig;
use hs_market::Market;
use std::collections::BTreeMap;
use std::sync::Arc;
use hs_core::time::{Duration, Instant};

/// Options of a run.
#[derive(Clone, Default)]
pub struct SimOptions {
    /// Measure wall time per phase.
    pub timings: bool,
    /// Use this LLM decider instead of starting the Python service for `Llm` deciders (tests, replays).
    pub llm: Option<Arc<LlmDecider>>,
    /// External deciders to install by actor kind (replay): `(kind, decider, consumer sample)`.
    pub externals: Vec<(ActorKind, Arc<dyn Decider>, Option<u32>)>,
    /// Use this macro model instead of realising one (a path shared by the runs of a scenario).
    pub macro_model: Option<Arc<dyn hs_core::macroecon::MacroModel>>,
}

impl std::fmt::Debug for SimOptions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SimOptions").field("timings", &self.timings).field("llm", &self.llm.is_some()).field("externals", &self.externals.len()).finish()
    }
}

/// Wall time per phase of the monthly loop (and the build).
#[derive(Clone, Debug, Default)]
pub struct PhaseTimes(pub BTreeMap<&'static str, Duration>);

impl PhaseTimes {
    fn add(&mut self, k: &'static str, d: Duration) {
        *self.0.entry(k).or_default() += d;
    }
    /// Merge another set of times into this one.
    pub fn merge(&mut self, o: &PhaseTimes) {
        for (k, v) in &o.0 {
            self.add(k, *v);
        }
    }
}

/// The whole mutable state of a run.
#[derive(Clone)]
pub struct World {
    /// Context (clock, seeds, policies, macro path, sink).
    pub ctx: Ctx,
    /// People.
    pub people: People,
    /// Health.
    pub health: HealthSystem,
    /// Market (delivery, coverage, enterprises, life course, employers).
    pub market: Market,
    collector: Collector,
    extra: hs_market::extras::YearAcc,
    health_prev: hs_health::system::HealthStats,
    scenario: Scenario,
    timings_on: bool,
    /// Phase wall times (when `SimOptions::timings`).
    pub times: PhaseTimes,
    /// Money flows of care episodes per simulated year (warm-up included), for the conservation checks.
    pub flows: Vec<hs_market::YearFlows>,
    /// Dated parameter changes still to come (sorted by month).
    param_events: Vec<(Month, BTreeMap<String, f64>)>,
    /// Optional per-service tallies of needs and outcomes (set to `Some(Default::default())` to record).
    pub diag: Option<Diag>,
    /// Net international migration (see [`crate::immigration`]).
    pub immigration: Immigration,
    arrived_prev: u64,
}

/// Tallies of needs and their outcomes by service line and by whether the patient was insured.
#[derive(Clone, Debug, Default)]
pub struct Diag {
    /// `[service][insured as usize]` cells.
    pub rows: Vec<[DiagRow; 2]>,
    /// Person-months observed, `[insured]`.
    pub person_months: [u64; 2],
}

/// One cell of [`Diag`]: needs, base units, delivered, billed cents, forgone by reason.
#[derive(Clone, Copy, Debug, Default)]
pub struct DiagRow {
    pub needs: u64,
    pub base_units: f64,
    pub delivered: u64,
    pub billed_cents: i64,
    pub forgone: [u64; 6],
    /// Delivered needs by months of delay: 0, 1, 2, 3 or more.
    pub delay: [u64; 4],
}

/// Load the parameter registry from a `params/` directory.
pub fn load_params(dir: impl AsRef<std::path::Path>) -> Result<ParamSet> {
    ParamSet::load_dir(dir)
}

/// Find the workspace `params/` directory: searched upward from the working directory, then from the crate.
pub fn default_params_dir() -> std::path::PathBuf {
    let ok = |p: &std::path::Path| p.join("params").join("sim.toml").is_file();
    if let Ok(cwd) = std::env::current_dir() {
        for a in cwd.ancestors() {
            if ok(a) {
                return a.join("params");
            }
        }
    }
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../params")
}

/// People per region below which a region is too small to hold a realistic local market.
pub const MIN_PEOPLE_PER_REGION: u32 = 5_000;

/// Regions actually simulated: the scenario's count, reduced so that regions hold at least
/// [`MIN_PEOPLE_PER_REGION`] people, but never fewer than 3 (urban, suburban and rural keep their place; the
/// population crate builds any count with the class mix of the full set). A 3,000-person sample gets 3 regions,
/// 20,000 people get 4, 100,000 people get all 20.
pub fn effective_regions(scenario: &Scenario) -> u8 {
    let regions = ((scenario.population_size / MIN_PEOPLE_PER_REGION).clamp(3, 255) as u8).min(scenario.regions).max(1);
    let hospitals = hs_core::hospital_inventory::at_origin(scenario.historical_county.as_deref(), scenario.month0_year());
    if hospitals.is_empty() { return regions; }
    let areas = hospitals.iter().map(|h| h.area).collect::<std::collections::BTreeSet<_>>();
    regions.min(areas.len() as u8)
}

impl World {
    /// Build the world of run `run_index`: synthesize, seed health, coverage and delivery, snapshot the baseline.
    pub fn new(scenario: &Scenario, base: &ParamSet, run_index: u32, opts: &SimOptions) -> Result<World> {
        let t0 = Instant::now();
        if scenario.historical_state.is_some() || scenario.historical_county.is_some() || scenario.without_medicaid_expansion { scenario.validate()?; }
        let regions = effective_regions(scenario);
        let scenario = &Scenario { regions, ..scenario.clone() };
        let params = Arc::new(scenario.effective_params(base)?);
        let model = match &opts.macro_model {
            Some(m) => m.clone(),
            None => macro_path::realize(scenario, run_index, &params)?,
        };
        let param_events = scenario.param_events()?;
        {
            // Fail early: every key must exist and every value lie in its range.
            let mut probe = (*params).clone();
            for (_, o) in &param_events {
                for (k, v) in o {
                    probe.set(k, *v)?;
                }
            }
        }
        let mut ctx = Ctx::with_macro(scenario, params.clone(), run_index, model);
        // External deciders.
        #[cfg_attr(not(feature = "llm"), allow(unused_mut))]
        let mut llm = opts.llm.clone();
        for kind in ActorKind::ALL {
            if let DeciderKind::Llm { sample, model } = scenario.deciders.get(kind) {
                let d = match &llm {
                    Some(d) => d.clone(),
                    #[cfg(not(feature = "llm"))]
                    None => return Err(Error::Invalid(vec![format!("{model} deciders need the desktop app: this build has no LLM service")])),
                    #[cfg(feature = "llm")]
                    None => {
                        let cfg = ServiceConfig::from_decider_kind(scenario.deciders.get(kind))
                            .ok_or_else(|| Error::Invalid(vec![format!("no service config for {model}")]))?;
                        let d = LlmDecider::with_service(cfg, hs_market::native_consumer_fallback()).reuse_identical(true).into_arc();
                        llm = Some(d.clone());
                        d
                    }
                };
                ctx.deciders.set(kind, d, *sample);
            }
        }
        for (kind, d, sample) in &opts.externals {
            ctx.deciders.set(*kind, d.clone(), *sample);
        }
        let synth = hs_population::synthesize(scenario, &params, &ctx.seeds);
        let mut market = Market::new(&params, &synth);
        market.timings_on = opts.timings;
        market.condition_namer = Some(hs_health::api::condition_name);
        if let Some(l) = llm.filter(|_| matches!(scenario.deciders.consumer, DeciderKind::Llm { .. })) {
            market = market.with_llm(l);
        }
        let mut people = synth.people;
        let mut health = HealthSystem::new(&params)?;
        health.on_start(&mut ctx, &mut people);
        market.on_start(&mut ctx, &mut people);
        people.snapshot_baseline();
        let immigration = Immigration::new(&params, &people);
        let mut w = World {
            ctx,
            people,
            health,
            market,
            collector: Collector::new(),
            extra: Default::default(),
            health_prev: Default::default(),
            scenario: scenario.clone(),
            timings_on: opts.timings,
            times: PhaseTimes::default(),
            flows: Vec::new(),
            param_events,
            diag: None,
            immigration,
            arrived_prev: 0,
        };
        w.times.add("build", t0.elapsed());
        Ok(w)
    }

    /// Phase times so far, with the market's own sub-phases.
    pub fn phase_times(&self) -> PhaseTimes {
        let mut t = self.times.clone();
        for (k, v) in [
            ("market.life", self.market.timings.life),
            ("market.jobs", self.market.timings.jobs),
            ("market.coverage_monthly", self.market.timings.coverage_monthly),
            ("market.delivery_monthly", self.market.timings.delivery_monthly),
            ("market.annual", self.market.timings.annual),
            ("market.resolve_decide", self.market.timings.resolve_decide),
            ("market.resolve_pay", self.market.timings.resolve_pay),
            ("market.decide.payer_context", self.market.timings.d_payer),
            ("market.decide.offers", self.market.timings.d_offers),
            ("market.decide.choice", self.market.timings.d_choice),
            ("market.decide.book", self.market.timings.d_book),
        ] {
            t.0.insert(k, v);
        }
        t
    }

    /// The scenario this world runs.
    pub fn scenario(&self) -> &Scenario {
        &self.scenario
    }

    /// Current month (the next one to simulate).
    pub fn month(&self) -> Month {
        self.ctx.month
    }

    /// `true` when every month has been simulated.
    pub fn finished(&self) -> bool {
        self.ctx.finished()
    }

    /// Replace the policy timeline (for a branch forked from a shared warm-up). Changes dated before
    /// the current month have already taken effect in this world's state and are not re-applied.
    pub fn set_policy_timeline(&mut self, tl: PolicyTimeline) {
        self.scenario.policy = tl.clone();
        self.ctx.policies = Arc::new(tl);
    }

    /// Copy of this world at the current month boundary.
    pub fn fork(&self) -> World {
        self.clone()
    }

    /// Fork a dated scenario at the current month. Require identical starting conditions,
    /// realized macro states, policy events and state eligibility history up to this boundary.
    pub fn fork_forecast(&self, s: &Scenario, path: Arc<dyn hs_core::macroecon::MacroModel>) -> Result<World> {
        let now = self.month();
        let old = &self.scenario;
        let same_inputs = Scenario {
            policy: old.policy.clone(),
            macro_spec: old.macro_spec.clone(),
            param_schedule: old.param_schedule.clone(),
            state_medicaid_through: old.state_medicaid_through,
            regions: effective_regions(s),
            ..s.clone()
        };
        let previous_year = s.month0_year().map(|first| first + (now.0.saturating_sub(1) / 12) as i32);
        let history_cutoff = |cutoff: Option<i32>| cutoff.zip(previous_year).map(|(a, b)| a.min(b));
        let events = s.param_events()?;
        let history_matches = same_inputs == *old
            && s.macro_spec.mode == old.macro_spec.mode
            && s.policy.initial() == old.policy.initial()
            && s.policy.changes().iter().take_while(|c| c.month < now)
                .eq(old.policy.changes().iter().take_while(|c| c.month < now))
            && events.iter().take_while(|(m, _)| *m < now)
                .eq(old.param_events()?.iter().take_while(|(m, _)| *m < now))
            && s.macro_spec.shocks.iter().filter(|sh| sh.month < now)
                .eq(old.macro_spec.shocks.iter().filter(|sh| sh.month < now))
            && history_cutoff(s.state_medicaid_through) == history_cutoff(old.state_medicaid_through)
            && (0..now.0).all(|m| path.state_at(Month(m)) == self.ctx.macro_model.state_at(Month(m)));
        if !history_matches {
            return Err(Error::Invalid(vec!["forecast branches require identical inputs through the origin".into()]));
        }

        let future: Vec<_> = events.into_iter().filter(|(m, _)| *m >= now).collect();
        let mut probe = (*self.ctx.params).clone();
        for (_, changes) in &future {
            for (key, value) in changes { probe.set(key, *value)?; }
        }
        let mut branch = self.fork();
        branch.scenario = Scenario { regions: old.regions, ..s.clone() };
        branch.ctx.policies = Arc::new(s.policy.clone());
        branch.ctx.macro_spec = Arc::new(s.macro_spec.clone());
        branch.ctx.macro_model = path;
        branch.ctx.state_medicaid_years = s.month0_year().zip(s.state_medicaid_through);
        if let Some(last) = s.state_medicaid_through {
            branch.market.coverage.set_state_medicaid_cutoff(last);
        }
        branch.param_events = future;
        Ok(branch)
    }

    fn time<T>(&mut self, name: &'static str, f: impl FnOnce(&mut World) -> T) -> T {
        if self.timings_on {
            let t = Instant::now();
            let r = f(self);
            self.times.add(name, t.elapsed());
            r
        } else {
            f(self)
        }
    }

    /// Simulate one month.
    pub fn step_month(&mut self) {
        if self.ctx.finished() {
            return;
        }
        if !self.collector.is_measuring() && self.ctx.is_measuring() {
            let idx = self.ctx.sink.price_index().to_vec();
            self.collector.begin_measurement(&self.people, &self.market.employers, &idx, self.ctx.month);
        }
        if self.param_events.first().is_some_and(|(m, _)| *m <= self.ctx.month) {
            let (_, over) = self.param_events.remove(0);
            let mut p = (*self.ctx.params).clone();
            for (k, v) in &over {
                p.set(k, *v).expect("validated when the world was built");
            }
            self.ctx.params = Arc::new(p);
            let reopen = over.keys().any(|key| key != "coverage.aca.enhanced_subsidies");
            self.market.reload_scheduled_params(&mut self.ctx, &self.people, reopen);
        }
        self.time("immigration", |w| {
            w.immigration.step(&mut w.ctx, &mut w.people, &mut w.market.life);
        });
        if self.ctx.is_annual_month() {
            self.time("annual", |w| w.market.annual(&mut w.ctx, &mut w.people));
        }
        self.time("work_capacity", |w| {
            let cap: Vec<f32> = (0..w.people.len()).map(|i| w.health.work_capacity(hs_core::ids::PersonId(i as u32))).collect();
            w.market.set_work_capacity(cap);
        });
        self.time("market_begin", |w| w.market.begin_month(&mut w.ctx, &mut w.people));
        let mut needs = self.time("health_step", |w| w.health.step_month(&mut w.ctx, &mut w.people));
        let clinical_count = needs.len();
        let results = self.time("resolve", |w| {
            let professional = &w.health.params().professional;
            let mut ancillary = Vec::new();
            let mut results = w.market.resolve_observing_deliveries(&mut w.ctx, &mut w.people, &needs, |need, service| {
                if let Some(work) = professional.companion_for_delivery(need, service) {
                    ancillary.push(work);
                }
            });
            if !ancillary.is_empty() {
                // Clinical encounters get first access to monthly capacity. Ancillary work is billed once.
                results.extend(w.market.resolve(&mut w.ctx, &mut w.people, &ancillary));
                needs.extend(ancillary);
            }
            results
        });
        assert_eq!(results.len(), needs.len(), "the market must answer every need");
        if self.diag.is_some() && self.ctx.is_measuring() {
            let now = self.ctx.month;
            let mut d = self.diag.take().expect("checked");
            if d.rows.is_empty() {
                d.rows = vec![Default::default(); hs_core::care::ServiceLine::COUNT];
            }
            for p in self.people.alive_ids() {
                d.person_months[self.people.is_insured(p, now) as usize] += 1;
            }
            for (n, r) in needs.iter().zip(&results) {
                let ins = self.people.is_insured(n.person, now) as usize;
                let row = &mut d.rows[n.service as usize][ins];
                row.needs += 1;
                row.base_units += n.base_units as f64;
                if r.received {
                    row.delivered += 1;
                    row.delay[(r.delay_months as usize).min(3)] += 1;
                    row.billed_cents += r.price_paid_total.cents();
                } else if let Some(f) = r.forgone_reason {
                    row.forgone[f as usize] += 1;
                }
            }
            self.diag = Some(d);
        }
        self.time("health_apply", |w| w.health.apply_results(&mut w.ctx, &mut w.people, &needs[..clinical_count], &results[..clinical_count]));
        self.time("market_end", |w| w.market.end_month(&mut w.ctx, &mut w.people));
        self.time("metrics", |w| {
            let now = w.ctx.month;
            let mac = *w.ctx.macro_state();
            w.collector.observe_macro(&mac);
            w.collector.observe_care(&needs, &results);
            let deaths = w.health.take_death_log();
            w.collector.observe_people(&w.people, now, &deaths);
            w.extra.observe_care(&w.market, &w.people, now, &results);
            if w.collector.is_measuring() { w.extra.observe_survey_coverage(&w.market, &w.people, now); }
            w.extra.observe_marketplace(&w.market, &w.people, now);
            w.extra.observe_hospital_close(&w.market, now, w.ctx.annual_month);
            w.extra.observe_deaths(&w.people, now, &deaths);
            if now.month_of_year() == 11 {
                let firms = w.market.ents.active().filter(|e| e.model.has(hs_core::enterprise::CapabilityKind::BearRisk)).count();
                w.ctx.sink.set_gauge(keys::FIRMS, firms as f64);
                let snap = w.ctx.sink.close_year();
                let measuring = w.collector.is_measuring();
                w.collector.close_year(&w.ctx, &w.people, &w.market.employers, &snap, now);
                let mut ex = w.extra.finish(&w.market, &w.people, now);
                let st = w.health.stats().clone();
                health_extras(&st, &w.health_prev, &mut ex);
                ex.insert("pop.immigrants".into(), (w.immigration.arrived - w.arrived_prev) as f64);
                w.arrived_prev = w.immigration.arrived;
                w.health_prev = st;
                if let Some(y) = w.collector.years.last_mut().filter(|_| measuring) {
                    y.extras = ex;
                }
            }
            if now.month_of_year() == 11 {
                let f = w.market.take_flows();
                w.flows.push(f);
            }
        });
        self.ctx.advance();
    }

    /// Simulate `months` more months (stops at the end of the run).
    pub fn run_months(&mut self, months: u32) {
        for _ in 0..months.min(self.ctx.total_months.saturating_sub(self.ctx.month.0)) {
            self.step_month();
        }
    }

    /// Simulate to the end, calling `progress(fraction)` after each month; stop early if it returns `false`.
    pub fn run_with(&mut self, mut progress: impl FnMut(f32) -> bool) -> bool {
        let total = self.ctx.total_months.max(1) as f32;
        while !self.ctx.finished() {
            self.step_month();
            if !progress(self.ctx.month.0 as f32 / total) {
                return false;
            }
        }
        true
    }

    /// Simulate to the end.
    pub fn run_to_end(&mut self) {
        self.run_months(u32::MAX);
    }

    /// The yearly metrics finished so far.
    pub fn years(&self) -> &[hs_core::metrics::YearMetrics] {
        &self.collector.years
    }

    /// Finish into a [`RunResult`] (call after the last month).
    pub fn finish(self) -> RunResult {
        let World { ctx, people, collector, scenario, .. } = self;
        let groups = collector.groups(&people);
        let (life_histories, mut market_history): (_, MarketHistory) = ctx.sink.clone().finish(&people);
        for p in market_history.price_paths.iter_mut() {
            collector.normalise_index(&mut p.index);
        }
        let first = scenario.warmup_months();
        market_history.price_paths.retain(|p| p.month >= first);
        RunResult {
            scenario_name: scenario.name.clone(),
            run_index: ctx.run_index,
            seed: scenario.run_seed(ctx.run_index),
            years: collector.years,
            groups,
            life_histories,
            market_history,
            calibration: None,
        }
    }
}

/// Build, run to the end and finish one run.
pub fn run_one(scenario: &Scenario, base: &ParamSet, run_index: u32, opts: &SimOptions) -> Result<(RunResult, PhaseTimes)> {
    let mut w = World::new(scenario, base, run_index, opts)?;
    w.run_to_end();
    let t = w.phase_times();
    Ok((w.finish(), t))
}

/// Deaths by cause and age band, expected care-failure deaths by cause, and births, for the year
/// (the health model keeps running totals; this is the change since the last year end).
fn health_extras(now: &hs_health::system::HealthStats, prev: &hs_health::system::HealthStats, ex: &mut BTreeMap<String, f64>) {
    use hs_health::common::Cause;
    const BANDS: [&str; 6] = ["under1", "1_14", "15_44", "45_64", "65_84", "85plus"];
    ex.insert("health.births".into(), (now.births - prev.births) as f64);
    ex.insert("health.stillbirths".into(), (now.stillbirths - prev.stillbirths) as f64);
    for c in Cause::ALL {
        let i = c.idx();
        let n = now.deaths_by_cause[i] - prev.deaths_by_cause[i];
        if n > 0 {
            ex.insert(format!("cause.{}", c.label()), n as f64);
        }
        let a = now.attributable_by_cause[i] - prev.attributable_by_cause[i];
        if a > 1e-9 {
            ex.insert(format!("cause_attrib.{}", c.label()), a);
        }
        for (b, name) in BANDS.iter().enumerate() {
            let n = now.deaths_by_cause_band[i][b] - prev.deaths_by_cause_band[i][b];
            if n > 0 {
                ex.insert(format!("cause_band.{name}.{}", c.label()), n as f64);
            }
        }
    }
}
