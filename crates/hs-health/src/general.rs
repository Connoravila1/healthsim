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
use crate::curves::{Loader, SexCurve, prob};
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
    /// Death probability (12 months) if the emergency visit is forgone.
    pub ed_forgone_mortality: f32,
    /// ... if the admission is forgone.
    pub admission_forgone_mortality: f32,
    /// ... if the inpatient surgery is forgone.
    pub surgery_forgone_mortality: f32,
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
            workup_specialist: f("workup_specialist_share"),
            workup_imaging: f("workup_imaging_share"),
            workup_lab: f("workup_lab_share"),
            surgery_days: f("inpatient_surgery_days"),
            admission_days: f("medical_admission_days"),
            ed_forgone_mortality: f("emergency_forgone_mortality"),
            admission_forgone_mortality: f("admission_forgone_mortality"),
            surgery_forgone_mortality: f("surgery_forgone_mortality"),
            workup_forgone_mortality: f("workup_forgone_mortality"),
        }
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
        if d.u(0) < prob(g.ed.at(age, female)) as f64 {
            let ep = a.ph.new_episode(a.who.id);
            a.e.need(a.who, now, ep, code::GENERAL_ED, S::Emergency, U::Emergent, 1.0, false, 0, cons(g.ed_forgone_mortality, 0.001, 0.0, 1.2));
        }
        if d.u(1) < prob(g.admission.at(age, female)) as f64 {
            let ep = a.ph.new_episode(a.who.id);
            a.e.need(a.who, now, ep, code::GENERAL_ADMISSION, S::InpatientMedical, U::Urgent, g.admission_days, false, 0, cons(g.admission_forgone_mortality, 0.01, 0.0, 2.0));
        }
        // Specialty drugs for conditions that are not modelled (a stable subset of people, one fill a month).
        let mut pd = Draws::population(a.clk, a.who.id, salt::GENERAL);
        if pd.u(700) < g.specialty_users.at(age, female) as f64 {
            let ep = a.ph.new_episode(a.who.id);
            a.e.need(a.who, now, ep, code::GENERAL_SPECIALTY_RX, S::PharmacySpecialty, U::Maintenance, 1.0, false, 1, cons(0.02, 0.01, 0.3, 1.5));
        }
        if d.u(8) < prob(g.acute_rx.at(age, female)) as f64 {
            let ep = a.ph.new_episode(a.who.id);
            a.e.need(a.who, now, ep, code::GENERAL_RX, S::PharmacyGeneric, U::Urgent, 1.0, true, 0, cons(0.0005, 0.0, 0.1, 1.1));
        }
        if a.suspended {
            return;
        }
        if d.u(2) < prob(g.inpatient_surgery.at(age, female) * seek) as f64 {
            let ep = a.ph.new_episode(a.who.id);
            let c = cons(g.surgery_forgone_mortality, 0.01, 0.2, 1.5);
            a.e.need(a.who, now, ep, code::GENERAL_SURGERY, S::SpecialistVisit, U::Scheduled, 1.0, true, 2, c);
            a.e.need(a.who, now, ep, code::GENERAL_SURGERY, S::InpatientSurgical, U::Scheduled, g.surgery_days, true, 2, c);
        }
        if d.u(3) < prob(g.outpatient_surgery.at(age, female) * seek) as f64 {
            let ep = a.ph.new_episode(a.who.id);
            let c = cons(g.surgery_forgone_mortality * 0.1, 0.01, 0.2, 1.3);
            a.e.need(a.who, now, ep, code::GENERAL_SURGERY, S::OutpatientSurgery, U::Scheduled, 1.0, true, 3, c);
        }
        if d.u(4) < prob(g.workup.at(age, female) * seek) as f64 {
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
