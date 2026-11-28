//! Shared harness: a synthetic population and a month loop with a care policy.
#![allow(dead_code, clippy::field_reassign_with_default)]
use hs_core::care::{CareNeed, CareResult, ForgoneReason, HealthModel};
use hs_core::ctx::Ctx;
use hs_core::ids::RegionId;
use hs_core::params::ParamSet;
use hs_core::people::{NewPerson, People, Sex};
use hs_core::scenario::Scenario;
use hs_health::HealthSystem;
use std::sync::Arc;

pub fn params() -> Arc<ParamSet> {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../params/health");
    Arc::new(ParamSet::load_dir(dir).expect("params load"))
}

/// Five-year band shares of the US population (rounded).
const BANDS: [f64; 20] = [6.0, 6.1, 6.4, 6.5, 6.6, 7.0, 7.2, 6.9, 6.5, 6.2, 6.0, 6.4, 6.5, 6.2, 5.6, 4.6, 3.2, 2.1, 1.2, 0.6];

fn lcg(s: &mut u64) -> f64 {
    *s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
    ((*s >> 11) as f64) / ((1u64 << 53) as f64)
}

pub fn population(n: usize, seed: u64) -> People {
    let mut s = seed ^ 0x9e3779b97f4a7c15;
    let total: f64 = BANDS.iter().sum();
    let mut p = People::with_capacity(n);
    let mut hh = None;
    let mut left = 0;
    for _ in 0..n {
        let mut u = lcg(&mut s) * total;
        let mut band = 0;
        for (i, w) in BANDS.iter().enumerate() {
            if u < *w {
                band = i;
                break;
            }
            u -= *w;
        }
        let age_m = band as i32 * 60 + (lcg(&mut s) * 60.0) as i32;
        let sex = if lcg(&mut s) < 0.508 { Sex::Female } else { Sex::Male };
        let mut np = NewPerson::new(-age_m, sex, RegionId(0));
        if left > 0 {
            np.household = hh;
            left -= 1;
        } else {
            left = (lcg(&mut s) * 4.0) as i32;
        }
        let id = p.add_person(np);
        hh = Some(p.household[id.idx()]);
    }
    p
}

#[derive(Clone, Copy, Debug)]
pub enum Care {
    All,
    None,
    /// Everything except preventive needs.
    NoPreventive,
}

pub fn answer(c: Care, n: &CareNeed) -> CareResult {
    let give = match c {
        Care::All => true,
        Care::None => false,
        Care::NoPreventive => n.urgency != hs_core::care::Urgency::Preventive,
    };
    let mut r = CareResult::forgone(n, ForgoneReason::Unaffordable);
    if give {
        r.received = true;
        r.forgone_reason = None;
        r.quality = 0.8;
    }
    r
}

pub struct Run {
    pub ctx: Ctx,
    pub people: People,
    pub hs: HealthSystem,
    pub needs_total: usize,
}

pub fn ctx_for(seed: u64, name: &str, ps: Arc<ParamSet>) -> Ctx {
    ctx_with(seed, name, ps, |_| {})
}

pub fn ctx_with(seed: u64, name: &str, ps: Arc<ParamSet>, edit: impl FnOnce(&mut Scenario)) -> Ctx {
    let mut s = Scenario::default();
    s.name = name.into();
    s.seed = seed;
    s.life_history_sample = 50;
    s.population_size = 1000;
    edit(&mut s);
    Ctx::new(&s, ps, 0)
}

pub fn run(n: usize, months: u32, care: Care, seed: u64, trace: bool) -> Run {
    run_with(n, months, care, seed, "baseline_us", trace, |_| {})
}

pub fn run_with(n: usize, months: u32, care: Care, seed: u64, name: &str, trace: bool, each: impl FnMut(&mut Run)) -> Run {
    run_full(n, months, care, seed, name, trace, |_| {}, each)
}

#[allow(clippy::too_many_arguments)]
pub fn run_full(n: usize, months: u32, care: Care, seed: u64, name: &str, trace: bool, edit: impl FnOnce(&mut Scenario), mut each: impl FnMut(&mut Run)) -> Run {
    let ps = params();
    let mut r = Run { ctx: ctx_with(seed, name, ps.clone(), edit), people: population(n, seed), hs: HealthSystem::new(&ps).expect("model builds"), needs_total: 0 };
    r.hs.set_trace(trace);
    r.hs.on_start(&mut r.ctx, &mut r.people);
    for _ in 0..months {
        let needs = r.hs.step_month(&mut r.ctx, &mut r.people);
        r.needs_total += needs.len();
        let results: Vec<CareResult> = needs.iter().map(|n| answer(care, n)).collect();
        r.hs.apply_results(&mut r.ctx, &mut r.people, &needs, &results);
        each(&mut r);
        r.ctx.advance();
    }
    r
}
