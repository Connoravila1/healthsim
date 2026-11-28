//! LLM agents for healthsim (DESIGN.md sections 7 and 9).
//!
//! A language model can stand in for an actor (a household, an insurer or
//! other firm, a provider, an employer, an entrepreneur) so its choices can be
//! compared with rule-based and optimizer agents in the same simulated world.
//! It is a third behavioural model; it is not assumed to be rational.
//!
//! The model is reached through a small Python service (`py/llm_agent`) that
//! this crate starts as a child process and talks to with newline-delimited
//! JSON ([`wire`]).
//!
//! # Pieces
//!
//! * [`LlmDecider`]: implements [`hs_core::decide::Decider`], logs every
//!   decision, can reuse identical ones, and falls back to the native
//!   rule-based answer when the model cannot be asked.
//! * `ServiceClient` / [`ServiceConfig`]: the child process (the default-on `llm` feature; the web build leaves it out). Anything that
//!   implements [`Backend`] works in its place (tests use fakes).
//! * [`LlmStats`]: counters for the UI ("N decisions fell back").
//!
//! # How the composer should use it
//!
//! 1. For a scenario with `DeciderKind::Llm { sample, model }` for an actor
//!    kind, build `ServiceConfig::from_decider_kind(&kind)`, then
//!    `LlmDecider::with_service(cfg, native_fallback).reuse_identical(true).into_arc()`,
//!    and install it with `DeciderSet::set(kind, arc, sample)`. Keep one
//!    `Arc<LlmDecider>` (or the same `LlmDecider`) for the whole run so the
//!    service process, its cost counter and the log are shared.
//! 2. **Sampling**: for consumers, ask
//!    `DeciderSet::consumer_uses_external(seed, person, population)` for each
//!    person; only those people get requests built. Everyone else stays on the
//!    native path, which is also what makes matched rule-based twins possible.
//! 3. **Batching**: gather the `(DecisionPoint, DecisionRequest)` pairs of one
//!    month for all external actors and call [`LlmDecider::decide_many`] once,
//!    then apply the answers in input order. The service runs the batch
//!    concurrently. Calling [`Decider::decide`] one at a time works but is
//!    serial, so a sample of hundreds of actors becomes slow.
//! 4. **Cadence**: decide yearly where the actor allows it (enrolment, pricing,
//!    benefits) rather than monthly; this is the main cost lever (DESIGN.md
//!    section 9).
//! 5. **Reproducibility**: after the run, `take_log()` and save it with
//!    `DecisionLog::save`. To replay, use `ReplayDecider::strict(DecisionLog::load(..))`
//!    (never calls the service) or [`LlmDecider::replaying`].
//! 6. **Reporting**: show `stats().summary()`; `stats().fell_back()` is the
//!    count of decisions that used the native answer.
//!
//! LLM decisions never consume the Health, Population, Life or Macro streams:
//! this crate draws no random numbers, and the fallback decider gets a
//! `Decision` stream derived from the decision point.
//!
//! # Simplifications
//!
//! * The default model is Sonnet 5.5 ([`DEFAULT_MODEL`]); choose another per scenario
//!   (`DeciderKind::Llm.model`), in `py/llm_agent/config.toml`, or with `--model`.
//! * Money in requests and answers is in cents, as everywhere in hs-core; the
//!   model is told so and answers in cents.
//! * Rich actions (benefits offers, product launches, new enterprises) are
//!   built by the service from a small set of choices the model makes (which
//!   quote, how much to contribute, which capabilities); the model does not
//!   write arbitrary nested contract terms. See `py/llm_agent/README.md`.
//! * The cost guard is an estimate from a price table, checked before each
//!   call; calls already in flight can overshoot it slightly.

/// The model the service uses when a scenario names none.
pub const DEFAULT_MODEL: &str = "claude-sonnet-5-5";

/// Models offered in the UI as `(model id, label)`. The service accepts any
/// model id (a scenario's `DeciderKind::Llm.model` is passed through), so
/// this is only the pick-list; cheaper or older ids can be typed by hand.
pub const SUPPORTED_MODELS: &[(&str, &str)] = &[
    ("claude-sonnet-5-5", "Claude Sonnet 5.5 (default)"),
    ("claude-opus-5-5", "Claude Opus 5.5"),
    ("claude-fable-5-2", "Claude Fable 5.2"),
];

pub mod decider;
pub mod examples;
#[cfg(feature = "llm")]
pub mod process;
pub mod rules;
pub mod service;
pub mod wire;

pub use decider::{FallbackCounts, FallbackReason, LlmDecider, LlmStats};
pub use rules::{NeutralDecider, default_response, request_name, validate_action};
pub use service::{Backend, BackendItem, NoBackend, ServiceConfig, ServiceError};
#[cfg(feature = "llm")]
pub use process::ServiceClient;
pub use wire::{Usage, WireResponse};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn model_list_has_the_default_first_and_no_haiku() {
        assert_eq!(SUPPORTED_MODELS[0].0, DEFAULT_MODEL);
        assert!(SUPPORTED_MODELS[0].1.contains("default"));
        assert!(SUPPORTED_MODELS.iter().all(|(id, _)| !id.contains("haiku")));
        assert_eq!(SUPPORTED_MODELS.len(), 3);
    }

    #[test]
    fn config_from_scenario_kind() {
        use hs_core::scenario::DeciderKind;
        let k = DeciderKind::Llm { sample: Some(10), model: "claude-opus-5-5".into() };
        assert_eq!(ServiceConfig::from_decider_kind(&k).unwrap().model.as_deref(), Some("claude-opus-5-5"));
        assert!(ServiceConfig::from_decider_kind(&DeciderKind::RuleBased).is_none());
    }
}
