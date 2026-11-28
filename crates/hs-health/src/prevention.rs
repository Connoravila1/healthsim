//! Preventive care and prevention programmes.
//!
//! # Scheduled preventive needs
//!
//! * **Well-child visits and childhood vaccinations** on the standard schedule;
//!   completing the early series sets the childhood-vaccination flag.
//! * **Annual wellness visit** for adults (primary care). A received visit
//!   detects undiagnosed hypertension, diabetes, depression and other generic
//!   conditions with condition-specific probability, and raises the prevention score.
//! * **Screening**: mammography (women 40-74, every 2 years), colonoscopy
//!   (45-75, every 10 years), PSA (men 55-69, every 2 years) and low-dose CT for
//!   current and some former smokers 50-80 (yearly). A screen received while a
//!   cancer is preclinical detects it with stage-specific sensitivity, so
//!   screening shifts the stage at diagnosis; a colonoscopy also lowers colorectal
//!   incidence for ten years (polyp removal).
//! * **Influenza vaccine** each autumn and **pneumococcal vaccine** at 65.
//!
//! Needs are raised in the person's *stagger* month, whether or not the previous
//! one was received.
//!
//! # Prevention score and programmes
//!
//! The prevention score (`0..=1`) rises with preventive visits, screens and
//! received maintenance care, and decays monthly; it lowers incidence of
//! modifiable conditions through each outcome's `prevention_effect`.
//! [`Intervention`] programmes (coaching, diabetes prevention, smoking cessation,
//! blood-pressure programme, weight management) are bought through
//! [`HealthSystem::offer_prevention`](crate::HealthSystem::offer_prevention);
//! each adds to the prevention score and has a direct effect (weight, smoking,
//! blood-pressure control, adherence). Effect sizes are Assumption-graded.

use crate::common::*;
use crate::curves::Loader;
use crate::draws::Draws;
use crate::params::{ApplyArgs, Args, Params};
use crate::state::{fl, vacc};
use hs_core::care::{ConditionCode, ServiceLine as S, Urgency as U};

/// A prevention programme that a payer or provider can buy for a person.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Intervention {
    /// Health coaching: raises treatment adherence and the prevention score.
    HealthCoaching,
    /// Structured diabetes-prevention programme (weight loss, activity).
    DiabetesPrevention,
    /// Smoking cessation counselling and drugs.
    SmokingCessation,
    /// Home blood-pressure monitoring and management.
    BloodPressureProgram,
    /// Weight-management programme.
    WeightManagement,
    /// An extra wellness visit.
    WellnessVisit,
    /// Influenza vaccination.
    FluVaccine,
}

impl Intervention {
    /// All programmes.
    pub const ALL: [Intervention; 7] = [
        Intervention::HealthCoaching,
        Intervention::DiabetesPrevention,
        Intervention::SmokingCessation,
        Intervention::BloodPressureProgram,
        Intervention::WeightManagement,
        Intervention::WellnessVisit,
        Intervention::FluVaccine,
    ];
    /// Parameter-key segment.
    pub const fn key(self) -> &'static str {
        match self {
            Intervention::HealthCoaching => "health_coaching",
            Intervention::DiabetesPrevention => "diabetes_prevention",
            Intervention::SmokingCessation => "smoking_cessation",
            Intervention::BloodPressureProgram => "blood_pressure_program",
            Intervention::WeightManagement => "weight_management",
            Intervention::WellnessVisit => "wellness_visit",
            Intervention::FluVaccine => "flu_vaccine",
        }
    }
    /// The condition code a need of this programme carries.
    pub const fn code(self) -> ConditionCode {
        ConditionCode(code::PREVENTION_BASE + self as u16)
    }
    /// Inverse of [`Intervention::code`].
    pub fn from_code(c: ConditionCode) -> Option<Intervention> {
        let i = c.0.checked_sub(code::PREVENTION_BASE)? as usize;
        Intervention::ALL.get(i).copied()
    }
    fn service(self) -> S {
        match self {
            Intervention::SmokingCessation => S::PharmacyGeneric,
            Intervention::BloodPressureProgram => S::Telehealth,
            _ => S::PrimaryCare,
        }
    }
}

/// Parameters of one programme.
#[derive(Clone, Copy, Debug)]
pub struct ProgramParams {
    /// Units of the service.
    pub units: f32,
    /// Prevention-score gain from completing it.
    pub gain: f32,
    /// Direct effect (probability of moving to a lower weight class, quitting, achieving control, or the adherence gain).
    pub effect: f32,
}

/// Preventive-care parameters.
#[derive(Clone, Debug)]
pub struct PrevParams {
    /// First age of the annual adult wellness visit.
    pub wellness_min_age: u32,
    /// Units of an annual visit.
    pub wellness_units: f32,
    /// Mammography ages and interval (months).
    pub mammo: (u32, u32, u32),
    /// Colonoscopy ages and interval (months).
    pub colo: (u32, u32, u32),
    /// PSA ages and interval (months).
    pub psa: (u32, u32, u32),
    /// Lung CT ages and interval (months).
    pub ldct: (u32, u32, u32),
    /// Months since a colonoscopy during which the polyp-removal effect lasts.
    pub flu_units: f32,
    /// Age at pneumococcal vaccination.
    pub pneumo_age: u32,
    /// Share of adults who would take an annual wellness visit at full access (a stable personal propensity).
    pub wellness_demand: f32,
    /// Share who would take a flu vaccine each year at full access.
    pub flu_demand: f32,
    /// Programmes by [`Intervention`].
    pub program: Vec<ProgramParams>,
}

impl PrevParams {
    /// Load.
    pub fn load(ld: &Loader) -> Self {
        let tri = |k: &str| (ld.f(&format!("health.screening.{k}.start_age")) as u32, ld.f(&format!("health.screening.{k}.end_age")) as u32, ld.f(&format!("health.screening.{k}.interval_months")) as u32);
        PrevParams {
            wellness_min_age: ld.f("health.prevention.wellness_min_age") as u32,
            wellness_units: ld.f("health.prevention.wellness_units"),
            mammo: tri("mammography"),
            colo: tri("colonoscopy"),
            psa: tri("psa"),
            ldct: tri("lung_ct"),
            flu_units: ld.f("health.prevention.flu_vaccine_units"),
            pneumo_age: ld.f("health.prevention.pneumococcal_age") as u32,
            wellness_demand: ld.f("health.prevention.wellness_demand_share"),
            flu_demand: ld.f("health.prevention.flu_demand_share"),
            program: Intervention::ALL
                .iter()
                .map(|i| {
                    let p = |f: &str| ld.f(&format!("health.prevention.program.{}.{f}", i.key()));
                    ProgramParams { units: p("units"), gain: p("prevention_gain"), effect: p("direct_effect") }
                })
                .collect(),
        }
    }
}

/// Well-child visit months of age (AAP schedule through age 3).
const WELL_CHILD_MONTHS: [u32; 11] = [1, 2, 4, 6, 9, 12, 15, 18, 24, 30, 36];

impl Params {
    /// Scheduled preventive needs for this month.
    pub(crate) fn step_prevention(&self, a: &mut Args) {
        let now = a.clk.month;
        let p = &self.prev;
        {
            let ph = &mut *a.ph;
            ph.since_wellness = ph.since_wellness.saturating_add(1);
            ph.since_mammo = ph.since_mammo.saturating_add(1);
            ph.since_colo = ph.since_colo.saturating_add(1);
            ph.since_psa = ph.since_psa.saturating_add(1);
            ph.since_ldct = ph.since_ldct.saturating_add(1);
        }
        if a.suspended {
            return;
        }
        let m = now.0;
        let st = a.ph.stagger as u32;
        let age = a.who.age;
        let nonec = cons(0.0, 0.0, 0.0, 1.05);
        // Children.
        if age < 18 {
            let due = if a.who.age_m <= 36 { WELL_CHILD_MONTHS.contains(&a.who.age_m) } else { (m + st).is_multiple_of(12) };
            if due {
                let ep = a.ph.new_episode(a.who.id);
                a.e.need(a.who, now, ep, code::WELL_CHILD, S::PrimaryCare, U::Preventive, 1.0, true, 2, nonec);
            }
        } else if age >= p.wellness_min_age && (m + st).is_multiple_of(12) && self.demands(a, 0, p.wellness_demand) {
            let ep = a.ph.new_episode(a.who.id);
            a.e.need(a.who, now, ep, ConditionCode::NONE, S::PrimaryCare, U::Preventive, p.wellness_units, true, 3, nonec);
        }
        let screen = |a: &mut Args, c: ConditionCode, svc: S, units: f32| {
            let ep = a.ph.new_episode(a.who.id);
            a.e.need(a.who, now, ep, c, svc, U::Preventive, units, true, 3, nonec);
        };
        let (s0, s1, iv) = p.mammo;
        if a.who.female && (s0..=s1).contains(&age) && (m + st * 2).is_multiple_of(iv.max(1)) {
            screen(a, code::SCREEN_MAMMO, S::Imaging, 1.0);
        }
        let (s0, s1, iv) = p.colo;
        if (s0..=s1).contains(&age) && (m + st * 10).is_multiple_of(iv.max(1)) {
            screen(a, code::SCREEN_COLO, S::OutpatientSurgery, 1.0);
        }
        let (s0, s1, iv) = p.psa;
        if !a.who.female && (s0..=s1).contains(&age) && (m + st * 2).is_multiple_of(iv.max(1)) {
            screen(a, code::SCREEN_PSA, S::Lab, 1.0);
        }
        let (s0, s1, iv) = p.ldct;
        if (s0..=s1).contains(&age) && (a.ph.smoking == 2 || (a.ph.smoking == 1 && st.is_multiple_of(3))) && (m + st).is_multiple_of(iv.max(1)) {
            screen(a, code::SCREEN_LDCT, S::Imaging, 1.0);
        }
        // Vaccines.
        let season = FLU_SEASON_FIRST + st % 3;
        if now.month_of_year() == season && a.who.age_m >= 6 && self.demands(a, 1, p.flu_demand) {
            a.ph.vacc &= !vacc::FLU;
            screen(a, code::VACC_FLU, S::PrimaryCare, p.flu_units);
        }
        if a.who.age_m == p.pneumo_age * 12 {
            screen(a, code::VACC_PNEUMO, S::PrimaryCare, p.flu_units);
        }
    }

    /// Stable personal propensity: does this person take up an optional preventive service at full access?
    fn demands(&self, a: &Args, k: u32, share: f32) -> bool {
        let mut d = Draws::population(a.clk, a.who.id, salt::WELLNESS);
        d.u(600 + k) < (share * (0.6 + 0.8 * a.who.care_seeking)).min(1.0) as f64
    }

    /// Effects of a received preventive need.
    pub(crate) fn apply_preventive(&self, a: &mut ApplyArgs) {
        if !a.res.received {
            return;
        }
        let rf = &self.risk.rf;
        let c = a.need.condition;
        let gain = |ph: &mut crate::state::PersonHealth, g: f32| ph.prevention = 1.0 - (1.0 - ph.prevention) * (1.0 - g);
        if c == ConditionCode::NONE {
            gain(a.ph, rf.gain_wellness);
            a.ph.since_wellness = 0;
            self.wellness_detect_chronic(a);
        } else if c == code::WELL_CHILD {
            gain(a.ph, rf.gain_screen);
            a.ph.since_wellness = 0;
            a.ph.wc_visits = a.ph.wc_visits.saturating_add(1);
            if a.ph.wc_visits >= 5 {
                a.ph.vacc |= vacc::CHILD;
            }
        } else if c == code::SCREEN_MAMMO {
            a.ph.since_mammo = 0;
            gain(a.ph, rf.gain_screen);
            self.screen_detect(a, Cond::Breast);
        } else if c == code::SCREEN_COLO {
            a.ph.since_colo = 0;
            gain(a.ph, rf.gain_screen);
            self.screen_detect(a, Cond::Colorectal);
        } else if c == code::SCREEN_PSA {
            a.ph.since_psa = 0;
            gain(a.ph, rf.gain_screen);
            self.screen_detect(a, Cond::Prostate);
        } else if c == code::SCREEN_LDCT {
            a.ph.since_ldct = 0;
            gain(a.ph, rf.gain_screen);
            self.screen_detect(a, Cond::Lung);
        } else if c == code::VACC_FLU {
            a.ph.vacc |= vacc::FLU;
            gain(a.ph, rf.gain_screen * 0.5);
        } else if c == code::VACC_PNEUMO {
            a.ph.vacc |= vacc::PNEUMO;
        } else if let Some(i) = Intervention::from_code(c) {
            self.apply_program(a, i);
        }
    }

    fn apply_program(&self, a: &mut ApplyArgs, i: Intervention) {
        let pp = self.prev.program[Intervention::ALL.iter().position(|x| *x == i).expect("known")];
        let q = a.res.quality.clamp(0.0, 1.0);
        let g = pp.gain * (0.5 + 0.5 * q);
        a.ph.prevention = 1.0 - (1.0 - a.ph.prevention) * (1.0 - g);
        let mut d = Draws::new(a.clk, a.who_id, salt::SEQUELA ^ 0x77);
        match i {
            Intervention::HealthCoaching => a.ph.adherence = (a.ph.adherence + pp.effect).min(1.0),
            Intervention::DiabetesPrevention | Intervention::WeightManagement => {
                if a.ph.bmi > 0 && d.hit(0, pp.effect) {
                    a.ph.bmi -= 1;
                }
            }
            Intervention::SmokingCessation => {
                if a.ph.smoking == 2 && d.hit(1, pp.effect) {
                    a.ph.smoking = 1;
                }
            }
            Intervention::BloodPressureProgram => {
                let s = &mut a.ph.c[Cond::Hypertension.idx()];
                if s.dx() && d.hit(2, pp.effect) {
                    s.set_flag(fl::CTRL, true);
                    s.set_flag(fl::TREATED, true);
                }
            }
            Intervention::WellnessVisit => {
                a.ph.since_wellness = 0;
                self.wellness_detect_chronic(a);
            }
            Intervention::FluVaccine => a.ph.vacc |= vacc::FLU,
        }
    }

    /// The care need of a prevention programme for a person (the payer includes it in the
    /// month's needs; its result is applied in `apply_results`).
    pub(crate) fn program_need(&self, ph: &mut crate::state::PersonHealth, id: hs_core::ids::PersonId, month: hs_core::units::Month, i: Intervention) -> hs_core::care::CareNeed {
        let pp = self.prev.program[Intervention::ALL.iter().position(|x| *x == i).expect("known")];
        hs_core::care::CareNeed {
            person: id,
            month,
            condition: i.code(),
            episode_id: ph.new_episode(id),
            service: i.service(),
            urgency: U::Preventive,
            base_units: pp.units,
            shoppable: true,
            deferrable_months: 6,
            consequence_if_forgone: cons(0.0, 0.0, 0.0, 1.05),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn intervention_codes_round_trip_and_do_not_collide_with_conditions() {
        for i in Intervention::ALL {
            assert_eq!(Intervention::from_code(i.code()), Some(i));
            assert!(i.code().0 >= code::PREVENTION_BASE);
        }
        assert_eq!(Intervention::from_code(code::MI), None);
        assert_eq!(Intervention::from_code(ConditionCode(3)), None);
    }

    #[test]
    fn well_child_schedule_is_increasing() {
        assert!(WELL_CHILD_MONTHS.windows(2).all(|w| w[0] < w[1]));
    }
}
