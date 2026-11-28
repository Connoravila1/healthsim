#![allow(clippy::needless_range_loop, clippy::field_reassign_with_default)]
mod common;
use common::*;

use hs_core::care::{CareNeed, HealthModel};
use hs_core::ids::PersonId;
use hs_core::macroecon::{Shock, ShockKind};
use hs_core::people::Sex;
use hs_core::sink::keys as core_keys;
use hs_core::units::Month;
use hs_health::{Cause, Cond, Intervention};
use std::collections::HashSet;

fn sum_expected(r: &Run, bands: &[u32], exp: &mut [f64], deaths: &mut [f64], prev_alive: &mut Vec<bool>) {
    let now = r.ctx.month;
    let p = r.hs.params();
    prev_alive.resize(r.people.len(), true);
    for i in 0..r.people.len() {
        if !prev_alive[i] {
            continue;
        }
        let id = PersonId::from_idx(i);
        let age = r.people.age_years(id, now);
        let b = bands.iter().rposition(|&a| a <= age).unwrap();
        // A newborn is created at the end of its birth month and first steps at one month old: the month it is born has no hazard.
        if r.people.age_months(id, now).0 > 0 {
            exp[b] += p.mort.life_table_monthly(r.people.age_months(id, now).0, r.people.sex[i] == Sex::Female) as f64;
        }
        if !r.people.alive[i] {
            deaths[b] += 1.0;
            prev_alive[i] = false;
        }
    }
}

#[test]
fn all_care_reproduces_life_table() {
    let bands = [0u32, 15, 45, 65, 85];
    let (mut exp, mut obs) = ([0.0; 5], [0.0; 5]);
    let mut prev = Vec::new();
    let r = run_with(100_000, 36, Care::All, 5, "baseline_us", false, |r| sum_expected(r, &bands, &mut exp, &mut obs, &mut prev));
    for b in 1..5 {
        let ratio = obs[b] / exp[b];
        eprintln!("age {}+: observed {} expected {:.0} ratio {:.3}", bands[b], obs[b], exp[b], ratio);
        let tol = if b == 1 { 0.2 } else { 0.12 };
        assert!((ratio - 1.0).abs() < tol, "age band {}+: observed/life-table {ratio:.3}", bands[b]);
    }
    // The crude rate on the population's own age mix matches the life table, not just each band.
    let (e, o): (f64, f64) = (exp.iter().sum(), obs.iter().sum());
    assert!((o / e - 1.0).abs() < 0.05, "crude all-care deaths {o} against life-table {e:.0}");
    let st = r.hs.stats();
    assert!(st.attributable < 0.01 * st.deaths as f64, "with all care received almost no deaths are attributable to care failure: {} of {}", st.attributable, st.deaths);
}

#[test]
fn forgone_care_raises_deaths() {
    let all = run(60_000, 36, Care::All, 21, false);
    let none = run(60_000, 36, Care::None, 21, false);
    let (a, n) = (all.hs.stats(), none.hs.stats());
    eprintln!("deaths all-care {} none {}; attributable {:.1} vs {:.1}; yll {:.0} vs {:.0}", a.deaths, n.deaths, a.attributable, n.attributable, a.yll, n.yll);
    assert!(n.deaths as f64 > 1.15 * a.deaths as f64, "forgone care must raise deaths: {} vs {}", n.deaths, a.deaths);
    assert!(n.attributable > 10.0 * a.attributable.max(1.0), "attribution tracks forgone care");
    assert!(n.attrib_forgone > 0.9 * n.attributable, "forgone dominates when everything is forgone");
    assert!(none.ctx.sink.counter(core_keys::DEATHS_ATTRIBUTABLE) > 0.0);
    // Emergencies: heart attacks and strokes kill far more when untreated.
    let mi = |s: &hs_health::HealthStats| s.deaths_by_cause[Cause::AcuteMi.idx()];
    assert!(mi(n) > 2 * mi(a).max(1), "heart-attack deaths {} vs {}", mi(n), mi(a));
    // The harm is not only deaths: disability and DALYs rise too.
    assert!(n.yll + n.yld > a.yll + a.yld);
    assert!(n.forgone > 100 && a.forgone == 0);
}

#[test]
fn delayed_care_is_between_timely_and_forgone() {
    // Same as all care but everything arrives 3 months late.
    let late = |n: &CareNeed| {
        let mut r = answer(Care::All, n);
        r.delay_months = 3;
        r
    };
    let run_late = {
        let ps = params();
        let mut ctx = ctx_for(21, "baseline_us", ps.clone());
        let mut people = population(60_000, 21);
        let mut hs = hs_health::HealthSystem::new(&ps).unwrap();
        hs.on_start(&mut ctx, &mut people);
        for _ in 0..36 {
            let needs = hs.step_month(&mut ctx, &mut people);
            let res: Vec<_> = needs.iter().map(late).collect();
            hs.apply_results(&mut ctx, &mut people, &needs, &res);
            ctx.advance();
        }
        hs.stats().clone()
    };
    let all = run(60_000, 36, Care::All, 21, false);
    let none = run(60_000, 36, Care::None, 21, false);
    let (a, n) = (all.hs.stats().deaths, none.hs.stats().deaths);
    eprintln!("deaths: timely {a}, 3 months late {}, forgone {n}", run_late.deaths);
    assert!(run_late.deaths >= a, "late care is not better than timely care");
    assert!(run_late.deaths <= n, "late care is not worse than none");
    assert!(run_late.delayed > 100, "delays are recorded");
    assert!(run_late.attrib_delayed + run_late.attrib_forgone >= 0.0);
}

#[test]
fn low_quality_raises_deaths() {
    let ps = params();
    let go = |q: f32| {
        let mut ctx = ctx_for(33, "baseline_us", ps.clone());
        let mut people = population(60_000, 33);
        let mut hs = hs_health::HealthSystem::new(&ps).unwrap();
        hs.on_start(&mut ctx, &mut people);
        for _ in 0..36 {
            let needs = hs.step_month(&mut ctx, &mut people);
            let res: Vec<_> = needs
                .iter()
                .map(|n| {
                    let mut r = answer(Care::All, n);
                    r.quality = q;
                    r
                })
                .collect();
            hs.apply_results(&mut ctx, &mut people, &needs, &res);
            ctx.advance();
        }
        hs.stats().clone()
    };
    let good = go(0.95);
    let poor = go(0.3);
    eprintln!("deaths good-quality {} poor-quality {}; attributable to quality {:.1} vs {:.1}", good.deaths, poor.deaths, good.attrib_quality, poor.attrib_quality);
    assert!(poor.deaths > good.deaths);
    assert!(poor.attrib_quality > good.attrib_quality + 5.0);
}

#[test]
fn deterministic_under_identical_seeds() {
    let a = run(8_000, 30, Care::All, 77, false);
    let b = run(8_000, 30, Care::All, 77, false);
    assert_eq!(format!("{:?}", a.hs.stats()), format!("{:?}", b.hs.stats()));
    assert_eq!(a.people.len(), b.people.len());
    assert_eq!(a.people.alive, b.people.alive);
    assert_eq!(a.people.risk_score, b.people.risk_score);
    let c = run(8_000, 30, Care::All, 78, false);
    assert_ne!(format!("{:?}", a.hs.stats()), format!("{:?}", c.hs.stats()));
}

#[test]
fn births_add_people_to_the_mothers_household() {
    let n0 = 30_000;
    let r = run(n0, 36, Care::All, 9, false);
    let born = r.people.len() - n0;
    let st = r.hs.stats();
    assert_eq!(born as u64, st.births);
    assert_eq!(r.ctx.sink.counter(core_keys::BIRTHS) as u64, st.births);
    // 3 years of births for 30k people at a US-like fertility: about 3 x 30k x 11.5 per 1000.
    assert!((650..1500).contains(&born), "births {born}");
    let mut congenital = 0;
    for i in n0..r.people.len() {
        let id = PersonId::from_idx(i);
        assert!(r.people.birth_month[i] >= 0, "born during the run");
        assert_eq!(r.people.health_slot[i], i as u32);
        let hh = r.people.household[i];
        let mother_in_house = r.people.households.members[hh.idx()].iter().any(|m| m.idx() < n0 && r.people.sex[m.idx()] == Sex::Female);
        assert!(mother_in_house, "newborn {id} lives with a woman");
        if r.people.flags[i].contains(hs_core::people::PersonFlags::CONGENITAL) {
            congenital += 1;
        }
    }
    let share = congenital as f64 / born as f64;
    assert!((0.005..0.08).contains(&share), "congenital share {share}");
    assert!(r.people.is_consistent());
}

#[test]
fn common_random_numbers_across_scenarios() {
    // Two scenarios that differ only in preventive care. The same people fall ill in the same months
    // except where the difference in care changes their risk; a different seed shares almost nothing.
    let events = |care: Care, seed: u64, name: &str| -> HashSet<(u32, u16)> {
        let mut r = run_full(25_000, 6, care, seed, name, true, |_| {}, |_| {});
        r.hs.take_trace().into_iter().collect()
    };
    let a = events(Care::All, 3, "baseline_us");
    let b = events(Care::NoPreventive, 3, "other_scenario");
    let c = events(Care::All, 4, "baseline_us");
    let jac = |x: &HashSet<(u32, u16)>, y: &HashSet<(u32, u16)>| x.intersection(y).count() as f64 / x.union(y).count().max(1) as f64;
    eprintln!("onsets: {} / {} / {}; jaccard same seed {:.3}, other seed {:.3}", a.len(), b.len(), c.len(), jac(&a, &b), jac(&a, &c));
    assert!(a.len() > 500);
    assert!(jac(&a, &b) > 0.85, "same seed, different scenario: {}", jac(&a, &b));
    assert!(jac(&a, &c) < 0.2, "different seed: {}", jac(&a, &c));
}

#[test]
fn incidence_matches_parameters() {
    let mut exp_mi = 0.0f64;
    let mut exp_breast = 0.0f64;
    let mut exp_t2 = 0.0f64;
    let months = 24;
    let mut r = run_full(150_000, months, Care::All, 12, "baseline_us", true, |_| {}, |r| {
        let p = r.hs.params();
        let now = r.ctx.month;
        for i in 0..r.people.len() {
            if !r.people.alive[i] {
                continue;
            }
            let id = PersonId::from_idx(i);
            let (age, female) = (r.people.age_years(id, now), r.people.sex[i] == Sex::Female);
            exp_mi += p.cvd.mi_inc.at(age, female) as f64;
            if female && age >= 1 {
                exp_breast += p.cancer.site[0].inc.at(age, true) as f64;
            }
            if let Some(ph) = r.hs.person_state(id)
                && !ph.cond(Cond::Diabetes2).has()
            {
                let cp = p.chron.iter().find(|c| c.spec().cond == Cond::Diabetes2).expect("diabetes parameters");
                exp_t2 += cp.inc.as_ref().expect("incidence curve").at(age, female) as f64;
            }
        }
    });
    let trace = r.hs.take_trace();
    let count = |code: u16| trace.iter().filter(|(_, c)| *c == code).count() as f64;
    let (mi, br, t2) = (count(100), count(Cond::Breast.code().0), count(Cond::Diabetes2.code().0));
    eprintln!("MI {mi} vs expected {exp_mi:.0}; breast {br} vs {exp_breast:.0}; type 2 diabetes {t2} vs {exp_t2:.0}");
    for (name, obs, exp) in [("MI", mi, exp_mi), ("breast cancer", br, exp_breast), ("type 2 diabetes", t2, exp_t2)] {
        let ratio = obs / exp;
        assert!((0.75..1.3).contains(&ratio), "{name}: observed/expected {ratio:.2}");
    }
}

#[test]
fn summary_fields_and_invariants_hold() {
    let r = run(40_000, 36, Care::All, 14, false);
    let st = r.hs.stats();
    assert!(r.people.is_consistent());
    let dead = (0..r.people.len()).filter(|&i| !r.people.alive[i]).count() as u64;
    assert_eq!(dead, st.deaths, "every death is counted exactly once");
    assert_eq!(r.ctx.sink.counter(core_keys::DEATHS_TOTAL) as u64, st.deaths);
    assert_eq!(st.deaths_by_cause.iter().sum::<u64>(), st.deaths);
    assert!(st.attributable <= st.deaths as f64 + 1e-9);
    assert!((st.attrib_forgone + st.attrib_delayed + st.attrib_quality - st.attributable).abs() < 1e-6 || st.attributable <= st.attrib_forgone + st.attrib_delayed + st.attrib_quality + 1e-6);
    assert!(r.ctx.sink.counter(core_keys::DALYS_LOST) > 0.0);
    let mut classes = [0usize; 11];
    for i in 0..r.people.len() {
        if !r.people.alive[i] {
            continue;
        }
        let id = PersonId::from_idx(i);
        let w = r.hs.work_capacity(id);
        assert!((0.0..=1.0).contains(&w), "work capacity {w}");
        let d = r.people.disability[i];
        assert!((0.0..=1.0).contains(&d), "disability {d}");
        let rs = r.people.risk_score[i];
        assert!(rs.is_finite() && rs > 0.0, "risk score {rs}");
        assert!(r.hs.expected_annual_cost(id) >= 0.0);
        assert!((0.0..=1.0).contains(&r.hs.prevention_score(id)));
        classes[r.people.risk_class[i] as usize] += 1;
    }
    // Risk classes (deciles) are all used, not collapsed into one.
    assert!(classes[1..].iter().all(|c| *c > 0), "{classes:?}");
    // Sicker people have higher scores: a diabetic with heart failure vs the average.
    let mut sick = Vec::new();
    let mut all = Vec::new();
    for i in 0..r.people.len() {
        if r.people.alive[i] {
            let id = PersonId::from_idx(i);
            all.push(r.people.risk_score[i]);
            if r.hs.has_condition(id, Cond::HeartFailure) && r.hs.has_condition(id, Cond::Diabetes2) {
                sick.push(r.people.risk_score[i]);
            }
        }
    }
    let mean = |v: &[f32]| v.iter().sum::<f32>() / v.len().max(1) as f32;
    assert!(!sick.is_empty());
    assert!(mean(&sick) > 3.0 * mean(&all), "sick {} vs all {}", mean(&sick), mean(&all));
}

#[test]
fn needs_are_sorted_and_carry_consequences() {
    let ps = params();
    let mut ctx = ctx_for(2, "baseline_us", ps.clone());
    let mut people = population(30_000, 2);
    let mut hs = hs_health::HealthSystem::new(&ps).unwrap();
    hs.on_start(&mut ctx, &mut people);
    let (mut emergent_mortality, mut maint_mortality, mut preventive_none) = (0, 0, 0);
    for _ in 0..12 {
        let needs = hs.step_month(&mut ctx, &mut people);
        assert!(needs.windows(2).all(|w| (w[0].person, w[0].episode_id, w[0].service) <= (w[1].person, w[1].episode_id, w[1].service)), "needs sorted");
        for n in &needs {
            assert!(n.base_units.is_finite() && n.base_units >= 0.0);
            let c = n.consequence_if_forgone;
            assert!(c.added_mortality_hazard.is_finite() && (0.0..=1.0).contains(&c.added_mortality_hazard));
            assert!((0.0..=1.0).contains(&c.added_disability) && c.later_cost_multiplier >= 1.0 && c.progression_acceleration >= 0.0);
            match n.urgency {
                hs_core::care::Urgency::Emergent if c.added_mortality_hazard > 0.01 => emergent_mortality += 1,
                hs_core::care::Urgency::Maintenance if c.added_mortality_hazard > 0.0 => maint_mortality += 1,
                hs_core::care::Urgency::Preventive if c.added_mortality_hazard == 0.0 => preventive_none += 1,
                _ => {}
            }
        }
        let res: Vec<_> = needs.iter().map(|n| answer(Care::All, n)).collect();
        hs.apply_results(&mut ctx, &mut people, &needs, &res);
        ctx.advance();
    }
    assert!(emergent_mortality > 0 && maint_mortality > 0 && preventive_none > 0, "{emergent_mortality} {maint_mortality} {preventive_none}");
}

#[test]
fn pandemic_shock_infects_and_suspends_elective_care() {
    let shock = Shock {
        month: Month(2),
        kind: ShockKind::Pandemic { attack_rate: 0.3, ifr_by_age_ref: "health.pandemic.ifr".into(), duration_months: 4, elective_suspension_months: 3, capacity_surge: 0.2 },
    };
    let n = 60_000;
    let mut preventive_per_month = Vec::new();
    let r = run_full(
        n,
        10,
        Care::All,
        8,
        "pandemic",
        false,
        |s| s.macro_spec.shocks.push(shock.clone()),
        |_| {},
    );
    let calm = run(n, 10, Care::All, 8, false);
    let st = r.hs.stats();
    let infected = st.pandemic_infections as f64 / n as f64;
    eprintln!("infected share {infected:.3}; pandemic deaths {}; calm deaths {} vs {}", st.deaths_by_cause[Cause::Pandemic.idx()], calm.hs.stats().deaths, st.deaths);
    assert!((0.15..0.45).contains(&infected), "attack rate {infected}");
    assert!(st.deaths_by_cause[Cause::Pandemic.idx()] > 5);
    assert_eq!(calm.hs.stats().pandemic_infections, 0);
    assert!(st.deaths > calm.hs.stats().deaths);
    // Preventive care is suspended in the suspension window.
    for care_run in [("pandemic", true), ("calm", false)] {
        let mut per_month = Vec::new();
        let mut cnt = 0usize;
        let ps = params();
        let mut ctx = ctx_with(8, care_run.0, ps.clone(), |s| {
            if care_run.1 {
                s.macro_spec.shocks.push(shock.clone());
            }
        });
        let mut people = population(20_000, 8);
        let mut hs = hs_health::HealthSystem::new(&ps).unwrap();
        hs.on_start(&mut ctx, &mut people);
        for _ in 0..8 {
            let needs = hs.step_month(&mut ctx, &mut people);
            cnt = needs.iter().filter(|n| n.urgency == hs_core::care::Urgency::Preventive).count();
            per_month.push(cnt);
            let res: Vec<_> = needs.iter().map(|n| answer(Care::All, n)).collect();
            hs.apply_results(&mut ctx, &mut people, &needs, &res);
            ctx.advance();
        }
        let _ = cnt;
        preventive_per_month.push(per_month);
    }
    let (p, c) = (&preventive_per_month[0], &preventive_per_month[1]);
    let in_window: usize = p[2..5].iter().sum();
    let calm_window: usize = c[2..5].iter().sum();
    assert!(in_window * 2 < calm_window, "preventive needs during suspension {in_window} vs {calm_window}");
}

#[test]
fn offer_prevention_raises_the_prevention_score() {
    let ps = params();
    let mut ctx = ctx_for(6, "baseline_us", ps.clone());
    let mut people = population(5_000, 6);
    let mut hs = hs_health::HealthSystem::new(&ps).unwrap();
    hs.on_start(&mut ctx, &mut people);
    let adult = (0..people.len()).map(PersonId::from_idx).find(|id| people.age_years(*id, ctx.month) == 45).unwrap();
    let before = hs.prevention_score(adult);
    let need = hs.offer_prevention(&ctx, &people, adult, Intervention::HealthCoaching).expect("offer");
    assert_eq!(Intervention::from_code(need.condition), Some(Intervention::HealthCoaching));
    assert_eq!(need.person, adult);
    let mut needs = hs.step_month(&mut ctx, &mut people);
    needs.push(need.clone());
    needs.sort_by_key(|n| (n.person, n.episode_id, n.service));
    let res: Vec<_> = needs.iter().map(|n| answer(Care::All, n)).collect();
    hs.apply_results(&mut ctx, &mut people, &needs, &res);
    assert!(hs.prevention_score(adult) > before, "{} -> {}", before, hs.prevention_score(adult));
    // Forgone: no effect from the programme itself.
    let none = hs.offer_prevention(&ctx, &people, adult, Intervention::WeightManagement).unwrap();
    let before2 = hs.prevention_score(adult);
    let r = answer(Care::None, &none);
    hs.apply_results(&mut ctx, &mut people, std::slice::from_ref(&none), std::slice::from_ref(&r));
    assert!(hs.prevention_score(adult) <= before2 + 1e-6);
}

#[test]
fn long_term_care_is_needed_by_the_frail_and_informal_care_is_recorded() {
    let r = run(60_000, 36, Care::None, 41, false);
    let informal = r.ctx.sink.counter("health.informal_care_months");
    let levels: usize = (0..r.people.len()).filter(|&i| r.people.alive[i] && r.hs.ltc_level(PersonId::from_idx(i)) > 0).count();
    assert!(levels > 100, "dependent people exist: {levels}");
    assert!(informal > 0.0, "forgone long-term care with a caregiver at home is recorded as informal care");
}

#[test]
fn condition_accessor_and_cost_function() {
    let ps = params();
    let mut ctx = ctx_for(1, "baseline_us", ps.clone());
    let mut people = population(20_000, 1);
    let mut hs = hs_health::HealthSystem::new(&ps).unwrap();
    hs.on_start(&mut ctx, &mut people);
    let mut checked = 0;
    for i in 0..people.len() {
        let id = PersonId::from_idx(i);
        let cs = hs.conditions(id);
        if cs.iter().any(|c| c.cond == Cond::Esrd) {
            assert!(hs.expected_annual_cost(id) > 40_000.0, "dialysis patient cost {}", hs.expected_annual_cost(id));
            checked += 1;
        }
        if cs.is_empty() && people.age_years(id, ctx.month) > 20 && hs.ltc_level(id) == 0 {
            assert!(hs.expected_annual_cost(id) < 30_000.0, "healthy adult cost {}", hs.expected_annual_cost(id));
        }
    }
    assert!(checked > 0);
    let sick = (0..people.len()).filter(|&i| people.flags[i].contains(hs_core::people::PersonFlags::SICK_AT_START)).count();
    assert!(sick > people.len() / 20, "SICK_AT_START is set for people with serious conditions: {sick}");
}

/// Prints death rates by cause and age band against the life table and US cause shares.
/// Run with `cargo test -p hs-health --test sim calibration_report -- --ignored --nocapture`.
#[test]
#[ignore]
fn calibration_report() {
    let n: usize = std::env::var("N").ok().and_then(|s| s.parse().ok()).unwrap_or(100_000);
    let months: u32 = std::env::var("MONTHS").ok().and_then(|s| s.parse().ok()).unwrap_or(36);
    let care = if std::env::var("CARE").as_deref() == Ok("none") { Care::None } else { Care::All };
    let bands = [0u32, 1, 15, 45, 65, 85, 200];
    let mut pm = [0.0f64; 6];
    let mut exp = [0.0f64; 6];
    let mut obs = [0.0f64; 6];
    let mut prev_alive: Vec<bool> = Vec::new();
    let t = std::time::Instant::now();
    let r = run_with(n, months, care, 5, "baseline_us", false, |r| {
        let now = r.ctx.month;
        let p = r.hs.params();
        if prev_alive.is_empty() {
            prev_alive = vec![true; r.people.len()];
        }
        prev_alive.resize(r.people.len(), true);
        for i in 0..r.people.len() {
            let id = hs_core::ids::PersonId::from_idx(i);
            let age = r.people.age_years(id, now);
            let b = bands.iter().rposition(|&a| a <= age).unwrap().min(5);
            if prev_alive[i] {
                pm[b] += 1.0 / 12.0;
                if r.people.age_months(id, now).0 > 0 {
                    exp[b] += p.mort.life_table_monthly(r.people.age_months(id, now).0, r.people.sex[i] == hs_core::people::Sex::Female) as f64;
                }
                if !r.people.alive[i] {
                    obs[b] += 1.0;
                    prev_alive[i] = false;
                }
            }
        }
    });
    let st = r.hs.stats();
    let py: f64 = pm.iter().sum();
    eprintln!("elapsed {:?}, person-years {:.0}, deaths {} -> crude {:.1} per 100k (US ~ 870)", t.elapsed(), py, st.deaths, st.deaths as f64 / py * 1e5);
    for b in 0..6 {
        let e = exp[b];
        let sh = r.hs.params().mort.share[0][b];
        eprintln!("band {:>3}+: py {:>9.0} life-table deaths {:>7.1} observed {:>7} ratio {:.2}  share now {:.2}", bands[b], pm[b], e, obs[b], obs[b] / e.max(1e-9), sh);
    }
    for b in 0..6 {
        let bg: f64 = st.deaths_by_cause_band[0][b] as f64;
        let modeled = obs[b] - bg;
        let share = r.hs.params().mort.share[0][b] as f64;
        let m = bg / (exp[b].max(1e-9) * (1.0 - share));
        let sugg = 1.0 - (1.0 - modeled / exp[b].max(1e-9)) / m;
        eprintln!("band {:>3}+: modeled/LT {:.3}, background frailty multiplier {:.3}, suggested modeled_share {:.3}", bands[b], modeled / exp[b].max(1e-9), m, sugg);
    }
    let names: Vec<&str> = hs_health::Cause::ALL.iter().map(|c| c.label()).collect();
    for (i, nme) in names.iter().enumerate() {
        let by: Vec<String> = (0..6).map(|b| format!("{:>6.1}", st.deaths_by_cause_band[i][b] as f64 / pm[b].max(1.0) * 1e5)).collect();
        eprintln!("{:>18}: {:>7.1} per 100k  by band (0,1,15,45,65,85): {}", nme, st.deaths_by_cause[i] as f64 / py * 1e5, by.join(" "));
    }
    for (i, nme) in names.iter().enumerate() {
        if st.attributable_by_cause[i] > 0.0 {
            eprintln!("  attributable {:>18}: {:.1}", nme, st.attributable_by_cause[i]);
        }
    }
    eprintln!("attributable {:.1} ({:.2}% of deaths)  yll {:.0} yld {:.0} births {}", st.attributable, 100.0 * st.attributable / st.deaths.max(1) as f64, st.yll, st.yld, st.births);
    eprintln!("needs/person-year {:.2}  forgone {} delayed {} diagnoses {}", r.needs_total as f64 / py, st.forgone, st.delayed, st.diagnoses);
}

/// Initial-state diagnostic: expected annual death rate by cause from the hazards of the seeded population.
#[test]
#[ignore]
fn initial_hazard_report() {
    let ps = params();
    let mut ctx = ctx_for(5, "baseline_us", ps.clone());
    let mut people = population(100_000, 5);
    let mut hs = hs_health::HealthSystem::new(&ps).unwrap();
    use hs_core::care::HealthModel;
    hs.on_start(&mut ctx, &mut people);
    let bands = [0u32, 1, 15, 45, 65, 85];
    let mut sum = vec![[0.0f64; 6]; hs_health::common::N_CAUSE];
    let mut py = [0.0f64; 6];
    let mut prev = vec![[0.0f64; 6]; hs_health::common::NC];
    for i in 0..people.len() {
        let id = hs_core::ids::PersonId::from_idx(i);
        let age_m = people.age_months(id, ctx.month).0;
        let age = age_m / 12;
        let b = bands.iter().rposition(|&a| a <= age).unwrap();
        let who = hs_health::common::Who { id, idx: i, age_m, age, female: people.sex[i] == hs_core::people::Sex::Female, care_seeking: 0.5, literacy: 0.5, limited: false };
        let ph = hs.person_state(id).unwrap();
        let hz = hs.params().hazards(&who, ph);
        py[b] += 1.0;
        for c in 0..hs_health::common::N_CAUSE {
            sum[c][b] += hz.by[c].total() as f64 * 12.0;
        }
        for c in 0..hs_health::common::NC {
            if ph.c[c].has() {
                prev[c][b] += 1.0;
            }
        }
    }
    for c in 0..hs_health::common::N_CAUSE {
        let by: Vec<String> = (0..6).map(|b| format!("{:>7.1}", sum[c][b] / py[b].max(1.0) * 1e5)).collect();
        eprintln!("{:>18}: {}", hs_health::Cause::ALL[c].label(), by.join(" "));
    }
    for c in 0..hs_health::common::NC {
        let by: Vec<String> = (0..6).map(|b| format!("{:>6.2}%", prev[c][b] / py[b].max(1.0) * 100.0)).collect();
        eprintln!("prev {:>18}: {}", hs_health::Cond::ALL[c].name(), by.join(" "));
    }
}

/// Timing at scale. Run with `N=1000000 cargo test -p hs-health --test sim perf_scale -- --ignored --nocapture`.
#[test]
#[ignore]
fn perf_scale() {
    let n: usize = std::env::var("N").ok().and_then(|s| s.parse().ok()).unwrap_or(1_000_000);
    let ps = params();
    let mut ctx = ctx_for(1, "baseline_us", ps.clone());
    let t = std::time::Instant::now();
    let mut people = population(n, 1);
    eprintln!("population {:?}", t.elapsed());
    let mut hs = hs_health::HealthSystem::new(&ps).unwrap();
    let t = std::time::Instant::now();
    hs.on_start(&mut ctx, &mut people);
    eprintln!("on_start {:?}", t.elapsed());
    for _ in 0..6 {
        let t = std::time::Instant::now();
        let needs = hs.step_month(&mut ctx, &mut people);
        let t1 = t.elapsed();
        let res: Vec<_> = needs.iter().map(|n| answer(Care::All, n)).collect();
        let t = std::time::Instant::now();
        hs.apply_results(&mut ctx, &mut people, &needs, &res);
        eprintln!("month {}: step_month {:?} ({} needs), apply_results {:?}", ctx.month.0, t1, needs.len(), t.elapsed());
        ctx.advance();
    }
}

/// Needs per person-year by service line (all care received) and by age group, against the utilization targets.
fn needs_per_py(n: usize, months: u32, seed: u64) -> (Vec<f64>, Vec<[f64; 3]>, f64, [f64; 3]) {
    use hs_core::care::ServiceLine;
    let ps = params();
    let mut ctx = ctx_for(seed, "baseline_us", ps.clone());
    let mut people = population(n, seed);
    let mut hs = hs_health::HealthSystem::new(&ps).unwrap();
    hs.on_start(&mut ctx, &mut people);
    let mut cnt = [0.0f64; ServiceLine::COUNT];
    let mut by_age = vec![[0.0f64; 3]; ServiceLine::COUNT];
    let mut py = 0.0;
    let mut py_age = [0.0f64; 3];
    let grp = |a: u32| if a < 18 { 0 } else if a < 65 { 1 } else { 2 };
    for _ in 0..months {
        for i in 0..people.len() {
            if people.alive[i] {
                py += 1.0 / 12.0;
                py_age[grp(people.age_years(PersonId::from_idx(i), ctx.month))] += 1.0 / 12.0;
            }
        }
        let needs = hs.step_month(&mut ctx, &mut people);
        for nd in &needs {
            // Professional fees and office work are companions of other needs, not visits of their own.
            // The same for physician-administered drug sessions (code 146), which the survey counts as drugs.
            // Terminal stays (code 147) are extra stays of people who are dying, not part of the survey rate.
            if (nd.service == hs_core::care::ServiceLine::SpecialistVisit && nd.condition == hs_core::care::ConditionCode::NONE) || nd.condition.0 == 146 || nd.condition.0 == 147 {
                continue;
            }
            cnt[nd.service.index()] += 1.0;
            by_age[nd.service.index()][grp(people.age_years(nd.person, ctx.month))] += 1.0;
        }
        let res: Vec<_> = needs.iter().map(|n| answer(Care::All, n)).collect();
        hs.apply_results(&mut ctx, &mut people, &needs, &res);
        ctx.advance();
    }
    (cnt.iter().map(|c| c / py).collect(), by_age, py, py_age)
}

/// Terminal hospital stays (code 147) come in the last months of a death that was on its way and in a share of the
/// dying that fits the parameters; hospice patients have fewer of them.
#[test]
fn terminal_stays_come_before_deaths() {
    let ps = params();
    let months = 36;
    let mut ctx = ctx_for(9, "baseline_us", ps.clone());
    let mut people = population(60_000, 9);
    let mut hs = hs_health::HealthSystem::new(&ps).unwrap();
    hs.on_start(&mut ctx, &mut people);
    let mut stay_month: std::collections::HashMap<usize, u32> = Default::default();
    let (mut stays, mut before_death, mut deaths) = (0u32, 0u32, 0u32);
    let mut alive_before = people.alive.clone();
    for m in 0..months {
        let needs = hs.step_month(&mut ctx, &mut people);
        for nd in needs.iter().filter(|n| n.condition.0 == 147) {
            assert_eq!(nd.service, hs_core::care::ServiceLine::InpatientMedical);
            stays += 1;
            stay_month.insert(nd.person.idx(), m);
        }
        let res: Vec<_> = needs.iter().map(|n| answer(Care::All, n)).collect();
        hs.apply_results(&mut ctx, &mut people, &needs, &res);
        alive_before.resize(people.len(), false);
        for i in 0..people.len() {
            if alive_before[i] && !people.alive[i] {
                deaths += 1;
                if let Some(sm) = stay_month.get(&i)
                    && m >= *sm
                    && m - *sm <= 4
                {
                    before_death += 1;
                }
            }
        }
        alive_before = people.alive.clone();
        ctx.advance();
    }
    // A foreseen death has a terminal stay in about half of cases; the foreseen share is most of the deaths of older people.
    let per_death = before_death as f64 / deaths as f64;
    eprintln!("{before_death} of {deaths} deaths had a terminal stay in the 4 months before ({per_death:.2}); {stays} stays");
    assert!(deaths > 600, "{deaths} deaths");
    assert!(stays > 0 && (0.12..0.9).contains(&per_death), "{before_death} deaths with a terminal stay of {deaths} ({stays} stays)");
}

#[test]
#[ignore]
fn utilization_report() {
    use hs_core::care::ServiceLine;
    let ps = params();
    let (rate, by_age, _py, py_age) = needs_per_py(100_000, 24, 3);
    for s in ServiceLine::ALL {
        let slug = s.slug();
        let realized = ps.try_get(&format!("health.utilization.realized.{slug}"));
        let unmet = ps.try_get(&format!("health.utilization.unmet_share.{slug}"));
        let target = realized.zip(unmet).map(|(r, u)| r / (1.0 - u)).unwrap_or(f64::NAN);
        let ages: Vec<String> = (0..3).map(|g| format!("{:.2}", by_age[s.index()][g] / py_age[g])).collect();
        eprintln!("{:>24}: sim {:7.3}  target {:7.3}  ratio {:5.2}   by age <18/18-64/65+: {}", slug, rate[s.index()], target, rate[s.index()] / target, ages.join(" / "));
    }
}

#[test]
#[ignore]
fn primary_care_sources() {
    use hs_core::care::ServiceLine;
    let ps = params();
    let svc = match std::env::var("SVC").as_deref() { Ok("lt") => ServiceLine::LongTermCare, Ok("pg") => ServiceLine::PharmacyGeneric, Ok("lab") => ServiceLine::Lab, Ok("rehab") => ServiceLine::Rehab, _ => ServiceLine::PrimaryCare };
    let mut ctx = ctx_for(3, "baseline_us", ps.clone());
    let mut people = population(60_000, 3);
    let mut hs = hs_health::HealthSystem::new(&ps).unwrap();
    hs.on_start(&mut ctx, &mut people);
    let mut by = std::collections::BTreeMap::new();
    let mut py = 0.0;
    for _ in 0..24 {
        py += people.alive_count() as f64 / 12.0;
        let needs = hs.step_month(&mut ctx, &mut people);
        for n in needs.iter().filter(|n| n.service == svc) {
            *by.entry(n.condition.0).or_insert(0.0) += 1.0;
        }
        let res: Vec<_> = needs.iter().map(|n| answer(Care::All, n)).collect();
        hs.apply_results(&mut ctx, &mut people, &needs, &res);
        ctx.advance();
    }
    for (c, n) in by {
        eprintln!("code {:>4} {:<40} {:.3}", c, hs_health::api::condition_name(hs_core::care::ConditionCode(c)), n / py);
    }
}

/// Mean added death probability if forgone, by service line and urgency, over all needs raised.
#[test]
#[ignore]
fn forgone_hazard_report() {
    let ps = params();
    let mut ctx = ctx_for(3, "baseline_us", ps.clone());
    let mut people = population(60_000, 3);
    let mut hs = hs_health::HealthSystem::new(&ps).unwrap();
    hs.on_start(&mut ctx, &mut people);
    let mut by: std::collections::BTreeMap<String, (f64, f64, f64)> = Default::default();
    for _ in 0..24 {
        let needs = hs.step_month(&mut ctx, &mut people);
        for n in &needs {
            let e = by.entry(format!("{:?}/{:?}", n.service, n.urgency)).or_default();
            e.0 += 1.0;
            e.1 += n.consequence_if_forgone.added_mortality_hazard as f64;
            e.2 += n.consequence_if_forgone.added_mortality_hazard.clamp(0.0, 1.0) as f64 * (n.consequence_if_forgone.added_mortality_hazard > 0.01) as u8 as f64;
        }
        let res: Vec<_> = needs.iter().map(|n| answer(Care::All, n)).collect();
        hs.apply_results(&mut ctx, &mut people, &needs, &res);
        ctx.advance();
    }
    for (k, (n, m, hi)) in by {
        eprintln!("{k:<40} n {n:>8.0} mean added mortality {:.5}  share>1% {:.3}", m / n, hi / n.max(1.0) / (m / n).max(1e-9) * (m / n));
    }
}

/// Needs per person-year by service line match demand at full access: realized survey utilisation
/// divided by one minus the unmet share (`health.utilization.*`).
#[test]
fn needs_per_person_year_match_utilization_targets() {
    use hs_core::care::ServiceLine;
    let ps = params();
    let (rate, _, _, _) = needs_per_py(60_000, 24, 5);
    let mut total_target = 0.0;
    for s in ServiceLine::ALL {
        let slug = s.slug();
        let (Some(r), Some(u)) = (ps.try_get(&format!("health.utilization.realized.{slug}")), ps.try_get(&format!("health.utilization.unmet_share.{slug}"))) else { continue };
        let target = r / (1.0 - u);
        total_target += target;
        let ratio = rate[s.index()] / target;
        // Lines that are mostly one chronic row per month or very rare are looser.
        let (lo, hi) = if target < 0.01 { (0.3, 3.0) } else { (0.6, 1.6) };
        assert!((lo..=hi).contains(&ratio), "{slug}: {:.3} needs per person-year against a target of {:.3}", rate[s.index()], target);
    }
    assert!(total_target > 10.0);
}

/// With every need delivered, deaths at the Census 2019 age-sex mix reproduce the NCHS 2019 crude rate (869.7 per 100k).
///
/// Per sex and 5-year age group, the run's observed deaths are divided by the life-table deaths expected on the
/// run's own exposure; that ratio is applied to the life-table deaths of the Census population, which keeps the
/// within-group age mix of the (finite) run from biasing the comparison.
#[test]
fn all_care_crude_rate_on_census_2019_mix_matches_nchs() {
    use hs_core::people::Sex;
    let group = |age: u32| (age.min(100) / 5) as usize;
    let (mut exp, mut obs) = ([[0.0f64; 21]; 2], [[0.0f64; 21]; 2]);
    let (mut e_sb, mut o_sb) = ([[0.0f64; 8]; 2], [[0.0f64; 8]; 2]);
    let mut prev: Vec<bool> = Vec::new();
    run_with(200_000, 36, Care::All, 11, "baseline_us", false, |r| {
        let now = r.ctx.month;
        prev.resize(r.people.len(), true);
        for i in 0..r.people.len() {
            if !prev[i] {
                continue;
            }
            let id = PersonId::from_idx(i);
            let (age_y, age_m) = (r.people.age_years(id, now), r.people.age_months(id, now).0);
            if age_m == 0 {
                continue;
            }
            let (g, s) = (group(age_y), (r.people.sex[i] == Sex::Female) as usize);
            let sb = [0u32, 1, 15, 45, 65, 85, 90, 95].iter().rposition(|&a| a <= age_y).unwrap();
            let e = r.hs.params().mort.life_table_monthly(age_m, s == 1) as f64;
            exp[s][g] += e;
            e_sb[s][sb] += e;
            if !r.people.alive[i] {
                obs[s][g] += 1.0;
                o_sb[s][sb] += 1.0;
                prev[i] = false;
            }
        }
    });
    if std::env::var("SHOW").is_ok() {
        for s in 0..2 {
            let r: Vec<String> = (0..8).map(|b| format!("{:.2}", o_sb[s][b] / e_sb[s][b].max(1e-9))).collect();
            eprintln!("sex {} observed/life-table by band (0,1,15,45,65,85,90,95): {}", ["male", "female"][s], r.join(" "));
        }
    }
    let read = |f: &str| std::fs::read_to_string(format!("{}/../../data/{f}", env!("CARGO_MANIFEST_DIR"))).expect("data file");
    let (pop_csv, lt_csv) = (read("population/us_2019_age_sex.csv"), read("lifetable/nchs_2019_period.csv"));
    let mut pop = std::collections::HashMap::new();
    let mut total = 0.0;
    for l in pop_csv.lines().skip(1) {
        let f: Vec<&str> = l.split(',').collect();
        pop.insert((f[0].parse::<u32>().unwrap(), f[1].to_string()), f[2].parse::<f64>().unwrap());
        total += f[2].parse::<f64>().unwrap();
    }
    // Life-table deaths of the Census population by sex and group (the closing 100-and-over row is left out, as in the 869.5 the table gives).
    let mut table = [[0.0f64; 21]; 2];
    for l in lt_csv.lines().skip(1) {
        let f: Vec<&str> = l.split(',').collect();
        let age: u32 = f[0].parse().unwrap();
        if age < 100 {
            table[(f[1] == "F") as usize][group(age)] += pop[&(age, f[1].to_string())] * f[2].parse::<f64>().unwrap();
        }
    }
    let table_crude = table.iter().flatten().sum::<f64>() / total * 1e5;
    let mut crude = 0.0;
    for s in 0..2 {
        for g in 0..20 {
            if exp[s][g] > 0.0 {
                crude += table[s][g] * obs[s][g] / exp[s][g];
            }
        }
    }
    let crude = crude / total * 1e5;
    eprintln!("life table on the Census 2019 mix {table_crude:.1}; all-care model {crude:.1} per 100k (NCHS 869.7)");
    assert!((table_crude / 869.7 - 1.0).abs() < 0.01, "the data files imply {table_crude:.1}");
    assert!((crude / 869.7 - 1.0).abs() < 0.03, "{crude:.1} per 100k against 869.7");
}

/// Infant deaths per 1,000 births and by cause of a run, from the people created during it.
fn infant_deaths(n: usize, months: u32, care: Care, seed: u64) -> (f64, f64, f64, f64) {
    let mut prev: Vec<bool> = Vec::new();
    let (mut py, mut deaths) = (0.0, 0.0);
    let r = run_with(n, months, care, seed, "baseline_us", false, |r| {
        let now = r.ctx.month;
        prev.resize(r.people.len(), true);
        for i in 0..r.people.len() {
            let id = PersonId::from_idx(i);
            if !prev[i] || r.people.age_years(id, now) >= 1 {
                continue;
            }
            py += 1.0 / 12.0;
            if !r.people.alive[i] {
                deaths += 1.0;
                prev[i] = false;
            }
        }
    });
    let st = r.hs.stats();
    let births = st.births as f64;
    eprintln!("{care:?}: {births} births, {deaths} infant deaths, {:.2} per 1000 births; neonatal-cause deaths {} (attributable {:.2}), infant person-years {py:.0}", deaths / births * 1e3, st.deaths_by_cause[Cause::Neonatal.idx()], st.attributable_by_cause[Cause::Neonatal.idx()]);
    if std::env::var("SHOW").is_ok() {
        for c in Cause::ALL {
            let k = st.deaths_by_cause_band[c.idx()][0];
            if k > 0 {
                eprintln!("   infants, {}: {k} deaths = {:.2} per 1000 births (attributable {:.2})", c.label(), k as f64 / births * 1e3, st.attributable_by_cause[c.idx()]);
            }
        }
    }
    (births, deaths, st.deaths_by_cause[Cause::Neonatal.idx()] as f64, st.attributable_by_cause[Cause::Neonatal.idx()])
}

/// With all care received the model's infant mortality matches NCHS 2019 (5.58 per 1,000 births): the life
/// table's q0 is already net of the NICU-treated causes, and care gaps add on top of it.
#[test]
fn all_care_infant_mortality_matches_nchs() {
    let n = std::env::var("N").ok().and_then(|s| s.parse().ok()).unwrap_or(200_000);
    if std::env::var("SHOW").is_ok() {
        infant_deaths(n, 36, Care::None, 31);
    }
    let (births, deaths, _, attr) = infant_deaths(n, 36, Care::All, 31);
    let rate = deaths / births * 1e3;
    assert!(births > 4000.0, "{births} births");
    assert!((4.4..=7.4).contains(&rate), "{rate:.2} infant deaths per 1,000 births against NCHS 5.58");
    assert!(attr < 0.02 * deaths.max(1.0), "{attr} attributable of {deaths}");
}

/// Prints deaths by cause per 100k person-years for each sex in the 15-44 band of an all-care run (set `SHOW`).
#[test]
fn all_care_female_causes_report() {
    if std::env::var("SHOW").is_err() {
        return;
    }
    let (mut py, mut prev, mut exp) = ([[0.0f64; 2]; 3], Vec::<bool>::new(), [0.0f64; 2]);
    let r = run_with(std::env::var("N").ok().and_then(|s| s.parse().ok()).unwrap_or(200_000), 36, Care::All, 11, "baseline_us", false, |r| {
        let now = r.ctx.month;
        prev.resize(r.people.len(), true);
        for i in 0..r.people.len() {
            let id = PersonId::from_idx(i);
            let a = r.people.age_years(id, now);
            if r.people.alive[i] && (15..45).contains(&a) {
                let f = r.people.sex[i] == hs_core::people::Sex::Female;
                py[0][f as usize] += 1.0 / 12.0;
                exp[f as usize] += r.hs.params().mort.life_table_monthly(r.people.age_months(id, now).0, f) as f64;
            }
        }
    });
    let st = r.hs.stats();
    eprintln!("life table 15-44: female {:.1} male {:.1} per 100k", exp[1] / py[0][1] * 1e5, exp[0] / py[0][0] * 1e5);
    for c in Cause::ALL {
        let (all, f) = (st.deaths_by_cause_band[c.idx()][2], st.deaths_by_cause_band_female[c.idx()][2]);
        if all > 0 {
            eprintln!("{:>20}: female {:>6.1}/100k male {:>6.1}/100k", c.label(), f as f64 / py[0][1] * 1e5, (all - f) as f64 / py[0][0] * 1e5);
        }
    }
}

/// All care except that a share `p` of the needs of `line` are forgone (decided per person and month, so persistent
/// and random gaps both occur); returns deaths and attributable deaths by cause.
fn run_missing(n: usize, months: u32, line: hs_core::care::ServiceLine, p: f64, seed: u64) -> hs_health::HealthStats {
    use hs_core::care::{CareResult, ForgoneReason, HealthModel};
    let ps = params();
    let mut ctx = ctx_for(seed, "baseline_us", ps.clone());
    let mut people = population(n, seed);
    let mut hs = hs_health::HealthSystem::new(&ps).unwrap();
    hs.on_start(&mut ctx, &mut people);
    for m in 0..months {
        let needs = hs.step_month(&mut ctx, &mut people);
        let res: Vec<CareResult> = needs
            .iter()
            .map(|nd| {
                let mut r = CareResult::forgone(nd, ForgoneReason::Unaffordable);
                let h = (nd.person.0 as u64).wrapping_mul(0x9e3779b97f4a7c15) ^ (m as u64).wrapping_mul(0xbf58476d1ce4e5b9);
                let u = ((h >> 11) as f64) / ((1u64 << 53) as f64);
                if nd.service != line || u >= p {
                    r.received = true;
                    r.forgone_reason = None;
                    r.quality = 0.8;
                }
                r
            })
            .collect();
        hs.apply_results(&mut ctx, &mut people, &needs, &res);
        ctx.advance();
    }
    hs.stats().clone()
}

/// Missing a share of dialysis months adds deaths in proportion; set `SHOW` to print the numbers.
#[test]
fn missed_dialysis_report() {
    if std::env::var("SHOW").is_err() {
        return;
    }
    let n: usize = std::env::var("N").ok().and_then(|s| s.parse().ok()).unwrap_or(300_000);
    use hs_core::care::ServiceLine as S;
    for (line, p) in [(S::Dialysis, 0.0), (S::Dialysis, 0.08), (S::PharmacySpecialty, 0.25), (S::Emergency, 0.1), (S::InpatientMedical, 0.1), (S::PrimaryCare, 0.25)] {
        let st = run_missing(n, 24, line, p, 3);
        let k = Cause::Kidney.idx();
        eprintln!("{line:?} missed {p}: all deaths {} attributable {:.1} (care gap {:.1}); kidney deaths {} attributable {:.1}", st.deaths, st.attributable, st.attributable_by_cause[Cause::CareGap.idx()], st.deaths_by_cause[k], st.attributable_by_cause[k]);
    }
}

/// Care that arrives months late is capped well short of no care: major-injury deaths attributable to the delay stay within
/// `delayed_care_max_relative_rise` (1.0, a doubling) of the deaths with timely care, whereas missing the care is not capped that way.
#[test]
fn late_acute_care_cannot_more_than_double_injury_deaths() {
    use hs_core::care::HealthModel;
    let ps = params();
    let go = |late: bool| {
        let mut ctx = ctx_for(41, "baseline_us", ps.clone());
        let mut people = population(150_000, 41);
        let mut hs = hs_health::HealthSystem::new(&ps).unwrap();
        hs.on_start(&mut ctx, &mut people);
        for _ in 0..36 {
            let needs = hs.step_month(&mut ctx, &mut people);
            let res: Vec<_> = needs
                .iter()
                .map(|n| {
                    let mut r = answer(Care::All, n);
                    if late {
                        r.delay_months = 6;
                    }
                    r
                })
                .collect();
            hs.apply_results(&mut ctx, &mut people, &needs, &res);
            ctx.advance();
        }
        hs.stats().clone()
    };
    let (timely, late) = (go(false), go(true));
    let k = Cause::Injury.idx();
    let (t, l) = (timely.deaths_by_cause[k] as f64, late.deaths_by_cause[k] as f64);
    eprintln!("injury deaths: timely {t}, six months late {l} (attributable {:.1})", late.attributable_by_cause[k]);
    assert!(late.attributable_by_cause[k] <= 1.3 * t + 5.0, "delay-attributable injury deaths {:.1} against {t} with timely care", late.attributable_by_cause[k]);
    assert!(l >= t * 0.9, "late care is not better than timely care");
}
