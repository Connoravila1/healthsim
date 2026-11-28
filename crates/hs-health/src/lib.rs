//! Health: who gets sick, what care they need, and what happens when care is
//! forgone, delayed or of low quality. Implements [`hs_core::care::HealthModel`]
//! as [`HealthSystem`].
//!
//! # Public API
//! * [`HealthSystem::new`] / [`HealthSystem::from_dir`]: build from `params/health` (every key the
//!   model reads must exist; all missing keys are reported together).
//! * The [`hs_core::care::HealthModel`] methods `on_start`, `step_month`, `apply_results`.
//! * [`HealthSystem::conditions`], [`expected_annual_cost`](HealthSystem::expected_annual_cost),
//!   [`work_capacity`](HealthSystem::work_capacity), [`prevention_score`](HealthSystem::prevention_score),
//!   [`frailty`](HealthSystem::frailty), [`ltc_level`](HealthSystem::ltc_level),
//!   [`informal_care_months`](HealthSystem::informal_care_months), [`has_condition`](HealthSystem::has_condition).
//! * [`HealthSystem::offer_prevention`]: returns the [`hs_core::care::CareNeed`] of a prevention
//!   programme ([`Intervention`]); the payer resolves it with the month's other needs and the
//!   effect is applied from its result.
//! * [`HealthSystem::stats`] ([`HealthStats`]) and the sink counters in [`system::keys`].
//!
//! # Mechanisms
//! * **State**: one `PersonHealth` record per person (about 300 bytes, columnar `Vec`, stepped in
//!   parallel chunks): 24 condition slots with stage and flags, up to three open acute episodes,
//!   frailty, adherence, care quality, prevention score, smoking and weight class, pregnancy.
//! * **Conditions**: cancers with a preclinical phase, stage progression, screening detection and a
//!   stage-specific treatment plan (surgery, chemotherapy, radiation); hypertension, coronary disease,
//!   heart attack, stroke, heart failure with decompensations; type 1 and 2 diabetes with DKA, foot
//!   ulcers and amputation; CKD, dialysis and transplant; COPD and asthma with exacerbations;
//!   depression, serious mental illness, suicide, substance use and overdose; injuries; severe
//!   infections and routine acute illness; pregnancy, delivery, newborn care; dementia, frailty and
//!   long-term care with informal care; osteoarthritis and joint replacement; back pain; preventive
//!   care and vaccination; pandemics driven by `ctx.shocks_now()`.
//! * **Consequences of care failure**: each [`CareNeed`](hs_core::care::CareNeed) carries a
//!   `consequence_if_forgone` computed from the person's state. In `apply_results` a forgone, late
//!   or poor-quality result changes the mechanism that raised the need: a work-up that does not
//!   happen leaves the condition undiagnosed; a lapsed fill removes treated or controlled status;
//!   an emergency episode that is not received uses the untreated case fatality; a missed
//!   cancer plan raises the death hazard towards the untreated survival; any remaining
//!   forgone need adds a care-gap hazard from its consequence. Quality scales case fatality and
//!   complications by `kq x (reference - quality)`. The consequences of undifferentiated emergency, admission
//!   and surgery needs are scaled from in-hospital mortality by age (`general.rs`), so a forgone admission
//!   costs a child far less than an 85-year-old. In an acute episode, care that is received but late can
//!   raise the death probability at most by `health.general.delayed_care_max_relative_rise` times the
//!   timely-care probability; only care that never arrives uses the untreated probability.
//! * **Attribution**: every death hazard is stored as `(cf, forgone, delayed, quality)`, where `cf`
//!   is the hazard the same person would have had if the care had been received in time
//!   at reference quality. A death keeps the shares of its cause hazard that belong to each part,
//!   so `deaths.attributable_to_forgone_care` is the exact expectation of the counterfactual
//!   difference, and the transparent breakdown is kept in [`HealthStats`].
//! * **Background mortality** comes from US period life tables (parameters
//!   `health.mortality.qx_per1000.*`) scaled by `1 - modeled_share(age band)`: the modelled causes
//!   are added on top, so with all care received the total reproduces the life table (test
//!   `all_care_reproduces_life_table`). `modeled_share` is a calibration (Estimated), set from that test;
//!   at 85 and over it is low (about a third) because most deaths at the oldest ages have no single
//!   modelled cause. Background hazard is also scaled by frailty.
//! * **Common random numbers**: every draw is `StreamKind::Health` (or `Population` for the initial
//!   state), keyed by `(person, month, salt)` and addressed by position (`draws::Draws`), so a
//!   person's draws never depend on how many other draws were made, on parallel scheduling, or on
//!   scenario decisions. Scenarios with the same seed differ only through care.
//!
//! # Simplifications (revisit if results hinge on them)
//! * Births and deaths of people other than through this crate (migration, household changes) are
//!   handled by lazily seeding any person without a state at the next `step_month`.
//! * Relative risks of risk factors and comorbidities are multiplicative and normalised so that the
//!   starting population reproduces the incidence curves; they are not re-normalised as the
//!   population ages (so incidence drifts a little from the input curves over decades).
//! * Cause-of-death labels follow modelled mechanisms, not death certificates; excess mortality
//!   of chronic conditions is the cause-specific part, and the age pattern at 85+ is under-modelled
//!   (see the low `modeled_share`). Homicide, liver disease and similar are in the background.
//! * A person has at most one stage per condition; cancers are one primary at a time; there is one
//!   cancer treatment plan per diagnosis (no recurrence modelling beyond re-presentation).
//! * Dementia and frailty are indexes, not diseases with their own causes of death beyond the
//!   excess hazard; long-term care is a single need with three levels.
//! * Pregnancy complications (gestational diabetes, hypertensive disorder, multiples) are drawn at
//!   conception from age, weight and chronic conditions; care changes the outcome only through
//!   prenatal-care adequacy (preterm birth, stillbirth), delivery care and neonatal care.
//! * Infectious disease is not transmitted person to person outside pandemics: routine illness and
//!   severe infection are independent per person; a pandemic wave infects a fixed share of people over
//!   its duration with a weight by age and susceptibility, not an epidemic curve fed back from
//!   behaviour.
//! * Drug names, specific procedures and costs per service are not modelled here: needs carry a
//!   service line and units, prices come from the delivery crate. `expected_annual_cost` uses
//!   national average dollar figures from `params/health` as a ranking proxy only.
//! * Quality enters as a single scalar per received need and a running average per person.
//!
//! # Parameters
//! `params/health/*.toml`; keys are `health.<area>.<name>` (conditions use the keys of [`Cond::key`]).
//! Age curves are given at ages 0, 15, 25, 35, 45, 55, 65, 75, 85, 95 (`...a<age>`) and interpolated
//! linearly, flat to age 10 before the first ramp. `x.male_ratio` multiplies the female/average curve for men.
#![allow(clippy::too_many_arguments)]

pub mod acute;
pub mod aging;
pub mod api;
pub mod cancer;
pub mod chronic;
pub mod common;
pub mod costs;
pub mod curves;
pub mod cvd;
pub mod disability;
pub mod postacute;
pub mod draws;
pub mod general;
pub mod infect;
pub mod init;
pub mod injury;
pub mod meta;
pub mod mental;
pub mod mortality;
pub mod params;
pub mod person;
pub mod prevention;
pub mod professional;
pub mod repro;
pub mod resp;
pub mod risk;
pub mod state;
pub mod system;

pub use api::ConditionSummary;
pub use common::{Cause, Cond};
pub use prevention::Intervention;
pub use system::{HealthStats, HealthSystem};
