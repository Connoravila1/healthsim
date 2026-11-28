//! The line protocol between the Rust side and the Python service
//! (`py/llm_agent`): one JSON object per line in each direction.
//!
//! Request (Rust to service):
//!
//! ```json
//! {"id": 7, "point": {..DecisionPoint..}, "request": {..DecisionRequest..},
//!  "fallback": {"action": {..}, "reason": ".."}}
//! ```
//!
//! `fallback` is the native rule-based answer; the service returns it, flagged,
//! when it cannot or may not ask the model (refusal, exhausted budget, dry run,
//! error). The Rust side always keeps its own copy and does not depend on the
//! echo.
//!
//! Response (service to Rust), in any order:
//!
//! ```json
//! {"id": 7, "response": {"action": {..}, "reason": ".."} | null,
//!  "model": "claude-opus-5-5",
//!  "usage": {"input_tokens": 0, "output_tokens": 0,
//!            "cache_creation_input_tokens": 0, "cache_read_input_tokens": 0, "cost_usd": 0.0},
//!  "run_cost_usd": 0.0, "refused": false, "budget_exhausted": false,
//!  "fallback": false, "fallback_reason": null, "error": null}
//! ```
//!
//! The service reads until end of input, finishes what is in flight, then exits.

use hs_core::decide::{DecisionPoint, DecisionRequest, DecisionResponse};
use serde::{Deserialize, Serialize};

/// One request line.
#[derive(Debug, Serialize)]
pub struct WireRequest<'a> {
    /// Correlation id (unique per service process).
    pub id: u64,
    /// Who decides and when.
    pub point: &'a DecisionPoint,
    /// The question.
    pub request: &'a DecisionRequest,
    /// Native answer to fall back on (omitted when the caller supplied none).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fallback: Option<serde_json::Value>,
}

/// Token and cost accounting for one call (or, summed, for a run).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Usage {
    /// Uncached input tokens.
    #[serde(default)]
    pub input_tokens: u64,
    /// Output tokens (thinking included).
    #[serde(default)]
    pub output_tokens: u64,
    /// Tokens written to the prompt cache.
    #[serde(default)]
    pub cache_creation_input_tokens: u64,
    /// Tokens read from the prompt cache.
    #[serde(default)]
    pub cache_read_input_tokens: u64,
    /// Estimated cost in US dollars from the service's price table.
    #[serde(default)]
    pub cost_usd: f64,
}

impl Usage {
    /// Add another usage into this one.
    pub fn add(&mut self, o: &Usage) {
        self.input_tokens += o.input_tokens;
        self.output_tokens += o.output_tokens;
        self.cache_creation_input_tokens += o.cache_creation_input_tokens;
        self.cache_read_input_tokens += o.cache_read_input_tokens;
        self.cost_usd += o.cost_usd;
    }
}

impl WireResponse {
    /// The decision as a typed response, or why it cannot be read.
    ///
    pub fn decision(&self) -> Result<Option<DecisionResponse>, String> {
        let Some(v) = &self.response else { return Ok(None) };
        serde_json::from_value(v.clone()).map(Some).map_err(|e| format!("unreadable decision: {e}"))
    }
}

/// One response line.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
pub struct WireResponse {
    /// Id of the request answered.
    pub id: u64,
    /// The decision; `None` when the service had nothing to return.
    #[serde(default)]
    pub response: Option<serde_json::Value>,
    /// Model that produced the answer.
    #[serde(default)]
    pub model: Option<String>,
    /// Usage of this call.
    #[serde(default)]
    pub usage: Usage,
    /// Running cost of the whole service process so far (USD).
    #[serde(default)]
    pub run_cost_usd: f64,
    /// The model refused (after any server-side fallback models also refused).
    #[serde(default)]
    pub refused: bool,
    /// The cost cap was reached, so no call was made.
    #[serde(default)]
    pub budget_exhausted: bool,
    /// `response` is the supplied fallback, not a model decision.
    #[serde(default)]
    pub fallback: bool,
    /// Why (`dry_run`, `refused`, `budget_exhausted`, `error`).
    #[serde(default)]
    pub fallback_reason: Option<String>,
    /// Error text, if the call failed.
    #[serde(default)]
    pub error: Option<String>,
}
