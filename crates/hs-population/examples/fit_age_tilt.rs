//! Fits the age-sex acceptance tilt (`params/population/demographics_age_fit.toml`) so that the synthesized
//! single-year age-by-sex distribution matches Census Vintage 2019 (`data/population/us_2019_age_sex.csv`).
//! Households are drawn raw (see `raw_household_cells`) and kept with probability min(1, base * prod exp(tilt));
//! iterative proportional fitting on the tilt. Prints the TOML to stdout.
//! `cargo run -p hs-population --example fit_age_tilt -- [households] [regions] [age_sex.csv] [--overrides]`
//! With `--overrides` it prints `"population.age_tilt.*" = value` lines for a scenario's `[param_overrides]` instead of
//! parameter blocks (used for scenarios that start in another year, e.g. the 2010 table for the ACA backtest).

use hs_core::params::ParamSet;
use hs_core::rng::RunSeeds;
use hs_population::config::PopParams;
use hs_population::regions::build_regions;
use hs_population::synth::raw_household_cells;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let nh: u64 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(3_000_000);
    let nreg: usize = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(20);
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let params = ParamSet::load_dir(root.join("params/population")).unwrap();
    let mut cfg = PopParams::from_params(&params);
    cfg.age_tilt = vec![0.0; 202];
    let csv_path = args.get(3).filter(|a| !a.starts_with("--")).cloned().unwrap_or_else(|| "data/population/us_2019_age_sex.csv".into());
    let as_overrides = args.iter().any(|a| a == "--overrides");
    let csv = std::fs::read_to_string(root.join(&csv_path)).unwrap();
    let mut target = vec![0.0f64; 202];
    for line in csv.lines().skip(1) {
        let f: Vec<&str> = line.split(',').collect();
        let a: usize = f[0].parse::<usize>().unwrap().min(100);
        target[2 * a + (f[1] == "F") as usize] += f[2].parse::<f64>().unwrap();
    }
    let tot: f64 = target.iter().sum();
    target.iter_mut().for_each(|x| *x /= tot);
    let seeds = RunSeeds::new(20_190_701, "fit");
    let regions = build_regions(nreg, &cfg, &seeds);
    let hh = raw_household_cells(&cfg, &regions, &seeds, nh);
    let base = cfg.age_tilt_base;
    let mut theta = vec![0.0f64; 202];
    for it in 0..500 {
        let mut model = vec![0.0f64; 202];
        let (mut kept, mut persons) = (0.0, 0.0);
        for h in &hh {
            let p = (base + h.iter().map(|&c| theta[c]).sum::<f64>()).exp().min(1.0);
            kept += p;
            persons += p * h.len() as f64;
            for &c in h {
                model[c] += p;
            }
        }
        let mut worst: f64 = 0.0;
        let mut wc = 0;
        for c in 0..202 {
            let m = model[c] / persons;
            if model[c] > 200.0 && target[c] > 0.0 {
                let e = ((m - target[c]) / target[c]).abs();
                if e > worst {
                    worst = e;
                    wc = c;
                }
                theta[c] += 0.4 * (target[c] / m).ln();
            }
        }
        if it % 25 == 24 || worst < 2e-3 {
            eprintln!("iteration {}: worst relative cell error {worst:.4} (age {} sex {}), acceptance {:.3}, persons per household {:.3}", it + 1, wc / 2, wc % 2, kept / hh.len() as f64, persons / kept);
        }
        if worst < 2e-3 {
            break;
        }
    }
    if as_overrides {
        println!("# Age-sex tilt fitted to {csv_path} by `cargo run -p hs-population --example fit_age_tilt -- {nh} {nreg} {csv_path} --overrides`; do not edit by hand.");
        for (c, th) in theta.iter().enumerate() {
            let (a, s) = (c / 2, if c % 2 == 0 { 'm' } else { 'f' });
            println!("\"population.age_tilt.{s}.{a:03}\" = {th:.5}");
        }
        return;
    }
    println!("# Fitted by `cargo run -p hs-population --example fit_age_tilt -- {nh} {nreg}`; do not edit by hand.\n");
    for (c, th) in theta.iter().enumerate() {
        let (a, s) = (c / 2, if c % 2 == 0 { 'm' } else { 'f' });
        println!("[[param]]\nkey = \"population.age_tilt.{s}.{a:03}\"\nvalue = {:.5}\nlow = -8\nhigh = 8\nunit = \"log acceptance factor of a household member of this age and sex\"\nsource = \"Fitted to US Census Bureau Vintage 2019 population by single year of age and sex (data/population/us_2019_age_sex.csv)\"\nevidence = \"assumption\"\nnote = \"Calibration of the household-first synthesis: households are kept with probability min(1, exp(base + sum of member tilts)).\"\n", th);
    }
}
