//! Scenario builder: base scenarios, the full policy form, policy timeline,
//! macro spec and shocks, deciders, parameter overrides, save as TOML.

use crate::app::{presets, App};
use crate::scenario_edit::{
    changes_from_current_us, decider_from_name, decider_name, model_label, new_shock, shock_name, ScenarioDraft, DECIDER_NAMES,
    SHOCK_NAMES,
};
use crate::style::{self, pal};
use eframe::egui::{self, RichText};
use hs_core::macroecon::{InsurerSelector, MacroMode, MacroState, ShockKind, StochasticParams};
use hs_core::params::ParamSet;
use hs_core::policy::{
    AdvisorFeeRules, AiLicensing, CobraRules, Deductible, EmployerMandate, LicensingReciprocity, NpScope, Policy, PublicCoverage,
    RateSetting, RatingRule, SafetyNet,
};
use hs_core::scenario::{ActorKind, DeciderKind};
use hs_core::units::{Money, Month};

/// View state of the scenario page.
#[derive(Default)]
pub struct EditorState {
    /// Regime being edited (0 = initial).
    pub stage: usize,
    new_month: u32,
    new_label: String,
    param_query: String,
    new_shock: usize,
    show_toml: bool,
    override_error: Option<String>,
}

impl App {
    /// The scenario page.
    pub fn scenario_page(&mut self, ui: &mut egui::Ui) {
        style::page_title(ui, "Scenario", "Start from a base scenario, change the rules, and run it.");
        if style::narrow() {
            // One column: the base scenarios fold away above the editor, and the page scrolls as a whole.
            egui::ScrollArea::vertical().id_salt("scenario-narrow").show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                egui::CollapsingHeader::new("Base scenarios and starting points").id_salt("bases-narrow").show(ui, |ui| self.base_list(ui));
                ui.add_space(6.0);
                self.editor(ui);
                ui.add_space(20.0);
            });
            return;
        }
        let size = ui.available_size();
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(egui::vec2(250.0, size.y - 4.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                egui::ScrollArea::vertical().id_salt("bases").show(ui, |ui| self.base_list(ui));
            });
            ui.allocate_ui_with_layout(egui::vec2(ui.available_width() - 20.0, size.y - 4.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                egui::ScrollArea::vertical().id_salt("editor").show(ui, |ui| self.editor(ui));
            });
        });
    }

    fn base_list(&mut self, ui: &mut egui::Ui) {
        let p = pal();
        style::section_label(ui, "Scenario files");
        let mut load = None;
        for f in &self.scenario_files {
            let stem = f.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            let sel = self.draft_path.as_ref() == Some(f);
            if style::option(ui, sel, crate::analysis::human_name(&stem)).on_hover_text(f.display().to_string()).clicked() {
                load = Some(f.clone());
            }
        }
        if self.scenario_files.is_empty() {
            style::caption(ui, "No files in scenarios/.");
        }
        ui.add_space(10.0);
        style::section_label(ui, "Starting points");
        let mut preset = None;
        for (name, desc, policy) in presets() {
            if ui.add_sized([ui.available_width(), if style::narrow() { 42.0 } else { 28.0 }], egui::Button::new(name)).on_hover_text(desc).clicked() {
                preset = Some((name, desc, policy));
            }
        }
        ui.add_space(8.0);
        ui.label(RichText::new("Choosing one replaces the scenario being edited.").size(11.5).color(p.muted));
        if let Some(path) = load {
            match crate::io::read_scenario(&path) {
                Ok(s) => {
                    self.draft = ScenarioDraft::from_scenario(&s);
                    crate::web::start_small(&mut self.draft.scenario);
                    self.draft_path = Some(path.clone());
                    self.ed.stage = 0;
                    self.status = (false, format!("Loaded {}", path.display()));
                }
                Err(e) => self.status = (true, e.to_string()),
            }
        }
        if let Some((name, desc, policy)) = preset {
            self.draft = ScenarioDraft::with_policy(&name.to_lowercase().replace([' ', ',', '-'], "_"), desc, policy);
            crate::web::start_small(&mut self.draft.scenario);
            self.draft_path = None;
            self.ed.stage = 0;
        }
    }

    fn editor(&mut self, ui: &mut egui::Ui) {
        let App { draft, ed, params, params_error, status, .. } = self;
        card_section(ui, "Basics", "Size, horizon and seed", true, |ui| basics(ui, draft));
        card_section(ui, "Policy", "Rules in force, and when they change", true, |ui| policy_section(ui, draft, ed));
        card_section(ui, "Macro conditions and shocks", "Exogenous economy; the same in every scenario with the same seed", false, |ui| macro_section(ui, draft, ed));
        card_section(ui, "Deciders", "Which decision module drives each kind of actor", false, |ui| deciders_section(ui, draft));
        card_section(ui, "Parameter overrides", "Replace a default assumption; ranges and evidence shown", false, |ui| overrides_section(ui, draft, ed, params, params_error.as_deref()));
        card_section(ui, "Check and save", "", true, |ui| {
            let problems = draft.problems();
            if problems.is_empty() {
                ui.label(RichText::new("Ready to run.").color(pal().good));
            }
            for m in &problems {
                ui.label(RichText::new(m).color(pal().bad));
            }
            ui.horizontal_wrapped(|ui| {
                if style::button(ui, "Copy TOML").clicked() {
                    match draft.to_toml() {
                        Ok(t) => {
                            ui.ctx().copy_text(t);
                            *status = (false, "Scenario TOML copied.".into());
                        }
                        Err(p) => *status = (true, p.join("; ")),
                    }
                }
                ui.checkbox(&mut ed.show_toml, "Preview TOML");
                style::caption(ui, "Save with Ctrl+S; run with Ctrl+R.");
            });
            if ed.show_toml {
                let text = draft.to_toml().unwrap_or_else(|p| p.join("\n"));
                egui::ScrollArea::vertical().max_height(240.0).show(ui, |ui| ui.add(egui::Label::new(RichText::new(text).monospace().size(12.0)).selectable(true)));
            }
        });
    }
}

/// A card with a small-caps title; collapsible.
fn card_section(ui: &mut egui::Ui, title: &str, subtitle: &str, open: bool, add: impl FnOnce(&mut egui::Ui)) {
    style::card(ui, |ui| {
        ui.set_min_width(ui.available_width());
        egui::CollapsingHeader::new(RichText::new(title.to_uppercase()).size(11.5).color(pal().accent)).id_salt(title).default_open(open).show(ui, |ui| {
            if !subtitle.is_empty() {
                style::caption(ui, subtitle);
            }
            add(ui);
        });
    });
    ui.add_space(8.0);
}

fn grid(ui: &mut egui::Ui, id: &str, add: impl FnOnce(&mut egui::Ui)) {
    egui::Grid::new(id.to_string()).num_columns(2).spacing([16.0, 8.0]).min_col_width(if style::narrow() { 110.0 } else { 210.0 }).show(ui, add);
}

fn money_drag(ui: &mut egui::Ui, m: &mut Money) {
    let mut v = m.dollars();
    if ui.add(egui::DragValue::new(&mut v).speed(25.0).prefix("$").range(0.0..=1.0e9)).changed() {
        *m = Money::from_dollars(v);
    }
}

fn frac(ui: &mut egui::Ui, v: &mut f32) {
    ui.add(egui::Slider::new(v, 0.0..=1.0).fixed_decimals(2));
}

fn pick(ui: &mut egui::Ui, id: &str, labels: &[&str], idx: usize) -> Option<usize> {
    let mut out = None;
    egui::ComboBox::from_id_salt(id.to_string()).selected_text(labels.get(idx).copied().unwrap_or("?")).show_ui(ui, |ui| {
        for (i, l) in labels.iter().enumerate() {
            if style::option(ui, i == idx, *l).clicked() && i != idx {
                out = Some(i);
            }
        }
    });
    out
}

fn basics(ui: &mut egui::Ui, d: &mut ScenarioDraft) {
    let s = &mut d.scenario;
    grid(ui, "basics", |ui| {
        ui.label("Name");
        ui.add(egui::TextEdit::singleline(&mut s.name).desired_width(style::field_w(320.0)));
        ui.end_row();
        ui.label("Description");
        ui.add(egui::TextEdit::multiline(&mut s.description).desired_rows(2).desired_width(style::field_w(420.0)));
        ui.end_row();
        ui.label("Seed").on_hover_text("Scenarios with the same seed see the same illnesses for the same people");
        ui.add(egui::DragValue::new(&mut s.seed).speed(1.0));
        ui.end_row();
        ui.label("Population").on_hover_text(if crate::web::IS_WEB { "The web version simulates up to 10,000 people; the desktop app has no cap" } else { "People simulated in each run" });
        ui.add(egui::DragValue::new(&mut s.population_size).speed(500.0).range(100..=crate::web::people_limit()));
        ui.end_row();
        ui.label("Measured years");
        ui.add(egui::DragValue::new(&mut s.years).range(1..=100));
        ui.end_row();
        ui.label("Warm-up years");
        ui.add(egui::DragValue::new(&mut s.warmup_years).range(0..=50));
        ui.end_row();
        ui.label("Runs").on_hover_text("Monte-Carlo runs; results are reported as ranges");
        ui.add(egui::DragValue::new(&mut s.runs).range(1..=crate::web::runs_limit()));
        ui.end_row();
        ui.label("Regions");
        ui.add(egui::DragValue::new(&mut s.regions).range(1..=100));
        ui.end_row();
        ui.label("Life histories sampled");
        ui.add(egui::DragValue::new(&mut s.life_history_sample).range(0..=10_000));
        ui.end_row();
    });
}

fn policy_section(ui: &mut egui::Ui, d: &mut ScenarioDraft, ed: &mut EditorState) {
    let p = pal();
    ed.stage = ed.stage.min(d.stages.len() - 1);
    let warm = d.scenario.warmup_years * 12;
    let total = (d.scenario.warmup_years + d.scenario.years) * 12;
    // Timeline bar.
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width().min(760.0), 34.0), egui::Sense::hover());
    let x_of = |m: u32| rect.left() + rect.width() * (m as f32 / total.max(1) as f32).min(1.0);
    let painter = ui.painter();
    painter.rect_filled(rect, 0.0, p.sunken);
    painter.rect_filled(egui::Rect::from_min_max(rect.min, egui::pos2(x_of(warm), rect.bottom())), 0.0, style::soft(p.faint, 0.25));
    painter.text(rect.left_top() + egui::vec2(6.0, 2.0), egui::Align2::LEFT_TOP, "warm-up", egui::FontId::proportional(10.5), p.muted);
    for (i, s) in d.stages.iter().enumerate() {
        let x = x_of(s.month);
        let c = if i == ed.stage { p.accent } else { p.muted };
        painter.line_segment([egui::pos2(x, rect.top()), egui::pos2(x, rect.bottom())], egui::Stroke::new(if i == ed.stage { 2.5 } else { 1.5 }, c));
        let label = if i == 0 { "initial".to_string() } else if s.label.is_empty() { format!("change {i}") } else { s.label.clone() };
        painter.text(egui::pos2(x + 4.0, rect.bottom() - 2.0), egui::Align2::LEFT_BOTTOM, label, egui::FontId::proportional(11.5), c);
    }
    ui.add_space(4.0);
    // Stage chooser.
    ui.horizontal_wrapped(|ui| {
        for (i, s) in d.stages.iter().enumerate() {
            let text = if i == 0 { "Initial policy".to_string() } else { format!("Month {}: {}", s.month, if s.label.is_empty() { "change" } else { &s.label }) };
            style::tab_value(ui, &mut ed.stage, i, &text);
            ui.add_space(8.0);
        }
    });
    ui.horizontal_wrapped(|ui| {
        if ed.new_month == 0 {
            ed.new_month = warm + d.scenario.years * 6;
        }
        ui.label("Add a regime change at month");
        ui.add(egui::DragValue::new(&mut ed.new_month).range(1..=total.saturating_sub(1).max(1)));
        style::caption(ui, format!("({})", crate::analysis::date_label(ed.new_month as i64 - warm as i64, crate::io::scenario_start_year(&d.scenario))));
        ui.add(egui::TextEdit::singleline(&mut ed.new_label).hint_text("label, e.g. switch to single payer").desired_width(style::field_w(240.0)));
        if style::button(ui, "Add change").clicked() {
            let label = if ed.new_label.trim().is_empty() { "policy change".to_string() } else { ed.new_label.trim().to_string() };
            ed.stage = d.add_change(ed.new_month, &label);
            ed.new_label.clear();
        }
    });
    ui.add_space(6.0);
    if ed.stage > 0 {
        let i = ed.stage;
        ui.horizontal_wrapped(|ui| {
            ui.label("This change takes effect in month");
            let mut m = d.stages[i].month;
            if ui.add(egui::DragValue::new(&mut m).range(1..=total.max(1))).changed() {
                d.stages[i].month = m;
            }
            ui.add(egui::TextEdit::singleline(&mut d.stages[i].label).desired_width(style::field_w(240.0)));
            if style::button(ui, "Remove this change").clicked() {
                d.remove_stage(i);
                ed.stage = 0;
            }
        });
        // keep order after a month edit
        let cur = d.stages[i].clone();
        d.sort_stages();
        ed.stage = d.stages.iter().position(|s| *s == cur).unwrap_or(0);
        style::caption(ui, "Everything below is the complete policy in force from this month; unchanged settings carry over from the regime before it.");
    }
    let i = ed.stage.min(d.stages.len() - 1);
    ui.horizontal_wrapped(|ui| {
        style::caption(ui, "Apply a starting point to this regime:");
        for (name, desc, pol) in presets() {
            if ui.small_button(name).on_hover_text(desc).clicked() {
                d.stages[i].policy = pol;
            }
        }
    });
    ui.add_space(4.0);
    policy_form(ui, &mut d.stages[i].policy, i);
}

fn policy_form(ui: &mut egui::Ui, pol: &mut Policy, stage: usize) {
    let counts = changes_from_current_us(pol);
    let head = |name: &str, key: &str| {
        let n = counts.get(key).copied().unwrap_or(0);
        if n == 0 { RichText::new(name) } else { RichText::new(format!("{name}  ({n} changed from current US)")).color(pal().accent) }
    };
    let id = |s: &str| format!("{s}-{stage}");

    egui::CollapsingHeader::new(head("Public coverage", "coverage")).id_salt(id("cov")).default_open(true).show(ui, |ui| {
        grid(ui, &id("cov-g"), |ui| {
            ui.label("Regime");
            let labels = ["None", "Current US (programs switchable)", "Single payer", "Universal basic", "Universal catastrophic", "Mandate with subsidies"];
            let cur = match &pol.coverage {
                PublicCoverage::None => 0,
                PublicCoverage::CurrentUs { .. } => 1,
                PublicCoverage::SinglePayer => 2,
                PublicCoverage::UniversalBasic => 3,
                PublicCoverage::UniversalCatastrophic { .. } => 4,
                PublicCoverage::MandateSubsidy => 5,
            };
            if let Some(n) = pick(ui, &id("cov-k"), &labels, cur) {
                pol.coverage = match n {
                    0 => PublicCoverage::None,
                    1 => PublicCoverage::CurrentUs { medicare: true, medicaid: true, aca_subsidies: true },
                    2 => PublicCoverage::SinglePayer,
                    3 => PublicCoverage::UniversalBasic,
                    4 => PublicCoverage::UniversalCatastrophic { deductible: Deductible::Flat { amount: Money::from_whole_dollars(5_000) } },
                    _ => PublicCoverage::MandateSubsidy,
                };
            }
            ui.end_row();
            match &mut pol.coverage {
                PublicCoverage::CurrentUs { medicare, medicaid, aca_subsidies } => {
                    ui.label("Programs");
                    ui.horizontal_wrapped(|ui| {
                        ui.checkbox(medicare, "Medicare");
                        ui.checkbox(medicaid, "Medicaid and CHIP");
                        ui.checkbox(aca_subsidies, "ACA subsidies");
                    });
                    ui.end_row();
                }
                PublicCoverage::UniversalCatastrophic { deductible } => {
                    ui.label("Deductible");
                    let is_flat = matches!(deductible, Deductible::Flat { .. });
                    if let Some(n) = pick(ui, &id("ded-k"), &["Flat amount", "Income-scaled"], if is_flat { 0 } else { 1 }) {
                        *deductible = if n == 0 {
                            Deductible::Flat { amount: Money::from_whole_dollars(5_000) }
                        } else {
                            Deductible::IncomeScaled { threshold: Money::from_whole_dollars(2_000), rate: 0.1 }
                        };
                    }
                    ui.end_row();
                    match deductible {
                        Deductible::Flat { amount } => {
                            ui.label("Amount per person per year");
                            money_drag(ui, amount);
                            ui.end_row();
                        }
                        Deductible::IncomeScaled { threshold, rate } => {
                            ui.label("Minimum deductible");
                            money_drag(ui, threshold);
                            ui.end_row();
                            ui.label("Share of household income");
                            frac(ui, rate);
                            ui.end_row();
                        }
                    }
                }
                _ => {}
            }
            ui.label("Safety net");
            let sn = [SafetyNet::None, SafetyNet::CharityOnly, SafetyNet::BornSickBackstop, SafetyNet::MedicaidLike];
            let labels = ["None", "Charity only", "Born-sick backstop", "Medicaid-like program"];
            let cur = sn.iter().position(|s| *s == pol.safety_net).unwrap_or(1);
            if let Some(n) = pick(ui, &id("sn"), &labels, cur) {
                pol.safety_net = sn[n];
            }
            ui.end_row();
            ui.label("Emergency care (EMTALA)");
            ui.checkbox(&mut pol.emergency.emtala, "hospitals must screen and stabilise regardless of ability to pay");
            ui.end_row();
            ui.label("Dental care");
            ui.vertical(|ui| {
                ui.checkbox(&mut pol.benefits.medicare_dental, "Medicare covers dental care");
                ui.checkbox(&mut pol.benefits.medicaid_adult_dental, "Medicaid covers adult dental care (children always)");
                ui.checkbox(&mut pol.benefits.universal_dental, "the universal public plan covers dental care");
            });
            ui.end_row();
            ui.label("Long-term care");
            ui.checkbox(&mut pol.benefits.universal_long_term_care, "the universal public plan covers custodial long-term care");
            ui.end_row();
        });
    });

    egui::CollapsingHeader::new(head("Tax treatment", "tax")).id_salt(id("tax")).show(ui, |ui| {
        grid(ui, &id("tax-g"), |ui| {
            ui.label("Employer exclusion");
            ui.checkbox(&mut pol.tax.employer_exclusion, "employer-paid premiums are tax-free to the worker");
            ui.end_row();
            ui.label("Health savings accounts");
            ui.checkbox(&mut pol.tax.hsa.enabled, "exist");
            ui.end_row();
            ui.label("HSA needs a high-deductible plan");
            ui.checkbox(&mut pol.tax.hsa.require_hdhp, "required");
            ui.end_row();
            ui.label("HSA contribution limit multiplier");
            ui.add(egui::DragValue::new(&mut pol.tax.hsa.limit_multiplier).speed(0.05).range(0.0..=10_000.0));
            ui.end_row();
            ui.label("Flat annual credit per person");
            money_drag(ui, &mut pol.tax.flat_credit);
            ui.end_row();
            ui.label("Credit is refundable");
            ui.checkbox(&mut pol.tax.flat_credit_refundable, "paid even above tax owed");
            ui.end_row();
        });
    });

    egui::CollapsingHeader::new(head("Insurance rules", "insurance")).id_salt(id("ins")).show(ui, |ui| {
        grid(ui, &id("ins-g"), |ui| {
            ui.label("Premium rating");
            let r = [RatingRule::RiskRated, RatingRule::ModifiedCommunity, RatingRule::PureCommunity];
            let cur = r.iter().position(|x| *x == pol.insurance.community_rating).unwrap_or(1);
            if let Some(n) = pick(ui, &id("rating"), &["Risk-rated", "Modified community (age, tobacco)", "Pure community"], cur) {
                pol.insurance.community_rating = r[n];
            }
            ui.end_row();
            ui.label("Guaranteed issue");
            ui.checkbox(&mut pol.insurance.guaranteed_issue, "insurers must sell to anyone");
            ui.end_row();
            ui.label("Essential benefits");
            ui.checkbox(&mut pol.insurance.essential_benefits, "plans must cover the package");
            ui.end_row();
            ui.label("Minimum medical loss ratio");
            frac(ui, &mut pol.insurance.mlr_min);
            ui.end_row();
            ui.label("Health-status insurance");
            ui.checkbox(&mut pol.insurance.health_status_insurance_legal, "legal to sell");
            ui.end_row();
            ui.label("Catastrophic plans");
            ui.checkbox(&mut pol.insurance.catastrophic_plan_restricted, "restricted to the young or hardship");
            ui.end_row();
            ui.label("Short-term plans");
            ui.checkbox(&mut pol.insurance.short_term_restricted, "restricted");
            ui.end_row();
            ui.label("Rescission");
            ui.checkbox(&mut pol.insurance.rescission_banned, "banned");
            ui.end_row();
        });
    });

    egui::CollapsingHeader::new(head("Price rules", "prices")).id_salt(id("price")).show(ui, |ui| {
        grid(ui, &id("price-g"), |ui| {
            ui.label("Posted prices");
            ui.checkbox(&mut pol.prices.posted_prices, "providers must publish prices");
            ui.end_row();
            ui.label("One price for every payer");
            ui.checkbox(&mut pol.prices.single_price_all_payers, "required");
            ui.end_row();
            ui.label("Reference pricing");
            ui.checkbox(&mut pol.prices.reference_pricing, "insurers cap payment for shoppable services");
            ui.end_row();
            ui.label("All-payer rate setting");
            let cur = usize::from(matches!(pol.prices.all_payer_rate_setting, RateSetting::MedicareMultiple { .. }));
            if let Some(n) = pick(ui, &id("rates"), &["Off (negotiated or posted)", "Multiple of Medicare rates"], cur) {
                pol.prices.all_payer_rate_setting = if n == 0 { RateSetting::Off } else { RateSetting::MedicareMultiple { multiple: 1.0 } };
            }
            ui.end_row();
            if let RateSetting::MedicareMultiple { multiple } = &mut pol.prices.all_payer_rate_setting {
                ui.label("Multiple of Medicare");
                ui.add(egui::DragValue::new(multiple).speed(0.02).range(0.1..=10.0));
                ui.end_row();
            }
            ui.label("Site-neutral payment");
            ui.checkbox(&mut pol.prices.site_neutral, "same price in hospital outpatient and office");
            ui.end_row();
            ui.label("Surprise-billing protection");
            ui.checkbox(&mut pol.prices.surprise_billing_protection, "on");
            ui.end_row();
        });
    });

    egui::CollapsingHeader::new(head("Supply rules", "supply")).id_salt(id("supply")).show(ui, |ui| {
        grid(ui, &id("supply-g"), |ui| {
            ui.label("Certificate of need");
            frac(ui, &mut pol.supply.certificate_of_need);
            ui.end_row();
            ui.label("Physician-owned hospitals");
            ui.checkbox(&mut pol.supply.physician_owned_hospital_ban, "new ones banned from Medicare referrals");
            ui.end_row();
            ui.label("Nurse-practitioner scope");
            let cur = match pol.supply.np_scope {
                NpScope::Restricted => 0,
                NpScope::Reduced => 1,
                NpScope::Full => 2,
                NpScope::Mixed { .. } => 3,
            };
            if let Some(n) = pick(ui, &id("np"), &["Restricted", "Reduced", "Full practice", "Mixed by region"], cur) {
                pol.supply.np_scope = [NpScope::Restricted, NpScope::Reduced, NpScope::Full, NpScope::Mixed { full_share: 0.5 }][n];
            }
            ui.end_row();
            if let NpScope::Mixed { full_share } = &mut pol.supply.np_scope {
                ui.label("Regions with full practice");
                frac(ui, full_share);
                ui.end_row();
            }
            ui.label("Licensing reciprocity");
            let r = [LicensingReciprocity::None, LicensingReciprocity::Compacts, LicensingReciprocity::Universal];
            let cur = r.iter().position(|x| *x == pol.supply.licensing_reciprocity).unwrap_or(1);
            if let Some(n) = pick(ui, &id("recip"), &["None", "Compacts", "Universal"], cur) {
                pol.supply.licensing_reciprocity = r[n];
            }
            ui.end_row();
            ui.label("Residency slots multiplier");
            ui.add(egui::DragValue::new(&mut pol.supply.residency_cap_multiplier).speed(0.05).range(0.0..=10_000.0));
            ui.end_row();
            ui.label("AI clinician licensing");
            let r = [AiLicensing::Prohibited, AiLicensing::SupervisedOnly, AiLicensing::Autonomous];
            let cur = r.iter().position(|x| *x == pol.supply.ai_clinician_licensing).unwrap_or(1);
            if let Some(n) = pick(ui, &id("ai"), &["Prohibited", "Supervised only", "Autonomous"], cur) {
                pol.supply.ai_clinician_licensing = r[n];
            }
            ui.end_row();
            ui.label("FDA reciprocity");
            ui.checkbox(&mut pol.supply.fda_reciprocity, "peer-regulator approvals accepted");
            ui.end_row();
        });
    });

    egui::CollapsingHeader::new(head("Employer rules", "employer")).id_salt(id("emp")).show(ui, |ui| {
        grid(ui, &id("emp-g"), |ui| {
            ui.label("Employer mandate");
            let mut on = pol.employer.mandate.is_some();
            if ui.checkbox(&mut on, "penalty for large employers without affordable coverage").changed() {
                pol.employer.mandate = on.then(|| EmployerMandate { fte_threshold: 50, hours_threshold: 30, penalty_per_fte: Money::from_whole_dollars(3_340), affordability_pct: 0.0996 });
            }
            ui.end_row();
            if let Some(m) = &mut pol.employer.mandate {
                ui.label("   FTE threshold");
                ui.add(egui::DragValue::new(&mut m.fte_threshold).range(1..=5_000));
                ui.end_row();
                ui.label("   Full-time hours per week");
                ui.add(egui::DragValue::new(&mut m.hours_threshold).range(1..=60));
                ui.end_row();
                ui.label("   Penalty per full-time employee");
                money_drag(ui, &mut m.penalty_per_fte);
                ui.end_row();
                ui.label("   Affordability test");
                frac(ui, &mut m.affordability_pct);
                ui.end_row();
            }
            ui.label("ERISA preemption");
            ui.checkbox(&mut pol.employer.erisa_preemption, "state mandates do not reach self-funded plans");
            ui.end_row();
            ui.label("ICHRA");
            ui.checkbox(&mut pol.employer.ichra_allowed, "employers may fund individual coverage");
            ui.end_row();
            ui.label("COBRA");
            let mut on = pol.employer.cobra.is_some();
            if ui.checkbox(&mut on, "continuation coverage after job loss").changed() {
                pol.employer.cobra = on.then_some(CobraRules { months: 18, admin_fee_pct: 0.02 });
            }
            ui.end_row();
            if let Some(c) = &mut pol.employer.cobra {
                ui.label("   Months of continuation");
                ui.add(egui::DragValue::new(&mut c.months).range(1..=120));
                ui.end_row();
                ui.label("   Administrative fee");
                frac(ui, &mut c.admin_fee_pct);
                ui.end_row();
            }
            ui.label("Nondiscrimination");
            ui.checkbox(&mut pol.employer.nondiscrimination, "plans may not favour the highly paid");
            ui.end_row();
        });
    });

    egui::CollapsingHeader::new(head("Consumer protection", "consumer")).id_salt(id("cons")).show(ui, |ui| {
        grid(ui, &id("cons-g"), |ui| {
            ui.label("Fraud enforcement");
            frac(ui, &mut pol.consumer.fraud_enforcement);
            ui.end_row();
            ui.label("Advisor fees");
            let r = [AdvisorFeeRules::Unregulated, AdvisorFeeRules::Disclosed, AdvisorFeeRules::FiduciaryFeeOnly];
            let cur = r.iter().position(|x| *x == pol.consumer.advisor_fees).unwrap_or(1);
            if let Some(n) = pick(ui, &id("adv"), &["Unregulated", "Disclosed", "Fiduciary fee only"], cur) {
                pol.consumer.advisor_fees = r[n];
            }
            ui.end_row();
        });
    });
}

fn macro_section(ui: &mut egui::Ui, d: &mut ScenarioDraft, ed: &mut EditorState) {
    let spec = &mut d.scenario.macro_spec;
    let cur = match &spec.mode {
        MacroMode::Steady { .. } => 0,
        MacroMode::Historical { .. } => 1,
        MacroMode::Stochastic { .. } => 2,
    };
    grid(ui, "macro-g", |ui| {
        ui.label("Economy");
        if let Some(n) = pick(ui, "macro-mode", &["Steady", "Historical path file", "Stochastic (recessions and expansions)"], cur) {
            spec.mode = match n {
                0 => MacroMode::Steady { state: MacroState::default() },
                1 => MacroMode::Historical { path: "data/macro/".into(), start: Month(0) },
                _ => MacroMode::Stochastic { params: StochasticParams::default() },
            };
        }
        ui.end_row();
        match &mut spec.mode {
            MacroMode::Steady { state } => {
                for (l, v) in [
                    ("Unemployment rate", &mut state.unemployment_rate),
                    ("Wage growth", &mut state.wage_growth),
                    ("CPI inflation", &mut state.cpi_inflation),
                    ("Medical price inflation", &mut state.medical_price_inflation),
                    ("Policy rate", &mut state.policy_rate),
                    ("10-year yield", &mut state.yield_10y),
                    ("Equity return", &mut state.equity_return),
                    ("House price return", &mut state.house_price_return),
                    ("GDP growth", &mut state.gdp_growth),
                    ("Credit spread", &mut state.credit_spread),
                ] {
                    ui.label(l);
                    let mut pct = *v * 100.0;
                    if ui.add(egui::DragValue::new(&mut pct).speed(0.05).suffix("%").fixed_decimals(2)).changed() {
                        *v = pct / 100.0;
                    }
                    ui.end_row();
                }
            }
            MacroMode::Historical { path, start } => {
                ui.label("Path file (CSV)");
                ui.add(egui::TextEdit::singleline(path).desired_width(style::field_w(360.0)));
                ui.end_row();
                ui.label("Path starts at month");
                ui.add(egui::DragValue::new(&mut start.0));
                ui.end_row();
            }
            MacroMode::Stochastic { params } => {
                for (l, v) in [
                    ("Mean expansion (months)", &mut params.expansion_mean_months),
                    ("Mean recession (months)", &mut params.recession_mean_months),
                    ("Mean crisis (months)", &mut params.crisis_mean_months),
                    ("Mean recovery (months)", &mut params.recovery_mean_months),
                ] {
                    ui.label(l);
                    ui.add(egui::DragValue::new(v).speed(0.5).range(1.0..=600.0));
                    ui.end_row();
                }
                ui.label("Share of downturns that are crises");
                let mut x = params.crisis_share_of_downturns as f32;
                frac(ui, &mut x);
                params.crisis_share_of_downturns = x as f64;
                ui.end_row();
                ui.label("Noise (share of regime mean)");
                ui.add(egui::DragValue::new(&mut params.noise_sd_fraction).speed(0.01).range(0.0..=1.0));
                ui.end_row();
                ui.label("Regime means");
                style::caption(ui, "defaults; set in params/macro.toml");
                ui.end_row();
            }
        }
    });
    ui.add_space(6.0);
    style::section_label(ui, "Shocks");
    let total = (d.scenario.warmup_years + d.scenario.years) * 12;
    let mut remove = None;
    for (i, sh) in d.scenario.macro_spec.shocks.iter_mut().enumerate() {
        ui.horizontal_wrapped(|ui| {
            style::chip(ui, shock_name(&sh.kind));
            ui.label("month");
            ui.add(egui::DragValue::new(&mut sh.month.0).range(0..=total));
            match &mut sh.kind {
                ShockKind::Pandemic { attack_rate, ifr_by_age_ref, duration_months, elective_suspension_months, capacity_surge } => {
                    ui.label("attack rate");
                    ui.add(egui::DragValue::new(attack_rate).speed(0.01).range(0.0..=1.0));
                    ui.label("duration (months)");
                    ui.add(egui::DragValue::new(duration_months).range(1..=120));
                    ui.label("elective care suspended (months)");
                    ui.add(egui::DragValue::new(elective_suspension_months).range(0..=120));
                    ui.label("capacity surge");
                    ui.add(egui::DragValue::new(capacity_surge).speed(0.01).range(0.0..=5.0));
                    ui.label("IFR table");
                    ui.add(egui::TextEdit::singleline(ifr_by_age_ref).desired_width(style::field_w(160.0)));
                }
                ShockKind::FinancialCrisis { severity } => {
                    ui.label("severity");
                    ui.add(egui::Slider::new(severity, 0.0..=1.0));
                }
                ShockKind::InsurerFailure { selector } => {
                    ui.label("who fails");
                    let c = match selector {
                        InsurerSelector::LargestByEnrollment => 0,
                        InsurerSelector::Random => 1,
                        InsurerSelector::ById { .. } => 2,
                    };
                    if let Some(n) = pick(ui, &format!("sel-{i}"), &["Largest by enrollment", "Random", "By enterprise id"], c) {
                        *selector = match n {
                            0 => InsurerSelector::LargestByEnrollment,
                            1 => InsurerSelector::Random,
                            _ => InsurerSelector::ById { id: hs_core::ids::EnterpriseId(0) },
                        };
                    }
                    if let InsurerSelector::ById { id } = selector {
                        ui.add(egui::DragValue::new(&mut id.0));
                    }
                }
                ShockKind::Custom { key, value } => {
                    ui.add(egui::TextEdit::singleline(key).desired_width(style::field_w(140.0)));
                    ui.add(egui::DragValue::new(value).speed(0.05));
                }
            }
            if ui.small_button("Remove").clicked() {
                remove = Some(i);
            }
        });
    }
    if let Some(i) = remove {
        d.scenario.macro_spec.shocks.remove(i);
    }
    ui.horizontal_wrapped(|ui| {
        if let Some(n) = pick(ui, "new-shock", &SHOCK_NAMES, ed.new_shock) {
            ed.new_shock = n;
        }
        if style::button(ui, "Add shock").clicked() {
            let m = d.scenario.warmup_years * 12 + d.scenario.years * 6;
            d.scenario.macro_spec.shocks.push(new_shock(SHOCK_NAMES[ed.new_shock.min(SHOCK_NAMES.len() - 1)], m));
        }
    });
}

fn deciders_section(ui: &mut egui::Ui, d: &mut ScenarioDraft) {
    let kinds = [ActorKind::Consumer, ActorKind::Insurer, ActorKind::Provider, ActorKind::Employer, ActorKind::Firm];
    grid(ui, "deciders-g", |ui| {
        for k in kinds {
            ui.label(format!("{k:?}"));
            let slot = match k {
                ActorKind::Consumer => &mut d.scenario.deciders.consumer,
                ActorKind::Insurer => &mut d.scenario.deciders.insurer,
                ActorKind::Provider => &mut d.scenario.deciders.provider,
                ActorKind::Employer => &mut d.scenario.deciders.employer,
                ActorKind::Firm => &mut d.scenario.deciders.firm,
            };
            ui.horizontal_wrapped(|ui| {
                // The LLM service is a desktop process; the browser offers the other deciders only.
                let names = if crate::web::IS_WEB { &DECIDER_NAMES[..3] } else { &DECIDER_NAMES[..] };
                let cur = names.iter().position(|n| *n == decider_name(slot)).unwrap_or(0);
                if let Some(n) = pick(ui, &format!("dec-{k:?}"), names, cur) {
                    *slot = decider_from_name(names[n], slot);
                }
                if let DeciderKind::Llm { sample, model } = slot {
                    let mut all = sample.is_none();
                    if ui.checkbox(&mut all, "every actor").changed() {
                        *sample = if all { None } else { Some(500) };
                    }
                    if let Some(n) = sample {
                        ui.label("sample");
                        ui.add(egui::DragValue::new(n).range(1..=1_000_000));
                    }
                    ui.label("model");
                    let shown = model_label(model).unwrap_or("Other model id");
                    egui::ComboBox::from_id_salt(format!("model-{k:?}")).selected_text(shown).show_ui(ui, |ui| {
                        for (label, id) in crate::scenario_edit::supported_models() {
                            if style::option(ui, model == id, label).clicked() {
                                *model = id.to_string();
                            }
                        }
                        if style::option(ui, model_label(model).is_none(), "Other model id").clicked() && model_label(model).is_some() {
                            model.clear();
                        }
                    });
                    if model_label(model).is_none() {
                        ui.add(egui::TextEdit::singleline(model).hint_text("model id").desired_width(style::field_w(180.0)));
                    }
                }
            });
            ui.end_row();
        }
    });
    if crate::web::IS_WEB {
        style::caption(ui, "LLM deciders: desktop only.");
    } else {
        style::caption(ui, "LLM deciders never draw from the health-event random stream; their decisions are logged and replayed.");
    }
}

fn overrides_section(ui: &mut egui::Ui, d: &mut ScenarioDraft, ed: &mut EditorState, params: &ParamSet, err: Option<&str>) {
    if let Some(e) = err {
        ui.colored_label(pal().bad, format!("Parameters could not be loaded: {e}"));
        return;
    }
    let keys: Vec<String> = d.scenario.param_overrides.keys().cloned().collect();
    let mut remove = None;
    for k in &keys {
        let Some(p) = params.param(k) else {
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(pal().bad, format!("{k}: unknown parameter"));
                if ui.small_button("Remove").clicked() {
                    remove = Some(k.clone());
                }
            });
            continue;
        };
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(k).strong());
            let mut v = d.scenario.param_overrides[k];
            let span = (p.high - p.low).abs().max(1e-12);
            if ui.add(egui::DragValue::new(&mut v).speed(span / 400.0).range(p.low..=p.high).max_decimals(6)).changed() {
                d.scenario.param_overrides.insert(k.clone(), v);
            }
            style::caption(ui, format!("default {} in [{}, {}] {}", p.value, p.low, p.high, p.unit));
            style::chip(ui, &format!("{:?}", p.evidence));
            if ui.small_button("Remove").clicked() {
                remove = Some(k.clone());
            }
        });
        ui.label(RichText::new(format!("Source: {}", p.source)).size(11.5).color(pal().muted));
    }
    if let Some(k) = remove {
        d.remove_override(&k);
    }
    if keys.is_empty() {
        style::caption(ui, "No overrides: every parameter uses its default.");
    }
    ui.add_space(6.0);
    ui.horizontal_wrapped(|ui| {
        ui.add(egui::TextEdit::singleline(&mut ed.param_query).hint_text("find a parameter to override (key, unit or source)").desired_width(style::field_w(380.0)));
    });
    if let Some(e) = &ed.override_error {
        ui.colored_label(pal().bad, e);
    }
    let q = ed.param_query.trim().to_lowercase();
    if q.len() >= 2 {
        let matches: Vec<&hs_core::params::Param> = params
            .iter()
            .filter(|p| !d.scenario.param_overrides.contains_key(&p.key) && (p.key.to_lowercase().contains(&q) || p.unit.to_lowercase().contains(&q) || p.source.to_lowercase().contains(&q)))
            .take(8)
            .collect();
        for p in matches {
            ui.horizontal_wrapped(|ui| {
                if style::button(ui, "Override").clicked() {
                    match d.set_override(params, &p.key, p.value) {
                        Ok(()) => ed.override_error = None,
                        Err(e) => ed.override_error = Some(e),
                    }
                }
                ui.label(&p.key);
                style::chip(ui, &format!("{:?}", p.evidence));
                style::caption(ui, format!("{} [{}, {}] {}", p.value, p.low, p.high, p.unit));
            });
        }
    }
}
