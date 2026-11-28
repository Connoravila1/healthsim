//! Schema consistency with the Python service: Rust writes (or checks) one
//! JSON fixture per example request; the Python tests load them into the
//! pydantic models. Python writes golden actions that Rust must be able to read.
//!
//! Regenerate request fixtures with `HS_LLM_WRITE_FIXTURES=1 cargo test -p hs-llm --test fixtures`.

use hs_core::decide::{DecisionRequest, DecisionResponse};
use hs_llm::examples::example_requests;
use hs_llm::{WireResponse, request_name, validate_action};
use std::path::PathBuf;

fn fixtures_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../py/llm_agent/tests/fixtures")
}

#[test]
fn request_fixtures_are_current() {
    let dir = fixtures_dir().join("requests");
    std::fs::create_dir_all(&dir).unwrap();
    let write = std::env::var_os("HS_LLM_WRITE_FIXTURES").is_some();
    let mut names = std::collections::BTreeSet::new();
    let mut kinds = std::collections::BTreeSet::new();
    for (name, req) in example_requests() {
        let path = dir.join(format!("{name}.json"));
        let text = serde_json::to_string_pretty(&req).unwrap() + "\n";
        if write || !path.exists() {
            std::fs::write(&path, &text).unwrap();
        } else {
            let on_disk = std::fs::read_to_string(&path).unwrap();
            assert_eq!(on_disk, text, "{name}.json is stale; rerun with HS_LLM_WRITE_FIXTURES=1");
        }
        let back: DecisionRequest = serde_json::from_str(&text).unwrap();
        assert_eq!(back, req);
        names.insert(name);
        kinds.insert(request_name(&req));
    }
    assert_eq!(kinds.len(), 10, "every request variant has an example: {kinds:?}");
    // No orphan fixtures.
    for e in std::fs::read_dir(&dir).unwrap() {
        let f = e.unwrap().file_name().into_string().unwrap();
        assert!(names.contains(f.trim_end_matches(".json")), "orphan fixture {f}");
    }
}

#[test]
fn golden_actions_from_python_are_legal_answers() {
    let dir = fixtures_dir().join("actions");
    if !dir.exists() {
        eprintln!("no golden actions yet ({}); run the Python tests first", dir.display());
        return;
    }
    let reqs: std::collections::HashMap<_, _> = example_requests().into_iter().collect();
    let mut n = 0;
    for e in std::fs::read_dir(&dir).unwrap() {
        let path = e.unwrap().path();
        let name = path.file_stem().unwrap().to_str().unwrap().to_string();
        // Read through the wire path, which also rebuilds `Action::Found` (see `WireResponse::decision`).
        let wire = WireResponse { response: Some(serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap()), ..Default::default() };
        let resp: DecisionResponse = wire.decision().unwrap_or_else(|e| panic!("{name}: {e}")).expect("a response");
        let req = reqs.get(name.as_str()).unwrap_or_else(|| panic!("no request example named {name}"));
        validate_action(req, &resp.action).unwrap_or_else(|e| panic!("{name}: {e}"));
        n += 1;
    }
    assert!(n > 0);
}
