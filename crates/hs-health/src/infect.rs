//! Infections: routine acute illness, pneumonia and sepsis, and pandemics.
//!
//! * **Routine acute illness** (colds, gastroenteritis, urinary infections): a
//!   high-frequency source of primary-care, urgent-care and telehealth demand.
//!   Forgone care usually costs nothing but raises, for a few months, the
//!   hazard of severe infection (a progression acceleration).
//! * **Severe infection** (pneumonia/sepsis): incidence depends on age,
//!   frailty, COPD, diabetes, smoking and vaccination; most cases need hospital
//!   care, a share are outpatient pneumonia, a share are ICU-level. Case
//!   fatality rises with age and frailty and with no care.
//! * **Pandemic**: driven by `Pandemic` shocks. The wave infects
//!   `attack_rate` of the susceptible population spread over its duration;
//!   an infection leads to symptomatic outpatient care, hospital ward care
//!   or ICU care with age-specific probabilities; the infection-fatality
//!   rate is read from `{ifr_by_age_ref}.a<knot>` and is the death rate when
//!   hospital care is received. Without hospital care death is several times
//!   likelier. Elective and preventive care is suspended for
//!   `elective_suspension_months`.

use crate::acute::{Line, Outcome};
use crate::common::*;
use crate::curves::{AgeCurve, Loader, SexCurve, prob};
use crate::draws::Draws;
use crate::params::{ApplyArgs, Args, Params};
use crate::risk::Out;
use crate::state::{Pandemic, vacc};
use hs_core::care::{ServiceLine as S, Urgency as U};
use hs_core::units::Month;

/// Infection parameters.
#[derive(Clone, Debug)]
pub struct InfectParams {
    /// Care-needing routine illnesses per year by age.
    pub minor_per_year: AgeCurve,
    /// Shares of routine illnesses seen in primary care, urgent care, telehealth, emergency department.
    pub minor_mix: [f32; 4],
    /// Share of routine illnesses that also need a prescription.
    pub minor_rx: f32,
    /// Progression acceleration applied to severe-infection hazard after forgone care for routine illness.
    pub minor_accel: f32,
    /// Annual death probability if routine illness care is forgone.
    pub minor_forgone_mort: f32,
    /// Severe infections per month.
    pub sev_inc: SexCurve,
    /// Share of severe infections that are outpatient pneumonia.
    pub sev_outpatient: f32,
    /// Share of hospitalised severe infections that are ICU-level.
    pub sev_icu: f32,
    /// Death with hospital care, by age.
    pub sev_cf_t: AgeCurve,
    /// Death with no care, by age.
    pub sev_cf_u: AgeCurve,
    /// Multiplier of the death probability for ICU-level infection.
    pub sev_icu_mult: f32,
    /// Death probability of outpatient pneumonia with care.
    pub out_cf_t: f32,
    /// ... without care.
    pub out_cf_u: f32,
    /// Quality sensitivity.
    pub sev_kq: f32,
    /// Ward days.
    pub sev_days: f32,
    /// ICU days.
    pub icu_days: f32,
    /// Risk reduction from influenza vaccination.
    pub eff_flu: f32,
    /// ... pneumococcal vaccination.
    pub eff_pneumo: f32,
    /// ... childhood series.
    pub eff_child: f32,
    /// Pandemic hospitalisation probability per infection, by age.
    pub pan_hosp: AgeCurve,
    /// Share of non-hospitalised infections that are symptomatic and seek outpatient care.
    pub pan_outpatient: f32,
    /// Share of hospitalised pandemic patients in ICU.
    pub pan_icu: f32,
    /// Multiplier of the death probability with no hospital care.
    pub pan_untreated_mult: f32,
    /// Ward days.
    pub pan_days: f32,
    /// ICU days.
    pub pan_icu_days: f32,
    /// Relative susceptibility of children (under 15).
    pub pan_child_susc: f32,
    /// Quality sensitivity of pandemic hospital deaths.
    pub pan_kq: f32,
}

impl InfectParams {
    /// Load.
    pub fn load(ld: &Loader) -> Self {
        InfectParams {
            minor_rx: ld.f("health.infection.minor_rx_share"),
            minor_per_year: ld.curve("health.infection.minor_illness_per_year", 1.0),
            minor_mix: [
                ld.f("health.infection.minor_share_primary_care"),
                ld.f("health.infection.minor_share_urgent_care"),
                ld.f("health.infection.minor_share_telehealth"),
                ld.f("health.infection.minor_share_emergency"),
            ],
            minor_accel: ld.f("health.infection.minor_forgone_acceleration"),
            minor_forgone_mort: ld.f("health.infection.minor_forgone_annual_mortality"),
            sev_inc: ld.sex_curve("health.infection.severe_per1000", 1.0 / 12_000.0),
            sev_outpatient: ld.f("health.infection.severe_outpatient_share"),
            sev_icu: ld.f("health.infection.severe_icu_share"),
            sev_cf_t: ld.curve("health.infection.severe_case_fatality_treated", 1.0),
            sev_cf_u: ld.curve("health.infection.severe_case_fatality_untreated", 1.0),
            sev_icu_mult: ld.f("health.infection.icu_case_fatality_mult"),
            out_cf_t: ld.f("health.infection.outpatient_case_fatality_treated"),
            out_cf_u: ld.f("health.infection.outpatient_case_fatality_untreated"),
            sev_kq: ld.f("health.infection.quality_sensitivity"),
            sev_days: ld.f("health.infection.ward_days"),
            icu_days: ld.f("health.infection.icu_days"),
            eff_flu: ld.f("health.infection.vaccine_effect_flu"),
            eff_pneumo: ld.f("health.infection.vaccine_effect_pneumococcal"),
            eff_child: ld.f("health.infection.vaccine_effect_childhood"),
            pan_hosp: ld.curve("health.pandemic.hospitalization_rate", 1.0),
            pan_outpatient: ld.f("health.pandemic.outpatient_care_share"),
            pan_icu: ld.f("health.pandemic.icu_share_of_hospitalized"),
            pan_untreated_mult: ld.f("health.pandemic.untreated_death_multiplier"),
            pan_days: ld.f("health.pandemic.ward_days"),
            pan_icu_days: ld.f("health.pandemic.icu_days"),
            pan_child_susc: ld.f("health.pandemic.child_relative_susceptibility"),
            pan_kq: ld.f("health.pandemic.quality_sensitivity"),
        }
    }

    /// Multiplier on severe-infection incidence from vaccination.
    pub fn vaccine_factor(&self, vacc_bits: u8, age: u32) -> f32 {
        let mut f = 1.0;
        if vacc_bits & vacc::FLU != 0 {
            f *= 1.0 - self.eff_flu;
        }
        if vacc_bits & vacc::PNEUMO != 0 && age >= 65 {
            f *= 1.0 - self.eff_pneumo;
        }
        if vacc_bits & vacc::CHILD != 0 && age < 5 {
            f *= 1.0 - self.eff_child;
        }
        f
    }
}

/// A pandemic wave in progress.
#[derive(Clone, Debug)]
pub struct Wave {
    /// Index (also salts the wave's random stream).
    pub id: u32,
    /// First month.
    pub start: Month,
    /// Infection-fatality rate by age.
    pub ifr: AgeCurve,
    /// Probability of infection in each month of the wave for those still susceptible.
    pub monthly_p: Vec<f32>,
}

impl Wave {
    /// A bell-shaped wave: attack rate `attack` spread over `duration` months.
    pub fn new(id: u32, start: Month, attack: f32, duration: u32, ifr: AgeCurve) -> Wave {
        let n = duration.max(1) as usize;
        // Triangular weight profile peaking in the middle.
        let raw: Vec<f32> = (0..n).map(|i| 0.2 + tri(i, n)).collect();
        let tot: f32 = raw.iter().sum();
        let mut cum = 0.0;
        let monthly_p = raw
            .iter()
            .map(|w| {
                let share = w / tot;
                let p = (attack * share / (1.0 - attack * cum).max(1e-3)).clamp(0.0, 1.0);
                cum += share;
                p
            })
            .collect();
        Wave { id, start, ifr, monthly_p }
    }

    /// Infection probability this month for a susceptible person, if the wave is active.
    pub fn p_now(&self, now: Month) -> Option<f32> {
        let k = now.0.checked_sub(self.start.0)? as usize;
        self.monthly_p.get(k).copied()
    }
}

fn tri(i: usize, n: usize) -> f32 {
    let x = (i as f32 + 0.5) / n as f32;
    2.0 * (1.0 - (2.0 * x - 1.0).abs())
}

impl Params {
    /// Routine illness, severe infections and pandemic infection.
    pub(crate) fn step_infection(&self, a: &mut Args, waves: &[Wave]) {
        let inf = &self.infect;
        let now = a.clk.month;
        let sh = &self.gp.shapes;
        if a.ph.pandemic == Pandemic::Infected {
            a.ph.pandemic = Pandemic::Recovered;
        }
        let mut d = Draws::new(a.clk, a.who.id, salt::INFECT);
        let accel = if a.ph.accel_left > 0 { 1.0 + a.ph.accel } else { 1.0 };
        // Routine illness.
        let h = inf.minor_per_year.at(a.who.age) / 12.0;
        if d.u(0) < prob(h) as f64 {
            let svc = [S::PrimaryCare, S::UrgentCare, S::Telehealth, S::Emergency][pick(d.u(1), &inf.minor_mix)];
            let ep = a.ph.new_episode(a.who.id);
            let c = cons(inf.minor_forgone_mort, 0.0, inf.minor_accel, 1.5);
            let urg = U::Urgent;
            a.e.need(a.who, now, ep, code::MINOR_ILLNESS, svc, urg, 1.0, svc == S::PrimaryCare || svc == S::Telehealth, 0, c);
            if d.u(8) < inf.minor_rx as f64 {
                a.e.need(a.who, now, ep, code::MINOR_ILLNESS, S::PharmacyGeneric, U::Urgent, 1.0, true, 0, c);
            }
            a.ph.acute_left = a.ph.acute_left.max(1);
            a.ph.acute_loss = a.ph.acute_loss.max(0.35);
        }
        // Severe infection.
        let h = inf.sev_inc.at(a.who.age, a.who.female)
            * self.risk.mult(Out::SevereInfection, a.who, a.ph)
            * inf.vaccine_factor(a.ph.vacc, a.who.age)
            * accel;
        if d.u(2) < prob(h) as f64 {
            let fr = 1.0 + self.cvd.frail_cf * a.ph.frailty;
            let u_kind = d.u(3);
            if u_kind < inf.sev_outpatient as f64 {
                let lines = [
                    Line::new(S::UrgentCare, 1.0, U::Urgent, 0.7, 0),
                    Line::new(S::Imaging, 1.0, U::Urgent, 0.15, 0),
                    Line::new(S::PharmacyGeneric, 1.0, U::Urgent, 0.15, 0),
                ];
                self.emit_episode(a, code::SEVERE_INFECTION, &lines, inf.out_cf_t * fr, inf.out_cf_u.max(inf.out_cf_t * fr), 0, 0.01, 2.0, (1, 0.5));
            } else {
                let icu = d.u(4) < inf.sev_icu as f64;
                let mult = if icu { inf.sev_icu_mult } else { 1.0 };
                let p_t = (inf.sev_cf_t.at(a.who.age) * fr * mult).min(0.9);
                let p_u = (inf.sev_cf_u.at(a.who.age) * mult).max(p_t).min(0.99);
                let days = if icu { inf.icu_days } else { inf.sev_days };
                let lines = [
                    Line::emergent(S::Emergency, 1.0, sh.w_emergency),
                    Line::emergent(S::InpatientMedical, days, sh.w_inpatient + sh.w_procedure),
                    Line::emergent(S::Imaging, 1.0, sh.w_diagnostic * 0.5),
                    Line::emergent(S::Lab, 3.0, sh.w_diagnostic * 0.5),
                ];
                self.emit_episode(a, code::SEVERE_INFECTION, &lines, p_t, p_u, 1 + icu as u8, 0.03, 3.0, (2, 0.8));
            }
        }
        // Pandemic infection.
        if a.ph.pandemic == Pandemic::Susceptible && a.who.age < 120 {
            for w in waves {
                let Some(p) = w.p_now(now) else { continue };
                let susc = if a.who.age < 15 { inf.pan_child_susc } else { 1.0 };
                let mut dp = Draws::new(a.clk, a.who.id, salt::PANDEMIC + w.id * 8);
                if dp.u(0) < (p * susc) as f64 {
                    a.ph.pandemic = Pandemic::Infected;
                    a.e.ctr.pandemic_infections += 1;
                    a.e.event(a.who, EvKind::Pandemic, 0);
                    self.pandemic_case(a, w, &mut dp);
                    break;
                }
            }
        }
    }

    fn pandemic_case(&self, a: &mut Args, w: &Wave, dp: &mut Draws) {
        let inf = &self.infect;
        let sh = &self.gp.shapes;
        let age = a.who.age;
        let ifr = w.ifr.at(age);
        let p_hosp = inf.pan_hosp.at(age).max(ifr).min(1.0);
        let risk = self.risk.mult(Out::Pandemic, a.who, a.ph);
        let u = dp.u(1);
        if u < p_hosp as f64 {
            let icu = dp.u(2) < inf.pan_icu as f64;
            // Deaths happen among the hospitalised: IFR / P(hospitalised), raised in ICU.
            let base = (ifr / p_hosp.max(1e-6)) * risk * if icu { 1.8 } else { 0.7 };
            let p_t = base.min(0.9);
            let p_u = (p_t * inf.pan_untreated_mult).min(0.98).max(p_t);
            let days = if icu { inf.pan_icu_days } else { inf.pan_days };
            let lines = [
                Line::emergent(S::Emergency, 1.0, sh.w_emergency),
                Line::emergent(S::InpatientMedical, days, sh.w_inpatient + sh.w_procedure),
                Line::emergent(S::Imaging, 1.0, sh.w_diagnostic * 0.5),
                Line::emergent(S::Lab, 3.0, sh.w_diagnostic * 0.5),
            ];
            self.emit_episode(a, code::PANDEMIC_HOSP, &lines, p_t, p_u, 1 + icu as u8, 0.03, 3.0, (2, 0.9));
        } else if dp.u(3) < inf.pan_outpatient as f64 {
            let ep = a.ph.new_episode(a.who.id);
            let svc = [S::Telehealth, S::PrimaryCare, S::UrgentCare][pick(dp.u(4), &[0.4, 0.4, 0.2])];
            let c = cons(p_hosp * 0.3, 0.0, 0.5, 2.0);
            a.e.need(a.who, a.clk.month, ep, code::PANDEMIC_OUTPATIENT, svc, U::Urgent, 1.0, false, 0, c);
            a.ph.acute_left = a.ph.acute_left.max(1);
            a.ph.acute_loss = a.ph.acute_loss.max(0.4);
        }
    }

    /// Consequences of a survived severe infection.
    pub(crate) fn done_infection(&self, a: &mut ApplyArgs, o: &Outcome, rec_sev: u8) {
        let add = match rec_sev {
            2 => 0.06,
            1 => 0.03,
            _ => 0.005,
        };
        a.ph.frailty = (a.ph.frailty + add * (1.0 + o.failed_share)).min(1.0);
    }

    /// Cause and quality sensitivity of the acute codes of this module.
    pub(crate) fn infect_acute(&self, code: u16) -> Option<(Cause, f32)> {
        match code {
            103 => Some((Cause::Infection, self.infect.sev_kq)),
            114 => Some((Cause::Pandemic, self.infect.pan_kq)),
            _ => None,
        }
    }
}

#[allow(dead_code)]
type _Sc = SexCurve;
