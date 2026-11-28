//! Mental illness and substance use: suicide risk, psychiatric crises and overdose.
//!
//! Depression/anxiety, serious mental illness and substance use disorders are
//! generic conditions ([`crate::chronic`]) whose treatment is therapy and
//! drugs. This module adds
//!
//! * **suicide**, a mortality hazard from age/sex rates (CDC WISQARS) times a
//!   relative risk for the person's conditions; treatment multiplies it by
//!   `suicide_treated_factor`, so untreated illness carries a hazard that
//!   the counterfactual (treated) world does not;
//! * **psychiatric crises** in serious mental illness (emergency department
//!   and admission), more frequent when untreated;
//! * **overdose** events in substance use disorder (emergent; far deadlier
//!   without emergency care), more frequent with opioid use disorder and
//!   when untreated.

use crate::acute::Line;
use crate::common::*;
use crate::curves::{AgeCurve, Loader, SexCurve, prob};
use crate::draws::Draws;
use crate::params::{Args, Params};
use crate::risk::Out;
use crate::state::PersonHealth;
use hs_core::care::{ServiceLine as S, Urgency as U};

/// Mental-health parameters.
#[derive(Clone, Debug)]
pub struct MentalParams {
    /// Suicide hazard per month for a person with no mental illness (relative risks are normalised).
    pub suicide: SexCurve,
    /// Multiplier on the suicide hazard when depression or serious mental illness is treated.
    pub suicide_treated: f32,
    /// Psychiatric crises per month, serious mental illness, treated.
    pub crisis_ctrl: f32,
    /// ... not controlled.
    pub crisis_unctrl: f32,
    /// Inpatient days of a crisis.
    pub crisis_days: f32,
    /// Death probability of a crisis with care.
    pub crisis_cf_t: f32,
    /// ... without care.
    pub crisis_cf_u: f32,
    /// Overdose events per month: alcohol and other (stage 1).
    pub od_other: f32,
    /// ... opioid use disorder, in treatment.
    pub od_opioid_treated: f32,
    /// ... opioid use disorder, untreated.
    pub od_opioid_untreated: f32,
    /// Death probability of an overdose with emergency care, by age.
    pub od_cf_t: AgeCurve,
    /// ... without care.
    pub od_cf_u: AgeCurve,
    /// Quality sensitivity.
    pub od_kq: f32,
    /// Inpatient days after an overdose.
    pub od_days: f32,
}

impl MentalParams {
    /// Load.
    pub fn load(ld: &Loader) -> Self {
        MentalParams {
            suicide: ld.sex_curve("health.suicide.rate_per1000", 1.0 / 12_000.0),
            suicide_treated: ld.f("health.suicide.treated_factor"),
            crisis_ctrl: ld.f("health.smi.crises_annual_controlled") / 12.0,
            crisis_unctrl: ld.f("health.smi.crises_annual_uncontrolled") / 12.0,
            crisis_days: ld.f("health.smi.crisis_inpatient_days"),
            crisis_cf_t: ld.f("health.smi.crisis_case_fatality_treated"),
            crisis_cf_u: ld.f("health.smi.crisis_case_fatality_untreated"),
            od_other: ld.f("health.substance_use.overdoses_annual_other") / 12.0,
            od_opioid_treated: ld.f("health.substance_use.overdoses_annual_opioid_treated") / 12.0,
            od_opioid_untreated: ld.f("health.substance_use.overdoses_annual_opioid_untreated") / 12.0,
            od_cf_t: ld.curve("health.substance_use.overdose_case_fatality_treated", 1.0),
            od_cf_u: ld.curve("health.substance_use.overdose_case_fatality_untreated", 1.0),
            od_kq: ld.f("health.substance_use.overdose_quality_sensitivity"),
            od_days: ld.f("health.substance_use.overdose_inpatient_days"),
        }
    }
}

impl Params {
    /// Suicide hazard of one person-month.
    pub(crate) fn suicide_hazard(&self, who: &Who, ph: &PersonHealth, hz: &mut HazSet) {
        if who.age < 10 {
            return;
        }
        let base = self.mental.suicide.at(who.age, who.female);
        if base <= 0.0 {
            return;
        }
        let h = base * self.risk.mult(Out::Suicide, who, ph);
        let dep = ph.cond(Cond::Depression);
        let smi = ph.cond(Cond::Smi);
        let has = dep.has() || smi.has();
        let treated = (dep.has() && dep.flag(crate::state::fl::TREATED)) || (smi.has() && smi.flag(crate::state::fl::TREATED));
        let tf = self.mental.suicide_treated;
        let actual = if has && treated { h * tf } else { h };
        let cf = if has { h * tf } else { h };
        hz.add(Cause::Suicide, Haz { cf, forgone: actual - cf, delayed: 0.0, quality: 0.0 });
    }

    /// Psychiatric crises and overdoses.
    pub(crate) fn step_mental(&self, a: &mut Args) {
        let smi = *a.ph.cond(Cond::Smi);
        let sud = *a.ph.cond(Cond::SubstanceUse);
        if !smi.has() && !sud.has() {
            return;
        }
        let m = &self.mental;
        let sh = &self.gp.shapes;
        let mut d = Draws::new(a.clk, a.who.id, salt::MENTAL);
        let accel = if a.ph.accel_left > 0 { 1.0 + a.ph.accel } else { 1.0 };
        if smi.has() {
            let h = if smi.controlled() { m.crisis_ctrl } else { m.crisis_unctrl } * accel;
            if d.u(0) < prob(h) as f64 {
                let lines = [
                    Line::emergent(S::Emergency, 1.0, sh.w_emergency),
                    Line::emergent(S::InpatientMedical, m.crisis_days, sh.w_inpatient),
                    Line::new(S::MentalHealth, 3.0, U::Urgent, sh.w_procedure, 0),
                ];
                self.emit_episode(a, code::PSYCH_CRISIS, &lines, m.crisis_cf_t, m.crisis_cf_u, 0, 0.05, 1.5, (2, 0.7));
            }
        }
        if sud.has() {
            let h = if sud.stage >= 2 {
                if sud.flag(crate::state::fl::TREATED) { m.od_opioid_treated } else { m.od_opioid_untreated }
            } else {
                m.od_other
            } * accel
                * self.risk.mult(Out::Overdose, a.who, a.ph);
            if d.u(1) < prob(h) as f64 {
                let fr = 1.0 + self.cvd.frail_cf * a.ph.frailty;
                let p_t = (m.od_cf_t.at(a.who.age) * fr).min(0.9);
                let p_u = m.od_cf_u.at(a.who.age).max(p_t);
                let lines = [
                    Line::emergent(S::Emergency, 1.0, sh.w_emergency + sh.w_procedure),
                    Line::emergent(S::InpatientMedical, m.od_days, sh.w_inpatient),
                    Line::emergent(S::Lab, 2.0, sh.w_diagnostic),
                ];
                self.emit_episode(a, code::OVERDOSE, &lines, p_t, p_u, sud.stage, 0.02, 1.4, (1, 0.5));
            }
        }
    }

    /// Cause and quality sensitivity of the acute codes of this module.
    pub(crate) fn mental_acute(&self, code: u16) -> Option<(Cause, f32)> {
        match code {
            109 => Some((Cause::SubstanceUse, self.mental.od_kq)),
            112 => Some((Cause::Suicide, 0.3)),
            _ => None,
        }
    }
}
