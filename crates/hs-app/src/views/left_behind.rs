//! Left behind: who ends up without coverage or care, by group.

use super::{combo, empty_state};
use crate::analysis::{format_range, format_value, group_kind, GroupKind, GroupMetric, GroupRow, ResultSet};
use crate::app::App;
use crate::plots::grouped_bars;
use crate::style::{self, cell_text, pal, scenario_color};
use eframe::egui::{self, RichText};
use egui_extras::{Column, TableBuilder};
use hs_core::metrics::{AgeBand, GroupFlag, RiskBand};

/// Which kind of group the table lists.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Overview,
    All,
    Cells,
}

/// View state of the left-behind page.
pub struct LeftBehindState {
    table_set: Option<u64>,
    sort: usize,
    desc: bool,
    kind: Kind,
    text: String,
    age: Option<AgeBand>,
    income: Option<u8>,
    risk: Option<RiskBand>,
    flag: Option<GroupFlag>,
    /// Selected group label.
    pub selected: Option<String>,
    bar: GroupMetric,
}

impl Default for LeftBehindState {
    fn default() -> Self {
        LeftBehindState {
            table_set: None,
            sort: 3,
            desc: true,
            kind: Kind::Overview,
            text: String::new(),
            age: None,
            income: None,
            risk: None,
            flag: None,
            selected: None,
            bar: GroupMetric::Forgone,
        }
    }
}

fn passes(r: &GroupRow, s: &LeftBehindState) -> bool {
    let k = group_kind(&r.spec);
    let kind_ok = match s.kind {
        Kind::Overview => matches!(k, GroupKind::Everyone | GroupKind::Single | GroupKind::Flag),
        Kind::Cells => k == GroupKind::Cross,
        Kind::All => true,
    };
    kind_ok
        && s.age.is_none_or(|a| r.spec.age_band == Some(a))
        && s.income.is_none_or(|q| r.spec.income_quintile == Some(q))
        && s.risk.is_none_or(|b| r.spec.risk_band == Some(b))
        && s.flag.is_none_or(|f| r.spec.flag == Some(f))
        && (s.text.trim().is_empty() || r.label.to_lowercase().contains(&s.text.trim().to_lowercase()))
}

impl App {
    /// The left-behind page.
    pub fn left_behind_page(&mut self, ui: &mut egui::Ui) {
        style::page_title(ui, "Left behind", "Who ends up without coverage or care, by age, income, health at the start, and how they got there.");
        let App { sets, selected, lb, .. } = self;
        let sel: Vec<&ResultSet> = sets.iter().filter(|s| selected.contains(&s.id)).collect();
        if sel.is_empty() {
            empty_state(ui, "This view needs result sets with group outcomes.");
            return;
        }
        let p = pal();
        if lb.table_set.is_none_or(|t| !sel.iter().any(|s| s.id == t)) {
            lb.table_set = Some(sel[0].id);
        }
        let tset = *sel.iter().find(|s| Some(s.id) == lb.table_set).unwrap_or(&sel[0]);
        // Controls.
        ui.horizontal_wrapped(|ui| {
            ui.label("Table for");
            let name = tset.name.clone();
            egui::ComboBox::from_id_salt("lb-set").selected_text(name).show_ui(ui, |ui| {
                for s in &sel {
                    if style::option(ui, Some(s.id) == lb.table_set, &s.name).clicked() {
                        lb.table_set = Some(s.id);
                    }
                }
            });
            ui.label("Groups");
            combo(ui, "lb-kind", &mut lb.kind, &[(Kind::Overview, "Single dimensions and flags"), (Kind::Cells, "Age, income and risk cells (90)"), (Kind::All, "Everything")]);
            ui.add(egui::TextEdit::singleline(&mut lb.text).hint_text("Filter by name").desired_width(style::field_w(150.0)));
        });
        egui::CollapsingHeader::new("Filter by age, income, health and flag").id_salt("lb-filters").show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label("Age");
                let ages: Vec<(Option<AgeBand>, &str)> = std::iter::once((None, "any")).chain(AgeBand::ALL.iter().map(|a| (Some(*a), a.label()))).collect();
                combo(ui, "lb-age", &mut lb.age, &ages);
                ui.label("Income");
                let inc: Vec<(Option<u8>, &str)> = vec![(None, "any"), (Some(1), "Q1 (lowest)"), (Some(2), "Q2"), (Some(3), "Q3"), (Some(4), "Q4"), (Some(5), "Q5")];
                combo(ui, "lb-inc", &mut lb.income, &inc);
                ui.label("Health");
                let risk: Vec<(Option<RiskBand>, &str)> = std::iter::once((None, "any")).chain(RiskBand::ALL.iter().map(|r| (Some(*r), r.label()))).collect();
                combo(ui, "lb-risk", &mut lb.risk, &risk);
                ui.label("Flag");
                let flags = [
                    (None, "any"),
                    (Some(GroupFlag::CongenitalCondition), "congenital"),
                    (Some(GroupFlag::SickAtStart), "sick at start"),
                    (Some(GroupFlag::NeverInsured), "never insured"),
                    (Some(GroupFlag::JobLocked), "job-locked"),
                ];
                combo(ui, "lb-flag", &mut lb.flag, &flags);
            });
        });
        let mut rows: Vec<&GroupRow> = tset.groups.iter().filter(|r| passes(r, lb)).collect();
        let col = lb.sort;
        let key = |r: &GroupRow| -> f64 {
            match col {
                0 => 0.0,
                1 => r.people,
                c => r.stats[c - 2].map(|s| s.mean).unwrap_or(f64::NAN),
            }
        };
        if col == 0 {
            rows.sort_by(|a, b| a.label.cmp(&b.label));
        } else {
            rows.sort_by(|a, b| key(a).total_cmp(&key(b)));
        }
        if lb.desc {
            rows.reverse();
        }
        egui::ScrollArea::vertical().id_salt("lb-main").show(ui, |ui| {
            {
                    // Bar comparison across scenarios.
                    style::section_label(ui, "Across scenarios");
                    ui.horizontal_wrapped(|ui| {
                        ui.label("Outcome");
                        let opts: Vec<(GroupMetric, &str)> = GroupMetric::ALL.iter().map(|m| (*m, m.label())).collect();
                        combo(ui, "lb-bar", &mut lb.bar, &opts);
                        style::caption(ui, "Mean over runs for the first 12 groups in the table.");
                    });
                    let shown: Vec<&GroupRow> = rows.iter().copied().take(12).collect();
                    let cats: Vec<String> = shown.iter().map(|r| r.label.replace("age ", "").replace("income ", "")).collect();
                    let series: Vec<(String, egui::Color32, Vec<f64>)> = sel
                        .iter()
                        .map(|s| {
                            let vals = shown.iter().map(|r| s.group(&r.label).and_then(|g| g.stats[lb.bar.index()]).map(|x| x.mean).unwrap_or(f64::NAN)).collect();
                            (s.name.clone(), scenario_color(s.color), vals)
                        })
                        .collect();
                    style::card(ui, |ui| {
                        grouped_bars(ui, "lb-bars", &cats, &series, lb.bar.fmt(), 260.0);
                    });
                    ui.add_space(10.0);
                    style::section_label(ui, &format!("Groups in {} ({} shown)", tset.name, rows.len()));
                    let sort = &mut lb.sort;
                    let desc = &mut lb.desc;
                    let selected_label = &mut lb.selected;
                style::hscroll(ui, "left_behind-table-1-x", 274.0 + 80.0 * GroupMetric::ALL.len() as f32, |ui| {
                    let mut tb = TableBuilder::new(ui).id_salt("left_behind-table-1").striped(true).sense(egui::Sense::click()).resizable(true).column(Column::initial(210.0).at_least(120.0).clip(true)).column(Column::initial(64.0).at_least(50.0));
                    for i in 0..GroupMetric::ALL.len() {
                        tb = tb.column(if i + 1 == GroupMetric::ALL.len() { Column::remainder().at_least(60.0).clip(true) } else { Column::initial(80.0).at_least(60.0).clip(true) });
                    }
                    tb.min_scrolled_height(120.0)
                        .max_scroll_height(460.0)
                        .header(30.0, |mut h| {
                            let mut head = |h: &mut egui_extras::TableRow<'_, '_>, i: usize, t: &str| {
                                h.col(|ui| {
                                    let arrow = if *sort == i { if *desc { " v" } else { " ^" } } else { "" };
                                    let hover = if i >= 2 { GroupMetric::ALL[i - 2].label() } else { t };
                                    if ui.add(egui::Label::new(RichText::new(format!("{t}{arrow}")).color(p.muted).size(12.0)).sense(egui::Sense::click())).on_hover_text(hover).clicked() {
                                        if *sort == i {
                                            *desc = !*desc;
                                        } else {
                                            *sort = i;
                                            *desc = true;
                                        }
                                    }
                                });
                            };
                            head(&mut h, 0, "Group");
                            head(&mut h, 1, "People");
                            for (i, m) in GroupMetric::ALL.iter().enumerate() {
                                head(&mut h, i + 2, m.short());
                            }
                        })
                        .body(|body| {
                            body.rows(24.0, rows.len(), |mut row| {
                                let r = rows[row.index()];
                                let is_sel = selected_label.as_deref() == Some(r.label.as_str());
                                row.set_selected(is_sel);
                                row.col(|ui| {
                                    ui.label(cell_text(is_sel, &r.label));
                                });
                                row.col(|ui| {
                                    ui.label(cell_text(is_sel, format_value(crate::analysis::Fmt::Count, r.people)));
                                });
                                for m in GroupMetric::ALL {
                                    row.col(|ui| {
                                        let t = r.stats[m.index()].map(|s| format_value(m.fmt(), s.mean)).unwrap_or_default();
                                        ui.label(cell_text(is_sel, t));
                                    });
                                }
                                if row.response().clicked() {
                                    *selected_label = Some(r.label.clone());
                                }
                            });
                        });
                });
            }
            ui.add_space(20.0);
        });
    }
}

/// The right panel: the selected group in every scenario.
pub fn inspector(ui: &mut egui::Ui, sel: &[&ResultSet], lb: &LeftBehindState) {
    style::section_label(ui, "Group inspector");
    let Some(label) = &lb.selected else {
        style::caption(ui, "Select a row in the table to compare this group across scenarios.");
        return;
    };
    ui.label(RichText::new(label).size(22.0));
    let people = sel.iter().filter_map(|s| s.group(label)).map(|g| g.people).next().unwrap_or(0.0);
    style::caption(ui, format!("{} people at the start of measurement", format_value(crate::analysis::Fmt::Count, people)));
    ui.add_space(8.0);
    for m in GroupMetric::ALL {
        ui.label(RichText::new(m.label()).size(15.0));
        for s in sel {
            let t = s.group(label).and_then(|g| g.stats[m.index()]).map(|x| format_range(m.fmt(), &x)).unwrap_or_else(|| "not reported".into());
            style::fact(ui, &s.name, t);
        }
        ui.add_space(4.0);
    }
}
