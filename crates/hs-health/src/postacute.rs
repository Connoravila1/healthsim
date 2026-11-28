//! Post-acute care, hospice and dental care.
//!
//! * **Skilled nursing and home health after a hospital stay.** A hospital stay of at least `min_days` bed-days that
//!   was received leads, some weeks later, to a skilled nursing stay or a home health course with a probability that
//!   rises with age. The qualifying stay is what Medicare's skilled nursing benefit requires (three inpatient days).
//! * **Home health for the chronically homebound**: a stable subset of older people with monthly visits (equipment
//!   and supplies are folded into the visit price).
//! * **Hospice** follows the dying process: a person whose monthly death hazard from every cause is above
//!   `hospice_hazard` (an expected survival of roughly a year or less) elects hospice with a monthly probability and
//!   gets care-days every month until death or recovery. Hospice is a use of the hazard, it does not change it.
//! * **Dental care** by tier (preventive, basic, major), per person, by age.
//!
//! # Simplifications
//! Hospice does not substitute for the other care of a dying person, the 6-month prognosis is a hazard threshold, and
//! home health visits are not limited to the homebound.

use crate::common::*;
use crate::curves::{AgeCurve, Loader, prob};
use crate::draws::Draws;
use crate::params::{Args, Params};
use hs_core::care::{ConditionCode, ServiceLine as S, Urgency as U};

/// Parameters of post-acute, hospice and dental care.
#[derive(Clone, Debug)]
pub struct PostAcute {
    /// Bed-days of a received hospital stay that lead to post-acute care.
    pub min_days: f32,
    /// Probability of a skilled nursing stay after a qualifying stay, under 65 and 65 and over.
    pub snf_after: [f32; 2],
    /// Mean days of a skilled nursing stay.
    pub snf_days: f32,
    /// Probability of a home health course after a qualifying stay, under 65 and 65 and over.
    pub hh_after: [f32; 2],
    /// Visits of that course.
    pub hh_visits: f32,
    /// Share of people who get home health continually, by age.
    pub hh_users: AgeCurve,
    /// Visits a month of such a person.
    pub hh_user_visits: f32,
    /// Monthly all-cause death hazard at which a person is dying (hospice eligible).
    pub hospice_hazard: f32,
    /// Monthly probability that an eligible person elects hospice.
    pub hospice_elect: f32,
    /// Monthly probability that a person in hospice whose hazard has fallen leaves it.
    pub hospice_exit: f32,
    /// Months ahead in which a death is foreseen by the treating physicians (the prognosis window).
    pub hospice_prognosis_months: u32,
    /// Share of foreseen deaths that are in hospice, under 65 and 65 and over.
    pub hospice_foreseen_share: [f32; 2],
    /// Care-days a month in hospice.
    pub hospice_days: f32,
    /// Months before a foreseen death in which care of the terminal illness is raised.
    pub eol_months: u32,
    /// Monthly chance of a terminal hospital stay in those months.
    pub eol_admission: f32,
    /// Bed-days of a terminal stay.
    pub eol_days: f32,
    /// Multiplier on that chance for a person in hospice.
    pub eol_hospice_mult: f32,
    /// Dental visits a year by tier (preventive, basic, major), by age.
    pub dental: [AgeCurve; 3],
    /// Resource units of a visit by tier.
    pub dental_units: [f32; 3],
}

impl PostAcute {
    /// Load.
    pub fn load(ld: &Loader) -> Self {
        let f = |k: &str| ld.f(&format!("health.postacute.{k}"));
        PostAcute {
            min_days: f("qualifying_stay_days"),
            snf_after: [f("snf_after_stay_under65"), f("snf_after_stay_65plus")],
            snf_days: f("snf_mean_days"),
            hh_after: [f("home_health_after_stay_under65"), f("home_health_after_stay_65plus")],
            hh_visits: f("home_health_course_visits"),
            hh_users: ld.curve("health.postacute.home_health_users", 1.0),
            hh_user_visits: f("home_health_visits_per_month"),
            hospice_hazard: f("hospice_monthly_hazard"),
            hospice_elect: f("hospice_elect_monthly"),
            hospice_exit: f("hospice_exit_monthly"),
            hospice_prognosis_months: f("hospice_prognosis_months") as u32,
            hospice_foreseen_share: [f("hospice_foreseen_share_under65"), f("hospice_foreseen_share_65plus")],
            hospice_days: f("hospice_days_per_month"),
            eol_months: f("end_of_life_months") as u32,
            eol_admission: f("end_of_life_admission_monthly"),
            eol_days: f("end_of_life_stay_days"),
            eol_hospice_mult: f("end_of_life_hospice_multiplier"),
            dental: [
                ld.curve("health.dental.preventive_visits_per_year", 1.0),
                ld.curve("health.dental.basic_visits_per_year", 1.0),
                ld.curve("health.dental.major_visits_per_year", 1.0),
            ],
            dental_units: [f("dental_units_preventive"), f("dental_units_basic"), f("dental_units_major")],
        }
    }
}

impl Params {
    /// After a received hospital stay: schedule skilled nursing or home health (`days` are the stay's bed-days).
    /// `k` separates several stays in one month.
    pub(crate) fn schedule_post_acute(&self, ph: &mut crate::state::PersonHealth, clk: &Clock, id: hs_core::ids::PersonId, age: u32, days: f32, k: u32) {
        let g = &self.post_acute;
        if days < g.min_days || ph.pa_due > 0 {
            return;
        }
        let old = (age >= 65) as usize;
        let mut d = Draws::new(clk, id, salt::POST_ACUTE);
        let u = d.u(k * 3);
        if u < g.snf_after[old] as f64 {
            let len = (-(1.0 - d.u(k * 3 + 1)).ln() * g.snf_days as f64).clamp(3.0, 120.0);
            ph.pa_kind = 1;
            ph.pa_units = len.round() as u8;
            ph.pa_due = 1;
        } else if u < (g.snf_after[old] + g.hh_after[old]) as f64 {
            ph.pa_kind = 2;
            ph.pa_units = g.hh_visits.round().clamp(1.0, 250.0) as u8;
            ph.pa_due = 1;
        }
    }

    /// A death within the prognosis window that the person's physicians foresee and that ends in hospice. The
    /// death draws are positional (see [`Draws`]), so the next months' draws can be read without disturbing them:
    /// the death is foreseen when a draw falls under this month's hazard, which holds for a death that comes from a
    /// condition already present and not for a sudden event (a stroke or an accident raises the hazard only when it
    /// happens). Whether the person takes up hospice is a stable personal draw.
    fn death_foreseen(&self, a: &Args, total: f32) -> bool {
        let g = &self.post_acute;
        let p = prob(total) as f64;
        let mut pd = Draws::population(a.clk, a.who.id, salt::POST_ACUTE);
        if pd.u(902) >= g.hospice_foreseen_share[(a.who.age >= 65) as usize] as f64 {
            return false;
        }
        (1..=g.hospice_prognosis_months).any(|k| Draws::at(a.clk, a.who.id, a.clk.month.0 + k, salt::DEATH).u(0) < p)
    }

    /// Raise this month's post-acute, hospice and dental needs. `total` is the person's all-cause monthly death hazard.
    pub(crate) fn step_post_acute(&self, a: &mut Args, total: f32) {
        let g = &self.post_acute;
        let now = a.clk.month;
        // Scheduled post-acute care.
        if a.ph.pa_due > 0 {
            a.ph.pa_due -= 1;
            if a.ph.pa_due == 0 && a.ph.pa_units > 0 {
                let ep = a.ph.new_episode(a.who.id);
                let units = a.ph.pa_units as f32;
                let (code, svc) = if a.ph.pa_kind == 1 { (code::SNF_STAY, S::SkilledNursing) } else { (code::HOME_HEALTH_COURSE, S::HomeHealth) };
                a.ph.pa_units = 0;
                a.ph.pa_kind = 0;
                a.e.need(a.who, now, ep, code, svc, U::Scheduled, units, false, 1, cons(0.002, 0.03, 0.1, 1.3));
            }
        }
        let mut d = Draws::new(a.clk, a.who.id, salt::POST_ACUTE);
        // Continual home health: a stable subset of older people.
        let mut pd = Draws::population(a.clk, a.who.id, salt::POST_ACUTE);
        if pd.u(900) < g.hh_users.at(a.who.age) as f64 && d.u(20) < 0.9 {
            let ep = a.ph.new_episode(a.who.id);
            a.e.need(a.who, now, ep, code::HOME_HEALTH_COURSE, S::HomeHealth, U::Maintenance, g.hh_user_visits, false, 1, cons(0.002, 0.03, 0.1, 1.2));
        }
        // Hospice.
        if total >= g.hospice_hazard {
            if !a.ph.hospice && d.u(21) < prob(g.hospice_elect) as f64 {
                a.ph.hospice = true;
            }
        } else if !a.ph.hospice && self.death_foreseen(a, total) {
            a.ph.hospice = true;
        } else if a.ph.hospice && d.u(22) < prob(g.hospice_exit) as f64 {
            a.ph.hospice = false;
        }
        if a.ph.hospice {
            let ep = a.ph.new_episode(a.who.id);
            a.e.need(a.who, now, ep, code::HOSPICE_CARE, S::Hospice, U::Maintenance, g.hospice_days, false, 0, cons(0.0, 0.02, 0.0, 1.0));
        }
        // Terminal illness: hospital stays in the last months of a death that is already on its way (the same read of the
        // positional death draws as the prognosis above, so a sudden death has none). The care is for the dying and does
        // not change when they die.
        if g.eol_months > 0 && total > 0.0 {
            let p = prob(total) as f64;
            if (1..=g.eol_months).any(|k| Draws::at(a.clk, a.who.id, a.clk.month.0 + k, salt::DEATH).u(0) < p) {
                let chance = g.eol_admission * if a.ph.hospice { g.eol_hospice_mult } else { 1.0 };
                if d.u(30) < chance as f64 {
                    let ep = a.ph.new_episode(a.who.id);
                    a.e.need(a.who, now, ep, code::TERMINAL_STAY, S::InpatientMedical, U::Urgent, g.eol_days, false, 0, cons(0.0, 0.01, 0.0, 1.0));
                }
            }
        }
        // Dental care.
        if a.suspended {
            return;
        }
        let seek = 0.6 + 0.8 * a.who.care_seeking;
        for (t, per_year) in [g.dental[0].at(a.who.age), g.dental[1].at(a.who.age), g.dental[2].at(a.who.age)].into_iter().enumerate() {
            if d.u(10 + t as u32) < prob(per_year * seek / 12.0) as f64 {
                let ep = a.ph.new_episode(a.who.id);
                let cond = ConditionCode(code::DENTAL_PREVENTIVE.0 + t as u16);
                let defer = if t == 0 { 3 } else { 6 };
                a.e.need(a.who, now, ep, cond, S::Dental, U::Scheduled, g.dental_units[t], true, defer, cons(0.0, 0.002, 0.2, 1.4));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::HealthSystem;

    #[test]
    fn post_acute_use_rises_with_age_and_dental_follows_the_life_course() {
        let hs = HealthSystem::from_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../../params/health")).expect("builds");
        let g = &hs.params().post_acute;
        assert!(g.snf_after[1] > g.snf_after[0] && g.hh_after[1] > g.hh_after[0]);
        assert!(g.hh_users.at(85) > g.hh_users.at(70) && g.hh_users.at(70) > g.hh_users.at(40));
        assert!(g.min_days >= 3.0, "Medicare needs a three-day stay");
        // Preventive visits are the commonest dental care, major work is rare in childhood and peaks in middle age.
        for age in [8, 30, 50, 70] {
            assert!(g.dental[0].at(age) >= g.dental[1].at(age) && g.dental[1].at(age) >= g.dental[2].at(age), "age {age}");
        }
        assert_eq!(g.dental[2].at(5), 0.0);
        // About half of dying people elect hospice at a hazard of about a 40 percent chance of dying within the year.
        assert!(g.hospice_hazard > 0.01 && g.hospice_hazard < 0.1);
    }
}
