//! The browser build: its limits, the precomputed results it opens with, and the entry point.
//!
//! The page (`index.html`, built by Trunk) holds a canvas called `healthsim-canvas`; [`start`] runs the app on it.
//! There are no threads and no files in the browser: runs advance in slices from the UI loop
//! ([`crate::runner::Stepper`]), and parameters, scenarios and results come from inside the binary.

use hs_core::scenario::{ActorKind, DeciderKind, Scenario};

/// `true` when compiled for the browser.
pub const IS_WEB: bool = cfg!(target_arch = "wasm32");

/// People in a new scenario in the browser.
pub const DEFAULT_PEOPLE: u32 = 5_000;
/// Most people a browser run may simulate.
pub const MAX_PEOPLE: u32 = 10_000;
/// Monte-Carlo runs in a new scenario in the browser.
pub const DEFAULT_RUNS: u32 = 1;
/// Most Monte-Carlo runs a browser job may ask for.
pub const MAX_RUNS: u32 = 5;

/// Something the background loader fetched, waiting for the UI loop to take it.
pub enum Fetched {
    /// The text of one precomputed result set's file.
    Set(String),
    /// A fetch failed or the index was unreadable.
    Failed(String),
}

/// Shared between the loader task and the app (single-threaded, so `Rc`).
pub type Inbox = std::rc::Rc<std::cell::RefCell<Vec<Fetched>>>;

/// The precomputed policy search (`healthsim-cli search --out crates/hs-app/assets/bundled_search.json`), if one was added.
#[cfg(feature = "web")]
pub const BUNDLED_SEARCH: &str = include_str!("../assets/bundled_search.json");

/// The bundled search results, when the web build has them.
pub fn bundled_search() -> Option<&'static str> {
    #[cfg(feature = "web")]
    {
        Some(BUNDLED_SEARCH).filter(|t| !t.trim().is_empty())
    }
    #[cfg(not(feature = "web"))]
    {
        None
    }
}

/// Largest population the editor offers: the browser cap there, effectively none on the desktop.
pub fn people_limit() -> u32 {
    if IS_WEB { MAX_PEOPLE } else { 10_000_000 }
}

/// Largest run count the editor offers.
pub fn runs_limit() -> u32 {
    if IS_WEB { MAX_RUNS } else { 10_000 }
}

/// Make a freshly created or loaded scenario small enough to run in the browser (no change on the desktop).
pub fn start_small(s: &mut Scenario) {
    if IS_WEB {
        s.population_size = DEFAULT_PEOPLE;
        s.runs = DEFAULT_RUNS;
    }
}

/// Why `s` cannot run here, if it cannot.
pub fn check_limits(web: bool, s: &Scenario) -> Result<(), String> {
    if !web {
        return Ok(());
    }
    if s.population_size > MAX_PEOPLE {
        return Err(format!("the web version simulates at most {MAX_PEOPLE} people; this scenario has {}. The desktop app has no cap.", s.population_size));
    }
    if s.runs > MAX_RUNS {
        return Err(format!("the web version runs at most {MAX_RUNS} Monte-Carlo runs; this scenario asks for {}.", s.runs));
    }
    if ActorKind::ALL.iter().any(|k| matches!(s.deciders.get(*k), DeciderKind::Llm { .. })) {
        return Err("LLM deciders are desktop only.".into());
    }
    Ok(())
}

/// Fetch the precomputed results next to the page (`results/index.json`, then each scenario's file, reference first),
/// pushing each into `inbox` and waking the UI. They are separate files so the page opens at once and each stays
/// small; see `docs/WEB.md`.
#[cfg(target_arch = "wasm32")]
pub fn spawn_results_load(inbox: Inbox, ctx: eframe::egui::Context) {
    wasm_bindgen_futures::spawn_local(async move {
        let push = |item: Fetched| {
            inbox.borrow_mut().push(item);
            ctx.request_repaint();
        };
        let index = match fetch_text("results/index.json").await {
            Ok(text) => hs_sim::bundle::BundleIndex::from_json(&text).map_err(|e| e.to_string()),
            Err(e) => Err(e),
        };
        match index {
            Err(e) => push(Fetched::Failed(e)),
            Ok(index) => {
                for entry in index.sets {
                    match fetch_text(&format!("results/{}", entry.file)).await {
                        Ok(text) => push(Fetched::Set(text)),
                        Err(e) => push(Fetched::Failed(e)),
                    }
                }
            }
        }
    });
}

#[cfg(target_arch = "wasm32")]
async fn fetch_text(url: &str) -> Result<String, String> {
    use wasm_bindgen::JsCast;
    let err = |e: wasm_bindgen::JsValue| format!("{url}: {e:?}");
    let window = web_sys::window().ok_or("no browser window")?;
    let response = wasm_bindgen_futures::JsFuture::from(window.fetch_with_str(url)).await.map_err(err)?;
    let response: web_sys::Response = response.dyn_into().map_err(|_| format!("{url}: not a response"))?;
    if !response.ok() {
        return Err(format!("{url}: HTTP {}", response.status()));
    }
    let text = wasm_bindgen_futures::JsFuture::from(response.text().map_err(err)?).await.map_err(err)?;
    text.as_string().ok_or_else(|| format!("{url}: not text"))
}

/// Start the app on the page's canvas.
#[cfg(target_arch = "wasm32")]
mod entry {
    use wasm_bindgen::JsCast;
    use wasm_bindgen::prelude::*;

    #[wasm_bindgen(start)]
    pub async fn start() -> Result<(), JsValue> {
        console_error_panic_hook::set_once();
        let document = web_sys::window().and_then(|w| w.document()).ok_or_else(|| JsValue::from_str("The browser document is unavailable"))?;
        let canvas = document
            .get_element_by_id("healthsim-canvas")
            .and_then(|e| e.dyn_into::<web_sys::HtmlCanvasElement>().ok())
            .ok_or_else(|| JsValue::from_str("The healthsim canvas is unavailable"))?;
        let result = eframe::WebRunner::new()
            .start(
                canvas,
                eframe::WebOptions::default(),
                Box::new(|cc| {
                    let runner = crate::app::web_runner();
                    Ok(Box::new(crate::app::App::new(cc, runner)))
                }),
            )
            .await;
        if let Some(loading) = document.get_element_by_id("loading") {
            match &result {
                Ok(()) => loading.remove(),
                Err(_) => loading.set_text_content(Some("healthsim could not start. Enable WebGL and hardware acceleration, or use the desktop app.")),
            }
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn web_limits_cap_people_runs_and_llm() {
        let mut s = Scenario { population_size: 5_000, runs: 1, ..Scenario::default() };
        assert!(check_limits(true, &s).is_ok());
        s.population_size = 10_001;
        assert!(check_limits(true, &s).unwrap_err().contains("10000"));
        assert!(check_limits(false, &s).is_ok(), "the desktop has no cap");
        s.population_size = 10_000;
        s.runs = MAX_RUNS + 1;
        assert!(check_limits(true, &s).is_err());
        s.runs = 1;
        s.deciders.consumer = hs_core::scenario::DeciderKind::Llm { sample: None, model: "m".into() };
        assert!(check_limits(true, &s).unwrap_err().contains("desktop only"));
    }
}
