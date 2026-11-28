//! Initial health state of the starting population (and of people added by
//! other crates after the start).
//!
//! Prevalence of each condition by age and sex is read from `params/health`
//! (NHANES, NHIS, NSDUH and SEER prevalence). A shared latent *morbidity*
//! factor (log-normal, mean 1) multiplies every condition's prevalence so that
//! chronic conditions cluster in the same people while the marginal prevalence
//! stays at the parameter value; smoking and weight shift the prevalence of
//! the conditions they raise. People with a serious active condition get
//! `PersonFlags::SICK_AT_START`.

use crate::common::*;
use crate::draws::Draws;
use crate::params::Params;
use crate::state::{CondState, PersonHealth, Pandemic, fl, vacc};
use hs_core::ids::PersonId;

/// Normal deviate from two uniforms.
fn normal(d: &mut Draws, k: u32) -> f32 {
    let u1 = 1.0 - d.u(k);
    let u2 = d.u(k + 1);
    ((-2.0 * u1.ln()).sqrt() * (std::f64::consts::TAU * u2).cos()) as f32
}

impl Params {
    /// Seed the state of one person.
    pub fn init_person(&self, clk: &Clock, who: &Who, ph: &mut PersonHealth) {
        *ph = PersonHealth::default();
        let mut d = Draws::population(clk, who.id, salt::INIT);
        let age = who.age;
        let rf = &self.risk.rf;
        ph.stagger = (hs_core::rng::hash_combine(0x57a6, who.id.raw()) % 12) as u8;
        ph.quality = rf.q_ref;
        ph.adherence = (0.35 + 0.35 * who.literacy + 0.2 * who.care_seeking + 0.2 * (d.u(0) as f32 - 0.5)).clamp(0.1, 1.0);
        ph.prevention = (rf.init_prevention * 2.0 * d.u(1) as f32).clamp(0.0, 1.0);
        // Risk factors.
        if age >= 15 {
            let cur = (rf.init_smoke_cur.at(age) * if who.female { 1.0 } else { rf.smoke_male_ratio }).min(0.9);
            let fmr = rf.init_smoke_fmr.at(age).min(0.9 - cur);
            let u = d.u(2) as f32;
            ph.smoking = if u < cur { 2 } else if u < cur + fmr { 1 } else { 0 };
        }
        let (ob, ov) = (rf.init_obese.at(age), rf.init_over.at(age));
        let u = d.u(3) as f32;
        ph.bmi = if u < ob { 2 } else if u < ob + ov { 1 } else { 0 };
        // Morbidity propensity shared across conditions.
        let z = normal(&mut d, 4);
        let beta = self.gp.comorbidity_loading;
        let load = (beta * z - 0.5 * beta * beta).exp();
        let dev = self.mort.frailty_sd * normal(&mut d, 6);
        ph.frail_dev = dev;
        // Generic conditions.
        for cp in &self.chron {
            let c = cp.spec().cond;
            let ci = c.idx();
            let mut p = cp.prev.at(age, who.female) * load;
            if p <= 0.0 {
                continue;
            }
            if let Some(o) = crate::risk::Out::of_cond(c) {
                p *= self.init_factor(o, age, ph);
            }
            match c {
                Cond::DiabeticFoot if !(ph.cond(Cond::Diabetes2).has() || ph.cond(Cond::Diabetes1).has()) => continue,
                Cond::Ckd if ph.cond(Cond::Esrd).has() => continue,
                Cond::Esrd | Cond::Congenital => p /= load,
                Cond::JointReplacement if ph.cond(Cond::Osteoarthritis).has() => continue,
                Cond::Osteoarthritis if ph.cond(Cond::JointReplacement).has() => continue,
                _ => {}
            }
            let k = 10 + ci as u32 * 5;
            if d.u(k) as f32 >= p.min(0.95) {
                continue;
            }
            let stage = 1 + pick(d.u(k + 1), &cp.stage_w[..cp.spec().n as usize]) as u8;
            let mut s = CondState { stage, flags: 0, months: (d.u(k + 2) * 72.0) as u16, a: 0, b: 0 };
            if (d.u(k + 3) as f32) < cp.dx_share {
                s.set_flag(fl::DX, true);
                let ctrl = (d.u(k + 4) as f32) < cp.ctrl_share;
                let treated = ctrl || (d.u(k + 4) as f32) > 0.5 + 0.5 * cp.ctrl_share;
                s.set_flag(fl::CTRL, ctrl);
                s.set_flag(fl::TREATED, treated);
                s.a = if treated { 0 } else { cp.grace.saturating_add(1) };
            } else {
                s.months = s.months.min(48);
            }
            if c == Cond::Diabetes2 && s.dx() && d.u(k + 2) < 0.25 {
                s.set_flag(fl::AUX, true);
            }
            if c == Cond::SubstanceUse && d.u(k + 2) < 0.1 {
                s.stage = 2;
            }
            ph.c[ci] = s;
        }
        // Cancers (diagnosed cases and survivors).
        for i in 0..5 {
            let c = Cond::cancer(i);
            let site = &self.cancer.site[i];
            if site.only.is_some_and(|f| f != who.female) {
                continue;
            }
            let k = 140 + i as u32 * 6;
            let pv = self.cancer.prev[i].at(age, if site.only.is_some() { true } else { who.female });
            if d.u(k) as f32 >= pv {
                continue;
            }
            let stage = 1 + pick(d.u(k + 1), &self.cancer.stage_w[i]) as u8;
            let months = if stage >= 3 { (d.u(k + 2) * 18.0) as u16 } else { (d.u(k + 2) * 120.0) as u16 };
            ph.c[c.idx()] = CondState { stage, flags: fl::DX, months, a: 0, b: 0 };
        }
        // Frailty.
        let burden = ph.serious_burden() as f32;
        let dem = ph.cond(Cond::Dementia).stage as f32;
        let a = &self.aging;
        ph.frailty = (self.mort.frailty_mean.at(age) + dev + a.per_condition * burden + a.per_dementia_stage * dem).clamp(0.0, 1.0);
        if age >= 40 {
            ph.ltc_level = a.level(ph.frailty, ph.cond(Cond::Dementia).stage);
        }
        // Pregnancy.
        if who.female && (15..=49).contains(&age) {
            let births = self.repro.conception_hazard(age) * 12.0 * (1.0 - self.repro.miscarriage);
            if (d.u(100) as f32) < births * 0.75 {
                ph.preg_month = 1 + (d.u(101) * 8.0) as u8;
                ph.gest_months = 9;
                ph.prenatal = ph.preg_month.saturating_sub(1);
            }
        }
        // Screening and vaccination history.
        ph.since_wellness = (d.u(102) * 18.0) as u16;
        let up = self.gp.screening_up_to_date;
        ph.since_mammo = if d.u(103) as f32 > up { 200 } else { (d.u(104) * 24.0) as u16 };
        ph.since_colo = if d.u(105) as f32 > up { 400 } else { (d.u(106) * 119.0) as u16 };
        ph.since_psa = if d.u(107) as f32 > up { 200 } else { (d.u(108) * 24.0) as u16 };
        ph.since_ldct = if d.u(109) as f32 > up { 200 } else { (d.u(110) * 12.0) as u16 };
        if (d.u(111) as f32) < self.gp.flu_uptake {
            ph.vacc |= vacc::FLU;
        }
        if age >= self.prev.pneumo_age && (d.u(112) as f32) < self.gp.pneumococcal_uptake {
            ph.vacc |= vacc::PNEUMO;
        }
        if who.age_m >= 24 && (d.u(113) as f32) < self.gp.childhood_vaccine_coverage {
            ph.vacc |= vacc::CHILD;
        }
        ph.pandemic = Pandemic::Susceptible;
        ph.work_cap = 1.0;
        ph.cost_mult = 1.0;
        ph.dis = self.disability(who, ph);
        ph.cost_exp = self.expected_cost(who, ph);
    }

    /// Prevalence shift from smoking and weight for outcome `o` at `age`, normalised by the
    /// mean over the age's smoking and weight distribution.
    fn init_factor(&self, o: crate::risk::Out, age: u32, ph: &PersonHealth) -> f32 {
        let r = &self.risk.rr[o.idx()];
        let rf = &self.risk.rf;
        let (cur, fmr) = (rf.init_smoke_cur.at(age), rf.init_smoke_fmr.at(age));
        let e_s = (1.0 - cur - fmr).max(0.0) + cur * r.smoke_cur + fmr * r.smoke_fmr;
        let (ob, ov) = (rf.init_obese.at(age), rf.init_over.at(age));
        let e_b = (1.0 - ob - ov).max(0.0) + ob * r.obese + ov * r.over;
        let fs = match ph.smoking {
            2 => r.smoke_cur,
            1 => r.smoke_fmr,
            _ => 1.0,
        } / e_s.max(1e-3);
        let fb = match ph.bmi {
            2 => r.obese,
            1 => r.over,
            _ => 1.0,
        } / e_b.max(1e-3);
        fs * fb
    }

    /// Condition flags for `people.flags` derived from the seeded state.
    pub fn start_flags(&self, ph: &PersonHealth) -> (bool, bool) {
        let congenital = ph.cond(Cond::Congenital).has();
        let sick = ph.serious_burden() > 0 || ph.cond(Cond::Diabetes2).has() || congenital;
        (sick, congenital)
    }
}

/// Id helper for tests.
#[allow(dead_code)]
pub fn pid(i: u32) -> PersonId {
    PersonId(i)
}
