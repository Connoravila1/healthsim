#![cfg(feature = "llm")]
//! The real Python service in `--dry-run` mode (no API calls). Skipped, with a
//! note, when no Python with the service's dependencies is available; point
//! `HS_LLM_PYTHON` at one (for example a venv with `pip install pydantic`).

use hs_core::decide::{Action, ActorRef, DecisionPoint, Decider};
use hs_core::rng::{StreamKind, stream};
use hs_core::scenario::ActorKind;
use hs_core::units::Month;
use hs_llm::examples::example_requests;
use hs_llm::{LlmDecider, NeutralDecider, ServiceConfig, validate_action};
use std::sync::Arc;

fn python_ready() -> bool {
    let cfg = ServiceConfig::default();
    std::process::Command::new(&cfg.command[0])
        .args(["-c", "import pydantic"])
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

fn at(i: u64) -> DecisionPoint {
    DecisionPoint { run_id: 1, actor: ActorRef { kind: ActorKind::Consumer, id: i }, period: Month(0) }
}

#[test]
fn dry_run_service_returns_flagged_fallbacks_for_every_request_kind() {
    if !python_ready() {
        eprintln!("skipping: no python with pydantic (set HS_LLM_PYTHON)");
        return;
    }
    let d = LlmDecider::with_service(ServiceConfig::for_model(Some("claude-sonnet-5-5")).dry_run(), Arc::new(NeutralDecider));
    let batch: Vec<_> = example_requests().into_iter().enumerate().map(|(i, (_, r))| (at(i as u64), r)).collect();
    let out = d.decide_many(&batch);
    assert_eq!(out.len(), batch.len());
    for ((_, req), resp) in batch.iter().zip(&out) {
        validate_action(req, &resp.action).unwrap();
        assert!(resp.reason.as_deref().unwrap().contains("dry_run"), "{:?}", resp.reason);
    }
    let s = d.stats();
    assert_eq!(s.fallbacks.dry_run as usize, batch.len());
    assert_eq!(s.model_decisions, 0);
    // A second batch reuses the same process.
    let mut rng = stream(1, StreamKind::Decision, 1, 0, 0);
    let again = d.decide(&at(99), &batch[0].1, &mut rng);
    assert!(matches!(again.action, Action::Coverage { .. }));
    assert_eq!(d.stats().fallbacks.dry_run as usize, batch.len() + 1);
}

#[test]
fn missing_service_falls_back_and_counts() {
    let cfg = ServiceConfig::default().command(["/nonexistent/hs-llm-python"]);
    let d = LlmDecider::with_service(cfg, Arc::new(NeutralDecider));
    let batch: Vec<_> = example_requests().into_iter().take(3).map(|(_, r)| (at(1), r)).collect();
    let out = d.decide_many(&batch);
    assert_eq!(out.len(), 3);
    assert_eq!(d.stats().fallbacks.service_unavailable, 3);
}

#[test]
fn a_crashing_service_does_not_hang() {
    let cfg = ServiceConfig::default().command(["sh", "-c", "exit 3"]).timeout(std::time::Duration::from_secs(20));
    let d = LlmDecider::with_service(cfg, Arc::new(NeutralDecider));
    let batch: Vec<_> = example_requests().into_iter().take(2).map(|(_, r)| (at(1), r)).collect();
    d.decide_many(&batch);
    assert_eq!(d.stats().fallbacks.service_unavailable, 2);
}
