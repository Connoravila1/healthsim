//! Coverage of people in the work-limiting disability state at the end of a run.
//! Usage: dis_diag [people] [params dir]
use hs_core::people::PersonFlags;
use hs_core::scenario::Scenario;
use hs_coverage::product::{Owner, Segment};
use hs_market_api::PublicProgram;
use hs_sim::*;

fn main() {
    let n: u32 = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(20000);
    let dir = std::env::args().nth(2).map(std::path::PathBuf::from).unwrap_or_else(default_params_dir);
    let sc = Scenario { population_size: n, years: 2, warmup_years: 1, runs: 1, start_year: Some(2019), ..Scenario::default() };
    let params = load_params(dir).unwrap();
    let mut w = World::new(&sc, &params, 0, &SimOptions::default()).unwrap();
    w.run_to_end();
    let now = hs_core::units::Month(w.ctx.month.0 - 1);
    let prods = w.market.coverage.products();
    // rows: age band (0-17, 18-64, 65+) x category
    let names = ["medicare+medicaid", "medicare only", "medicaid only", "medicare+private", "private only", "other public only", "uninsured"];
    let mut t = [[0u32; 7]; 3];
    let mut ssi = [[0u32; 7]; 3];
    let mut tot = [0u32; 3];
    for p in w.people.alive_ids() {
        if !w.people.flags[p.idx()].contains(PersonFlags::WORK_LIMITED) {
            continue;
        }
        let age = w.people.age_years(p, now);
        let b = if age < 18 { 0 } else if age < 65 { 1 } else { 2 };
        let (mut mcr, mut mcd, mut prv, mut oth) = (false, false, false, false);
        for h in w.people.coverage[p.idx()].iter().filter(|h| h.covers(now)) {
            let pr = &prods[h.product.idx()];
            match pr.owner {
                Owner::Program(PublicProgram::Medicare) => mcr = true,
                Owner::Program(PublicProgram::Medicaid) => mcd = true,
                Owner::Program(_) => oth = true,
                _ => {
                    if pr.segment != Segment::Public {
                        prv = true
                    }
                }
            }
        }
        let c = match (mcr, mcd, prv, oth) {
            (true, true, _, _) => 0,
            (true, false, false, _) => 1,
            (false, true, _, _) => 2,
            (true, false, true, _) => 3,
            (false, false, true, _) => 4,
            (false, false, false, true) => 5,
            _ => 6,
        };
        t[b][c] += 1;
        tot[b] += 1;
        if w.market.coverage.receives_ssi(p) {
            ssi[b][c] += 1;
        }
    }
    for (b, nm) in ["0-17", "18-64", "65+"].iter().enumerate() {
        println!("age {nm}: {} flagged", tot[b]);
        for (c, name) in names.iter().enumerate() {
            println!("  {name:20} {:5} (SSI {})", t[b][c], ssi[b][c]);
        }
    }
}
