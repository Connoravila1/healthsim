//! Injuries (accidents) by age: minor, moderate and major.
//!
//! * **Minor**: urgent care, a primary-care visit or a telehealth visit.
//! * **Moderate**: emergency visit with imaging; some need ambulatory surgery
//!   (fracture repair).
//! * **Major**: trauma with emergency care and inpatient surgery; a share are
//!   hip fractures of older people. Case fatality rises steeply with age and
//!   frailty, and with no care. Survivors keep a disability that is larger if
//!   care failed, and are frailer afterwards.
//!
//! All tiers share the relative risks of `health.rr.injury_major.*`
//! (substance use, dementia, frailty). Violence and self-harm are in the
//! suicide hazard or the background hazard, not here.

use crate::acute::{Line, Outcome};
use crate::common::*;
use crate::curves::{AgeCurve, Loader, SexCurve, prob};
use crate::draws::Draws;
use crate::params::{ApplyArgs, Args, Params};
use crate::risk::Out;
use hs_core::care::{ServiceLine as S, Urgency as U};

/// Injury parameters.
#[derive(Clone, Debug)]
pub struct InjuryParams {
    /// Minor injuries per month.
    pub minor: SexCurve,
    /// Moderate injuries per month.
    pub moderate: SexCurve,
    /// Major injuries per month.
    pub major: SexCurve,
    /// Shares of minor injuries seen in urgent care, primary care, telehealth.
    pub minor_mix: [f32; 3],
    /// Share of moderate injuries that need ambulatory surgery.
    pub moderate_surgery: f32,
    /// Share of major injuries at age 65+ that are hip fractures.
    pub hip_share_old: f32,
    /// Major-injury death with timely care, by age.
    pub major_cf_t: AgeCurve,
    /// ... without care.
    pub major_cf_u: AgeCurve,
    /// Multipliers of the major-injury death probabilities for women and men under 45 (fading to 1 at 65).
    pub major_cf_sex: [f32; 2],
    /// Quality sensitivity.
    pub major_kq: f32,
    /// Inpatient days (surgery included) of a major injury.
    pub major_days: f32,
    /// Inpatient days of a hip fracture.
    pub hip_days: f32,
    /// Rehabilitation units after major injury.
    pub rehab_units: f32,
    /// Permanent disability of a major-injury survivor with timely care.
    pub major_dis: f32,
    /// ... if the care failed.
    pub major_dis_failed: f32,
    /// Frailty added by a hip fracture.
    pub hip_frailty: f32,
}

impl InjuryParams {
    /// Load.
    pub fn load(ld: &Loader) -> Self {
        InjuryParams {
            minor: ld.sex_curve("health.injury.minor_per1000", 1.0 / 12_000.0),
            moderate: ld.sex_curve("health.injury.moderate_per1000", 1.0 / 12_000.0),
            major: ld.sex_curve("health.injury.major_per1000", 1.0 / 12_000.0),
            minor_mix: [
                ld.f("health.injury.minor_share_urgent_care"),
                ld.f("health.injury.minor_share_primary_care"),
                ld.f("health.injury.minor_share_telehealth"),
            ],
            moderate_surgery: ld.f("health.injury.moderate_surgery_share"),
            hip_share_old: ld.f("health.injury.hip_fracture_share_65plus"),
            major_cf_t: ld.curve("health.injury.major_case_fatality_treated", 1.0),
            major_cf_u: ld.curve("health.injury.major_case_fatality_untreated", 1.0),
            major_cf_sex: [ld.f("health.injury.major_case_fatality_female_mult"), ld.f("health.injury.major_case_fatality_male_mult")],
            major_kq: ld.f("health.injury.major_quality_sensitivity"),
            major_days: ld.f("health.injury.major_inpatient_days"),
            hip_days: ld.f("health.injury.hip_inpatient_days"),
            rehab_units: ld.f("health.injury.rehab_units"),
            major_dis: ld.f("health.injury.major_disability_treated"),
            major_dis_failed: ld.f("health.injury.major_disability_failed"),
            hip_frailty: ld.f("health.injury.hip_fracture_frailty"),
        }
    }
}

impl Params {
    /// Injury events.
    pub(crate) fn step_injury(&self, a: &mut Args) {
        let mut d = Draws::new(a.clk, a.who.id, salt::INJURY);
        let i = &self.injury;
        let now = a.clk.month;
        let sh = &self.gp.shapes;
        let m = self.risk.mult(Out::InjuryMajor, a.who, a.ph);
        // Minor.
        if d.u(0) < prob(i.minor.at(a.who.age, a.who.female) * m) as f64 {
            let svc = [S::UrgentCare, S::PrimaryCare, S::Telehealth][pick(d.u(3), &i.minor_mix)];
            let ep = a.ph.new_episode(a.who.id);
            a.e.need(a.who, now, ep, code::INJURY_MINOR, svc, U::Urgent, 1.0, false, 0, cons(0.0002, 0.002, 0.0, 1.3));
            a.ph.acute_left = a.ph.acute_left.max(1);
            a.ph.acute_loss = a.ph.acute_loss.max(0.2);
        }
        // Moderate.
        if d.u(1) < prob(i.moderate.at(a.who.age, a.who.female) * m) as f64 {
            let ep = a.ph.new_episode(a.who.id);
            let cs = cons(0.001, 0.01, 0.0, 1.5);
            a.e.need(a.who, now, ep, code::INJURY_MODERATE, S::Emergency, U::Urgent, 1.0, false, 0, cs);
            a.e.need(a.who, now, ep, code::INJURY_MODERATE, S::Imaging, U::Urgent, 1.0, false, 0, cs);
            if d.u(4) < i.moderate_surgery as f64 {
                a.e.need(a.who, now, ep, code::INJURY_MODERATE, S::OutpatientSurgery, U::Urgent, 1.0, false, 1, cs);
            }
            a.ph.acute_left = a.ph.acute_left.max(2);
            a.ph.acute_loss = a.ph.acute_loss.max(0.5);
        }
        // Major.
        if d.u(2) < prob(i.major.at(a.who.age, a.who.female) * m) as f64 {
            let hip = a.who.age >= 65 && d.u(5) < i.hip_share_old as f64;
            let fr = 1.0 + self.cvd.frail_cf * a.ph.frailty;
            let fade = ((65.0 - a.who.age as f32) / 20.0).clamp(0.0, 1.0);
            let sm = 1.0 + (i.major_cf_sex[!a.who.female as usize] - 1.0) * fade;
            let p_t = (i.major_cf_t.at(a.who.age) * fr * sm).min(0.9);
            let p_u = (i.major_cf_u.at(a.who.age) * sm).min(0.95).max(p_t);
            let days = if hip { i.hip_days } else { i.major_days };
            let lines = [
                Line::emergent(S::Emergency, 1.0, sh.w_emergency),
                Line::emergent(S::InpatientSurgical, days, sh.w_inpatient + sh.w_procedure),
                Line::emergent(S::Imaging, 2.0, sh.w_diagnostic * 0.5),
                Line::emergent(S::Lab, 2.0, sh.w_diagnostic * 0.5),
            ];
            self.emit_episode(a, code::INJURY_MAJOR, &lines, p_t, p_u, hip as u8, i.major_dis_failed, 2.0, (3, 0.9));
        }
    }

    /// Consequences of a survived major injury.
    pub(crate) fn done_injury(&self, a: &mut ApplyArgs, o: &Outcome, hip: bool) {
        let i = &self.injury;
        let dis = i.major_dis + (i.major_dis_failed - i.major_dis) * o.failed_share;
        a.ph.dis_perm = (a.ph.dis_perm + dis).min(0.9);
        a.ph.frailty = (a.ph.frailty + if hip { i.hip_frailty } else { 0.02 }).min(1.0);
        a.ph.acute_left = a.ph.acute_left.max(3);
        if o.any_received {
            a.ph.rehab_due = 1;
            a.ph.rehab_units = (i.rehab_units * if hip { 1.5 } else { 1.0 }).min(255.0) as u8;
        }
    }

    /// Cause and quality sensitivity of the acute codes of this module.
    pub(crate) fn injury_acute(&self, code: u16) -> Option<(Cause, f32)> {
        (code == 107).then_some((Cause::Injury, self.injury.major_kq))
    }
}
