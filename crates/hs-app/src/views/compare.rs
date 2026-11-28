//! Compare: a plain-language summary, what changes between two systems, headline cards,
//! the difference over time, who pays, and who is affected.

use super::compare_charts::{diff_chart, payer_bars, range_strip, verdict_color, verdict_legend, verdict_text, DiffEntry, DiffRow};
use super::empty_state;
use crate::analysis::{format_delta, format_delta_compact, format_range, format_range_compact, format_value, metric_info, paired_reduced, paired_series, Better, Fmt, GroupMetric, Reduction, ResultSet, HEADLINE};
use crate::app::App;
use crate::compare_calc::{change, group_values, payer_shares, percent_text, plain, ratio_axis, run_value, summary_sentences, Change, Split, Verdict, US_POPULATION};
use crate::plots::{grouped_bars, legend_row, plot_bands, series_plot, Band, Decor};
use crate::style::{self, pal, scenario_color};
use eframe::egui::{self, Color32, RichText};
use egui_extras::{Column, TableBuilder};

/// What the over-time chart plots.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum TimeMode {
    /// Each system's own path.
    Levels,
    /// Compared minus reference per year, with the paired 90% band.
    #[default]
    Difference,
}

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
    time: TimeMode,
    split: Split,
    /// How many result sets were selected last frame, to reset the time view when a comparison appears.
    last_sets: usize,
}

impl Default for CompareState {
    fn default() -> Self {
        CompareState { metric: HEADLINE[0].into(), red: Reduction::Final, ribbons: true, shading: true, markers: true, reference: None, other: None, time: TimeMode::default(), split: Split::default(), last_sets: 0 }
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
        const TITLE: (&str, &str) = ("Compare", "What one health system does differently from another, on the same synthetic people and the same random events.");
        // On a phone the title scrolls away with the page instead of taking its top 120 px.
        let narrow = style::narrow();
        if !narrow {
            style::page_title(ui, TITLE.0, TITLE.1);
        }
        let App { sets, selected, cmp, .. } = self;
        let sel: Vec<&ResultSet> = sets.iter().filter(|s| selected.contains(&s.id)).collect();
        if sel.is_empty() {
            if narrow {
                style::page_title(ui, TITLE.0, TITLE.1);
            }
            empty_state(ui, "Compare needs one or more result sets.");
            return;
        }
        if cmp.last_sets < 2 && sel.len() >= 2 {
            cmp.time = TimeMode::Difference;
        }
        cmp.last_sets = sel.len();
        let p = pal();
        let (reference, other) = pick(cmp, &sel);
        cmp.reference = Some(reference.id);
        cmp.other = other.map(|o| o.id);
        let others: Vec<&ResultSet> = sel.iter().copied().filter(|s| s.id != reference.id).collect();
        egui::ScrollArea::vertical().id_salt("compare-scroll").show(ui, |ui| {
            // Nothing below may be wider than the panel.
            ui.set_max_width(ui.available_width());
            if narrow {
                style::page_title(ui, TITLE.0, TITLE.1);
            }
            controls(ui, cmp, &sel);
            ui.add_space(10.0);
            // 1. In words.
            if let Some(o) = other {
                style::section_label(ui, "In short");
                summary_card(ui, reference, o, cmp.red);
                ui.add_space(14.0);
            }
            // 2. What changes.
            if !others.is_empty() {
                style::section_label(ui, "What changes");
                style::caption(ui, if others.len() > 1 { format!("Change in each headline outcome from {}, on the same seeds.", reference.name) } else { format!("Change from {} to {}, as a percentage of {}.", reference.name, others[0].name, reference.name) });
                style::card(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    let (rows, cap, ticks) = diff_rows(reference, &others, cmp.red, &cmp.metric);
                    if rows.is_empty() {
                        style::caption(ui, "These results share no runs, so there is nothing to pair.");
                    } else {
                        if others.len() > 1 {
                            legend_row(ui, &others.iter().map(|o| (o.name.clone(), scenario_color(o.color))).collect::<Vec<_>>());
                            style::caption(ui, "A filled dot is outside run-to-run noise; a hollow dot is within it. The line is the paired 90% range.");
                        } else {
                            verdict_legend(ui);
                        }
                        ui.add_space(4.0);
                        if let Some(i) = diff_chart(ui, &rows, cap, &ticks, others.len() > 1, &reference.name) {
                            cmp.metric = rows[i].key.clone();
                        }
                        ui.add_space(4.0);
                        style::caption(ui, "Scale: compared with reference, so \u{d7}2 is double and \u{f7}2 is half. Bar: average change over run pairs. Line: the range holding 90% of pairs. Select a row to see it over time below.");
                    }
                });
                ui.add_space(14.0);
            }
            // 3. Cards.
            style::section_label(ui, "Headline outcomes");
            let nc = card_columns(ui.available_width());
            for chunk in HEADLINE.chunks(nc) {
                ui.columns(nc, |cols| {
                    for (i, key) in chunk.iter().enumerate() {
                        let card = card_data(reference, other, key, cmp.red);
                        if change_card(&mut cols[i], &card, cmp.metric == *key).clicked() {
                            cmp.metric = key.to_string();
                        }
                    }
                });
                ui.add_space(8.0);
            }
            ui.add_space(8.0);
            // 4. Over time.
            over_time(ui, cmp, reference, &others, &sel);
            ui.add_space(14.0);
            // 5 and 6. Who pays, who is affected.
            if !style::narrow() && ui.available_width() >= 860.0 {
                ui.columns(2, |cols| {
                    money_section(&mut cols[0], &sel, cmp.red);
                    people_section(&mut cols[1], &sel, cmp);
                });
            } else {
                money_section(ui, &sel, cmp.red);
                ui.add_space(14.0);
                people_section(ui, &sel, cmp);
            }
            ui.add_space(14.0);
            tables(ui, cmp, reference, other, &sel, p);
            ui.add_space(20.0);
        });
    }
}

/// The three controls: reference, compared set, and how years are summarised.
fn controls(ui: &mut egui::Ui, cmp: &mut CompareState, sel: &[&ResultSet]) {
    if style::narrow() {
        // One labelled control per row, so a long scenario name never runs off the screen.
        ui.horizontal(|ui| {
            ui.label("Reference");
            id_combo(ui, "cmp-ref", &mut cmp.reference, sel);
        });
        if sel.len() > 1 {
            ui.horizontal(|ui| {
                ui.label("Compared with");
                id_combo(ui, "cmp-other", &mut cmp.other, sel);
            });
        }
        ui.horizontal(|ui| {
            ui.label("Summarise by");
            super::combo(ui, "cmp-red", &mut cmp.red, &Reduction::ALL.map(|r| (r, r.label())));
        });
    } else {
        ui.horizontal_wrapped(|ui| {
            ui.label("Reference");
            id_combo(ui, "cmp-ref", &mut cmp.reference, sel);
            if sel.len() > 1 {
                ui.label("compared with");
                id_combo(ui, "cmp-other", &mut cmp.other, sel);
            }
            ui.label("Each run is summarised by");
            super::combo(ui, "cmp-red", &mut cmp.red, &Reduction::ALL.map(|r| (r, r.label())));
        });
    }
}

/// The generated sentences.
fn summary_card(ui: &mut egui::Ui, reference: &ResultSet, other: &ResultSet, red: Reduction) {
    let p = pal();
    let cache: Vec<(&str, Option<Change>)> = HEADLINE.iter().map(|k| (*k, change(reference, other, k, red).ok())).collect();
    let sentences = summary_sentences(&other.name, &reference.name, red, |k| cache.iter().find(|c| c.0 == k).and_then(|c| c.1));
    style::card(ui, |ui| {
        ui.set_min_width(ui.available_width());
        if sentences.is_empty() {
            let why = change(reference, other, HEADLINE[0], red).err().unwrap_or_else(|| "These results share no runs.".into());
            ui.colored_label(p.bad, why);
            return;
        }
        let size = if style::narrow() { 16.5 } else { 16.0 };
        for s in &sentences {
            ui.label(RichText::new(s).size(size));
            ui.add_space(2.0);
        }
        ui.add_space(4.0);
        let pairs = cache.iter().find_map(|c| c.1.map(|c| c.pairs)).unwrap_or(0);
        style::caption(
            ui,
            format!(
                "{}, {pairs} runs paired by seed. Ranges hold 90% of pairs. Counts at US scale multiply a rate by {:.0} million people, the population the calibration targets use.",
                red.label(),
                US_POPULATION / 1e6
            ),
        );
    });
}

/// Rows of the difference chart and the half-width of its axis.
fn diff_rows(reference: &ResultSet, others: &[&ResultSet], red: Reduction, selected: &str) -> (Vec<DiffRow>, f64, Vec<f64>) {
    let mut rows = Vec::new();
    let mut extents = Vec::new();
    for key in HEADLINE {
        let Some(pl) = plain(key) else { continue };
        let mut entries = Vec::new();
        let mut tips = Vec::new();
        for o in others {
            let Ok(c) = change(reference, o, key, red) else { continue };
            let pos = c.log_ratio();
            if let Some((m, lo, hi)) = pos {
                extents.extend([m.abs(), lo.abs(), hi.abs()].into_iter().filter(|x| x.is_finite()).fold(None, |a: Option<f64>, x| Some(a.map_or(x, |y| y.max(x)))));
            }
            let pct_text = c.percent().map(|x| percent_text(x.0)).unwrap_or_default();
            tips.push(format!(
                "{}: {} to {} ({}), 90% of pairs {}",
                o.name,
                format_value(pl.fmt, c.reference),
                format_value(pl.fmt, c.other),
                format_delta_compact(pl.fmt, c.diff.mean),
                format_range_compact(pl.fmt, c.diff.p5, c.diff.p95)
            ));
            entries.push(DiffEntry { name: o.name.clone(), color: scenario_color(o.color), pos, pct_text, verdict: c.verdict(pl.better), text: format_delta_compact(pl.fmt, c.diff.mean) });
        }
        if !entries.is_empty() {
            rows.push(DiffRow { key: key.to_string(), label: pl.label.to_string(), entries, selected: selected == key, tip: format!("{} ({})\n{}", pl.label, pl.unit, tips.join("\n")) });
        }
    }
    let (cap, ticks) = ratio_axis(&extents);
    (rows, cap, ticks)
}

/// Columns of headline cards: as many as fit at 220 px each (four at most), at least one.
fn card_columns(width: f32) -> usize {
    (((width + 8.0) / 228.0).floor() as usize).clamp(1, 4)
}

/// Everything a card shows.
struct Card {
    label: &'static str,
    unit: &'static str,
    reference: String,
    other: Option<String>,
    delta: Option<String>,
    verdict: Verdict,
    range: String,
    strip: Option<(f64, f64, f64)>,
}

/// Mean over a set's runs of one reduced headline value.
fn set_mean(set: &ResultSet, key: &str, red: Reduction) -> Option<f64> {
    let v: Vec<f64> = (0..set.runs.len()).filter_map(|i| run_value(set, i, key, red)).collect();
    if v.is_empty() { None } else { Some(v.iter().sum::<f64>() / v.len() as f64) }
}

fn card_data(reference: &ResultSet, other: Option<&ResultSet>, key: &str, red: Reduction) -> Card {
    let pl = plain(key).unwrap_or(crate::compare_calc::Plain { label: "", unit: "", fmt: Fmt::Number, better: Better::Neutral });
    let na = || "n/a".to_string();
    let mut card = Card { label: pl.label, unit: pl.unit, reference: na(), other: None, delta: None, verdict: Verdict::Noise, range: String::new(), strip: None };
    match other {
        Some(o) => match change(reference, o, key, red) {
            Ok(c) => {
                card.reference = format_value(pl.fmt, c.reference);
                card.other = Some(format_value(pl.fmt, c.other));
                card.delta = Some(format_delta_compact(pl.fmt, c.diff.mean));
                card.verdict = c.verdict(pl.better);
                card.range = format!("90% of pairs: {}", format_range_compact(pl.fmt, c.diff.p5, c.diff.p95));
                card.strip = Some((c.diff.p5, c.diff.mean, c.diff.p95));
            }
            Err(_) => {
                card.reference = set_mean(reference, key, red).map(|v| format_value(pl.fmt, v)).unwrap_or_else(na);
                card.range = "not paired with the compared result".into();
            }
        },
        None => card.reference = set_mean(reference, key, red).map(|v| format_value(pl.fmt, v)).unwrap_or_else(na),
    }
    card
}

/// A card whose headline is the change: both values side by side, the difference large and coloured,
/// the range as a strip, the unit small underneath.
fn change_card(ui: &mut egui::Ui, c: &Card, selected: bool) -> egui::Response {
    let p = pal();
    let out = egui::Frame::new().fill(p.surface).stroke(egui::Stroke::new(1.0, p.border)).corner_radius(0.0).inner_margin(egui::Margin::symmetric(12, 12)).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.set_min_height(176.0);
        ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            ui.label(RichText::new(c.label).size(14.0));
            // Side by side when they fit, otherwise one above the other; never wrapped inside a word.
            let side = ui.available_width() >= 180.0;
            let value = |ui: &mut egui::Ui, name: &str, v: &str, strong: bool| {
                ui.spacing_mut().item_spacing = egui::vec2(6.0, 0.0);
                let t = RichText::new(v).size(14.5);
                if side {
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        ui.add(egui::Label::new(RichText::new(name).size(11.0).color(p.muted)).wrap_mode(egui::TextWrapMode::Extend));
                        ui.add(egui::Label::new(if strong { t } else { t.color(p.muted) }).wrap_mode(egui::TextWrapMode::Extend));
                    });
                } else {
                    ui.horizontal(|ui| {
                        ui.add(egui::Label::new(RichText::new(name).size(11.0).color(p.muted)).wrap_mode(egui::TextWrapMode::Extend));
                        ui.add(egui::Label::new(if strong { t } else { t.color(p.muted) }).wrap_mode(egui::TextWrapMode::Extend));
                    });
                }
            };
            let arrow = |ui: &mut egui::Ui| {
                let (r, _) = ui.allocate_exact_size(egui::vec2(18.0, 20.0), egui::Sense::hover());
                let (a, b) = (r.left_center() + egui::vec2(0.0, 6.0), r.right_center() + egui::vec2(0.0, 6.0));
                let st = egui::Stroke::new(1.2, p.faint);
                ui.painter().line_segment([a, b], st);
                ui.painter().line_segment([b, b + egui::vec2(-4.0, -3.5)], st);
                ui.painter().line_segment([b, b + egui::vec2(-4.0, 3.5)], st);
            };
            if side {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    value(ui, "Reference", &c.reference, false);
                    if let Some(o) = &c.other {
                        arrow(ui);
                        value(ui, "Compared", o, true);
                    }
                });
            } else {
                value(ui, "Reference", &c.reference, false);
                if let Some(o) = &c.other {
                    value(ui, "Compared", o, true);
                }
            }
            match &c.delta {
                Some(d) => {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(d).size(26.0).color(verdict_text_strong(c.verdict)));
                        let word = match c.verdict {
                            Verdict::Better => "better",
                            Verdict::Worse => "worse",
                            Verdict::Noise => "within noise",
                            Verdict::NoDirection => "",
                        };
                        ui.label(RichText::new(word).size(12.0).color(p.muted));
                    });
                    if let Some((lo, m, hi)) = c.strip {
                        range_strip(ui, lo, m, hi, verdict_color(c.verdict));
                    }
                    ui.label(RichText::new(&c.range).size(11.0).color(p.muted));
                }
                None => {
                    ui.label(RichText::new(if c.range.is_empty() { "Select a second result to see the change." } else { &c.range }).size(11.5).color(p.muted));
                }
            }
            ui.label(RichText::new(c.unit).size(11.0).color(p.faint));
        });
    });
    if selected {
        let r = out.response.rect;
        ui.painter().rect_filled(egui::Rect::from_min_max(r.left_top() + egui::vec2(1.0, 0.0), egui::pos2(r.right() - 1.0, r.top() + 3.0)), 0.0, p.accent);
    }
    out.response.interact(egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// The colour of a card's large difference: good or bad when clear, plain text otherwise.
fn verdict_text_strong(v: Verdict) -> Color32 {
    match v {
        Verdict::Better | Verdict::Worse => verdict_text(v),
        Verdict::Noise => pal().muted,
        Verdict::NoDirection => pal().text,
    }
}

/// The metric over time: the difference from the reference (default) or each system's own path.
fn over_time(ui: &mut egui::Ui, cmp: &mut CompareState, reference: &ResultSet, others: &[&ResultSet], sel: &[&ResultSet]) {
    let p = pal();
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
    let mode = if others.is_empty() { TimeMode::Levels } else { cmp.time };
    if !others.is_empty() {
        ui.horizontal(|ui| {
            style::tab_value(ui, &mut cmp.time, TimeMode::Difference, "Difference from reference");
            style::tab_value(ui, &mut cmp.time, TimeMode::Levels, "Levels");
        });
    }
    ui.add_space(4.0);
    style::card(ui, |ui| {
        ui.set_min_width(ui.available_width());
        if mode == TimeMode::Difference {
            ui.label(RichText::new(format!("Change in {}", info.label)).size(16.0));
            style::caption(ui, format!("Each year, the compared system minus {} on the same seeds. The band holds 90% of pairs; above zero means higher than the reference.", reference.name));
            let mut bands = Vec::new();
            for o in others {
                match paired_series(o, reference, &cmp.metric) {
                    Ok(per_year) => bands.push(Band {
                        name: o.name.clone(),
                        color: scenario_color(o.color),
                        mean: per_year.iter().map(|s| s.mean).collect(),
                        p5: per_year.iter().map(|s| s.p5).collect(),
                        p95: per_year.iter().map(|s| s.p95).collect(),
                    }),
                    Err(e) => {
                        ui.colored_label(p.bad, e);
                    }
                }
            }
            if !bands.is_empty() {
                let mut involved = vec![reference];
                involved.extend(others.iter().copied());
                plot_bands(ui, "cmp-paired", &bands, info.fmt, &Decor::from_sets(&involved, cmp.shading, cmp.markers), 260.0, true);
            }
        } else {
            ui.label(RichText::new(&info.label).size(16.0));
            style::caption(ui, if style::narrow() { "Measured years; the warm-up is excluded. Tap for values." } else { "Measured years; the warm-up is excluded. Hover for values, drag to pan, scroll to zoom, double-click to reset." });
            series_plot(ui, "cmp-series", sel, &cmp.metric, 280.0, cmp.shading, cmp.markers, cmp.ribbons);
        }
    });
    egui::CollapsingHeader::new("Plot options").id_salt("cmp-opts").show(ui, |ui| {
        ui.checkbox(&mut cmp.ribbons, "p5 to p95 ribbons (levels)");
        ui.checkbox(&mut cmp.shading, "Recession and crisis shading");
        ui.checkbox(&mut cmp.markers, "Policy and shock markers");
    });
}

/// Spending per person by who pays.
fn money_section(ui: &mut egui::Ui, sel: &[&ResultSet], red: Reduction) {
    style::section_label(ui, "Where the money comes from");
    style::caption(ui, format!("Health spending per person by who pays. {}.", red.label()));
    style::card(ui, |ui| {
        ui.set_min_width(ui.available_width());
        let rows: Vec<_> = sel.iter().filter_map(|s| payer_shares(s, red).map(|p| (s.name.clone(), p))).collect();
        if rows.is_empty() {
            style::caption(ui, "These results do not break spending down by payer.");
        } else {
            payer_bars(ui, &rows);
        }
    });
}

/// Uninsured share and forgone-care deaths by income or age.
fn people_section(ui: &mut egui::Ui, sel: &[&ResultSet], cmp: &mut CompareState) {
    style::section_label(ui, "Who is affected");
    ui.horizontal(|ui| {
        style::tab_value(ui, &mut cmp.split, Split::Income, "By income");
        style::tab_value(ui, &mut cmp.split, Split::Age, "By age");
    });
    style::card(ui, |ui| {
        ui.set_min_width(ui.available_width());
        let charts = [("Share of the time without coverage", GroupMetric::Coverage, true), ("Deaths from care not received, per 100,000 members", GroupMetric::AttributableDeaths, false)];
        let any = sel.iter().any(|s| !group_values(s, cmp.split, GroupMetric::Coverage, true).is_empty());
        if !any {
            style::caption(ui, "These results have no breakdown by income or age.");
            return;
        }
        for (title, m, unins) in charts {
            let data: Vec<_> = sel.iter().map(|s| (s, group_values(s, cmp.split, m, unins))).filter(|d| !d.1.is_empty()).collect();
            let cats: Vec<String> = data[0].1.iter().map(|x| x.0.clone()).collect();
            let series: Vec<_> = data.iter().map(|(s, v)| (s.name.clone(), scenario_color(s.color), v.iter().map(|x| x.1).collect::<Vec<f64>>())).collect();
            ui.label(RichText::new(title).size(14.0));
            grouped_bars(ui, &format!("cmp-grp-{}", m.index()), &cats, &series, m.fmt(), 190.0);
            ui.add_space(6.0);
        }
        style::caption(ui, if cmp.split == Split::Income { "Q1 is the lowest fifth of income, Q5 the highest." } else { "Age in years at the start of the run." });
    });
}

/// The two numeric tables, closed by default.
fn tables(ui: &mut egui::Ui, cmp: &mut CompareState, reference: &ResultSet, other: Option<&ResultSet>, sel: &[&ResultSet], p: crate::style::Palette) {
    egui::CollapsingHeader::new("All scenarios").id_salt("cmp-all").show(ui, |ui| {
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
                for s in sel {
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
                    for s in sel {
                        row.col(|ui| {
                            ui.label(s.summary(key, cmp.red).map(|x| format_range(info.fmt, &x)).unwrap_or_else(|| "n/a".into()));
                        });
                    }
                });
            });
        });
    });
    let Some(other) = other else { return };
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
                    for t in [format!("{} minus {}", other.name, reference.name), "Mean difference".into(), "p5 to p95".into(), "Compared higher in".into()] {
                        h.col(|ui| {
                            ui.label(RichText::new(t).color(p.muted));
                        });
                    }
                })
                .body(|body| {
                    body.rows(24.0, HEADLINE.len(), |mut row| {
                        let key = HEADLINE[row.index()];
                        let inf = metric_info(key);
                        let pr = paired_reduced(other, reference, key, cmp.red);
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
        ui.label(RichText::new(format!("{} minus {}", o.name, reference.name)).size(15.0));
        match paired_reduced(o, reference, &cmp.metric, cmp.red) {
            Ok(pr) => {
                ui.label(RichText::new(format_delta(info.fmt, pr.diff.mean)).size(24.0).color(delta_color(info.better, pr.diff.mean)));
                style::caption(ui, format!("p5 to p95: {} to {}", format_delta(info.fmt, pr.diff.p5), format_delta(info.fmt, pr.diff.p95)));
                style::caption(ui, format!("{} is higher in {:.0}% of {} paired runs.", o.name, pr.share_a_greater * 100.0, pr.pairs));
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::io::RunMeta;
    use hs_core::metrics::{MarketHistory, RunResult, YearMetrics};
    use hs_core::units::Money;

    /// A set of five paired runs whose spending and coverage depend on `level`.
    fn set(name: &str, id: u64, level: i64) -> ResultSet {
        let runs = (0..5)
            .map(|i| RunResult {
                scenario_name: name.into(),
                run_index: i,
                seed: 10 + i as u64,
                years: (0..4)
                    .map(|y| {
                        let mut m = YearMetrics::new(y);
                        m.population = 1000;
                        m.spending_total = Money::from_whole_dollars((level + i as i64 + y as i64) * 1000);
                        m.spending_by_payer.public = Money::from_whole_dollars(level * 500);
                        m.spending_by_payer.out_of_pocket = Money::from_whole_dollars(level * 200);
                        m.uninsured_count = (level as u64 / 2 + i as u64).min(1000);
                        m.deaths_attributable_to_forgone_care = level as f64;
                        m.finalize();
                        m
                    })
                    .collect(),
                groups: vec![],
                life_histories: vec![],
                market_history: MarketHistory::default(),
                calibration: None,
            })
            .collect();
        ResultSet::build(id, runs, RunMeta::default(), None, None).unwrap()
    }

    #[test]
    fn cards_and_rows_carry_the_change_compared_minus_reference() {
        let (a, b) = (set("a", 1, 100), set("b", 2, 60));
        let card = card_data(&a, Some(&b), "spending_per_capita", Reduction::Final);
        assert!(card.delta.as_deref().is_some_and(|d| d.starts_with('\u{2212}')), "{:?}", card.delta);
        assert_eq!(card.verdict, Verdict::NoDirection);
        let card = card_data(&a, Some(&b), "uninsured_rate", Reduction::Final);
        assert_eq!(card.verdict, Verdict::Better);
        assert_eq!(card_data(&a, None, "uninsured_rate", Reduction::Final).delta, None);
        let (rows, cap, ticks) = diff_rows(&a, &[&b], Reduction::Final, "uninsured_rate");
        assert!(!rows.is_empty() && cap > 0.0 && !ticks.is_empty());
        assert!(rows.iter().any(|r| r.selected && r.key == "uninsured_rate"));
    }

    #[test]
    fn the_sections_draw_at_desktop_and_phone_widths() {
        let (a, b, c) = (set("a", 1, 100), set("b", 2, 60), set("c", 3, 140));
        let mut cmp = CompareState::default();
        for width in [1100.0, 360.0] {
            let ctx = egui::Context::default();
            let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, 2000.0))), ..Default::default() };
            let mut out = ctx.run_ui(input, |ui| {
                {
                    summary_card(ui, &a, &b, Reduction::Final);
                    for others in [vec![&b], vec![&b, &c]] {
                        let (rows, cap, ticks) = diff_rows(&a, &others, Reduction::Mean, "uninsured_rate");
                        diff_chart(ui, &rows, cap, &ticks, others.len() > 1, &a.name);
                    }
                    change_card(ui, &card_data(&a, Some(&b), "uninsured_rate", Reduction::Final), true);
                    change_card(ui, &card_data(&a, None, "uninsured_rate", Reduction::Final), false);
                    over_time(ui, &mut cmp, &a, &[&b], &[&a, &b]);
                    money_section(ui, &[&a, &b], Reduction::Final);
                    people_section(ui, &[&a, &b], &mut cmp);
                }
            });
            out.textures_delta.clear();
        }
    }
}
