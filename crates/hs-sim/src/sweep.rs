//! Policy sweep for the web page's custom mode: a fixed sample of lever combinations from the search space
//! ([`crate::search::standard_space`]), each run on the same warmed worlds and reduced to the outcomes and the
//! payment channels the page shows.
//!
//! The sample is deterministic (the structured candidates, then seeded random vectors), so it can be split into
//! shards that run on separate machines and are merged afterwards: shard `i` of `n` takes every `n`-th vector
//! starting at `i`. Like the search, every combination forks from the same warm-up world for a run index, so the
//! differences between combinations are paired.
//!
//! # Simplifications
//! - Each outcome is the mean over the measured years, not the final year: sweeps are short and a mean is less noisy.
//! - The policy switches at the start of measurement with no transition period.

use crate::search::{Dim, Vector, policy_of, random_vectors, structured, threads_for};
use crate::world::World;
use hs_core::error::Result;
use hs_core::metrics::{RunResult, YearMetrics};
use hs_core::par::*;
use hs_core::policy::PolicyTimeline;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// One dimension as the page needs it: its name and the labels of its levels.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SweepDim {
    /// Dimension name (`coverage`, `rating`, ...).
    pub name: String,
    /// Level labels; level 0 is the current US setting.
    pub levels: Vec<String>,
}

/// One combination and its outcomes in each run.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SweepPoint {
    /// Level index per dimension.
    pub levels: Vector,
    /// Per run: outcome name to value (see [`outcomes`]).
    pub runs: Vec<BTreeMap<String, f64>>,
}

/// One shard's output.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SweepShard {
    /// When the shard was run.
    pub created: String,
    /// People per run.
    pub people: u32,
    /// Measured years per combination.
    pub years: u32,
    /// Runs (warm worlds) per combination.
    pub runs: u32,
    /// This shard's index and the number of shards.
    pub shard: (u32, u32),
    /// Size of the whole sample.
    pub sample: usize,
    /// The space.
    pub dims: Vec<SweepDim>,
    /// This shard's combinations.
    pub points: Vec<SweepPoint>,
}

/// The space as labels.
pub fn dims_of(space: &[Dim]) -> Vec<SweepDim> {
    space.iter().map(|d| SweepDim { name: d.name.to_string(), levels: d.levels.iter().map(|l| l.label.to_string()).collect() }).collect()
}

/// The deterministic sample: the structured candidates (reference, every single switch, pairs of the first
/// dimensions), then random vectors up to `count` in all.
pub fn sample(space: &[Dim], count: usize, seed: u64) -> Vec<Vector> {
    let mut v = structured(space);
    let extra = random_vectors(space, count.saturating_sub(v.len()), seed, &v);
    v.extend(extra);
    v
}

/// The vectors of shard `i` of `n`: every `n`-th starting at `i`.
pub fn shard_of(vectors: &[Vector], i: u32, n: u32) -> Vec<Vector> {
    vectors.iter().skip(i as usize).step_by(n.max(1) as usize).cloned().collect()
}

/// Mean over the measured years of the outcomes and payment channels, per person and year in dollars unless the
/// name says otherwise.
pub fn outcomes(r: &RunResult) -> BTreeMap<String, f64> {
    let n = r.years.len().max(1) as f64;
    let mean = |f: &dyn Fn(&YearMetrics) -> f64| r.years.iter().map(f).sum::<f64>() / n;
    let pc = |f: &dyn Fn(&YearMetrics) -> f64| mean(&|y: &YearMetrics| f(y) / (y.population.max(1) as f64));
    let mut m = BTreeMap::new();
    let mut put = |k: &str, v: f64| {
        m.insert(k.to_string(), if v.is_finite() { v } else { 0.0 });
    };
    put("spend_pc", mean(&|y| y.spending_per_capita.dollars()));
    put("uninsured", mean(&|y| y.uninsured_rate));
    put("deaths_100k", pc(&|y| y.deaths_total as f64) * 1e5);
    put("deaths_forgone_100k", pc(&|y| y.deaths_attributable_to_forgone_care) * 1e5);
    put("forgone_pp", pc(&|y| y.forgone_by_urgency.iter().sum::<u64>() as f64));
    put("bankrupt_100k", pc(&|y| y.medical_bankruptcies as f64) * 1e5);
    put("admin_share", mean(&|y| y.admin_share));
    put("wait_primary", mean(&|y| y.mean_wait_days_by_service.first().copied().unwrap_or(0.0)));
    put("oop_pc", pc(&|y| y.spending_by_payer.out_of_pocket.dollars()));
    put("private_pc", pc(&|y| y.spending_by_payer.private_insurance.dollars()));
    put("public_pc", pc(&|y| y.spending_by_payer.public.dollars()));
    put("charity_pc", pc(&|y| y.spending_by_payer.charity.dollars()));
    put("uncompensated_pc", pc(&|y| y.spending_by_payer.uncompensated.dollars()));
    put("insurer_admin_pc", pc(&|y| y.admin_costs.insurer_admin.dollars()));
    put("provider_billing_pc", pc(&|y| y.admin_costs.provider_billing.dollars()));
    put("premiums_pc", pc(&|y| y.premiums_collected.dollars()));
    put("worker_premiums_pc", pc(&|y| y.worker_premium_contributions.dollars()));
    put("employer_cost_pc", pc(&|y| y.employer_health_cost_total.dollars()));
    put("government_pc", pc(&|y| y.government_spending.dollars()));
    put("taxes_pc", pc(&|y| y.health_taxes.dollars()));
    m
}

/// Run `vectors` on the warm worlds for `years` measured years each.
pub fn run_points(space: &[Dim], vectors: &[Vector], warm: &[World], years: u32, population: u32, progress: &(dyn Fn(usize) + Sync)) -> Result<Vec<SweepPoint>> {
    let done = std::sync::atomic::AtomicUsize::new(0);
    let tasks: Vec<(usize, usize)> = (0..vectors.len()).flat_map(|c| (0..warm.len()).map(move |r| (c, r))).collect();
    let results: Vec<(usize, usize, BTreeMap<String, f64>)> = hs_core::par::install(threads_for(population), || {
        tasks
            .par_iter()
            .map(|&(c, r)| {
                let mut w = warm[r].fork();
                w.set_policy_timeline(PolicyTimeline::constant(policy_of(space, &vectors[c])));
                w.run_months(years * 12);
                let out = outcomes(&w.finish());
                progress(done.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1);
                (c, r, out)
            })
            .collect()
    })?;
    let mut points: Vec<SweepPoint> = vectors.iter().map(|v| SweepPoint { levels: v.clone(), runs: vec![BTreeMap::new(); warm.len()] }).collect();
    for (c, r, out) in results {
        points[c].runs[r] = out;
    }
    Ok(points)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search::standard_space;

    #[test]
    fn shards_partition_the_sample() {
        let space = standard_space();
        let all = sample(&space, 200, 7);
        assert_eq!(all.len(), 200);
        assert_eq!(all[0], vec![0u8; space.len()], "the reference comes first");
        let mut joined: Vec<Vector> = (0..3).flat_map(|i| shard_of(&all, i, 3)).collect();
        let mut want = all.clone();
        joined.sort();
        want.sort();
        assert_eq!(joined, want);
        assert_eq!(sample(&space, 200, 7), all, "deterministic");
    }
}
