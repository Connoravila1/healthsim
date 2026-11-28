//! Undifferentiated care: the demand that is not driven by a modelled condition.
//!
//! Most emergency visits, symptom work-ups, surgeries and hospital admissions in
//! the utilisation surveys (NHAMCS, NAMCS, MEPS, HCUP) are for problems this crate
//! does not model one by one (abdominal pain, appendicitis, gallstones, hernias,
//! eye surgery, gastrointestinal bleeding). They are generated here as age-and-sex
//! rates so that volumes by service line match the utilisation targets
//! (`health.utilization.*`, see `tests/sim.rs`). Each carries a small consequence
//! if forgone (a few percent of admissions would have been dangerous to leave), so a
//! system that refuses them shows a death toll, but a missed work-up almost never kills.
//!
//! # Simplifications
//! The mix is not tied to the person's conditions (a diabetic does not have more
//! abdominal surgery), and the outcome of a received need is neutral.

use crate::common::*;
use crate::curves::{AgeCurve, Loader, SexCurve, prob};
use crate::draws::Draws;
use crate::params::{Args, Params};
use hs_core::care::{ServiceLine as S, Urgency as U};

/// Rates and shares of undifferentiated care.
#[derive(Clone, Debug)]
pub struct GeneralCare {
    /// Other emergency visits per month.
    pub ed: SexCurve,
    /// Symptom work-ups per month.
    pub workup: SexCurve,
    /// Inpatient surgeries per month.
    pub inpatient_surgery: SexCurve,
    /// Ambulatory surgeries per month.
    pub outpatient_surgery: SexCurve,
    /// Medical admissions per month.
    pub admission: SexCurve,
    /// Acute generic prescription fills per month.
    pub acute_rx: SexCurve,
    /// Share of people on a specialty drug for an unmodelled condition (stable personal propensity).
    pub specialty_users: SexCurve,
    /// Physician-administered drug sessions (infusions, injections) per month for conditions that are not modelled.
    pub infusion: SexCurve,
    /// Share of work-ups seen by a specialist (the rest by primary care).
    pub workup_specialist: f32,
    /// Share of work-ups with imaging.
    pub workup_imaging: f32,
    /// Share of work-ups with laboratory tests.
    pub workup_lab: f32,
    /// Bed-days of an inpatient surgery.
    pub surgery_days: f32,
    /// Bed-days of a medical admission.
    pub admission_days: f32,
    /// Share of stays that are prolonged (intensive care, complications).
    pub long_stay_share: f32,
    /// Bed-days of a prolonged stay as a multiple of a usual one.
    pub long_stay_mult: f32,
    /// In-hospital death probability of a medical admission with care, by age.
    pub hospital_mortality: AgeCurve,
    /// Death probability of a needed admission that is not received, as a multiple of `hospital_mortality`.
    pub forgone_rr: f32,
    /// Share of emergency visits that would end in a hospital stay.
    pub ed_admit_share: f32,
    /// Death probability of an inpatient surgery relative to a medical admission.
    pub surgery_rel: f32,
    /// Death probability of going without a specialty drug, relative to a forgone admission.
    pub specialty_rel: f32,
    /// ... if the work-up is forgone.
    pub workup_forgone_mortality: f32,
}

impl GeneralCare {
    /// Load.
    pub fn load(ld: &Loader) -> Self {
        let c = |k: &str| ld.sex_curve(&format!("health.general_care.{k}_per1000"), 1.0 / 12_000.0);
        let f = |k: &str| ld.f(&format!("health.general_care.{k}"));
        GeneralCare {
            ed: c("emergency_visits"),
            workup: c("symptom_workups"),
            inpatient_surgery: c("inpatient_surgeries"),
            outpatient_surgery: c("outpatient_surgeries"),
            admission: c("medical_admissions"),
            acute_rx: c("acute_prescriptions"),
            specialty_users: ld.sex_curve("health.general_care.specialty_drug_users", 1.0),
            infusion: c("infusion_sessions"),
            workup_specialist: f("workup_specialist_share"),
            workup_imaging: f("workup_imaging_share"),
            workup_lab: f("workup_lab_share"),
            surgery_days: f("inpatient_surgery_days"),
            admission_days: f("medical_admission_days"),
            long_stay_share: f("long_stay_share"),
            long_stay_mult: f("long_stay_multiple"),
            hospital_mortality: ld.curve("health.general_care.hospital_mortality", 1.0),
            forgone_rr: f("forgone_mortality_rr"),
            ed_admit_share: f("emergency_admit_share"),
            surgery_rel: f("surgery_mortality_rel"),
            specialty_rel: f("specialty_drug_forgone_rel"),
            workup_forgone_mortality: f("workup_forgone_mortality"),
        }
    }
}

impl GeneralCare {
    /// Bed-days of a stay whose mean is `mean` days, given the uniform `u` of its draw. A share of stays is prolonged;
    /// the usual stay is shortened so that the mean over all stays stays `mean`.
    pub fn stay_days(&self, mean: f32, u: f64) -> f32 {
        let usual = mean / (1.0 + self.long_stay_share * (self.long_stay_mult - 1.0));
        if u < self.long_stay_share as f64 { usual * self.long_stay_mult } else { usual }
    }

    /// Death probability (12 months) if a needed admission at this age is forgone.
    pub fn admission_forgone_mortality(&self, age: u32) -> f32 {
        (self.hospital_mortality.at(age) * self.forgone_rr).min(0.5)
    }
    /// ... if an emergency visit for an undifferentiated problem is forgone (only the visits that would end in a stay are dangerous).
    pub fn ed_forgone_mortality(&self, age: u32) -> f32 {
        self.admission_forgone_mortality(age) * self.ed_admit_share
    }
    /// ... if an inpatient surgery is forgone.
    pub fn surgery_forgone_mortality(&self, age: u32) -> f32 {
        self.admission_forgone_mortality(age) * self.surgery_rel
    }
}

impl Params {
    /// Raise this month's undifferentiated care needs.
    pub(crate) fn step_general(&self, a: &mut Args) {
        let g = &self.general_care;
        let now = a.clk.month;
        let (age, female) = (a.who.age, a.who.female);
        let mut d = Draws::new(a.clk, a.who.id, salt::GENERAL);
        let seek = 0.6 + 0.8 * a.who.care_seeking;
        if d.u(0) < prob(g.ed.at(age, female) * self.disability_mult(a.who, 0)) as f64 {
            let ep = a.ph.new_episode(a.who.id);
            a.e.need(a.who, now, ep, code::GENERAL_ED, S::Emergency, U::Emergent, 1.0, false, 0, cons(g.ed_forgone_mortality(age), 0.001, 0.0, 1.2));
        }
        if d.u(1) < prob(g.admission.at(age, female) * self.disability_mult(a.who, 1)) as f64 {
            let ep = a.ph.new_episode(a.who.id);
            a.e.need(a.who, now, ep, code::GENERAL_ADMISSION, S::InpatientMedical, U::Urgent, g.stay_days(g.admission_days, d.u(10)), false, 0, cons(g.admission_forgone_mortality(age), 0.01, 0.0, 2.0));
        }
        // Specialty drugs for conditions that are not modelled (a stable subset of people, one fill a month).
        let mut pd = Draws::population(a.clk, a.who.id, salt::GENERAL);
        if pd.u(700) < g.specialty_users.at(age, female) as f64 {
            let ep = a.ph.new_episode(a.who.id);
            a.e.need(a.who, now, ep, code::GENERAL_SPECIALTY_RX, S::PharmacySpecialty, U::Maintenance, 1.0, false, 1, cons(g.admission_forgone_mortality(age) * g.specialty_rel, 0.01, 0.3, 1.5));
        }
        // Physician-administered drugs (Part B in Medicare): infusions and injections billed by the practice.
        if d.u(9) < prob(g.infusion.at(age, female)) as f64 {
            let ep = a.ph.new_episode(a.who.id);
            a.e.need(a.who, now, ep, code::GENERAL_INFUSION, S::OncologyChemo, U::Scheduled, 1.0, false, 1, cons(0.0005, 0.005, 0.2, 1.1));
        }
        if d.u(8) < prob(g.acute_rx.at(age, female)) as f64 {
            let ep = a.ph.new_episode(a.who.id);
            a.e.need(a.who, now, ep, code::GENERAL_RX, S::PharmacyGeneric, U::Urgent, 1.0, true, 0, cons(0.0005, 0.0, 0.1, 1.1));
        }
        if a.suspended {
            return;
        }
        if d.u(2) < prob(g.inpatient_surgery.at(age, female) * seek * self.disability_mult(a.who, 2)) as f64 {
            let ep = a.ph.new_episode(a.who.id);
            let c = cons(g.surgery_forgone_mortality(age), 0.01, 0.2, 1.5);
            a.e.need(a.who, now, ep, code::GENERAL_SURGERY, S::SpecialistVisit, U::Scheduled, 1.0, true, 2, c);
            a.e.need(a.who, now, ep, code::GENERAL_SURGERY, S::InpatientSurgical, U::Scheduled, g.stay_days(g.surgery_days, d.u(11)), true, 2, c);
        }
        if d.u(3) < prob(g.outpatient_surgery.at(age, female) * seek * self.disability_mult(a.who, 2)) as f64 {
            let ep = a.ph.new_episode(a.who.id);
            let c = cons(g.surgery_forgone_mortality(age) * 0.1, 0.01, 0.2, 1.3);
            a.e.need(a.who, now, ep, code::GENERAL_SURGERY, S::OutpatientSurgery, U::Scheduled, 1.0, true, 3, c);
        }
        if d.u(4) < prob(g.workup.at(age, female) * seek * self.disability_mult(a.who, 3)) as f64 {
            let ep = a.ph.new_episode(a.who.id);
            let c = cons(g.workup_forgone_mortality, 0.0, 0.1, 1.1);
            let svc = if d.u(5) < g.workup_specialist as f64 { S::SpecialistVisit } else { S::PrimaryCare };
            a.e.need(a.who, now, ep, code::GENERAL_WORKUP, svc, U::Scheduled, 1.0, true, 1, c);
            if d.u(6) < g.workup_imaging as f64 {
                a.e.need(a.who, now, ep, code::GENERAL_WORKUP, S::Imaging, U::Scheduled, 1.0, true, 1, c);
            }
            if d.u(7) < g.workup_lab as f64 {
                a.e.need(a.who, now, ep, code::GENERAL_WORKUP, S::Lab, U::Scheduled, 1.0, true, 1, c);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::HealthSystem;

    #[test]
    fn forgone_general_care_is_bounded_by_age_and_evidence() {
        let hs = HealthSystem::from_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../../params/health")).expect("builds");
        let g = &hs.params().general_care;
        // A child's or young adult's forgone admission adds well under 2%, an 85-year-old's under 15%.
        assert!(g.admission_forgone_mortality(5) < 0.01, "child {}", g.admission_forgone_mortality(5));
        assert!(g.admission_forgone_mortality(30) < 0.02, "adult {}", g.admission_forgone_mortality(30));
        assert!(g.admission_forgone_mortality(85) < 0.15, "old {}", g.admission_forgone_mortality(85));
        // Risk rises with age, and an undifferentiated emergency visit or surgery is always less dangerous to forgo than an admission.
        for age in (0..100).step_by(5) {
            let adm = g.admission_forgone_mortality(age);
            assert!(g.ed_forgone_mortality(age) < adm && g.surgery_forgone_mortality(age) < adm, "age {age}");
            assert!(g.admission_forgone_mortality(age + 1) >= g.admission_forgone_mortality(age) * 0.7, "roughly monotone at {age}");
        }
        assert!(g.admission_forgone_mortality(80) > 3.0 * g.admission_forgone_mortality(25));
    }
}
