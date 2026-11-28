//! Risk factors and relative-risk multipliers.
//!
//! Incidence curves in `params/health` describe the **average** person of a
//! given age and sex. A person's own incidence is the curve times a relative
//! risk built from their smoking, weight, comorbidities, frailty and
//! prevention score, divided by the *average* of that product over the
//! starting population of the same age and sex ([`RiskModel::calibrate`]).
//! So at the start of a run the population-wide incidence reproduces the
//! curve, and it moves only when risk factors move (for example when
//! hypertension goes untreated, or preventive care lapses).

use crate::common::{Cond, Who};
use crate::curves::{AgeCurve, Loader};
use crate::state::PersonHealth;

macro_rules! outs {
    ($( $v:ident => $key:literal ),* $(,)?) => {
        /// Outcomes whose risk is modified by risk factors.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        #[repr(u8)]
        pub enum Out { $( $v, )* }
        impl Out {
            /// Every outcome in index order.
            pub const ALL: [Out; N_OUT] = [ $( Out::$v, )* ];
            /// Parameter-key segment (`health.rr.<key>.*`).
            pub const fn key(self) -> &'static str { match self { $( Out::$v => $key, )* } }
        }
    };
}

/// Number of outcomes with relative-risk tables.
pub const N_OUT: usize = 26;

outs! {
    Hypertension => "hypertension",
    Cad => "cad",
    HeartFailure => "heart_failure",
    Diabetes2 => "diabetes2",
    Ckd => "ckd",
    Copd => "copd",
    Asthma => "asthma",
    Depression => "depression",
    Smi => "smi",
    SubstanceUse => "substance_use",
    Dementia => "dementia",
    Osteoarthritis => "osteoarthritis",
    BackPain => "back_pain",
    Breast => "breast_cancer",
    Colorectal => "colorectal_cancer",
    Lung => "lung_cancer",
    Prostate => "prostate_cancer",
    OtherCancer => "other_cancer",
    Mi => "mi",
    StrokeEvent => "stroke",
    SevereInfection => "severe_infection",
    InjuryMajor => "injury_major",
    Suicide => "suicide",
    Overdose => "overdose",
    Exacerbation => "exacerbation",
    Pandemic => "pandemic_severity",
}

impl Out {
    /// Position in per-outcome arrays.
    #[inline]
    pub const fn idx(self) -> usize {
        self as usize
    }
    /// The onset outcome of a persistent condition, if it has one.
    pub const fn of_cond(c: Cond) -> Option<Out> {
        Some(match c {
            Cond::Hypertension => Out::Hypertension,
            Cond::Cad => Out::Cad,
            Cond::HeartFailure => Out::HeartFailure,
            Cond::Diabetes2 => Out::Diabetes2,
            Cond::Ckd => Out::Ckd,
            Cond::Copd => Out::Copd,
            Cond::Asthma => Out::Asthma,
            Cond::Depression => Out::Depression,
            Cond::Smi => Out::Smi,
            Cond::SubstanceUse => Out::SubstanceUse,
            Cond::Dementia => Out::Dementia,
            Cond::Osteoarthritis => Out::Osteoarthritis,
            Cond::BackPain => Out::BackPain,
            Cond::Breast => Out::Breast,
            Cond::Colorectal => Out::Colorectal,
            Cond::Lung => Out::Lung,
            Cond::Prostate => Out::Prostate,
            Cond::OtherCancer => Out::OtherCancer,
            _ => return None,
        })
    }
}

/// Relative risks of one outcome (1.0 = no effect).
#[derive(Clone, Copy, Debug)]
pub struct Rr {
    /// Current smoker.
    pub smoke_cur: f32,
    /// Former smoker.
    pub smoke_fmr: f32,
    /// Overweight.
    pub over: f32,
    /// Obese.
    pub obese: f32,
    /// Hypertension, controlled.
    pub htn_c: f32,
    /// Hypertension, uncontrolled or undiagnosed.
    pub htn_u: f32,
    /// Diabetes (either type).
    pub dm: f32,
    /// Coronary artery disease.
    pub cad: f32,
    /// Heart failure.
    pub hf: f32,
    /// Kidney disease.
    pub ckd: f32,
    /// Prior stroke.
    pub stroke: f32,
    /// COPD.
    pub copd: f32,
    /// Depression or anxiety.
    pub depr: f32,
    /// Serious mental illness.
    pub smi: f32,
    /// Substance use disorder.
    pub sud: f32,
    /// Dementia.
    pub dementia: f32,
    /// Added relative risk per unit of frailty (`1 + frail * frailty`).
    pub frail: f32,
    /// Share of the risk removed at prevention score 1.
    pub prev_eff: f32,
}

impl Rr {
    /// Read `{prefix}.*`; absent fields mean "no effect".
    pub fn load(ld: &Loader, prefix: &str) -> Rr {
        let g = |f: &str| ld.opt(&format!("{prefix}.{f}"), 1.0);
        Rr {
            smoke_cur: g("smoke_current"),
            smoke_fmr: g("smoke_former"),
            over: g("overweight"),
            obese: g("obese"),
            htn_c: g("htn_controlled"),
            htn_u: g("htn_uncontrolled"),
            dm: g("diabetes"),
            cad: g("cad"),
            hf: g("heart_failure"),
            ckd: g("ckd"),
            stroke: g("stroke"),
            copd: g("copd"),
            depr: g("depression"),
            smi: g("smi"),
            sud: g("substance_use"),
            dementia: g("dementia"),
            frail: ld.opt(&format!("{prefix}.frailty_per_unit"), 0.0),
            prev_eff: ld.opt(&format!("{prefix}.prevention_effect"), 0.0),
        }
    }

    /// The unnormalised multiplier for this person.
    pub fn raw(&self, ph: &PersonHealth) -> f32 {
        let mut m = 1.0f32;
        m *= match ph.smoking {
            2 => self.smoke_cur,
            1 => self.smoke_fmr,
            _ => 1.0,
        };
        m *= match ph.bmi {
            2 => self.obese,
            1 => self.over,
            _ => 1.0,
        };
        let htn = ph.cond(Cond::Hypertension);
        if htn.has() {
            m *= if htn.controlled() { self.htn_c } else { self.htn_u };
        }
        if ph.cond(Cond::Diabetes2).has() || ph.cond(Cond::Diabetes1).has() {
            m *= self.dm;
        }
        if ph.cond(Cond::Cad).has() {
            m *= self.cad;
        }
        if ph.cond(Cond::HeartFailure).has() {
            m *= self.hf;
        }
        if ph.cond(Cond::Ckd).has() || ph.cond(Cond::Esrd).has() {
            m *= self.ckd;
        }
        if ph.cond(Cond::StrokeHx).has() {
            m *= self.stroke;
        }
        if ph.cond(Cond::Copd).has() {
            m *= self.copd;
        }
        if ph.cond(Cond::Depression).has() {
            m *= self.depr;
        }
        if ph.cond(Cond::Smi).has() {
            m *= self.smi;
        }
        if ph.cond(Cond::SubstanceUse).has() {
            m *= self.sud;
        }
        if ph.cond(Cond::Dementia).has() {
            m *= self.dementia;
        }
        m *= 1.0 + self.frail * ph.frailty;
        m *= (1.0 - self.prev_eff * ph.prevention).max(0.2);
        m
    }
}

/// Number of 5-year age bands used for normalisation.
const BANDS: usize = 25;

#[inline]
fn band(who: &Who) -> usize {
    let b = (who.age / 5) as usize;
    b.min(BANDS - 1) + if who.female { 0 } else { BANDS }
}

/// Dynamics and starting levels of smoking and weight.
#[derive(Clone, Debug)]
pub struct RiskFactorParams {
    /// Smoking initiation, per 1000 never-smokers per year.
    pub smoke_init: AgeCurve,
    /// Annual probability a current smoker quits.
    pub smoke_quit: f32,
    /// Annual probability a former smoker relapses.
    pub smoke_relapse: f32,
    /// Annual probability of moving up one weight class, per 1000.
    pub bmi_up: AgeCurve,
    /// Annual probability of moving down one weight class.
    pub bmi_down: f32,
    /// Starting share of current smokers by age.
    pub init_smoke_cur: AgeCurve,
    /// Starting share of former smokers by age.
    pub init_smoke_fmr: AgeCurve,
    /// Starting share overweight by age.
    pub init_over: AgeCurve,
    /// Starting share obese by age.
    pub init_obese: AgeCurve,
    /// Male-to-female ratio of smoking.
    pub smoke_male_ratio: f32,
    /// Prevention-score gain from a wellness visit.
    pub gain_wellness: f32,
    /// Gain from a screening or vaccination.
    pub gain_screen: f32,
    /// Gain from a month of received maintenance care.
    pub gain_maint: f32,
    /// Monthly decay of the prevention score.
    pub decay: f32,
    /// Mean starting prevention score.
    pub init_prevention: f32,
    /// Reference quality of care (what the quality effects are measured against).
    pub q_ref: f32,
    /// Weight of a new observation in the running quality average.
    pub q_alpha: f32,
    /// Extra annual smoking-cessation probability at prevention score 1.
    pub quit_prev_boost: f32,
}

impl RiskFactorParams {
    fn load(ld: &Loader) -> Self {
        RiskFactorParams {
            smoke_init: ld.curve("health.risk.smoking.initiation_per1000", 1.0),
            smoke_quit: ld.f("health.risk.smoking.quit_annual"),
            smoke_relapse: ld.f("health.risk.smoking.relapse_annual"),
            bmi_up: ld.curve("health.risk.bmi.up_per1000", 1.0),
            bmi_down: ld.f("health.risk.bmi.down_annual"),
            init_smoke_cur: ld.curve("health.risk.smoking.prev_current", 1.0),
            init_smoke_fmr: ld.curve("health.risk.smoking.prev_former", 1.0),
            init_over: ld.curve("health.risk.bmi.prev_overweight", 1.0),
            init_obese: ld.curve("health.risk.bmi.prev_obese", 1.0),
            smoke_male_ratio: ld.f("health.risk.smoking.male_ratio"),
            gain_wellness: ld.f("health.prevention.gain_wellness"),
            gain_screen: ld.f("health.prevention.gain_screening"),
            gain_maint: ld.f("health.prevention.gain_maintenance"),
            decay: ld.f("health.prevention.decay_monthly"),
            init_prevention: ld.f("health.prevention.initial_mean"),
            q_ref: ld.f("health.quality.reference"),
            q_alpha: ld.f("health.quality.ema_weight"),
            quit_prev_boost: ld.f("health.prevention.quit_boost_annual"),
        }
    }
}

/// Relative-risk tables, their normalisation and the risk-factor dynamics.
#[derive(Clone, Debug)]
pub struct RiskModel {
    /// Relative risks by [`Out`].
    pub rr: Vec<Rr>,
    /// Normalising divisors by outcome and (sex, 5-year band); 1.0 until calibrated.
    norm: Vec<[f32; 2 * BANDS]>,
    /// Risk-factor dynamics.
    pub rf: RiskFactorParams,
}

impl RiskModel {
    /// Load from parameters.
    pub fn load(ld: &Loader) -> RiskModel {
        RiskModel {
            rr: Out::ALL.iter().map(|o| Rr::load(ld, &format!("health.rr.{}", o.key()))).collect(),
            norm: vec![[1.0; 2 * BANDS]; N_OUT],
            rf: RiskFactorParams::load(ld),
        }
    }

    /// Normalised multiplier of `out` for this person.
    #[inline]
    pub fn mult(&self, out: Out, who: &Who, ph: &PersonHealth) -> f32 {
        self.rr[out.idx()].raw(ph) * self.norm[out.idx()][band(who)]
    }

    /// Set the normalisation from the starting population: divisor = mean raw
    /// multiplier of each (sex, age band). Bands with fewer than `min_n`
    /// people keep the overall mean of their sex.
    pub fn calibrate<'a>(&mut self, people: impl Iterator<Item = (Who, &'a PersonHealth)>, min_n: usize) {
        let mut sum = vec![[0.0f64; 2 * BANDS]; N_OUT];
        let mut cnt = [0usize; 2 * BANDS];
        for (who, ph) in people {
            let b = band(&who);
            cnt[b] += 1;
            for o in Out::ALL {
                sum[o.idx()][b] += self.rr[o.idx()].raw(ph) as f64;
            }
        }
        for o in Out::ALL {
            for sex in 0..2 {
                let lo = sex * BANDS;
                let tot_n: usize = cnt[lo..lo + BANDS].iter().sum();
                let tot_s: f64 = sum[o.idx()][lo..lo + BANDS].iter().sum();
                let overall = if tot_n > 0 { tot_s / tot_n as f64 } else { 1.0 };
                for b in lo..lo + BANDS {
                    let mean = if cnt[b] >= min_n { sum[o.idx()][b] / cnt[b] as f64 } else { overall };
                    self.norm[o.idx()][b] = if mean > 1e-6 { (1.0 / mean) as f32 } else { 1.0 };
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hs_core::ids::PersonId;

    fn who(age: u32, female: bool) -> Who {
        Who { id: PersonId(0), idx: 0, age_m: age * 12, age, female, care_seeking: 0.5, literacy: 0.5, limited: false }
    }

    #[test]
    fn normalisation_makes_average_multiplier_one() {
        let rr = Rr { smoke_cur: 10.0, smoke_fmr: 3.0, over: 1.0, obese: 1.0, htn_c: 1.0, htn_u: 1.0, dm: 1.0, cad: 1.0, hf: 1.0, ckd: 1.0, stroke: 1.0, copd: 1.0, depr: 1.0, smi: 1.0, sud: 1.0, dementia: 1.0, frail: 0.0, prev_eff: 0.0 };
        let mut m = RiskModel { rr: vec![rr; N_OUT], norm: vec![[1.0; 2 * BANDS]; N_OUT], rf: dummy_rf() };
        let mut phs = Vec::new();
        for i in 0..1000 {
            phs.push(PersonHealth { smoking: if i % 10 == 0 { 2 } else if i % 5 == 1 { 1 } else { 0 }, ..Default::default() });
        }
        m.calibrate(phs.iter().map(|p| (who(50, true), p)), 10);
        let mean: f32 = phs.iter().map(|p| m.mult(Out::Lung, &who(50, true), p)).sum::<f32>() / 1000.0;
        assert!((mean - 1.0).abs() < 1e-3, "{mean}");
        let smoker = phs.iter().find(|p| p.smoking == 2).unwrap();
        let never = phs.iter().find(|p| p.smoking == 0).unwrap();
        assert!(m.mult(Out::Lung, &who(50, true), smoker) > 5.0 * m.mult(Out::Lung, &who(50, true), never));
    }

    fn dummy_rf() -> RiskFactorParams {
        let c = AgeCurve::constant(0.0);
        RiskFactorParams {
            smoke_init: c.clone(), smoke_quit: 0.0, smoke_relapse: 0.0, bmi_up: c.clone(), bmi_down: 0.0,
            init_smoke_cur: c.clone(), init_smoke_fmr: c.clone(), init_over: c.clone(), init_obese: c,
            smoke_male_ratio: 1.0, gain_wellness: 0.0, gain_screen: 0.0, gain_maint: 0.0, decay: 0.0,
            init_prevention: 0.0, q_ref: 0.7, q_alpha: 0.2, quit_prev_boost: 0.0,
        }
    }
}
