//! Not-sought share by service line among the insured and uninsured: seek_dbg N [key=value ...]
use hs_core::scenario::Scenario;
use hs_sim::*;
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let n: u32 = a.get(1).and_then(|s| s.parse().ok()).unwrap_or(10000);
    let mut sc = Scenario { population_size: n, years: 2, warmup_years: 1, runs: 1, start_year: Some(2019), ..Scenario::default() };
    for kv in a.iter().skip(2) {
        let (k, v) = kv.split_once('=').unwrap();
        sc.param_overrides.insert(k.into(), v.parse().unwrap());
    }
    let dir = std::env::var("HS_PARAMS").map(std::path::PathBuf::from).unwrap_or_else(|_| default_params_dir());
    let params = load_params(dir).unwrap();
    let mut w = World::new(&sc, &params, 0, &SimOptions::default()).unwrap();
    w.diag = Some(Default::default());
    w.run_to_end();
    let d = w.diag.clone().unwrap();
    let mut tot = [(0u64, 0u64); 2];
    for (s, row) in d.rows.iter().enumerate() {
        let svc = hs_core::care::ServiceLine::ALL[s];
        let f = |i: usize| (row[i].needs, row[i].forgone[0]);
        if row[1].needs + row[0].needs > 300 {
            println!("{:32} insured {:6} notsought {:5.1}%   uninsured {:6} notsought {:5.1}%", svc.label(), f(1).0, 100.0 * f(1).1 as f64 / f(1).0.max(1) as f64, f(0).0, 100.0 * f(0).1 as f64 / f(0).0.max(1) as f64);
        }
        for i in 0..2 { tot[i].0 += row[i].needs; tot[i].1 += row[i].forgone[0]; }
    }
    println!("ALL insured {} notsought {:.1}%  uninsured {} notsought {:.1}%", tot[1].0, 100.0 * tot[1].1 as f64 / tot[1].0.max(1) as f64, tot[0].0, 100.0 * tot[0].1 as f64 / tot[0].0.max(1) as f64);
    let r = w.finish();
    let y = r.years.last().unwrap();
    println!("spending/cap ${:.0} unins {:.3}", y.spending_per_capita.dollars(), y.uninsured_rate);
}
