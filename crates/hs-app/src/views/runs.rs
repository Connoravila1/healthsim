//! Run manager: the queue with progress and cancel, and saved results.

use crate::app::{App, Page};
use crate::io;
use crate::runner::JobState;
use crate::style::{self, pal};
use eframe::egui::{self, RichText};
use egui_extras::{Column, TableBuilder};
use std::path::PathBuf;

impl App {
    /// The run manager page.
    pub fn runs_page(&mut self, ui: &mut egui::Ui) {
        let p = pal();
        style::page_title(ui, "Runs", "Queue scenarios, watch progress, and open what they saved.");
        let now = ui.ctx().input(|i| i.time);
        if now - self.saved_at > 2.0 {
            self.saved = io::list_saved(&self.root);
            self.saved_at = now;
        }
        egui::ScrollArea::vertical().id_salt("runs-scroll").show(ui, |ui| {
            style::card(ui, |ui| {
                ui.set_min_width(ui.available_width());
                style::section_label(ui, "Runner");
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(self.manager.runner_name().to_string()).size(16.0));
                });
                ui.horizontal_wrapped(|ui| {
                    if style::button(ui, "Queue scenario being edited").clicked() {
                        self.run_draft();
                    }
                    if !crate::web::IS_WEB && style::button(ui, "Queue demo comparison").on_hover_text("Current US, single payer and a mostly free market, same seeds").clicked() {
                        self.queue_demo_comparison();
                    }
                    if ui.add_enabled(self.manager.jobs.iter().any(|j| j.state.is_final()), egui::Button::new("Clear finished")).clicked() {
                        self.manager.clear_finished();
                    }
                });
            });
            ui.add_space(10.0);
            style::section_label(ui, "Queue");
            if self.manager.jobs.is_empty() {
                style::caption(ui, "Nothing queued.");
            }
            let mut cancel = None;
            let mut show: Option<PathBuf> = None;
            for j in self.manager.jobs.iter().rev() {
                style::card(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new(crate::analysis::human_name(&j.scenario.name)).size(16.0));
                        let text = match &j.state {
                            JobState::Queued => "queued".to_string(),
                            JobState::Running => "running".to_string(),
                            JobState::Cancelling => "cancelling".to_string(),
                            JobState::Done => "done".to_string(),
                            JobState::Failed(m) => format!("failed: {m}"),
                            JobState::Cancelled => "cancelled".to_string(),
                        };
                        style::chip(ui, &text);
                        style::caption(ui, format!("{} runs, {} people, {} years", j.scenario.runs, j.scenario.population_size, j.scenario.years));
                        if !style::narrow() {
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| job_buttons(ui, j, &mut cancel, &mut show));
                        }
                    });
                    if style::narrow() {
                        // On a phone the buttons get their own row, under the title.
                        ui.horizontal_wrapped(|ui| job_buttons(ui, j, &mut cancel, &mut show));
                    }
                    if let Some(pr) = &j.progress
                        && matches!(j.state, JobState::Running | JobState::Cancelling)
                    {
                        ui.add(egui::ProgressBar::new(pr.overall()).fill(p.primary).corner_radius(0.0).desired_height(8.0));
                        style::caption(ui, format!("run {} of {}: {}", pr.run + 1, pr.of, pr.message));
                    } else if matches!(j.state, JobState::Running) {
                        ui.add(egui::ProgressBar::new(0.0).fill(p.primary).corner_radius(0.0).animate(true).desired_height(8.0));
                    }
                    if let Some(e) = j.elapsed {
                        style::caption(ui, format!("took {:.1} s", e.as_secs_f32()));
                    }
                    if let Some(d) = &j.dir
                        && !self.manager.is_inline()
                    {
                        style::caption(ui, format!("saved to {}", d.display()));
                    }
                });
                ui.add_space(6.0);
            }
            if let Some(id) = cancel {
                self.manager.cancel(id);
            }
            if let Some(d) = show {
                match self.load_dir(d, true) {
                    Ok(_) => self.page = Page::Compare,
                    Err(e) => self.status = (true, e),
                }
            }
            if crate::web::IS_WEB {
                ui.add_space(12.0);
                style::caption(ui, "Results stay in this tab; reloading the page keeps the scenario you were editing and the precomputed results, not your own runs.");
                return;
            }
            ui.add_space(12.0);
            style::section_label(ui, "Saved results (runs/)");
            ui.horizontal_wrapped(|ui| {
                if style::button(ui, "Rescan").clicked() {
                    self.saved = io::list_saved(&self.root);
                }
                let n = self.saved_checked.len();
                if ui.add_enabled(n > 0, egui::Button::new(format!("Load {n} checked"))).clicked() {
                    let dirs: Vec<PathBuf> = self.saved_checked.iter().cloned().collect();
                    for d in dirs {
                        if let Err(e) = self.load_dir(d, true) {
                            self.status = (true, e);
                        }
                    }
                    self.saved_checked.clear();
                    self.page = Page::Compare;
                }
            });
            let rows = self.saved.clone();
                style::hscroll(ui, "runs-table-1-x", 520.0, |ui| {
            TableBuilder::new(ui).id_salt("runs-table-1")
                .striped(true)
                .column(Column::exact(28.0))
                .column(Column::auto().at_least(160.0))
                .column(Column::auto().at_least(150.0))
                .column(Column::auto().at_least(60.0))
                .column(Column::remainder())
                .header(22.0, |mut h| {
                    for t in ["", "Scenario", "Saved", "Runs", "Source"] {
                        h.col(|ui| {
                            ui.label(RichText::new(t).color(p.muted));
                        });
                    }
                })
                .body(|body| {
                    body.rows(24.0, rows.len(), |mut row| {
                        let s = &rows[row.index()];
                        row.col(|ui| {
                            let mut on = self.saved_checked.contains(&s.dir);
                            if ui.checkbox(&mut on, "").changed() {
                                if on {
                                    self.saved_checked.insert(s.dir.clone());
                                } else {
                                    self.saved_checked.remove(&s.dir);
                                }
                            }
                        });
                        row.col(|ui| {
                            ui.label(crate::analysis::human_name(&s.scenario));
                        });
                        row.col(|ui| {
                            ui.label(&s.stamp);
                        });
                        row.col(|ui| {
                            ui.label(s.runs.to_string());
                        });
                        row.col(|ui| {
                            ui.label(RichText::new(if s.demo { "demo runner" } else { "simulation" }).color(p.muted));
                        });
                    });
                });
                });
            if rows.is_empty() {
                style::caption(ui, "No saved results yet.");
            }
        });
    }
}

/// The Cancel and Compare buttons of a queued job.
fn job_buttons(ui: &mut egui::Ui, j: &crate::runner::Job, cancel: &mut Option<u64>, show: &mut Option<PathBuf>) {
    if matches!(j.state, JobState::Queued | JobState::Running) && style::button(ui, "Cancel").clicked() {
        *cancel = Some(j.id);
    }
    if let (JobState::Done, Some(d)) = (&j.state, &j.dir)
        && style::button(ui, "Compare").clicked()
    {
        *show = Some(d.clone());
    }
}
