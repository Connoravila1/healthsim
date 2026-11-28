//! Common random numbers (CRN).
//!
//! # The CRN guarantee
//!
//! Every random draw in the simulation comes from a **counter-based stream**:
//! a fresh [`StreamRng`] derived by hashing the tuple
//! `(seed, kind, entity, period, salt)`. Nothing else influences it: not the
//! number of draws made elsewhere, not the order agents are processed, not
//! the number of threads, and (for the invariant kinds) not the scenario.
//!
//! | [`StreamKind`] | depends on | scenario-invariant |
//! |---|---|---|
//! | `Health`, `Population`, `Life`, `Macro` | run seed only | **yes** |
//! | `Decision`, `Market`, `Social` | run seed **and** scenario name | no |
//!
//! So two scenarios run with the same base seed see *the same* diseases,
//! accidents, births, deaths-before-care, initial population and exogenous
//! life events for the same person in the same month; differences in outcomes
//! come from the system, not luck. A health model must therefore derive every
//! health draw from `Health` streams **only** and must never let a draw
//! depend on a decision outcome. (Care outcomes may change *what the draw
//! means*, but the uniform number itself must come from a stream keyed only
//! by person, month and a stable salt, e.g. one salt per condition code.)
//!
//! Rules of thumb for domain crates:
//! * Use one stream per (entity, period, purpose). Pick a distinct `salt` per
//!   purpose (condition code, event type) so adding a new purpose never shifts
//!   existing draws.
//! * Never keep a long-lived shared `Rng` for per-agent behaviour.
//! * Never feed a decision-dependent quantity into the `entity`, `period` or
//!   `salt` of a `Health`/`Population`/`Life` stream.

use rand::{Rng, SeedableRng};
use rand_chacha::ChaCha8Rng;
use serde::{Deserialize, Serialize};

/// The generator type returned by every stream: ChaCha8, seeded from the hash.
pub type StreamRng = ChaCha8Rng;

/// Which part of the world a random stream belongs to. See the module docs
/// for the invariance guarantees.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum StreamKind {
    /// Disease incidence, progression, outcomes, mortality, births, accidents.
    /// Scenario-invariant.
    Health = 1,
    /// Initial population synthesis. Scenario-invariant.
    Population = 2,
    /// Exogenous life events: income shocks, job loss, marriage, moving.
    /// Scenario-invariant.
    Life = 3,
    /// Macroeconomic regimes and shock details (recessions, crises). Scenario-invariant:
    /// every scenario lives through the same macro history under a given seed.
    Macro = 7,
    /// Behavioural noise in decisions (choice errors, tie-breaks).
    /// Scenario-dependent.
    Decision = 4,
    /// Firm and provider search noise, bargaining draws. Scenario-dependent.
    Market = 5,
    /// Crowdfunding and charity draws. Scenario-dependent.
    Social = 6,
}

impl StreamKind {
    /// `true` for kinds whose streams depend only on the seed (the CRN set).
    #[inline]
    pub const fn is_scenario_invariant(self) -> bool {
        matches!(self, StreamKind::Health | StreamKind::Population | StreamKind::Life | StreamKind::Macro)
    }
}

/// splitmix64 finaliser: a fast, high-quality 64-bit bijective mixer.
#[inline]
pub const fn splitmix64(x: u64) -> u64 {
    let mut z = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// Order-sensitive combination of a running hash with one more word.
#[inline]
pub const fn hash_combine(h: u64, x: u64) -> u64 {
    splitmix64(h ^ splitmix64(x ^ 0xA076_1D64_78BD_642F))
}

/// Stable 64-bit hash of a byte string (FNV-1a followed by a final mix).
/// Stable across platforms and releases; used for scenario names and the
/// decision log.
pub fn hash_bytes(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xCBF2_9CE4_8422_2325;
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01B3);
    }
    splitmix64(h ^ bytes.len() as u64)
}

/// Stable hash of a string (see [`hash_bytes`]).
pub fn hash_str(s: &str) -> u64 {
    hash_bytes(s.as_bytes())
}

/// The counter-based stream function underlying everything.
///
/// Returns a ChaCha8 generator whose 256-bit seed is a strong hash of the
/// whole tuple. Pure function: the same arguments always yield the same
/// sequence, whatever else has happened. Cost is about the construction of one
/// ChaCha block, so make one stream per (entity, period, purpose) and draw
/// several numbers from it rather than one stream per number.
pub fn stream(seed: u64, kind: StreamKind, entity: u64, period: u32, salt: u32) -> StreamRng {
    let mut h = hash_combine(seed, 0x6865_616c_7468_7369); // domain tag
    h = hash_combine(h, kind as u64);
    h = hash_combine(h, entity);
    h = hash_combine(h, ((period as u64) << 32) | salt as u64);
    let words: [u64; 4] =
        std::array::from_fn(|i| splitmix64(h.wrapping_add((i as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15))));
    let mut bytes = [0u8; 32];
    for (i, w) in words.iter().enumerate() {
        bytes[i * 8..i * 8 + 8].copy_from_slice(&w.to_le_bytes());
    }
    StreamRng::from_seed(bytes)
}

/// Seed for run number `run_index` of a scenario with base seed `base_seed`.
/// Scenarios with the same base seed share per-run seeds, which is what makes
/// paired comparisons possible.
pub fn run_seed(base_seed: u64, run_index: u32) -> u64 {
    hash_combine(hash_combine(base_seed, 0x72_756e), run_index as u64)
}

/// The seeds of one run: one for the scenario-invariant streams and one for
/// the scenario-dependent streams. Cheap (`Copy`), so pass it around freely
/// (including into rayon closures).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunSeeds {
    /// Run seed used by `Health`, `Population`, `Life`.
    pub world: u64,
    /// Run seed mixed with the scenario name; used by `Decision`, `Market`, `Social`.
    pub scenario: u64,
}

impl RunSeeds {
    /// Derive both seeds from a run seed and the scenario name.
    pub fn new(run_seed: u64, scenario_name: &str) -> Self {
        RunSeeds { world: run_seed, scenario: hash_combine(run_seed, hash_str(scenario_name)) }
    }

    /// The seed that applies to `kind`.
    #[inline]
    pub const fn seed_for(&self, kind: StreamKind) -> u64 {
        if kind.is_scenario_invariant() { self.world } else { self.scenario }
    }

    /// A stream for `(kind, entity, period, salt)` under the right seed.
    /// See [`stream`] and the module docs.
    #[inline]
    pub fn stream(&self, kind: StreamKind, entity: u64, period: u32, salt: u32) -> StreamRng {
        stream(self.seed_for(kind), kind, entity, period, salt)
    }
}

/// Small sampling helpers so domain crates need no distribution crate. Each
/// documents how many `u64`/`f64` draws it consumes, so call sites that care
/// about stream alignment can reason about it (but with per-purpose streams
/// that rarely matters).
pub mod sample {
    use rand::Rng;

    /// Uniform in `[0, 1)`. One draw.
    #[inline]
    pub fn uniform<R: Rng + ?Sized>(rng: &mut R) -> f64 {
        rng.random::<f64>()
    }

    /// `true` with probability `p` (clamped to `[0, 1]`). One draw.
    #[inline]
    pub fn bernoulli<R: Rng + ?Sized>(rng: &mut R, p: f64) -> bool {
        uniform(rng) < p
    }

    /// Standard normal via Box-Muller. Two draws.
    pub fn standard_normal<R: Rng + ?Sized>(rng: &mut R) -> f64 {
        let u1 = 1.0 - uniform(rng); // (0, 1]
        let u2 = uniform(rng);
        (-2.0 * u1.ln()).sqrt() * (std::f64::consts::TAU * u2).cos()
    }

    /// Normal with the given mean and standard deviation. Two draws.
    pub fn normal<R: Rng + ?Sized>(rng: &mut R, mean: f64, sd: f64) -> f64 {
        mean + sd * standard_normal(rng)
    }

    /// Log-normal: `exp(N(mu, sigma))`. Two draws.
    pub fn lognormal<R: Rng + ?Sized>(rng: &mut R, mu: f64, sigma: f64) -> f64 {
        normal(rng, mu, sigma).exp()
    }

    /// Exponential with the given rate (mean `1/rate`). One draw. A
    /// non-positive rate returns `f64::INFINITY`.
    pub fn exponential<R: Rng + ?Sized>(rng: &mut R, rate: f64) -> f64 {
        if rate <= 0.0 {
            return f64::INFINITY;
        }
        -(1.0 - uniform(rng)).ln() / rate
    }

    /// Poisson count with mean `lambda` (>= 0). Knuth's method for
    /// `lambda < 30`, a rounded normal approximation above. Variable draws.
    pub fn poisson<R: Rng + ?Sized>(rng: &mut R, lambda: f64) -> u32 {
        if lambda <= 0.0 {
            return 0;
        }
        if lambda < 30.0 {
            let limit = (-lambda).exp();
            let mut k = 0u32;
            let mut p = 1.0;
            loop {
                p *= uniform(rng);
                if p <= limit {
                    return k;
                }
                k += 1;
            }
        }
        normal(rng, lambda, lambda.sqrt()).round().max(0.0) as u32
    }

    /// Index drawn with probability proportional to `weights` (non-negative).
    /// Returns `None` if the weights are empty or sum to zero. One draw.
    pub fn weighted_index<R: Rng + ?Sized>(rng: &mut R, weights: &[f64]) -> Option<usize> {
        let total: f64 = weights.iter().filter(|w| **w > 0.0).sum();
        if total <= 0.0 {
            return None;
        }
        let mut x = uniform(rng) * total;
        for (i, w) in weights.iter().enumerate() {
            if *w <= 0.0 {
                continue;
            }
            if x < *w {
                return Some(i);
            }
            x -= *w;
        }
        weights.iter().rposition(|w| *w > 0.0)
    }

    /// Convert an annual probability to the equivalent monthly probability
    /// (`1 - (1 - p)^(1/12)`), for constant hazards.
    pub fn annual_to_monthly_prob(p_annual: f64) -> f64 {
        1.0 - (1.0 - p_annual.clamp(0.0, 1.0)).powf(1.0 / 12.0)
    }
}

/// Convenience: a uniform draw from the stream for `(kind, entity, period, salt)`.
pub fn first_uniform(seed: u64, kind: StreamKind, entity: u64, period: u32, salt: u32) -> f64 {
    stream(seed, kind, entity, period, salt).random::<f64>()
}

#[cfg(test)]
mod tests {
    use super::*;
    use rayon::prelude::*;

    fn draws(seed: u64, kind: StreamKind, e: u64, p: u32, salt: u32) -> [u64; 4] {
        use rand::RngCore;
        let mut r = stream(seed, kind, e, p, salt);
        [r.next_u64(), r.next_u64(), r.next_u64(), r.next_u64()]
    }

    #[test]
    fn same_tuple_same_stream() {
        assert_eq!(draws(7, StreamKind::Health, 12, 3, 9), draws(7, StreamKind::Health, 12, 3, 9));
    }

    #[test]
    fn every_component_matters() {
        let base = draws(7, StreamKind::Health, 12, 3, 9);
        assert_ne!(base, draws(8, StreamKind::Health, 12, 3, 9));
        assert_ne!(base, draws(7, StreamKind::Life, 12, 3, 9));
        assert_ne!(base, draws(7, StreamKind::Health, 13, 3, 9));
        assert_ne!(base, draws(7, StreamKind::Health, 12, 4, 9));
        assert_ne!(base, draws(7, StreamKind::Health, 12, 3, 10));
        // Swapped entity/period must not collide.
        assert_ne!(draws(7, StreamKind::Health, 3, 12, 0), draws(7, StreamKind::Health, 12, 3, 0));
    }

    #[test]
    fn invariant_to_processing_order() {
        let ids: Vec<u64> = (0..500).collect();
        let forward: Vec<f64> = ids.iter().map(|&e| first_uniform(42, StreamKind::Health, e, 5, 1)).collect();
        // Process in reverse order, interleaving unrelated draws that would
        // shift a shared generator.
        let mut backward = vec![0.0; ids.len()];
        for &e in ids.iter().rev() {
            let _noise = first_uniform(42, StreamKind::Decision, e * 31 + 1, 5, 0);
            let _more = draws(42, StreamKind::Market, e, 5, 3);
            backward[e as usize] = first_uniform(42, StreamKind::Health, e, 5, 1);
        }
        assert_eq!(forward, backward);
    }

    #[test]
    fn invariant_to_thread_count() {
        let compute = |threads: usize| -> Vec<f64> {
            let pool = rayon::ThreadPoolBuilder::new().num_threads(threads).build().unwrap();
            pool.install(|| {
                (0..4000u64)
                    .into_par_iter()
                    .map(|e| {
                        let mut r = stream(99, StreamKind::Health, e, (e % 120) as u32, 2);
                        r.random::<f64>() + sample::standard_normal(&mut r)
                    })
                    .collect()
            })
        };
        let one = compute(1);
        assert_eq!(one, compute(2));
        assert_eq!(one, compute(7));
    }

    #[test]
    fn crn_across_scenarios() {
        let a = RunSeeds::new(run_seed(1, 0), "baseline");
        let b = RunSeeds::new(run_seed(1, 0), "single_payer");
        for kind in [StreamKind::Health, StreamKind::Population, StreamKind::Life, StreamKind::Macro] {
            assert!(kind.is_scenario_invariant());
            let (mut ra, mut rb) = (a.stream(kind, 5, 6, 7), b.stream(kind, 5, 6, 7));
            assert_eq!(ra.random::<u64>(), rb.random::<u64>(), "{kind:?} must be scenario-invariant");
        }
        for kind in [StreamKind::Decision, StreamKind::Market, StreamKind::Social] {
            assert!(!kind.is_scenario_invariant());
            let (mut ra, mut rb) = (a.stream(kind, 5, 6, 7), b.stream(kind, 5, 6, 7));
            assert_ne!(ra.random::<u64>(), rb.random::<u64>(), "{kind:?} should differ across scenarios");
        }
        // Same scenario, same run: identical decisions (reproducibility).
        let a2 = RunSeeds::new(run_seed(1, 0), "baseline");
        assert_eq!(a, a2);
        // Different run index: different world.
        assert_ne!(run_seed(1, 0), run_seed(1, 1));
    }

    #[test]
    fn uniform_is_roughly_uniform() {
        let n = 20_000u64;
        let mean: f64 = (0..n).map(|e| first_uniform(3, StreamKind::Population, e, 0, 0)).sum::<f64>() / n as f64;
        assert!((mean - 0.5).abs() < 0.01, "mean {mean}");
        let below: usize = (0..n).filter(|e| first_uniform(3, StreamKind::Population, *e, 0, 0) < 0.1).count();
        assert!((below as f64 / n as f64 - 0.1).abs() < 0.01);
    }

    #[test]
    fn sampling_helpers() {
        let mut r = stream(1, StreamKind::Life, 0, 0, 0);
        let n = 20_000;
        let mean_n: f64 = (0..n).map(|_| sample::normal(&mut r, 2.0, 3.0)).sum::<f64>() / n as f64;
        assert!((mean_n - 2.0).abs() < 0.1);
        let mean_p: f64 = (0..n).map(|_| sample::poisson(&mut r, 4.0) as f64).sum::<f64>() / n as f64;
        assert!((mean_p - 4.0).abs() < 0.1);
        let mean_e: f64 = (0..n).map(|_| sample::exponential(&mut r, 0.5)).sum::<f64>() / n as f64;
        assert!((mean_e - 2.0).abs() < 0.1);
        assert_eq!(sample::weighted_index(&mut r, &[]), None);
        assert_eq!(sample::weighted_index(&mut r, &[0.0, 0.0]), None);
        for _ in 0..100 {
            assert_eq!(sample::weighted_index(&mut r, &[0.0, 5.0, 0.0]), Some(1));
        }
        let m = sample::annual_to_monthly_prob(0.12);
        assert!((1.0 - (1.0 - m).powi(12) - 0.12).abs() < 1e-12);
    }

    #[test]
    fn hashes_are_stable() {
        assert_eq!(hash_str("baseline"), hash_str("baseline"));
        assert_ne!(hash_str("baseline"), hash_str("baselinf"));
        // Pin one value so accidental changes to the mixer are caught
        // (changing it would invalidate every stored seed and decision log).
        assert_eq!(splitmix64(0), 0xE220_A839_7B1D_CDAF);
    }
}
