//! Compare: headline cards, paired differences, time series with ribbons.

use super::empty_state;
use crate::analysis::{format_delta, format_delta_compact, format_range_compact, format_range, format_value, metric_info, paired_reduced, paired_series, Better, Reduction, ResultSet, HEADLINE};
use crate::app::App;
use crate::plots::{plot_bands, series_plot, Band, Decor};
use crate::style::{self, pal, scenario_color};
use eframe::egui::{self, Color32, RichText};
use egui_extras::{Column, TableBuilder};

/// View state of the compare page.
pub struct CompareState {
    /// Metric shown in the plots and the inspector.
    pub metric: String,
    /// How yearly series become one number per run.
    pub red: Reduction,
    ribbons: bool,
    shading: bool,
    markers: bool,
    reference: Option<u64>,
    other: Option<u64>,
}

impl Default for CompareState {
    fn default() -> Self {
        CompareState { metric: HEADLINE[0].into(), red: Reduction::Final, ribbons: true, shading: true, markers: true, reference: None, other: None }
    }
}

/// The reference set and the set it is compared with, falling back to the first two selected.
fn pick<'a>(cmp: &CompareState, sel: &[&'a ResultSet]) -> (&'a ResultSet, Option<&'a ResultSet>) {
    let reference = sel.iter().copied().find(|s| Some(s.id) == cmp.reference).unwrap_or(sel[0]);
    let other = sel.iter().copied().find(|s| Some(s.id) == cmp.other && s.id != reference.id).or_else(|| sel.iter().copied().find(|s| s.id != reference.id));
    (reference, other)
}

/// Color a difference by whether it moves the metric in the better direction.
pub fn delta_color(better: Better, v: f64) -> Color32 {
    let p = pal();
    match (better, v) {
        (_, v) if v == 0.0 || !v.is_finite() => p.muted,
        (Better::Lower, v) => if v < 0.0 { p.good } else { p.bad },
        (Better::Higher, v) => if v > 0.0 { p.good } else { p.bad },
        (Better::Neutral, _) => p.text,
    }
}

impl App {
    /// The compare page.
    pub fn compare_page(&mut self, ui: &mut egui::Ui) {
        style::page_title(ui, "Compare", "Headline results across runs, differences on the same seeds, and paths over time.");
        let App { sets, selected, cmp, .. } = self;
        let sel: Vec<&ResultSet> = sets.iter().filter(|s| selected.contains(&s.id)).collect();
        if sel.is_empty() {
            empty_state(ui, "Compare needs one or more result sets.");
            return;
        }
        let p = pal();
        let (reference, other) = pick(cmp, &sel);
        cmp.reference = Some(reference.id);
        cmp.other = other.map(|o| o.id);
        egui::ScrollArea::vertical().id_salt("compare-scroll").show(ui, |ui| {
            if style::narrow() {
                // One labelled control per row, so a long scenario name never runs off the screen.
                ui.horizontal(|ui| {
                    ui.label("Reference");
                    id_combo(ui, "cmp-ref", &mut cmp.reference, &sel);
                });
                if sel.len() > 1 {
                    ui.horizontal(|ui| {
                        ui.label("Compared with");
                        id_combo(ui, "cmp-other", &mut cmp.other, &sel);
                    });
                }
                ui.horizontal(|ui| {
                    ui.label("Summarise by");
                    super::combo(ui, "cmp-red", &mut cmp.red, &Reduction::ALL.map(|r| (r, r.label())));
                });
            } else {
                ui.horizontal_wrapped(|ui| {
                    ui.label("Reference");
                    id_combo(ui, "cmp-ref", &mut cmp.reference, &sel);
                    if sel.len() > 1 {
                        ui.label("compared with");
                        id_combo(ui, "cmp-other", &mut cmp.other, &sel);
                    }
                    ui.label("Each run is summarised by");
                    super::combo(ui, "cmp-red", &mut cmp.red, &Reduction::ALL.map(|r| (r, r.label())));
                });
            }
            ui.add_space(10.0);
            style::section_label(ui, "Headline metrics");
            let nc = style::card_columns(ui, 4);
            for chunk in HEADLINE.chunks(nc) {
                ui.columns(nc, |cols| {
                    for (i, key) in chunk.iter().enumerate() {
                        let ui = &mut cols[i];
                        let info = metric_info(key);
                        let r = reference.summary(key, cmp.red);
                        let value = r.map(|s| format_value(info.fmt, s.mean)).unwrap_or_else(|| "n/a".into());
                        let caption = match (other, r) {
                            (Some(o), _) => match paired_reduced(reference, o, key, cmp.red) {
                                Ok(pr) => format!("{} vs {} \u{b7} 90% range {}", format_delta_compact(info.fmt, pr.diff.mean), o.name, format_range_compact(info.fmt, pr.diff.p5, pr.diff.p95)),
                                Err(_) => "not paired with the other result".into(),
                            },
                            (None, Some(s)) => format!("90% range {} to {}", format_value(info.fmt, s.p5), format_value(info.fmt, s.p95)),
                            (None, None) => String::new(),
                        };
                        if style::metric_card(ui, &info.label, &value, &caption, cmp.metric == *key).clicked() {
                            cmp.metric = key.to_string();
                        }
                    }
                });
                ui.add_space(8.0);
            }
            ui.add_space(8.0);
            // Time series.
            let info = metric_info(&cmp.metric);
            ui.horizontal_wrapped(|ui| {
                style::section_label(ui, "Over time");
                let keys: Vec<String> = reference.agg.metrics.keys().cloned().collect();
                egui::ComboBox::from_id_salt("cmp-metric").width(style::field_w(280.0)).selected_text(info.label.clone()).show_ui(ui, |ui| {
                    egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
                        for k in &keys {
                            if style::option(ui, *k == cmp.metric, metric_info(k).label).clicked() {
                                cmp.metric = k.clone();
                            }
                        }
                    });
                });
            });
            style::card(ui, |ui| {
                ui.label(RichText::new(&info.label).size(16.0));
                style::caption(ui, if style::narrow() { "Measured years; the warm-up is excluded. Tap for values." } else { "Measured years; the warm-up is excluded. Hover for values, drag to pan, scroll to zoom, double-click to reset." });
                series_plot(ui, "cmp-series", &sel, &cmp.metric, 300.0, cmp.shading, cmp.markers, cmp.ribbons);
            });
            egui::CollapsingHeader::new("Plot options").id_salt("cmp-opts").show(ui, |ui| {
                ui.checkbox(&mut cmp.ribbons, "p5 to p95 ribbons");
                ui.checkbox(&mut cmp.shading, "Recession and crisis shading");
                ui.checkbox(&mut cmp.markers, "Policy and shock markers");
            });
            ui.add_space(12.0);
            // Paired differences.
            let Some(other) = other else {
                style::caption(ui, "Select a second result to see paired differences.");
                return;
            };
            style::section_label(ui, "Paired difference");
            match paired_series(reference, other, &cmp.metric) {
                Ok(per_year) => {
                    let band = Band {
                        name: format!("{} minus {}", reference.name, other.name),
                        color: scenario_color(reference.color),
                        mean: per_year.iter().map(|s| s.mean).collect(),
                        p5: per_year.iter().map(|s| s.p5).collect(),
                        p95: per_year.iter().map(|s| s.p95).collect(),
                    };
                    style::card(ui, |ui| {
                        ui.label(RichText::new(format!("{}: {} minus {}", info.label, reference.name, other.name)).size(16.0));
                        style::caption(ui, "Run pairs on the same seeds; the ribbon is the 90% range of the per-run difference.");
                        plot_bands(ui, "cmp-paired", &[band], info.fmt, &Decor::from_sets(&[reference, other], cmp.shading, cmp.markers), 240.0, true);
                    });
                }
                Err(e) => {
                    ui.colored_label(p.bad, e);
                }
            }
            ui.add_space(8.0);
            egui::CollapsingHeader::new("All scenarios").id_salt("cmp-all").default_open(true).show(ui, |ui| {
                let n = sel.len();
                style::hscroll(ui, "compare-table-1-x", 210.0 + 150.0 * n as f32, |ui| {
                let mut tb = TableBuilder::new(ui).id_salt("compare-table-1").striped(true).column(Column::auto().at_least(210.0));
                for _ in 0..n {
                    tb = tb.column(Column::remainder().at_least(150.0));
                }
                tb.header(24.0, |mut h| {
                    h.col(|ui| {
                        ui.label(RichText::new("Metric").color(p.muted));
                    });
                    for s in &sel {
                        h.col(|ui| {
                            ui.label(RichText::new(&s.name).color(p.muted));
                        });
                    }
                })
                .body(|body| {
                    body.rows(24.0, HEADLINE.len(), |mut row| {
                        let key = HEADLINE[row.index()];
                        let info = metric_info(key);
                        row.col(|ui| {
                            if style::option(ui, cmp.metric == key, &info.label).clicked() {
                                cmp.metric = key.to_string();
                            }
                        });
                        for s in &sel {
                            row.col(|ui| {
                                ui.label(s.summary(key, cmp.red).map(|x| format_range(info.fmt, &x)).unwrap_or_else(|| "n/a".into()));
                            });
                        }
                    });
                });
                });
            });
            egui::CollapsingHeader::new("Paired differences for every headline metric").id_salt("cmp-paired-table").show(ui, |ui| {
                style::hscroll(ui, "compare-table-2-x", 760.0, |ui| {
                TableBuilder::new(ui)
                    .id_salt("compare-table-2")
                    .striped(true)
                    .column(Column::auto().at_least(210.0))
                    .column(Column::auto().at_least(150.0))
                    .column(Column::auto().at_least(190.0))
                    .column(Column::remainder())
                    .header(24.0, |mut h| {
                        for t in [format!("{} minus {}", reference.name, other.name), "Mean difference".into(), "p5 to p95".into(), "Reference higher in".into()] {
                            h.col(|ui| {
                                ui.label(RichText::new(t).color(p.muted));
                            });
                        }
                    })
                    .body(|body| {
                        body.rows(24.0, HEADLINE.len(), |mut row| {
                            let key = HEADLINE[row.index()];
                            let inf = metric_info(key);
                            let pr = paired_reduced(reference, other, key, cmp.red);
                            row.col(|ui| {
                                ui.label(&inf.label);
                            });
                            match pr {
                                Ok(x) => {
                                    row.col(|ui| {
                                        ui.label(RichText::new(format_delta(inf.fmt, x.diff.mean)).color(delta_color(inf.better, x.diff.mean)));
                                    });
                                    row.col(|ui| {
                                        ui.label(format!("{} to {}", format_delta(inf.fmt, x.diff.p5), format_delta(inf.fmt, x.diff.p95)));
                                    });
                                    row.col(|ui| {
                                        ui.label(format!("{:.0}% of {} runs", x.share_a_greater * 100.0, x.pairs));
                                    });
                                }
                                Err(e) => {
                                    row.col(|ui| {
                                        ui.colored_label(p.bad, e);
                                    });
                                    row.col(|_| {});
                                    row.col(|_| {});
                                }
                            }
                        });
                    });
                });
            });
            ui.add_space(20.0);
        });
    }
}

/// The right panel: the selected metric in every scenario, and against the comparison.
pub fn inspector(ui: &mut egui::Ui, sel: &[&ResultSet], cmp: &CompareState) {
    let p = pal();
    let info = metric_info(&cmp.metric);
    style::section_label(ui, "Metric inspector");
    ui.label(RichText::new(&info.label).size(22.0));
    style::caption(ui, match info.better {
        Better::Lower => "Lower is better.",
        Better::Higher => "Higher is better.",
        Better::Neutral => "Neither direction is better.",
    });
    ui.add_space(8.0);
    ui.label(RichText::new("In each scenario").size(15.0));
    for s in sel {
        style::fact(ui, &s.name, s.summary(&cmp.metric, cmp.red).map(|x| format_range(info.fmt, &x)).unwrap_or_else(|| "n/a".into()));
    }
    let (reference, other) = pick(cmp, sel);
    if let Some(o) = other {
        ui.add_space(6.0);
        ui.separator();
        ui.label(RichText::new(format!("{} minus {}", reference.name, o.name)).size(15.0));
        match paired_reduced(reference, o, &cmp.metric, cmp.red) {
            Ok(pr) => {
                ui.label(RichText::new(format_delta(info.fmt, pr.diff.mean)).size(24.0).color(delta_color(info.better, pr.diff.mean)));
                style::caption(ui, format!("p5 to p95: {} to {}", format_delta(info.fmt, pr.diff.p5), format_delta(info.fmt, pr.diff.p95)));
                style::caption(ui, format!("{} is higher in {:.0}% of {} paired runs.", reference.name, pr.share_a_greater * 100.0, pr.pairs));
                ui.add_space(4.0);
                let verdict = if pr.excludes_zero { "The sign is the same in at least 90% of paired runs." } else { "The range includes zero: not distinguishable from run-to-run variation." };
                ui.label(RichText::new(verdict).size(12.0).color(p.muted));
            }
            Err(e) => {
                ui.colored_label(p.bad, e);
            }
        }
    }
}

fn id_combo(ui: &mut egui::Ui, id: &str, cur: &mut Option<u64>, sel: &[&ResultSet]) {
    let name = sel.iter().find(|s| Some(s.id) == *cur).map(|s| s.name.clone()).unwrap_or_default();
    egui::ComboBox::from_id_salt(id.to_string()).selected_text(name).show_ui(ui, |ui| {
        for s in sel {
            if style::option(ui, Some(s.id) == *cur, &s.name).clicked() {
                *cur = Some(s.id);
            }
        }
    });
}
