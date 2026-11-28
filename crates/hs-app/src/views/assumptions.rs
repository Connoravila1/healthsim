//! Assumptions: the full parameter browser and the sensitivity view.

use crate::analysis::{load_sobol, SobolEntry};
use crate::app::App;
use crate::style::{self, cell_text, pal};
use eframe::egui::{self, RichText};
use egui_extras::{Column, TableBuilder};
use hs_core::params::{Evidence, Param};
use std::collections::BTreeSet;

/// View state of the assumptions page.
pub struct AssumptionsState {
    text: String,
    show: [bool; 3],
    overridden_only: bool,
    prefix: Option<String>,
    selected: Option<String>,
    tab: usize,
    /// Sobol results (placeholder until the sweep tool writes `sensitivity.json`).
    pub sobol: Vec<SobolEntry>,
    sobol_path: String,
    sobol_error: Option<String>,
    sobol_metric: Option<String>,
    override_msg: Option<(bool, String)>,
}

impl Default for AssumptionsState {
    fn default() -> Self {
        AssumptionsState { text: String::new(), show: [true; 3], overridden_only: false, prefix: None, selected: None, tab: 0, sobol: vec![], sobol_path: "runs/sensitivity.json".into(), sobol_error: None, sobol_metric: None, override_msg: None }
    }
}

fn grade(e: Evidence) -> usize {
    match e {
        Evidence::Measured => 0,
        Evidence::Estimated => 1,
        Evidence::Assumption => 2,
    }
}

impl App {
    /// The assumptions page.
    pub fn assumptions_page(&mut self, ui: &mut egui::Ui) {
        style::page_title(ui, "Assumptions", "Every number the model rests on, with its range, source and how well it is supported.");
        let p = pal();
        if let Some(e) = &self.params_error {
            ui.colored_label(p.bad, format!("Parameters could not be loaded from params/: {e}"));
            return;
        }
        ui.horizontal_wrapped(|ui| {
            style::tab_value(ui, &mut self.assump.tab, 0, "Parameters");
            ui.add_space(12.0);
            style::tab_value(ui, &mut self.assump.tab, 1, "Sensitivity");
        });
        ui.add_space(6.0);
        if self.assump.tab == 1 {
            self.sensitivity(ui);
            return;
        }
        let App { params, draft, assump, sets, selected, root, .. } = self;
        let (m, e, a) = params.evidence_counts();
        let nc = style::card_columns(ui, 4);
        let cards = [
            ("Parameters", params.len().to_string(), "in params/*.toml"),
            ("Measured", m.to_string(), "from a published figure"),
            ("Estimated", e.to_string(), "derived or fitted"),
            ("Assumption", a.to_string(), "a modelling guess; wide range"),
        ];
        for chunk in cards.chunks(nc) {
            ui.columns(nc, |c| {
                for (i, (label, value, caption)) in chunk.iter().enumerate() {
                    style::metric_card(&mut c[i], label, value, caption, false);
                }
            });
        }
        ui.add_space(8.0);
        // Overrides in force: the draft's and those of the selected result sets.
        let mut overrides: BTreeSet<String> = draft.scenario.param_overrides.keys().cloned().collect();
        for s in sets.iter().filter(|s| selected.contains(&s.id)) {
            overrides.extend(s.meta.overrides.keys().cloned());
        }
        let prefixes: BTreeSet<String> = params.keys().filter_map(|k| k.split('.').next()).map(String::from).collect();
        ui.horizontal_wrapped(|ui| {
            ui.add(egui::TextEdit::singleline(&mut assump.text).hint_text("search key, unit, source or note").desired_width(style::field_w(280.0)));
            for (i, (l, _)) in [("Measured", Evidence::Measured), ("Estimated", Evidence::Estimated), ("Assumption", Evidence::Assumption)].iter().enumerate() {
                ui.checkbox(&mut assump.show[i], *l);
            }
            ui.checkbox(&mut assump.overridden_only, format!("overridden only ({})", overrides.len()));
            egui::ComboBox::from_id_salt("as-prefix").selected_text(assump.prefix.clone().unwrap_or_else(|| "all areas".into())).show_ui(ui, |ui| {
                style::option_value(ui, &mut assump.prefix, None, "all areas");
                for pr in &prefixes {
                    style::option_value(ui, &mut assump.prefix, Some(pr.clone()), pr);
                }
            });
        });
        let q = assump.text.trim().to_lowercase();
        let rows: Vec<&Param> = params
            .iter()
            .filter(|x| assump.show[grade(x.evidence)])
            .filter(|x| !assump.overridden_only || overrides.contains(&x.key))
            .filter(|x| assump.prefix.as_ref().is_none_or(|pr| x.key.split('.').next() == Some(pr)))
            .filter(|x| q.is_empty() || x.key.to_lowercase().contains(&q) || x.unit.to_lowercase().contains(&q) || x.source.to_lowercase().contains(&q) || x.note.to_lowercase().contains(&q))
            .collect();
        style::caption(ui, format!("{} of {} shown", rows.len(), params.len()));
        let h = ui.available_height();
        let wide = ui.available_width() > 1050.0;
        ui.horizontal_top(|ui| {
            let w = if wide { ui.available_width() - 380.0 } else { ui.available_width() - 20.0 };
            ui.allocate_ui_with_layout(egui::vec2(w, h), egui::Layout::top_down(egui::Align::Min), |ui| {
                style::hscroll(ui, "assumptions-table-1-x", 1100.0, |ui| {
                TableBuilder::new(ui).id_salt("assumptions-table-1")
                    .striped(true)
                    .sense(egui::Sense::click())
                    .resizable(true)
                    .column(Column::auto().at_least(240.0))
                    .column(Column::auto().at_least(110.0))
                    .column(Column::auto().at_least(150.0))
                    .column(Column::auto().at_least(150.0))
                    .column(Column::auto().at_least(100.0))
                    .column(Column::remainder().at_least(240.0))
                    .min_scrolled_height(100.0)
                    .header(24.0, |mut hd| {
                        for t in ["Key", "Value", "Range", "Unit", "Evidence", "Source"] {
                            hd.col(|ui| {
                                ui.label(RichText::new(t).color(p.muted));
                            });
                        }
                    })
                    .body(|body| {
                        body.rows(24.0, rows.len(), |mut row| {
                            let x = rows[row.index()];
                            let sel = assump.selected.as_deref() == Some(x.key.as_str());
                            row.set_selected(sel);
                            row.col(|ui| {
                                ui.label(cell_text(sel, &x.key));
                            });
                            row.col(|ui| {
                                let ov = draft.scenario.param_overrides.get(&x.key);
                                let t = match ov {
                                    Some(v) => format!("{} (was {})", fmt_num(*v), fmt_num(x.value)),
                                    None if overrides.contains(&x.key) => format!("{} (overridden in a result)", fmt_num(x.value)),
                                    None => fmt_num(x.value),
                                };
                                let r = ui.label(if ov.is_some() && !sel { RichText::new(t).color(p.accent) } else { cell_text(sel, t) });
                                let _ = r;
                            });
                            row.col(|ui| {
                                range_bar(ui, x, draft.scenario.param_overrides.get(&x.key).copied().unwrap_or(x.value), sel);
                            });
                            row.col(|ui| {
                                ui.label(cell_text(sel, &x.unit));
                            });
                            row.col(|ui| {
                                style::chip(ui, &format!("{:?}", x.evidence));
                            });
                            row.col(|ui| {
                                ui.label(cell_text(sel, &x.source));
                            });
                            if row.response().clicked() {
                                assump.selected = Some(x.key.clone());
                            }
                        });
                    });
                });
            });
            if wide {
                ui.add_space(8.0);
                ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), h), egui::Layout::top_down(egui::Align::Min), |ui| {
                    egui::ScrollArea::vertical().id_salt("as-inspector").show(ui, |ui| {
                        style::card(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            style::section_label(ui, "Parameter");
                            let Some(x) = assump.selected.as_deref().and_then(|k| params.param(k)) else {
                                style::caption(ui, "Select a row for its source, note and an override.");
                                return;
                            };
                            ui.label(RichText::new(&x.key).size(17.0));
                            ui.horizontal_wrapped(|ui| {
                                style::chip(ui, &format!("{:?}", x.evidence));
                                style::caption(ui, &x.unit);
                            });
                            ui.add_space(4.0);
                            ui.label(format!("Default {}; plausible range {} to {}", fmt_num(x.value), fmt_num(x.low), fmt_num(x.high)));
                            ui.add_space(4.0);
                            ui.label(RichText::new("Source").size(11.5).color(p.muted));
                            ui.label(&x.source);
                            if !x.note.is_empty() {
                                ui.add_space(4.0);
                                ui.label(RichText::new("Note").size(11.5).color(p.muted));
                                ui.label(&x.note);
                            }
                            ui.add_space(8.0);
                            let cur = draft.scenario.param_overrides.get(&x.key).copied();
                            ui.horizontal_wrapped(|ui| {
                                if style::button(ui, if cur.is_some() { "Reset override" } else { "Override in the scenario being edited" }).clicked() {
                                    if cur.is_some() {
                                        draft.remove_override(&x.key);
                                        assump.override_msg = None;
                                    } else {
                                        assump.override_msg = Some(match draft.set_override(params, &x.key, x.value) {
                                            Ok(()) => (false, "Override added; set its value on the Scenario page.".to_string()),
                                            Err(e) => (true, e),
                                        });
                                    }
                                }
                            });
                            if let Some((bad, m)) = &assump.override_msg {
                                ui.colored_label(if *bad { p.bad } else { p.muted }, m);
                            }
                            let _ = root;
                        });
                    });
                });
            }
        });
    }

    fn sensitivity(&mut self, ui: &mut egui::Ui) {
        let p = pal();
        let a = &mut self.assump;
        style::card(ui, |ui| {
            ui.set_min_width(ui.available_width());
            style::section_label(ui, "Sensitivity (Sobol indices)");
            ui.label("Which assumptions actually change each result. Sobol sweeps are produced by a separate tool; this view reads its output.");
            style::caption(ui, "Expected file: a JSON array of { param_key, metric, first_order, total_order }.");
            ui.horizontal_wrapped(|ui| {
                ui.add(egui::TextEdit::singleline(&mut a.sobol_path).desired_width(style::field_w(360.0)));
                if style::button(ui, "Load").clicked() {
                    let path = self.root.join(&a.sobol_path);
                    match load_sobol(&path) {
                        Ok(v) => {
                            a.sobol = v;
                            a.sobol_error = None;
                            a.sobol_metric = None;
                        }
                        Err(e) => a.sobol_error = Some(e),
                    }
                }
            });
            if let Some(e) = &a.sobol_error {
                ui.colored_label(p.bad, e);
            }
        });
        ui.add_space(8.0);
        if a.sobol.is_empty() {
            style::card(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.label(RichText::new("No sensitivity results loaded").size(16.0));
                style::caption(ui, "Nothing is shown rather than invented numbers. When a sweep exists, bars show each parameter's first-order and total-order index for the chosen metric.");
            });
            return;
        }
        let metrics: BTreeSet<String> = a.sobol.iter().map(|e| e.metric.clone()).collect();
        let cur = a.sobol_metric.clone().filter(|m| metrics.contains(m)).unwrap_or_else(|| metrics.iter().next().cloned().unwrap_or_default());
        egui::ComboBox::from_id_salt("sobol-metric").selected_text(crate::analysis::metric_info(&cur).label).show_ui(ui, |ui| {
            for m in &metrics {
                if style::option(ui, *m == cur, crate::analysis::metric_info(m).label).clicked() {
                    a.sobol_metric = Some(m.clone());
                }
            }
        });
        let mut rows: Vec<&SobolEntry> = a.sobol.iter().filter(|e| e.metric == cur).collect();
        rows.sort_by(|x, y| y.total_order.total_cmp(&x.total_order));
        for e in rows.into_iter().take(25) {
            ui.horizontal_wrapped(|ui| {
                ui.add_sized([style::field_w(280.0), 18.0], egui::Label::new(&e.param_key).truncate());
                let (r, resp) = ui.allocate_exact_size(egui::vec2(style::field_w(320.0), 14.0), egui::Sense::hover());
                ui.painter().rect_filled(r, 0.0, p.sunken);
                let w = |v: f64| r.width() * v.clamp(0.0, 1.0) as f32;
                ui.painter().rect_filled(egui::Rect::from_min_size(r.min, egui::vec2(w(e.total_order), r.height())), 0.0, style::soft(p.accent, 0.45));
                ui.painter().rect_filled(egui::Rect::from_min_size(r.min, egui::vec2(w(e.first_order), r.height())), 0.0, p.accent);
                resp.on_hover_text(format!("first order {:.3}, total order {:.3}", e.first_order, e.total_order));
                ui.label(format!("{:.2} / {:.2}", e.first_order, e.total_order));
            });
        }
        style::caption(ui, "Dark bar: first-order index. Light bar: total-order index.");
    }
}

fn fmt_num(v: f64) -> String {
    if v != 0.0 && (v.abs() < 0.001 || v.abs() >= 1.0e7) { format!("{v:.3e}") } else { format!("{v}") }
}

/// A small bar showing where `value` sits within the plausible range.
fn range_bar(ui: &mut egui::Ui, x: &Param, value: f64, selected: bool) {
    let p = pal();
    let (r, _) = ui.allocate_exact_size(egui::vec2(130.0, 14.0), egui::Sense::hover());
    let track = egui::Rect::from_center_size(r.center(), egui::vec2(r.width(), 4.0));
    ui.painter().rect_filled(track, 0.0, if selected { style::soft(egui::Color32::WHITE, 0.4) } else { p.border });
    let span = x.high - x.low;
    if span > 0.0 {
        let t = ((value - x.low) / span).clamp(0.0, 1.0) as f32;
        ui.painter().circle_filled(egui::pos2(track.left() + track.width() * t, track.center().y), 4.5, if selected { egui::Color32::WHITE } else { p.accent });
    }
}
