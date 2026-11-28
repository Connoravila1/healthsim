//! Deaths in the integrated world versus a health-only all-care run on the same starting population.
//! `cargo run -p hs-health --example integrated -- [scenario.toml] [people]`
use hs_core::care::{CareResult, ForgoneReason, HealthModel};
use hs_core::ctx::Ctx;
use hs_core::scenario::Scenario;
use hs_health::{Cause, HealthStats, HealthSystem};
use hs_sim::*;
use std::sync::Arc;

fn report(name: &str, s: &HealthStats, base: &HealthStats, pop: f64) {
    let d = |a: u64, b: u64| (a - b) as f64;
    let deaths = d(s.deaths, base.deaths);
    println!("{name}: births {} neonatal-cause deaths {} per 1000 births {:.1}", s.births - base.births, s.deaths_by_cause[Cause::Neonatal.idx()] - base.deaths_by_cause[Cause::Neonatal.idx()], (s.deaths_by_cause[Cause::Neonatal.idx()] - base.deaths_by_cause[Cause::Neonatal.idx()]) as f64 / (s.births - base.births).max(1) as f64 * 1e3);
    println!("{name}: deaths {:.0} = {:.0} per 100k; attributable {:.1} (forgone {:.1} delayed {:.1} quality {:.1})", deaths, deaths / pop * 1e5, s.attributable - base.attributable, s.attrib_forgone - base.attrib_forgone, s.attrib_delayed - base.attrib_delayed, s.attrib_quality - base.attrib_quality);
    let ks: Vec<String> = ["CKD", "dialysis", "transplanted", "no kidney state"].iter().enumerate().map(|(k, n)| format!("{n} {} (attributable {:.1})", s.kidney_deaths_by_state[k].0 - base.kidney_deaths_by_state[k].0, s.kidney_deaths_by_state[k].1 - base.kidney_deaths_by_state[k].1)).collect();
    println!("   kidney deaths by state: {}", ks.join(", "));
    for c in Cause::ALL {
        let i = c.idx();
        let n = d(s.deaths_by_cause[i], base.deaths_by_cause[i]);
        if n > 0.0 {
            let sp = |k: usize| s.attrib_split_by_cause[i][k] - base.attrib_split_by_cause[i][k];
            println!("   {:>20}: {:>6.0} deaths {:>7.1}/100k  attributable {:>6.1} (forgone {:.1} delayed {:.1} quality {:.1})", c.label(), n, n / pop * 1e5, s.attributable_by_cause[i] - base.attributable_by_cause[i], sp(0), sp(1), sp(2));
        }
    }
}

/// Deaths per 100k by age band (`[0,1,15,45,65,85]`) over the measured year, with the main causes.
fn bands(name: &str, s: &HealthStats, base: &HealthStats, bpop: &[f64; 6]) {
    println!("{name}: deaths per 100k by band (0 1-14 15-44 45-64 65-84 85+), then by cause");
    let tot: Vec<String> = (0..6).map(|b| format!("{:.0}", Cause::ALL.iter().map(|c| (s.deaths_by_cause_band[c.idx()][b] - base.deaths_by_cause_band[c.idx()][b]) as f64).sum::<f64>() / bpop[b].max(1.0) * 1e5)).collect();
    println!("   all causes: {}", tot.join(" "));
    for c in Cause::ALL {
        let v: Vec<f64> = (0..6).map(|b| (s.deaths_by_cause_band[c.idx()][b] - base.deaths_by_cause_band[c.idx()][b]) as f64 / bpop[b].max(1.0) * 1e5).collect();
        if v.iter().any(|x| *x > 0.0) {
            println!("   {:>20}: {}", c.label(), v.iter().map(|x| format!("{x:>7.1}")).collect::<Vec<_>>().join(" "));
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let path = args.get(1).cloned().unwrap_or_else(|| "scenarios/history/us_2019_2023.toml".into());
    let n: u32 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(20000);
    let mut sc = Scenario::load(&path).unwrap();
    sc.population_size = n;
    // Another crate's params are in flux; drop overrides that no longer fit their ranges.
    sc.param_overrides.retain(|k, _| !k.starts_with("coverage.fpl."));
    let params = load_params(default_params_dir()).unwrap();
    let mut bpop = [0.0f64; 6];
    let mut w = World::new(&sc, &params, 0, &SimOptions::default()).unwrap();
    {
        let mut b = [0u32; 5];
        for i in 0..w.people.len() {
            if w.people.alive[i] {
                let a = w.people.age_years(hs_core::ids::PersonId::from_idx(i), w.ctx.month);
                b[if a < 18 { 0 } else if a < 45 { 1 } else if a < 65 { 2 } else if a < 85 { 3 } else { 4 }] += 1;
            }
        }
        println!("age shares <18/18-44/45-64/65-84/85+: {:?}", b);
        for i in 0..w.people.len() {
            if w.people.alive[i] {
                let a = w.people.age_years(hs_core::ids::PersonId::from_idx(i), w.ctx.month);
                bpop[[0u32, 1, 15, 45, 65, 85].iter().rposition(|&x| x <= a).unwrap()] += 1.0;
            }
        }
    }
    let warm = sc.warmup_years * 12;
    // All-care health-only copy from the same starting people.
    let mut people = w.people.clone();
    let eff = Arc::new(sc.effective_params(&params).unwrap());
    let mut sc2 = sc.clone();
    sc2.macro_spec = Default::default();
    let mut ctx = Ctx::new(&sc2, eff.clone(), 0);
    let mut hs = HealthSystem::new(&eff).unwrap();
    hs.on_start(&mut ctx, &mut people);
    let mut base_all = HealthStats::default();
    let mut pop_all = 0.0;
    let mut last = 0u64;
    let (mut py_b, mut exp_b, mut obs_b) = ([0.0f64; 6], [0.0f64; 6], [0.0f64; 6]);
    let mut alive_before: Vec<(usize, usize)> = Vec::new();
    for m in 0..warm + 12 {
        if m % 12 == 0 && m > 0 {
            let d = hs.stats().deaths;
            println!("all-care year {}: {:.0}/100k", m / 12, (d - last) as f64 / people.alive_count() as f64 * 1e5);
            last = d;
        }
        if m == warm {
            base_all = hs.stats().clone();
            pop_all = people.alive_count() as f64;
        }
        if m >= warm {
            for i in 0..people.len() {
                let id = hs_core::ids::PersonId::from_idx(i);
                if !people.alive[i] {
                    continue;
                }
                let bnd = [0u32, 1, 15, 45, 65, 85].iter().rposition(|&x| x <= people.age_years(id, ctx.month)).unwrap();
                py_b[bnd] += 1.0 / 12.0;
                if people.age_months(id, ctx.month).0 > 0 {
                    exp_b[bnd] += hs.params().mort.life_table_monthly(people.age_months(id, ctx.month).0, people.sex[i] == hs_core::people::Sex::Female) as f64;
                }
                alive_before.push((i, bnd));
            }
        }
        let needs = hs.step_month(&mut ctx, &mut people);
        let res: Vec<_> = needs
            .iter()
            .map(|n| {
                let mut r = CareResult::forgone(n, ForgoneReason::Unaffordable);
                r.received = true;
                r.forgone_reason = None;
                r.quality = 0.75;
                r
            })
            .collect();
        hs.apply_results(&mut ctx, &mut people, &needs, &res);
        for (i, bnd) in alive_before.drain(..) {
            if !people.alive[i] {
                obs_b[bnd] += 1.0;
            }
        }
        ctx.advance();
    }
    for b in 0..6 {
        println!("band {:>2}: py {:>8.0} life-table {:>7.1} observed {:>5.0} ratio {:.2}", [0, 1, 15, 45, 65, 85][b], py_b[b], exp_b[b], obs_b[b], obs_b[b] / exp_b[b].max(1e-9));
    }
    println!("life-table crude {:.0} observed crude {:.0} per 100k", exp_b.iter().sum::<f64>() / py_b.iter().sum::<f64>() * 1e5, obs_b.iter().sum::<f64>() / py_b.iter().sum::<f64>() * 1e5);
    report("health-only, all care", hs.stats(), &base_all, pop_all);
    bands("health-only, all care", hs.stats(), &base_all, &bpop);
    let (mut base, mut pop) = (HealthStats::default(), 0.0);
    w.diag = Some(Default::default());
    let (mut last_d, mut last_a) = (0u64, 0.0f64);
    for m in 0..warm + 12 {
        if m % 12 == 0 && m > 0 {
            let st = w.health.stats();
            println!("integrated year {}: {:.0}/100k, attributable {:.0}/100k", m / 12, (st.deaths - last_d) as f64 / w.people.alive_count() as f64 * 1e5, (st.attributable - last_a) / w.people.alive_count() as f64 * 1e5);
            last_d = st.deaths;
            last_a = st.attributable;
        }
        if m == warm {
            base = w.health.stats().clone();
            pop = w.people.alive_count() as f64;
        }
        w.step_month();
    }
    report("integrated world", w.health.stats(), &base, pop);
    bands("integrated world", w.health.stats(), &base, &bpop);
    if let Some(d) = &w.diag {
        use hs_core::care::ServiceLine as S;
        let names = ["not_sought", "unaffordable", "refused", "no_capacity", "not_available", "died"];
        println!("measured-year needs by line and insurance (insured 1 / uninsured 0): needs delivered forgone-by-reason");
        for svc in [S::Neonatal, S::Dialysis, S::PharmacySpecialty, S::PrimaryCare, S::Emergency, S::LongTermCare, S::PharmacyGeneric, S::InpatientMedical, S::OncologyChemo, S::OncologyRadiation, S::Rehab, S::Maternity, S::InpatientSurgical] {
            for ins in [1usize, 0] {
                let r = &d.rows[svc as usize][ins];
                let f: Vec<String> = names.iter().zip(r.forgone).map(|(n, c)| format!("{n} {c}")).collect();
                println!("  {:?} insured={ins}: needs {} delivered {} delay 0/1/2/3+ months {:?} | {}", svc, r.needs, r.delivered, r.delay, f.join(", "));
            }
        }
    }
}
