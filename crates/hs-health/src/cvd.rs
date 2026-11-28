//! Cardiovascular events: acute myocardial infarction, stroke and heart-failure
//! decompensation. Hypertension, coronary artery disease, heart failure and
//! post-stroke state are generic conditions ([`crate::chronic`]); this module
//! adds the acute events that arise from them.
//!
//! Hypertension acts through relative risks (`health.rr.mi.*` etc.):
//! uncontrolled or undiagnosed hypertension raises the hazards of MI,
//! stroke, heart failure and kidney disease, so untreated hypertension
//! produces cardiovascular deaths several years later.
//!
//! # Simplifications
//! Atrial fibrillation, valve disease, and cardiac arrest outside the
//! hospital are not separate; sudden cardiac death is part of the MI
//! case fatality.

use crate::acute::{Line, Outcome};
use crate::common::*;
use crate::curves::{AgeCurve, Loader, SexCurve, prob};
use crate::draws::Draws;
use crate::params::{ApplyArgs, Args, Params};
use crate::risk::Out;
use crate::state::{AcuteRec, CondState, fl};
use hs_core::care::{ServiceLine as S, Urgency as U};

/// Cardiovascular event parameters.
#[derive(Clone, Debug)]
pub struct CvdParams {
    /// MI incidence, per month.
    pub mi_inc: SexCurve,
    /// 30-day death probability with timely care, by age.
    pub mi_cf_t: AgeCurve,
    /// ... with no care.
    pub mi_cf_u: AgeCurve,
    /// Quality sensitivity of MI case fatality.
    pub mi_kq: f32,
    /// Inpatient days.
    pub mi_days: f32,
    /// Share receiving a coronary procedure.
    pub mi_pci_share: f32,
    /// Units of the procedure.
    pub mi_pci_units: f32,
    /// Share referred to cardiac rehabilitation.
    pub mi_rehab_share: f32,
    /// Stroke incidence, per month.
    pub st_inc: SexCurve,
    /// 30-day death with timely care.
    pub st_cf_t: AgeCurve,
    /// ... with no care.
    pub st_cf_u: AgeCurve,
    /// Quality sensitivity.
    pub st_kq: f32,
    /// Inpatient days.
    pub st_days: f32,
    /// Share receiving thrombectomy or thrombolysis procedures.
    pub st_proc_share: f32,
    /// Procedure units.
    pub st_proc_units: f32,
    /// Severity mix of survivors (none/mild, moderate, severe) with timely care.
    pub st_sev_t: [f32; 3],
    /// ... with no care.
    pub st_sev_u: [f32; 3],
    /// Rehabilitation units after a disabling stroke.
    pub st_rehab_units: f32,
    /// Heart-failure decompensations per month by stage, when controlled.
    pub hf_rate: [f32; 3],
    /// Multiplier when not controlled.
    pub hf_unctrl: f32,
    /// Death with timely care.
    pub hf_cf_t: AgeCurve,
    /// ... with no care.
    pub hf_cf_u: AgeCurve,
    /// Quality sensitivity.
    pub hf_kq: f32,
    /// Inpatient days.
    pub hf_days: f32,
    /// Chance a decompensation moves heart failure to the next stage.
    pub hf_stage_up: f32,
    /// Case-fatality increase per unit of frailty.
    pub frail_cf: f32,
}

impl CvdParams {
    /// Load.
    pub fn load(ld: &Loader) -> Self {
        let a3 = |k: &str| -> [f32; 3] { std::array::from_fn(|i| ld.f(&format!("{k}.s{}", i + 1))) };
        CvdParams {
            mi_inc: ld.sex_curve("health.mi.inc", 1.0 / 12_000.0),
            mi_cf_t: ld.curve("health.mi.case_fatality_treated", 1.0),
            mi_cf_u: ld.curve("health.mi.case_fatality_untreated", 1.0),
            mi_kq: ld.f("health.mi.quality_sensitivity"),
            mi_days: ld.f("health.mi.inpatient_days"),
            mi_pci_share: ld.f("health.mi.procedure_share"),
            mi_pci_units: ld.f("health.mi.procedure_units"),
            mi_rehab_share: ld.f("health.mi.rehab_share"),
            st_inc: ld.sex_curve("health.stroke.inc", 1.0 / 12_000.0),
            st_cf_t: ld.curve("health.stroke.case_fatality_treated", 1.0),
            st_cf_u: ld.curve("health.stroke.case_fatality_untreated", 1.0),
            st_kq: ld.f("health.stroke.quality_sensitivity"),
            st_days: ld.f("health.stroke.inpatient_days"),
            st_proc_share: ld.f("health.stroke.procedure_share"),
            st_proc_units: ld.f("health.stroke.procedure_units"),
            st_sev_t: a3("health.stroke.severity_treated"),
            st_sev_u: a3("health.stroke.severity_untreated"),
            st_rehab_units: ld.f("health.stroke.rehab_units"),
            hf_rate: a3("health.heart_failure.decompensation_annual").map(|x| x / 12.0),
            hf_unctrl: ld.f("health.heart_failure.decompensation_uncontrolled_mult"),
            hf_cf_t: ld.curve("health.heart_failure.case_fatality_treated", 1.0),
            hf_cf_u: ld.curve("health.heart_failure.case_fatality_untreated", 1.0),
            hf_kq: ld.f("health.heart_failure.decompensation_quality_sensitivity"),
            hf_days: ld.f("health.heart_failure.inpatient_days"),
            hf_stage_up: ld.f("health.heart_failure.decompensation_stage_up"),
            frail_cf: ld.f("health.cvd.case_fatality_frailty_per_unit"),
        }
    }

    /// Annual probability of death from MI and stroke for an average person of this age and sex.
    pub fn annual_death_risk(&self, age: u32, female: bool) -> f32 {
        12.0 * (self.mi_inc.at(age, female) * self.mi_cf_t.at(age) + self.st_inc.at(age, female) * self.st_cf_t.at(age))
    }
}

impl Params {
    /// Acute cardiovascular events.
    pub(crate) fn step_cvd(&self, a: &mut Args) {
        if a.who.age < 20 {
            return;
        }
        let mut d = Draws::new(a.clk, a.who.id, salt::CVD);
        let c = &self.cvd;
        let sh = &self.gp.shapes;
        let accel = if a.ph.accel_left > 0 { 1.0 + a.ph.accel } else { 1.0 };
        let fr = 1.0 + c.frail_cf * a.ph.frailty;
        // Myocardial infarction.
        let h = c.mi_inc.at(a.who.age, a.who.female) * self.risk.mult(Out::Mi, a.who, a.ph) * accel;
        if d.u(0) < prob(h) as f64 {
            let p_t = (c.mi_cf_t.at(a.who.age) * fr).min(0.9);
            let p_u = c.mi_cf_u.at(a.who.age).max(p_t);
            let mut lines = vec![
                Line::emergent(S::Emergency, 1.0, sh.w_emergency),
                Line::emergent(S::InpatientMedical, c.mi_days, sh.w_inpatient),
                Line::emergent(S::Imaging, 1.0, sh.w_diagnostic * 0.5),
                Line::emergent(S::Lab, 2.0, sh.w_diagnostic * 0.5),
            ];
            if d.u(3) < c.mi_pci_share as f64 {
                lines.push(Line::emergent(S::InpatientSurgical, c.mi_pci_units, sh.w_procedure));
            }
            self.emit_episode(a, code::MI, &lines, p_t, p_u, 0, 0.10, 1.5, (2, 0.8));
        }
        // Stroke.
        let h = c.st_inc.at(a.who.age, a.who.female) * self.risk.mult(Out::StrokeEvent, a.who, a.ph) * accel;
        if d.u(1) < prob(h) as f64 {
            let p_t = (c.st_cf_t.at(a.who.age) * fr).min(0.9);
            let p_u = c.st_cf_u.at(a.who.age).max(p_t);
            let mut lines = vec![
                Line::emergent(S::Emergency, 1.0, sh.w_emergency),
                Line::emergent(S::InpatientMedical, c.st_days, sh.w_inpatient),
                Line::emergent(S::Imaging, 2.0, sh.w_diagnostic * 0.5),
                Line::emergent(S::Lab, 2.0, sh.w_diagnostic * 0.5),
            ];
            if d.u(4) < c.st_proc_share as f64 {
                lines.push(Line::emergent(S::InpatientSurgical, c.st_proc_units, sh.w_procedure));
            }
            self.emit_episode(a, code::STROKE, &lines, p_t, p_u, 0, 0.15, 2.0, (3, 0.9));
        }
        // Heart-failure decompensation.
        let hf = *a.ph.cond(Cond::HeartFailure);
        if hf.has() {
            let m = if hf.controlled() { 1.0 } else { c.hf_unctrl };
            let h = c.hf_rate[hf.stage as usize - 1] * m * accel;
            if d.u(2) < prob(h) as f64 {
                let p_t = (c.hf_cf_t.at(a.who.age) * fr).min(0.9);
                let p_u = c.hf_cf_u.at(a.who.age).max(p_t);
                let lines = [
                    Line::emergent(S::Emergency, 1.0, sh.w_emergency),
                    Line::emergent(S::InpatientMedical, c.hf_days, sh.w_inpatient + sh.w_procedure),
                    Line::emergent(S::Lab, 2.0, sh.w_diagnostic * 0.5),
                    Line::emergent(S::Imaging, 1.0, sh.w_diagnostic * 0.5),
                ];
                self.emit_episode(a, code::HF_DECOMP, &lines, p_t, p_u, hf.stage, 0.05, 1.5, (2, 0.7));
            }
        }
        let _ = U::Emergent;
    }

    /// Consequences of a survived heart attack.
    pub(crate) fn done_mi(&self, a: &mut ApplyArgs, o: &Outcome) {
        let c = &self.cvd;
        let s = &mut a.ph.c[Cond::Cad.idx()];
        if !s.has() {
            *s = CondState { stage: 1, flags: fl::DX, months: 0, a: 255, b: 0 };
        } else {
            s.set_flag(fl::DX, true);
        }
        a.ph.frailty = (a.ph.frailty + 0.02 + 0.04 * o.failed_share).min(1.0);
        a.ph.dis_perm = (a.ph.dis_perm + 0.06 * o.failed_share).min(0.9);
        let mut d = Draws::new(a.clk, a.who_id, salt::SEQUELA);
        if d.hit(0, c.mi_rehab_share) && o.any_received {
            a.ph.rehab_due = 1;
            a.ph.rehab_units = 12;
        }
        // A heart attack also starts or worsens heart failure with some probability.
        if o.failed_share > 0.0 && d.hit(1, 0.10 * o.failed_share) && !a.ph.cond(Cond::HeartFailure).has() {
            a.ph.c[Cond::HeartFailure.idx()] = CondState { stage: 1, flags: fl::DX, months: 0, a: 255, b: 0 };
        }
    }

    /// Consequences of a survived stroke: the deficit depends on timely treatment.
    pub(crate) fn done_stroke(&self, a: &mut ApplyArgs, o: &Outcome) {
        let c = &self.cvd;
        let fs = o.failed_share;
        let w: [f32; 3] = std::array::from_fn(|i| c.st_sev_t[i] * (1.0 - fs) + c.st_sev_u[i] * fs);
        let mut d = Draws::new(a.clk, a.who_id, salt::SEQUELA);
        let sev = pick(d.u(2), &w) as u8; // 0 mild, 1 moderate, 2 severe
        let s = &mut a.ph.c[Cond::StrokeHx.idx()];
        let new_stage = sev + 1;
        if !s.has() {
            *s = CondState { stage: new_stage, flags: fl::DX, months: 0, a: 255, b: 0 };
        } else {
            s.stage = s.stage.max(new_stage);
            s.set_flag(fl::DX, true);
        }
        a.ph.frailty = (a.ph.frailty + 0.03 * (sev as f32 + 1.0)).min(1.0);
        if sev >= 1 && o.any_received {
            a.ph.rehab_due = 1;
            a.ph.rehab_units = (c.st_rehab_units as u32).min(255) as u8;
        }
    }

    /// Consequences of a survived decompensation.
    pub(crate) fn done_hf(&self, a: &mut ApplyArgs, o: &Outcome) {
        let _ = o;
        let c = &self.cvd;
        let mut d = Draws::new(a.clk, a.who_id, salt::SEQUELA);
        let s = &mut a.ph.c[Cond::HeartFailure.idx()];
        if s.has() {
            s.set_flag(fl::DX, true);
            if s.stage < 3 && d.hit(3, c.hf_stage_up) {
                s.stage += 1;
            }
        }
        a.ph.frailty = (a.ph.frailty + 0.02).min(1.0);
    }

    /// Cause and quality sensitivity of an acute code of this module.
    pub(crate) fn cvd_acute(&self, code: u16) -> Option<(Cause, f32)> {
        match code {
            100 => Some((Cause::AcuteMi, self.cvd.mi_kq)),
            101 => Some((Cause::Stroke, self.cvd.st_kq)),
            102 => Some((Cause::HeartDisease, self.cvd.hf_kq)),
            _ => None,
        }
    }
}

#[allow(dead_code)]
fn _unused(_: AcuteRec) {}
