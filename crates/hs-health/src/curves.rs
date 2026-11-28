//! Age curves and small probability helpers.

use hs_core::params::ParamSet;
use std::cell::RefCell;

/// Ages at which curve parameters are given (`...a0`, `...a15`, ...). Between
/// knots values are interpolated linearly; beyond the last knot the last
/// value is held.
pub const KNOTS: [u32; 10] = [0, 15, 25, 35, 45, 55, 65, 75, 85, 95];

/// Highest age (years) for which tables are tabulated; older ages clamp to it.
pub const MAX_AGE: usize = 120;

/// A function of age in whole years, tabulated for O(1) lookup.
#[derive(Clone, Debug)]
pub struct AgeCurve {
    v: Vec<f32>,
}

impl AgeCurve {
    /// Interpolate `vals` (one per [`KNOTS`] entry).
    pub fn from_knots(vals: &[f32; 10]) -> AgeCurve {
        let mut v = Vec::with_capacity(MAX_AGE + 1);
        for age in 0..=MAX_AGE as u32 {
            let k = KNOTS.iter().rposition(|&a| a <= age).unwrap_or(0);
            if k + 1 >= KNOTS.len() {
                v.push(vals[9]);
            } else {
                let (a0, a1) = (KNOTS[k] as f32, KNOTS[k + 1] as f32);
                // Childhood is flat: the first segment ramps only over ages 10..15, so conditions that
                // begin in adolescence do not appear in small children.
                let a0 = if k == 0 { 10.0 } else { a0 };
                let t = ((age as f32 - a0) / (a1 - a0)).clamp(0.0, 1.0);
                v.push(vals[k] + (vals[k + 1] - vals[k]) * t);
            }
        }
        AgeCurve { v }
    }

    /// A constant curve.
    pub fn constant(x: f32) -> AgeCurve {
        AgeCurve { v: vec![x; MAX_AGE + 1] }
    }

    /// Value at `age` years.
    #[inline]
    pub fn at(&self, age: u32) -> f32 {
        self.v[(age as usize).min(MAX_AGE)]
    }

    /// Multiply every value by `k`.
    pub fn scaled(mut self, k: f32) -> AgeCurve {
        for x in &mut self.v {
            *x *= k;
        }
        self
    }

    /// Mean of the curve over `[lo, hi]` inclusive.
    pub fn mean_over(&self, lo: u32, hi: u32) -> f32 {
        let (lo, hi) = (lo as usize, (hi as usize).min(MAX_AGE));
        self.v[lo..=hi].iter().sum::<f32>() / (hi - lo + 1) as f32
    }
}

/// An age curve for women (or both sexes) with a constant male multiplier.
#[derive(Clone, Debug)]
pub struct SexCurve {
    f: AgeCurve,
    male_ratio: f32,
}

impl SexCurve {
    /// The same value at every age, `male_ratio` times as large for men.
    pub fn constant(x: f32, male_ratio: f32) -> SexCurve {
        SexCurve { f: AgeCurve::constant(x), male_ratio }
    }

    /// Value for a person of `age` years.
    #[inline]
    pub fn at(&self, age: u32, female: bool) -> f32 {
        let x = self.f.at(age);
        if female { x } else { x * self.male_ratio }
    }
}

/// Reads parameters by key and remembers every key that is missing, so a
/// caller can report all of them at once instead of one panic at a time.
pub struct Loader<'a> {
    ps: &'a ParamSet,
    missing: RefCell<Vec<String>>,
}

impl<'a> Loader<'a> {
    /// A loader over `ps`.
    pub fn new(ps: &'a ParamSet) -> Self {
        Loader { ps, missing: RefCell::new(Vec::new()) }
    }

    /// Value of `key` (0 and recorded as missing if undefined).
    pub fn f(&self, key: &str) -> f32 {
        self.d(key) as f32
    }

    /// Value of `key` as `f64`.
    pub fn d(&self, key: &str) -> f64 {
        match self.ps.try_get(key) {
            Some(v) => v,
            None => {
                self.missing.borrow_mut().push(key.to_string());
                0.0
            }
        }
    }

    /// Value of `key`, or `default` if the parameter does not exist (for
    /// fields that are legitimately not applicable to a condition).
    pub fn opt(&self, key: &str, default: f32) -> f32 {
        self.ps.try_get(key).map_or(default, |v| v as f32)
    }

    /// `true` if `key` is defined.
    pub fn has(&self, key: &str) -> bool {
        self.ps.contains(key)
    }

    /// The ten curve parameters `{prefix}.a{knot}` times `scale`.
    pub fn knots(&self, prefix: &str, scale: f32) -> [f32; 10] {
        std::array::from_fn(|i| self.f(&format!("{prefix}.a{}", KNOTS[i])) * scale)
    }

    /// An [`AgeCurve`] from `{prefix}.a{knot}` times `scale`.
    pub fn curve(&self, prefix: &str, scale: f32) -> AgeCurve {
        AgeCurve::from_knots(&self.knots(prefix, scale))
    }

    /// A [`SexCurve`] from `{prefix}.a{knot}` (times `scale`) and `{prefix}.male_ratio`.
    pub fn sex_curve(&self, prefix: &str, scale: f32) -> SexCurve {
        SexCurve { f: self.curve(prefix, scale), male_ratio: self.f(&format!("{prefix}.male_ratio")) }
    }

    /// Every key that was asked for and not defined.
    pub fn missing(&self) -> Vec<String> {
        let mut m = self.missing.borrow().clone();
        m.sort();
        m.dedup();
        m
    }
}

/// Probability of at least one event in a month with hazard `h` (events per month).
#[inline]
pub fn prob(h: f32) -> f32 {
    if h < 1e-3 { h.max(0.0) } else { 1.0 - (-h).exp() }
}

/// Monthly hazard from an annual hazard (events per year).
#[inline]
pub fn monthly(annual: f32) -> f32 {
    annual / 12.0
}

/// Monthly hazard from an annual *probability* of at least one event.
#[inline]
pub fn monthly_from_annual_prob(p: f32) -> f32 {
    -(1.0 - p.clamp(0.0, 0.999)).ln() / 12.0
}

/// Annual probability `p` of an event over 12 months from a monthly hazard.
#[inline]
pub fn annual_prob(h_month: f32) -> f32 {
    1.0 - (-h_month * 12.0).exp()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curve_interpolates_and_clamps() {
        let c = AgeCurve::from_knots(&[0.0, 15.0, 25.0, 35.0, 45.0, 55.0, 65.0, 75.0, 85.0, 95.0]);
        assert_eq!(c.at(0), 0.0);
        assert!((c.at(20) - 20.0).abs() < 1e-4);
        assert_eq!(c.at(200), 95.0);
        assert!((c.mean_over(15, 25) - 20.0).abs() < 0.1);
    }

    #[test]
    fn probability_helpers() {
        assert!((prob(0.5) - (1.0 - (-0.5f32).exp())).abs() < 1e-6);
        assert_eq!(prob(-1.0), 0.0);
        let h = monthly_from_annual_prob(0.12);
        assert!((annual_prob(h) - 0.12).abs() < 1e-5);
    }
}
