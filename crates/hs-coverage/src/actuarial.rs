//! Actuarial arithmetic: cost-sharing terms, the spending distribution, actuarial value and
//! out-of-pocket risk. All amounts here are dollars as `f64`; callers convert to [`Money`].
//!
//! Annual spending of a person is lognormal with a given mean and dispersion, integrated on a grid of
//! equally likely quantiles rescaled so that the grid mean equals the target mean exactly.

use crate::util::{norm_cdf, norm_ppf};
use hs_core::contract::CostSharing;

/// Cost sharing in dollars. `oop_max` is infinite when there is no maximum.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Terms {
    /// Annual deductible.
    pub ded: f64,
    /// Member coinsurance after the deductible.
    pub coins: f64,
    /// Annual out-of-pocket maximum.
    pub oop_max: f64,
}

impl Terms {
    /// Terms from a contract; `income_scale` multiplies all amounts when the contract is income scaled.
    pub fn from_spec(cs: &CostSharing, income_scale: f64) -> Terms {
        let k = if cs.income_scaled { income_scale } else { 1.0 };
        let oop = cs.oop_max.dollars() * k;
        Terms { ded: cs.deductible.dollars() * k, coins: cs.coinsurance as f64, oop_max: if oop <= 0.0 { f64::INFINITY } else { oop } }
    }

    /// Full coverage: the plan pays everything.
    pub const FULL: Terms = Terms { ded: 0.0, coins: 0.0, oop_max: f64::INFINITY };

    /// Terms with the member's share scaled by `s` (cost-sharing reductions: `s` below one).
    pub fn scaled(&self, s: f64) -> Terms {
        Terms { ded: self.ded * s, coins: (self.coins * s).clamp(0.0, 1.0), oop_max: self.oop_max * s }
    }

    /// What the member pays on annual spending `spend` (allowed amounts), ignoring visit copays.
    #[inline]
    pub fn member_pays(&self, spend: f64) -> f64 {
        let m = spend.min(self.ded) + self.coins * (spend - self.ded).max(0.0);
        m.min(self.oop_max).min(spend)
    }

    /// Expected annual plan payments above a per-person stop-loss attachment.
    pub fn excess_plan_paid(&self, mean: f64, sigma: f64, attachment: f64) -> f64 {
        let attachment = attachment.max(0.0);
        let excess = |threshold| lognormal_excess(mean, sigma, threshold);
        if self.coins == 0.0 {
            return excess(self.ded.min(self.oop_max) + attachment);
        }
        if self.coins >= 1.0 || self.oop_max <= self.ded {
            return excess(self.oop_max + attachment);
        }
        // Before the member reaches the OOP maximum, the plan pays a fraction of
        // spending above the deductible. Beyond that point it pays every dollar.
        let cap_spend = self.ded + (self.oop_max - self.ded) / self.coins;
        let share = 1.0 - self.coins;
        let first = self.ded + attachment / share;
        if first >= cap_spend {
            return excess(self.oop_max + attachment);
        }
        share * excess(first) + self.coins * excess(cap_spend)
    }
}

/// Equally likely standard-normal quantiles for numerical integration over annual spending.
#[derive(Clone, Debug)]
pub struct SpendGrid {
    z: Vec<f64>,
}

/// What a plan does with a person's spending distribution.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Exposure {
    /// Mean annual allowed spending (after the moral-hazard multiplier).
    pub spend: f64,
    /// Mean annual amount the plan pays.
    pub plan_paid: f64,
    /// Mean annual out-of-pocket cost (uncapped).
    pub oop_mean: f64,
    /// Variance of the out-of-pocket cost after the cap (below).
    pub oop_var: f64,
    /// Mean out-of-pocket cost after the cap of what a household can actually lose (bankruptcy, Mahoney 2015).
    pub oop_capped_mean: f64,
    /// Mean of the part of out-of-pocket cost the cap absorbed (borne by creditors).
    pub shifted_to_creditors: f64,
}

impl SpendGrid {
    /// A grid of `k` quantiles.
    pub fn new(k: usize) -> SpendGrid {
        let k = k.max(4);
        SpendGrid { z: (0..k).map(|i| norm_ppf((i as f64 + 0.5) / k as f64)).collect() }
    }

    /// Spending values with exactly the requested mean.
    pub fn spends(&self, mean: f64, sigma: f64, out: &mut Vec<f64>) {
        out.clear();
        let mean = mean.max(0.0);
        let mut sum = 0.0;
        for &z in &self.z {
            let s = (sigma * z).exp();
            sum += s;
            out.push(s);
        }
        let scale = if sum > 0.0 { mean * self.z.len() as f64 / sum } else { 0.0 };
        for v in out.iter_mut() {
            *v *= scale;
        }
    }

    /// Standard deviation of claims retained on a life after plan cost sharing and stop-loss.
    pub fn retained_sd(&self, mean: f64, sigma: f64, terms: &Terms, attach: f64) -> f64 {
        let mut values = Vec::with_capacity(self.z.len());
        self.spends(mean, sigma, &mut values);
        let n = values.len() as f64;
        let mut first = 0.0;
        let mut second = 0.0;
        for spend in values {
            let retained = (spend - terms.member_pays(spend)).min(attach);
            first += retained;
            second += retained * retained;
        }
        (second / n - (first / n).powi(2)).max(0.0).sqrt()
    }

    /// Exposure of a person with mean spending `mean` (already including any utilization multiplier) to `terms`,
    /// with household losses capped at `cap` dollars (use `f64::INFINITY` for no cap).
    pub fn exposure(&self, mean: f64, sigma: f64, terms: &Terms, cap: f64, scratch: &mut Vec<f64>) -> Exposure {
        self.spends(mean, sigma, scratch);
        let n = scratch.len() as f64;
        let (mut plan, mut oop, mut capped, mut capped2, mut shifted) = (0.0, 0.0, 0.0, 0.0, 0.0);
        for &s in scratch.iter() {
            let m = terms.member_pays(s);
            plan += s - m;
            oop += m;
            let c = m.min(cap);
            capped += c;
            capped2 += c * c;
            shifted += m - c;
        }
        let capped_mean = capped / n;
        Exposure {
            spend: mean,
            plan_paid: plan / n,
            oop_mean: oop / n,
            oop_var: (capped2 / n - capped_mean * capped_mean).max(0.0),
            oop_capped_mean: capped_mean,
            shifted_to_creditors: shifted / n,
        }
    }
}

/// Actuarial value at the average person: the plan's paid share of spending.
pub fn actuarial_value(grid: &SpendGrid, mean: f64, sigma: f64, terms: &Terms) -> f64 {
    let mut s = Vec::with_capacity(32);
    let e = grid.exposure(mean, sigma, terms, f64::INFINITY, &mut s);
    if e.spend > 0.0 { e.plan_paid / e.spend } else { 1.0 }
}

/// `E[(S - a)+]` for lognormal `S` with mean `mean` and log-sd `sigma`: expected claims above an attachment point.
pub fn lognormal_excess(mean: f64, sigma: f64, attach: f64) -> f64 {
    if mean <= 0.0 || attach == f64::INFINITY {
        return 0.0;
    }
    if attach <= 0.0 {
        return mean;
    }
    if sigma <= 0.0 {
        return (mean - attach).max(0.0);
    }
    let mu = mean.ln() - sigma * sigma / 2.0;
    let d1 = (mu + sigma * sigma - attach.ln()) / sigma;
    let d2 = d1 - sigma;
    (mean * norm_cdf(d1) - attach * norm_cdf(d2)).max(0.0)
}

/// Spending multiplier from plan generosity (RAND-style moral hazard): above 1 for generous plans.
#[inline]
pub fn utilization_multiplier(slope: f64, av: f64, reference_av: f64) -> f64 {
    (1.0 + slope * (av - reference_av)).max(0.2)
}

#[cfg(test)]
mod tests {
    use super::*;
    use hs_core::units::Money;

    #[test]
    fn stop_loss_attaches_to_plan_payments_after_member_cost_sharing() {
        for oop_max in [0.0, 500.0, 5_000.0, f64::INFINITY] {
            for coins in [0.0, 0.2, 1.0] {
                let t = Terms { ded: 1_000.0, coins, oop_max };
                for spend in [400.0, 3_000.0, 30_000.0] {
                    for attachment in [0.0, 1_000.0, 19_000.0, 25_000.0] {
                        let actual = (spend - t.member_pays(spend) - attachment).max(0.0);
                        assert!((t.excess_plan_paid(spend, 0.0, attachment) - actual).abs() < 1e-8);
                    }
                }
            }
        }
        let terms = Terms { ded: 1_000.0, coins: 0.2, oop_max: 5_000.0 };
        let recovered = terms.excess_plan_paid(9_000.0, 1.6, 100_000.0);
        assert!(recovered > 0.0);
        assert_eq!(recovered, lognormal_excess(9_000.0, 1.6, 105_000.0));
        assert!(recovered < Terms::FULL.excess_plan_paid(9_000.0, 1.6, 100_000.0));
        let grid = SpendGrid::new(32);
        let retained = |a| grid.retained_sd(9_000.0, 1.6, &terms, a);
        assert_eq!(retained(0.0), 0.0);
        assert!(retained(5_000.0) < retained(25_000.0));
        assert!(retained(25_000.0) < retained(f64::INFINITY));
    }

    fn cs(d: i64, c: f32, o: i64) -> CostSharing {
        CostSharing {
            deductible: Money::from_whole_dollars(d),
            coinsurance: c,
            copay_primary: Money::ZERO,
            oop_max: Money::from_whole_dollars(o),
            income_scaled: false,
        }
    }

    #[test]
    fn member_pays_applies_deductible_coinsurance_and_cap() {
        let t = Terms::from_spec(&cs(1000, 0.2, 5000), 1.0);
        assert_eq!(t.member_pays(500.0), 500.0);
        assert!((t.member_pays(6000.0) - 2000.0).abs() < 1e-4);
        assert!((t.member_pays(100_000.0) - 5000.0).abs() < 1e-4);
        assert_eq!(Terms::FULL.member_pays(1e6), 0.0);
        let half = t.scaled(0.5);
        assert!((half.member_pays(100_000.0) - 2500.0).abs() < 1e-4);
    }

    #[test]
    fn grid_mean_is_exact_and_av_orders_plans() {
        let g = SpendGrid::new(24);
        let mut s = Vec::new();
        g.spends(7000.0, 1.6, &mut s);
        let m: f64 = s.iter().sum::<f64>() / s.len() as f64;
        assert!((m - 7000.0).abs() < 1e-6);
        let gold = actuarial_value(&g, 7000.0, 1.6, &Terms::from_spec(&cs(500, 0.1, 4000), 1.0));
        let bronze = actuarial_value(&g, 7000.0, 1.6, &Terms::from_spec(&cs(7000, 0.4, 9000), 1.0));
        assert!(gold > bronze && gold < 1.0 && bronze > 0.2, "{gold} {bronze}");
        assert!((actuarial_value(&g, 7000.0, 1.6, &Terms::FULL) - 1.0).abs() < 1e-9);
    }

    #[test]
    fn cap_shifts_losses_to_creditors() {
        let g = SpendGrid::new(24);
        let mut s = Vec::new();
        let e = g.exposure(7000.0, 1.6, &Terms { ded: 1e9, coins: 1.0, oop_max: f64::INFINITY }, 3000.0, &mut s);
        assert!(e.oop_capped_mean < e.oop_mean && e.shifted_to_creditors > 0.0);
        assert!((e.oop_mean - e.oop_capped_mean - e.shifted_to_creditors).abs() < 1e-6);
    }

    #[test]
    fn excess_loss_formula() {
        assert!((lognormal_excess(7000.0, 1.6, 0.0) - 7000.0).abs() < 1e-9);
        let a = lognormal_excess(7000.0, 1.6, 100_000.0);
        let b = lognormal_excess(7000.0, 1.6, 250_000.0);
        assert!(a > b && b > 0.0 && a < 7000.0);
    }
}
