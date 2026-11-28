//! [`LlmDecider`]: a language model standing in for an actor.
//!
//! It implements [`Decider`], so it plugs into a
//! [`DeciderSet`](hs_core::decide::DeciderSet) like any other module, and adds
//! [`decide_many`](LlmDecider::decide_many) for sending a whole month's
//! decisions in one batch. See the crate docs for how a composer should use it.

use crate::rules::{default_response, validate_action};
use crate::service::{Backend, BackendItem, NoBackend, ServiceConfig};
use crate::wire::{Usage, WireResponse};
use hs_core::decide::{
    DecisionKey, DecisionLog, DecisionPoint, DecisionRequest, DecisionResponse, Decider,
};
use hs_core::rng::{StreamKind, StreamRng, stream};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// Salt of the decision stream handed to the fallback decider in `decide_many`
/// (kept distinct from the salt other modules use for the same actor and month).
const FALLBACK_SALT: u32 = 0x4c4c_4d46;

/// Why a decision did not come from the model.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FallbackReason {
    /// The service could not be started, died, or timed out.
    ServiceUnavailable,
    /// The model (and any server-side fallback model) refused.
    Refused,
    /// The cost cap was reached.
    BudgetExhausted,
    /// The service reported an error (bad request, rate limit that outlasted retries, ...).
    Error,
    /// The service answered with something that is not a legal answer to the request.
    Invalid,
    /// The service ran in dry-run mode (no API calls).
    DryRun,
}

impl FallbackReason {
    fn label(self) -> &'static str {
        match self {
            FallbackReason::ServiceUnavailable => "service_unavailable",
            FallbackReason::Refused => "refused",
            FallbackReason::BudgetExhausted => "budget_exhausted",
            FallbackReason::Error => "error",
            FallbackReason::Invalid => "invalid",
            FallbackReason::DryRun => "dry_run",
        }
    }
}

/// How many decisions fell back, by reason.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FallbackCounts {
    /// See [`FallbackReason::ServiceUnavailable`].
    pub service_unavailable: u64,
    /// See [`FallbackReason::Refused`].
    pub refused: u64,
    /// See [`FallbackReason::BudgetExhausted`].
    pub budget_exhausted: u64,
    /// See [`FallbackReason::Error`].
    pub error: u64,
    /// See [`FallbackReason::Invalid`].
    pub invalid: u64,
    /// See [`FallbackReason::DryRun`].
    pub dry_run: u64,
}

impl FallbackCounts {
    /// All fallbacks.
    pub fn total(&self) -> u64 {
        self.service_unavailable + self.refused + self.budget_exhausted + self.error + self.invalid + self.dry_run
    }

    fn bump(&mut self, r: FallbackReason) {
        match r {
            FallbackReason::ServiceUnavailable => self.service_unavailable += 1,
            FallbackReason::Refused => self.refused += 1,
            FallbackReason::BudgetExhausted => self.budget_exhausted += 1,
            FallbackReason::Error => self.error += 1,
            FallbackReason::Invalid => self.invalid += 1,
            FallbackReason::DryRun => self.dry_run += 1,
        }
    }
}

/// Counters for the UI and the run manifest.
///
/// Invariant: `requests == model_decisions + reused + fallbacks.total()`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LlmStats {
    /// Decisions asked for.
    pub requests: u64,
    /// Decisions the model made.
    pub model_decisions: u64,
    /// Decisions answered from the log without a call (identical situation).
    pub reused: u64,
    /// Decisions that fell back to the native answer.
    pub fallbacks: FallbackCounts,
    /// Summed token usage and estimated cost of the calls made.
    pub usage: Usage,
}

impl LlmStats {
    /// Decisions that fell back.
    pub fn fell_back(&self) -> u64 {
        self.fallbacks.total()
    }

    /// One line for the UI, for example
    /// `"12 of 500 decisions fell back (3 refused, 9 budget exhausted); 488 from the model, 0 reused; $1.84"`.
    pub fn summary(&self) -> String {
        let f = &self.fallbacks;
        let mut parts = Vec::new();
        for (n, name) in [
            (f.service_unavailable, "service unavailable"),
            (f.refused, "refused"),
            (f.budget_exhausted, "budget exhausted"),
            (f.error, "error"),
            (f.invalid, "invalid answer"),
            (f.dry_run, "dry run"),
        ] {
            if n > 0 {
                parts.push(format!("{n} {name}"));
            }
        }
        let detail = if parts.is_empty() { String::new() } else { format!(" ({})", parts.join(", ")) };
        format!(
            "{} of {} decisions fell back{detail}; {} from the model, {} reused; ${:.2}",
            self.fell_back(),
            self.requests,
            self.model_decisions,
            self.reused,
            self.usage.cost_usd
        )
    }
}

/// A language-model decider. Cheap to share (`Arc<LlmDecider>` implements
/// [`Decider`] through [`LlmDecider::into_arc`]).
///
/// * Every decision, from the model or from the fallback, is recorded in a
///   [`DecisionLog`] (with the model's reason), retrievable with
///   [`take_log`](Self::take_log) / [`snapshot_log`](Self::snapshot_log).
/// * With [`reuse_identical`](Self::reuse_identical), a decision already in the
///   log for the same actor, month and request is returned without a call.
///   Seed the log with [`with_log`](Self::with_log) to continue a run.
/// * It never draws from a health, population, life or macro stream. The only
///   randomness it touches is the `Decision` stream of the actor, and only
///   through the fallback decider.
pub struct LlmDecider {
    backend: Arc<dyn Backend>,
    fallback: Arc<dyn Decider>,
    log: Mutex<DecisionLog>,
    reuse_identical: bool,
    stats: Mutex<LlmStats>,
}

impl LlmDecider {
    /// A decider over any backend. `fallback` is the native rule-based
    /// decider whose answer is used when the model cannot be asked.
    pub fn new(backend: Arc<dyn Backend>, fallback: Arc<dyn Decider>) -> Self {
        LlmDecider {
            backend,
            fallback,
            log: Mutex::new(DecisionLog::new()),
            reuse_identical: false,
            stats: Mutex::new(LlmStats::default()),
        }
    }

    /// A decider backed by the Python service started from `cfg`.
    pub fn with_service(cfg: ServiceConfig, fallback: Arc<dyn Decider>) -> Self {
        #[cfg(feature = "llm")]
        let backend: Arc<dyn Backend> = Arc::new(crate::process::ServiceClient::new(cfg));
        #[cfg(not(feature = "llm"))]
        let backend: Arc<dyn Backend> = {
            let _ = cfg;
            Arc::new(NoBackend)
        };
        Self::new(backend, fallback)
    }

    /// A decider that answers from `log` only and never calls anything:
    /// decisions missing from the log use the fallback and are counted as
    /// `service_unavailable`. (For a strict replay use
    /// [`ReplayDecider::strict`](hs_core::decide::ReplayDecider::strict).)
    pub fn replaying(log: DecisionLog, fallback: Arc<dyn Decider>) -> Self {
        Self::new(Arc::new(NoBackend), fallback).with_log(log).reuse_identical(true)
    }

    /// Return identical past decisions instead of asking again.
    pub fn reuse_identical(mut self, yes: bool) -> Self {
        self.reuse_identical = yes;
        self
    }

    /// Continue an existing log.
    pub fn with_log(mut self, log: DecisionLog) -> Self {
        self.log = Mutex::new(log);
        self
    }

    /// Wrap in an `Arc` for a [`DeciderSet`](hs_core::decide::DeciderSet).
    pub fn into_arc(self) -> Arc<LlmDecider> {
        Arc::new(self)
    }

    /// Counters so far.
    pub fn stats(&self) -> LlmStats {
        *self.stats.lock().expect("llm stats poisoned")
    }

    /// Take the decision log, leaving an empty one.
    pub fn take_log(&self) -> DecisionLog {
        std::mem::take(&mut *self.log.lock().expect("decision log poisoned"))
    }

    /// Copy of the decision log.
    pub fn snapshot_log(&self) -> DecisionLog {
        self.log.lock().expect("decision log poisoned").clone()
    }

    /// Answer a batch of decisions at once, in input order.
    ///
    /// **The composer should gather every LLM decision of a month (all sampled
    /// consumers, employers, firms) and call this once**: the service runs the
    /// calls concurrently, so a month of 500 decisions takes about as long as
    /// `500 / concurrency` calls instead of 500 in a row. Identical requests in
    /// one batch are sent once when `reuse_identical` is on.
    ///
    /// Each decision's fallback is computed by the fallback decider with a
    /// `Decision` stream derived from the point, so the result does not depend
    /// on the order or size of batches.
    pub fn decide_many(&self, batch: &[(DecisionPoint, DecisionRequest)]) -> Vec<DecisionResponse> {
        let fallbacks: Vec<Option<DecisionResponse>> = batch
            .iter()
            .map(|(at, req)| {
                // Skip the (cheap but not free) fallback computation for decisions the log answers.
                if self.reuse_identical && self.logged(at, req).is_some() {
                    return None;
                }
                let entity = at.actor.id ^ ((at.actor.kind as u64) << 56);
                let mut rng = stream(at.run_id, StreamKind::Decision, entity, at.period.0, FALLBACK_SALT);
                Some(self.fallback.decide(at, req, &mut rng))
            })
            .collect();
        self.resolve(batch, fallbacks)
    }

    fn logged(&self, at: &DecisionPoint, req: &DecisionRequest) -> Option<DecisionResponse> {
        self.log.lock().expect("decision log poisoned").lookup(at, req).cloned()
    }

    /// The shared path. `fallbacks[i]` is `None` only when the log already has the answer.
    fn resolve(
        &self,
        batch: &[(DecisionPoint, DecisionRequest)],
        fallbacks: Vec<Option<DecisionResponse>>,
    ) -> Vec<DecisionResponse> {
        let n = batch.len();
        let mut out: Vec<Option<DecisionResponse>> = vec![None; n];
        let mut reused = vec![false; n];
        // Items to ask the model about: first occurrence of each key.
        let mut to_ask: Vec<usize> = Vec::new();
        let mut first_of: HashMap<DecisionKey, usize> = HashMap::new();
        let mut copy_from: Vec<Option<usize>> = vec![None; n];

        for (i, (at, req)) in batch.iter().enumerate() {
            if self.reuse_identical {
                if let Some(r) = self.logged(at, req) {
                    out[i] = Some(r);
                    reused[i] = true;
                    continue;
                }
                match first_of.entry(DecisionKey::new(at, req)) {
                    std::collections::hash_map::Entry::Occupied(e) => {
                        copy_from[i] = Some(*e.get());
                        continue;
                    }
                    std::collections::hash_map::Entry::Vacant(v) => {
                        v.insert(i);
                    }
                }
            }
            to_ask.push(i);
        }

        let mut outcomes: HashMap<usize, Outcome> = HashMap::with_capacity(to_ask.len());
        if !to_ask.is_empty() {
            // The log can change between the two passes when threads share the decider; be safe.
            let fbs: Vec<DecisionResponse> =
                to_ask.iter().map(|&i| fallbacks[i].clone().unwrap_or_else(|| default_response(&batch[i].1))).collect();
            let items: Vec<BackendItem<'_>> = to_ask
                .iter()
                .zip(&fbs)
                .map(|(&i, fb)| BackendItem { point: &batch[i].0, request: &batch[i].1, fallback: fb })
                .collect();
            let results = self.backend.call_many(&items);
            for ((&i, fb), res) in to_ask.iter().zip(fbs.iter().cloned()).zip(results) {
                let o = match res {
                    Err(e) => Outcome {
                        response: tag(fb, FallbackReason::ServiceUnavailable, &e.to_string()),
                        reason: Some(FallbackReason::ServiceUnavailable),
                        usage: Usage::default(),
                    },
                    Ok(w) => classify(&batch[i].1, fb, w),
                };
                outcomes.insert(i, o);
            }
        }

        let mut stats = LlmStats::default();
        let mut records: Vec<(usize, DecisionResponse)> = Vec::with_capacity(n);
        for i in 0..n {
            stats.requests += 1;
            let resp = if reused[i] {
                stats.reused += 1;
                out[i].take().expect("reused response present")
            } else if let Some(src) = copy_from[i] {
                // A duplicate of an earlier item in this batch: same answer, no extra call.
                let o = &outcomes[&src];
                match o.reason {
                    Some(_) => stats.fallbacks.bump(o.reason.expect("checked")),
                    None => stats.model_decisions += 1,
                }
                o.response.clone()
            } else {
                let o = &outcomes[&i];
                stats.usage.add(&o.usage);
                match o.reason {
                    Some(r) => stats.fallbacks.bump(r),
                    None => stats.model_decisions += 1,
                }
                o.response.clone()
            };
            records.push((i, resp));
        }

        {
            let mut log = self.log.lock().expect("decision log poisoned");
            for (i, r) in &records {
                log.record(&batch[*i].0, &batch[*i].1, r.clone());
            }
        }
        {
            let mut s = self.stats.lock().expect("llm stats poisoned");
            s.requests += stats.requests;
            s.model_decisions += stats.model_decisions;
            s.reused += stats.reused;
            let f = stats.fallbacks;
            s.fallbacks.service_unavailable += f.service_unavailable;
            s.fallbacks.refused += f.refused;
            s.fallbacks.budget_exhausted += f.budget_exhausted;
            s.fallbacks.error += f.error;
            s.fallbacks.invalid += f.invalid;
            s.fallbacks.dry_run += f.dry_run;
            s.usage.add(&stats.usage);
        }
        records.into_iter().map(|(_, r)| r).collect()
    }
}

/// Mark a fallback response with why it was used (kept in the logged reason).
fn tag(mut fb: DecisionResponse, why: FallbackReason, detail: &str) -> DecisionResponse {
    let prev = fb.reason.take().unwrap_or_default();
    let mut text = format!("[fallback: {}", why.label());
    if !detail.is_empty() {
        text.push_str(&format!(" - {detail}"));
    }
    text.push(']');
    if !prev.is_empty() {
        text.push(' ');
        text.push_str(&prev);
    }
    fb.reason = Some(text);
    fb
}

fn classify(req: &DecisionRequest, fb: DecisionResponse, w: WireResponse) -> Outcome {
    let usage = w.usage;
    let (response, reason) = if w.budget_exhausted {
        (tag(fb, FallbackReason::BudgetExhausted, ""), Some(FallbackReason::BudgetExhausted))
    } else if w.refused {
        (tag(fb, FallbackReason::Refused, ""), Some(FallbackReason::Refused))
    } else if let Some(e) = w.error.as_deref().filter(|e| !e.is_empty()) {
        (tag(fb, FallbackReason::Error, e), Some(FallbackReason::Error))
    } else if w.fallback {
        let r = if w.fallback_reason.as_deref() == Some("dry_run") { FallbackReason::DryRun } else { FallbackReason::Error };
        (tag(fb, r, w.fallback_reason.as_deref().unwrap_or("")), Some(r))
    } else {
        match w.decision() {
            Err(e) => (tag(fb, FallbackReason::Invalid, &e), Some(FallbackReason::Invalid)),
            Ok(Some(r)) => match validate_action(req, &r.action) {
                Ok(()) => (r, None),
                Err(e) => (tag(fb, FallbackReason::Invalid, &e), Some(FallbackReason::Invalid)),
            },
            Ok(None) => (tag(fb, FallbackReason::Error, "empty response"), Some(FallbackReason::Error)),
        }
    };
    Outcome { response, reason, usage }
}

/// What one asked decision turned into.
struct Outcome {
    response: DecisionResponse,
    reason: Option<FallbackReason>,
    usage: Usage,
}

impl Decider for LlmDecider {
    fn decide(&self, at: &DecisionPoint, req: &DecisionRequest, rng: &mut StreamRng) -> DecisionResponse {
        // The fallback is always computed, so the draws taken from `rng` do not depend on the outcome.
        let fb = self.fallback.decide(at, req, rng);
        let batch = [(*at, req.clone())];
        self.resolve(&batch, vec![Some(fb)]).remove(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::NeutralDecider;
    use crate::examples::example_requests;
    use crate::service::ServiceError;
    use hs_core::decide::{Action, ActorRef, FnDecider};
    use hs_core::scenario::ActorKind;
    use hs_core::units::Month;
    use rand::Rng;
    use std::sync::atomic::{AtomicUsize, Ordering};

    type Script = dyn Fn(usize, &BackendItem<'_>) -> Result<WireResponse, ServiceError> + Send + Sync;

    /// In-process stand-in for the service.
    struct Fake {
        script: Box<Script>,
        batches: Mutex<Vec<usize>>,
        calls: AtomicUsize,
    }

    impl Fake {
        fn new(f: impl Fn(usize, &BackendItem<'_>) -> Result<WireResponse, ServiceError> + Send + Sync + 'static) -> Arc<Self> {
            Arc::new(Fake { script: Box::new(f), batches: Mutex::new(vec![]), calls: AtomicUsize::new(0) })
        }
    }

    impl Backend for Fake {
        fn call_many(&self, batch: &[BackendItem<'_>]) -> Vec<Result<WireResponse, ServiceError>> {
            self.batches.lock().unwrap().push(batch.len());
            batch.iter().map(|it| (self.script)(self.calls.fetch_add(1, Ordering::SeqCst), it)).collect()
        }
    }

    fn ok(resp: DecisionResponse) -> Result<WireResponse, ServiceError> {
        Ok(WireResponse {
            response: Some(serde_json::to_value(resp).unwrap()),
            model: Some("m".into()),
            usage: Usage { input_tokens: 100, output_tokens: 10, cost_usd: 0.01, ..Default::default() },
            ..Default::default()
        })
    }

    fn at(id: u64, period: u32) -> DecisionPoint {
        DecisionPoint { run_id: 9, actor: ActorRef { kind: ActorKind::Consumer, id }, period: Month(period) }
    }

    fn coverage_req(premium_bump: i64) -> DecisionRequest {
        let mut r = example_requests().into_iter().find(|(n, _)| *n == "choose_coverage").unwrap().1;
        if let DecisionRequest::ChooseCoverage { options, .. } = &mut r {
            options[1].annual_premium_net.0 += premium_bump;
        }
        r
    }

    fn pick(option: u32) -> DecisionResponse {
        DecisionResponse { action: Action::Coverage { option }, reason: Some("model reason".into()) }
    }

    fn decider(fake: Arc<Fake>) -> LlmDecider {
        LlmDecider::new(fake, Arc::new(NeutralDecider))
    }

    #[test]
    fn model_answers_are_used_logged_and_counted() {
        let d = decider(Fake::new(|_, _| ok(pick(1))));
        let out = d.decide_many(&[(at(1, 0), coverage_req(0)), (at(2, 0), coverage_req(1))]);
        assert_eq!(out, vec![pick(1), pick(1)]);
        let s = d.stats();
        assert_eq!((s.requests, s.model_decisions, s.fell_back(), s.reused), (2, 2, 0, 0));
        assert_eq!(s.usage.input_tokens, 200);
        assert!((s.usage.cost_usd - 0.02).abs() < 1e-12);
        let log = d.snapshot_log();
        assert_eq!(log.len(), 2);
        assert_eq!(log.records()[0].response.reason.as_deref(), Some("model reason"));
    }

    #[test]
    fn one_batch_is_one_backend_call() {
        let fake = Fake::new(|_, _| ok(pick(1)));
        let d = decider(fake.clone());
        let batch: Vec<_> = (0..25).map(|i| (at(i, 3), coverage_req(i as i64))).collect();
        assert_eq!(d.decide_many(&batch).len(), 25);
        assert_eq!(*fake.batches.lock().unwrap(), vec![25]);
    }

    #[test]
    fn every_fallback_reason_is_counted_and_uses_the_native_answer() {
        let fake = Fake::new(|i, _| match i {
            0 => Ok(WireResponse { refused: true, fallback: true, ..Default::default() }),
            1 => Ok(WireResponse { budget_exhausted: true, fallback: true, ..Default::default() }),
            2 => Ok(WireResponse { error: Some("400".into()), fallback: true, ..Default::default() }),
            3 => Err(ServiceError::Unavailable("gone".into())),
            4 => ok(pick(99)), // not an option of the request
            5 => Ok(WireResponse { fallback: true, fallback_reason: Some("dry_run".into()), ..Default::default() }),
            _ => ok(pick(2)),
        });
        let d = decider(fake);
        let batch: Vec<_> = (0..7).map(|i| (at(i, 0), coverage_req(i as i64))).collect();
        let out = d.decide_many(&batch);
        let native = default_response(&coverage_req(0)).action;
        for r in &out[..6] {
            assert_eq!(r.action, native);
            assert!(r.reason.as_deref().unwrap().starts_with("[fallback: "), "{:?}", r.reason);
        }
        assert_eq!(out[6], pick(2));
        let s = d.stats();
        assert_eq!(
            s.fallbacks,
            FallbackCounts { service_unavailable: 1, refused: 1, budget_exhausted: 1, error: 1, invalid: 1, dry_run: 1 }
        );
        assert_eq!(s.fell_back(), 6);
        assert!(s.summary().starts_with("6 of 7 decisions fell back"), "{}", s.summary());
        // The logged reason says why.
        assert!(d.snapshot_log().records()[0].response.reason.as_ref().unwrap().contains("refused"));
    }

    #[test]
    fn reuse_identical_skips_calls_within_and_across_batches() {
        let fake = Fake::new(|_, _| ok(pick(1)));
        let d = decider(fake.clone()).reuse_identical(true);
        let r = coverage_req(0);
        let out = d.decide_many(&[(at(1, 0), r.clone()), (at(1, 0), r.clone()), (at(2, 0), r.clone())]);
        assert_eq!(out.len(), 3);
        assert_eq!(fake.calls.load(Ordering::SeqCst), 2, "the duplicate is not sent");
        d.decide_many(&[(at(1, 0), r.clone())]);
        assert_eq!(fake.calls.load(Ordering::SeqCst), 2);
        let s = d.stats();
        assert_eq!((s.requests, s.model_decisions, s.reused), (4, 3, 1));
        assert_eq!(s.requests, s.model_decisions + s.reused + s.fell_back());
        // A different month is a different situation.
        d.decide_many(&[(at(1, 1), r)]);
        assert_eq!(fake.calls.load(Ordering::SeqCst), 3);
    }

    #[test]
    fn without_reuse_identical_requests_are_asked_again() {
        let fake = Fake::new(|_, _| ok(pick(1)));
        let d = decider(fake.clone());
        let r = coverage_req(0);
        d.decide_many(&[(at(1, 0), r.clone()), (at(1, 0), r)]);
        assert_eq!(fake.calls.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn replaying_never_calls_and_continues_a_log() {
        let d = decider(Fake::new(|_, _| ok(pick(2)))).reuse_identical(true);
        d.decide_many(&[(at(1, 0), coverage_req(0))]);
        let log = d.take_log();
        let replay = LlmDecider::replaying(log, Arc::new(NeutralDecider));
        let out = replay.decide_many(&[(at(1, 0), coverage_req(0)), (at(1, 5), coverage_req(0))]);
        assert_eq!(out[0], pick(2));
        assert!(out[1].reason.as_deref().unwrap().contains("service_unavailable"));
        let s = replay.stats();
        assert_eq!((s.reused, s.fallbacks.service_unavailable), (1, 1));
    }

    #[test]
    fn decide_trait_method_matches_decide_many() {
        let d = decider(Fake::new(|_, _| ok(pick(1))));
        let mut rng = hs_core::rng::stream(1, StreamKind::Decision, 1, 0, 0);
        assert_eq!(d.decide(&at(1, 0), &coverage_req(0), &mut rng), pick(1));
        assert_eq!(d.stats().requests, 1);
    }

    #[test]
    fn fallback_does_not_depend_on_batch_composition() {
        // A fallback that uses its decision stream gives the same answer alone or in a batch.
        let noisy = Arc::new(FnDecider(|_, _, rng: &mut StreamRng| {
            DecisionResponse::new(Action::Coverage { option: (rng.random::<u64>() % 3) as u32 })
        }));
        let down = Fake::new(|_, _| Err(ServiceError::Unavailable("down".into())));
        let a = LlmDecider::new(down.clone(), noisy.clone());
        let b = LlmDecider::new(down, noisy);
        let one = a.decide_many(&[(at(7, 4), coverage_req(0))]);
        let many = b.decide_many(&[(at(1, 4), coverage_req(1)), (at(7, 4), coverage_req(0)), (at(3, 4), coverage_req(2))]);
        assert_eq!(one[0].action, many[1].action);
    }

    #[test]
    fn invariant_requests_equal_sum_of_outcomes_and_determinism() {
        // Property-style: a pseudo-random mix of outcomes, with duplicates, always balances,
        // and the same inputs give the same outputs.
        for seed in 0..20u64 {
            let mk = || {
                let script = move |i: usize, _: &BackendItem<'_>| match (i as u64 * 7 + seed) % 5 {
                    0 => Err(ServiceError::Unavailable("x".into())),
                    1 => Ok(WireResponse { refused: true, ..Default::default() }),
                    2 => ok(pick(77)),
                    _ => ok(pick(1)),
                };
                decider(Fake::new(script)).reuse_identical(seed % 2 == 0)
            };
            let batch: Vec<_> = (0..30u64).map(|i| (at(i % 11, (i % 3) as u32), coverage_req((i % 7) as i64))).collect();
            let (d1, d2) = (mk(), mk());
            let (o1, o2) = (d1.decide_many(&batch), d2.decide_many(&batch));
            assert_eq!(o1, o2);
            let s = d1.stats();
            assert_eq!(s.requests, 30);
            assert_eq!(s.requests, s.model_decisions + s.reused + s.fell_back(), "seed {seed}");
            assert_eq!(d1.snapshot_log().len(), 30);
        }
    }

    #[test]
    fn found_enterprise_none_is_rebuilt_from_the_wire_form() {
        let req = example_requests().into_iter().find(|(n, _)| *n == "found_enterprise").unwrap().1;
        let fake = Fake::new(|_, _| {
            Ok(WireResponse {
                response: Some(serde_json::json!({"action": {"type": "found", "enterprise": null}, "reason": "no gap"})),
                ..Default::default()
            })
        });
        let out = decider(fake).decide_many(&[(at(1, 0), req)]);
        assert_eq!(out[0].action, Action::Found { enterprise: None });
        assert_eq!(out[0].reason.as_deref(), Some("no gap"));
    }

    #[test]
    fn default_responses_are_valid_for_every_example() {
        for (name, req) in example_requests() {
            validate_action(&req, &default_response(&req).action).unwrap_or_else(|e| panic!("{name}: {e}"));
        }
    }
}
