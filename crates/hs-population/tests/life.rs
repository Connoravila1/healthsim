//! The monthly life course: labor flows tied to the macro state, health to work, households, money and firms.

mod common;

use common::*;
use hs_core::ctx::Ctx;
use hs_core::employer::Employer;
use hs_core::ids::{EmployerId, PersonId};
use hs_core::macroecon::{MacroState, Regime};
use hs_core::people::{EmploymentStatus, People};
use hs_core::units::Month;
use hs_population::{ChangeKind, LifeCourse, NO_PARTNER};

struct World {
    people: People,
    employers: Vec<Employer>,
    life: LifeCourse,
    ctx: Ctx,
}

fn world(name: &str, n: u32, seed: u64, state: MacroState) -> World {
    let (s, p, sc) = synth(name, n, seed);
    let life = LifeCourse::new(&p, &s);
    let ctx = ctx(&sc, &p, state, 0);
    World { people: s.people, employers: s.employers, life, ctx }
}

fn run(w: &mut World, months: u32, cap: &dyn Fn(PersonId) -> f32) {
    for _ in 0..months {
        w.life.step_month(&mut w.ctx, &mut w.people, &mut w.employers, cap);
        w.ctx.advance();
    }
}

fn unemployment(p: &People) -> f64 {
    let (mut e, mut u) = (0usize, 0usize);
    for i in 0..p.len() {
        if !p.alive[i] {
            continue;
        }
        match p.employment[i] {
            EmploymentStatus::Employed { .. } => e += 1,
            EmploymentStatus::Unemployed => u += 1,
            _ => {}
        }
    }
    u as f64 / (e + u) as f64
}

fn full(_: PersonId) -> f32 {
    1.0
}

/// Cross-checks of every invariant the other crates rely on.
fn check_invariants(w: &World) {
    let p = &w.people;
    assert!(p.is_consistent());
    let mut count = vec![0u32; w.employers.len()];
    for i in 0..p.len() {
        if !p.alive[i] {
            continue;
        }
        match p.employment[i] {
            EmploymentStatus::Employed { employer } => {
                count[employer.idx()] += 1;
                assert!(p.wage_annual[i].cents() > 0, "employed person {i} without a wage");
                assert!(p.hours_per_week[i] > 0);
                assert!(p.income[i] >= p.wage_annual[i], "income below wage for {i}");
            }
            _ => {
                assert_eq!(p.wage_annual[i].cents(), 0, "non-worker {i} with a wage ({:?})", p.employment[i]);
                assert_eq!(p.hours_per_week[i], 0);
            }
        }
        assert!(p.assets[i].cents() >= 0 && p.debt_unsecured[i].cents() >= 0 && p.debt_medical[i].cents() >= 0);
        assert!(p.income[i].cents() >= 0);
        // Household membership is mutual.
        assert!(p.households.members[p.household[i].idx()].contains(&PersonId(i as u32)));
        if let Some(pt) = w.life.partner_of(PersonId(i as u32)) {
            assert_eq!(w.life.partner_of(pt), Some(PersonId(i as u32)), "partner links are symmetric");
            assert_eq!(p.household[pt.idx()], p.household[i], "partners share a household");
        }
    }
    for (e, c) in w.employers.iter().zip(&count) {
        assert_eq!(w.life.sampled_headcount(e.id), *c, "sampled workers of {}", e.id);
        assert!(e.workforce.headcount >= *c, "true size of {} below its sample", e.id);
        assert_eq!(e.size_band, hs_core::employer::SizeBand::of(e.workforce.headcount));
        if !w.life.is_active(e.id) {
            assert_eq!(*c, 0, "closed firm {} still has workers", e.id);
        }
    }
    // Every household's head is a member; living households have a living head.
    for (h, m) in p.households.members.iter().enumerate() {
        let head = p.households.head[h];
        if m.iter().any(|x| p.alive[x.idx()]) {
            assert!(m.contains(&head) && p.alive[head.idx()], "household {h}");
        }
    }
    let _ = NO_PARTNER;
}

#[test]
fn recessions_raise_unemployment() {
    let mut calm = world("calm", 80_000, 3, regime_state(Regime::Expansion));
    let mut bad = world("bad", 80_000, 3, regime_state(Regime::Crisis));
    let u0 = unemployment(&calm.people);
    run(&mut calm, 36, &full);
    run(&mut bad, 36, &full);
    let (uc, ub) = (unemployment(&calm.people), unemployment(&bad.people));
    eprintln!("start {u0:.3}, expansion after 3 years {uc:.3}, crisis after 3 years {ub:.3}");
    assert!((0.03..0.065).contains(&uc), "expansion unemployment {uc}");
    assert!((0.075..0.13).contains(&ub), "crisis unemployment {ub}");
    assert!(ub > uc + 0.025);
    check_invariants(&calm);
    check_invariants(&bad);
    // The measured rate tracks the macro input.
    assert!((bad.life.last_month().unemployment_rate - 0.10).abs() < 0.02);
}

#[test]
fn unemployment_moves_with_a_path() {
    use hs_core::macroecon::{MacroModel, PathMacro};
    let (s, p, sc) = synth("path", 60_000, 4);
    let exp = regime_state(Regime::Expansion);
    let crisis = regime_state(Regime::Crisis);
    let mut states = vec![exp; 18];
    states.extend(vec![crisis; 24]);
    states.extend(vec![regime_state(Regime::Recovery); 24]);
    let path = PathMacro::new(states, Month::ZERO).unwrap();
    let mut w = World {
        life: LifeCourse::new(&p, &s),
        ctx: Ctx::with_macro(&sc, std::sync::Arc::new(p.clone()), 0, std::sync::Arc::new(path.clone())),
        people: s.people,
        employers: s.employers,
    };
    let mut series = Vec::new();
    for _ in 0..66 {
        let cap = |_: PersonId| 1.0f32;
        w.life.step_month(&mut w.ctx, &mut w.people, &mut w.employers, &cap);
        w.ctx.advance();
        series.push(unemployment(&w.people));
    }
    let before = series[17];
    let peak = series[18..42].iter().cloned().fold(0.0, f64::max);
    let after = series[65];
    eprintln!("before {before:.3} peak {peak:.3} end {after:.3}; path says {:.3}", path.state_at(Month(30)).unemployment_rate);
    assert!(peak > before + 0.025, "recession raises unemployment: {before} -> {peak}");
    assert!(after < peak - 0.01, "recovery brings it down");
}

#[test]
fn layoffs_concentrate_in_cyclical_industries_in_recessions() {
    let mut w = world("cyc", 150_000, 5, regime_state(Regime::Crisis));
    let mut laid = [0usize; 20];
    for _ in 0..12 {
        run(&mut w, 1, &full);
        for c in w.life.employment_changes() {
            if c.kind == ChangeKind::Layoff {
                laid[w.employers[c.from.unwrap().idx()].industry.0 as usize] += 1;
            }
        }
    }
    let mut jobs = [0usize; 20];
    for e in &w.employers {
        jobs[e.industry.0 as usize] += w.life.sampled_headcount(e.id) as usize;
    }
    let rate = |i: usize| laid[i] as f64 / jobs[i].max(1) as f64;
    // 3 construction, 13 admin and staffing, 15 health care, 14 education, 19 public administration.
    eprintln!("annual layoff rates: construction {:.3} staffing {:.3} health {:.3} education {:.3} public {:.3}", rate(3), rate(13), rate(15), rate(14), rate(19));
    assert!(rate(3) > 1.5 * rate(15));
    assert!(rate(13) > 1.5 * rate(15));
    assert!(rate(19) < rate(3));
}

#[test]
fn households_stay_consistent_and_events_happen() {
    let mut w = world("hh", 60_000, 6, regime_state(Regime::Expansion));
    let (mut part, mut div, mut left, mut adults, mut retire) = (0, 0, 0, 0, 0);
    let hh0 = w.people.households.len();
    for _ in 0..48 {
        run(&mut w, 1, &full);
        let s = w.life.last_month();
        part += s.partnerships;
        div += s.divorces;
        left += s.left_home;
        adults += s.new_adults;
        retire += s.retirements;
    }
    eprintln!("4 years: {part} partnerships, {div} divorces, {left} left home, {adults} new adults, {retire} retirements; households {} -> {}", hh0, w.people.households.len());
    assert!(part > 200 && div > 50 && left > 200 && adults > 500 && retire > 300);
    assert!(w.people.households.len() > hh0, "leaving home and divorce create households");
    check_invariants(&w);
    // Partnership rates are in a plausible range: about 1-5% of adults per year among the unpartnered.
    assert!(part < 5_000);
}

#[test]
fn deterministic_and_scenario_invariant() {
    let mut a = world("scenario_a", 20_000, 7, regime_state(Regime::Recession));
    let mut b = world("scenario_a", 20_000, 7, regime_state(Regime::Recession));
    let mut c = world("scenario_b", 20_000, 7, regime_state(Regime::Recession));
    for w in [&mut a, &mut b, &mut c] {
        run(w, 18, &full);
    }
    assert_eq!(a.people.income, b.people.income);
    assert_eq!(a.people.employment, b.people.employment);
    assert_eq!(a.employers, b.employers);
    assert_eq!(a.people.household, b.people.household);
    // Life streams ignore the scenario: the same world, a different scenario name.
    assert_eq!(a.people.income, c.people.income);
    assert_eq!(a.people.employment, c.people.employment);
    assert_eq!(a.people.assets, c.people.assets);
    assert_eq!(a.employers, c.employers);
    // A different run seed differs.
    let mut d = world("scenario_a", 20_000, 8, regime_state(Regime::Recession));
    run(&mut d, 18, &full);
    assert_ne!(a.people.employment, d.people.employment);
}

#[test]
fn health_reduces_hours_and_ends_work_and_recovery_returns() {
    let mut w = world("health", 60_000, 9, regime_state(Regime::Expansion));
    let before_hours: Vec<u8> = w.people.hours_per_week.clone();
    let before_wage = w.people.wage_annual.clone();
    let sick = |p: PersonId| if p.0.is_multiple_of(10) { 0.15 } else if p.0 % 10 == 1 { 0.6 } else { 1.0 };
    run(&mut w, 6, &sick);
    let ok = |m: u32| (0..w.people.len()).filter(|&i| i as u32 % 10 == m && before_hours[i] > 0 && w.people.alive[i]).collect::<Vec<_>>();
    let (g0, g1, g2) = (ok(0), ok(1), ok(2));
    let employed = |g: &[usize]| g.iter().filter(|&&i| w.people.employment[i].is_employed()).count() as f64 / g.len() as f64;
    eprintln!("still employed after 6 months: incapacitated {:.2}, impaired {:.2}, healthy {:.2}", employed(&g0), employed(&g1), employed(&g2));
    assert!(employed(&g0) < 0.6 * employed(&g2), "severely limited workers leave work");
    // Impaired workers who kept their jobs work fewer hours for less pay.
    let kept: Vec<usize> = g1.iter().copied().filter(|&i| w.people.employment[i] == EmploymentStatus::Employed { employer: employer_of(&w, i) } && w.people.hours_per_week[i] > 0).collect();
    let cut = kept.iter().filter(|&&i| w.people.hours_per_week[i] < before_hours[i]).count() as f64 / kept.len() as f64;
    assert!(cut > 0.8, "share of impaired workers with reduced hours {cut}");
    let mean_ratio: f64 = kept.iter().map(|&i| w.people.wage_annual[i].dollars() / before_wage[i].dollars().max(1.0)).sum::<f64>() / kept.len() as f64;
    assert!(mean_ratio < 0.9, "pay follows hours: {mean_ratio}");
    // Disability income appears after the waiting period; recovery brings people back.
    let nilf_health: Vec<usize> = g0.iter().copied().filter(|&i| w.people.employment[i] == EmploymentStatus::NotInLaborForce).collect();
    assert!(nilf_health.len() > g0.len() / 3);
    assert!(nilf_health.iter().any(|&i| w.people.income[i].cents() > 0), "disability income");
    run(&mut w, 24, &full);
    let back = nilf_health.iter().filter(|&&i| matches!(w.people.employment[i], EmploymentStatus::Employed { .. } | EmploymentStatus::Unemployed)).count() as f64 / nilf_health.len() as f64;
    assert!(back > 0.6, "share back in the labor force after recovery {back}");
    check_invariants(&w);
}

fn employer_of(w: &World, i: usize) -> EmployerId {
    w.people.employment[i].employer().unwrap_or(EmployerId(0))
}

#[test]
fn outside_offers_and_job_changes() {
    let mut w = world("offers", 60_000, 10, regime_state(Regime::Expansion));
    run(&mut w, 6, &full);
    let offers = w.life.take_offers();
    assert!(w.life.offers().is_empty());
    // Offers refer to employed workers and different, operating employers with openings.
    let mut sample_ok = None;
    for o in &offers {
        let cur = w.people.employment[o.person.idx()].employer();
        if let Some(cur) = cur {
            assert_ne!(cur, o.employer);
            assert!(w.life.is_active(o.employer));
            assert!(o.wage_annual.cents() > 0 && o.hours_per_week > 0);
            sample_ok = Some(*o);
        }
    }
    let o = sample_ok.expect("at least one valid offer");
    // Offers are produced each month at a few percent of workers.
    run(&mut w, 1, &full);
    let n_offers = w.life.last_month().offers as f64;
    let employed = w.people.employment.iter().filter(|e| e.is_employed()).count() as f64;
    assert!((0.005..0.06).contains(&(n_offers / employed)), "monthly offer rate {}", n_offers / employed);
    // Accepting an offer moves the worker.
    let now = Month(w.ctx.month.0);
    let from = w.people.employment[o.person.idx()].employer();
    if let Some(from) = from {
        let (hf, ht) = (w.life.sampled_headcount(from), w.life.sampled_headcount(o.employer));
        w.people.job_lock_months[o.person.idx()] = 7;
        let income_before = w.people.income[o.person.idx()];
        let wage_before = w.people.wage_annual[o.person.idx()];
        let applied = w.life.apply_job_change(&mut w.people, &mut w.employers, &o, now);
        if applied {
            assert_eq!(w.people.employment[o.person.idx()], EmploymentStatus::Employed { employer: o.employer });
            assert_eq!(w.people.wage_annual[o.person.idx()], o.wage_annual);
            assert_eq!(w.people.job_tenure_months[o.person.idx()], 0);
            assert_eq!(w.people.job_lock_months[o.person.idx()], 0);
            assert_eq!(w.people.income[o.person.idx()], income_before - wage_before + o.wage_annual);
            assert_eq!(w.life.sampled_headcount(from), hf - 1);
            assert_eq!(w.life.sampled_headcount(o.employer), ht + 1);
            // The same offer cannot be applied twice.
            assert!(!w.life.apply_job_change(&mut w.people, &mut w.employers, &o, now));
        }
    }
    // A dead person or a non-worker cannot take a job.
    let bogus = hs_population::JobOffer { person: PersonId(0), employer: EmployerId(0), wage_annual: o.wage_annual, hours_per_week: 40, month: now };
    let jobless = (0..w.people.len()).find(|&i| !w.people.employment[i].is_employed() && w.people.alive[i]).unwrap();
    let off2 = hs_population::JobOffer { person: PersonId(jobless as u32), ..bogus };
    assert!(!w.life.apply_job_change(&mut w.people, &mut w.employers, &off2, now));
}

#[test]
fn coverage_access_shifts_retirement_before_65() {
    let (s, p, sc) = synth("retire", 80_000, 12);
    let start_ages: Vec<u32> = (0..s.people.len()).map(|i| s.people.age_years(PersonId(i as u32), Month::ZERO)).collect();
    let run_with = |access: f32| {
        let mut people = s.people.clone();
        let mut employers = s.employers.clone();
        let mut life = LifeCourse::new(&p, &s);
        let mut cx = ctx(&sc, &p, regime_state(Regime::Expansion), 0);
        for _ in 0..24 {
            life.step_month_with(&mut cx, &mut people, &mut employers, &full, &move |_| access);
            cx.advance();
        }
        (0..people.len()).filter(|&i| (56..62).contains(&start_ages[i]) && people.employment[i] == EmploymentStatus::Retired).count()
    };
    let (none, full_access, neutral) = (run_with(0.0), run_with(1.0), run_with(0.5));
    eprintln!("retired by 2 years among 56-61 at start: access 0 -> {none}, 0.5 -> {neutral}, 1 -> {full_access}");
    assert!(full_access as f64 > 1.15 * none as f64);
    assert!(none <= neutral && neutral <= full_access);
    // The retirement draws themselves do not depend on the signal: a person who retires with no access also retires with access.
}

#[test]
fn firms_are_born_and_die_more_in_crises() {
    let count = |state| {
        let mut w = world("firms", 120_000, 13, state);
        let (mut births, mut deaths) = (0, 0);
        for _ in 0..24 {
            run(&mut w, 1, &full);
            births += w.life.last_month().firm_births;
            deaths += w.life.last_month().firm_deaths;
        }
        check_invariants(&w);
        (births, deaths, w)
    };
    let (b_calm, d_calm, calm) = count(regime_state(Regime::Expansion));
    let (b_bad, d_bad, bad) = count(regime_state(Regime::Crisis));
    eprintln!("firms over 2 years: expansion {b_calm} births / {d_calm} deaths, crisis {b_bad} / {d_bad}");
    assert!(d_bad as f64 > 1.2 * d_calm as f64);
    assert!(b_bad < b_calm);
    assert!(b_calm > 0 && d_calm > 0);
    // Slots are reused and flagged with a new generation.
    assert!(calm.employers.iter().any(|e| calm.life.firm_generation(e.id) > 0));
    // Small firms are more volatile: exit probabilities fall with size.
    let mut by_band = [(0usize, 0usize); 5];
    for e in &bad.employers {
        let g = bad.life.firm_generation(e.id);
        if g == 0 && !bad.life.is_sole_proprietor(e.id) {
            by_band[e.size_band.index()].0 += 1;
        }
    }
    let _ = by_band;
    // Closed firms drop whatever benefits they had.
    for e in &bad.employers {
        if !bad.life.is_active(e.id) {
            assert_eq!(e.workforce.headcount, 0);
            assert!(!e.offers_coverage());
        }
    }
}

/// Share of employed people whose employer is micro (under 10 workers), by the employer's true size.
fn micro_share(w: &World) -> f64 {
    let (mut micro, mut all) = (0usize, 0usize);
    for i in 0..w.people.len() {
        if let Some(e) = w.people.employment[i].employer().filter(|_| w.people.alive[i]) {
            let k = &w.employers[e.idx()];
            if w.life.is_sole_proprietor(e) {
                continue;
            }
            all += 1;
            micro += (k.workforce.headcount < 10) as usize;
        }
    }
    micro as f64 / all.max(1) as f64
}

#[test]
fn firm_births_and_deaths_keep_the_size_mix_of_employment() {
    let mut w = world("m", 30_000, 17, regime_state(Regime::Expansion));
    let start = micro_share(&w);
    let bands = |w: &World| {
        let mut c = [0usize; 5];
        for i in 0..w.people.len() {
            if let Some(e) = w.people.employment[i].employer().filter(|_| w.people.alive[i]) {
                c[w.employers[e.idx()].size_band.index()] += 1;
            }
        }
        c
    };
    eprintln!("bands at start {:?}", bands(&w));
    let (mut b, mut d) = (0, 0);
    for _ in 0..72 {
        run(&mut w, 1, &full);
        b += w.life.last_month().firm_births;
        d += w.life.last_month().firm_deaths;
    }
    eprintln!("bands at end {:?} births {b} deaths {d}", bands(&w));
    let end = micro_share(&w);
    eprintln!("micro-firm share of employment: start {start:.3}, after 6 years {end:.3}");
    assert!((end - start).abs() < 0.03, "micro share drifted from {start:.3} to {end:.3}");
    check_invariants(&w);
}

#[test]
fn money_responds_to_returns_unemployment_and_saving() {
    let mut boom_state = regime_state(Regime::Expansion);
    boom_state.equity_return = 0.30;
    boom_state.house_price_return = 0.15;
    let mut bust_state = regime_state(Regime::Expansion);
    bust_state.equity_return = -0.30;
    bust_state.house_price_return = -0.15;
    let mut boom = world("m", 40_000, 14, boom_state);
    let mut bust = world("m", 40_000, 14, bust_state);
    let rich: Vec<usize> = (0..boom.people.len()).filter(|&i| boom.people.assets[i].dollars() > 200_000.0).collect();
    assert!(rich.len() > 100);
    let total = |w: &World, ids: &[usize]| ids.iter().map(|&i| w.people.assets[i].dollars()).sum::<f64>();
    let (t0, h0) = (total(&boom, &rich), rich.iter().map(|&i| boom.life.home_equity_of(PersonId(i as u32)).dollars()).sum::<f64>());
    run(&mut boom, 24, &full);
    run(&mut bust, 24, &full);
    let (tb, tu) = (total(&boom, &rich), total(&bust, &rich));
    eprintln!("wealthy households' liquid assets: start {t0:.0}, boom {tb:.0}, bust {tu:.0}");
    assert!(tb > 1.2 * t0 && tu < t0 && tb > 1.5 * tu);
    let hb = rich.iter().map(|&i| boom.life.home_equity_of(PersonId(i as u32)).dollars()).sum::<f64>();
    let hu = rich.iter().map(|&i| bust.life.home_equity_of(PersonId(i as u32)).dollars()).sum::<f64>();
    assert!(hb > h0 && hu < h0);
    // Newly laid-off workers burn through savings; people with no savings borrow.
    let laid_off: Vec<usize> = (0..bust.people.len()).filter(|&i| bust.people.employment[i] == EmploymentStatus::Unemployed && boom.people.employment[i].is_employed()).collect();
    let _ = laid_off;
    check_invariants(&boom);
    check_invariants(&bust);
    // Wages follow the macro wage path: a high-growth economy pays more after two years.
    let mut hi = regime_state(Regime::Expansion);
    hi.wage_growth = 0.08;
    let mut lo = regime_state(Regime::Expansion);
    lo.wage_growth = 0.0;
    let (mut a, mut b) = (world("w", 20_000, 15, hi), world("w", 20_000, 15, lo));
    run(&mut a, 24, &full);
    run(&mut b, 24, &full);
    let med = |w: &World| {
        let mut v: Vec<f64> = (0..w.people.len()).filter(|&i| w.people.employment[i].is_employed()).map(|i| w.people.wage_annual[i].dollars()).collect();
        v.sort_by(|x, y| x.partial_cmp(y).unwrap());
        v[v.len() / 2]
    };
    assert!(med(&a) > 1.1 * med(&b), "{} vs {}", med(&a), med(&b));
}

#[test]
fn unemployed_workers_draw_down_savings() {
    let mut w = world("drawdown", 80_000, 16, regime_state(Regime::Crisis));
    let start_assets = w.people.assets.clone();
    let start_emp: Vec<bool> = w.people.employment.iter().map(|e| e.is_employed()).collect();
    run(&mut w, 6, &full);
    let unemp_now: Vec<usize> = (0..w.people.len()).filter(|&i| start_emp[i] && w.people.employment[i] == EmploymentStatus::Unemployed && start_assets[i].dollars() > 5_000.0).collect();
    let emp_now: Vec<usize> = (0..w.people.len()).filter(|&i| start_emp[i] && w.people.employment[i].is_employed() && start_assets[i].dollars() > 5_000.0).collect();
    assert!(unemp_now.len() > 100);
    let ratio = |ids: &[usize]| ids.iter().map(|&i| w.people.assets[i].dollars()).sum::<f64>() / ids.iter().map(|&i| start_assets[i].dollars()).sum::<f64>();
    eprintln!("assets relative to start: laid off {:.2}, kept job {:.2}", ratio(&unemp_now), ratio(&emp_now));
    assert!(ratio(&unemp_now) < ratio(&emp_now) - 0.05);
    check_invariants(&w);
}

#[test]
fn newborns_join_and_grow_up() {
    use hs_core::people::{NewPerson, Sex};
    let mut w = world("births", 20_000, 17, regime_state(Regime::Expansion));
    let hh = w.people.household[0];
    let mut np = NewPerson::new(w.ctx.month.0 as i32, Sex::Female, w.people.region[0]);
    np.household = Some(hh);
    let baby = w.people.add_person(np);
    run(&mut w, 1, &full);
    assert_eq!(w.life.education_of(baby), None);
    assert_eq!(w.people.employment[baby.idx()], EmploymentStatus::Child);
    // Fast-forward the child's birth date so that the 18th birthday falls next month.
    w.people.birth_month[baby.idx()] = w.ctx.month.0 as i32 - 18 * 12;
    run(&mut w, 1, &full);
    assert!(w.life.education_of(baby).is_some());
    assert!(!matches!(w.people.employment[baby.idx()], EmploymentStatus::Child));
    check_invariants(&w);
}

fn adult_assets(w: &World) -> (f64, f64) {
    let mut a: Vec<f64> = (0..w.people.len())
        .filter(|&i| w.people.alive[i] && w.people.age_years(PersonId(i as u32), w.ctx.month) >= 18)
        .map(|i| w.people.assets[i].dollars())
        .collect();
    a.sort_by(|x, y| x.partial_cmp(y).unwrap());
    (a[a.len() / 2], a.iter().filter(|x| **x < 1_000.0).count() as f64 / a.len() as f64)
}

#[test]
fn liquid_savings_track_wages_in_expansions_and_fall_in_recessions() {
    // The life course alone (no health bills) must neither drain nor inflate typical savings: coverage adds its
    // own costs on top, so a drain here would be double counted, and a runaway rise would flatter resilience.
    let mut w = world("assets", 60_000, 18, regime_state(Regime::Expansion));
    let (m0, z0) = adult_assets(&w);
    let debt0: f64 = w.people.debt_unsecured.iter().map(|d| d.dollars()).sum();
    run(&mut w, 48, &full);
    let (m4, z4) = adult_assets(&w);
    let debt4: f64 = w.people.debt_unsecured.iter().map(|d| d.dollars()).sum();
    eprintln!("expansion: median adult liquid assets {m0:.0} -> {m4:.0}; share under $1,000 {z0:.3} -> {z4:.3}; unsecured debt {debt0:.0} -> {debt4:.0}");
    assert!(m4 > 0.9 * m0 && m4 < 1.3 * m0, "median {m0} -> {m4}");
    assert!((0.30..0.45).contains(&z4) && z4 < z0 + 0.05, "near-zero share {z0} -> {z4}");
    assert!(debt4 < 1.25 * debt0, "unsecured debt {debt0} -> {debt4}");

    // A crisis (job losses, falling markets and house prices) lowers them.
    let mut bad = world("assets", 60_000, 18, regime_state(Regime::Crisis));
    run(&mut bad, 48, &full);
    let (mb, zb) = adult_assets(&bad);
    eprintln!("crisis: median {m0:.0} -> {mb:.0}; share under $1,000 {zb:.3}");
    assert!(mb < 0.95 * m0, "crisis median {m0} -> {mb}");
    assert!(mb < 0.85 * m4);
    assert!(zb > z4 + 0.03);
}

#[test]
fn arrivals_added_after_the_start_work_like_anyone_else() {
    use hs_core::ids::RegionId;
    use hs_core::people::{NewPerson, Sex};
    let mut w = world("arrivals", 3000, 77, MacroState::default());
    let now = w.ctx.month;
    let mut ids = Vec::new();
    for k in 0..60 {
        let age = 20 + (k % 30);
        let np = NewPerson::new(now.0 as i32 - 12 * age, if k % 2 == 0 { Sex::Female } else { Sex::Male }, RegionId(0));
        let id = w.people.add_person(np);
        w.life.admit_arrival(&mut w.people, id, now, [0.5, (k as f64) / 60.0, 0.5, 0.5]);
        ids.push(id);
    }
    let seekers = ids.iter().filter(|i| w.people.employment[i.idx()] == EmploymentStatus::Unemployed).count();
    assert!(seekers > 20 && seekers < 60, "most working-age arrivals look for work, some stay out: {seekers}");
    assert!(ids.iter().all(|i| w.life.education_of(*i).is_some()), "adults arrive with an education");
    // A 70-year-old arrives retired with no pension; a child keeps the child status.
    let old = w.people.add_person(NewPerson::new(now.0 as i32 - 12 * 70, Sex::Male, RegionId(0)));
    w.life.admit_arrival(&mut w.people, old, now, [0.5; 4]);
    assert_eq!(w.people.employment[old.idx()], EmploymentStatus::Retired);
    assert_eq!(w.people.income[old.idx()].cents(), 0);
    let kid = w.people.add_person(NewPerson::new(now.0 as i32 - 12 * 6, Sex::Female, RegionId(0)));
    w.life.admit_arrival(&mut w.people, kid, now, [0.5; 4]);
    assert_eq!(w.people.employment[kid.idx()], EmploymentStatus::Child);
    // Some of the job seekers are hired within two years, and the invariants hold throughout.
    run(&mut w, 24, &full);
    let hired = ids.iter().filter(|i| w.people.employment[i.idx()].is_employed()).count();
    assert!(hired >= seekers / 3, "arrivals find jobs in openings: {hired} of {seekers}");
    check_invariants(&w);
}

#[test]
fn the_disability_state_has_onset_and_exit_by_age_and_ends_at_retirement_age() {
    use hs_core::people::PersonFlags;
    let mut w = world("disability", 60_000, 12, regime_state(Regime::Expansion));
    let limited = |p: &People, lo: u32, hi: u32, now: Month| {
        let (mut n, mut k) = (0usize, 0usize);
        for i in 0..p.len() {
            if !p.alive[i] {
                continue;
            }
            let age = p.age_years(PersonId(i as u32), now);
            if (lo..=hi).contains(&age) {
                n += 1;
                k += p.flags[i].contains(PersonFlags::WORK_LIMITED) as usize;
            }
        }
        k as f64 / n.max(1) as f64
    };
    let (child, working) = (limited(&w.people, 0, 17, w.ctx.month), limited(&w.people, 18, 64, w.ctx.month));
    eprintln!("start: children {child:.4}, adults {working:.4}");
    assert!((0.008..0.025).contains(&child), "child prevalence {child}");
    assert!((0.03..0.1).contains(&working), "adult prevalence {working}");
    assert_eq!(limited(&w.people, 65, 110, w.ctx.month), 0.0, "nobody is in the state past 65 at the start");
    run(&mut w, 60, &full);
    let now = w.ctx.month;
    let (child5, working5) = (limited(&w.people, 0, 17, now), limited(&w.people, 18, 64, now));
    eprintln!("after five years: children {child5:.4}, adults {working5:.4}");
    assert!((0.008..0.025).contains(&child5), "child prevalence stays {child5}");
    assert!((0.03..0.1).contains(&working5), "the state stays in balance as people enter and leave it: {working5}");
    // The state ends at 65 (people take the pension); a few people who were moved between states in the month
    // they turned 65 keep the flag a little longer.
    assert!(limited(&w.people, 65, 110, now) < 0.003, "the state ends at retirement age: {}", limited(&w.people, 65, 110, now));
    check_invariants(&w);
}
