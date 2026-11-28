//! All visual styling: palettes (dark by default, light on request), the type
//! scale, and the small widgets every view shares (cards, metric cards, chips,
//! section labels, the one primary button).
//!
//! Flat grey controls,
//! thin-bordered cards with 8px corners, small brand-blue section labels and
//! a single brand-blue action per view.

use eframe::egui::{self, Color32, FontId, RichText, TextStyle};
use std::sync::atomic::{AtomicBool, Ordering};

/// The accent blue (#1800AD).
pub const BRAND: Color32 = Color32::from_rgb(24, 0, 173);

static DARK: AtomicBool = AtomicBool::new(true);

/// Colors of one theme.
#[derive(Clone, Copy, Debug)]
pub struct Palette {
    /// Window background.
    pub canvas: Color32,
    /// Cards and panels.
    pub surface: Color32,
    /// Inputs, table stripes, sunken wells.
    pub sunken: Color32,
    /// Thin borders and grid lines.
    pub border: Color32,
    /// Body text.
    pub text: Color32,
    /// Secondary text.
    pub muted: Color32,
    /// Tertiary text and baselines.
    pub faint: Color32,
    /// Brand color used for values and section labels.
    pub accent: Color32,
    /// Tinted fill behind accent content.
    pub accent_soft: Color32,
    /// Fill of the primary button and selected rows.
    pub primary: Color32,
    /// Positive status.
    pub good: Color32,
    /// Caution status.
    pub warn: Color32,
    /// Negative status.
    pub bad: Color32,
}

/// The dark palette (default).
pub const DARK_PALETTE: Palette = Palette {
    canvas: Color32::from_rgb(20, 21, 27),
    surface: Color32::from_rgb(29, 31, 39),
    sunken: Color32::from_rgb(36, 38, 47),
    border: Color32::from_rgb(50, 53, 64),
    text: Color32::from_rgb(226, 228, 236),
    muted: Color32::from_rgb(158, 166, 184),
    faint: Color32::from_rgb(112, 120, 140),
    accent: Color32::from_rgb(150, 140, 255),
    accent_soft: Color32::from_rgb(36, 30, 84),
    primary: Color32::from_rgb(66, 50, 214),
    good: Color32::from_rgb(92, 201, 138),
    warn: Color32::from_rgb(240, 179, 86),
    bad: Color32::from_rgb(242, 122, 110),
};

/// The light palette.
pub const LIGHT_PALETTE: Palette = Palette {
    canvas: Color32::from_rgb(247, 248, 252),
    surface: Color32::WHITE,
    sunken: Color32::from_rgb(238, 240, 247),
    border: Color32::from_rgb(220, 220, 226),
    text: Color32::from_rgb(28, 30, 40),
    muted: Color32::from_rgb(95, 105, 124),
    faint: Color32::from_rgb(142, 154, 180),
    accent: BRAND,
    accent_soft: Color32::from_rgb(232, 229, 250),
    primary: BRAND,
    good: Color32::from_rgb(22, 112, 78),
    warn: Color32::from_rgb(148, 89, 0),
    bad: Color32::from_rgb(166, 35, 41),
};

/// `true` while the dark theme is active.
pub fn is_dark() -> bool {
    DARK.load(Ordering::Relaxed)
}

/// The active palette.
pub fn pal() -> Palette {
    if is_dark() { DARK_PALETTE } else { LIGHT_PALETTE }
}

/// Series colors per scenario, quiet on both themes: the first is a neutral grey
/// (the reference), then the accent, then desaturated hues.
const SERIES_DARK: [Color32; 6] = [
    Color32::from_rgb(146, 153, 172),
    Color32::from_rgb(150, 140, 255),
    Color32::from_rgb(104, 164, 156),
    Color32::from_rgb(194, 160, 112),
    Color32::from_rgb(176, 132, 156),
    Color32::from_rgb(124, 154, 196),
];
const SERIES_LIGHT: [Color32; 6] = [
    Color32::from_rgb(120, 128, 148),
    BRAND,
    Color32::from_rgb(58, 128, 118),
    Color32::from_rgb(168, 124, 66),
    Color32::from_rgb(146, 96, 124),
    Color32::from_rgb(84, 116, 168),
];

/// The color of the `i`-th scenario (stable across every view).
pub fn scenario_color(i: usize) -> Color32 {
    let t = if is_dark() { &SERIES_DARK } else { &SERIES_LIGHT };
    t[i % t.len()]
}

/// `c` with the given opacity (0..=1) on top of whatever is below.
pub fn soft(c: Color32, alpha: f32) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), (alpha.clamp(0.0, 1.0) * 255.0) as u8)
}

/// Apply the theme and type scale to the context.
pub fn configure(ctx: &egui::Context, dark: bool) {
    DARK.store(dark, Ordering::Relaxed);
    let p = pal();
    let theme = if dark { egui::Theme::Dark } else { egui::Theme::Light };
    ctx.set_theme(theme);
    let mut v = if dark { egui::Visuals::dark() } else { egui::Visuals::light() };
    v.panel_fill = p.canvas;
    v.window_fill = p.surface;
    v.window_stroke = egui::Stroke::new(1.0, p.border);
    v.extreme_bg_color = p.sunken;
    v.faint_bg_color = soft(p.sunken, 0.55);
    v.code_bg_color = p.sunken;
    v.hyperlink_color = p.accent;
    v.selection.bg_fill = p.primary;
    v.selection.stroke = egui::Stroke::new(1.0, Color32::WHITE);
    v.window_corner_radius = 8.0.into();
    v.menu_corner_radius = 6.0.into();
    v.override_text_color = Some(p.text);
    let grey = if dark { Color32::from_rgb(44, 47, 58) } else { Color32::from_rgb(232, 234, 241) };
    let grey_hover = if dark { Color32::from_rgb(56, 60, 74) } else { Color32::from_rgb(220, 223, 233) };
    let w = &mut v.widgets;
    w.noninteractive.bg_fill = p.surface;
    w.noninteractive.weak_bg_fill = p.surface;
    w.noninteractive.bg_stroke = egui::Stroke::new(1.0, p.border);
    w.noninteractive.fg_stroke = egui::Stroke::new(1.0, p.text);
    for (wv, fill) in [(&mut w.inactive, grey), (&mut w.hovered, grey_hover), (&mut w.active, grey_hover), (&mut w.open, grey)] {
        wv.bg_fill = fill;
        wv.weak_bg_fill = fill;
        wv.bg_stroke = egui::Stroke::NONE;
        wv.fg_stroke = egui::Stroke::new(1.0, p.text);
        wv.corner_radius = 6.0.into();
    }
    w.hovered.bg_stroke = egui::Stroke::new(1.0, p.accent);
    ctx.set_visuals_of(theme, v);
    ctx.style_mut_of(theme, |s| {
        s.spacing.item_spacing = egui::vec2(10.0, 8.0);
        s.spacing.button_padding = egui::vec2(12.0, 6.0);
        s.spacing.interact_size.y = 26.0;
        s.text_styles.insert(TextStyle::Body, FontId::proportional(13.5));
        s.text_styles.insert(TextStyle::Button, FontId::proportional(13.5));
        s.text_styles.insert(TextStyle::Heading, FontId::proportional(21.0));
        s.text_styles.insert(TextStyle::Small, FontId::proportional(11.5));
        s.text_styles.insert(TextStyle::Monospace, FontId::monospace(12.5));
    });
}

/// Small uppercase section label in the accent color.
pub fn section_label(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text.to_uppercase()).size(11.0).color(pal().accent));
}

/// Large light page title with a one-line description.
pub fn page_title(ui: &mut egui::Ui, title: &str, description: &str) {
    ui.add_space(8.0);
    ui.label(RichText::new(title).size(30.0));
    ui.label(RichText::new(description).color(pal().muted));
    ui.add_space(10.0);
}

/// A bordered card with an 8px radius.
pub fn card<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> egui::InnerResponse<R> {
    let p = pal();
    egui::Frame::new()
        .fill(p.surface)
        .stroke(egui::Stroke::new(1.0, p.border))
        .corner_radius(8.0)
        .inner_margin(egui::Margin::symmetric(14, 12))
        .show(ui, add)
}

/// A card holding a small uppercase label, one large value and one caption line.
/// The selected card has a thin accent bar on top. Returns the click response.
pub fn metric_card(ui: &mut egui::Ui, label: &str, value: &str, caption: &str, selected: bool) -> egui::Response {
    let p = pal();
    let out = egui::Frame::new()
        .fill(p.surface)
        .stroke(egui::Stroke::new(1.0, p.border))
        .corner_radius(8.0)
        .inner_margin(egui::Margin::symmetric(12, 12))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.set_min_height(96.0);
            ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                ui.label(RichText::new(label.to_uppercase()).size(11.0).color(p.muted));
                ui.label(RichText::new(value).size(26.0).color(p.accent));
                ui.label(RichText::new(caption).size(11.0).color(p.muted));
            });
        });
    if selected {
        let r = out.response.rect;
        ui.painter().rect_filled(egui::Rect::from_min_max(r.left_top() + egui::vec2(1.0, 0.0), egui::pos2(r.right() - 1.0, r.top() + 3.0)), 1.5, p.accent);
    }
    out.response.interact(egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// The one chip style: a grey outline with small caps, for real states only.
pub fn chip(ui: &mut egui::Ui, text: &str) -> egui::Response {
    let p = pal();
    let galley = ui.painter().layout_no_wrap(text.to_uppercase(), FontId::proportional(10.5), p.muted);
    let size = galley.size() + egui::vec2(14.0, 4.0);
    let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::hover());
    ui.painter().rect_stroke(rect, 10.0, egui::Stroke::new(1.0, p.faint), egui::StrokeKind::Inside);
    ui.painter().galley(rect.center() - galley.size() / 2.0, galley, p.muted);
    resp
}

/// A choice in a list or menu: the selected one is marked with a sunken fill, never the accent.
pub fn option(ui: &mut egui::Ui, selected: bool, text: impl Into<String>) -> egui::Response {
    let p = pal();
    let b = egui::Button::new(RichText::new(text.into()).color(p.text))
        .fill(if selected { p.sunken } else { Color32::TRANSPARENT })
        .stroke(if selected { egui::Stroke::new(1.0, p.border) } else { egui::Stroke::NONE })
        .min_size(egui::vec2(ui.available_width(), 0.0));
    ui.add(b)
}

/// [`option`] bound to a value.
pub fn option_value<T: PartialEq>(ui: &mut egui::Ui, current: &mut T, value: T, text: impl Into<String>) -> egui::Response {
    let r = option(ui, *current == value, text);
    if r.clicked() {
        *current = value;
    }
    r
}

/// A tab: plain text with an accent bar under the selected one.
pub fn tab_value<T: PartialEq>(ui: &mut egui::Ui, current: &mut T, value: T, text: &str) -> egui::Response {
    let p = pal();
    let selected = *current == value;
    let r = ui.add(egui::Label::new(RichText::new(text).size(14.5).color(if selected { p.text } else { p.muted })).sense(egui::Sense::click()));
    let r = r.on_hover_cursor(egui::CursorIcon::PointingHand);
    if selected {
        let y = r.rect.bottom() + 3.0;
        ui.painter().line_segment([egui::pos2(r.rect.left(), y), egui::pos2(r.rect.right(), y)], egui::Stroke::new(2.0, p.accent));
    }
    if r.clicked() {
        *current = value;
    }
    r
}

/// A label and its value, for inspector panels.
pub fn fact(ui: &mut egui::Ui, label: &str, value: impl Into<String>) {
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(label).size(12.5).color(pal().muted));
        ui.label(value.into());
    });
}

/// The view's single primary action.
pub fn primary_button(ui: &mut egui::Ui, text: &str) -> egui::Response {
    ui.add(
        egui::Button::new(RichText::new(text).color(Color32::WHITE).size(14.0))
            .fill(pal().primary)
            .corner_radius(8.0)
            .min_size(egui::vec2(0.0, 34.0)),
    )
}

/// A grey control button.
pub fn button(ui: &mut egui::Ui, text: &str) -> egui::Response {
    ui.add(egui::Button::new(text))
}

/// Text for a table cell: white on a selected (solid brand-blue) row.
pub fn cell_text(selected: bool, text: impl Into<String>) -> RichText {
    let t = RichText::new(text.into());
    if selected { t.color(Color32::WHITE) } else { t }
}

/// A muted caption label.
pub fn caption(ui: &mut egui::Ui, text: impl Into<String>) {
    ui.label(RichText::new(text.into()).size(11.5).color(pal().muted));
}

/// Color for an evidence grade chip.
pub fn evidence_color(e: hs_core::params::Evidence) -> Color32 {
    use hs_core::params::Evidence;
    let p = pal();
    match e {
        Evidence::Measured => p.good,
        Evidence::Estimated => p.warn,
        Evidence::Assumption => p.bad,
    }
}

/// Plot grid/axis colors are drawn by egui from the visuals; this is the
/// shading color of a macro regime (None for expansion).
pub fn regime_color(r: hs_core::macroecon::Regime) -> Option<Color32> {
    use hs_core::macroecon::Regime;
    let p = pal();
    match r {
        Regime::Expansion => None,
        Regime::Recession => Some(p.warn),
        Regime::Crisis => Some(p.bad),
        Regime::Recovery => Some(p.faint),
    }
}
