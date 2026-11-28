//! Prints median adult liquid assets by year under the life course alone (a calibration aid).
//! `cargo run -p hs-population --example assets_series -- [people] [years]`

use hs_core::ctx::Ctx;
use hs_core::ids::PersonId;
use hs_core::macroecon::{Regime, StochasticParams, SteadyMacro};
use hs_core::params::ParamSet;
use hs_core::rng::RunSeeds;
use hs_core::scenario::Scenario;
use hs_population::{LifeCourse, synthesize};
use std::sync::Arc;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let n: u32 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(50_000);
    let years: u32 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(5);
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../params/population");
    let params = ParamSet::load_dir(dir).unwrap();
    let sc = Scenario { population_size: n, ..Default::default() };
    let state = StochasticParams::default().regime_means[Regime::Expansion.index()];
    let s = synthesize(&sc, &params, &RunSeeds::new(1, "x"));
    let mut life = LifeCourse::new(&params, &s);
    let mut ctx = Ctx::with_macro(&sc, Arc::new(params.clone()), 0, Arc::new(SteadyMacro(state)));
    let (mut people, mut employers) = (s.people, s.employers);
    let report = |people: &hs_core::people::People, ctx: &Ctx, label: &str| {
        let mut a: Vec<f64> = (0..people.len()).filter(|&i| people.alive[i] && people.age_years(PersonId(i as u32), ctx.month) >= 18).map(|i| people.assets[i].dollars()).collect();
        a.sort_by(|x, y| x.partial_cmp(y).unwrap());
        let mean = a.iter().sum::<f64>() / a.len() as f64;
        let under = a.iter().filter(|x| **x < 1000.0).count() as f64 / a.len() as f64;
        let debt: f64 = (0..people.len()).map(|i| people.debt_unsecured[i].dollars()).sum::<f64>() / a.len() as f64;
        println!("{label}: median {:.0} p25 {:.0} p75 {:.0} mean {:.0} under1k {:.3} mean unsecured debt {:.0}", a[a.len() / 2], a[a.len() / 4], a[a.len() * 3 / 4], mean, under, debt);
    };
    report(&people, &ctx, "start");
    for m in 0..years * 12 {
        life.step_month(&mut ctx, &mut people, &mut employers, &|_: PersonId| 1.0);
        ctx.advance();
        if m % 12 == 11 {
            report(&people, &ctx, &format!("year {}", m / 12 + 1));
        }
    }
}
