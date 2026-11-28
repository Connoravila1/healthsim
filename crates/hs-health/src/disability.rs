//! The care of people in the work-limiting disability state.
//!
//! The population crate puts a person in the state (`PersonFlags::WORK_LIMITED`) in two ways: by a health-driven
//! exit from work, which follows the conditions modelled here (heart failure, serious mental illness, kidney
//! failure, dementia, cancer and so on) through the work capacity, and by an unmodelled onset (musculoskeletal,
//! neurological, intellectual and developmental conditions, sequelae of injuries). The second kind has no
//! condition in this crate, so the state itself carries a chronic burden:
//!
//! * a floor on the disability weight (`weight`), which also lowers the work capacity the market sees;
//! * recurring care that no modelled condition raises: primary care and specialist follow-up, laboratory tests,
//!   imaging, rehabilitation, mental health visits and monthly drug fills (`DISABILITY_CARE` needs);
//! * **personal care and home- and community-based services** for a stable share of the people in the state (those
//!   with limits in daily activities): a monthly `LongTermCare` need at the level (care days a month) the ageing
//!   module gives to dependency levels 1 to 3, so waiver services, personal care and residential care of people
//!   under 65 are paid like the long-term care of older people (Medicaid is the main payer);
//! * higher rates of the undifferentiated care of [`crate::general`] (emergency visits, admissions, surgery,
//!   work-ups), by a multiplier.
//!
//! **No double counting.** The recurring care is scaled by `1 / (1 + overlap x serious conditions)`, so a person
//! whose limitation already comes with a modelled condition (and its own visits, drugs and admissions) gets
//! proportionally less of it. `overlap` is a calibration, not a measurement.
//!
//! # Simplifications
//! The burden does not depend on how long the person has been in the state, and it does not raise the death
//! hazard (disabled-worker mortality of about 2 to 3 times the general rate comes from the modelled conditions
//! only).

use crate::common::*;
use crate::curves::{Loader, prob};
use crate::draws::Draws;
use crate::params::{Args, Params};
use hs_core::care::{ServiceLine as S, Urgency as U};

/// Parameters of the disability state's burden.
#[derive(Clone, Debug)]
pub struct DisabilityCare {
    /// Disability weight floor of a person in the state.
    pub weight: f32,
    /// Reduction of the recurring care per serious modelled condition (see the module docs).
    pub overlap: f32,
    /// Primary-care visits per year.
    pub primary: f32,
    /// Specialist visits per year.
    pub specialist: f32,
    /// Laboratory tests per year.
    pub lab: f32,
    /// Imaging studies per year.
    pub imaging: f32,
    /// Rehabilitation courses per year.
    pub rehab: f32,
    /// Units of a rehabilitation course.
    pub rehab_units: f32,
    /// Mental health visits per year.
    pub mental: f32,
    /// Monthly probability of a generic drug fill.
    pub generic_fill: f32,
    /// Monthly probability of a brand-name drug fill.
    pub brand_fill: f32,
    /// Monthly probability of a specialty drug fill.
    pub specialty_fill: f32,
    /// Share of people under 65 in the state who need personal care or home- and community-based services.
    pub hcbs_share: f32,
    /// Share of those at dependency level 1 and at level 2 (the rest are at level 3).
    pub hcbs_levels: [f32; 2],
    /// Multipliers of the undifferentiated care rates: emergency visits, admissions, surgeries, work-ups.
    pub general_mult: [f32; 4],
}

impl DisabilityCare {
    /// Load.
    pub fn load(ld: &Loader) -> Self {
        let f = |k: &str| ld.f(&format!("health.disability.{k}"));
        DisabilityCare {
            weight: f("disability_weight"),
            overlap: f("overlap_per_serious_condition"),
            primary: f("primary_care_visits_per_year"),
            specialist: f("specialist_visits_per_year"),
            lab: f("lab_tests_per_year"),
            imaging: f("imaging_per_year"),
            rehab: f("rehab_courses_per_year"),
            rehab_units: f("rehab_units_per_course"),
            mental: f("mental_health_visits_per_year"),
            generic_fill: f("generic_fill_monthly"),
            brand_fill: f("brand_fill_monthly"),
            specialty_fill: f("specialty_fill_monthly"),
            hcbs_share: f("hcbs_share"),
            hcbs_levels: [f("hcbs_level1_share"), f("hcbs_level2_share")],
            general_mult: [f("emergency_multiplier"), f("admission_multiplier"), f("surgery_multiplier"), f("workup_multiplier")],
        }
    }
}

impl Params {
    /// Multiplier of the undifferentiated care rate `k` (0 emergency, 1 admission, 2 surgery, 3 work-up) for this person.
    #[inline]
    pub(crate) fn disability_mult(&self, who: &Who, k: usize) -> f32 {
        if who.limited { self.disability.general_mult[k] } else { 1.0 }
    }

    /// Recurring care of a person in the disability state.
    pub(crate) fn step_disability(&self, a: &mut Args) {
        if !a.who.limited {
            return;
        }
        let g = &self.disability;
        let now = a.clk.month;
        let scale = 1.0 / (1.0 + g.overlap * a.ph.serious_burden() as f32);
        let mut d = Draws::new(a.clk, a.who.id, salt::DISABILITY);
        let c = cons(0.0005, 0.005, 0.1, 1.1);
        let visit = |a: &mut Args, d: &mut Draws, k: u32, per_year: f32, svc: S, units: f32, urgency: U| {
            if d.u(k) < prob(per_year * scale / 12.0) as f64 {
                let ep = a.ph.new_episode(a.who.id);
                a.e.need(a.who, now, ep, code::DISABILITY_CARE, svc, urgency, units, true, 1, c);
            }
        };
        if !a.suspended {
            visit(a, &mut d, 0, g.primary, S::PrimaryCare, 1.0, U::Maintenance);
            visit(a, &mut d, 1, g.specialist, S::SpecialistVisit, 1.0, U::Maintenance);
            visit(a, &mut d, 2, g.lab, S::Lab, 1.0, U::Maintenance);
            visit(a, &mut d, 3, g.imaging, S::Imaging, 1.0, U::Scheduled);
            visit(a, &mut d, 4, g.rehab, S::Rehab, g.rehab_units, U::Scheduled);
            visit(a, &mut d, 5, g.mental, S::MentalHealth, 1.0, U::Maintenance);
        }
        // Personal care and home- and community-based services: a stable subset, a fixed level while in the state.
        if a.who.age < 65 && a.ph.ltc_level == 0 {
            let mut pd = Draws::population(a.clk, a.who.id, salt::DISABILITY);
            if pd.u(900) < g.hcbs_share as f64 {
                let u = pd.u(901) as f32;
                let l = if u < g.hcbs_levels[0] { 0 } else if u < g.hcbs_levels[0] + g.hcbs_levels[1] { 1 } else { 2 };
                let ag = &self.aging;
                let ep = a.ph.new_episode(a.who.id);
                let cq = cons(ag.ltc_mort[l], ag.ltc_dis[l], 0.0, 1.5);
                a.e.need(a.who, now, ep, code::LTC, S::LongTermCare, U::Maintenance, ag.ltc_days[l], l < 2, 1, cq);
            }
        }
        for (k, p, svc) in [(6, g.generic_fill, S::PharmacyGeneric), (7, g.brand_fill, S::PharmacyBrand), (8, g.specialty_fill, S::PharmacySpecialty)] {
            if d.u(k) < prob(p * scale) as f64 {
                let ep = a.ph.new_episode(a.who.id);
                a.e.need(a.who, now, ep, code::DISABILITY_CARE, svc, U::Maintenance, 1.0, false, 1, c);
            }
        }
    }

    /// Disability weight floor of the state, combined with the weight of the modelled conditions.
    #[inline]
    pub(crate) fn disability_floor(&self, who: &Who, keep: f32) -> f32 {
        if who.limited { keep * (1.0 - self.disability.weight) } else { keep }
    }
}

#[cfg(test)]
mod tests {
    use crate::HealthSystem;
    use crate::common::Who;
    use hs_core::ids::PersonId;

    #[test]
    fn the_state_is_a_floor_on_the_burden_and_raises_general_care() {
        let hs = HealthSystem::from_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../../params/health")).expect("builds");
        let p = hs.params();
        let who = |limited| Who { id: PersonId(0), idx: 0, age_m: 480, age: 40, female: true, care_seeking: 0.5, literacy: 0.5, limited };
        let (healthy, limited) = (who(false), who(true));
        // A healthy person's weight is unchanged; a person in the state has at least the floor, and the floor is
        // not added to a larger weight from modelled conditions.
        assert_eq!(p.disability_floor(&healthy, 0.8), 0.8);
        assert!((p.disability_floor(&limited, 1.0) - (1.0 - p.disability.weight)).abs() < 1e-6);
        let ph = crate::state::PersonHealth::default();
        assert!(p.disability(&limited, &ph) >= p.disability.weight - 1e-6);
        assert_eq!(p.disability(&healthy, &ph), 0.0);
        for k in 0..4 {
            assert_eq!(p.disability_mult(&healthy, k), 1.0);
            assert!(p.disability_mult(&limited, k) > 1.0, "rate {k}");
        }
    }
}
