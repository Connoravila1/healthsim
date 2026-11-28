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

/// Census Vintage 2019 counts by single year of age (100 = 100+) and sex (index 0 male, 1 female).
fn census_2019() -> Vec<[f64; 2]> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/population/us_2019_age_sex.csv");
    let mut t = vec![[0.0f64; 2]; 101];
    for line in std::fs::read_to_string(path).unwrap().lines().skip(1) {
        let f: Vec<&str> = line.split(',').collect();
        t[f[0].parse::<usize>().unwrap().min(100)][(f[1] == "F") as usize] += f[2].parse::<f64>().unwrap();
    }
    t
}

#[test]
fn age_sex_pyramid_matches_census_2019() {
    let census = census_2019();
    let tot: f64 = census.iter().flatten().sum();
    for seed in [11u64, 12] {
        let (s, _, _) = synth("baseline", 100_000, seed);
        let n = s.people.len() as f64;
        let mut model = vec![[0.0f64; 2]; 101];
        for i in 0..s.people.len() {
            model[age(&s, i).min(100) as usize][(s.people.sex[i] == hs_core::people::Sex::Female) as usize] += 1.0;
        }
        let share = |t: &[[f64; 2]], lo: usize, hi: usize, norm: f64| t[lo..hi.min(101)].iter().flatten().sum::<f64>() / norm * 100.0;
        for b in 0..20 {
            let (lo, hi) = (b * 5, b * 5 + 5);
            let (m, c) = (share(&model, lo, hi, n), share(&census, lo, hi, tot));
            assert!((m - c).abs() < 0.3, "seed {seed}, ages {lo}-{}: model {m:.2}% vs census {c:.2}%", hi - 1);
        }
        for cut in [65usize, 75, 85] {
            let (m, c) = (share(&model, cut, 101, n), share(&census, cut, 101, tot));
            assert!((m - c).abs() < 0.2, "seed {seed}, {cut}+: model {m:.2}% vs census {c:.2}%");
        }
        // Sex ratio overall, and within each 5-year band of each sex.
        let males = model.iter().map(|x| x[0]).sum::<f64>() / n * 100.0;
        let cmales = census.iter().map(|x| x[0]).sum::<f64>() / tot * 100.0;
        assert!((males - cmales).abs() < 0.4, "male share {males:.2} vs {cmales:.2}");
        for sx in 0..2 {
            for b in 0..20 {
                let (lo, hi) = (b * 5, b * 5 + 5);
                let m = model[lo..hi.min(101)].iter().map(|x| x[sx]).sum::<f64>() / n * 100.0;
                let c = census[lo..hi.min(101)].iter().map(|x| x[sx]).sum::<f64>() / tot * 100.0;
                assert!((m - c).abs() < 0.3, "seed {seed}, sex {sx}, ages {lo}-{}: {m:.2} vs {c:.2}", hi - 1);
            }
        }
    }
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

/// Employment share of sampled workers by true size band (private and public blended as in the synthesis), and
/// the mean true size of a worker's employer, excluding the self-employed.
fn worker_size_stats(s: &hs_population::Synthesized) -> ([f64; 5], f64) {
    let mut jobs = [0f64; 5];
    let mut size_sum = 0.0;
    for (k, e) in s.employers.iter().enumerate() {
        if s.sole_proprietor[k] {
            continue;
        }
        let c = s.sampled[k] as f64;
        jobs[e.size_band.index()] += c;
        size_sum += c * e.workforce.headcount as f64;
    }
    let tot: f64 = jobs.iter().sum();
    (jobs.map(|j| j / tot), size_sum / tot)
}

#[test]
fn firm_sizes_follow_susb_at_any_sample_size() {
    let cfg = PopParams::from_params(&params());
    let mut means = Vec::new();
    for (n, tol) in [(3_000u32, 0.07), (20_000, 0.04), (100_000, 0.03)] {
        let (s, _, _) = synth("baseline", n, 40 + n as u64);
        let (share, mean) = worker_size_stats(&s);
        // The target blends private (85%) and public (15%) employment shares.
        for (b, sh) in share.iter().enumerate() {
            let target = 0.85 * cfg.firm.emp_share_private[b] + 0.15 * cfg.firm.emp_share_public[b];
            assert!((sh - target).abs() < tol, "{n} people, band {b}: worker share {sh:.3} vs {target:.3}");
        }
        assert!(share[3] + share[4] > 0.4, "{n} people: employment at 200+ firms {}", share[3] + share[4]);
        means.push(mean);
        eprintln!("{n} people: {} employers, worker shares {share:.3?}, mean true size {mean:.0}", s.employers.len());
    }
    // The mean true size of a worker's employer is stable across sample sizes (a heavy tail makes it noisy).
    let (lo, hi) = (means.iter().cloned().fold(f64::MAX, f64::min), means.iter().cloned().fold(0.0, f64::max));
    assert!(hi / lo < 1.35, "mean true size by sample size {means:?}");
}

#[test]
fn employers_are_real_firms_with_a_few_sampled_workers() {
    let (s, _, _) = synth("baseline", 20_000, 14);
    assert_eq!(s.sampled.len(), s.employers.len());
    // Sampled counts equal the people pointing at each employer; true size is at least the sample.
    let mut count = vec![0u32; s.employers.len()];
    for e in &s.people.employment {
        if let EmploymentStatus::Employed { employer } = e {
            count[employer.idx()] += 1;
        }
    }
    assert_eq!(count, s.sampled);
    let mut big_with_few = 0;
    for (k, e) in s.employers.iter().enumerate() {
        assert!(e.workforce.headcount >= s.sampled[k]);
        assert_eq!(e.size_band, SizeBand::of(e.workforce.headcount));
        assert_eq!(e.funding, Funding::None);
        assert!(e.plan_menu.is_empty() && !e.offers_coverage());
        if s.sampled[k] > 0 {
            assert_eq!(e.workforce.full_time + e.workforce.part_time, e.workforce.headcount);
            assert!((e.workforce.age_mix.iter().sum::<f32>() - 1.0).abs() < 1e-3);
            assert!(e.workforce.median_wage.cents() > 0);
            let o = &e.objectives;
            let sum = o.cost_weight + o.retention_weight + o.productivity_weight + o.worker_welfare_weight + o.compliance_risk_aversion;
            assert!((sum - 1.0).abs() < 1e-3);
            // Revenue and payroll are those of the whole firm.
            let per_worker = e.finances.payroll.dollars() / e.workforce.headcount as f64;
            assert!((1_000.0..2_000_000.0).contains(&per_worker), "payroll per worker {per_worker}");
            assert!(e.finances.revenue.cents() > 0);
        }
        if e.workforce.headcount >= 1_000 && s.sampled[k] >= 1 && (s.sampled[k] as f64) < 0.05 * e.workforce.headcount as f64 {
            big_with_few += 1;
        }
    }
    assert!(big_with_few > 5, "large real firms are represented by a few sampled workers");
    // Few employer agents: grouped large firms keep the count manageable.
    assert!(s.employers.len() < s.people.len(), "{} employers for {} people", s.employers.len(), s.people.len());
    assert!(s.employers.iter().any(|e| e.workforce.headcount == 0), "dormant slots exist for firm births");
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
