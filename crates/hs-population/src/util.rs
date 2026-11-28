//! Small numeric helpers: normalisation, inverse normal CDF, truncated and Pareto draws.

use hs_core::rng::{StreamRng, sample};

/// Divide by the sum so the entries sum to 1 (all zero stays zero).
pub fn normalised<const N: usize>(mut v: [f64; N]) -> [f64; N] {
    let s: f64 = v.iter().sum();
    if s > 0.0 {
        for x in &mut v {
            *x /= s;
        }
    }
    v
}

/// Inverse of the standard normal CDF (Acklam's rational approximation, relative error about 1e-9).
#[allow(clippy::excessive_precision)]
pub fn inv_norm_cdf(p: f64) -> f64 {
    const A: [f64; 6] = [-3.969683028665376e1, 2.209460984245205e2, -2.759285104469687e2, 1.383577518672690e2, -3.066479806614716e1, 2.506628277459239];
    const B: [f64; 5] = [-5.447609879822406e1, 1.615858368580409e2, -1.556989798598866e2, 6.680131188771972e1, -1.328068155288572e1];
    const C: [f64; 6] = [-7.784894002430293e-3, -3.223964580411365e-1, -2.400758277161838, -2.549732539343734, 4.374664141464968, 2.938163982698783];
    const D: [f64; 4] = [7.784695709041462e-3, 3.224671290700398e-1, 2.445134137142996, 3.754408661907416];
    let p = p.clamp(1e-12, 1.0 - 1e-12);
    let plow = 0.02425;
    if p < plow {
        let q = (-2.0 * p.ln()).sqrt();
        (((((C[0] * q + C[1]) * q + C[2]) * q + C[3]) * q + C[4]) * q + C[5])
            / ((((D[0] * q + D[1]) * q + D[2]) * q + D[3]) * q + 1.0)
    } else if p <= 1.0 - plow {
        let q = p - 0.5;
        let r = q * q;
        (((((A[0] * r + A[1]) * r + A[2]) * r + A[3]) * r + A[4]) * r + A[5]) * q
            / (((((B[0] * r + B[1]) * r + B[2]) * r + B[3]) * r + B[4]) * r + 1.0)
    } else {
        let q = (-2.0 * (1.0 - p).ln()).sqrt();
        -(((((C[0] * q + C[1]) * q + C[2]) * q + C[3]) * q + C[4]) * q + C[5])
            / ((((D[0] * q + D[1]) * q + D[2]) * q + D[3]) * q + 1.0)
    }
}

/// Logistic function.
#[inline]
pub fn logistic(x: f64) -> f64 {
    1.0 / (1.0 + (-x).exp())
}

/// A normal draw truncated to `[lo, hi]` by rejection (clamped after 12 tries). Two draws per try.
pub fn trunc_normal(rng: &mut StreamRng, mean: f64, sd: f64, lo: f64, hi: f64) -> f64 {
    for _ in 0..12 {
        let x = sample::normal(rng, mean, sd);
        if x >= lo && x <= hi {
            return x;
        }
    }
    mean.clamp(lo, hi)
}

/// A draw from the density proportional to `s^-a` on `[lo, hi]` (continuous bounded power law). One draw.
pub fn bounded_power_law(rng: &mut StreamRng, a: f64, lo: f64, hi: f64) -> f64 {
    let u = sample::uniform(rng);
    bounded_power_law_at(u, a, lo, hi)
}

/// As [`bounded_power_law`] from a given uniform (the inverse CDF).
pub fn bounded_power_law_at(u: f64, a: f64, lo: f64, hi: f64) -> f64 {
    if (a - 1.0).abs() < 1e-9 {
        return lo * (hi / lo).powf(u);
    }
    let e = 1.0 - a;
    let (l, h) = (lo.powf(e), hi.powf(e));
    (l + u * (h - l)).powf(1.0 / e)
}

/// A log-normal-bodied, Pareto-tailed multiplier with unit median: `exp(sigma z)` below the
/// `tail_start` quantile, and a Pareto continuation with index `alpha` above it. One draw.
pub fn tailed_lognormal(rng: &mut StreamRng, sigma: f64, tail_start: f64, alpha: f64) -> f64 {
    let u = sample::uniform(rng);
    tailed_from_uniform(u, sigma, tail_start, alpha)
}

/// As [`tailed_lognormal`] from a given uniform.
pub fn tailed_from_uniform(u: f64, sigma: f64, tail_start: f64, alpha: f64) -> f64 {
    if u < tail_start {
        (sigma * inv_norm_cdf(u)).exp()
    } else {
        let x0 = (sigma * inv_norm_cdf(tail_start)).exp();
        x0 * ((1.0 - tail_start) / (1.0 - u).max(1e-12)).powf(1.0 / alpha)
    }
}

/// Index of the band containing `x` given the ascending lower edges (`edges[0]` is the lowest band's edge).
#[inline]
pub fn band(x: f64, edges: &[f64]) -> usize {
    edges.iter().rposition(|e| x >= *e).unwrap_or(0)
}

/// Pick from `weights` (need not be normalised); falls back to the last index.
#[inline]
pub fn pick(rng: &mut StreamRng, weights: &[f64]) -> usize {
    sample::weighted_index(rng, weights).unwrap_or(weights.len().saturating_sub(1))
}

/// A uniform integer in `0..n` from one draw.
#[inline]
pub fn below(rng: &mut StreamRng, n: usize) -> usize {
    ((sample::uniform(rng) * n as f64) as usize).min(n.saturating_sub(1))
}

/// Dollars to `Money` (cents).
#[inline]
pub fn dollars(x: f64) -> hs_core::units::Money {
    hs_core::units::Money::from_dollars(x)
}

#[cfg(test)]
mod tests {
    use super::*;
    use hs_core::rng::{StreamKind, stream};

    #[test]
    fn inverse_normal() {
        assert!(inv_norm_cdf(0.5).abs() < 1e-9);
        assert!((inv_norm_cdf(0.975) - 1.959964).abs() < 1e-5);
        assert!((inv_norm_cdf(0.001) + 3.090232).abs() < 1e-4);
        assert!((inv_norm_cdf(0.9999) - 3.719016).abs() < 1e-3);
    }

    #[test]
    fn power_law_stays_in_bounds_and_has_the_target_mean() {
        let mut r = stream(1, StreamKind::Population, 0, 0, 0);
        let mut sum = 0.0;
        let n = 50_000;
        for _ in 0..n {
            let s = bounded_power_law(&mut r, 1.87, 10.0, 50.0);
            assert!((10.0..=50.0).contains(&s));
            sum += s.floor();
        }
        let mean = sum / n as f64;
        assert!((mean - 20.0).abs() < 1.0, "{mean}");
    }

    #[test]
    fn tailed_lognormal_has_unit_median_and_heavier_tail() {
        let mut r = stream(2, StreamKind::Population, 0, 0, 0);
        let mut v: Vec<f64> = (0..100_000).map(|_| tailed_lognormal(&mut r, 0.55, 0.9, 2.6)).collect();
        v.sort_by(|a, b| a.partial_cmp(b).unwrap());
        assert!((v[50_000] - 1.0).abs() < 0.03);
        let plain99 = (0.55 * inv_norm_cdf(0.99)).exp();
        assert!(v[99_000] > plain99, "pareto tail exceeds the lognormal at the 99th percentile");
        assert!(v.iter().all(|x| x.is_finite() && *x > 0.0));
    }

    #[test]
    fn normalised_sums_to_one() {
        let v = normalised([1.0, 3.0]);
        assert!((v[0] - 0.25).abs() < 1e-12 && (v.iter().sum::<f64>() - 1.0).abs() < 1e-12);
        assert_eq!(normalised([0.0, 0.0]), [0.0, 0.0]);
        assert_eq!(band(37.0, &[0.0, 20.0, 35.0, 50.0]), 2);
    }
}
