//! Prints the marginals of a synthesized population next to their targets (a calibration aid).
//! `cargo run --release -p hs-population --example marginals -- [people] [seed]`

use hs_core::employer::SizeBand;
use hs_core::params::ParamSet;
use hs_core::people::EmploymentStatus;
use hs_core::rng::RunSeeds;
use hs_core::scenario::Scenario;
use hs_core::units::Month;
use hs_population::config::PopParams;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let n: usize = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(200_000);
    let seed: u64 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(1);
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../params/population");
    let params = ParamSet::load_dir(dir).unwrap();
    let cfg = PopParams::from_params(&params);
    let sc = Scenario { population_size: n as u32, ..Default::default() };
    let t0 = std::time::Instant::now();
    let s = hs_population::synthesize(&sc, &params, &RunSeeds::new(seed, "x"));
    println!("synthesized {} people, {} households, {} employers in {:?}", s.people.len(), s.people.households.len(), s.employers.len(), t0.elapsed());
    let p = &s.people;
    let total = p.len() as f64;
    // age
    println!("age band: model vs target");
    for b in 0..18 {
        let c = (0..p.len()).filter(|&i| (p.age_years(hs_core::ids::PersonId(i as u32), Month::ZERO) / 5).min(17) as usize == b).count();
        println!("  {:2}: {:5.2} {:5.2}", b * 5, 100.0 * c as f64 / total, 100.0 * cfg.age_share[b]);
    }
    // household size
    let mut sizes = [0usize; 8];
    for m in &p.households.members {
        sizes[m.len().min(7)] += 1;
    }
    let nh = p.households.len() as f64;
    println!("household size share: {:?} mean {:.2}", sizes.iter().map(|c| (1000.0 * *c as f64 / nh).round() / 10.0).collect::<Vec<_>>(), total / nh);
    // employment
    let (mut emp, mut unemp, mut pop16) = (0usize, 0usize, 0usize);
    for i in 0..p.len() {
        let a = p.age_years(hs_core::ids::PersonId(i as u32), Month::ZERO);
        if a >= 16 {
            pop16 += 1;
        }
        match p.employment[i] {
            EmploymentStatus::Employed { .. } => emp += 1,
            EmploymentStatus::Unemployed => unemp += 1,
            _ => {}
        }
    }
    println!("emp/pop16 {:.3}  unemployment {:.3}  lfpr {:.3}", emp as f64 / pop16 as f64, unemp as f64 / (emp + unemp) as f64, (emp + unemp) as f64 / pop16 as f64);
    // firms
    let mut firms = [0usize; 5];
    let mut jobs = [0usize; 5];
    for (e, sole) in s.employers.iter().zip(&s.sole_proprietor) {
        if *sole || e.workforce.headcount == 0 {
            continue;
        }
        firms[e.size_band.index()] += 1;
        jobs[e.size_band.index()] += e.workforce.headcount as usize;
    }
    let (tf, tj) = (firms.iter().sum::<usize>() as f64, jobs.iter().sum::<usize>() as f64);
    for b in SizeBand::ALL {
        println!("  {:8} firms {:5.1}%  employment {:5.1}%  mean size {:.1}", b.label(), 100.0 * firms[b.index()] as f64 / tf, 100.0 * jobs[b.index()] as f64 / tj, jobs[b.index()] as f64 / firms[b.index()].max(1) as f64);
    }
    // wealth
    let mut liquid: Vec<f64> = (0..nh as usize).map(|h| p.household_assets(hs_core::ids::HouseholdId(h as u32)).dollars()).collect();
    liquid.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let q = |x: f64| liquid[((liquid.len() as f64 - 1.0) * x) as usize];
    println!("hh liquid assets p10 {:.0} p25 {:.0} median {:.0} p75 {:.0} p90 {:.0} p99 {:.0}; share < 1000: {:.3}", q(0.1), q(0.25), q(0.5), q(0.75), q(0.9), q(0.99), liquid.iter().filter(|x| **x < 1000.0).count() as f64 / liquid.len() as f64);
    let mut inc: Vec<f64> = (0..nh as usize).map(|h| p.household_income(hs_core::ids::HouseholdId(h as u32)).dollars()).collect();
    inc.sort_by(|a, b| a.partial_cmp(b).unwrap());
    println!("hh income median {:.0} p90 {:.0} p99 {:.0}", inc[inc.len() / 2], inc[inc.len() * 9 / 10], inc[inc.len() * 99 / 100]);
    let union = (0..p.len()).filter(|&i| p.union_member[i]).count() as f64 / emp as f64;
    println!("union share of employed {union:.3}");
    let selfemp = (0..p.len()).filter(|&i| hs_population::occupation::is_self_employed(p.occupation_class[i]) && p.employment[i].is_employed()).count() as f64 / emp as f64;
    println!("self-employed share {selfemp:.3}");
    let med = (0..p.len()).filter(|&i| p.debt_medical[i].cents() > 0).count() as f64 / total;
    println!("medical debt holders {:.3} of people", med);
}
