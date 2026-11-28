use hs_core::scenario::Scenario;
use hs_sim::*;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let n: u32 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(3000);
    let years: u32 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(2);
    let warm: u32 = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(1);
    let sc = Scenario { population_size: n, years, warmup_years: warm, runs: 1, start_year: Some(2019), ..Scenario::default() };
    let params = load_params(default_params_dir()).unwrap();
    let opts = SimOptions { timings: true, ..Default::default() };
    let t = std::time::Instant::now();
    let mut w = World::new(&sc, &params, 0, &opts).unwrap();
    w.run_to_end();
    println!("wall {:?}", t.elapsed());
    for (k, v) in &w.times.0 {
        println!("  {k:28} {:?}", v);
    }
    for (i, f) in w.flows.iter().enumerate() {
        println!("flows y{i}: billed {:.3e} written_off {:.3e} split {:.3e} residual {} delivered {} forgone {:?} gaps {}", f.billed.dollars(), f.written_off.dollars(), f.split.total().dollars(), f.residual(), f.delivered, f.forgone, f.collection_gaps);
    }
    let r = w.finish();
    for y in &r.years {
        println!(
            "y{} pop {} spend/cap ${:.0} unins {:.3} under {:.3} episodes {} forgone {:?} deaths {} bankr {} providers {} firms {} products {} oop {:.2e} priv {:.2e} pub {:.2e} unc {:.2e} char {:.2e} admin_share {:.3} premiums {:.2e}",
            y.year, y.population, y.spending_per_capita.dollars(), y.uninsured_rate, y.underinsured_rate, y.care_episodes, y.forgone_by_urgency, y.deaths_total,
            y.medical_bankruptcies, y.provider_count, y.firm_count, y.product_count, y.spending_by_payer.out_of_pocket.dollars(), y.spending_by_payer.private_insurance.dollars(),
            y.spending_by_payer.public.dollars(), y.spending_by_payer.uncompensated.dollars(), y.spending_by_payer.charity.dollars(), y.admin_share, y.premiums_collected.dollars()
        );
        println!("    price idx {:?}", y.price_index.iter().map(|x| (x * 100.0).round() / 100.0).collect::<Vec<_>>());
    }
}
