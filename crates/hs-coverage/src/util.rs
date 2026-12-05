//! Small numeric helpers: normal quantiles, deterministic uniforms, interpolation.

use hs_core::rng::{RunSeeds, StreamKind, first_uniform};
use hs_core::units::Money;

/// Dollars (float) to cents.
#[inline]
pub fn money(dollars: f64) -> Money {
    Money::from_dollars(dollars)
}

/// Standard normal cumulative distribution (Abramowitz and Stegun 26.2.17; error below 1e-7).
pub fn norm_cdf(x: f64) -> f64 {
    let t = 1.0 / (1.0 + 0.231_641_9 * x.abs());
    let d = 0.398_942_280_4 * (-x * x / 2.0).exp();
    let p = d * t * (0.319_381_530 + t * (-0.356_563_782 + t * (1.781_477_937 + t * (-1.821_255_978 + t * 1.330_274_429))));
    if x >= 0.0 { 1.0 - p } else { p }
}

/// Inverse of the standard normal CDF (Acklam's approximation; relative error about 1e-9).
pub fn norm_ppf(p: f64) -> f64 {
    let p = p.clamp(1e-12, 1.0 - 1e-12);
    const A: [f64; 6] = [-3.969_683_028_665_376e1, 2.209_460_984_245_205e2, -2.759_285_104_469_687e2, 1.383_577_518_672_69e2, -3.066_479_806_614_716e1, 2.506_628_277_459_239];
    const B: [f64; 5] = [-5.447_609_879_822_406e1, 1.615_858_368_580_409e2, -1.556_989_798_598_866e2, 6.680_131_188_771_972e1, -1.328_068_155_288_572e1];
    const C: [f64; 6] = [-7.784_894_002_430_293e-3, -3.223_964_580_411_365e-1, -2.400_758_277_161_838, -2.549_732_539_343_734, 4.374_664_141_464_968, 2.938_163_982_698_783];
    const D: [f64; 4] = [7.784_695_709_041_462e-3, 3.224_671_290_700_398e-1, 2.445_134_137_142_996, 3.754_408_661_907_416];
    let lo = 0.02425;
    if p < lo {
        let q = (-2.0 * p.ln()).sqrt();
        (((((C[0] * q + C[1]) * q + C[2]) * q + C[3]) * q + C[4]) * q + C[5]) / ((((D[0] * q + D[1]) * q + D[2]) * q + D[3]) * q + 1.0)
    } else if p <= 1.0 - lo {
        let q = p - 0.5;
        let r = q * q;
        (((((A[0] * r + A[1]) * r + A[2]) * r + A[3]) * r + A[4]) * r + A[5]) * q
            / (((((B[0] * r + B[1]) * r + B[2]) * r + B[3]) * r + B[4]) * r + 1.0)
    } else {
        let q = (-2.0 * (1.0 - p).ln()).sqrt();
        -(((((C[0] * q + C[1]) * q + C[2]) * q + C[3]) * q + C[4]) * q + C[5]) / ((((D[0] * q + D[1]) * q + D[2]) * q + D[3]) * q + 1.0)
    }
}

/// Logistic function.
#[inline]
pub fn logistic(x: f64) -> f64 {
    1.0 / (1.0 + (-x).exp())
}

/// Piecewise-linear interpolation through `(xs, ys)`; flat outside the ends. `xs` ascending.
pub fn interp(xs: &[f64], ys: &[f64], x: f64) -> f64 {
    debug_assert_eq!(xs.len(), ys.len());
    if x <= xs[0] {
        return ys[0];
    }
    for i in 1..xs.len() {
        if x <= xs[i] {
            let w = (x - xs[i - 1]) / (xs[i] - xs[i - 1]).max(1e-12);
            return ys[i - 1] + w * (ys[i] - ys[i - 1]);
        }
    }
    ys[ys.len() - 1]
}

/// A deterministic uniform draw in `[0, 1)` for `(kind, entity, period, salt)`.
#[inline]
pub fn u01(seeds: &RunSeeds, kind: StreamKind, entity: u64, period: u32, salt: u32) -> f64 {
    first_uniform(seeds.seed_for(kind), kind, entity, period, salt)
}

/// A deterministic standard normal draw for `(kind, entity, period, salt)` (inverse-CDF of one uniform).
#[inline]
pub fn z01(seeds: &RunSeeds, kind: StreamKind, entity: u64, period: u32, salt: u32) -> f64 {
    norm_ppf(u01(seeds, kind, entity, period, salt).clamp(1e-9, 1.0 - 1e-9))
}

/// Salts that keep each purpose's random stream separate (never reuse a number).
#[allow(missing_docs)]
pub mod salt {
    pub const CHOICE_ATTEND: u32 = 0x101;
    pub const CHOICE_NOISE: u32 = 0x102;
    pub const CHOICE_WORKER: u32 = 0x103;
    pub const ADVISOR_USE: u32 = 0x104;
    pub const ADVISOR_PICK: u32 = 0x105;
    /// Persistent tastes in coverage choice: one per (person, product), the covered nest, and going without.
    pub const CHOICE_TASTE_PLAN: u32 = 0x106;
    pub const CHOICE_TASTE_COVERED: u32 = 0x107;
    pub const CHOICE_TASTE_WITHOUT: u32 = 0x108;
    pub const MARKETPLACE_REVIEW: u32 = 0x109;
    pub const MEDICAID_TAKEUP: u32 = 0x110;
    pub const MEDICAID_CHURN: u32 = 0x111;
    pub const MEDICAID_REENROLL: u32 = 0x112;
    pub const MEDICAID_INITIAL_REVIEW: u32 = 0x11b;
    pub const MEDICAID_DUAL: u32 = 0x115;
    pub const EXPANSION: u32 = 0x113;
    pub const STATE_RESIDENCE: u32 = 0x119;
    pub const COUNTY_RESIDENCE: u32 = 0x11a;
    pub const GEO: u32 = 0x114;
    pub const EMPLOYER_TASTE: u32 = 0x120;
    pub const EMPLOYER_INIT: u32 = 0x121;
    pub const EMPLOYER_ATTRS: u32 = 0x122;
    pub const DENIAL: u32 = 0x130;
    pub const DENIAL_APPEAL: u32 = 0x131;
    pub const PRIOR_AUTH: u32 = 0x132;
    pub const FRAUD_CATCH: u32 = 0x133;
    pub const POOL_APPLY: u32 = 0x140;
    pub const POOL_APPROVE: u32 = 0x141;
    pub const CROWDFUND: u32 = 0x142;
    pub const CROWDFUND_DONORS: u32 = 0x143;
    pub const FAP: u32 = 0x144;
    pub const DEBT_SALE: u32 = 0x145;
    pub const SEARCH: u32 = 0x150;
    pub const SEARCH_SAMPLE: u32 = 0x151;
    pub const DECIDE_FIRM: u32 = 0x152;
    pub const DECIDE_CONSUMER: u32 = 0x153;
    pub const DECIDE_EMPLOYER: u32 = 0x154;
    pub const SEED: u32 = 0x160;
    pub const SHARING_PAY: u32 = 0x170;
    pub const SHOCK: u32 = 0x171;
    pub const AFFINITY: u32 = 0x172;
    pub const JOB: u32 = 0x173;
    pub const SPOUSE_PLAN: u32 = 0x174;
    pub const RETIREE_OFFER: u32 = 0x175;
    pub const SENIOR_PDP: u32 = 0x176;
    pub const LTC_TAKEUP: u32 = 0x177;
    pub const SSI: u32 = 0x178;
    /// Dental benefit draws (rider and stand-alone plan), offsets 0..16.
    pub const DENTAL: u32 = 0x180;
}
