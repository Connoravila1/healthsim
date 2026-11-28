//! The Python decision service: its configuration and the [`Backend`] contract.
//!
//! [`ServiceClient`] (the `llm` feature, on by default; see `process.rs`) spawns `python -m llm_agent` on first
//! use and keeps it for the life of the client. A batch is written line by line by a writer
//! thread while the caller collects responses (the service answers in any
//! order), so neither side can block the other on a full pipe. If the service
//! cannot start, exits, or goes silent for longer than the timeout, the
//! batch's unanswered items come back as errors and the caller falls back;
//! the next batch tries a fresh process until `max_restarts` is used up.
//! Without the `llm` feature (the web build) no process can start and every decision uses its fallback.

use crate::wire::WireResponse;
use hs_core::decide::{DecisionPoint, DecisionRequest, DecisionResponse};
use std::path::PathBuf;
use std::time::Duration;

/// Why the service could not answer.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ServiceError {
    /// The process could not be started or died or timed out.
    #[error("decision service unavailable: {0}")]
    Unavailable(String),
}

/// One question in a batch.
#[derive(Clone, Copy, Debug)]
pub struct BackendItem<'a> {
    /// Who decides and when.
    pub point: &'a DecisionPoint,
    /// The question.
    pub request: &'a DecisionRequest,
    /// Native answer to fall back on.
    pub fallback: &'a DecisionResponse,
}

/// Where decisions come from: the Python service in production, a fake in tests.
pub trait Backend: Send + Sync {
    /// Answer a batch. Returns exactly one result per item, in order.
    fn call_many(&self, batch: &[BackendItem<'_>]) -> Vec<Result<WireResponse, ServiceError>>;
}

/// A backend that is never available, for replays that must not call anything.
#[derive(Debug, Default, Clone, Copy)]
pub struct NoBackend;

impl Backend for NoBackend {
    fn call_many(&self, batch: &[BackendItem<'_>]) -> Vec<Result<WireResponse, ServiceError>> {
        batch.iter().map(|_| Err(ServiceError::Unavailable("no service configured".into()))).collect()
    }
}

/// How to start and run the service.
#[derive(Clone, Debug)]
pub struct ServiceConfig {
    /// Program and leading arguments, default `["python3", "-m", "llm_agent"]`
    /// (the program can also be set with the `HS_LLM_PYTHON` environment variable).
    pub command: Vec<String>,
    /// Directory containing the `llm_agent` package, put on `PYTHONPATH`
    /// (default: `py/llm_agent` of this workspace, when it exists).
    pub python_path: Option<PathBuf>,
    /// Extra environment variables.
    pub env: Vec<(String, String)>,
    /// Model id (the scenario's `DeciderKind::Llm.model`); `None` = the service default.
    pub model: Option<String>,
    /// Reasoning effort (`low`, `medium`, `high`, ...); `None` = the service default.
    pub effort: Option<String>,
    /// Stop calling the model once the estimated cost reaches this (USD).
    pub max_cost_usd: Option<f64>,
    /// Maximum concurrent API calls inside the service.
    pub concurrency: Option<usize>,
    /// Never call the API: the service returns each request's fallback.
    pub dry_run: bool,
    /// Price table file (TOML) replacing the built-in one.
    pub pricing_file: Option<PathBuf>,
    /// Longest silence tolerated while waiting for an answer.
    pub timeout: Duration,
    /// How many times a dead service is restarted before giving up for good.
    pub max_restarts: u32,
}

impl Default for ServiceConfig {
    fn default() -> Self {
        let python = std::env::var("HS_LLM_PYTHON").unwrap_or_else(|_| "python3".to_string());
        let default_dir = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../py/llm_agent"));
        ServiceConfig {
            command: vec![python, "-m".into(), "llm_agent".into()],
            python_path: default_dir.is_dir().then_some(default_dir),
            env: Vec::new(),
            model: None,
            effort: None,
            max_cost_usd: None,
            concurrency: None,
            dry_run: false,
            pricing_file: None,
            timeout: Duration::from_secs(900),
            max_restarts: 2,
        }
    }
}

impl ServiceConfig {
    /// Default configuration for a model (`None` = the service's default model).
    pub fn for_model(model: Option<&str>) -> Self {
        ServiceConfig { model: model.map(str::to_string), ..Self::default() }
    }

    /// Configuration from a scenario's decider kind; `None` if it is not `Llm`.
    pub fn from_decider_kind(kind: &hs_core::scenario::DeciderKind) -> Option<Self> {
        match kind {
            hs_core::scenario::DeciderKind::Llm { model, .. } => Some(Self::for_model(Some(model))),
            _ => None,
        }
    }

    /// The service in `--dry-run` mode (no API calls).
    pub fn dry_run(mut self) -> Self {
        self.dry_run = true;
        self
    }

    /// Set the cost cap in USD.
    pub fn max_cost_usd(mut self, usd: f64) -> Self {
        self.max_cost_usd = Some(usd);
        self
    }

    /// Set the reasoning effort.
    pub fn effort(mut self, effort: &str) -> Self {
        self.effort = Some(effort.to_string());
        self
    }

    /// Set the concurrency bound.
    pub fn concurrency(mut self, n: usize) -> Self {
        self.concurrency = Some(n);
        self
    }

    /// Replace the command (program and leading arguments).
    pub fn command<I: IntoIterator<Item = S>, S: Into<String>>(mut self, cmd: I) -> Self {
        self.command = cmd.into_iter().map(Into::into).collect();
        self
    }

    /// Set the silence timeout.
    pub fn timeout(mut self, t: Duration) -> Self {
        self.timeout = t;
        self
    }

    /// The command-line arguments that follow `command`.
    pub fn args(&self) -> Vec<String> {
        let mut a = Vec::new();
        if let Some(m) = &self.model {
            a.extend(["--model".to_string(), m.clone()]);
        }
        if let Some(e) = &self.effort {
            a.extend(["--effort".to_string(), e.clone()]);
        }
        if let Some(c) = self.max_cost_usd {
            a.extend(["--max-cost-usd".to_string(), c.to_string()]);
        }
        if let Some(n) = self.concurrency {
            a.extend(["--concurrency".to_string(), n.to_string()]);
        }
        if let Some(p) = &self.pricing_file {
            a.extend(["--pricing".to_string(), p.display().to_string()]);
        }
        if self.dry_run {
            a.push("--dry-run".to_string());
        }
        a
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn args_reflect_config() {
        let cfg = ServiceConfig::for_model(Some("claude-haiku-5-5")).effort("low").max_cost_usd(2.5).concurrency(4).dry_run();
        assert_eq!(
            cfg.args(),
            ["--model", "claude-haiku-5-5", "--effort", "low", "--max-cost-usd", "2.5", "--concurrency", "4", "--dry-run"]
        );
        assert!(ServiceConfig::for_model(None).args().is_empty());
    }
}
