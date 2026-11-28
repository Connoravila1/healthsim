//! Infant deaths and births of the measured year over several runs of one sample.
//! Usage: infant_dbg [people] [params dir] [runs]
use hs_core::scenario::Scenario;
use hs_sim::*;

fn main() {
    let n: u32 = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(30000);
    let dir = std::env::args().nth(2).map(std::path::PathBuf::from).unwrap_or_else(default_params_dir);
    let runs: u32 = std::env::args().nth(3).and_then(|s| s.parse().ok()).unwrap_or(4);
    let sc = Scenario { population_size: n, years: 1, warmup_years: 1, runs: 1, start_year: Some(2019), ..Scenario::default() };
    let params = load_params(dir).unwrap();
    for run in 0..runs {
        let mut w = World::new(&sc, &params, run, &SimOptions::default()).unwrap();
        w.run_to_end();
        let st = w.health.stats().clone();
        let r = w.finish();
        let y = r.years.last().unwrap();
        let x = |k: &str| y.extras.get(k).copied().unwrap_or(0.0);
        println!(
            "run {run}: births in window {:.0}, infant deaths {:.0} ({:.2} per 1000), all deaths {:.0}; neonatal-cause deaths so far {}, births so far {}",
            x("deaths.births_window"), x("deaths.count_under1"), x("deaths.infant_per_1000_births"), x("deaths.count_under1") + (0..10).map(|i| x(&format!("deaths.count_{}", ["1_4","5_14","15_24","25_34","35_44","45_54","55_64","65_74","75_84","85plus"][i]))).sum::<f64>(),
            st.deaths_by_cause[hs_health::Cause::Neonatal.idx()], st.births
        );
    }
}
