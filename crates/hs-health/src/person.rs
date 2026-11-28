//! One person, one month: the order in which the pieces run.

use crate::common::*;
use crate::curves::{monthly, prob};
use crate::draws::Draws;
use crate::infect::Wave;
use crate::params::{Args, Params};
use crate::state::{AcuteRec, PersonHealth, fl};
use hs_core::care::{ServiceLine as S, Urgency as U};

impl Params {
    /// Every death hazard of a person this month, by cause.
    pub fn hazards(&self, who: &Who, ph: &PersonHealth) -> HazSet {
        let mut hz = HazSet::default();
        let bg = self.mort.background_monthly(who.age_m, who.female) * self.mort.frailty_mult(who.age, ph.frailty);
        hz.add(Cause::Background, Haz::only_cf(bg));
        for cp in &self.chron {
            let c = cp.spec().cond;
            let s = &ph.c[c.idx()];
            if s.has() {
                hz.add(c.cause(), self.chronic_hazard(cp, s, ph, who.age));
            }
        }
        for i in 0..5 {
            let c = Cond::cancer(i);
            let s = &ph.c[c.idx()];
            if s.has() {
                hz.add(c.cause(), self.cancer.hazard(c, s, ph, self.gp.delay_efficacy, self.risk.rf.q_ref));
            }
        }
        self.suicide_hazard(who, ph, &mut hz);
        if ph.gap_left > 0 && ph.gap_haz > 0.0 {
            hz.add(
                Cause::CareGap,
                Haz { cf: 0.0, forgone: ph.gap_haz * ph.gap_forgone_share, delayed: ph.gap_haz * (1.0 - ph.gap_forgone_share), quality: 0.0 },
            );
        }
        hz
    }

    /// Combined disability weight (multiplicative combination of all sources).
    pub fn disability(&self, who: &Who, ph: &PersonHealth) -> f32 {
        let mut keep = 1.0f32;
        for cp in &self.chron {
            let s = &ph.c[cp.spec().cond.idx()];
            if s.has() {
                keep *= 1.0 - self.chronic_disability(cp, s).clamp(0.0, 0.95);
            }
        }
        for i in 0..5 {
            let c = Cond::cancer(i);
            let s = &ph.c[c.idx()];
            if s.has() {
                keep *= 1.0 - self.cancer.disability(s).clamp(0.0, 0.95);
            }
        }
        keep *= 1.0 - ph.dis_perm.clamp(0.0, 0.95);
        if ph.acute_left > 0 {
            keep *= 1.0 - 0.3 * ph.acute_loss;
        }
        // The disability state is a floor on the burden, not an addition to the conditions that explain it.
        let floor = 1.0 - self.disability_floor(who, 1.0);
        ((1.0 - keep).max(floor)).clamp(0.0, 1.0)
    }

    /// Smoking and weight dynamics, and the decay of the prevention score.
    fn step_risk(&self, a: &mut Args) {
        let rf = &self.risk.rf;
        let age = a.who.age;
        a.ph.prevention *= 1.0 - rf.decay;
        let mut d = Draws::new(a.clk, a.who.id, salt::RISK);
        if age >= 12 {
            let p = match a.ph.smoking {
                0 => {
                    let m = if a.who.female { 1.0 } else { rf.smoke_male_ratio };
                    rf.smoke_init.at(age) / 12_000.0 * m * (1.0 - 0.3 * a.ph.prevention)
                }
                1 => monthly(rf.smoke_relapse),
                _ => monthly((rf.smoke_quit + rf.quit_prev_boost * a.ph.prevention).min(0.9)),
            };
            if d.u(0) < prob(p) as f64 {
                a.ph.smoking = match a.ph.smoking {
                    0 => 2,
                    1 => 2,
                    _ => 1,
                };
            }
        }
        if a.ph.bmi < 2 && d.u(1) < prob(rf.bmi_up.at(age) / 12_000.0 * (1.0 - 0.3 * a.ph.prevention)) as f64 {
            a.ph.bmi += 1;
        } else if a.ph.bmi > 0 && d.u(2) < prob(monthly(rf.bmi_down) * (1.0 + a.ph.prevention)) as f64 {
            a.ph.bmi -= 1;
        }
    }

    /// Advance one living person by one month (everything that does not need the other people).
    pub(crate) fn step_person(&self, clk: &Clock, who: &Who, ph: &mut PersonHealth, e: &mut Emit, waves: &[Wave], suspended: bool) {
        // Housekeeping.
        ph.acute = [AcuteRec::default(); 3];
        ph.accel_left = ph.accel_left.saturating_sub(1);
        if ph.accel_left == 0 {
            ph.accel = 0.0;
        }
        if ph.gap_left > 0 {
            ph.gap_left -= 1;
            if ph.gap_left == 0 {
                ph.gap_haz = 0.0;
            }
        }
        if ph.acute_left > 0 {
            ph.acute_left -= 1;
            if ph.acute_left == 0 {
                ph.acute_loss = 0.0;
            }
        }
        ph.since_forgone = ph.since_forgone.saturating_add(1);

        // Mortality first: the dead raise no needs.
        let hz = self.hazards(who, ph);
        let total = hz.total();
        let mut d = Draws::new(clk, who.id, salt::DEATH);
        if d.u(0) < prob(total) as f64 {
            let weights: Vec<f32> = hz.by.iter().map(Haz::total).collect();
            let c = Cause::ALL[pick(d.u(1), &weights)];
            let h = hz.by[c.idx()];
            let t = h.total().max(1e-12);
            e.deaths.push(DeathRec {
                person: who.id,
                cause: c,
                forgone: (h.forgone.max(0.0) / t).min(1.0),
                delayed: (h.delayed.max(0.0) / t).min(1.0),
                quality: (h.quality.max(0.0) / t).min(1.0),
            });
            return;
        }

        e.ctr.yld += ph.dis as f64 / 12.0;
        let mut a = Args { clk, who, ph, e, suspended };
        self.step_risk(&mut a);
        self.step_cancer(&mut a);
        self.step_chronic(&mut a);
        self.step_cvd(&mut a);
        self.step_meta(&mut a);
        self.step_resp(&mut a);
        self.step_mental(&mut a);
        self.step_injury(&mut a);
        self.step_infection(&mut a, waves);
        self.step_repro(&mut a);
        self.step_aging(&mut a);
        self.step_general(&mut a);
        self.step_disability(&mut a);
        self.step_post_acute(&mut a, total);
        self.step_prevention(&mut a);
        // Post-acute rehabilitation.
        if a.ph.rehab_due > 0 {
            a.ph.rehab_due -= 1;
            if a.ph.rehab_due == 0 && a.ph.rehab_units > 0 {
                let ep = a.ph.new_episode(a.who.id);
                let units = a.ph.rehab_units as f32;
                a.ph.rehab_units = 0;
                a.e.need(a.who, clk.month, ep, code::REHAB, S::Rehab, U::Scheduled, units, true, 2, cons(0.0, 0.04, 0.3, 1.3));
            }
        }
        // Summary values for this month.
        let ph = a.ph;
        ph.dis = self.disability(who, ph);
        let acute = if ph.acute_left > 0 { ph.acute_loss } else { 0.0 };
        ph.work_cap = ((1.0 - self.gp.work_per_disability * ph.dis).clamp(0.0, 1.0) * (1.0 - acute)).clamp(0.0, 1.0);
        ph.cost_exp = self.expected_cost(who, ph);
        let _ = fl::DX;
    }
}
