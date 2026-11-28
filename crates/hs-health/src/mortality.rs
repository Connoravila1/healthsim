//! Background mortality from life tables, net of the explicitly modelled causes.
//!
//! # Avoiding double counting
//!
//! A US life table's death rate at an age already contains every death,
//! including the heart attacks, cancers, overdoses and so on that this crate
//! models explicitly. The explicit mechanisms are therefore *added* to a
//! background hazard of
//! `life_table_rate(age, sex) x (1 - modeled_share(age band))`,
//! where `modeled_share` is the fraction of the life table's deaths the
//! explicit mechanisms are expected to produce in a population that receives
//! all its care (parameters `health.mortality.modeled_share.*`, graded
//! Assumption: they were set so that an all-care-received run reproduces the
//! life table, see the test `all_care_reproduces_life_table`). When care is
//! forgone the explicit hazards rise and total mortality rises above the
//! life table; the background part does not move. The background hazard is
//! also scaled by frailty relative to the mean frailty for the age.

use crate::curves::{AgeCurve, Loader, MAX_AGE};

/// Ages of the life-table entries (`health.mortality.qx_per1000.<sex>.a<age>`): every single year, 0 to 100 (100 means 100 and over).
pub const LT_KNOTS: [u32; 101] = {
    let mut a = [0u32; 101];
    let mut i = 0;
    while i < 101 {
        a[i] = i as u32;
        i += 1;
    }
    a
};

/// First ages of the bands for the modelled share.
pub const SHARE_BANDS: [u32; 8] = [0, 1, 15, 45, 65, 85, 90, 95];

/// Resolved mortality parameters.
#[derive(Clone, Debug)]
pub struct MortParams {
    /// Annual hazard (not probability) by single year of age, by sex (0 female, 1 male).
    pub hazard: [Vec<f32>; 2],
    /// Remaining life expectancy in years by single year of age, by sex.
    pub ex: [Vec<f32>; 2],
    /// Annual probability of death in the first year of life, by sex.
    pub q0: [f32; 2],
    /// Share of infant deaths in the first month of life.
    pub infant_first_month: f32,
    /// Modelled share of life-table deaths by band.
    pub share: [[f32; 8]; 2],
    /// Log-hazard per unit of frailty above the mean for the age.
    pub frailty_gamma: f32,
    /// Mean frailty by age.
    pub frailty_mean: AgeCurve,
    /// Standard deviation of the personal frailty trait.
    pub frailty_sd: f32,
}

fn log_interp(vals: &[f32]) -> Vec<f32> {
    (0..=MAX_AGE as u32)
        .map(|age| {
            let k = LT_KNOTS.iter().rposition(|&a| a <= age).unwrap_or(0);
            if k + 1 >= LT_KNOTS.len() {
                return vals[LT_KNOTS.len() - 1];
            }
            let (a0, a1) = (LT_KNOTS[k] as f32, LT_KNOTS[k + 1] as f32);
            let t = (age as f32 - a0) / (a1 - a0);
            (vals[k].max(1e-9).ln() * (1.0 - t) + vals[k + 1].max(1e-9).ln() * t).exp()
        })
        .collect()
}

impl MortParams {
    /// Load from parameters.
    pub fn load(ld: &Loader) -> MortParams {
        let mut hazard: [Vec<f32>; 2] = [Vec::new(), Vec::new()];
        let mut ex: [Vec<f32>; 2] = [Vec::new(), Vec::new()];
        let mut q0 = [0.0; 2];
        for (si, sex) in ["female", "male"].iter().enumerate() {
            let q: Vec<f32> =
                LT_KNOTS.iter().map(|a| ld.f(&format!("health.mortality.qx_per1000.{sex}.a{a}")) / 1000.0).collect();
            let mut q = q;
            // The table's closing row (100 and over) has q = 1; use a finite hazard just above the previous age instead.
            if q[100] >= 0.999 {
                q[100] = (q[99] * 1.1).min(0.9);
            }
            q0[si] = q[0];
            let mut h: Vec<f32> = log_interp(&q).iter().map(|p| -(1.0 - p.min(0.999)).ln()).collect();
            // Past the last knot the hazard keeps rising modestly (Gompertz tail), capped.
            for age in 101..=MAX_AGE {
                h[age] = (h[age - 1] * 1.08).min(2.0);
            }
            let mut e = vec![0.0f32; MAX_AGE + 2];
            for age in (0..=MAX_AGE).rev() {
                let surv = (-h[age]).exp();
                e[age] = surv * (e[age + 1] + 1.0) + (1.0 - surv) * 0.5;
            }
            e.pop();
            hazard[si] = h;
            ex[si] = e;
        }
        MortParams {
            hazard,
            ex,
            q0,
            infant_first_month: ld.f("health.mortality.infant_first_month_share"),
            share: ["female", "male"].map(|sx| SHARE_BANDS.map(|a| ld.f(&format!("health.mortality.modeled_share.{sx}.a{a}")))),
            frailty_gamma: ld.f("health.mortality.frailty_log_hazard_per_unit"),
            frailty_mean: ld.curve("health.frailty.mean_by_age", 1.0),
            frailty_sd: ld.f("health.frailty.trait_sd"),
        }
    }

    fn sex(female: bool) -> usize {
        if female { 0 } else { 1 }
    }

    /// Life-table death hazard per month for this age (all causes).
    pub fn life_table_monthly(&self, age_m: u32, female: bool) -> f32 {
        let s = Self::sex(female);
        if age_m < 12 {
            // Infant deaths: the first month carries `infant_first_month` of the year's deaths.
            // A newborn is created at the end of its birth month and first stepped at age 1 month,
            // so ages 0 and 1 share that first-month hazard (only one of them is ever stepped).
            let q = self.q0[s];
            let p = if age_m <= 1 { q * self.infant_first_month } else { q * (1.0 - self.infant_first_month) / 10.0 };
            return -(1.0 - p.min(0.99)).ln();
        }
        self.hazard[s][((age_m / 12) as usize).min(MAX_AGE)] / 12.0
    }

    /// Modelled share of deaths at this age.
    pub fn share_at(&self, age: u32, female: bool) -> f32 {
        let b = SHARE_BANDS.iter().rposition(|&a| a <= age).unwrap_or(0);
        self.share[Self::sex(female)][b]
    }

    /// Background (unmodelled-cause) hazard per month, before the frailty adjustment.
    pub fn background_monthly(&self, age_m: u32, female: bool) -> f32 {
        self.life_table_monthly(age_m, female) * (1.0 - self.share_at(age_m / 12, female))
    }

    /// Frailty multiplier on the background hazard.
    pub fn frailty_mult(&self, age: u32, frailty: f32) -> f32 {
        (self.frailty_gamma * (frailty - self.frailty_mean.at(age))).exp().clamp(0.4, 4.0)
    }

    /// Remaining life expectancy (years) at `age`.
    pub fn life_expectancy(&self, age: u32, female: bool) -> f32 {
        self.ex[Self::sex(female)][(age as usize).min(MAX_AGE)]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn log_interp_hits_knots() {
        let vals: Vec<f32> = (0..101).map(|i| 0.001 * (1.0 + i as f32)).collect();
        let v = log_interp(&vals);
        assert!((v[0] - vals[0]).abs() < 1e-9);
        assert!((v[5] - vals[5]).abs() < 1e-7);
        assert!(v[100] > v[50] && v[50] > v[1]);
    }
}
