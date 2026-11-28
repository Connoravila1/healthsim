//! Diabetes complications and the kidney pathway.
//!
//! * **Type 2 diabetes** (generic condition) may progress to insulin use;
//!   **type 1** always needs insulin. Insulin is a monthly brand-drug need.
//! * **Diabetic ketoacidosis** (emergent): monthly hazard is low while
//!   insulin is taken and very high in months when insulin lapses (the
//!   consequence of an unaffordable insulin supply).
//! * **Diabetic foot ulcer** (urgent): amputation probability rises sharply if
//!   the care is forgone or delayed.
//! * **Kidney disease**: diabetes and uncontrolled hypertension raise CKD
//!   onset (`health.rr.ckd.*`); CKD stage 4-5 progresses to **ESRD** at a
//!   rate that depends on control. ESRD on dialysis needs about 13 sessions a
//!   month; months without dialysis carry a large death hazard (the generic
//!   condition's `excess_mortality_untreated_mult`). A share of dialysis
//!   patients is transplanted (a scheduled surgery); a transplanted patient who
//!   lapses on immunosuppressants risks graft failure and a return to dialysis.

use crate::acute::{Line, Outcome};
use crate::common::*;
use crate::curves::{AgeCurve, Loader, monthly, prob};
use crate::draws::Draws;
use crate::params::{ApplyArgs, Args, Params};
use crate::state::{CondState, fl};
use hs_core::care::{ServiceLine as S, Urgency as U};

/// Diabetes and kidney parameters.
#[derive(Clone, Debug)]
pub struct MetaParams {
    /// Annual hazard that type 2 diabetes moves to insulin, when controlled.
    pub insulin_start: f32,
    /// DKA events per month for type 1 on insulin, controlled.
    pub dka_t1: f32,
    /// DKA events per month for type 2 on insulin, controlled.
    pub dka_t2: f32,
    /// Multiplier when not controlled.
    pub dka_unctrl: f32,
    /// DKA events per month in a month insulin lapses (type 1).
    pub dka_lapse_t1: f32,
    /// ... type 2 on insulin.
    pub dka_lapse_t2: f32,
    /// DKA death probability with care, by age.
    pub dka_cf_t: AgeCurve,
    /// ... without care.
    pub dka_cf_u: AgeCurve,
    /// Quality sensitivity.
    pub dka_kq: f32,
    /// Inpatient days of DKA.
    pub dka_days: f32,
    /// Foot ulcers per month, controlled diabetes.
    pub foot_ctrl: f32,
    /// ... not controlled.
    pub foot_unctrl: f32,
    /// Death probability of a foot-ulcer episode with care.
    pub foot_cf_t: f32,
    /// ... without care.
    pub foot_cf_u: f32,
    /// Amputation probability with timely care.
    pub amp_t: f32,
    /// ... without care.
    pub amp_u: f32,
    /// Units of the surgical part of foot care.
    pub foot_surg_units: f32,
    /// Monthly hazard that CKD stage 4-5 starts dialysis, controlled.
    pub esrd_from_ckd: f32,
    /// Multiplier when not controlled.
    pub esrd_unctrl: f32,
    /// Monthly transplant hazard for dialysis patients, by age.
    pub transplant: AgeCurve,
    /// Units of transplant surgery.
    pub transplant_units: f32,
    /// Monthly hazard of graft failure in a month immunosuppressants lapse.
    pub graft_fail_lapse: f32,
    /// Units of the inpatient start of dialysis.
    pub start_days: f32,
}

impl MetaParams {
    /// Load.
    pub fn load(ld: &Loader) -> Self {
        MetaParams {
            insulin_start: monthly(ld.f("health.diabetes2.insulin_start_annual")),
            dka_t1: monthly(ld.f("health.diabetes1.dka_annual")),
            dka_t2: monthly(ld.f("health.diabetes2.dka_annual_on_insulin")),
            dka_unctrl: ld.f("health.diabetes.dka_uncontrolled_mult"),
            dka_lapse_t1: ld.f("health.diabetes1.dka_per_month_without_insulin"),
            dka_lapse_t2: ld.f("health.diabetes2.dka_per_month_without_insulin"),
            dka_cf_t: ld.curve("health.diabetes.dka_case_fatality_treated", 1.0),
            dka_cf_u: ld.curve("health.diabetes.dka_case_fatality_untreated", 1.0),
            dka_kq: ld.f("health.diabetes.dka_quality_sensitivity"),
            dka_days: ld.f("health.diabetes.dka_inpatient_days"),
            foot_ctrl: monthly(ld.f("health.diabetes.foot_ulcer_annual_controlled")),
            foot_unctrl: monthly(ld.f("health.diabetes.foot_ulcer_annual_uncontrolled")),
            foot_cf_t: ld.f("health.diabetes.foot_case_fatality_treated"),
            foot_cf_u: ld.f("health.diabetes.foot_case_fatality_untreated"),
            amp_t: ld.f("health.diabetes.amputation_given_ulcer_treated"),
            amp_u: ld.f("health.diabetes.amputation_given_ulcer_untreated"),
            foot_surg_units: ld.f("health.diabetes.foot_surgery_units"),
            esrd_from_ckd: monthly(ld.f("health.ckd.to_esrd_annual")),
            esrd_unctrl: ld.f("health.ckd.to_esrd_uncontrolled_mult"),
            transplant: ld.curve("health.esrd.transplant_annual", 1.0 / 12.0),
            transplant_units: ld.f("health.esrd.transplant_surgery_units"),
            graft_fail_lapse: ld.f("health.esrd.graft_failure_per_lapse_month"),
            start_days: ld.f("health.esrd.initiation_inpatient_days"),
        }
    }
}

impl Params {
    /// Diabetes and kidney events and transitions.
    pub(crate) fn step_meta(&self, a: &mut Args) {
        let m = &self.meta;
        let now = a.clk.month;
        let dm2 = *a.ph.cond(Cond::Diabetes2);
        let dm1 = *a.ph.cond(Cond::Diabetes1);
        let ckd = *a.ph.cond(Cond::Ckd);
        let esrd = *a.ph.cond(Cond::Esrd);
        if !(dm2.has() || dm1.has() || ckd.has() || esrd.has()) {
            return;
        }
        let mut d = Draws::new(a.clk, a.who.id, salt::META);
        let accel = if a.ph.accel_left > 0 { 1.0 + a.ph.accel } else { 1.0 };
        let sh = &self.gp.shapes;
        for (c, s) in [(Cond::Diabetes2, dm2), (Cond::Diabetes1, dm1)] {
            if !s.has() {
                continue;
            }
            let ctrl = s.controlled();
            let on_insulin = c == Cond::Diabetes1 || s.flag(fl::AUX);
            // Type 2 moves to insulin over time.
            if c == Cond::Diabetes2 && !on_insulin && s.dx() {
                let h = m.insulin_start * if ctrl { 1.0 } else { 2.0 } * accel;
                if d.u(2) < prob(h) as f64 {
                    a.ph.c[c.idx()].set_flag(fl::AUX, true);
                }
            }
            // Insulin supply: a monthly need while on insulin (the spec's brand-drug line has zero weight for type 2).
            if on_insulin && s.dx() && c == Cond::Diabetes2 {
                let fill = self.cp(c).map_or(3, |cp| cp.fill.max(1)) as u32;
                if (s.months as u32 + a.ph.stagger as u32).is_multiple_of(fill) {
                    let ep = a.ph.new_episode(a.who.id);
                    let cp = self.cp(c).expect("diabetes2 params");
                    let cs = self.maintenance_consequence(cp, &s, a.who);
                    a.e.need(a.who, now, ep, c.code(), S::PharmacyBrand, U::Maintenance, fill as f32, true, 0, cs);
                }
            }
            // DKA.
            let lapsed = s.dx() && !s.flag(fl::TREATED) && on_insulin;
            let h = if lapsed {
                if c == Cond::Diabetes1 { m.dka_lapse_t1 } else { m.dka_lapse_t2 }
            } else if on_insulin {
                (if c == Cond::Diabetes1 { m.dka_t1 } else { m.dka_t2 }) * if ctrl { 1.0 } else { m.dka_unctrl }
            } else {
                0.0
            };
            if h > 0.0 && d.u(if c == Cond::Diabetes2 { 6 } else { 7 }) < prob(h * accel) as f64 {
                let fr = 1.0 + self.cvd.frail_cf * a.ph.frailty;
                let p_t = (m.dka_cf_t.at(a.who.age) * fr).min(0.9);
                let p_u = m.dka_cf_u.at(a.who.age).max(p_t);
                let lines = [
                    Line::emergent(S::Emergency, 1.0, sh.w_emergency),
                    Line::emergent(S::InpatientMedical, m.dka_days, sh.w_inpatient + sh.w_procedure),
                    Line::emergent(S::Lab, 3.0, sh.w_diagnostic),
                ];
                self.emit_episode(a, code::DKA, &lines, p_t, p_u, 0, 0.0, 1.3, (1, 0.6));
            }
            // Foot ulcer.
            if s.dx() && a.who.age >= 20 {
                let h = if ctrl { m.foot_ctrl } else { m.foot_unctrl };
                if d.u(10 + c.idx() as u32 % 2) < prob(h * accel) as f64 && !a.ph.cond(Cond::DiabeticFoot).has() {
                    let lines = [
                        Line::new(S::SpecialistVisit, 1.0, U::Urgent, 0.35, 1),
                        Line::new(S::OutpatientSurgery, 1.0, U::Urgent, 0.30, 1),
                        Line::new(S::InpatientSurgical, m.foot_surg_units, U::Urgent, 0.35, 1),
                    ];
                    self.emit_episode(a, code::DIABETIC_FOOT, &lines, m.foot_cf_t, m.foot_cf_u, 0, 0.30, 2.5, (2, 0.4));
                }
            }
        }
        // CKD stage 4-5 to ESRD.
        if ckd.has() && ckd.stage >= 2 {
            let h = m.esrd_from_ckd * if ckd.controlled() { 1.0 } else { m.esrd_unctrl } * accel;
            if d.u(3) < prob(h) as f64 {
                a.ph.c[Cond::Ckd.idx()] = CondState::default();
                let grace = self.cp(Cond::Esrd).map_or(1, |c| c.grace);
                a.ph.c[Cond::Esrd.idx()] = CondState { stage: 1, flags: fl::DX, months: 0, a: grace + 1, b: 0 };
                a.e.onset(a.who, Cond::Esrd.code().0);
                a.e.event(a.who, EvKind::Diagnosis, Cond::Esrd.code().0);
                // Many patients start dialysis in hospital.
                let ep = a.ph.new_episode(a.who.id);
                let cs = cons(0.05, 0.1, 0.0, 1.5);
                a.e.need(a.who, now, ep, Cond::Esrd.code(), S::Emergency, U::Urgent, 1.0, false, 0, cs);
                a.e.need(a.who, now, ep, Cond::Esrd.code(), S::InpatientMedical, U::Urgent, m.start_days, false, 0, cs);
                a.e.need(a.who, now, ep, Cond::Esrd.code(), S::OutpatientSurgery, U::Urgent, 1.0, false, 0, cs);
            }
        }
        // Dialysis patients: transplant candidacy. Transplanted patients: graft failure on lapse.
        if esrd.has() {
            if esrd.stage == 1 && esrd.flag(fl::TREATED) {
                let h = m.transplant.at(a.who.age) * (0.5 + 0.5 * a.ph.adherence) * (1.0 - a.ph.frailty * 0.8).max(0.0);
                if d.u(4) < prob(h) as f64 {
                    let ep = a.ph.new_episode(a.who.id);
                    let cs = cons(0.02, 0.0, 0.0, 1.0);
                    a.e.need(a.who, now, ep, code::TRANSPLANT, S::SpecialistVisit, U::Scheduled, 1.0, false, 3, cs);
                    a.e.need(a.who, now, ep, code::TRANSPLANT, S::InpatientSurgical, U::Scheduled, m.transplant_units, false, 3, cs);
                }
            } else if esrd.stage == 2 && !esrd.flag(fl::TREATED) && d.u(5) < prob(m.graft_fail_lapse) as f64 {
                let st = &mut a.ph.c[Cond::Esrd.idx()];
                st.stage = 1;
                st.set_flag(fl::TREATED, false);
                st.set_flag(fl::CTRL, false);
                st.a = 255;
                a.e.event(a.who, EvKind::Acute, Cond::Esrd.code().0);
            }
        }
    }

    /// Consequence of a foot ulcer episode: amputation if care fails.
    pub(crate) fn done_foot(&self, a: &mut ApplyArgs, o: &Outcome) {
        let m = &self.meta;
        let p = m.amp_t + (m.amp_u - m.amp_t) * o.failed_share;
        let mut d = Draws::new(a.clk, a.who_id, salt::SEQUELA);
        if d.hit(4, p) {
            a.ph.c[Cond::DiabeticFoot.idx()] = CondState { stage: 1, flags: fl::DX, months: 0, a: 0, b: 0 };
            a.ph.frailty = (a.ph.frailty + 0.04).min(1.0);
            a.diagnosed(Cond::DiabeticFoot);
        }
    }

    /// A transplant surgery result.
    pub(crate) fn apply_transplant(&self, a: &mut ApplyArgs) {
        if a.need.service == S::InpatientSurgical && a.res.received {
            let s = &mut a.ph.c[Cond::Esrd.idx()];
            if s.stage == 1 {
                s.stage = 2;
                s.months = 0;
                s.a = 0;
                s.set_flag(fl::TREATED, true);
                s.set_flag(fl::CTRL, true);
                a.ph.frailty = (a.ph.frailty - 0.05).max(0.0);
            }
        }
    }

    /// Cause and quality sensitivity of the acute codes of this module.
    pub(crate) fn meta_acute(&self, code: u16) -> Option<(Cause, f32)> {
        match code {
            108 => Some((Cause::Diabetes, self.meta.dka_kq)),
            132 => Some((Cause::Diabetes, 0.3)),
            _ => None,
        }
    }
}
