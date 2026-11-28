//! Explore: the result of a policy search. Noteworthy findings first, then the
//! trade-off between two objectives, then every candidate.

use super::empty_state;
use crate::analysis::format_value;
use crate::app::{App, Page};
use crate::explore::{candidate_name, change_summary, format_key_number, objective, policy_diff, reference, value_of, Change, OBJECTIVES};
use crate::explore_model::{Candidate, NoteKind, Noteworthy, SearchResults};
use crate::plots::legend_row;
use crate::scenario_edit::ScenarioDraft;
use crate::style::{self, cell_text, pal, scenario_color, soft};
use eframe::egui::{self, RichText};
use egui_extras::{Column, TableBuilder};
use egui_plot::{MarkerShape, Plot, PlotPoint, Points, Text};
use hs_core::policy::Policy;
use std::collections::HashMap;

/// View state of the Explore page.
pub struct ExploreState {
    /// The search being shown.
    pub data: Option<SearchResults>,
    x: String,
    y: String,
    show_dominated: bool,
    /// Selected candidate id.
    pub selected: Option<String>,
    /// Selected noteworthy finding (index into `data.noteworthy`).
    pub note: Option<usize>,
    path: String,
    error: Option<String>,
    tried: bool,
    /// Differences from the reference policy, by candidate id.
    diffs: HashMap<String, Vec<Change>>,
}

impl Default for ExploreState {
    fn default() -> Self {
        ExploreState {
            data: None,
            x: OBJECTIVES[0].key.into(),
            y: OBJECTIVES[1].key.into(),
            show_dominated: true,
            selected: None,
            note: None,
            path: "search/latest.json".into(),
            error: None,
            tried: false,
            diffs: HashMap::new(),
        }
    }
}

impl ExploreState {
    /// Show `r`, computing each candidate's differences from the reference.
    pub fn set_data(&mut self, r: SearchResults) {
        let base = reference(&r).map(|c| c.policy.clone()).unwrap_or_else(Policy::current_us);
        self.diffs = r.candidates.iter().map(|c| (c.id.clone(), policy_diff(&base, &c.policy))).collect();
        if let Some(first) = r.objectives.first().filter(|k| OBJECTIVES.iter().any(|o| o.key == k.as_str())) {
            self.x = first.clone();
        }
        if let Some(second) = r.objectives.get(1).filter(|k| OBJECTIVES.iter().any(|o| o.key == k.as_str())) {
            self.y = second.clone();
        }
        self.selected = None;
        self.note = None;
        self.error = None;
        self.data = Some(r);
    }

    fn candidate(&self, id: &str) -> Option<&Candidate> {
        self.data.as_ref()?.candidates.iter().find(|c| c.id == id)
    }
}

/// What the inspector asks the app to do.
pub enum ExploreAction {
    /// Load the candidate's policy into the Scenario editor.
    OpenAsScenario(String),
    /// Queue the candidate and the reference for a run, to compare them.
    CompareWithReference(String),
}

fn note_numbers(n: &Noteworthy) -> String {
    n.numbers.iter().map(|k| format!("{} {}", k.label, format_key_number(k))).collect::<Vec<_>>().join("  \u{b7}  ")
}

impl App {
    /// The Explore page.
    pub fn explore_page(&mut self, ui: &mut egui::Ui) {
        style::page_title(ui, "Explore", "Candidate policies from a search, what is noteworthy about them, and the trade-offs between them.");
        let demo = self.manager.is_demo();
        let screenshot = self.screenshot_mode();
        let root = self.root.clone();
        let App { explore: ex, .. } = self;
        if ex.data.is_none() && !ex.tried {
            ex.tried = true;
            let file = root.join(&ex.path);
            if file.exists() {
                match crate::explore::load(&file) {
                    Ok(r) => ex.set_data(r),
                    Err(e) => ex.error = Some(e),
                }
            } else if let Some(text) = crate::web::bundled_search() {
                match serde_json::from_str(text) {
                    Ok(r) => ex.set_data(r),
                    Err(e) => ex.error = Some(format!("The precomputed search could not be read: {e}")),
                }
            } else if demo {
                ex.set_data(crate::demo::demo_search(1));
            }
        }
        // Screenshot mode can start scrolled and with a finding selected.
        let mut area = egui::ScrollArea::vertical().id_salt("explore-scroll");
        if let Some(off) = std::env::var("HEALTHSIM_SCROLL").ok().and_then(|v| v.parse::<f32>().ok()).filter(|_| screenshot) {
            area = area.vertical_scroll_offset(off);
        }
        if screenshot && ex.note.is_none() && let Some(n) = std::env::var("HEALTHSIM_NOTE").ok().and_then(|v| v.parse::<usize>().ok()) {
            ex.note = Some(n);
            ex.selected = ex.data.as_ref().and_then(|d| d.noteworthy.get(n)).and_then(|n| n.candidates.first().cloned());
        }
        area.show(ui, |ui| {
            egui::CollapsingHeader::new("Source").id_salt("ex-source").default_open(ex.data.is_none()).show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut ex.path).desired_width(style::field_w(320.0)).hint_text("search/latest.json"));
                    if style::button(ui, "Open").clicked() {
                        match crate::explore::load(&root.join(ex.path.trim())) {
                            Ok(r) => ex.set_data(r),
                            Err(e) => ex.error = Some(e),
                        }
                    }
                    if demo && style::button(ui, "Use demo search").clicked() {
                        ex.set_data(crate::demo::demo_search(1));
                    }
                });
                style::caption(ui, "Written by healthsim-cli search: candidates, the non-dominated set and noteworthy findings as JSON.");
            });
            if let Some(e) = &ex.error {
                ui.colored_label(pal().bad, e);
            }
            let Some(data) = ex.data.clone() else {
                empty_state(ui, "No search results are loaded.");
                return;
            };
            let p = pal();
            // Noteworthy findings, grouped by kind.
            style::section_label(ui, "Noteworthy");
            if data.noteworthy.is_empty() {
                style::caption(ui, "The search did not flag anything.");
            }
            for kind in NoteKind::ALL {
                let items: Vec<(usize, &Noteworthy)> = data.noteworthy.iter().enumerate().filter(|(_, n)| n.kind == kind).collect();
                if items.is_empty() {
                    continue;
                }
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(kind.heading()).size(15.0));
                    if kind == NoteKind::Suspicious {
                        style::chip(ui, "For review");
                    }
                });
                for (i, n) in items {
                    let selected = ex.note == Some(i);
                    let out = egui::Frame::new()
                        .fill(if selected { p.sunken } else { p.surface })
                        .stroke(egui::Stroke::new(1.0, p.border))
                        .corner_radius(0.0)
                        .inner_margin(egui::Margin::symmetric(14, 10))
                        .show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            ui.label(RichText::new(if n.title.is_empty() { kind.heading() } else { &n.title }).size(14.5));
                            ui.label(RichText::new(&n.explanation).color(if kind == NoteKind::Suspicious { p.muted } else { p.text }));
                            if !n.numbers.is_empty() {
                                ui.label(RichText::new(note_numbers(n)).size(12.0).color(p.muted));
                            }
                        });
                    if kind == NoteKind::Suspicious {
                        let r = out.response.rect;
                        ui.painter().rect_filled(egui::Rect::from_min_max(r.left_top() + egui::vec2(0.0, 6.0), egui::pos2(r.left() + 3.0, r.bottom() - 6.0)), 0.0, p.warn);
                    }
                    if out.response.interact(egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        ex.note = Some(i);
                        ex.selected = n.candidates.first().cloned();
                    }
                    ui.add_space(2.0);
                }
            }
            ui.add_space(12.0);

            // Trade-off scatter.
            style::section_label(ui, "Trade-off");
            let present: Vec<(String, &str)> = OBJECTIVES.iter().filter(|o| data.candidates.iter().any(|c| c.objectives.contains_key(o.key))).map(|o| (o.key.to_string(), o.label)).collect();
            ui.horizontal_wrapped(|ui| {
                ui.label("Horizontal");
                let opts: Vec<(String, &str)> = present.clone();
                super::combo(ui, "ex-x", &mut ex.x, &opts);
                ui.label("Vertical");
                super::combo(ui, "ex-y", &mut ex.y, &opts);
                ui.checkbox(&mut ex.show_dominated, "Show dominated candidates");
            });
            let (ox, oy) = (objective(&ex.x), objective(&ex.y));
            let (kx, ky) = (ex.x.clone(), ex.y.clone());
            let highlighted: Vec<String> = ex.note.and_then(|i| data.noteworthy.get(i)).map(|n| n.candidates.clone()).unwrap_or_default();
            let note_kind = ex.note.and_then(|i| data.noteworthy.get(i)).map(|n| n.kind);
            let ring = if note_kind == Some(NoteKind::Suspicious) { p.warn } else { p.accent };
            style::card(ui, |ui| {
                legend_row(ui, &[("Non-dominated".to_string(), p.accent), ("Dominated".to_string(), p.faint)]);
                style::caption(ui, "Larger points stay non-dominated in more assumption draws. Click a point to select it.");
                let info: Vec<(String, f64)> = data.candidates.iter().map(|c| (candidate_name(c), c.robustness.unwrap_or(f64::NAN))).collect();
                let (fx, fy) = (ox.fmt, oy.fmt);
                let (lx, ly) = (ox.label, oy.label);
                let pts: Vec<(usize, [f64; 2])> = data.candidates.iter().enumerate().map(|(i, c)| (i, [value_of(c, &kx), value_of(c, &ky)])).filter(|(_, v)| v[0].is_finite() && v[1].is_finite()).collect();
                let resp = Plot::new("ex-scatter")
                    .height(340.0)
                    .show_background(false)
                    .grid_color(p.border)
                    .allow_scroll(false)
                    .allow_drag(!style::narrow())
                    .allow_zoom(!style::narrow())
                    .allow_boxed_zoom(!style::narrow())
                    .x_axis_label(ox.axis)
                    .y_axis_label(oy.axis)
                    .y_axis_min_width(52.0)
                    .x_axis_formatter(move |m, _| format_value(fx, m.value))
                    .y_axis_formatter(move |m, _| format_value(fy, m.value))
                    .label_formatter(move |h| match h {
                        egui_plot::HoverPosition::NearDataPoint { plot_name, position, .. } if !plot_name.is_empty() => {
                            let rob = info.iter().find(|(n, _)| n == plot_name).map(|(_, r)| *r).filter(|r| r.is_finite()).map(|r| format!("\nNon-dominated in {:.0}% of draws", r * 100.0)).unwrap_or_default();
                            Some(format!("{plot_name}\n{lx}: {}\n{ly}: {}{rob}", format_value(fx, position.x), format_value(fy, position.y)))
                        }
                        _ => None,
                    })
                    .show(ui, |pu| {
                        for (i, v) in &pts {
                            let c = &data.candidates[*i];
                            if c.non_dominated {
                                let r = 3.0 + 6.0 * c.robustness.unwrap_or(0.5) as f32;
                                pu.points(Points::new(candidate_name(c), vec![*v]).color(p.accent).radius(r).filled(true));
                            } else if ex.show_dominated {
                                pu.points(Points::new(candidate_name(c), vec![*v]).color(soft(p.faint, 0.55)).radius(2.5).filled(true));
                            }
                        }
                        if let Some((_, v)) = data.reference.as_ref().and_then(|id| pts.iter().find(|(i, _)| &data.candidates[*i].id == id)) {
                            pu.points(Points::new("Current US", vec![*v]).shape(MarkerShape::Diamond).color(scenario_color(0)).radius(6.0).filled(false));
                            pu.text(Text::new("", PlotPoint::new(v[0], v[1]), " Current US").color(p.muted).anchor(egui::Align2::LEFT_BOTTOM).allow_hover(false));
                        }
                        for (i, v) in &pts {
                            if highlighted.contains(&data.candidates[*i].id) || ex.selected.as_deref() == Some(data.candidates[*i].id.as_str()) {
                                pu.points(Points::new("", vec![*v]).shape(MarkerShape::Circle).color(ring).radius(11.0).filled(false).allow_hover(false));
                            }
                        }
                    });
                if resp.response.clicked()
                    && let Some(pos) = resp.response.interact_pointer_pos()
                {
                    let nearest = pts
                        .iter()
                        .filter(|(i, _)| data.candidates[*i].non_dominated || ex.show_dominated)
                        .map(|(i, v)| (*i, resp.transform.position_from_point(&PlotPoint::new(v[0], v[1])).distance(pos)))
                        .min_by(|a, b| a.1.total_cmp(&b.1));
                    if let Some((i, d)) = nearest
                        && d < 16.0
                    {
                        ex.selected = Some(data.candidates[i].id.clone());
                        ex.note = None;
                    }
                }
            });
            ui.add_space(8.0);

            // Every candidate.
            egui::CollapsingHeader::new(format!("All candidates ({})", data.candidates.len())).id_salt("ex-table").default_open(true).show(ui, |ui| {
                let cols: Vec<&str> = data.objectives.iter().map(String::as_str).filter(|k| OBJECTIVES.iter().any(|o| o.key == *k)).collect();
                let mut order: Vec<usize> = (0..data.candidates.len()).collect();
                order.sort_by(|&a, &b| {
                    let (ca, cb) = (&data.candidates[a], &data.candidates[b]);
                    cb.non_dominated.cmp(&ca.non_dominated).then(cb.robustness.unwrap_or(0.0).total_cmp(&ca.robustness.unwrap_or(0.0)))
                });
                style::hscroll(ui, "explore-table-1-x", 290.0 + 72.0 * cols.len() as f32, |ui| {
                let mut tb = TableBuilder::new(ui).id_salt("explore-table-1").striped(true).sense(egui::Sense::click()).column(Column::initial(170.0).at_least(110.0).clip(true));
                for _ in &cols {
                    tb = tb.column(Column::initial(72.0).at_least(50.0).clip(true));
                }
                tb.column(Column::initial(72.0).at_least(50.0)).column(Column::remainder().at_least(120.0).clip(true))
                    .min_scrolled_height(420.0)
                    .max_scroll_height(420.0)
                    .header(26.0, |mut h| {
                        h.col(|ui| {
                            ui.label(RichText::new("Candidate").color(p.muted));
                        });
                        for k in &cols {
                            h.col(|ui| {
                                ui.label(RichText::new(objective(k).label).color(p.muted)).on_hover_text(objective(k).axis);
                            });
                        }
                        h.col(|ui| {
                            ui.label(RichText::new("Robustness").color(p.muted)).on_hover_text("Share of assumption draws in which the candidate stays non-dominated");
                        });
                        h.col(|ui| {
                            ui.label(RichText::new("Differences from Current US").color(p.muted));
                        });
                    })
                    .body(|body| {
                        body.rows(24.0, order.len(), |mut row| {
                            let c = &data.candidates[order[row.index()]];
                            let sel = ex.selected.as_deref() == Some(c.id.as_str());
                            row.set_selected(sel);
                            row.col(|ui| {
                                ui.label(cell_text(sel, candidate_name(c)));
                            });
                            for k in &cols {
                                row.col(|ui| {
                                    ui.label(cell_text(sel, format_value(objective(k).fmt, value_of(c, k))));
                                });
                            }
                            row.col(|ui| {
                                ui.label(cell_text(sel, c.robustness.map(|r| format!("{:.0}%", r * 100.0)).unwrap_or_else(|| "n/a".into())));
                            });
                            row.col(|ui| {
                                ui.label(cell_text(sel, ex.diffs.get(&c.id).map(|d| change_summary(d, 3)).unwrap_or_default()));
                            });
                            if row.response().clicked() {
                                ex.selected = Some(c.id.clone());
                                ex.note = None;
                            }
                        });
                    });
                });
            });
            ui.add_space(20.0);
        });
    }

    /// Carry out an inspector button.
    pub fn explore_action(&mut self, a: ExploreAction) {
        match a {
            ExploreAction::OpenAsScenario(id) => {
                let Some(c) = self.explore.candidate(&id) else { return };
                let (name, policy) = (candidate_name(c), c.policy.clone());
                let mut d = ScenarioDraft::with_policy(&crate::io::safe_name(&name), "From a policy search", policy);
                // Keep the size and horizon of the scenario being edited.
                let (pop, years, runs, seed) = (self.draft.scenario.population_size, self.draft.scenario.years, self.draft.scenario.runs, self.draft.scenario.seed);
                d.scenario.population_size = pop;
                d.scenario.years = years;
                d.scenario.runs = runs;
                d.scenario.seed = seed;
                self.draft = d;
                self.draft_path = None;
                self.page = Page::Scenario;
                self.status = (false, format!("Opened \"{name}\" in the scenario editor."));
            }
            ExploreAction::CompareWithReference(id) => {
                let Some(data) = &self.explore.data else { return };
                let Some(c) = data.candidates.iter().find(|c| c.id == id) else { return };
                let base = reference(data).map(|r| (candidate_name(r), r.policy.clone())).unwrap_or(("Current US".into(), Policy::current_us()));
                let mut queue = vec![(candidate_name(c), c.policy.clone())];
                if !self.sets.iter().any(|s| s.agg.scenario_name == "current_us" || s.name == base.0) {
                    queue.insert(0, ("current_us".into(), base.1));
                }
                for (name, policy) in queue {
                    let mut s = ScenarioDraft::with_policy(&crate::io::safe_name(&name), "From a policy search", policy).to_scenario().unwrap_or_default();
                    s.population_size = 20_000;
                    s.runs = 20;
                    s.years = 10;
                    s.life_history_sample = 30;
                    self.manager.queue(s);
                }
                self.page = Page::Runs;
                self.status = (false, "Queued the candidate and Current US with shared seeds; they are selected for comparison when they finish.".into());
            }
        }
    }
}

/// The right panel: the selected finding and candidate.
pub fn inspector(ui: &mut egui::Ui, ex: &ExploreState) -> Option<ExploreAction> {
    let p = pal();
    let mut action = None;
    let Some(data) = &ex.data else {
        style::section_label(ui, "Candidate inspector");
        style::caption(ui, "Load a search to inspect its candidates.");
        return None;
    };
    if let Some(n) = ex.note.and_then(|i| data.noteworthy.get(i)) {
        style::section_label(ui, "Finding");
        ui.label(RichText::new(if n.title.is_empty() { n.kind.heading() } else { &n.title }).size(20.0));
        if n.kind == NoteKind::Suspicious {
            ui.label(RichText::new("Flagged for review: this may be an artefact of the model, not a result.").size(12.0).color(p.warn));
        }
        ui.label(RichText::new(&n.explanation).color(p.muted));
        ui.add_space(4.0);
        for k in &n.numbers {
            style::fact(ui, &k.label, format_key_number(k));
        }
        ui.add_space(6.0);
        ui.separator();
    }
    style::section_label(ui, "Candidate inspector");
    let Some(c) = ex.selected.as_deref().and_then(|id| ex.candidate(id)) else {
        style::caption(ui, "Select a point, a finding or a table row.");
        return None;
    };
    ui.label(RichText::new(candidate_name(c)).size(20.0));
    ui.horizontal_wrapped(|ui| {
        if c.non_dominated {
            style::chip(ui, "Non-dominated");
        }
        if let Some(r) = c.robustness {
            style::caption(ui, format!("Non-dominated in {:.0}% of {} draws", r * 100.0, data.draws.map(|d| d.to_string()).unwrap_or_else(|| "sampled".into())));
        }
    });
    ui.add_space(6.0);
    let base = reference(data);
    for o in OBJECTIVES.iter().filter(|o| c.objectives.contains_key(o.key)) {
        let v = value_of(c, o.key);
        let text = match base.filter(|b| b.id != c.id) {
            Some(b) => format!("{} (Current US {})", format_value(o.fmt, v), format_value(o.fmt, value_of(b, o.key))),
            None => format_value(o.fmt, v),
        };
        style::fact(ui, o.label, text);
    }
    ui.add_space(6.0);
    ui.label(RichText::new("Differences from Current US").size(15.0));
    match ex.diffs.get(&c.id) {
        Some(d) if !d.is_empty() => {
            for ch in d {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(&ch.setting).size(12.5).color(p.muted));
                    ui.label(format!("{} to {}", ch.from, ch.to));
                });
            }
        }
        _ => style::caption(ui, "Same settings as Current US."),
    }
    ui.add_space(10.0);
    if style::primary_button(ui, "Open as scenario").clicked() {
        action = Some(ExploreAction::OpenAsScenario(c.id.clone()));
    }
    if style::button(ui, "Compare with reference").clicked() {
        action = Some(ExploreAction::CompareWithReference(c.id.clone()));
    }
    action
}
