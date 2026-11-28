//! Deaths by age band in a health-only run where all care is received, against the life table, with the explicit
//! causes of each band. `cargo run --release -p hs-health --example mort_age -- [scenario.toml] [people] [measured years]`
use hs_core::care::{CareResult, ForgoneReason, HealthModel};
use hs_core::ctx::Ctx;
use hs_core::scenario::Scenario;
use hs_health::{Cause, HealthSystem};
use hs_sim::*;
use std::sync::Arc;

const BANDS: [u32; 12] = [0, 1, 5, 15, 25, 35, 45, 55, 65, 75, 85, 200];

fn band(age: u32) -> usize {
    BANDS.iter().rposition(|&x| x <= age).unwrap().min(10)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let path = args.get(1).cloned().unwrap_or_else(|| "scenarios/history/us_2019_2023.toml".into());
    let n: u32 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(100000);
    let years: u32 = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(2);
    let mut sc = Scenario::load(&path).unwrap();
    sc.population_size = n;
    sc.param_overrides.retain(|k, _| !k.starts_with("coverage.fpl."));
    let params = load_params(std::env::var("HS_PARAMS").map(std::path::PathBuf::from).unwrap_or_else(|_| default_params_dir())).unwrap();
    let w = World::new(&sc, &params, 0, &SimOptions::default()).unwrap();
    let mut people = w.people.clone();
    let eff = Arc::new(sc.effective_params(&params).unwrap());
    let mut sc2 = sc.clone();
    sc2.macro_spec = Default::default();
    let mut ctx = Ctx::new(&sc2, eff.clone(), 0);
    let mut hs = HealthSystem::new(&eff).unwrap();
    hs.on_start(&mut ctx, &mut people);
    let (mut py, mut exp, mut obs) = ([0.0f64; 11], [0.0f64; 11], [0.0f64; 11]);
    // By sex and the bands of the modelled share: person-years and life-table deaths (as probabilities).
    let (mut spy, mut sexp) = ([[0.0f64; 8]; 2], [[0.0f64; 8]; 2]);
    let mut share_before = hs.stats().deaths_share_band;
    let warm = sc.warmup_years * 12;
    let mut before = vec![[0u64; 6]; Cause::ALL.len()];
    for m in 0..warm + years * 12 {
        let measure = m >= warm;
        let mut alive: Vec<(usize, usize)> = Vec::new();
        if measure {
            for i in 0..people.len() {
                if !people.alive[i] {
                    continue;
                }
                let id = hs_core::ids::PersonId::from_idx(i);
                let b = band(people.age_years(id, ctx.month));
                py[b] += 1.0 / 12.0;
                let am = people.age_months(id, ctx.month).0;
                let female = people.sex[i] == hs_core::people::Sex::Female;
                if am > 0 {
                    let h = hs.params().mort.life_table_monthly(am, female) as f64;
                    exp[b] += h;
                    let sb = hs_health::mortality::SHARE_BANDS.iter().rposition(|&x| x <= am / 12).unwrap();
                    spy[!female as usize][sb] += 1.0 / 12.0;
                    sexp[!female as usize][sb] += 1.0 - (-h).exp();
                }
                alive.push((i, b));
            }
        }
        if m == warm {
            share_before = hs.stats().deaths_share_band;
            // The explicit causes of this run only.
            for c in Cause::ALL {
                before[c.idx()] = hs.stats().deaths_by_cause_band[c.idx()];
            }
        }
        let needs = hs.step_month(&mut ctx, &mut people);
        let res: Vec<_> = needs
            .iter()
            .map(|nd| {
                let mut r = CareResult::forgone(nd, ForgoneReason::Unaffordable);
                r.received = true;
                r.forgone_reason = None;
                r.quality = 0.75;
                r
            })
            .collect();
        hs.apply_results(&mut ctx, &mut people, &needs, &res);
        for (i, b) in alive {
            if !people.alive[i] {
                obs[b] += 1.0;
            }
        }
        ctx.advance();
    }
    println!("band      py   observed per100k   life-table per100k  ratio");
    let names = ["0", "1-4", "5-14", "15-24", "25-34", "35-44", "45-54", "55-64", "65-74", "75-84", "85+"];
    let (mut to, mut te, mut tp) = (0.0, 0.0, 0.0);
    for b in 0..11 {
        println!("{:>6} {:>8.0} {:>12.1} {:>16.1} {:>8.2}", names[b], py[b], obs[b] / py[b].max(1.0) * 1e5, exp[b] / py[b].max(1.0) * 1e5, obs[b] / exp[b].max(1e-9));
        to += obs[b];
        te += exp[b];
        tp += py[b];
    }
    // Explicit causes over the coarse bands of the health crate (0, 1-14, 15-44, 45-64, 65-84, 85+).
    let p6 = [py[0], py[1] + py[2], py[3] + py[4] + py[5], py[6] + py[7], py[8] + py[9], py[10]];
    println!("\nexplicit and background causes per 100k, bands 0 / 1-14 / 15-44 / 45-64 / 65-84 / 85+");
    for c in Cause::ALL {
        let v: Vec<f64> = (0..6).map(|b| (hs.stats().deaths_by_cause_band[c.idx()][b] - before[c.idx()][b]) as f64 / p6[b].max(1.0) * 1e5).collect();
        if v.iter().any(|x| *x > 0.0) {
            println!("{:>20}: {}", c.label(), v.iter().map(|x| format!("{x:>8.1}")).collect::<Vec<_>>().join(" "));
        }
    }
    println!("\nmodelled share by sex and band (explicit deaths over life-table deaths): band, py, life-table deaths, explicit deaths, background deaths, current share, implied share");
    let st = hs.stats();
    for sx in 0..2 {
        for b in 0..8 {
            let ex = (st.deaths_share_band[1][sx][b] - share_before[1][sx][b]) as f64;
            let bg = (st.deaths_share_band[0][sx][b] - share_before[0][sx][b]) as f64;
            let cur = hs.params().mort.share[sx][b];
            println!("{} {:>2} {:>9.0} {:>8.1} {:>7.0} {:>7.0}  {:.3}  {:.3}", ["F", "M"][sx], hs_health::mortality::SHARE_BANDS[b], spy[sx][b], sexp[sx][b], ex, bg, cur, ex / sexp[sx][b].max(1e-9));
        }
    }
    println!("crude observed {:.0} life-table {:.0} per 100k (ratio {:.2})", to / tp * 1e5, te / tp * 1e5, to / te);
}
