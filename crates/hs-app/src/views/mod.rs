//! The pages of the app. Each page is an `impl App` block plus its view state.

pub mod assumptions;
pub mod compare;
pub mod compare_charts;
pub mod explore;
pub mod left_behind;
pub mod lives;
pub mod market;
pub mod money;
pub mod runs;
pub mod scenario;

use crate::analysis::ResultSet;
use crate::style::{self, pal};
use eframe::egui::{self, RichText};

/// The scenario name as plain text; colors appear only in plot legends.
pub fn set_label(ui: &mut egui::Ui, s: &ResultSet) {
    ui.label(&s.name);
}

/// Shown on a results page when nothing is selected.
pub fn empty_state(ui: &mut egui::Ui, what: &str) {
    style::card(ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.label(RichText::new("No results selected").size(18.0));
        ui.label(RichText::new(format!("{what} Run a scenario (Ctrl+R) or open saved results (Ctrl+O), then tick the results in the left panel.")).color(pal().muted));
    });
}

/// A combo box over `(value, label)` options.
pub fn combo<T: PartialEq + Clone>(ui: &mut egui::Ui, id: &str, current: &mut T, options: &[(T, &str)]) -> bool {
    let text = options.iter().find(|(v, _)| v == current).map(|(_, l)| *l).unwrap_or("?");
    let mut changed = false;
    egui::ComboBox::from_id_salt(id.to_string()).selected_text(text).show_ui(ui, |ui| {
        for (v, l) in options {
            if style::option(ui, v == current, *l).clicked() && v != current {
                *current = v.clone();
                changed = true;
            }
        }
    });
    changed
}
