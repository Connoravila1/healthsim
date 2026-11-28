//! The Python decision service as a long-lived child process.
//!
//! [`ServiceClient`] spawns `python -m llm_agent` on first use and keeps it
//! for the life of the client. A batch is written line by line by a writer
//! thread while the caller collects responses (the service answers in any
//! order), so neither side can block the other on a full pipe. If the service
//! cannot start, exits, or goes silent for longer than the timeout, the
//! batch's unanswered items come back as errors and the caller falls back;
//! the next batch tries a fresh process until `max_restarts` is used up.

use crate::wire::{WireRequest, WireResponse};
use hs_core::decide::{DecisionPoint, DecisionRequest, DecisionResponse};
use std::collections::{HashMap, VecDeque};
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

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

enum Event {
    Line(String),
    Eof,
}

/// A running service process with its pipes.
struct Proc {
    child: Child,
    to_service: Option<Sender<String>>,
    from_service: Receiver<Event>,
    stderr_tail: Arc<Mutex<VecDeque<String>>>,
}

impl Proc {
    fn spawn(cfg: &ServiceConfig) -> Result<Proc, String> {
        let (program, lead) = cfg.command.split_first().ok_or("empty service command")?;
        let mut cmd = Command::new(program);
        cmd.args(lead).args(cfg.args());
        cmd.env("PYTHONUNBUFFERED", "1");
        if let Some(dir) = &cfg.python_path {
            let mut paths = vec![dir.clone()];
            if let Some(existing) = std::env::var_os("PYTHONPATH") {
                paths.extend(std::env::split_paths(&existing));
            }
            let joined = std::env::join_paths(paths).map_err(|e| e.to_string())?;
            cmd.env("PYTHONPATH", joined);
        }
        for (k, v) in &cfg.env {
            cmd.env(k, v);
        }
        cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = cmd.spawn().map_err(|e| format!("cannot start {program}: {e}"))?;
        let stdin = child.stdin.take().ok_or("no stdin")?;
        let stdout = child.stdout.take().ok_or("no stdout")?;
        let stderr = child.stderr.take().ok_or("no stderr")?;

        let (tx, rx_lines) = channel::<String>();
        std::thread::spawn(move || {
            let mut w = std::io::BufWriter::new(stdin);
            for line in rx_lines {
                if w.write_all(line.as_bytes()).and_then(|_| w.write_all(b"\n")).and_then(|_| w.flush()).is_err() {
                    break;
                }
            }
            // Dropping the writer closes stdin, which tells the service to finish and exit.
        });

        let (ev_tx, ev_rx) = channel::<Event>();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                match line {
                    Ok(l) if l.trim().is_empty() => {}
                    Ok(l) => {
                        if ev_tx.send(Event::Line(l)).is_err() {
                            return;
                        }
                    }
                    Err(_) => break,
                }
            }
            let _ = ev_tx.send(Event::Eof);
        });

        let tail = Arc::new(Mutex::new(VecDeque::new()));
        let tail2 = tail.clone();
        std::thread::spawn(move || {
            for line in BufReader::new(stderr).lines().map_while(|l| l.ok()) {
                let mut t = tail2.lock().expect("stderr tail poisoned");
                if t.len() >= 12 {
                    t.pop_front();
                }
                t.push_back(line);
            }
        });

        Ok(Proc { child, to_service: Some(tx), from_service: ev_rx, stderr_tail: tail })
    }

    fn stderr_summary(&self) -> String {
        // Give the drain thread a moment to read what a dying process wrote.
        std::thread::sleep(Duration::from_millis(50));
        let t = self.stderr_tail.lock().expect("stderr tail poisoned");
        t.iter().rev().take(4).rev().cloned().collect::<Vec<_>>().join(" | ")
    }

    /// Close stdin and wait briefly for a clean exit; kill if it lingers.
    fn shutdown(mut self) {
        self.to_service.take();
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            match self.child.try_wait() {
                Ok(Some(_)) => return,
                Ok(None) => std::thread::sleep(Duration::from_millis(20)),
                Err(_) => break,
            }
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }

    fn kill(mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

struct State {
    proc: Option<Proc>,
    restarts: u32,
    dead: Option<String>,
}

/// Client of the Python decision service. `Send + Sync`: batches from several
/// threads are served one after another (the service itself runs the calls of
/// a batch concurrently).
pub struct ServiceClient {
    cfg: ServiceConfig,
    state: Mutex<State>,
    next_id: AtomicU64,
}

impl ServiceClient {
    /// A client; the process starts on the first batch.
    pub fn new(cfg: ServiceConfig) -> Self {
        ServiceClient { cfg, state: Mutex::new(State { proc: None, restarts: 0, dead: None }), next_id: AtomicU64::new(1) }
    }

    /// The configuration.
    pub fn config(&self) -> &ServiceConfig {
        &self.cfg
    }

    /// `true` once the service has failed for good (restarts used up).
    pub fn is_dead(&self) -> bool {
        self.state.lock().expect("service state poisoned").dead.is_some()
    }

    /// Stop the process now (it is also stopped when the client is dropped).
    pub fn shutdown(&self) {
        let mut st = self.state.lock().expect("service state poisoned");
        if let Some(p) = st.proc.take() {
            p.shutdown();
        }
    }

    fn fail_all(n: usize, why: &str) -> Vec<Result<WireResponse, ServiceError>> {
        (0..n).map(|_| Err(ServiceError::Unavailable(why.to_string()))).collect()
    }

    fn note_failure(&self, st: &mut State, why: &str) {
        st.restarts += 1;
        if st.restarts > self.cfg.max_restarts {
            st.dead = Some(why.to_string());
        }
    }
}

impl Drop for ServiceClient {
    fn drop(&mut self) {
        if let Ok(mut st) = self.state.lock()
            && let Some(p) = st.proc.take()
        {
            p.shutdown();
        }
    }
}

impl Backend for ServiceClient {
    fn call_many(&self, batch: &[BackendItem<'_>]) -> Vec<Result<WireResponse, ServiceError>> {
        let n = batch.len();
        if n == 0 {
            return Vec::new();
        }
        let mut st = self.state.lock().expect("service state poisoned");
        if let Some(why) = &st.dead {
            return Self::fail_all(n, why);
        }
        if st.proc.is_none() {
            match Proc::spawn(&self.cfg) {
                Ok(p) => st.proc = Some(p),
                Err(e) => {
                    self.note_failure(&mut st, &e);
                    return Self::fail_all(n, &e);
                }
            }
        }

        let base = self.next_id.fetch_add(n as u64, Ordering::Relaxed);
        let mut lines = Vec::with_capacity(n);
        for (i, it) in batch.iter().enumerate() {
            let w = WireRequest { id: base + i as u64, point: it.point, request: it.request, fallback: serde_json::to_value(it.fallback).ok() };
            match serde_json::to_string(&w) {
                Ok(l) => lines.push(l),
                Err(e) => return Self::fail_all(n, &format!("cannot serialise request: {e}")),
            }
        }

        let proc = st.proc.as_ref().expect("process present");
        let mut broken = None;
        if let Some(tx) = &proc.to_service {
            for l in lines {
                if tx.send(l).is_err() {
                    broken = Some("service stopped accepting requests".to_string());
                    break;
                }
            }
        }

        let mut results: Vec<Option<WireResponse>> = vec![None; n];
        let mut pending: HashMap<u64, usize> = (0..n).map(|i| (base + i as u64, i)).collect();
        let mut remaining = n;
        while broken.is_none() && remaining > 0 {
            match proc.from_service.recv_timeout(self.cfg.timeout) {
                Ok(Event::Line(l)) => {
                    // Anything that is not a response to this batch (a stray log line) is skipped.
                    if let Ok(r) = serde_json::from_str::<WireResponse>(&l)
                        && let Some(i) = pending.remove(&r.id)
                    {
                        results[i] = Some(r);
                        remaining -= 1;
                    }
                }
                Ok(Event::Eof) => broken = Some(format!("service exited ({})", proc.stderr_summary())),
                Err(RecvTimeoutError::Timeout) => {
                    broken = Some(format!("no answer within {:?} ({})", self.cfg.timeout, proc.stderr_summary()))
                }
                Err(RecvTimeoutError::Disconnected) => broken = Some("service reader stopped".to_string()),
            }
        }

        if let Some(why) = broken {
            if let Some(p) = st.proc.take() {
                p.kill();
            }
            self.note_failure(&mut st, &why);
            return results
                .into_iter()
                .map(|r| r.ok_or_else(|| ServiceError::Unavailable(why.clone())))
                .collect();
        }
        results.into_iter().map(|r| Ok(r.expect("every id answered"))).collect()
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

    #[test]
    fn missing_program_is_unavailable_and_eventually_dead() {
        let client = ServiceClient::new(ServiceConfig::default().command(["/nonexistent/hs-llm-python"]));
        let at = DecisionPoint {
            run_id: 1,
            actor: hs_core::decide::ActorRef { kind: hs_core::scenario::ActorKind::Consumer, id: 1 },
            period: hs_core::units::Month(0),
        };
        let req = DecisionRequest::Custom { prompt: "p".into(), facts: serde_json::json!({}), options: vec!["a".into()] };
        let fb = DecisionResponse::new(hs_core::decide::Action::Choice { index: 0 });
        let item = BackendItem { point: &at, request: &req, fallback: &fb };
        for _ in 0..4 {
            let r = client.call_many(&[item]);
            assert!(matches!(r[0], Err(ServiceError::Unavailable(_))));
        }
        assert!(client.is_dead());
    }
}
