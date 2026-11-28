//! Marginals, determinism, scenario invariance and speed of the synthesizer.

mod common;

use common::*;
use hs_core::employer::{Funding, Sector, SizeBand};
use hs_core::ids::{HouseholdId, PersonId};
use hs_core::people::{EmploymentStatus, PersonFlags};
use hs_core::rng::RunSeeds;
use hs_core::units::Month;
use hs_population::config::PopParams;
use hs_population::occupation;
use hs_population::{NO_PARTNER, synthesize};

fn age(s: &hs_population::Synthesized, i: usize) -> u32 {
    s.people.age_years(PersonId(i as u32), Month::ZERO)
}

#[test]
fn age_pyramid_matches_census_shares() {
    let (s, p, _) = synth("baseline", 300_000, 11);
    let cfg = PopParams::from_params(&p);
    let n = s.people.len() as f64;
    let edges = [0u32, 18, 35, 50, 65, 200];
    let target = |lo: u32, hi: u32| -> f64 { (0..18).filter(|b| (*b as u32 * 5) >= lo && (*b as u32 * 5) < hi).map(|b| cfg.age_share[b]).sum() };
    for w in edges.windows(2) {
        let share = (0..s.people.len()).filter(|&i| (w[0]..w[1]).contains(&age(&s, i))).count() as f64 / n;
        let t = target(w[0], w[1].min(90));
        let t = if w[0] == 0 { t - 0.0 } else { t };
        // 18 is inside the 15-19 band: compare on band boundaries only (0-17 uses 0..=19 shares minus 18-19).
        if w[0] == 0 || w[0] == 18 {
            continue;
        }
        assert!((share - t).abs() < 0.015, "age {}-{}: model {share:.3} vs target {t:.3}", w[0], w[1]);
    }
    // 5-year bands within 1.2 percentage points.
    for b in 0..18usize {
        let share = (0..s.people.len()).filter(|&i| (age(&s, i) / 5).min(17) as usize == b).count() as f64 / n;
        assert!((share - cfg.age_share[b]).abs() < 0.012, "band {}: {share:.4} vs {:.4}", b * 5, cfg.age_share[b]);
    }
    let males = s.people.sex.iter().filter(|x| **x == hs_core::people::Sex::Male).count() as f64 / n;
    assert!((males - 0.49).abs() < 0.015, "male share {males}");
}

#[test]
fn households_are_realistic_and_consistent() {
    let (s, _, _) = synth("baseline", 200_000, 12);
    let p = &s.people;
    assert!(p.is_consistent());
    let nh = p.households.len() as f64;
    let mean = p.len() as f64 / nh;
    assert!((2.25..2.65).contains(&mean), "mean household size {mean}");
    let size_share = |f: &dyn Fn(usize) -> bool| p.households.members.iter().filter(|m| f(m.len())).count() as f64 / nh;
    assert!((size_share(&|n| n == 1) - 0.29).abs() < 0.03, "one-person {}", size_share(&|n| n == 1));
    assert!((size_share(&|n| n == 2) - 0.335).abs() < 0.05);
    assert!((size_share(&|n| n >= 5) - 0.098).abs() < 0.035, "5+ {}", size_share(&|n| n >= 5));
    // Every household has an adult head; children are not alone; parent-child gaps are plausible.
    for (h, members) in p.households.members.iter().enumerate() {
        let head = p.household_head(HouseholdId(h as u32));
        assert!(members.contains(&head));
        assert!(age(&s, head.idx()) >= 18, "head of household {h} is a minor");
        let oldest = members.iter().map(|m| age(&s, m.idx())).max().unwrap();
        for m in members {
            let a = age(&s, m.idx());
            if a < 18 {
                assert!(oldest >= a + 16, "household {h}: oldest {oldest} vs child {a}");
            }
        }
    }
    // Partner links are symmetric, within one household, and mostly opposite-sex and close in age.
    let mut pairs = 0;
    let mut gaps = 0.0;
    for i in 0..p.len() {
        let pt = s.partner[i];
        if pt == NO_PARTNER {
            continue;
        }
        assert_eq!(s.partner[pt as usize], i as u32);
        assert_eq!(p.household[i], p.household[pt as usize]);
        pairs += 1;
        gaps += (age(&s, i) as f64 - age(&s, pt as usize) as f64).abs();
    }
    assert!(pairs > 0 && gaps / (pairs as f64) < 6.0, "mean partner age gap {}", gaps / pairs as f64);
    // Nobody has coverage yet and the baseline snapshot is not taken.
    assert!(p.coverage.iter().all(|c| c.is_empty()));
    assert!(p.flags.iter().all(|f| !f.contains(PersonFlags::IN_BASELINE_POPULATION)));
    assert!(p.baseline_income_quintile.iter().all(|q| *q == 0));
}

#[test]
fn employment_matches_labor_statistics() {
    let (s, p, _) = synth("baseline", 300_000, 13);
    let cfg = PopParams::from_params(&p);
    let pp = &s.people;
    let (mut emp, mut unemp, mut pop16) = (0usize, 0usize, 0usize);
    let mut by_status = std::collections::HashMap::new();
    for i in 0..pp.len() {
        let a = age(&s, i);
        if a >= 16 {
            pop16 += 1;
        }
        let key = match pp.employment[i] {
            EmploymentStatus::Employed { .. } => {
                emp += 1;
                "emp"
            }
            EmploymentStatus::Unemployed => {
                unemp += 1;
                "unemp"
            }
            EmploymentStatus::Retired => "ret",
            EmploymentStatus::Student => "stu",
            EmploymentStatus::NotInLaborForce => "nilf",
            EmploymentStatus::Child => "child",
        };
        *by_status.entry(key).or_insert(0usize) += 1;
        if a < 16 {
            assert_eq!(pp.employment[i], EmploymentStatus::Child);
        }
        if a >= 65 {
            assert_ne!(pp.employment[i], EmploymentStatus::Student);
        }
    }
    let lfpr = (emp + unemp) as f64 / pop16 as f64;
    let u = unemp as f64 / (emp + unemp) as f64;
    assert!((0.59..0.66).contains(&lfpr), "labor force participation {lfpr}");
    assert!((0.57..0.64).contains(&(emp as f64 / pop16 as f64)), "employment-population {}", emp as f64 / pop16 as f64);
    assert!((u - 0.045).abs() < 0.007, "unemployment {u} vs the macro start 0.045");
    // Part-time share of employed, self-employment, union membership.
    let employed: Vec<usize> = (0..pp.len()).filter(|&i| pp.employment[i].is_employed()).collect();
    let pt = employed.iter().filter(|&&i| pp.hours_per_week[i] < 35).count() as f64 / emp as f64;
    assert!((0.12..0.26).contains(&pt), "part-time share {pt}");
    let se = employed.iter().filter(|&&i| occupation::is_self_employed(pp.occupation_class[i])).count() as f64 / emp as f64;
    assert!((0.07..0.14).contains(&se), "self-employed share {se}");
    let un = employed.iter().filter(|&&i| pp.union_member[i]).count() as f64 / emp as f64;
    assert!((0.05..0.16).contains(&un), "union share {un}");
    // Retirees are old, students are young, workers have wages and hours, others do not.
    for i in 0..pp.len() {
        match pp.employment[i] {
            EmploymentStatus::Retired => assert!(age(&s, i) >= 55),
            EmploymentStatus::Student => assert!((18..30).contains(&age(&s, i))),
            EmploymentStatus::Employed { .. } => {
                assert!(pp.wage_annual[i].cents() > 0 && pp.hours_per_week[i] > 0);
                assert!((0.0..=0.6).contains(&pp.marginal_tax_rate[i]));
            }
            _ => assert_eq!(pp.wage_annual[i].cents(), 0),
        }
    }
    // The wage distribution has a right tail; the median of full-time workers is near the education-weighted median.
    let mut w: Vec<f64> = employed.iter().filter(|&&i| pp.hours_per_week[i] >= 35).map(|&i| pp.wage_annual[i].dollars()).collect();
    w.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let q = |x: f64| w[((w.len() - 1) as f64 * x) as usize];
    assert!((40_000.0..75_000.0).contains(&q(0.5)), "median full-time wage {}", q(0.5));
    assert!(q(0.99) > 3.0 * q(0.5) && q(0.99) < 15.0 * q(0.5), "top 1% wage {} vs median {}", q(0.99), q(0.5));
    let _ = cfg;
}

#[test]
fn unemployment_follows_the_macro_start_state() {
    let p = params();
    let mut sc = scenario("a", 200_000);
    sc.macro_spec.mode = hs_core::macroecon::MacroMode::Steady { state: regime_state(hs_core::macroecon::Regime::Crisis) };
    let s = synthesize(&sc, &p, &RunSeeds::new(5, "a"));
    let (mut emp, mut unemp) = (0, 0);
    for e in &s.people.employment {
        match e {
            EmploymentStatus::Employed { .. } => emp += 1,
            EmploymentStatus::Unemployed => unemp += 1,
            _ => {}
        }
    }
    let u = unemp as f64 / (emp + unemp) as f64;
    assert!((u - 0.10).abs() < 0.01, "crisis-start unemployment {u}");
}

#[test]
fn firm_sizes_follow_susb() {
    let (s, p, _) = synth("baseline", 400_000, 14);
    let cfg = PopParams::from_params(&p);
    let mut firms = [0usize; 5];
    let mut jobs = [0usize; 5];
    for (e, sole) in s.employers.iter().zip(&s.sole_proprietor) {
        if *sole || e.workforce.headcount == 0 {
            continue;
        }
        assert_eq!(e.size_band, SizeBand::of(e.workforce.headcount));
        firms[e.size_band.index()] += 1;
        jobs[e.size_band.index()] += e.workforce.headcount as usize;
    }
    let (tf, tj) = (firms.iter().sum::<usize>() as f64, jobs.iter().sum::<usize>() as f64);
    // Most firms are small; most workers are at large firms.
    assert!(firms[0] as f64 / tf > 0.65, "micro share of firms {}", firms[0] as f64 / tf);
    assert!((firms[3] + firms[4]) as f64 / tf < 0.04);
    assert!((jobs[3] + jobs[4]) as f64 / tj > 0.5, "employment at 200+ firms {}", (jobs[3] + jobs[4]) as f64 / tj);
    assert!(jobs[4] as f64 / tj > 0.3, "employment at 1000+ firms {}", jobs[4] as f64 / tj);
    // Employment shares near the SUSB targets (private and public blended; generous tolerance).
    for (b, j) in jobs.iter().enumerate() {
        let model = *j as f64 / tj;
        let target = 0.85 * cfg.firm.emp_share_private[b] + 0.15 * cfg.firm.emp_share_public[b];
        assert!((model - target).abs() < 0.06, "band {b}: employment share {model:.3} vs {target:.3}");
    }
    // Each worker's employer exists, the headcounts add up, and benefits are left to the coverage crate.
    let mut count = vec![0u32; s.employers.len()];
    for i in 0..s.people.len() {
        if let EmploymentStatus::Employed { employer } = s.people.employment[i] {
            count[employer.idx()] += 1;
        }
    }
    for (e, c) in s.employers.iter().zip(&count) {
        assert_eq!(e.workforce.headcount, *c);
        assert_eq!(e.funding, Funding::None);
        assert!(e.plan_menu.is_empty() && !e.offers_coverage());
        assert!(e.id.idx() == s.employers.iter().position(|x| x.id == e.id).unwrap());
        if *c > 0 {
            assert_eq!(e.workforce.full_time + e.workforce.part_time, *c);
            assert!((e.workforce.age_mix.iter().sum::<f32>() - 1.0).abs() < 1e-3);
            assert!(e.workforce.median_wage.cents() > 0);
            let o = &e.objectives;
            let sum = o.cost_weight + o.retention_weight + o.productivity_weight + o.worker_welfare_weight + o.compliance_risk_aversion;
            assert!((sum - 1.0).abs() < 1e-3);
            assert!(e.finances.revenue.cents() > 0 && e.finances.payroll.cents() > 0);
        }
    }
    assert!(s.employers.iter().any(|e| e.workforce.headcount == 0), "dormant slots exist for firm births");
    // Sector mix: government employers are big, nonprofits exist.
    assert!(s.employers.iter().any(|e| e.sector == Sector::Public && e.workforce.headcount >= 200));
    assert!(s.employers.iter().any(|e| e.sector == Sector::Nonprofit));
    // Heterogeneous objectives.
    let cw: Vec<f32> = s.employers.iter().filter(|e| e.workforce.headcount > 0).map(|e| e.objectives.cost_weight).collect();
    let (mn, mx) = (cw.iter().cloned().fold(f32::MAX, f32::min), cw.iter().cloned().fold(f32::MIN, f32::max));
    assert!(mx - mn > 0.2);
}

#[test]
fn wealth_is_skewed_with_many_near_zero() {
    let (s, _, _) = synth("baseline", 200_000, 15);
    let p = &s.people;
    let nh = p.households.len();
    let mut liquid: Vec<f64> = (0..nh).map(|h| p.household_assets(HouseholdId(h as u32)).dollars()).collect();
    liquid.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let median = liquid[nh / 2];
    let mean = liquid.iter().sum::<f64>() / nh as f64;
    assert!((2_000.0..20_000.0).contains(&median), "median household liquid savings {median}");
    assert!(mean > 4.0 * median, "mean {mean} vs median {median}: strongly right-skewed");
    let under_1k = liquid.iter().filter(|x| **x < 1_000.0).count() as f64 / nh as f64;
    assert!((0.15..0.45).contains(&under_1k), "households under $1,000: {under_1k}");
    // Top 10% hold most of it.
    let top10: f64 = liquid[nh * 9 / 10..].iter().sum();
    assert!(top10 / liquid.iter().sum::<f64>() > 0.6);
    // Income: household median in a plausible band, debts present, medical debt in a minority.
    let mut inc: Vec<f64> = (0..nh).map(|h| p.household_income(HouseholdId(h as u32)).dollars()).collect();
    inc.sort_by(|a, b| a.partial_cmp(b).unwrap());
    assert!((50_000.0..90_000.0).contains(&inc[nh / 2]), "median household income {}", inc[nh / 2]);
    let adults: Vec<usize> = (0..p.len()).filter(|&i| age(&s, i) >= 18).collect();
    let med_debt = adults.iter().filter(|&&i| p.debt_medical[i].cents() > 0).count() as f64 / adults.len() as f64;
    assert!((0.07..0.22).contains(&med_debt), "adults with medical debt {med_debt}");
    let un_debt = adults.iter().filter(|&&i| p.debt_unsecured[i].cents() > 0).count() as f64 / adults.len() as f64;
    assert!((0.3..0.7).contains(&un_debt), "adults with unsecured debt {un_debt}");
    assert!(p.assets.iter().all(|a| a.cents() >= 0));
    assert!((0..p.len()).all(|i| age(&s, i) >= 18 || (p.assets[i].cents() == 0 && p.debt_medical[i].cents() == 0)));
    // Poor households carry more medical debt than rich ones.
    let (mut lo, mut hi, mut nlo, mut nhi) = (0usize, 0usize, 0usize, 0usize);
    for &i in &adults {
        let y = p.household_income(p.household[i]).dollars();
        if y < 30_000.0 {
            nlo += 1;
            lo += (p.debt_medical[i].cents() > 0) as usize;
        } else if y > 120_000.0 {
            nhi += 1;
            hi += (p.debt_medical[i].cents() > 0) as usize;
        }
    }
    assert!(lo as f64 / nlo as f64 > hi as f64 / nhi as f64);
}

#[test]
fn tax_rates_and_traits_are_sensible() {
    let (s, _, _) = synth("baseline", 150_000, 16);
    let p = &s.people;
    let mean_rate = |f: &dyn Fn(usize) -> bool| {
        let v: Vec<f32> = (0..p.len()).filter(|&i| p.employment[i].is_employed() && f(i)).map(|i| p.marginal_tax_rate[i]).collect();
        v.iter().sum::<f32>() / v.len().max(1) as f32
    };
    let low = mean_rate(&|i| p.wage_annual[i].dollars() < 25_000.0);
    let high = mean_rate(&|i| p.wage_annual[i].dollars() > 150_000.0);
    assert!(high > low + 0.1, "high earners {high} vs low {low}");
    assert!((0.15..0.45).contains(&mean_rate(&|_| true)));
    for i in 0..p.len() {
        assert!((0.3..=8.0).contains(&p.risk_aversion[i]));
        assert!(p.present_bias[i] > 0.0 && p.present_bias[i] <= 1.0);
        for v in [p.health_literacy[i], p.inertia[i], p.care_seeking[i]] {
            assert!((0.0..=1.0).contains(&v));
        }
        assert!(p.network_size[i] > 0.0);
    }
    // Correlations have the documented signs.
    let corr = |x: &dyn Fn(usize) -> f64, y: &dyn Fn(usize) -> f64| {
        let idx: Vec<usize> = (0..p.len()).filter(|&i| age(&s, i) >= 25).collect();
        let n = idx.len() as f64;
        let (mx, my) = (idx.iter().map(|&i| x(i)).sum::<f64>() / n, idx.iter().map(|&i| y(i)).sum::<f64>() / n);
        let (mut sxy, mut sxx, mut syy) = (0.0, 0.0, 0.0);
        for &i in &idx {
            let (a, b) = (x(i) - mx, y(i) - my);
            sxy += a * b;
            sxx += a * a;
            syy += b * b;
        }
        sxy / (sxx * syy).sqrt()
    };
    let hh_income = |i: usize| p.household_income(p.household[i]).dollars().max(1.0).ln();
    assert!(corr(&|i| p.health_literacy[i] as f64, &hh_income) > 0.1);
    assert!(corr(&|i| s.education[i] as f64, &|i| p.health_literacy[i] as f64) > 0.1);
    assert!(corr(&|i| p.network_size[i] as f64, &hh_income) > 0.0);
    assert!(corr(&|i| age(&s, i) as f64, &|i| p.risk_aversion[i] as f64) > 0.0);
    assert!(corr(&|i| p.health_literacy[i] as f64, &|i| p.inertia[i] as f64) < 0.0);
}

#[test]
fn deterministic_and_scenario_invariant() {
    let p = params();
    let mut a_sc = scenario("baseline_us", 30_000);
    let b_sc = {
        let mut s = scenario("single_payer", 30_000);
        // A different policy timeline and parameter overrides do not matter to synthesis.
        s.description = "other".into();
        s
    };
    a_sc.seed = 99;
    let a = synthesize(&a_sc, &p, &RunSeeds::new(7, "baseline_us"));
    let a2 = synthesize(&a_sc, &p, &RunSeeds::new(7, "baseline_us"));
    let b = synthesize(&b_sc, &p, &RunSeeds::new(7, "single_payer"));
    let c = synthesize(&a_sc, &p, &RunSeeds::new(8, "baseline_us"));
    for other in [&a2, &b] {
        assert_eq!(a.people.birth_month, other.people.birth_month);
        assert_eq!(a.people.income, other.people.income);
        assert_eq!(a.people.assets, other.people.assets);
        assert_eq!(a.people.employment, other.people.employment);
        assert_eq!(a.people.risk_aversion, other.people.risk_aversion);
        assert_eq!(a.people.household, other.people.household);
        assert_eq!(a.employers, other.employers);
        assert_eq!(a.regions, other.regions);
        assert_eq!(a.partner, other.partner);
    }
    assert_ne!(a.people.income, c.people.income, "a different seed gives a different population");
    // A smaller population is a prefix of a larger one (entities are keyed individually).
    let mut small = scenario("baseline_us", 5_000);
    small.regions = a_sc.regions;
    let sm = synthesize(&small, &p, &RunSeeds::new(7, "baseline_us"));
    assert_eq!(&sm.people.birth_month[..1000], &a.people.birth_month[..1000]);
}

#[test]
fn regions_are_part_of_the_synthesis() {
    let (s, _, sc) = synth("baseline", 100_000, 17);
    assert_eq!(s.regions.len(), sc.regions as usize);
    let mut counts = vec![0usize; s.regions.len()];
    for r in &s.people.region {
        counts[r.idx()] += 1;
    }
    let n = s.people.len() as f64;
    for (r, c) in s.regions.iter().zip(&counts) {
        let share = *c as f64 / n;
        assert!((share - r.population_share).abs() < 0.02 + 0.2 * r.population_share, "{}: {share} vs {}", r.name, r.population_share);
    }
    // Rural regions are older and poorer on average.
    let wm = |rural: bool, f: &dyn Fn(&hs_population::RegionProfile) -> f64| {
        let rs: Vec<_> = s.regions.iter().filter(|r| r.rural == rural).collect();
        rs.iter().map(|r| r.population_share * f(r)).sum::<f64>() / rs.iter().map(|r| r.population_share).sum::<f64>()
    };
    assert!(wm(true, &|r| r.income_index) < wm(false, &|r| r.income_index));
    assert!(wm(true, &|r| r.age_skew_years) > wm(false, &|r| r.age_skew_years));
}

#[test]
fn one_million_people_in_seconds() {
    let p = params();
    let sc = scenario("perf", 1_000_000);
    let t = std::time::Instant::now();
    let s = synthesize(&sc, &p, &RunSeeds::new(1, "perf"));
    let dt = t.elapsed();
    eprintln!("synthesized {} people and {} employers in {dt:?}", s.people.len(), s.employers.len());
    assert!(s.people.len() >= 1_000_000 && s.people.len() < 1_000_020);
    assert!(s.people.is_consistent());
    assert!(dt.as_secs_f64() < 30.0, "took {dt:?}");
}
