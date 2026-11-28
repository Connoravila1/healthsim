//! Prints the simulated unemployment rate month by month under a constant macro regime (a calibration aid).
//! `cargo run -p hs-population --example life_series -- [expansion|recession|crisis|recovery] [people] [months]`

use hs_core::ctx::Ctx;
use hs_core::ids::PersonId;
use hs_core::macroecon::{Regime, StochasticParams, SteadyMacro};
use hs_core::params::ParamSet;
use hs_core::people::EmploymentStatus;
use hs_core::rng::RunSeeds;
use hs_core::scenario::Scenario;
use hs_population::{LifeCourse, synthesize};
use std::sync::Arc;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let regime = Regime::parse(args.get(1).map(String::as_str).unwrap_or("expansion")).unwrap_or(Regime::Expansion);
    let n: u32 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(100_000);
    let months: u32 = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(60);
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../params/population");
    let params = ParamSet::load_dir(dir).unwrap();
    let sc = Scenario { population_size: n, ..Default::default() };
    let state = StochasticParams::default().regime_means[regime.index()];
    let s = synthesize(&sc, &params, &RunSeeds::new(1, "x"));
    let mut life = LifeCourse::new(&params, &s);
    let mut ctx = Ctx::with_macro(&sc, Arc::new(params.clone()), 0, Arc::new(SteadyMacro(state)));
    let (mut people, mut employers) = (s.people, s.employers);
    println!("macro unemployment {:.3}", state.unemployment_rate);
    for m in 0..months {
        life.step_month(&mut ctx, &mut people, &mut employers, &|_: PersonId| 1.0);
        ctx.advance();
        if m < 6 || m % 3 == 2 {
            let (mut e, mut u, mut nilf, mut ret) = (0, 0, 0, 0);
            for i in 0..people.len() {
                match people.employment[i] {
                    EmploymentStatus::Employed { .. } => e += 1,
                    EmploymentStatus::Unemployed => u += 1,
                    EmploymentStatus::NotInLaborForce => nilf += 1,
                    EmploymentStatus::Retired => ret += 1,
                    _ => {}
                }
            }
            let st = life.last_month();
            println!("month {:3}: u {:.3}  emp {e} unemp {u} nilf {nilf} retired {ret} | layoffs {} hires {} j2j {} quits {} entries {} exits {} firms +{} -{}", m + 1, u as f64 / (e + u) as f64, st.layoffs, st.hires, st.job_to_job, st.quits, st.labor_entries, st.labor_exits, st.firm_births, st.firm_deaths);
        }
    }
}
