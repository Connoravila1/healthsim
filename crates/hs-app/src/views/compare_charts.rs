//! The painter-drawn charts of the Compare page: the difference chart, the range strip of a card,
//! and the stacked spending-by-payer bars. Flat fills, thin rules, direct labels.

use crate::compare_calc::{ratio_label, PayerShares, Verdict};
use crate::style::{self, pal, scenario_color, soft};
use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Sense, Shape, Stroke};

/// The colour of a verdict: green and red only when the change is clear and the metric has a better direction.
pub fn verdict_color(v: Verdict) -> Color32 {
    let p = pal();
    match v {
        Verdict::Better => p.good,
        Verdict::Worse => p.bad,
        Verdict::Noise | Verdict::NoDirection => p.faint,
    }
}

/// Text colour for a verdict (the muted grey rather than the faint bar grey).
pub fn verdict_text(v: Verdict) -> Color32 {
    match v {
        Verdict::Better | Verdict::Worse => verdict_color(v),
        Verdict::Noise | Verdict::NoDirection => pal().muted,
    }
}

/// One system's change in one row of the difference chart.
#[derive(Clone, Debug)]
pub struct DiffEntry {
    /// System name.
    pub name: String,
    /// Series colour of the system (used when several systems share the chart).
    pub color: Color32,
    /// log2 of compared over reference: mean, p5 and p95 (minus infinity when a range end reaches zero); `None` when no ratio exists.
    pub pos: Option<(f64, f64, f64)>,
    /// The average change as a percentage of the reference ("\u{2212}47%"), empty when undefined.
    pub pct_text: String,
    /// Better, worse or neither.
    pub verdict: Verdict,
    /// The change in the metric's own unit ("-$490", "-9.1 pts").
    pub text: String,
}

/// One headline metric in the difference chart.
#[derive(Clone, Debug)]
pub struct DiffRow {
    /// The metric key.
    pub key: String,
    /// Plain label.
    pub label: String,
    /// One entry per compared system.
    pub entries: Vec<DiffEntry>,
    /// The row drives the plot below.
    pub selected: bool,
    /// Hover text.
    pub tip: String,
}

fn font(size: f32) -> FontId {
    FontId::proportional(size)
}

/// A key to the colours of the bars: better, worse, and the grey for noise or no better direction.
pub fn verdict_legend(ui: &mut egui::Ui) {
    let p = pal();
    ui.horizontal_wrapped(|ui| {
        for (name, c) in [("Better", p.good), ("Worse", p.bad), ("Within noise, or no better direction", p.faint)] {
            swatch(ui, c);
            ui.label(egui::RichText::new(name).size(12.0).color(p.muted));
            ui.add_space(8.0);
        }
    });
}

/// A key of colour squares with names.
pub fn swatch_legend(ui: &mut egui::Ui, items: &[(String, Color32)]) {
    let p = pal();
    ui.horizontal_wrapped(|ui| {
        for (name, c) in items {
            swatch(ui, *c);
            ui.label(egui::RichText::new(name).size(12.0).color(p.muted));
            ui.add_space(8.0);
        }
    });
}

fn swatch(ui: &mut egui::Ui, c: Color32) {
    let (r, _) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), Sense::hover());
    ui.painter().rect_filled(r, 0.0, c);
}

/// A small triangle at `tip` pointing left or right: the bar or whisker runs off the axis.
fn clip_mark(painter: &egui::Painter, tip: Pos2, right: bool, color: Color32) {
    let s = if right { 1.0 } else { -1.0 };
    painter.add(Shape::convex_polygon(vec![tip, tip + egui::vec2(-6.0 * s, -4.0), tip + egui::vec2(-6.0 * s, 4.0)], color, Stroke::NONE));
}

/// The difference chart: one row per metric, a bar from zero to the average change with a whisker over the paired
/// 90% range (one system), or a dot and whisker per system in its series colour (several). The axis is the ratio of
/// compared to reference on a log scale: `cap` is its half-width in log2 units and `ticks` the ratios labelled. Returns the row clicked, if any.
pub fn diff_chart(ui: &mut egui::Ui, rows: &[DiffRow], cap: f64, ticks: &[f64], multi: bool, reference: &str) -> Option<usize> {
    if rows.is_empty() {
        return None;
    }
    let p = pal();
    let w = ui.available_width();
    let stacked = style::narrow() || w < 560.0;
    let lanes = if multi { rows[0].entries.len().max(1) } else { 1 };
    let (lane_h, gap) = if multi { (12.0, 5.0) } else { (16.0, 0.0) };
    let block = lanes as f32 * (lane_h + gap);
    let row_h = if stacked { 30.0 + block + 8.0 } else { (block + 18.0).max(46.0) };
    let axis_h = 44.0;
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, rows.len() as f32 * row_h + axis_h), Sense::click());
    let painter = ui.painter_at(rect);
    let (plot_l, plot_r) = if stacked {
        (rect.left() + 20.0, rect.right() - 20.0 - if multi { 46.0 } else { 0.0 })
    } else {
        let label_w = (w * 0.26).clamp(150.0, 230.0);
        (rect.left() + label_w + 8.0, rect.right() - if multi { 110.0 } else { 120.0 } - 12.0)
    };
    let (label_size, body_size) = if style::narrow() { (15.0, 12.5) } else { (13.5, 12.0) };
    let x_of = |v: f64| -> f32 { plot_l + ((v / cap).clamp(-1.0, 1.0) as f32 * 0.5 + 0.5) * (plot_r - plot_l) };
    let bottom = rect.top() + rows.len() as f32 * row_h;
    let marks: Vec<(f64, String)> = ticks.iter().rev().map(|t| (-t.log2(), ratio_label(*t, false))).chain([(0.0, "same".to_string())]).chain(ticks.iter().map(|t| (t.log2(), ratio_label(*t, true)))).collect();
    for (t, _) in &marks {
        let t = *t;
        painter.line_segment([Pos2::new(x_of(t), rect.top()), Pos2::new(x_of(t), bottom)], Stroke::new(1.0, p.border));
    }
    let hovered = resp.hover_pos().and_then(|h| (rect.contains(h) && h.y < bottom).then(|| ((h.y - rect.top()) / row_h) as usize));
    for (i, row) in rows.iter().enumerate() {
        let top = rect.top() + i as f32 * row_h;
        let row_rect = Rect::from_min_max(Pos2::new(rect.left(), top), Pos2::new(rect.right(), top + row_h));
        if row.selected {
            painter.rect_filled(row_rect, 0.0, p.sunken);
            painter.rect_filled(Rect::from_min_size(row_rect.left_top(), egui::vec2(3.0, row_h)), 0.0, p.accent);
        } else if hovered == Some(i) {
            painter.rect_filled(row_rect, 0.0, soft(p.sunken, 0.6));
        }
        painter.line_segment([row_rect.left_bottom(), row_rect.right_bottom()], Stroke::new(1.0, p.border));
        let first = &row.entries[0];
        let y0 = if stacked {
            painter.text(Pos2::new(rect.left() + 10.0, top + 5.0), Align2::LEFT_TOP, &row.label, font(label_size), p.text);
            if !multi {
                let pct = if w >= 420.0 && !first.pct_text.is_empty() { format!("  {}", first.pct_text) } else { String::new() };
                painter.text(Pos2::new(rect.right() - 8.0, top + 5.0), Align2::RIGHT_TOP, format!("{}{pct}", first.text), font(label_size), verdict_text(first.verdict));
            }
            top + 30.0
        } else {
            let g = painter.layout(row.label.clone(), font(label_size), p.text, plot_l - rect.left() - 18.0);
            painter.galley(Pos2::new(rect.left() + 12.0, top + (row_h - g.size().y) / 2.0), g, p.text);
            top + (row_h - block) / 2.0 + gap / 2.0
        };
        for (j, e) in row.entries.iter().enumerate() {
            let cy = y0 + j as f32 * (lane_h + gap) + lane_h / 2.0;
            match e.pos {
                Some((m, lo, hi)) => {
                    let (xz, xm) = (x_of(0.0), x_of(m));
                    let c = verdict_color(e.verdict);
                    let whisker = if multi { soft(e.color, 0.95) } else { soft(p.text, 0.85) };
                    if !multi {
                        let alpha = if matches!(e.verdict, Verdict::Better | Verdict::Worse) { 0.9 } else { 0.55 };
                        painter.rect_filled(Rect::from_min_max(Pos2::new(xz.min(xm), cy - lane_h / 2.0), Pos2::new(xz.max(xm), cy + lane_h / 2.0)), 0.0, soft(c, alpha));
                    }
                    let (xl, xh) = (x_of(lo), x_of(hi));
                    painter.line_segment([Pos2::new(xl, cy), Pos2::new(xh, cy)], Stroke::new(1.5, whisker));
                    for (v, x) in [(lo, xl), (hi, xh)] {
                        if v.abs() > cap {
                            clip_mark(&painter, Pos2::new(x, cy), v > 0.0, whisker);
                        } else {
                            painter.line_segment([Pos2::new(x, cy - 4.0), Pos2::new(x, cy + 4.0)], Stroke::new(1.5, whisker));
                        }
                    }
                    if multi {
                        let hollow = e.verdict == Verdict::Noise;
                        painter.circle(Pos2::new(xm, cy), 4.5, if hollow { p.surface } else { e.color }, Stroke::new(1.5, e.color));
                    }
                }
                None => {
                    painter.text(Pos2::new(plot_l + 6.0, cy), Align2::LEFT_CENTER, "no ratio: a value is zero", font(body_size), p.muted);
                }
            }
            if !stacked {
                let x = plot_r + 16.0;
                if multi {
                    painter.text(Pos2::new(x, cy), Align2::LEFT_CENTER, &e.text, font(body_size), verdict_text(e.verdict));
                } else {
                    painter.text(Pos2::new(x, cy - 7.0), Align2::LEFT_CENTER, &e.text, font(14.0), verdict_text(e.verdict));
                    if !e.pct_text.is_empty() {
                        painter.text(Pos2::new(x, cy + 8.0), Align2::LEFT_CENTER, &e.pct_text, font(11.5), p.muted);
                    }
                }
            } else if multi && !e.pct_text.is_empty() {
                painter.text(Pos2::new(rect.right() - 6.0, cy), Align2::RIGHT_CENTER, &e.pct_text, font(11.5), verdict_text(e.verdict));
            }
        }
    }
    // The zero line over the bars, then the axis labels.
    painter.line_segment([Pos2::new(x_of(0.0), rect.top()), Pos2::new(x_of(0.0), bottom + 4.0)], Stroke::new(1.5, p.faint));
    for (t, text) in &marks {
        painter.text(Pos2::new(x_of(*t), bottom + 6.0), Align2::CENTER_TOP, text, font(11.5), p.muted);
    }
    let (lo_word, hi_word) = if stacked { ("Lower".to_string(), "Higher".to_string()) } else { (format!("Lower than {reference}"), format!("Higher than {reference}")) };
    painter.text(Pos2::new(plot_l, bottom + 24.0), Align2::LEFT_TOP, lo_word, font(11.5), p.muted);
    painter.text(Pos2::new(plot_r, bottom + 24.0), Align2::RIGHT_TOP, hi_word, font(11.5), p.muted);
    if !rows.is_empty() && hovered.is_some() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let resp = match hovered.and_then(|i| rows.get(i)) {
        Some(r) => resp.on_hover_text(r.tip.clone()),
        None => resp,
    };
    if resp.clicked() {
        return resp.interact_pointer_pos().map(|pos| (((pos.y - rect.top()) / row_h) as usize).min(rows.len() - 1));
    }
    None
}

/// A strip showing where a 90% range lies around zero: a baseline, the zero tick, a whisker and a dot at the mean.
pub fn range_strip(ui: &mut egui::Ui, lo: f64, mean: f64, hi: f64, color: Color32) {
    let p = pal();
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 18.0), Sense::hover());
    let painter = ui.painter_at(rect);
    let (a, b) = (lo.min(0.0).min(mean), hi.max(0.0).max(mean));
    let (a, b) = if b - a < 1e-12 { (a - 1.0, b + 1.0) } else { (a, b) };
    let pad = (b - a) * 0.08;
    let (a, b) = (a - pad, b + pad);
    let x = |v: f64| rect.left() + 4.0 + ((v - a) / (b - a)) as f32 * (rect.width() - 8.0);
    let cy = rect.center().y;
    painter.line_segment([Pos2::new(rect.left() + 4.0, cy), Pos2::new(rect.right() - 4.0, cy)], Stroke::new(1.0, p.border));
    painter.line_segment([Pos2::new(x(0.0), rect.top() + 1.0), Pos2::new(x(0.0), rect.bottom() - 1.0)], Stroke::new(1.5, p.faint));
    painter.line_segment([Pos2::new(x(lo), cy), Pos2::new(x(hi), cy)], Stroke::new(2.0, color));
    painter.circle_filled(Pos2::new(x(mean), cy), 3.5, color);
}

/// The four payers and their colours, in stacking order.
pub fn payer_parts(s: &PayerShares) -> [(&'static str, f64, Color32); 4] {
    let p = pal();
    [
        ("Public programs", s.public, p.accent),
        ("Private insurance", s.private, scenario_color(5)),
        ("Out of pocket", s.out_of_pocket, scenario_color(2)),
        ("Charity and unpaid bills", s.other, p.faint),
    ]
}

/// One stacked horizontal bar per system on a shared scale, each part labelled in dollars when it fits.
pub fn payer_bars(ui: &mut egui::Ui, rows: &[(String, PayerShares)]) {
    let p = pal();
    let Some(max) = rows.iter().map(|r| r.1.total()).fold(None, |m: Option<f64>, t| Some(m.map_or(t, |x| x.max(t)))).filter(|m| *m > 0.0) else {
        style::caption(ui, "No spending by payer in these results.");
        return;
    };
    let legend: Vec<(String, Color32)> = payer_parts(&rows[0].1).iter().map(|(n, _, c)| (n.to_string(), *c)).collect();
    swatch_legend(ui, &legend);
    let w = ui.available_width();
    let stacked = style::narrow() || w < 520.0;
    let row_h = if stacked { 74.0 } else { 56.0 };
    let (rect, _) = ui.allocate_exact_size(egui::vec2(w, rows.len() as f32 * row_h), Sense::hover());
    let painter = ui.painter_at(rect);
    let (bar_l, bar_r) = if stacked { (rect.left() + 2.0, rect.right() - 2.0) } else { (rect.left() + (w * 0.2).clamp(110.0, 170.0), rect.right() - 72.0) };
    let ink = if style::is_dark() { Color32::from_rgb(20, 20, 20) } else { Color32::WHITE };
    let size = if style::narrow() { 14.5 } else { 13.0 };
    for (i, (name, s)) in rows.iter().enumerate() {
        let top = rect.top() + i as f32 * row_h;
        let bar_top = if stacked { top + 22.0 } else { top + 8.0 };
        let bar = Rect::from_min_size(Pos2::new(bar_l, bar_top), egui::vec2(bar_r - bar_l, 24.0));
        let total = format!("${}", crate::analysis::group_digits(s.total()));
        if stacked {
            painter.text(Pos2::new(rect.left() + 2.0, top + 2.0), Align2::LEFT_TOP, name, font(size), p.text);
            painter.text(Pos2::new(rect.right() - 2.0, top + 2.0), Align2::RIGHT_TOP, &total, font(size), p.text);
        } else {
            painter.text(Pos2::new(rect.left() + 2.0, bar.center().y), Align2::LEFT_CENTER, name, font(size), p.text);
        }
        let mut x = bar.left();
        for (_, v, c) in payer_parts(s) {
            let wd = (v / max) as f32 * bar.width();
            if wd <= 0.0 {
                continue;
            }
            let seg = Rect::from_min_size(Pos2::new(x, bar.top()), egui::vec2(wd, bar.height()));
            painter.rect_filled(seg, 0.0, c);
            if wd >= 50.0 {
                painter.text(seg.center(), Align2::CENTER_CENTER, format!("${}", crate::analysis::group_digits(v)), font(11.5), ink);
            }
            x += wd;
        }
        if !stacked {
            painter.text(Pos2::new(x + 8.0, bar.center().y), Align2::LEFT_CENTER, &total, font(size), p.text);
        }
        let budget = format!("Government spending ${} and health taxes ${} per person", crate::analysis::group_digits(s.government), crate::analysis::group_digits(s.taxes));
        painter.text(Pos2::new(bar_l, bar.bottom() + 4.0), Align2::LEFT_TOP, budget, font(11.5), p.muted);
    }
}
