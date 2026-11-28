//! Lives: one person's life under each scenario, side by side.

use super::{empty_state, set_label};
use crate::analysis::{format_value, history_of, life_kind_label, person_summary, Fmt, PersonSummary, ResultSet};
use crate::app::App;
use crate::style::{self, pal};
use eframe::egui::{self, Color32, RichText};
use hs_core::metrics::{LifeEventKind, LifeHistory};

/// View state of the lives page.
#[derive(Default)]
pub struct LivesState {
    run: usize,
    /// The person shown.
    pub person: Option<u32>,
    died: bool,
    bankrupt: bool,
    forgone: bool,
    reasons: bool,
    differs: bool,
}

/// Color of an event kind.
pub fn kind_color(k: LifeEventKind) -> Color32 {
    let p = pal();
    match k {
        LifeEventKind::Diagnosis | LifeEventKind::CareDelayed | LifeEventKind::MedicalDebt => p.warn,
        LifeEventKind::CareReceived => p.good,
        LifeEventKind::CareForgone | LifeEventKind::Bankruptcy | LifeEventKind::Death => p.bad,
        LifeEventKind::CoverageChange | LifeEventKind::Decision | LifeEventKind::CharityAid | LifeEventKind::CrowdfundingAttempt => p.accent,
        _ => p.muted,
    }
}

fn signature(s: &PersonSummary) -> (Option<u32>, bool, usize) {
    (s.died, s.bankrupt, s.forgone)
}

impl App {
    /// The lives page.
    pub fn lives_page(&mut self, ui: &mut egui::Ui) {
        style::page_title(ui, "Lives", "One person with the same illnesses, followed under each scenario.");
        let App { sets, selected, lives, .. } = self;
        let sel: Vec<&ResultSet> = sets.iter().filter(|s| selected.contains(&s.id)).collect();
        if sel.is_empty() {
            empty_state(ui, "Lives needs result sets with sampled life histories.");
            return;
        }
        let p = pal();
        let nruns = sel.iter().map(|s| s.runs.len()).min().unwrap_or(1).max(1);
        lives.run = lives.run.min(nruns - 1);
        let phone = style::narrow();
        // On a phone the list sits above the person, in one column that scrolls as a whole.
        let h = if phone { 4000.0 } else { ui.available_height() };
        let list_w = if phone { ui.available_width() } else { 290.0 };
        let mut body = |ui: &mut egui::Ui| {
            ui.allocate_ui_with_layout(egui::vec2(list_w, h - 4.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label("Run");
                    ui.add(egui::DragValue::new(&mut lives.run).range(0..=nruns - 1));
                    style::caption(ui, format!("of {nruns}; same seed in every scenario"));
                });
                egui::CollapsingHeader::new("Filter the list").id_salt("lives-filters").show(ui, |ui| {
                    ui.checkbox(&mut lives.died, "Died");
                    ui.checkbox(&mut lives.bankrupt, "Filed for bankruptcy");
                    ui.checkbox(&mut lives.forgone, "Went without care");
                    ui.checkbox(&mut lives.reasons, "Has LLM decision reasons");
                    ui.checkbox(&mut lives.differs, "Outcome differs between scenarios");
                });
                ui.separator();
                let list: Vec<PersonSummary> = sel[0]
                    .runs
                    .get(lives.run)
                    .map(|r| r.life_histories.iter().map(person_summary).collect())
                    .unwrap_or_default();
                let list: Vec<&PersonSummary> = list
                    .iter()
                    .filter(|s| {
                        (!lives.died || s.died.is_some())
                            && (!lives.bankrupt || s.bankrupt)
                            && (!lives.forgone || s.forgone > 0)
                            && (!lives.reasons || s.reasons > 0)
                            && (!lives.differs || {
                                let sigs: Vec<_> = sel.iter().filter_map(|x| history_of(x, lives.run, s.id)).map(|h| signature(&person_summary(h))).collect();
                                sigs.windows(2).any(|w| w[0] != w[1])
                            })
                    })
                    .collect();
                if lives.person.is_none_or(|p| !list.iter().any(|s| s.id == p))
                    && let Some(f) = list.first()
                {
                    lives.person = Some(f.id);
                }
                style::caption(ui, format!("{} people", list.len()));
                egui::ScrollArea::vertical().id_salt("lives-list").max_height(if phone { 240.0 } else { f32::INFINITY }).show(ui, |ui| {
                    for s in list {
                        let hist = history_of(sel[0], lives.run, s.id);
                        let title = hist.map(person_title).unwrap_or_else(|| format!("Person {}", s.id));
                        let mut tags = String::new();
                        if s.died.is_some() {
                            tags.push_str(" died");
                        }
                        if s.bankrupt {
                            tags.push_str(" bankrupt");
                        }
                        if s.forgone > 0 {
                            tags.push_str(&format!(" {} forgone", s.forgone));
                        }
                        let text = format!("{title}   {} event{}{tags}", s.events, if s.events == 1 { "" } else { "s" });
                        if style::option(ui, lives.person == Some(s.id), text).on_hover_text(format!("Person {}", s.id)).clicked() {
                            lives.person = Some(s.id);
                        }
                    }
                });
            });
            ui.add_space(8.0);
            ui.allocate_ui_with_layout(egui::vec2(ui.available_width() - if phone { 0.0 } else { 20.0 }, h - 4.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                let Some(person) = lives.person else {
                    style::card(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.label("Pick a person from the list to see their life under each selected scenario.");
                    });
                    return;
                };
                let hists: Vec<(&ResultSet, Option<&LifeHistory>)> = sel.iter().map(|s| (*s, history_of(s, lives.run, person))).collect();
                overview_strip(ui, &hists);
                ui.add_space(6.0);
                let n = hists.len();
                // Equal columns from the width we have (the inner scroll area has none to give); scroll sideways when they would get too narrow.
                let col_w = ((ui.available_width() - 30.0 - 12.0 * n as f32) / n as f32).max(170.0);
                let cols_area = if phone { egui::ScrollArea::horizontal() } else { egui::ScrollArea::both().scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible) };
                cols_area.id_salt("lives-cols").show(ui, |ui| {
                    ui.horizontal_top(|ui| {
                        for (s, hist) in &hists {
                            ui.allocate_ui_with_layout(egui::vec2(col_w, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                                style::card(ui, |ui| {
                                    ui.set_width(col_w - 30.0);
                                    set_label(ui, s);
                                    let Some(h) = hist else {
                                        style::caption(ui, "This person was not sampled in this scenario.");
                                        return;
                                    };
                                    for e in &h.events {
                                        ui.horizontal_wrapped(|ui| {
                                            ui.label(RichText::new(s.date(e.month.0 as i64)).size(12.0).color(p.faint));
                                            let (tick, _) = ui.allocate_exact_size(egui::vec2(3.0, 13.0), egui::Sense::hover());
                                            ui.painter().rect_filled(tick, 0.0, kind_color(e.kind));
                                            ui.label(RichText::new(life_kind_label(e.kind)).size(12.0).color(p.muted));
                                            if let Some(a) = e.amount {
                                                ui.label(RichText::new(format_value(Fmt::Dollars, a.dollars())).size(12.0).color(p.muted));
                                            }
                                        });
                                        if e.kind == LifeEventKind::Decision {
                                            egui::Frame::new().fill(p.sunken).corner_radius(0.0).inner_margin(egui::Margin::symmetric(10, 6)).show(ui, |ui| {
                                                ui.label(RichText::new(format!("Reason given: \"{}\"", e.detail)).italics().color(p.text));
                                            });
                                        } else {
                                            ui.label(&e.detail);
                                        }
                                        ui.add_space(2.0);
                                    }
                                });
                            });
                        }
                    });
                });
            });
        };
        if phone {
            egui::ScrollArea::vertical().id_salt("lives-narrow").show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                body(ui);
                ui.add_space(20.0);
            });
        } else {
            ui.horizontal_top(body);
        }
        let _ = p;
    }
}

/// "Woman, 69": sex and age at the start of the run.
fn person_title(h: &LifeHistory) -> String {
    let age = ((-h.birth_month) as f32 / 12.0).round() as i32;
    let who = match (h.sex, age >= 18) {
        (hs_core::people::Sex::Female, true) => "Woman",
        (hs_core::people::Sex::Female, false) => "Girl",
        (hs_core::people::Sex::Male, true) => "Man",
        (hs_core::people::Sex::Male, false) => "Boy",
    };
    format!("{who}, {age}")
}

/// The right panel: the selected person in every scenario.
pub fn inspector(ui: &mut egui::Ui, sel: &[&ResultSet], lives: &LivesState) {
    let p = pal();
    style::section_label(ui, "Person inspector");
    let Some(person) = lives.person else {
        style::caption(ui, "Pick a person from the list.");
        return;
    };
    let hists: Vec<(&ResultSet, Option<&LifeHistory>)> = sel.iter().map(|s| (*s, history_of(s, lives.run, person))).collect();
    if let Some((_, Some(h))) = hists.iter().find(|(_, h)| h.is_some()) {
        ui.label(RichText::new(person_title(h)).size(22.0));
    }
    style::caption(ui, format!("Person {person}, run {}", lives.run));
    ui.add_space(8.0);
    for (s, h) in hists {
        ui.label(RichText::new(&s.name).size(15.0));
        let Some(h) = h else {
            style::caption(ui, "Not sampled in this scenario.");
            continue;
        };
        let ps = person_summary(h);
        style::fact(ui, "Events", ps.events.to_string());
        style::fact(ui, "Died", ps.died.map(|m| s.date(m as i64)).unwrap_or_else(|| "no".into()));
        style::fact(ui, "Filed for bankruptcy", if ps.bankrupt { "yes" } else { "no" });
        style::fact(ui, "Needs that went unmet", ps.forgone.to_string());
        if ps.reasons > 0 {
            style::fact(ui, "Decisions with a reason", ps.reasons.to_string());
        }
        ui.add_space(6.0);
    }
    let _ = p;
}

/// One horizontal strip per scenario with a dot per event.
fn overview_strip(ui: &mut egui::Ui, hists: &[(&ResultSet, Option<&LifeHistory>)]) {
    let p = pal();
    let all: Vec<u32> = hists.iter().filter_map(|(_, h)| *h).flat_map(|h| h.events.iter().map(|e| e.month.0)).collect();
    let (Some(&lo), Some(&hi)) = (all.iter().min(), all.iter().max()) else { return };
    let span = (hi - lo).max(1) as f32;
    style::card(ui, |ui| {
        ui.set_min_width(ui.available_width());
        style::section_label(ui, "Timeline overview");
        for (s, h) in hists {
            let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 24.0), egui::Sense::hover());
            let label_w = 130.0;
            let bar = egui::Rect::from_min_max(egui::pos2(rect.left() + label_w, rect.top() + 4.0), egui::pos2(rect.right() - 8.0, rect.bottom() - 4.0));
            ui.painter().text(rect.left_center(), egui::Align2::LEFT_CENTER, &s.name, egui::FontId::proportional(12.5), p.muted);
            ui.painter().rect_filled(bar, 0.0, p.sunken);
            let Some(h) = h else { continue };
            let pos = |m: u32| egui::pos2(bar.left() + bar.width() * (m - lo) as f32 / span, bar.center().y);
            let mut hover = None;
            let pointer = resp.hover_pos();
            for e in &h.events {
                let c = kind_color(e.kind);
                let at = pos(e.month.0);
                if e.kind == LifeEventKind::Death {
                    let d = 5.0;
                    ui.painter().line_segment([at - egui::vec2(d, d), at + egui::vec2(d, d)], egui::Stroke::new(2.0, c));
                    ui.painter().line_segment([at - egui::vec2(d, -d), at + egui::vec2(d, -d)], egui::Stroke::new(2.0, c));
                } else {
                    ui.painter().circle_filled(at, 3.5, c);
                }
                if let Some(pp) = pointer && (pp - at).length() < 6.0 {
                    hover = Some(e);
                }
            }
            if let Some(e) = hover {
                resp.on_hover_ui_at_pointer(|ui| {
                    ui.label(format!("{}: {}", life_kind_label(e.kind), e.detail));
                });
            }
        }
    });
}
