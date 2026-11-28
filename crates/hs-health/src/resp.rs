//! COPD and asthma exacerbations.
//!
//! COPD and asthma are generic conditions (onset, stage, control). This module
//! adds exacerbations: monthly events whose rate depends on stage and on
//! whether maintenance inhalers are being taken. A moderate exacerbation is
//! managed with urgent care and oral steroids; a severe one needs the
//! emergency department and an admission and has a case fatality that
//! rises with age and with frailty and that rises steeply with no care.

use crate::acute::Line;
use crate::common::*;
use crate::curves::{AgeCurve, Loader, prob};
use crate::draws::Draws;
use crate::params::{Args, Params};
use crate::risk::Out;
use hs_core::care::{ServiceLine as S, Urgency as U};

/// Respiratory parameters.
#[derive(Clone, Debug)]
pub struct RespParams {
    /// COPD exacerbations per month by stage, when controlled.
    pub copd_rate: [f32; 3],
    /// Share of COPD exacerbations that are severe, by stage.
    pub copd_severe: [f32; 3],
    /// Multiplier on the rate when not controlled.
    pub copd_unctrl: f32,
    /// Severe COPD exacerbation death with care, by age.
    pub copd_cf_t: AgeCurve,
    /// ... without care.
    pub copd_cf_u: AgeCurve,
    /// Quality sensitivity.
    pub copd_kq: f32,
    /// Inpatient days of a severe exacerbation.
    pub copd_days: f32,
    /// Asthma exacerbations per month, controlled.
    pub asthma_ctrl: f32,
    /// ... not controlled.
    pub asthma_unctrl: f32,
    /// Share of asthma exacerbations that are severe.
    pub asthma_severe: f32,
    /// Severe asthma death with care.
    pub asthma_cf_t: f32,
    /// ... without care.
    pub asthma_cf_u: f32,
    /// Quality sensitivity.
    pub asthma_kq: f32,
    /// Inpatient days of a severe asthma exacerbation.
    pub asthma_days: f32,
    /// Death probability of a moderate exacerbation with care.
    pub moderate_cf_t: f32,
    /// ... without care.
    pub moderate_cf_u: f32,
    /// Exponent of the age ramp of the moderate-exacerbation death probabilities (full value from 65).
    pub moderate_age_exp: f32,
}

impl RespParams {
    /// Load.
    pub fn load(ld: &Loader) -> Self {
        let a3 = |k: &str| -> [f32; 3] { std::array::from_fn(|i| ld.f(&format!("{k}.s{}", i + 1))) };
        RespParams {
            copd_rate: a3("health.copd.exacerbations_annual").map(|x| x / 12.0),
            copd_severe: a3("health.copd.severe_share"),
            copd_unctrl: ld.f("health.copd.exacerbation_uncontrolled_mult"),
            copd_cf_t: ld.curve("health.copd.severe_exacerbation_case_fatality_treated", 1.0),
            copd_cf_u: ld.curve("health.copd.severe_exacerbation_case_fatality_untreated", 1.0),
            copd_kq: ld.f("health.copd.exacerbation_quality_sensitivity"),
            copd_days: ld.f("health.copd.severe_inpatient_days"),
            asthma_ctrl: ld.f("health.asthma.exacerbations_annual_controlled") / 12.0,
            asthma_unctrl: ld.f("health.asthma.exacerbations_annual_uncontrolled") / 12.0,
            asthma_severe: ld.f("health.asthma.severe_share"),
            asthma_cf_t: ld.f("health.asthma.severe_case_fatality_treated"),
            asthma_cf_u: ld.f("health.asthma.severe_case_fatality_untreated"),
            asthma_kq: ld.f("health.asthma.quality_sensitivity"),
            asthma_days: ld.f("health.asthma.severe_inpatient_days"),
            moderate_cf_t: ld.f("health.respiratory.moderate_case_fatality_treated"),
            moderate_cf_u: ld.f("health.respiratory.moderate_case_fatality_untreated"),
            moderate_age_exp: ld.f("health.respiratory.moderate_case_fatality_age_exponent"),
        }
    }
}

impl Params {
    /// Exacerbations of COPD and asthma.
    pub(crate) fn step_resp(&self, a: &mut Args) {
        let copd = *a.ph.cond(Cond::Copd);
        let asthma = *a.ph.cond(Cond::Asthma);
        if !copd.has() && !asthma.has() {
            return;
        }
        let r = &self.resp;
        let sh = &self.gp.shapes;
        let mut d = Draws::new(a.clk, a.who.id, salt::RESP);
        let accel = if a.ph.accel_left > 0 { 1.0 + a.ph.accel } else { 1.0 };
        let fr = 1.0 + self.cvd.frail_cf * a.ph.frailty;
        let em = self.risk.mult(Out::Exacerbation, a.who, a.ph);
        if copd.has() {
            let st = copd.stage as usize - 1;
            let h = r.copd_rate[st] * if copd.controlled() { 1.0 } else { r.copd_unctrl } * accel * em;
            if d.u(0) < prob(h) as f64 {
                if d.u(1) < r.copd_severe[st] as f64 {
                    let p_t = (r.copd_cf_t.at(a.who.age) * fr).min(0.9);
                    let p_u = r.copd_cf_u.at(a.who.age).max(p_t);
                    let lines = [
                        Line::emergent(S::Emergency, 1.0, sh.w_emergency),
                        Line::emergent(S::InpatientMedical, r.copd_days, sh.w_inpatient + sh.w_procedure),
                        Line::emergent(S::Imaging, 1.0, sh.w_diagnostic * 0.5),
                        Line::emergent(S::Lab, 2.0, sh.w_diagnostic * 0.5),
                    ];
                    self.emit_episode(a, code::COPD_EXAC, &lines, p_t, p_u, 1, 0.05, 1.8, (2, 0.5));
                } else {
                    self.moderate_exacerbation(a, code::COPD_EXAC, 2);
                }
            }
        }
        if asthma.has() {
            let h = if asthma.controlled() { r.asthma_ctrl } else { r.asthma_unctrl } * accel * em;
            if d.u(2) < prob(h) as f64 {
                if d.u(3) < r.asthma_severe as f64 {
                    let lines = [
                        Line::emergent(S::Emergency, 1.0, sh.w_emergency + sh.w_inpatient),
                        Line::emergent(S::InpatientMedical, r.asthma_days, sh.w_procedure),
                        Line::emergent(S::Lab, 1.0, sh.w_diagnostic),
                    ];
                    self.emit_episode(a, code::ASTHMA_EXAC, &lines, r.asthma_cf_t, r.asthma_cf_u, 1, 0.03, 1.5, (1, 0.4));
                } else {
                    self.moderate_exacerbation(a, code::ASTHMA_EXAC, 1);
                }
            }
        }
    }

    fn moderate_exacerbation(&self, a: &mut Args, c: hs_core::care::ConditionCode, work: u8) {
        let r = &self.resp;
        let lines = [
            Line::new(S::UrgentCare, 1.0, U::Urgent, 0.8, 0),
            Line::new(S::PharmacyGeneric, 0.5, U::Urgent, 0.2, 0),
        ];
        let ramp = (a.who.age as f32 / 65.0).powf(r.moderate_age_exp).clamp(0.05, 1.0);
        self.emit_episode(a, c, &lines, r.moderate_cf_t * ramp, r.moderate_cf_u * ramp, 0, 0.01, 1.3, (work, 0.3));
    }

    /// Cause and quality sensitivity of the acute codes of this module.
    pub(crate) fn resp_acute(&self, code: u16) -> Option<(Cause, f32)> {
        match code {
            110 => Some((Cause::Copd, self.resp.copd_kq)),
            111 => Some((Cause::Asthma, self.resp.asthma_kq)),
            _ => None,
        }
    }
}
