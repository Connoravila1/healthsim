//! Age structure and Medicare holding of a scenario's population at month 0 and at the start of each of the
//! first years: share aged 65 and over; at month 0 also the share holding Medicare and the share holding it before 65
//! (later months are not read from the holdings here), and the employment-population ratios at 16+ and 25-54.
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
        let (mut a16, mut e16, mut a25, mut e25, mut u16) = (0u64, 0u64, 0u64, 0u64, 0u64);
        let mut by = [[0u64; 3]; 5];
        let prods = w.market.coverage.products();
        for p in w.people.alive_ids() {
            let age = w.people.age_years(p, now);
            let m = w.people.coverage[p.idx()].iter().filter(|h| h.covers(now)).any(|h| prods.get(h.product.idx()).is_some_and(|pr| matches!(pr.owner, Owner::Program(PublicProgram::Medicare))));
            n += 1;
            let emp = matches!(w.people.employment[p.idx()], hs_core::people::EmploymentStatus::Employed { .. }) as u64;
            if age >= 16 {
                a16 += 1;
                e16 += emp;
                u16 += matches!(w.people.employment[p.idx()], hs_core::people::EmploymentStatus::Unemployed) as u64;
            }
            let b = match age { 0..=15 => 9, 16..=19 => 0, 20..=24 => 1, 25..=54 => 2, 55..=64 => 3, _ => 4 };
            if b < 5 {
                by[b][0] += 1;
                by[b][1] += emp;
                by[b][2] += w.people.flags[p.idx()].contains(hs_core::people::PersonFlags::WORK_LIMITED) as u64;
            }
            if (25..55).contains(&age) {
                a25 += 1;
                e25 += emp;
            }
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
        println!("           employed: 16+ {:.1}%, 25-54 {:.1}%; unemployment rate {:.1}%; firm agents (active, free, target, sampled) {:?}", e16 as f64 / a16 as f64 * 100.0, e25 as f64 / a25 as f64 * 100.0, u16 as f64 / (u16 + e16) as f64 * 100.0, w.market.life.capacity());
        println!("           employment by age 16-19 / 20-24 / 25-54 / 55-64 / 65+: {}", by.iter().map(|c| format!("{:.1}% (limited {:.1}%)", c[1] as f64 / c[0].max(1) as f64 * 100.0, c[2] as f64 / c[0].max(1) as f64 * 100.0)).collect::<Vec<_>>().join(" / "));
        if false {
        }
        if y < years {
            let mut f = [0u64; 9];
            for _ in 0..12 {
                w.step_month();
                let s = w.market.life.last_month();
                for (k, v) in [s.hires, s.layoffs, s.quits, s.labor_entries, s.labor_exits, s.health_exits, s.health_returns, s.retirements, s.new_adults].iter().enumerate() {
                    f[k] += *v as u64;
                }
            }
            println!("           year flows: hires {} layoffs {} quits {} lf_entries {} lf_exits {} health_exits {} health_returns {} retirements {} new_adults {}", f[0], f[1], f[2], f[3], f[4], f[5], f[6], f[7], f[8]);
        }
    }
}
