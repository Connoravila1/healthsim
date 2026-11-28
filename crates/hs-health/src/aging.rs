//! Ageing: frailty, dementia-driven and frailty-driven long-term care,
//! osteoarthritis and joint replacement, back pain episodes.
//!
//! * **Frailty** (`0..=1`) follows the mean-for-age curve plus a personal trait
//!   plus an excess from disease burden and dementia that relaxes slowly after
//!   acute shocks. It modifies the background death hazard and the case
//!   fatality of acute events.
//! * **Long-term care need**: a dependency level 0..3 from frailty and dementia
//!   stage sets a monthly need for `ServiceLine::LongTermCare` (units are
//!   care-days per month). If it is forgone, **informal family care** is
//!   the alternative when the household has an adult who can provide it:
//!   it is recorded (`informal_months`, counter `health.informal_care_months`)
//!   and removes `informal_efficacy` of the harm; without a caregiver the
//!   full harm applies (a hazard from neglect: falls, malnutrition, pressure
//!   ulcers).
//! * **Osteoarthritis**: stage 3 raises referrals for joint replacement, a
//!   scheduled, shoppable procedure that can wait (disability and pain continue
//!   while it does). Surgery resolves the arthritis; complications depend on quality.
//! * **Back pain**: acute episodes (primary care, physiotherapy, sometimes imaging);
//!   forgone care raises the chance an episode becomes chronic.

use crate::acute::Line;
use crate::common::*;
use crate::curves::{Loader, SexCurve, monthly, prob};
use crate::draws::Draws;
use crate::params::{ApplyArgs, Args, Params};
use crate::risk::Out;
use hs_core::care::{ServiceLine as S, Urgency as U};

/// Ageing parameters.
#[derive(Clone, Debug)]
pub struct AgingParams {
    /// Monthly relaxation rate of excess frailty.
    pub adapt: f32,
    /// Frailty excess per serious condition.
    pub per_condition: f32,
    /// Frailty excess per dementia stage.
    pub per_dementia_stage: f32,
    /// Frailty excess per unit of permanent disability.
    pub per_disability: f32,
    /// Frailty thresholds for dependency levels 1..=3.
    pub level_at: [f32; 3],
    /// Minimum level by dementia stage 1..=3.
    pub dementia_level: [u8; 3],
    /// Care-days per month by level 1..=3.
    pub ltc_days: [f32; 3],
    /// Annual death probability by level if care is forgone and nobody helps.
    pub ltc_mort: [f32; 3],
    /// Disability added by level if forgone.
    pub ltc_dis: [f32; 3],
    /// Share of the harm of forgone formal care avoided by informal family care.
    pub informal_efficacy: f32,
    /// Youngest age of a household member who can give informal care.
    pub caregiver_min_age: u32,
    /// Oldest.
    pub caregiver_max_age: u32,
    /// Annual probability of a joint-replacement referral at osteoarthritis stage 3.
    pub oa_referral: f32,
    /// Share of joint replacements done as outpatient surgery.
    pub oa_outpatient: f32,
    /// Units (bed-days) of inpatient joint replacement.
    pub oa_units: f32,
    /// Disability if the surgery is forgone.
    pub oa_dis: f32,
    /// Complication probability at reference quality.
    pub joint_complication: f32,
    /// Quality sensitivity of complications.
    pub joint_kq: f32,
    /// Rehabilitation units after replacement.
    pub joint_rehab: f32,
    /// Months a joint replacement can wait with no extra harm.
    pub oa_defer: u8,
    /// Back-pain episodes per month.
    pub back_episode: SexCurve,
    /// Rehabilitation units per episode.
    pub back_rehab: f32,
    /// Share of episodes with imaging.
    pub back_imaging: f32,
}

impl AgingParams {
    /// Load.
    pub fn load(ld: &Loader) -> Self {
        let a3 = |k: &str| -> [f32; 3] { std::array::from_fn(|i| ld.f(&format!("{k}.l{}", i + 1))) };
        AgingParams {
            adapt: ld.f("health.frailty.relaxation_monthly"),
            per_condition: ld.f("health.frailty.excess_per_serious_condition"),
            per_dementia_stage: ld.f("health.frailty.excess_per_dementia_stage"),
            per_disability: ld.f("health.frailty.excess_per_disability"),
            level_at: a3("health.ltc.frailty_threshold"),
            dementia_level: std::array::from_fn(|i| ld.f(&format!("health.ltc.dementia_min_level.s{}", i + 1)) as u8),
            ltc_days: a3("health.ltc.care_days_per_month"),
            ltc_mort: a3("health.ltc.forgone_annual_mortality"),
            ltc_dis: a3("health.ltc.forgone_disability"),
            informal_efficacy: ld.f("health.ltc.informal_care_efficacy"),
            caregiver_min_age: ld.f("health.ltc.caregiver_min_age") as u32,
            caregiver_max_age: ld.f("health.ltc.caregiver_max_age") as u32,
            oa_referral: monthly(ld.f("health.osteoarthritis.replacement_referral_annual")),
            oa_outpatient: ld.f("health.osteoarthritis.replacement_outpatient_share"),
            oa_units: ld.f("health.osteoarthritis.replacement_surgery_units"),
            oa_dis: ld.f("health.osteoarthritis.disability_if_surgery_forgone"),
            joint_complication: ld.f("health.osteoarthritis.replacement_complication"),
            joint_kq: ld.f("health.osteoarthritis.replacement_quality_sensitivity"),
            joint_rehab: ld.f("health.osteoarthritis.replacement_rehab_units"),
            oa_defer: ld.f("health.osteoarthritis.replacement_deferrable_months") as u8,
            back_episode: ld.sex_curve("health.back_pain.episodes_per1000", 1.0 / 12_000.0),
            back_rehab: ld.f("health.back_pain.episode_rehab_units"),
            back_imaging: ld.f("health.back_pain.episode_imaging_share"),
        }
    }

    /// Dependency level for this frailty and dementia stage.
    pub fn level(&self, frailty: f32, dementia_stage: u8) -> u8 {
        let by_frailty = self.level_at.iter().filter(|t| frailty >= **t).count() as u8;
        let by_dem = if dementia_stage > 0 { self.dementia_level[(dementia_stage as usize).min(3) - 1] } else { 0 };
        by_frailty.max(by_dem)
    }
}

impl Params {
    /// Frailty, dependency, osteoarthritis surgery and back-pain episodes.
    pub(crate) fn step_aging(&self, a: &mut Args) {
        let g = &self.aging;
        let age = a.who.age;
        let now = a.clk.month;
        // Frailty relaxes towards the level implied by disease burden.
        {
            let ph = &mut *a.ph;
            let mean = self.mort.frailty_mean.at(age);
            let dem = ph.cond(Cond::Dementia).stage as f32;
            let target = ph.frail_dev + g.per_condition * ph.serious_burden() as f32 + g.per_dementia_stage * dem + g.per_disability * ph.dis_perm;
            let excess = ph.frailty - mean;
            let next = excess + g.adapt * (target - excess);
            ph.frailty = (mean + next).clamp(0.0, 1.0);
            // Dependency.
            if age >= 40 {
                let lvl = g.level(ph.frailty, ph.cond(Cond::Dementia).stage);
                if lvl > ph.ltc_level {
                    a.e.event(a.who, EvKind::Dependency, lvl as u16);
                }
                ph.ltc_level = lvl;
            } else {
                ph.ltc_level = 0;
            }
        }
        if a.ph.ltc_level > 0 {
            let l = a.ph.ltc_level as usize - 1;
            let ep = a.ph.new_episode(a.who.id);
            let c = cons(g.ltc_mort[l], g.ltc_dis[l], 0.0, 1.5);
            a.e.need(a.who, now, ep, code::LTC, S::LongTermCare, U::Maintenance, g.ltc_days[l], l < 2, 1, c);
        }
        if age < 20 {
            return;
        }
        let mut d = Draws::new(a.clk, a.who.id, salt::AGING);
        let oa = *a.ph.cond(Cond::Osteoarthritis);
        if oa.stage >= 3 && oa.dx() && !a.suspended && d.u(0) < prob(g.oa_referral * (0.5 + a.who.care_seeking)) as f64 {
            let outpatient = d.u(1) < g.oa_outpatient as f64;
            let (svc, units) = if outpatient { (S::OutpatientSurgery, 1.0) } else { (S::InpatientSurgical, g.oa_units) };
            let lines = [Line::new(S::SpecialistVisit, 1.0, U::Scheduled, 0.5, g.oa_defer), Line::new(svc, units, U::Scheduled, 0.5, g.oa_defer)];
            self.emit_episode(a, code::JOINT_SURGERY, &lines, 0.0005, 0.0005, 0, g.oa_dis, 1.5, (0, 0.0));
        }
        let h = g.back_episode.at(age, a.who.female) * self.risk.mult(Out::BackPain, a.who, a.ph);
        if d.u(2) < prob(h) as f64 && !a.suspended {
            let ep = a.ph.new_episode(a.who.id);
            let c = cons(0.0, 0.005, 0.8, 1.3);
            a.e.need(a.who, now, ep, code::BACK_EPISODE, S::PrimaryCare, U::Scheduled, 1.0, true, 1, c);
            a.e.need(a.who, now, ep, code::BACK_EPISODE, S::Rehab, U::Scheduled, g.back_rehab, true, 1, c);
            if d.u(3) < g.back_imaging as f64 {
                a.e.need(a.who, now, ep, code::BACK_EPISODE, S::Imaging, U::Scheduled, 1.0, true, 1, c);
            }
            a.ph.acute_left = a.ph.acute_left.max(1);
            a.ph.acute_loss = a.ph.acute_loss.max(0.25);
        }
    }

    /// Result of a long-term-care need: informal care substitutes if a caregiver exists.
    pub(crate) fn apply_ltc(&self, a: &mut ApplyArgs, caregiver: bool) {
        if a.res.received {
            return;
        }
        let g = &self.aging;
        let mut scale = 1.0;
        if caregiver {
            scale = 1.0 - g.informal_efficacy;
            a.ph.informal_months = a.ph.informal_months.saturating_add(1);
            a.sink.add("health.informal_care_months", 1.0);
            if a.ph.informal_months == 1 {
                let (id, now) = (a.who_id, a.now);
                a.sink.life_event(id, now, hs_core::metrics::LifeEventKind::Household, "family begins providing long-term care in place of paid care", None);
            }
        }
        let c = a.need.consequence_if_forgone;
        a.gap(&c, scale, 1.0);
        a.care_failure(&c, scale);
    }

    /// A joint replacement was carried out.
    pub(crate) fn apply_joint(&self, a: &mut ApplyArgs) {
        let g = &self.aging;
        if !(a.res.received && matches!(a.need.service, S::OutpatientSurgery | S::InpatientSurgical)) {
            if !a.res.received {
                let c = a.need.consequence_if_forgone;
                a.care_failure(&c, 0.5);
            }
            return;
        }
        let oa = a.ph.c[Cond::Osteoarthritis.idx()];
        if oa.has() {
            a.ph.c[Cond::Osteoarthritis.idx()] = crate::state::CondState::default();
            a.ph.c[Cond::JointReplacement.idx()] = crate::state::CondState { stage: 1, flags: crate::state::fl::DX, months: 0, a: 0, b: 0 };
            a.ph.rehab_due = 1;
            a.ph.rehab_units = g.joint_rehab as u8;
            let p = (g.joint_complication * (1.0 + g.joint_kq * (a.q_ref - a.res.quality))).clamp(0.0, 0.9);
            let mut d = Draws::new(a.clk, a.who_id, salt::SEQUELA);
            if d.hit(5, p) {
                a.ph.dis_perm = (a.ph.dis_perm + 0.03).min(0.9);
                a.ph.cost_mult = (a.ph.cost_mult * 1.3).min(a.gp.cost_mult_cap);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn params() -> AgingParams {
        AgingParams {
            adapt: 0.1,
            per_condition: 0.04,
            per_dementia_stage: 0.08,
            per_disability: 0.2,
            level_at: [0.4, 0.55, 0.7],
            dementia_level: [0, 2, 3],
            ltc_days: [4.0, 12.0, 30.0],
            ltc_mort: [0.01, 0.04, 0.12],
            ltc_dis: [0.02, 0.08, 0.2],
            informal_efficacy: 0.6,
            caregiver_min_age: 18,
            caregiver_max_age: 79,
            oa_referral: 0.01,
            oa_outpatient: 0.3,
            oa_units: 3.0,
            oa_dis: 0.1,
            joint_complication: 0.03,
            joint_kq: 1.0,
            joint_rehab: 8.0,
            oa_defer: 4,
            back_episode: crate::curves::SexCurve::constant(0.001, 1.0),
            back_rehab: 4.0,
            back_imaging: 0.15,
        }
    }

    #[test]
    fn dependency_level_follows_frailty_and_dementia() {
        let p = params();
        assert_eq!(p.level(0.2, 0), 0);
        assert_eq!(p.level(0.45, 0), 1);
        assert_eq!(p.level(0.6, 0), 2);
        assert_eq!(p.level(0.9, 0), 3);
        assert_eq!(p.level(0.1, 2), 2);
        assert_eq!(p.level(0.8, 1), 3, "the larger of the two");
    }
}
