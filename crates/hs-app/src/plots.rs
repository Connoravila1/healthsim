//! Plot helpers shared by the views: yearly series with p5 to p95 ribbons,
//! recession and shock shading, policy-change markers, and grouped bars.

use crate::analysis::{format_value, metric_info, year_label, ChartMarker, Fmt, ResultSet};
use crate::style::{narrow as style_narrow, pal, scenario_color, soft, regime_color};
use eframe::egui::{self, Align2};
use egui_plot::{Axis, Bar, BarChart, FilledArea, GridInput, GridMark, HLine, HoverPosition, Line, LineStyle, Plot, PlotPoint, Span, Text, VLine};
use hs_core::macroecon::Regime;
use hs_core::metrics::Summary;

/// One scenario's band over years.
#[derive(Clone, Debug)]
pub struct Band {
    /// Legend name.
    pub name: String,
    /// Line color.
    pub color: egui::Color32,
    /// Mean per year.
    pub mean: Vec<f64>,
    /// 5th percentile per year.
    pub p5: Vec<f64>,
    /// 95th percentile per year.
    pub p95: Vec<f64>,
}

impl Band {
    /// A band from summaries.
    pub fn from_summaries(name: &str, color: egui::Color32, s: &[Summary]) -> Band {
        Band {
            name: name.to_string(),
            color,
            mean: s.iter().map(|x| x.mean).collect(),
            p5: s.iter().map(|x| x.p5).collect(),
            p95: s.iter().map(|x| x.p95).collect(),
        }
    }
}

/// Background decoration of a time-series plot.
#[derive(Clone, Debug, Default)]
pub struct Decor {
    /// Per-year months in each regime (shading).
    pub regimes: Vec<[f64; 4]>,
    /// Vertical markers.
    pub markers: Vec<ChartMarker>,
    /// Calendar year of the first measured year, when known (axis labels).
    pub start_year: Option<i32>,
}

impl Decor {
    /// Decoration taken from the first set (the macro path is the same in every scenario with the same seed);
    /// markers from all sets, de-duplicated.
    pub fn from_sets(sets: &[&ResultSet], shading: bool, markers: bool) -> Decor {
        let mut d = Decor { start_year: sets.first().and_then(|s| s.meta.start_year), ..Decor::default() };
        if shading && let Some(s) = sets.first() {
            d.regimes = s.regime_months();
        }
        if markers {
            for s in sets {
                for m in s.markers() {
                    if !d.markers.iter().any(|x| (x.x - m.x).abs() < 1e-9 && x.label == m.label) {
                        d.markers.push(m);
                    }
                }
            }
        }
        d
    }
}

/// One shared legend row above a plot or a group of plots.
pub fn legend_row(ui: &mut egui::Ui, items: &[(String, egui::Color32)]) {
    let p = pal();
    ui.horizontal_wrapped(|ui| {
        for (name, c) in items {
            let (r, _) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), egui::Sense::hover());
            ui.painter().circle_filled(r.center(), 4.0, *c);
            ui.label(egui::RichText::new(name).size(12.0).color(p.muted));
            ui.add_space(8.0);
        }
    });
}

/// Year labels ("Year 1" ...) centred under each measured year; the axis spans `n` years.
fn year_axis(plot: Plot<'_>, n: usize, start_year: Option<i32>) -> Plot<'_> {
    let step = n.div_ceil(6).max(1);
    plot.include_x(0.0)
        .include_x(n as f64)
        .x_grid_spacer(move |_: GridInput| (0..n).step_by(step).map(|i| GridMark { value: i as f64 + 0.5, step_size: 1_000.0 }).collect())
        .x_axis_formatter(move |m, _| {
            let y = m.value - 0.5;
            if (y - y.round()).abs() < 1e-6 && y >= 0.0 { year_label(y.round() as i64, start_year) } else { String::new() }
        })
}

/// Draw bands over measured years (x = year + 0.5, each year spans `[y, y+1]`).
pub fn plot_bands(ui: &mut egui::Ui, id: &str, bands: &[Band], fmt: Fmt, decor: &Decor, height: f32, zero_line: bool) {
    let p = pal();
    type Hover = (String, Vec<f64>, Vec<f64>, Vec<f64>);
    let hover: Vec<Hover> = bands.iter().map(|b| (b.name.clone(), b.mean.clone(), b.p5.clone(), b.p95.clone())).collect();
    let ymax = bands.iter().flat_map(|b| b.p95.iter().chain(&b.mean)).copied().fold(f64::MIN, f64::max);
    let ymin = bands.iter().flat_map(|b| b.p5.iter().chain(&b.mean)).copied().fold(f64::MAX, f64::min);
    let n = bands.iter().map(|b| b.mean.len()).max().unwrap_or(0);
    let decor = decor.clone();
    let bands = bands.to_vec();
    if bands.len() > 1 {
        legend_row(ui, &bands.iter().map(|b| (b.name.clone(), b.color)).collect::<Vec<_>>());
    }
    year_axis(Plot::new(id.to_string()).height(height), n, decor.start_year)
        .show_background(false)
        .grid_color(p.border)
        .allow_scroll(false)
        .allow_drag(!style_narrow())
        .allow_zoom(!style_narrow())
        .allow_boxed_zoom(!style_narrow())
        .y_axis_min_width(46.0)
        .y_axis_formatter(move |m, _| format_value(fmt, m.value))
        .label_formatter(move |h| match h {
            HoverPosition::NearDataPoint { plot_name, position, index } if !plot_name.is_empty() => {
                let extra = hover.iter().find(|b| b.0 == *plot_name).and_then(|b| Some((b.2.get(*index)?, b.3.get(*index)?)));
                let range = extra.map(|(lo, hi)| format!("\np5 to p95: {} to {}", format_value(fmt, *lo), format_value(fmt, *hi))).unwrap_or_default();
                Some(format!("{plot_name}\nyear {}\nmean {}{range}", position.x.floor() as i64, format_value(fmt, position.y)))
            }
            _ => None,
        })
        .show(ui, move |pu| {
            for (y, months) in decor.regimes.iter().enumerate() {
                for r in [Regime::Recession, Regime::Crisis] {
                    let share = months[r.index()] / 12.0;
                    if share > 0.0
                        && let Some(c) = regime_color(r)
                    {
                        pu.add(Span::new("", y as f64..=(y + 1) as f64).axis(Axis::X).fill(soft(c, 0.07 + 0.25 * share as f32)).border_width(0.0));
                    }
                }
            }
            if zero_line {
                pu.hline(HLine::new("", 0.0).color(soft(p.faint, 0.8)).width(1.0).allow_hover(false));
            }
            for m in &decor.markers {
                let c = if m.policy { p.accent } else { p.warn };
                pu.vline(VLine::new("", m.x).color(c).width(1.2).style(LineStyle::dashed_loose()).allow_hover(false));
                if ymax.is_finite() && ymin.is_finite() {
                    pu.text(Text::new("", PlotPoint::new(m.x, ymax), format!(" {}", m.label)).color(c).anchor(Align2::LEFT_TOP).allow_hover(false));
                }
            }
            for b in &bands {
                let xs: Vec<f64> = (0..b.mean.len()).map(|i| i as f64 + 0.5).collect();
                if b.p5.len() == xs.len() && xs.len() > 1 {
                    pu.add(FilledArea::new("", &xs, &b.p5, &b.p95).fill_color(soft(b.color, 0.16)).stroke(egui::Stroke::NONE).allow_hover(false));
                }
                let pts: Vec<[f64; 2]> = xs.iter().zip(&b.mean).map(|(x, y)| [*x, *y]).collect();
                pu.line(Line::new(b.name.clone(), pts).color(b.color).width(2.2));
            }
        });
}

/// A metric over years for each set, with ribbons and the standard decoration.
#[allow(clippy::too_many_arguments)]
pub fn series_plot(ui: &mut egui::Ui, id: &str, sets: &[&ResultSet], key: &str, height: f32, shading: bool, markers: bool, ribbons: bool) {
    let info = metric_info(key);
    let bands: Vec<Band> = sets
        .iter()
        .filter_map(|s| {
            let sm = s.series(key)?;
            let mut b = Band::from_summaries(&s.name, scenario_color(s.color), sm);
            if !ribbons {
                b.p5 = vec![];
                b.p95 = vec![];
            }
            Some(b)
        })
        .collect();
    if bands.is_empty() {
        ui.label("No data for this metric in the selected results.");
        return;
    }
    plot_bands(ui, id, &bands, info.fmt, &Decor::from_sets(sets, shading, markers), height, false);
}

/// Categories on the x axis, one bar per series in each.
pub fn grouped_bars(ui: &mut egui::Ui, id: &str, categories: &[String], series: &[(String, egui::Color32, Vec<f64>)], fmt: Fmt, height: f32) {
    let p = pal();
    let cats = categories.to_vec();
    let n = series.len().max(1) as f64;
    let w = 0.8 / n;
    let series = series.to_vec();
    let cats2 = cats.clone();
    legend_row(ui, &series.iter().map(|(n, c, _)| (n.clone(), *c)).collect::<Vec<_>>());
    let step = categories.len().div_ceil(8).max(1);
    let count = categories.len();
    Plot::new(id.to_string())
        .height(height)
        .show_background(false)
        .grid_color(p.border)
        .allow_scroll(false)
        .allow_drag(!style_narrow())
        .allow_zoom(!style_narrow())
        .allow_boxed_zoom(!style_narrow())
        .y_axis_min_width(46.0)
        .include_x(-0.6)
        .include_x(count as f64 - 0.4)
        .x_grid_spacer(move |_: GridInput| (0..count).step_by(step).map(|i| GridMark { value: i as f64, step_size: 1_000.0 }).collect())
        .x_axis_formatter(move |m, _| {
            let i = m.value.round();
            if (m.value - i).abs() < 1e-6 && i >= 0.0 { cats.get(i as usize).cloned().unwrap_or_default() } else { String::new() }
        })
        .y_axis_formatter(move |m, _| format_value(fmt, m.value))
        .show(ui, move |pu| {
            for (si, (name, color, vals)) in series.iter().enumerate() {
                let off = (si as f64 - (n - 1.0) / 2.0) * w;
                let bars = vals
                    .iter()
                    .enumerate()
                    .map(|(i, v)| Bar::new(i as f64 + off, if v.is_finite() { *v } else { 0.0 }).width(w * 0.92).name(cats2.get(i).cloned().unwrap_or_default()).fill(soft(*color, 0.35)).stroke(egui::Stroke::new(1.0, *color)))
                    .collect();
                pu.bar_chart(BarChart::new(name.clone(), bars).color(*color).element_formatter(Box::new(move |b, _| format!("{}: {}", b.name, format_value(fmt, b.value)))));
            }
        });
}

/// Stacked bars per year: `parts` are `(name, color, per-year values)`, bottom first.
pub fn stacked_years(ui: &mut egui::Ui, id: &str, parts: &[(String, egui::Color32, Vec<f64>)], fmt: Fmt, height: f32, legend: bool, start_year: Option<i32>) {
    let p = pal();
    if legend {
        legend_row(ui, &parts.iter().map(|(n, c, _)| (n.clone(), *c)).collect::<Vec<_>>());
    }
    let n = parts.iter().map(|x| x.2.len()).max().unwrap_or(0);
    let parts = parts.to_vec();
    year_axis(Plot::new(id.to_string()).height(height), n, start_year)
        .show_background(false)
        .grid_color(p.border)
        .allow_scroll(false)
        .allow_drag(!style_narrow())
        .allow_zoom(!style_narrow())
        .allow_boxed_zoom(!style_narrow())
        .y_axis_min_width(46.0)
        .y_axis_formatter(move |m, _| format_value(fmt, m.value))
        .show(ui, move |pu| {
            let mut charts: Vec<BarChart> = Vec::new();
            for (name, color, vals) in &parts {
                let bars = vals.iter().enumerate().map(|(i, v)| Bar::new(i as f64 + 0.5, *v).width(0.7).name(year_label(i as i64, start_year)).fill(soft(*color, 0.4)).stroke(egui::Stroke::new(1.0, *color))).collect();
                let refs: Vec<&BarChart> = charts.iter().collect();
                let c = BarChart::new(name.clone(), bars).color(*color).element_formatter(Box::new(move |b, _| format!("{} ({}): {}", b.name, "this part", format_value(fmt, b.value)))).stack_on(&refs);
                charts.push(c);
            }
            for c in charts {
                pu.bar_chart(c);
            }
        });
}
