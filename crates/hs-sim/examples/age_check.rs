//! Age structure and Medicare holding of a scenario's population at month 0 and at the start of each of the
//! first years: share aged 65 and over; at month 0 also the share holding Medicare and the share holding it before 65
//! (later months are not read from the holdings here).
//! Usage: age_check <scenario.toml> [people] [years]
use hs_coverage::product::Owner;
use hs_market_api::PublicProgram;
use hs_core::scenario::Scenario;
use hs_core::units::Month;
use hs_sim::*;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let mut sc = Scenario::from_toml_str(&std::fs::read_to_string(&a[1]).unwrap()).unwrap();
    sc.population_size = a.get(2).and_then(|s| s.parse().ok()).unwrap_or(20000);
    sc.runs = 1;
    let years: u32 = a.get(3).and_then(|s| s.parse().ok()).unwrap_or(4);
    let params = load_params(default_params_dir()).unwrap();
    let mut w = World::new(&sc, &params, 0, &SimOptions::default()).unwrap();
    for y in 0..=years {
        let now = Month(y * 12);
        let (mut n, mut old, mut mcr, mut mcr_u65) = (0u64, 0u64, 0u64, 0u64);
        let prods = w.market.coverage.products();
        for p in w.people.alive_ids() {
            let age = w.people.age_years(p, now);
            let m = w.people.coverage[p.idx()].iter().filter(|h| h.covers(now)).any(|h| prods.get(h.product.idx()).is_some_and(|pr| matches!(pr.owner, Owner::Program(PublicProgram::Medicare))));
            n += 1;
            old += (age >= 65) as u64;
            mcr += m as u64;
            mcr_u65 += (m && age < 65) as u64;
        }
        let f = |x: u64| x as f64 / n as f64 * 100.0;
        if y == 0 {
            println!("month {:3}: people {n}, 65+ {:.1}%, Medicare {:.1}%, Medicare under 65 {:.1}%", now.0, f(old), f(mcr), f(mcr_u65));
        } else {
            println!("month {:3}: people {n}, 65+ {:.1}%", now.0, f(old));
        }
        if y < years {
            for _ in 0..12 {
                w.step_month();
            }
        }
    }
}
