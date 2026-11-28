//! Money: spending by payer, administration, government, premiums and wages, employers.

use super::{combo, empty_state};
use crate::analysis::{format_value, metric_info, Fmt, ResultSet};
use crate::app::App;
use crate::plots::{grouped_bars, legend_row, plot_bands, series_plot, stacked_years, Band, Decor};
use crate::style::{self, scenario_color};
use eframe::egui::{self, RichText};
use hs_core::employer::SizeBand;

/// Tabs of the money page.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum Tab {
    /// Spending by payer.
    #[default]
    Payers,
    /// Administrative cost.
    Admin,
    /// Government spending and taxes.
    Government,
    /// Premiums against wages.
    Wages,
    /// Employer-sponsored insurance.
    Employers,
}

/// View state of the money page.
#[derive(Default)]
pub struct MoneyState {
    tab: Tab,
}

const PAYERS: [(&str, &str); 5] = [
    ("Out of pocket", "spending_oop"),
    ("Private insurance", "spending_private_insurance"),
    ("Public programs", "spending_public"),
    ("Charity", "spending_charity"),
    ("Uncompensated", "spending_uncompensated"),
];

const ADMIN: [(&str, &str); 3] = [("Provider billing", "admin_provider_billing"), ("Insurer and payer", "admin_insurer"), ("Consumer time", "admin_consumer_time")];

fn means(s: &ResultSet, key: &str) -> Vec<f64> {
    s.series(key).map(|v| v.iter().map(|x| x.mean).collect()).unwrap_or_default()
}

fn grid2(ui: &mut egui::Ui, sel: &[&ResultSet], mut add: impl FnMut(&mut egui::Ui, &ResultSet)) {
    let nc = style::card_columns(ui, 2);
    for pair in sel.chunks(nc) {
        ui.columns(nc, |cols| {
            for (i, s) in pair.iter().enumerate() {
                style::card(&mut cols[i], |ui| {
                    ui.label(RichText::new(&s.name).size(16.0));
                    add(ui, s);
                });
            }
        });
        ui.add_space(8.0);
    }
}

impl App {
    /// The money page.
    pub fn money_page(&mut self, ui: &mut egui::Ui) {
        style::page_title(ui, "Money", "Who pays for care, what administration costs, what government spends and collects, and what employers do.");
        let App { sets, selected, money, .. } = self;
        let sel: Vec<&ResultSet> = sets.iter().filter(|s| selected.contains(&s.id)).collect();
        if sel.is_empty() {
            empty_state(ui, "Money needs result sets.");
            return;
        }
        ui.horizontal_wrapped(|ui| {
            for (t, l) in [(Tab::Payers, "Who pays"), (Tab::Admin, "Administration"), (Tab::Government, "Government"), (Tab::Wages, "Premiums and wages"), (Tab::Employers, "Employers")] {
                style::tab_value(ui, &mut money.tab, t, l);
                ui.add_space(12.0);
            }
        });
        ui.add_space(6.0);
        let decor = Decor::from_sets(&sel, true, true);
        egui::ScrollArea::vertical().id_salt("money-scroll").show(ui, |ui| match money.tab {
            Tab::Payers => {
                style::caption(ui, "Mean over runs, per measured year.");
                legend_row(ui, &PAYERS.iter().enumerate().map(|(i, (n, _))| (n.to_string(), scenario_color(i))).collect::<Vec<_>>());
                grid2(ui, &sel, |ui, s| {
                    let parts: Vec<_> = PAYERS.iter().enumerate().map(|(i, (n, k))| (n.to_string(), scenario_color(i), means(s, k))).collect();
                    stacked_years(ui, &format!("pay-{}", s.id), &parts, Fmt::Dollars, 250.0, false, s.meta.start_year);
                    let last = |k: &str| means(s, k).last().copied().unwrap_or(0.0);
                    let total = last("spending_total").max(1.0);
                    style::caption(ui, format!("Final year: {} total; public {:.0}%, private {:.0}%, out of pocket {:.0}%", format_value(Fmt::Dollars, total), last("spending_public") / total * 100.0, last("spending_private_insurance") / total * 100.0, last("spending_oop") / total * 100.0));
                });
                card_plot(ui, "Total spending ($ per year)", |ui| series_plot(ui, "pay-total", &sel, "spending_total", 240.0, true, true, true));
            }
            Tab::Admin => {
                style::caption(ui, "Administrative cost is counted in addition to the cost of care.");
                legend_row(ui, &ADMIN.iter().enumerate().map(|(i, (n, _))| (n.to_string(), scenario_color(i))).collect::<Vec<_>>());
                grid2(ui, &sel, |ui, s| {
                    let parts: Vec<_> = ADMIN.iter().enumerate().map(|(i, (n, k))| (n.to_string(), scenario_color(i), means(s, k))).collect();
                    stacked_years(ui, &format!("admin-{}", s.id), &parts, Fmt::Dollars, 230.0, false, s.meta.start_year);
                });
                card_plot(ui, "Administrative share of all cost (share of dollars)", |ui| series_plot(ui, "admin-share", &sel, "admin_share", 240.0, true, true, true));
                card_plot(ui, "Needs that went unmet (per 100,000 people per year)", |ui| series_plot(ui, "admin-forgone", &sel, "forgone.total.per_100k", 220.0, true, true, true));
            }
            Tab::Government => {
                let bands: Vec<Band> = sel
                    .iter()
                    .map(|s| {
                        let (g, t) = (means(s, "government_spending"), means(s, "health_taxes"));
                        let net: Vec<f64> = g.iter().zip(&t).map(|(a, b)| a - b).collect();
                        Band { name: s.name.clone(), color: scenario_color(s.color), mean: net, p5: vec![], p95: vec![] }
                    })
                    .collect();
                card_plot(ui, "Government health spending ($ per year)", |ui| series_plot(ui, "gov-spend", &sel, "government_spending", 240.0, true, true, true));
                card_plot(ui, "Taxes collected for health ($ per year)", |ui| series_plot(ui, "gov-tax", &sel, "health_taxes", 240.0, true, true, true));
                card_plot(ui, "Spending minus taxes ($ per year; above zero is a deficit)", |ui| plot_bands(ui, "gov-net", &bands, Fmt::Dollars, &decor, 220.0, true));
            }
            Tab::Wages => {
                card_plot(ui, "Premiums collected ($ per year)", |ui| series_plot(ui, "w-prem", &sel, "premiums_collected", 220.0, true, true, true));
                let ratio: Vec<Band> = sel
                    .iter()
                    .map(|s| {
                        let (h, w) = (means(s, "employer_health_cost_total"), means(s, "wages_total"));
                        let r: Vec<f64> = h.iter().zip(&w).map(|(a, b)| if *b > 0.0 { a / b } else { 0.0 }).collect();
                        Band { name: s.name.clone(), color: scenario_color(s.color), mean: r, p5: vec![], p95: vec![] }
                    })
                    .collect();
                card_plot(ui, "Employer health cost (share of wages)", |ui| plot_bands(ui, "w-ratio", &ratio, Fmt::Rate, &decor, 220.0, false));
                card_plot(ui, "Wages paid ($ per year)", |ui| series_plot(ui, "w-wages", &sel, "wages_total", 220.0, true, true, true));
                egui::CollapsingHeader::new("More wage measures").id_salt("money-more-wages").show(ui, |ui| {
                    card_plot(ui, "Worker premium contributions ($ per year)", |ui| series_plot(ui, "w-worker", &sel, "worker_premium_contributions", 220.0, true, true, true));
                    card_plot(ui, "Share of premium increases passed to wages (share)", |ui| series_plot(ui, "w-pass", &sel, "wage_pass_through_estimate", 220.0, true, true, true));
                });
            }
            Tab::Employers => {
                let cats: Vec<String> = SizeBand::ALL.iter().map(|b| format!("{} employees", b.label())).collect();
                let series: Vec<_> = sel
                    .iter()
                    .map(|s| {
                        let vals = SizeBand::ALL.iter().map(|b| s.series(&format!("esi_offer_rate.{}", b.label())).and_then(|v| v.last()).map(|x| x.mean).unwrap_or(f64::NAN)).collect();
                        (s.name.clone(), scenario_color(s.color), vals)
                    })
                    .collect();
                card_plot(ui, "Employers offering coverage, by size, final year (share of employers)", |ui| grouped_bars(ui, "emp-size", &cats, &series, Fmt::Rate, 240.0));
                egui::CollapsingHeader::new("More employer measures").id_salt("money-more-emp").show(ui, |ui| {
                    for (title, key) in [("Workers offered coverage (share of workers)", "esi_worker_offer_rate"), ("Self-funded share of offering employers (share)", "self_funded_share"), ("Job-locked workers (count)", "job_lock_workers"), ("Moves declined for coverage (count per year)", "job_lock_declined_moves"), ("People on COBRA (count)", "cobra_enrollees"), ("Employers dropping coverage (count per year)", "employers_dropping_coverage")] {
                        let _ = metric_info(key);
                        card_plot(ui, title, |ui| series_plot(ui, &format!("emp-{key}"), &sel, key, 200.0, true, true, true));
                    }
                });
            }
        });
        let _ = combo::<u8>;
    }
}

fn card_plot(ui: &mut egui::Ui, title: &str, add: impl FnOnce(&mut egui::Ui)) {
    style::card(ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.label(RichText::new(title).size(16.0));
        add(ui);
    });
    ui.add_space(8.0);
}
