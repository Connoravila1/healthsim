//! The application shell: state, header, navigation, status bar, dialogs,
//! shortcuts and persistence. Pages live in `views/`.

use crate::analysis::{human_name, CalibrationStatus, ResultSet};
#[cfg(not(target_arch = "wasm32"))]
use crate::demo::DemoRunner;
use crate::io::{self, Res};
use crate::runner::{JobState, RunManager, Runner};
use crate::scenario_edit::{policy_presets, ScenarioDraft};
use crate::style::{self, pal};
use crate::web;
use crate::views::{assumptions::AssumptionsState, compare::CompareState, explore::ExploreState, left_behind::LeftBehindState, lives::LivesState, market::MarketState, money::MoneyState, scenario::EditorState};
use eframe::egui::{self, RichText};
use hs_core::params::ParamSet;
use hs_core::policy::Policy;
use hs_core::scenario::Scenario;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::PathBuf;

/// How many of the calibration targets the 2019 check currently meets, and how many there are
/// (`healthsim-cli calibrate`). Update these two numbers when the check is re-run.
pub const CALIBRATION_PASSED: u32 = 30;
/// Number of calibration targets in the 2019 check.
pub const CALIBRATION_TARGETS: u32 = 84;
const _: () = assert!(CALIBRATION_PASSED <= CALIBRATION_TARGETS);

/// The one quiet line about how far to trust the numbers, shown in the header.
pub fn uncalibrated_note() -> String {
    format!(
        "Not yet calibrated: the 2019 check passes {CALIBRATION_PASSED} of {CALIBRATION_TARGETS} targets. Read results as illustrations of mechanisms, not forecasts."
    )
}

/// The pages of the app.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Page {
    /// Build and edit a scenario.
    #[default]
    Scenario,
    /// Queue runs and manage saved results.
    Runs,
    /// Compare result sets.
    Compare,
    /// Policy search results.
    Explore,
    /// Who ends up without coverage or care.
    LeftBehind,
    /// Individual life histories side by side.
    Lives,
    /// Emergent products, firms and prices.
    Market,
    /// Who pays, admin, government, employers.
    Money,
    /// Parameters and sensitivity.
    Assumptions,
}

impl Page {
    /// All pages in navigation order.
    pub const ALL: [Page; 9] = [Page::Scenario, Page::Runs, Page::Compare, Page::Explore, Page::LeftBehind, Page::Lives, Page::Market, Page::Money, Page::Assumptions];

    /// Navigation label.
    pub fn label(self) -> &'static str {
        match self {
            Page::Scenario => "Scenario",
            Page::Runs => "Runs",
            Page::Compare => "Compare",
            Page::Explore => "Explore",
            Page::LeftBehind => "Left behind",
            Page::Lives => "Lives",
            Page::Market => "Market",
            Page::Money => "Money",
            Page::Assumptions => "Assumptions",
        }
    }

    /// `true` for pages that show results (and so carry the data-honesty banner).
    pub fn shows_results(self) -> bool {
        matches!(self, Page::Compare | Page::LeftBehind | Page::Lives | Page::Market | Page::Money)
    }
}

/// State that survives restarts.
#[derive(Serialize, Deserialize, Default)]
struct Persisted {
    dark: Option<bool>,
    page: Page,
    draft_toml: Option<String>,
    loaded: Vec<PathBuf>,
    selected: Vec<PathBuf>,
}

/// The "open results" window.
pub struct OpenDialog {
    /// Path typed by the user.
    pub path: String,
    /// Saved runs found under `runs/`.
    pub saved: Vec<io::SavedRun>,
}

/// The "save scenario" window.
pub struct SaveDialog {
    /// Target path.
    pub path: String,
}

/// The whole application.
pub struct App {
    /// Workspace root (holds `scenarios/`, `params/`, `runs/`).
    pub root: PathBuf,
    /// Dark theme.
    pub dark: bool,
    /// Current page.
    pub page: Page,
    /// Parameter registry.
    pub params: ParamSet,
    /// Why the registry could not be loaded.
    pub params_error: Option<String>,
    /// Scenario files found.
    pub scenario_files: Vec<PathBuf>,
    /// The scenario being edited.
    pub draft: ScenarioDraft,
    /// File the draft came from or was saved to.
    pub draft_path: Option<PathBuf>,
    /// Run queue.
    pub manager: RunManager,
    /// Loaded result sets.
    pub sets: Vec<ResultSet>,
    /// Ids of the sets selected for comparison (the first in `sets` order is the reference).
    pub selected: BTreeSet<u64>,
    next_set_id: u64,
    next_color: usize,
    /// Status line: `(is_error, text)`.
    pub status: (bool, String),
    /// Open-results window.
    pub open_dialog: Option<OpenDialog>,
    /// Save-scenario window.
    pub save_dialog: Option<SaveDialog>,
    /// Help window.
    pub help: bool,
    /// Scenario editor view state.
    pub ed: EditorState,
    /// Compare view state.
    pub cmp: CompareState,
    /// Explore view state.
    pub explore: ExploreState,
    /// Left-behind view state.
    pub lb: LeftBehindState,
    /// Lives view state.
    pub lives: LivesState,
    /// Market view state.
    pub market: MarketState,
    /// Money view state.
    pub money: MoneyState,
    /// Assumptions view state.
    pub assump: AssumptionsState,
    /// Selected saved run in the run manager.
    pub saved_checked: BTreeSet<PathBuf>,
    /// Saved result directories found under `runs/`.
    pub saved: Vec<io::SavedRun>,
    /// Time (egui seconds) of the last scan of `runs/`.
    pub saved_at: f64,
    /// Phone layout: the navigation panel is open instead of the page.
    pub nav_open: bool,
    /// Phone layout: the metric inspector is expanded.
    pub inspector_open: bool,
    screenshot: Option<ScreenshotJob>,
    inbox: web::Inbox,
}

struct ScreenshotJob {
    path: PathBuf,
    frames: u32,
    requested: bool,
}

impl App {
    /// Build the app around `runner`, restoring saved state from `storage`.
    pub fn new(cc: &eframe::CreationContext<'_>, runner: Box<dyn Runner>) -> App {
        let saved: Persisted = cc.storage.and_then(|s| eframe::get_value(s, eframe::APP_KEY)).unwrap_or_default();
        let dark = if std::env::var("HEALTHSIM_LIGHT").is_ok() { false } else if std::env::var("HEALTHSIM_DARK").is_ok() { true } else { saved.dark.unwrap_or(true) };
        style::configure(&cc.egui_ctx, dark);
        let root = io::workspace_root();
        let (params, params_error) = match io::load_params(&root) {
            Ok(p) => (p, None),
            Err(e) => (ParamSet::new(), Some(e)),
        };
        let mut draft = saved
            .draft_toml
            .as_deref()
            .and_then(|t| Scenario::from_toml_str(t).ok())
            .map(|s| ScenarioDraft::from_scenario(&s))
            .unwrap_or_else(|| {
                let mut d = ScenarioDraft::with_policy("untitled", "A scenario built in the app.", Policy::default());
                web::start_small(&mut d.scenario);
                d
            });
        if web::IS_WEB {
            draft.scenario.population_size = draft.scenario.population_size.min(web::MAX_PEOPLE);
            draft.scenario.runs = draft.scenario.runs.min(web::MAX_RUNS);
        }
        let mut app = App {
            scenario_files: io::list_scenarios(&root),
            manager: RunManager::new(runner, root.clone()),
            root,
            dark,
            page: saved.page,
            params,
            params_error,
            draft,
            draft_path: None,
            sets: Vec::new(),
            selected: BTreeSet::new(),
            next_set_id: 1,
            next_color: 0,
            status: (false, "Ready.".into()),
            open_dialog: None,
            save_dialog: None,
            help: false,
            ed: EditorState::default(),
            cmp: CompareState::default(),
            explore: ExploreState::default(),
            lb: LeftBehindState::default(),
            lives: LivesState::default(),
            market: MarketState::default(),
            money: MoneyState::default(),
            assump: AssumptionsState::default(),
            saved_checked: BTreeSet::new(),
            saved: Vec::new(),
            saved_at: f64::MIN,
            nav_open: false,
            inspector_open: false,
            screenshot: None,
            inbox: web::Inbox::default(),
        };
        #[cfg(target_arch = "wasm32")]
        web::spawn_results_load(app.inbox.clone(), cc.egui_ctx.clone());
        let restore = std::env::var("HEALTHSIM_SCREENSHOT").is_err() && !web::IS_WEB;
        for dir in saved.loaded.iter().filter(|_| restore) {
            if dir.exists() {
                let _ = app.load_dir(dir.clone(), saved.selected.contains(dir));
            }
        }
        if let Ok(path) = std::env::var("HEALTHSIM_SCREENSHOT") {
            if let Some(p) = std::env::var("HEALTHSIM_PAGE").ok().and_then(|n| Page::ALL.into_iter().find(|p| p.label().eq_ignore_ascii_case(&n))) {
                app.page = p;
            }
            if std::env::var("HEALTHSIM_DEMO").is_ok() {
                app.queue_demo_comparison();
            }
            app.screenshot = Some(ScreenshotJob { path: path.into(), frames: 0, requested: false });
        }
        app
    }

    /// `true` while the app is taking a screenshot (set by environment variables).
    pub fn screenshot_mode(&self) -> bool {
        self.screenshot.is_some()
    }

    /// Add one precomputed result set (a file of `healthsim-cli bundle`). The reference scenario, single payer and
    /// the free market start ticked, so the comparison pages have something to show.
    pub fn add_bundled_set(&mut self, text: &str) -> Res<String> {
        let set = hs_sim::bundle::BundledSet::from_json(text).map_err(|e| e.to_string())?;
        let l = io::loaded_from_set(set)?;
        let shown = matches!(l.scenario.as_ref().map(|s| s.name.as_str()), Some("baseline_us" | "single_payer" | "free_market"));
        let id = self.next_set_id;
        let mut set = ResultSet::from_loaded(id, l)?;
        self.next_set_id += 1;
        set.color = self.next_color;
        self.next_color += 1;
        let name = set.name.clone();
        self.sets.push(set);
        if shown {
            self.selected.insert(id);
        }
        self.disambiguate();
        Ok(name)
    }

    /// Take in what the background loader has fetched so far (called every frame).
    fn poll_inbox(&mut self) {
        let items: Vec<web::Fetched> = std::mem::take(&mut *self.inbox.borrow_mut());
        for item in items {
            match item {
                web::Fetched::Set(text) => match self.add_bundled_set(&text) {
                    Ok(name) => self.status = (false, format!("Loaded the precomputed results for {name}.")),
                    Err(e) => self.status = (true, format!("A precomputed result could not be read: {e}")),
                },
                web::Fetched::Failed(e) => self.status = (true, format!("The precomputed results could not be loaded: {e}")),
            }
        }
    }

    /// Load a result directory as a new set; `select` adds it to the comparison.
    pub fn load_dir(&mut self, dir: PathBuf, select: bool) -> Res<u64> {
        if let Some(s) = self.sets.iter().find(|s| s.dir.as_ref() == Some(&dir)) {
            if select {
                self.selected.insert(s.id);
            }
            return Ok(s.id);
        }
        let loaded = io::load_results(&dir)?;
        let id = self.next_set_id;
        let mut set = ResultSet::from_loaded(id, loaded)?;
        self.next_set_id += 1;
        set.color = self.next_color;
        self.next_color += 1;
        self.sets.push(set);
        self.disambiguate();
        if select {
            self.selected.insert(id);
        }
        Ok(id)
    }

    /// Give result sets with the same name distinct names (the run timestamp), so no row repeats.
    fn disambiguate(&mut self) {
        let base: Vec<String> = self.sets.iter().map(|s| human_name(&s.agg.scenario_name)).collect();
        for i in 0..self.sets.len() {
            let dup = base.iter().enumerate().any(|(j, n)| j != i && *n == base[i]);
            self.sets[i].name = if dup { format!("{} ({})", base[i], self.sets[i].meta.created) } else { base[i].clone() };
        }
    }

    fn add_finished(&mut self, f: crate::runner::Finished) {
        let id = self.next_set_id;
        let mut meta = f.meta;
        if meta.demo && meta.start_year.is_none() {
            // The demo runner pretends measurement starts in January 2026, so dates read like real ones.
            meta.start_year = Some(2026);
        }
        match ResultSet::build(id, f.results, meta, Some(f.scenario), Some(f.dir)) {
            Ok(mut set) => {
                self.next_set_id += 1;
                set.color = self.next_color;
                self.next_color += 1;
                self.status = (false, format!("Finished {} ({} runs). Selected for comparison.", set.name, set.runs.len()));
                self.selected.insert(id);
                self.sets.push(set);
                self.disambiguate();
            }
            Err(e) => self.status = (true, e),
        }
    }

    /// Sets selected for comparison, in load order.
    pub fn selected_sets(&self) -> Vec<&ResultSet> {
        self.sets.iter().filter(|s| self.selected.contains(&s.id)).collect()
    }

    /// Validate and queue the scenario being edited.
    pub fn run_draft(&mut self) {
        match self.draft.to_scenario() {
            Ok(s) => {
                if let Err(why) = web::check_limits(web::IS_WEB, &s) {
                    self.page = Page::Scenario;
                    self.status = (true, format!("Cannot run: {why}"));
                    return;
                }
                let name = s.name.clone();
                self.manager.queue(s);
                self.page = Page::Runs;
                self.status = (false, format!("Queued {name} on the {}.", self.manager.runner_name()));
            }
            Err(p) => {
                self.page = Page::Scenario;
                self.status = (true, format!("Cannot run: {}", p.join("; ")));
            }
        }
    }

    /// Queue current US, single payer and a mostly free market with shared seeds.
    pub fn queue_demo_comparison(&mut self) {
        for (name, policy) in [("current_us", Policy::current_us()), ("single_payer", Policy::single_payer()), ("free_market", Policy::free_market())] {
            let d = ScenarioDraft::with_policy(name, "demo comparison", policy);
            let mut s = d.to_scenario().unwrap_or_default();
            s.population_size = 20_000;
            s.runs = 20;
            s.years = 10;
            s.life_history_sample = 30;
            s.name = name.into();
            self.manager.queue(s);
        }
        self.status = (false, "Queued three demo scenarios with shared seeds.".into());
    }

    /// Open the results window.
    pub fn open_results_dialog(&mut self) {
        self.open_dialog = Some(OpenDialog { path: String::new(), saved: io::list_saved(&self.root) });
    }

    fn save_scenario_dialog(&mut self) {
        let path = self.draft_path.clone().unwrap_or_else(|| self.root.join("scenarios").join(format!("{}.toml", io::safe_name(&self.draft.scenario.name))));
        self.save_dialog = Some(SaveDialog { path: path.display().to_string() });
    }

    fn shortcuts(&mut self, ctx: &egui::Context) {
        if !web::IS_WEB && ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::O)) {
            self.open_results_dialog();
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::R)) {
            self.run_draft();
        }
        if !web::IS_WEB && ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::S)) {
            self.save_scenario_dialog();
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::F1)) {
            self.help = !self.help;
        }
        for (n, page) in Page::ALL.iter().enumerate() {
            let key = [egui::Key::Num1, egui::Key::Num2, egui::Key::Num3, egui::Key::Num4, egui::Key::Num5, egui::Key::Num6, egui::Key::Num7, egui::Key::Num8, egui::Key::Num9][n];
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::ALT, key)) {
                self.page = *page;
            }
        }
    }

    /// The one plain note about the data on screen, if any.
    pub fn data_note(&self) -> Option<&'static str> {
        let demo = self.manager.is_demo() || self.sets.iter().any(|s| s.is_demo());
        let uncal = self.selected_sets().iter().any(|s| s.calibration() != CalibrationStatus::Passing);
        if demo {
            Some("Demo runner: synthetic numbers, not simulation output.")
        } else if uncal {
            Some("The baseline is not calibrated: results illustrate mechanisms, not forecasts.")
        } else {
            None
        }
    }

    /// The phone header: a menu toggle, the title and the Run button, then the one-line caveat.
    fn header_narrow(&mut self, ui: &mut egui::Ui) {
        let p = pal();
        ui.horizontal(|ui| {
            if ui.add(egui::Button::new(if self.nav_open { "Close" } else { "Menu" }).min_size(egui::vec2(76.0, 42.0))).clicked() {
                self.nav_open = !self.nav_open;
            }
            ui.label(RichText::new("healthsim").size(22.0));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if style::primary_button(ui, "Run").clicked() {
                    self.run_draft();
                    self.nav_open = false;
                }
            });
        });
        ui.label(RichText::new(uncalibrated_note()).size(12.5).color(p.muted));
        ui.add_space(4.0);
    }

    fn header(&mut self, ui: &mut egui::Ui) {
        if style::narrow() {
            return self.header_narrow(ui);
        }
        let p = pal();
        egui::MenuBar::new().ui(ui, |ui| {
            if !web::IS_WEB {
                ui.menu_button("File", |ui| {
                    if ui.button("Open results\u{2026}    Ctrl+O").clicked() {
                        self.open_results_dialog();
                        ui.close();
                    }
                    if ui.button("Save scenario\u{2026}    Ctrl+S").clicked() {
                        self.save_scenario_dialog();
                        ui.close();
                    }
                    if ui.button("Reload scenario list").clicked() {
                        self.scenario_files = io::list_scenarios(&self.root);
                        ui.close();
                    }
                    if ui.button("Quit").clicked() {
                        ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                });
            }
            ui.menu_button("Run", |ui| {
                if ui.button("Run scenario    Ctrl+R").clicked() {
                    self.run_draft();
                    ui.close();
                }
                if !web::IS_WEB && ui.button("Queue demo comparison").clicked() {
                    self.queue_demo_comparison();
                    self.page = Page::Runs;
                    ui.close();
                }
                if ui.add_enabled(self.manager.busy(), egui::Button::new("Cancel all")).clicked() {
                    let ids: Vec<u64> = self.manager.jobs.iter().filter(|j| !j.state.is_final()).map(|j| j.id).collect();
                    for id in ids {
                        self.manager.cancel(id);
                    }
                    ui.close();
                }
            });
            ui.menu_button("View", |ui| {
                for (n, page) in Page::ALL.iter().enumerate() {
                    if ui.button(format!("{}    Alt+{}", page.label(), n + 1)).clicked() {
                        self.page = *page;
                        ui.close();
                    }
                }
                ui.separator();
                if ui.button(if self.dark { "Light theme" } else { "Dark theme" }).clicked() {
                    self.dark = !self.dark;
                    style::configure(ui.ctx(), self.dark);
                    ui.close();
                }
            });
            ui.menu_button("Help", |ui| {
                if ui.button("Using healthsim    F1").clicked() {
                    self.help = true;
                    ui.close();
                }
            });
            ui.label(RichText::new("F1").color(p.faint));
        });
        ui.add_space(2.0);
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(RichText::new("healthsim").size(30.0));
                ui.label(RichText::new("Health system simulation").size(12.5).color(p.muted));
            });
            ui.add_space(8.0);
            ui.separator();
            ui.add_space(8.0);
            if !web::IS_WEB && style::button(ui, "Open results\u{2026}").clicked() {
                self.open_results_dialog();
            }
            if !web::IS_WEB && style::button(ui, "Save scenario\u{2026}").clicked() {
                self.save_scenario_dialog();
            }
            if style::primary_button(ui, "\u{25B6}  Run").on_hover_text("Run the scenario being edited (Ctrl+R)").clicked() {
                self.run_draft();
            }
        });
        ui.label(RichText::new(uncalibrated_note()).size(12.0).color(p.muted));
        ui.add_space(6.0);
    }

    fn navigation(&mut self, ui: &mut egui::Ui) {
        let p = pal();
        ui.add_space(6.0);
        style::section_label(ui, "Scenario");
        ui.label(RichText::new(human_name(&self.draft.scenario.name)).size(16.0));
        let problems = self.draft.problems();
        style::caption(ui, if problems.is_empty() { "ready to run".to_string() } else { format!("{} problem(s) to fix", problems.len()) });
        ui.add_space(10.0);
        for page in Page::ALL {
            let selected = self.page == page;
            let row_h = if style::narrow() { 46.0 } else { 30.0 };
            let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), row_h), egui::Sense::click());
            if selected {
                ui.painter().rect_filled(egui::Rect::from_min_size(rect.left_top() + egui::vec2(0.0, 5.0), egui::vec2(3.0, row_h - 10.0)), 0.0, p.accent);
            } else if resp.hovered() {
                ui.painter().rect_filled(rect, 0.0, p.sunken);
            }
            let col = if selected { p.text } else { p.muted };
            let busy = page == Page::Runs && self.manager.busy();
            ui.painter().text(rect.left_center() + egui::vec2(14.0, 0.0), egui::Align2::LEFT_CENTER, page.label(), egui::FontId::proportional(if style::narrow() { 17.0 } else { 15.0 }), col);
            if busy {
                ui.painter().circle_filled(rect.right_center() - egui::vec2(10.0, 0.0), 4.0, p.accent);
            }
            if resp.clicked() {
                self.page = page;
                self.nav_open = false;
            }
        }
        ui.add_space(12.0);
        ui.separator();
        ui.add_space(6.0);
        style::section_label(ui, "Results");
        if self.sets.is_empty() {
            style::caption(ui, if web::IS_WEB { "Nothing loaded. Run a scenario." } else { "Nothing loaded. Run a scenario or open results (Ctrl+O)." });
        }
        let mut remove = None;
        egui::ScrollArea::vertical().id_salt("nav-sets").max_height(260.0).show(ui, |ui| {
            for s in &self.sets {
                let mut on = self.selected.contains(&s.id);
                let r = ui.checkbox(&mut on, &s.name).on_hover_text(format!(
                    "{} runs, {} measured years{}\nRight-click to close",
                    s.runs.len(),
                    s.n_years(),
                    s.dir.as_ref().map(|d| format!("\n{}", d.display())).unwrap_or_default()
                ));
                if r.changed() {
                    if on {
                        self.selected.insert(s.id);
                    } else {
                        self.selected.remove(&s.id);
                    }
                }
                r.context_menu(|ui| {
                    if ui.button("Close this result").clicked() {
                        remove = Some(s.id);
                        ui.close();
                    }
                });
            }
        });
        if let Some(id) = remove {
            self.sets.retain(|s| s.id != id);
            self.selected.remove(&id);
            self.disambiguate();
        }
        ui.add_space(12.0);
        ui.separator();
        ui.add_space(6.0);
        style::section_label(ui, "Data");
        ui.label(RichText::new(self.data_note().unwrap_or("Results come from the simulation.")).size(12.0).color(p.muted));
        if style::narrow() {
            // The phone header has no menu bar: the theme and the help live here.
            ui.add_space(12.0);
            ui.separator();
            ui.add_space(6.0);
            if ui.add(egui::Button::new(if self.dark { "Light theme" } else { "Dark theme" }).min_size(egui::vec2(ui.available_width(), 44.0))).clicked() {
                self.dark = !self.dark;
                style::configure(ui.ctx(), self.dark);
            }
            if ui.add(egui::Button::new("Using healthsim").min_size(egui::vec2(ui.available_width(), 44.0))).clicked() {
                self.help = true;
                self.nav_open = false;
            }
            ui.add_space(20.0);
        }
    }

    fn status_bar(&mut self, ui: &mut egui::Ui) {
        let p = pal();
        let phone = style::narrow();
        let layout = if phone { egui::Layout::top_down(egui::Align::Min) } else { egui::Layout::left_to_right(egui::Align::Center) };
        ui.with_layout(layout, |ui| {
            if self.manager.busy() {
                let t = ui.ctx().input(|i| i.time);
                let pulse = ((t * 2.4).sin() as f32 + 1.0) * 0.5;
                let (r, _) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), egui::Sense::hover());
                ui.painter().circle_filled(r.center(), 3.0 + pulse * 2.0, p.accent);
            }
            let col = if self.status.0 { p.bad } else { p.muted };
            let mut text = self.status.1.clone();
            if !self.status.0
                && let Some(n) = self.data_note()
            {
                text = if text.is_empty() { n.to_string() } else { format!("{text}  {n}") };
            }
            ui.add(egui::Label::new(RichText::new(text).color(col)).truncate());
            ui.with_layout(if phone { egui::Layout::top_down(egui::Align::Min) } else { egui::Layout::right_to_left(egui::Align::Center) }, |ui| {
                if let Some(j) = self.manager.jobs.iter().find(|j| matches!(j.state, JobState::Running | JobState::Cancelling))
                    && let Some(pr) = &j.progress
                {
                    ui.label(RichText::new(format!("{}: {:.0}%", j.scenario.name, pr.overall() * 100.0)).color(p.muted));
                }
            });
        });
    }

    fn dialogs(&mut self, ctx: &egui::Context) {
        if let Some(mut d) = self.open_dialog.take() {
            let mut keep = true;
            let mut load: Option<PathBuf> = None;
            egui::Window::new("Open results").open(&mut keep).default_width(560.0_f32.min(ctx.content_rect().width() - 24.0)).show(ctx, |ui| {
                style::section_label(ui, "Result directory or run file");
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut d.path).desired_width(style::field_w(380.0)).hint_text("runs/<scenario>/<timestamp>"));
                    if style::button(ui, "Open").clicked() && !d.path.trim().is_empty() {
                        load = Some(PathBuf::from(d.path.trim()));
                    }
                });
                ui.add_space(8.0);
                style::section_label(ui, "Saved under runs/");
                if d.saved.is_empty() {
                    style::caption(ui, "No saved results yet. Run a scenario first.");
                }
                egui::ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
                    for s in &d.saved {
                        ui.horizontal(|ui| {
                            if style::button(ui, "Open").clicked() {
                                load = Some(s.dir.clone());
                            }
                            ui.label(format!("{}  {}  ({} runs)", s.scenario, s.stamp, s.runs));
                        });
                    }
                });
            });
            if let Some(dir) = load {
                match self.load_dir(dir, true) {
                    Ok(_) => {
                        self.status = (false, "Opened results and selected them for comparison.".into());
                        self.page = Page::Compare;
                        keep = false;
                    }
                    Err(e) => self.status = (true, e),
                }
            }
            if keep {
                self.open_dialog = Some(d);
            }
        }
        if let Some(mut d) = self.save_dialog.take() {
            let mut keep = true;
            let mut save = false;
            egui::Window::new("Save scenario as TOML").open(&mut keep).default_width(560.0_f32.min(ctx.content_rect().width() - 24.0)).show(ctx, |ui| {
                ui.add(egui::TextEdit::singleline(&mut d.path).desired_width(style::field_w(500.0)));
                match self.draft.to_toml() {
                    Ok(_) => {
                        if style::button(ui, "Save").clicked() {
                            save = true;
                        }
                    }
                    Err(p) => {
                        for m in p {
                            ui.colored_label(pal().bad, m);
                        }
                    }
                }
            });
            if save {
                match self.draft.to_toml() {
                    Ok(text) => {
                        let path = PathBuf::from(d.path.trim());
                        if let Some(parent) = path.parent() {
                            let _ = std::fs::create_dir_all(parent);
                        }
                        match std::fs::write(&path, text) {
                            Ok(()) => {
                                self.status = (false, format!("Saved {}", path.display()));
                                self.draft_path = Some(path);
                                self.scenario_files = io::list_scenarios(&self.root);
                                keep = false;
                            }
                            Err(e) => self.status = (true, format!("Cannot save: {e}")),
                        }
                    }
                    Err(p) => self.status = (true, p.join("; ")),
                }
            }
            if keep {
                self.save_dialog = Some(d);
            }
        }
        if self.help {
            let mut open = true;
            egui::Window::new("Using healthsim").open(&mut open).default_width(520.0_f32.min(ctx.content_rect().width() - 24.0)).show(ctx, |ui| {
                ui.label("1. Scenario: pick a base scenario, edit policy, timeline, macro conditions, deciders and parameter overrides.");
                ui.label("2. Run (Ctrl+R): queues the scenario on a background thread. Results are saved to runs/<scenario>/<timestamp>/.");
                ui.label("3. Tick result sets in the left panel, then use Compare, Left behind, Lives, Market and Money.");
                ui.label("4. Scenarios run with the same seed see the same illnesses for the same people, so differences are paired.");
                ui.separator();
                ui.label("Plots: drag to pan, scroll to zoom, double-click to reset, click a legend entry to hide it. Shaded bands are recessions or crises; dashed lines are policy changes and shocks.");
                ui.label("Ctrl+O open results, Ctrl+R run, Ctrl+S save scenario, Alt+1..9 pages, F1 help.");
                ui.separator();
                if web::IS_WEB {
                    ui.label(format!("In the browser a run advances a few months per frame on this page, up to {} people. LLM deciders and saving files are desktop only.", web::MAX_PEOPLE));
                } else {
                    ui.label("Until hs-sim is connected the runner produces DEMO DATA: invented numbers that exercise the interface.");
                }
                ui.separator();
                ui.label(uncalibrated_note());
            });
            self.help = open;
        }
    }

    fn screenshot_tick(&mut self, ctx: &egui::Context) {
        let Some(job) = &mut self.screenshot else { return };
        job.frames += 1;
        ctx.request_repaint();
        let ready = job.frames > 30 && !self.manager.busy();
        if ready && !job.requested {
            job.requested = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
        }
        let shot = ctx.input(|i| {
            i.raw.events.iter().find_map(|e| match e {
                egui::Event::Screenshot { image, .. } => Some(image.clone()),
                _ => None,
            })
        });
        if let Some(img) = shot {
            let [w, h] = img.size;
            let res = image::save_buffer(&job.path, img.as_raw(), w as u32, h as u32, image::ExtendedColorType::Rgba8);
            eprintln!("screenshot {}: {:?}", job.path.display(), res);
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }
}

impl App {
    /// The contents of the metric inspector (the right panel on the desktop, a drawer under the page on a phone).
    fn inspector_body(&self, ui: &mut egui::Ui, explore_action: &mut Option<crate::views::explore::ExploreAction>) {
        if self.page == Page::Explore {
            *explore_action = crate::views::explore::inspector(ui, &self.explore);
            return;
        }
        let sel: Vec<&ResultSet> = self.sets.iter().filter(|s| self.selected.contains(&s.id)).collect();
        match self.page {
            Page::Compare => crate::views::compare::inspector(ui, &sel, &self.cmp),
            Page::LeftBehind => crate::views::left_behind::inspector(ui, &sel, &self.lb),
            Page::Lives => crate::views::lives::inspector(ui, &sel, &self.lives),
            _ => {}
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.poll_inbox();
        for f in self.manager.poll() {
            self.add_finished(f);
        }
        if self.manager.busy() {
            if self.manager.is_inline() {
                // Runs advance from `poll`, one slice per frame.
                ctx.request_repaint();
            } else {
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
            }
        }
        self.shortcuts(&ctx);
        self.screenshot_tick(&ctx);
        style::set_width(&ctx, ctx.content_rect().width());
        let phone = style::narrow();
        let p = pal();
        let margin = if phone { egui::Margin::symmetric(10, 4) } else { egui::Margin::symmetric(12, 6) };
        egui::Panel::top("header").frame(egui::Frame::new().fill(p.canvas).inner_margin(margin)).show(ui, |ui| self.header(ui));
        egui::Panel::bottom("status")
            .frame(egui::Frame::new().fill(p.surface).stroke(egui::Stroke::new(1.0, p.border)).inner_margin(margin))
            .show(ui, |ui| self.status_bar(ui));
        let has_inspector = self.page == Page::Explore || (matches!(self.page, Page::Compare | Page::LeftBehind | Page::Lives) && !self.selected.is_empty());
        let mut explore_action = None;
        if phone {
            // The inspector sits under the page: one toggle row, and the panel opens above the status bar.
            if has_inspector && !self.nav_open {
                let max_h = (ctx.content_rect().height() * 0.45).max(160.0);
                egui::Panel::bottom("inspector")
                    .frame(egui::Frame::new().fill(p.canvas).stroke(egui::Stroke::new(1.0, p.border)).inner_margin(egui::Margin::symmetric(12, 4)))
                    .show(ui, |ui| {
                        let label = if self.inspector_open { "Hide the metric inspector" } else { "Show the metric inspector" };
                        if ui.add(egui::Button::new(label).min_size(egui::vec2(ui.available_width(), 42.0))).clicked() {
                            self.inspector_open = !self.inspector_open;
                        }
                        if self.inspector_open {
                            egui::ScrollArea::vertical().id_salt("inspector-scroll").max_height(max_h).show(ui, |ui| {
                                ui.set_min_width(ui.available_width());
                                self.inspector_body(ui, &mut explore_action);
                            });
                        }
                    });
            }
        } else {
            egui::Panel::left("navigation")
                .default_size(230.0)
                .min_size(190.0)
                .max_size(320.0)
                .frame(egui::Frame::new().fill(p.canvas).stroke(egui::Stroke::new(1.0, p.border)).inner_margin(egui::Margin::symmetric(12, 6)))
                .show(ui, |ui| {
                    egui::ScrollArea::vertical().id_salt("nav-scroll").show(ui, |ui| self.navigation(ui));
                });
            if has_inspector {
                egui::Panel::right("inspector")
                    .default_size(300.0)
                    .min_size(240.0)
                    .max_size(420.0)
                    .frame(egui::Frame::new().fill(p.canvas).stroke(egui::Stroke::new(1.0, p.border)).inner_margin(egui::Margin::symmetric(14, 10)))
                    .show(ui, |ui| {
                        egui::ScrollArea::vertical().id_salt("inspector-scroll").show(ui, |ui| self.inspector_body(ui, &mut explore_action));
                    });
            }
        }
        if let Some(a) = explore_action {
            self.explore_action(a);
        }
        let central_margin = if phone { egui::Margin::symmetric(10, 6) } else { egui::Margin::symmetric(18, 8) };
        egui::CentralPanel::default().frame(egui::Frame::new().fill(p.canvas).inner_margin(central_margin)).show(ui, |ui| {
            if phone && self.nav_open {
                egui::ScrollArea::vertical().id_salt("nav-scroll").show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    self.navigation(ui);
                });
                return;
            }
            match self.page {
                Page::Scenario => self.scenario_page(ui),
                Page::Runs => self.runs_page(ui),
                Page::Compare => self.compare_page(ui),
                Page::Explore => self.explore_page(ui),
                Page::LeftBehind => self.left_behind_page(ui),
                Page::Lives => self.lives_page(ui),
                Page::Market => self.market_page(ui),
                Page::Money => self.money_page(ui),
                Page::Assumptions => self.assumptions_page(ui),
            }
        });
        self.dialogs(&ctx);
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        let p = Persisted {
            dark: Some(self.dark),
            page: self.page,
            draft_toml: self.draft.to_toml().ok(),
            loaded: self.sets.iter().filter_map(|s| s.dir.clone()).collect(),
            selected: self.sets.iter().filter(|s| self.selected.contains(&s.id)).filter_map(|s| s.dir.clone()).collect(),
        };
        eframe::set_value(storage, eframe::APP_KEY, &p);
    }
}

/// Run the app with `runner` (the demo runner until hs-sim is connected).
#[cfg(not(target_arch = "wasm32"))]
pub fn run_native_with(runner: Box<dyn Runner>) -> eframe::Result {
    let slot = std::sync::Mutex::new(Some(runner));
    eframe::run_native(
        "healthsim",
        eframe::NativeOptions {
            renderer: eframe::Renderer::Glow,
            viewport: egui::ViewportBuilder::default().with_inner_size([1440.0, 920.0]).with_min_inner_size([980.0, 640.0]).with_title("healthsim"),
            ..Default::default()
        },
        Box::new(move |cc| {
            let runner = slot.lock().ok().and_then(|mut s| s.take()).unwrap_or_else(|| Box::new(DemoRunner::new()));
            Ok(Box::new(App::new(cc, runner)))
        }),
    )
}

/// Run the app with the demo runner.
#[cfg(not(target_arch = "wasm32"))]
pub fn run_native() -> eframe::Result {
    run_native_with(Box::new(DemoRunner::new()))
}

/// The simulation on the parameters compiled into the app, for the browser.
#[cfg(target_arch = "wasm32")]
pub fn web_runner() -> Box<dyn Runner> {
    #[cfg(not(feature = "web"))]
    compile_error!("build hs-app for the browser with `--no-default-features --features web`");
    #[cfg(feature = "web")]
    {
        let params = ParamSet::load_bundled().expect("the compiled-in parameters are valid");
        Box::new(crate::real::SimRunner::with_params(params))
    }
}

/// Built-in policy presets, re-exported for views.
pub fn presets() -> Vec<(&'static str, &'static str, Policy)> {
    policy_presets()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_uncalibrated_line_takes_its_numbers_from_the_constants() {
        let n = uncalibrated_note();
        assert!(n.starts_with(&format!("Not yet calibrated: the 2019 check passes {CALIBRATION_PASSED} of {CALIBRATION_TARGETS} targets.")), "{n}");
        assert!(n.ends_with("not forecasts."));
    }
}
