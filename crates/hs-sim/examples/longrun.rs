//! Long-run path of one scenario: per year population, spending per capita, uninsured share, births, deaths,
//! price index and a few market extras. `longrun [scenario.toml] [people] [years] [run]`.
use hs_core::scenario::Scenario;
use hs_sim::*;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let path = args.get(1).map_or("scenarios/baseline_us.toml", String::as_str);
    let n: u32 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(20_000);
    let years: u32 = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(20);
    let run: u32 = args.get(4).and_then(|s| s.parse().ok()).unwrap_or(0);
    let mut sc = Scenario::load(path).unwrap();
    sc.population_size = n;
    sc.years = years;
    sc.runs = 1;
    let params = load_params(default_params_dir()).unwrap();
    let (r, _) = run_one(&sc, &params, run, &SimOptions::default()).unwrap();
    for y in &r.years {
        let pi: f64 = y.price_index.iter().sum::<f64>() / y.price_index.len() as f64;
        println!(
            "y{:2} pop {:6} spend/cap {:8.0} unins {:.3} births {:5.0} deaths {:5} priceidx {:.2} providers {} firms {}",
            y.year, y.population, y.spending_per_capita.dollars(), y.uninsured_rate, y.extras.get("health.births").copied().unwrap_or(0.0), y.deaths_total, pi, y.provider_count, y.firm_count
        );
    }
    if args.iter().any(|a| a == "--extras") {
        for y in &r.years {
            println!("year {} price_index {:?}", y.year, y.price_index.iter().map(|x| (x * 100.0).round() / 100.0).collect::<Vec<_>>());
            for (k, v) in &y.extras {
                if k.starts_with("cause") || (k.starts_with("deaths") && !args.iter().any(|a| a == "--deaths")) { continue; }
                println!("   {k} = {v:.4}");
            }
        }
    }
}
