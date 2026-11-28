//! Runs one run of a scenario and prints the year-end extras whose key starts with a prefix, for each measured year
//! (counts are also shown per person of the population).
//! Usage: extras_dump <scenario.toml> [people] [prefix] [last measured years to show]
use hs_core::scenario::Scenario;
use hs_sim::*;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let mut sc = Scenario::load(&a[1]).unwrap();
    sc.population_size = a.get(2).and_then(|s| s.parse().ok()).unwrap_or(20000);
    sc.runs = 1;
    let prefix = a.get(3).cloned().unwrap_or_default();
    let show: usize = a.get(4).and_then(|s| s.parse().ok()).unwrap_or(1);
    let dir = std::env::var("HS_PARAMS").map(std::path::PathBuf::from).unwrap_or_else(|_| default_params_dir());
    let params = load_params(dir).unwrap();
    let mut w = World::new(&sc, &params, 0, &SimOptions::default()).unwrap();
    w.run_to_end();
    let r = w.finish();
    let n = r.years.len();
    for y in &r.years[n.saturating_sub(show)..] {
        let pop = y.population as f64;
        println!("year {} population {}", y.year, y.population);
        for (k, v) in y.extras.iter().filter(|(k, _)| k.starts_with(&prefix)) {
            if k.ends_with(".n") {
                println!("  {k:40} {v:12.1}  ({:.4} of population)", v / pop);
            } else {
                println!("  {k:40} {v:12.4}");
            }
        }
    }
}
