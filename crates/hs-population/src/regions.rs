//! Synthetic regions: about twenty local markets spanning urban, suburban and rural areas.
//!
//! Regions are generated from `StreamKind::Population` streams keyed by region id, so the same
//! seed gives the same regions in every scenario. The country-wide means of the income index,
//! cost index and uninsured tilt are normalised to 1 (population-weighted), and the age skew to 0.

use crate::config::{PopParams, RegionParams};
use crate::util::trunc_normal;
use hs_core::ids::RegionId;
use hs_core::rng::{RunSeeds, StreamKind, hash_combine, sample};
use serde::{Deserialize, Serialize};

/// Period code of region streams (households use 0).
pub(crate) const PERIOD_REGION: u32 = 1;

/// Urban, suburban or rural.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RegionClass {
    /// Dense city core.
    Urban,
    /// Suburban ring and small metros.
    Suburban,
    /// Rural counties.
    Rural,
}

/// What other crates need to know about a region.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RegionProfile {
    /// Identifier (index into the region list).
    pub id: RegionId,
    /// Display name.
    pub name: String,
    /// Urban, suburban or rural.
    pub class: RegionClass,
    /// `true` for rural regions.
    pub rural: bool,
    /// Share of the national population (sums to 1).
    pub population_share: f64,
    /// People per square mile.
    pub density_per_sq_mile: f64,
    /// Income level relative to the country (1 = average, population-weighted).
    pub income_index: f64,
    /// Cost-of-living index (1 = average, population-weighted).
    pub cost_index: f64,
    /// Hospital-market concentration tilt (1 = typical; rural markets are higher). The delivery
    /// crate scales its market-concentration measure by this.
    pub concentration_index: f64,
    /// Tilt of the uninsured rate (1 = national average, population-weighted).
    pub uninsured_tilt: f64,
    /// Years added to the typical age of household heads (population-weighted mean 0).
    pub age_skew_years: f64,
    /// Marginal state income tax rate (0 in regions without a wage income tax).
    pub state_tax_rate: f64,
}

fn class_of(i: usize) -> RegionClass {
    match i {
        0 => RegionClass::Urban,
        1 => RegionClass::Suburban,
        _ => RegionClass::Rural,
    }
}

/// Build `n` regions (at least 1).
pub fn build_regions(n: usize, cfg: &PopParams, seeds: &RunSeeds) -> Vec<RegionProfile> {
    let n = n.max(1);
    let rp: &RegionParams = &cfg.region;
    // Class counts by largest remainder; every class present when there are 3+ regions.
    let shares: Vec<f64> = rp.classes.iter().map(|c| c.share).collect();
    let total: f64 = shares.iter().sum();
    let mut counts: Vec<usize> = shares.iter().map(|s| (s / total * n as f64).round() as usize).collect();
    if n >= 3 {
        for (count, share) in counts.iter_mut().zip(&shares) {
            if *share > 0.0 { *count = (*count).max(1); }
        }
    }
    while counts.iter().sum::<usize>() > n {
        let i = (0..3).max_by_key(|&i| counts[i]).unwrap();
        counts[i] -= 1;
    }
    while counts.iter().sum::<usize>() < n {
        let i = (0..3).max_by(|&a, &b| (shares[a] / (counts[a] + 1) as f64).total_cmp(&(shares[b] / (counts[b] + 1) as f64))).unwrap();
        counts[i] += 1;
    }
    // Deterministic shuffle of the class assignment by a hash of the region index.
    let mut classes: Vec<usize> = (0..3).flat_map(|c| std::iter::repeat_n(c, counts[c])).collect();
    let mut keyed: Vec<(u64, usize)> =
        (0..n).map(|i| (hash_combine(seeds.world, 0x7265_6769_6f6e_0000 | i as u64), i)).collect();
    keyed.sort();
    let order: Vec<usize> = keyed.iter().map(|k| k.1).collect();
    let mut class_of_region = vec![0usize; n];
    for (slot, r) in order.iter().enumerate() {
        class_of_region[*r] = classes[slot];
    }
    classes.clear();

    let mut regions: Vec<RegionProfile> = Vec::with_capacity(n);
    let mut weight = vec![0.0f64; n];
    for i in 0..n {
        let c = class_of_region[i];
        let cp = &rp.classes[c];
        let mut rng = seeds.stream(StreamKind::Population, i as u64, PERIOD_REGION, 1);
        let z = |r: &mut _| sample::standard_normal(r);
        weight[i] = (rp.share_sigma * z(&mut rng)).exp();
        let density = cp.density_median * (cp.density_sigma * z(&mut rng)).exp();
        let income = (cp.income_mean + cp.income_sd * z(&mut rng)).clamp(0.6, 1.6);
        let concentration = cp.concentration * (rp.concentration_sd * z(&mut rng)).exp();
        let unins_noise = rp.uninsured_noise_sd * z(&mut rng);
        let age_noise = rp.age_skew_sd * z(&mut rng);
        let zero_tax = sample::uniform(&mut rng) < rp.state_tax_zero_share;
        let tax = if zero_tax { 0.0 } else { trunc_normal(&mut rng, rp.state_tax_mean, rp.state_tax_sd, 0.01, 0.13) };
        let rural = c == 2;
        regions.push(RegionProfile {
            id: RegionId(i as u8),
            name: format!("Region {:02} ({})", i + 1, ["urban", "suburban", "rural"][c]),
            class: class_of(c),
            rural,
            population_share: 0.0,
            density_per_sq_mile: density,
            income_index: income,
            cost_index: 0.0,
            concentration_index: concentration,
            uninsured_tilt: (rp.uninsured_income_elasticity * (income - 1.0) + if rural { rp.uninsured_rural_bump } else { 0.0 } + unins_noise).exp(),
            age_skew_years: age_noise + if rural { rp.age_skew_rural_extra } else { 0.0 },
            state_tax_rate: tax,
        });
    }
    // Population shares: class share spread over the class's regions by weight.
    let class_weight: Vec<f64> =
        (0..3).map(|c| (0..n).filter(|&i| class_of_region[i] == c).map(|i| weight[i]).sum()).collect();
    let present_share: f64 = (0..3).filter(|&c| class_weight[c] > 0.0).map(|c| shares[c]).sum();
    for i in 0..n {
        let c = class_of_region[i];
        regions[i].population_share = shares[c] / present_share * weight[i] / class_weight[c];
    }
    // Cost of living from income and density, then normalise the weighted means.
    for r in &mut regions {
        r.cost_index = (1.0 + rp.cost_income_elasticity * (r.income_index - 1.0) + rp.cost_density_slope * (r.density_per_sq_mile / 1000.0).ln()).max(0.7);
    }
    let wmean = |f: &dyn Fn(&RegionProfile) -> f64, rs: &[RegionProfile]| rs.iter().map(|r| r.population_share * f(r)).sum::<f64>();
    let (mi, mc, mu, ma) = (
        wmean(&|r| r.income_index, &regions),
        wmean(&|r| r.cost_index, &regions),
        wmean(&|r| r.uninsured_tilt, &regions),
        wmean(&|r| r.age_skew_years, &regions),
    );
    for r in &mut regions {
        r.income_index /= mi;
        r.cost_index /= mc;
        r.uninsured_tilt /= mu;
        r.age_skew_years -= ma;
    }
    regions
}

#[cfg(test)]
mod tests {
    use super::*;
    use hs_core::params::ParamSet;

    pub(crate) fn cfg() -> PopParams {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../params/population");
        PopParams::from_params(&ParamSet::load_dir(dir).unwrap())
    }

    #[test]
    fn twenty_regions_span_the_classes_and_normalise() {
        let seeds = RunSeeds::new(5, "a");
        let rs = build_regions(20, &cfg(), &seeds);
        assert_eq!(rs.len(), 20);
        assert!((rs.iter().map(|r| r.population_share).sum::<f64>() - 1.0).abs() < 1e-9);
        for c in [RegionClass::Urban, RegionClass::Suburban, RegionClass::Rural] {
            assert!(rs.iter().any(|r| r.class == c), "{c:?} present");
        }
        let rural_share: f64 = rs.iter().filter(|r| r.rural).map(|r| r.population_share).sum();
        assert!((rural_share - 0.19).abs() < 1e-9);
        let w = |f: fn(&RegionProfile) -> f64| rs.iter().map(|r| r.population_share * f(r)).sum::<f64>();
        assert!((w(|r| r.income_index) - 1.0).abs() < 1e-9);
        assert!((w(|r| r.cost_index) - 1.0).abs() < 1e-9);
        assert!((w(|r| r.uninsured_tilt) - 1.0).abs() < 1e-9);
        assert!(w(|r| r.age_skew_years).abs() < 1e-9);
        let (rural_conc, urban_conc): (Vec<f64>, Vec<f64>) = (
            rs.iter().filter(|r| r.rural).map(|r| r.concentration_index).collect(),
            rs.iter().filter(|r| r.class == RegionClass::Urban).map(|r| r.concentration_index).collect(),
        );
        let avg = |v: &[f64]| v.iter().sum::<f64>() / v.len() as f64;
        assert!(avg(&rural_conc) > avg(&urban_conc));
        assert!(rs.iter().any(|r| r.state_tax_rate == 0.0) || rs.iter().all(|r| r.state_tax_rate > 0.0));
    }

    #[test]
    fn regions_do_not_depend_on_the_scenario_name_and_are_deterministic() {
        let a = build_regions(20, &cfg(), &RunSeeds::new(7, "baseline"));
        let b = build_regions(20, &cfg(), &RunSeeds::new(7, "single_payer"));
        let c = build_regions(20, &cfg(), &RunSeeds::new(8, "baseline"));
        assert_eq!(a, b);
        assert_ne!(a, c);
        assert_eq!(build_regions(1, &cfg(), &RunSeeds::new(7, "x")).len(), 1);
        assert_eq!(build_regions(3, &cfg(), &RunSeeds::new(7, "x")).len(), 3);
    }
}
