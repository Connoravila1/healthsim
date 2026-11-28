//! Employer offer rate by size band at each January through the warm-up and first measured year.
//! `cargo run --release -p hs-coverage --example offer_trace -- [scenario.toml] [people]`
use hs_core::scenario::Scenario;
use hs_sim::*;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let path = args.get(1).cloned().unwrap_or_else(|| "scenarios/history/us_2019_2023.toml".into());
    let n: u32 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(20000);
    let mut sc = Scenario::load(&path).unwrap();
    sc.population_size = n;
    let dir = std::env::var("HS_PARAMS").map(std::path::PathBuf::from).unwrap_or_else(|_| default_params_dir());
    let params = load_params(dir).unwrap();
    let mut w = World::new(&sc, &params, 0, &SimOptions::default()).unwrap();
    let steps = sc.warmup_years * 12 + 12;
    println!("month: micro small mid large jumbo (share of employers offering)");
    let snap = |w: &World| -> Vec<(u32, usize, bool)> { w.market.coverage.employers().map(|e| (e.workforce.headcount, e.size_band.index(), e.offers_coverage())).collect() };
    let mut prev = snap(&w);
    for m in 0..=steps {
        let cur = snap(&w);
        // transitions of mid-band (index 2) employers since last month: lost offer same band | moved into mid not offering | reborn/new not offering
        let (mut lost, mut moved, mut fresh) = (0, 0, 0);
        for (k, c) in cur.iter().enumerate() {
            if c.0 == 0 || c.1 != 2 || c.2 { continue; }
            match prev.get(k) {
                Some(p) if p.0 > 0 && p.1 == 2 && p.2 => lost += 1,
                Some(p) if p.0 > 0 && p.1 != 2 => moved += 1,
                _ => fresh += 1,
            }
        }
        if lost + moved + fresh > 0 { println!("  m{m}: mid not offering now: lost {lost} | moved in from other band {moved} | new/reborn {fresh}"); }
        prev = cur;
        if m % 3 == 0 {
            let r = w.market.coverage.offer_rate_by_size();
            println!("{m:>3}: {:.3} {:.3} {:.3} {:.3} {:.3}", r[0], r[1], r[2], r[3], r[4]);
        }
        if m < steps {
            w.step_month();
        }
    }
}
