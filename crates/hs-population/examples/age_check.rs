//! Compares the synthesized age and sex distribution with Census Vintage 2019 (`data/population/us_2019_age_sex.csv`).
//! `cargo run -p hs-population --example age_check -- [people] [seed]`

use hs_core::ids::PersonId;
use hs_core::params::ParamSet;
use hs_core::people::Sex;
use hs_core::rng::RunSeeds;
use hs_core::scenario::Scenario;
use hs_core::units::Month;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let n: u32 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(100_000);
    let seed: u64 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(1);
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let params = ParamSet::load_dir(root.join("params/population")).unwrap();
    let csv = std::fs::read_to_string(root.join("data/population/us_2019_age_sex.csv")).unwrap();
    let mut target = vec![[0.0f64; 2]; 101];
    for line in csv.lines().skip(1) {
        let f: Vec<&str> = line.split(',').collect();
        let (a, s, p): (usize, &str, f64) = (f[0].parse().unwrap(), f[1], f[2].parse().unwrap());
        target[a.min(100)][(s == "F") as usize] += p;
    }
    let tot: f64 = target.iter().flatten().sum();
    let sc = Scenario { population_size: n, ..Default::default() };
    let s = hs_population::synthesize(&sc, &params, &RunSeeds::new(seed, "x"));
    let mut model = vec![[0.0f64; 2]; 101];
    for i in 0..s.people.len() {
        let a = s.people.age_years(PersonId(i as u32), Month::ZERO).min(100) as usize;
        model[a][(s.people.sex[i] == Sex::Female) as usize] += 1.0;
    }
    let m: f64 = s.people.len() as f64;
    println!("band     model%  census%   diff(pts)");
    let mut worst: f64 = 0.0;
    for b in 0..20 {
        let (lo, hi) = (b * 5, if b == 19 { 101 } else { b * 5 + 5 });
        let mm: f64 = model[lo..hi].iter().flatten().sum::<f64>() / m * 100.0;
        let tt: f64 = target[lo..hi].iter().flatten().sum::<f64>() / tot * 100.0;
        worst = worst.max((mm - tt).abs());
        println!("{:3}-{:<3}  {mm:6.2}  {tt:6.2}  {:+.2}", lo, if b == 19 { 100 } else { hi - 1 }, mm - tt);
    }
    for cut in [65usize, 75, 85] {
        let mm: f64 = model[cut..].iter().flatten().sum::<f64>() / m * 100.0;
        let tt: f64 = target[cut..].iter().flatten().sum::<f64>() / tot * 100.0;
        println!("{cut}+     {mm:6.2}  {tt:6.2}  {:+.2}", mm - tt);
    }
    let males: f64 = model.iter().map(|x| x[0]).sum::<f64>() / m * 100.0;
    let tmales: f64 = target.iter().map(|x| x[0]).sum::<f64>() / tot * 100.0;
    println!("male share {males:.2} vs {tmales:.2}; worst 5-year band error {worst:.2} pts");
    let mut single = 0.0f64;
    for a in 0..101 {
        let d = ((model[a][0] + model[a][1]) / m - (target[a][0] + target[a][1]) / tot).abs() * 100.0;
        single = single.max(d);
    }
    println!("worst single-year error {single:.2} pts");
    for (name, sx) in [("male", 0), ("female", 1)] {
        let mut w: f64 = 0.0;
        for b in 0..20 {
            let (lo, hi) = (b * 5, if b == 19 { 101 } else { b * 5 + 5 });
            let mm: f64 = model[lo..hi].iter().map(|x| x[sx]).sum::<f64>() / m * 100.0;
            let tt: f64 = target[lo..hi].iter().map(|x| x[sx]).sum::<f64>() / tot * 100.0;
            w = w.max((mm - tt).abs());
        }
        println!("worst {name} 5-year band error {w:.2} pts");
    }
}
