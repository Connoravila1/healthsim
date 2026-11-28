use hs_core::scenario::Scenario;
use hs_sim::*;
use std::collections::BTreeMap;
fn main() {
    let n: u32 = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(10000);
    let sc = Scenario { population_size: n, years: 2, warmup_years: 1, runs: 1, start_year: Some(2019), ..Scenario::default() };
    let params = load_params(default_params_dir()).unwrap();
    let mut w = World::new(&sc, &params, 0, &SimOptions::default()).unwrap();
    w.run_to_end();
    let now = hs_core::units::Month(w.ctx.month.0 - 1);
    let mut tally: BTreeMap<String, u32> = BTreeMap::new();
    let prods = w.market.coverage.products();
    for p in w.people.alive_ids() {
        for h in w.people.coverage[p.idx()].iter().filter(|h| h.covers(now)) {
            let pr = &prods[h.product.idx()];
            let age = w.people.age_years(p, now);
            *tally.entry(format!("{:?} {:?} exch={} {}", pr.segment, pr.kind, pr.on_exchange, if age >= 65 { "65+" } else { "<65" })).or_default() += 1;
        }
    }
    for (k, v) in &tally { println!("{v:6} {k}"); }
    let r = w.finish();
    for y in &r.years {
        for (k, v) in y.extras.iter().filter(|(k, _)| k.starts_with("cause_band.under1") || k.starts_with("cause_band.1_14") || k.starts_with("cause_attrib") || k.starts_with("deaths.attrib")) { println!("y{} {k} {v:.2}", y.year); }
        for k in ["health.births", "deaths.births_window", "deaths.count_under1", "deaths.pop_under1", "deaths.infant_per_1000_births", "cov.marketplace", "cov.direct"] {
            println!("y{} {k} {:?}", y.year, y.extras.get(k));
        }
    }
}
