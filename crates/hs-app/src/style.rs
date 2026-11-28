//! All visual styling: palettes (dark by default, light on request), the type
//! scale, and the small widgets every view shares (cards, metric cards, chips,
//! section labels, the one primary button).
//!
//! Flat neutral-grey controls, thin-bordered square-cornered cards, small accent
//! section labels and a single accent action per view. On a narrow window
//! (a phone) the same widgets get larger text and touch-sized controls; see [`narrow`].

use eframe::egui::{self, Color32, FontId, RichText, TextStyle};
use std::sync::atomic::{AtomicBool, Ordering};

/// The accent of the light theme, a deep teal (#1E645C).
pub const BRAND: Color32 = Color32::from_rgb(30, 100, 92);

/// Windows narrower than this many logical pixels get the phone layout.
pub const NARROW_BELOW: f32 = 760.0;

static DARK: AtomicBool = AtomicBool::new(true);
static NARROW: AtomicBool = AtomicBool::new(false);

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
    canvas: Color32::from_rgb(24, 24, 24),
    surface: Color32::from_rgb(32, 32, 32),
    sunken: Color32::from_rgb(40, 40, 40),
    border: Color32::from_rgb(58, 58, 58),
    text: Color32::from_rgb(228, 228, 228),
    muted: Color32::from_rgb(162, 162, 162),
    faint: Color32::from_rgb(118, 118, 118),
    accent: Color32::from_rgb(122, 178, 168),
    accent_soft: Color32::from_rgb(30, 46, 43),
    primary: Color32::from_rgb(40, 104, 96),
    good: Color32::from_rgb(138, 196, 104),
    warn: Color32::from_rgb(240, 179, 86),
    bad: Color32::from_rgb(242, 122, 110),
};

/// The light palette.
pub const LIGHT_PALETTE: Palette = Palette {
    canvas: Color32::from_rgb(246, 246, 245),
    surface: Color32::WHITE,
    sunken: Color32::from_rgb(237, 237, 236),
    border: Color32::from_rgb(214, 214, 212),
    text: Color32::from_rgb(28, 28, 28),
    muted: Color32::from_rgb(96, 96, 96),
    faint: Color32::from_rgb(140, 140, 140),
    accent: BRAND,
    accent_soft: Color32::from_rgb(224, 236, 233),
    primary: BRAND,
    good: Color32::from_rgb(44, 108, 40),
    warn: Color32::from_rgb(148, 89, 0),
    bad: Color32::from_rgb(166, 35, 41),
};

/// `true` while the phone layout is active (the window is narrower than [`NARROW_BELOW`]).
pub fn narrow() -> bool {
    NARROW.load(Ordering::Relaxed)
}

/// Switch between the desktop and phone layouts from the window width; re-applies the type scale when it changes.
pub fn set_width(ctx: &egui::Context, width: f32) {
    let now = width < NARROW_BELOW;
    if NARROW.swap(now, Ordering::Relaxed) != now {
        configure(ctx, is_dark());
    }
}

/// `w` on the desktop, at most 190 px on a phone: the width to give a text field.
pub fn field_w(w: f32) -> f32 {
    if narrow() { w.min(190.0) } else { w }
}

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
    Color32::from_rgb(152, 152, 152),
    Color32::from_rgb(122, 178, 168),
    Color32::from_rgb(208, 164, 90),
    Color32::from_rgb(192, 126, 148),
    Color32::from_rgb(160, 178, 102),
    Color32::from_rgb(122, 154, 184),
];
const SERIES_LIGHT: [Color32; 6] = [
    Color32::from_rgb(118, 118, 118),
    BRAND,
    Color32::from_rgb(168, 118, 40),
    Color32::from_rgb(160, 84, 114),
    Color32::from_rgb(106, 128, 40),
    Color32::from_rgb(72, 110, 150),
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
    v.window_corner_radius = 0.0.into();
    v.menu_corner_radius = 0.0.into();
    v.popup_shadow = egui::Shadow::NONE;
    v.handle_shape = egui::style::HandleShape::Rect { aspect_ratio: 0.5 };
    v.window_shadow = egui::Shadow::NONE;
    v.override_text_color = Some(p.text);
    let grey = if dark { Color32::from_rgb(46, 46, 46) } else { Color32::from_rgb(232, 232, 231) };
    let grey_hover = if dark { Color32::from_rgb(60, 60, 60) } else { Color32::from_rgb(220, 220, 218) };
    let w = &mut v.widgets;
    w.noninteractive.corner_radius = 0.0.into();
    w.noninteractive.bg_fill = p.surface;
    w.noninteractive.weak_bg_fill = p.surface;
    w.noninteractive.bg_stroke = egui::Stroke::new(1.0, p.border);
    w.noninteractive.fg_stroke = egui::Stroke::new(1.0, p.text);
    for (wv, fill) in [(&mut w.inactive, grey), (&mut w.hovered, grey_hover), (&mut w.active, grey_hover), (&mut w.open, grey)] {
        wv.bg_fill = fill;
        wv.weak_bg_fill = fill;
        wv.bg_stroke = egui::Stroke::NONE;
        wv.fg_stroke = egui::Stroke::new(1.0, p.text);
        wv.corner_radius = 0.0.into();
    }
    w.hovered.bg_stroke = egui::Stroke::new(1.0, p.accent);
    ctx.set_visuals_of(theme, v);
    let phone = narrow();
    ctx.style_mut_of(theme, |s| {
        // Touch targets are at least 40 px tall on a phone.
        s.spacing.item_spacing = if phone { egui::vec2(10.0, 10.0) } else { egui::vec2(10.0, 8.0) };
        s.spacing.button_padding = if phone { egui::vec2(14.0, 10.0) } else { egui::vec2(12.0, 6.0) };
        s.spacing.interact_size.y = if phone { 40.0 } else { 26.0 };
        s.spacing.icon_width = if phone { 22.0 } else { 14.0 };
        s.spacing.icon_width_inner = if phone { 12.0 } else { 8.0 };
        s.spacing.slider_width = if phone { 140.0 } else { 100.0 };
        s.spacing.scroll.bar_width = if phone { 10.0 } else { 8.0 };
        // On a phone the bar takes its own space, so content is never drawn under it.
        s.spacing.scroll.floating = !phone;
        let (body, small) = if phone { (15.5, 13.0) } else { (13.5, 11.5) };
        s.text_styles.insert(TextStyle::Body, FontId::proportional(body));
        s.text_styles.insert(TextStyle::Button, FontId::proportional(body));
        s.text_styles.insert(TextStyle::Heading, FontId::proportional(if phone { 22.0 } else { 21.0 }));
        s.text_styles.insert(TextStyle::Small, FontId::proportional(small));
        s.text_styles.insert(TextStyle::Monospace, FontId::monospace(if phone { 14.0 } else { 12.5 }));
    });
}

/// Small uppercase section label in the accent color.
pub fn section_label(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text.to_uppercase()).size(if narrow() { 12.5 } else { 11.0 }).color(pal().accent));
}

/// How many equal columns of cards fit: `wide` on the desktop; on a phone two when there is room, else one.
pub fn card_columns(ui: &egui::Ui, wide: usize) -> usize {
    if !narrow() {
        wide
    } else if ui.available_width() >= 520.0 {
        2.min(wide)
    } else {
        1
    }
}

/// Run `add` as is on the desktop; on a phone put it in a sideways-scrolling area at least `min_w` wide,
/// so a table keeps its columns and is dragged instead of clipped.
pub fn hscroll<R>(ui: &mut egui::Ui, id: &str, min_w: f32, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    if !narrow() {
        return add(ui);
    }
    let outer = ui.available_width();
    egui::ScrollArea::horizontal()
        .id_salt(id.to_string())
        .auto_shrink([false, true])
        .show(ui, |ui| {
            ui.set_width(outer.max(min_w));
            add(ui)
        })
        .inner
}

/// Large light page title with a one-line description.
pub fn page_title(ui: &mut egui::Ui, title: &str, description: &str) {
    ui.add_space(8.0);
    ui.label(RichText::new(title).size(if narrow() { 24.0 } else { 30.0 }));
    ui.label(RichText::new(description).color(pal().muted));
    ui.add_space(10.0);
}

/// A bordered, square-cornered card.
pub fn card<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> egui::InnerResponse<R> {
    let p = pal();
    egui::Frame::new()
        .fill(p.surface)
        .stroke(egui::Stroke::new(1.0, p.border))
        .corner_radius(0.0)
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
        .corner_radius(0.0)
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
        ui.painter().rect_filled(egui::Rect::from_min_max(r.left_top() + egui::vec2(1.0, 0.0), egui::pos2(r.right() - 1.0, r.top() + 3.0)), 0.0, p.accent);
    }
    out.response.interact(egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// The one chip style: a grey outline with small caps, for real states only.
pub fn chip(ui: &mut egui::Ui, text: &str) -> egui::Response {
    let p = pal();
    let galley = ui.painter().layout_no_wrap(text.to_uppercase(), FontId::proportional(10.5), p.muted);
    let size = galley.size() + egui::vec2(14.0, 4.0);
    let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::hover());
    ui.painter().rect_stroke(rect, 0.0, egui::Stroke::new(1.0, p.faint), egui::StrokeKind::Inside);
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

/// A tab: plain text with an accent bar under the selected one (a 40 px tall target on a phone).
pub fn tab_value<T: PartialEq>(ui: &mut egui::Ui, current: &mut T, value: T, text: &str) -> egui::Response {
    let p = pal();
    let selected = *current == value;
    let color = if selected { p.text } else { p.muted };
    let r = if narrow() {
        let galley = ui.painter().layout_no_wrap(text.to_string(), FontId::proportional(15.5), color);
        let (rect, r) = ui.allocate_exact_size(egui::vec2(galley.size().x + 8.0, 40.0), egui::Sense::click());
        ui.painter().galley(egui::pos2(rect.left() + 4.0, rect.center().y - galley.size().y / 2.0), galley, color);
        r
    } else {
        ui.add(egui::Label::new(RichText::new(text).size(14.5).color(color)).sense(egui::Sense::click()))
    };
    let r = r.on_hover_cursor(egui::CursorIcon::PointingHand);
    if selected {
        let y = if narrow() { r.rect.bottom() - 2.0 } else { r.rect.bottom() + 3.0 };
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
            .corner_radius(0.0)
            .min_size(egui::vec2(0.0, if narrow() { 42.0 } else { 34.0 })),
    )
}

/// A grey control button.
pub fn button(ui: &mut egui::Ui, text: &str) -> egui::Response {
    ui.add(egui::Button::new(text))
}

/// Text for a table cell: white on a selected (solid accent) row.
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

#[cfg(test)]
mod tests {
    use super::*;

    fn spread(c: Color32) -> u8 {
        let v = [c.r(), c.g(), c.b()];
        v.iter().max().unwrap_or(&0) - v.iter().min().unwrap_or(&0)
    }

    #[test]
    fn the_greys_of_both_palettes_have_no_colour_cast() {
        for p in [DARK_PALETTE, LIGHT_PALETTE] {
            for c in [p.canvas, p.surface, p.sunken, p.border, p.text, p.muted, p.faint] {
                assert!(spread(c) <= 3, "{c:?} is tinted");
            }
        }
    }

    #[test]
    fn the_series_are_distinct_and_the_first_is_grey() {
        for t in [&SERIES_DARK, &SERIES_LIGHT] {
            assert!(spread(t[0]) <= 3);
            for i in 0..t.len() {
                for j in i + 1..t.len() {
                    assert_ne!(t[i], t[j]);
                }
            }
        }
    }

    #[test]
    fn a_narrow_window_switches_to_the_phone_layout_and_larger_controls() {
        let ctx = egui::Context::default();
        set_width(&ctx, 390.0);
        assert!(narrow());
        assert!(ctx.style_of(egui::Theme::Dark).spacing.interact_size.y >= 40.0);
        set_width(&ctx, 1400.0);
        assert!(!narrow());
        assert!(ctx.style_of(egui::Theme::Dark).spacing.interact_size.y < 40.0);
        assert_eq!(field_w(320.0), 320.0);
    }

    #[test]
    fn every_widget_corner_is_square() {
        let ctx = egui::Context::default();
        configure(&ctx, true);
        let v = ctx.style_of(egui::Theme::Dark).visuals.clone();
        let w = &v.widgets;
        for wv in [&w.noninteractive, &w.inactive, &w.hovered, &w.active, &w.open] {
            assert_eq!(wv.corner_radius, egui::CornerRadius::ZERO);
        }
        assert_eq!(v.window_corner_radius, egui::CornerRadius::ZERO);
        assert_eq!(v.menu_corner_radius, egui::CornerRadius::ZERO);
    }
}
