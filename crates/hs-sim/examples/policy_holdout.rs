//! State comparisons with a common population, economy and seed across policy paths.
use hs_core::policy::PolicyTimeline;
use hs_core::scenario::Scenario;
use hs_sim::{SimOptions, World, default_params_dir, load_params};
use serde::Serialize;
use std::error::Error;
use std::io::{self, Write};

#[derive(Default, Serialize)]
struct SurveyCell {
    people: u64,
    uninsured: u64,
    direct: u64,
    medicaid: u64,
}

#[derive(Serialize)]
struct Observation<'a> {
    state: &'a str,
    path: &'a str,
    seed: u32,
    year: i32,
    month: u32,
    hospital_cost: f64,
    admissions: u64,
    low: SurveyCell,
    middle: SurveyCell,
    older: SurveyCell,
    younger: SurveyCell,
}

fn apply_path(sc: &mut Scenario, path: &str) -> Result<(), Box<dyn Error>> {
    match path {
        "history" => return Ok(()),
        "without-expansion" => { sc.without_medicaid_expansion = true; return Ok(()); }
        "without-credits" | "without-unwinding" => {}
        _ => return Err(format!("unknown path {path}").into()),
    }
    let mut changes = sc.policy.changes().to_vec();
    let mut changed = 0;
    for change in &mut changes {
        if path == "without-credits" {
            changed += usize::from(change.param_overrides.remove("coverage.aca.enhanced_subsidies").is_some());
        } else if let Some(benefits) = change.patch.0.get_mut("benefits").and_then(|v| v.as_table_mut()) {
            if benefits.get("medicaid_continuous_enrollment").and_then(|v| v.as_bool()) == Some(false) {
                benefits.remove("medicaid_continuous_enrollment");
                changed += 1;
            }
        }
    }
    if changed != 1 { return Err(format!("{path} matched {changed} changes").into()); }
    sc.policy = PolicyTimeline::new(sc.policy.initial().clone(), changes)?;
    Ok(())
}

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let [scenario, state, path, seed, people] = args.as_slice() else {
        return Err("expected scenario state policy-path seed initial-people".into());
    };
    let mut sc = Scenario::load(scenario)?;
    sc.historical_state = Some(state.clone());
    sc.population_size = people.parse()?;
    sc.life_history_sample = 0;
    apply_path(&mut sc, path)?;
    sc.validate()?;
    let first = sc.month0_year().ok_or("expected calendar years")?;
    let seed = seed.parse()?;
    let params = load_params(default_params_dir())?;
    let mut world = World::new(&sc, &params, seed, &SimOptions::default())?;
    let mut output = io::BufWriter::new(io::stdout().lock());
    // ACS income is the previous twelve months of each current family member's
    // income. Keep individual histories so marriage and separation move income
    // with the person. Use current income only for unobserved pre-start months.
    let mut income_history: Vec<[f64; 12]> = Vec::new();
    let mut income_sum: Vec<f64> = Vec::new();
    while !world.finished() {
        let now = world.month();
        let prior_cost = world.market.hospital_uncompensated_cost;
        let prior_admissions = world.market.hospital_admissions;
        world.step_month();
        let mut row = Observation {
            state, path, seed, year: first + (now.0 / 12) as i32, month: now.month_of_year() + 1,
            hospital_cost: (world.market.hospital_uncompensated_cost - prior_cost).dollars(),
            admissions: world.market.hospital_admissions - prior_admissions,
            low: Default::default(), middle: Default::default(),
            older: Default::default(), younger: Default::default(),
        };
        let pop = &world.people;
        for (i, income) in pop.income.iter().enumerate() {
            let dollars = income.dollars();
            if i == income_history.len() {
                income_history.push([dollars; 12]);
                income_sum.push(12.0 * dollars);
            }
            let slot = &mut income_history[i][now.month_of_year() as usize];
            income_sum[i] += dollars - *slot;
            *slot = dollars;
        }
        for id in pop.alive_ids() {
            let age = pop.age_years(id, now);
            if !(19..=64).contains(&age) { continue; }
            let h = pop.household[id.idx()];
            let size = pop.living_members(h).count();
            let last_year = pop.living_members(h).map(|id| income_sum[id.idx()] / 12.0).sum::<f64>();
            let ratio = last_year.max(0.0) / world.market.coverage.fpl(size);
            let pov = (100.0 * ratio).round() as u32;
            let cell = match (pov, age) {
                (0..=137, _) => &mut row.low,
                (250..=399, _) => &mut row.middle,
                (401..=500, 50..=64) => &mut row.older,
                (401..=500, 26..=39) => &mut row.younger,
                _ => continue,
            };
            let (insured, direct, medicaid) = hs_market::extras::survey_coverage(&world.market, pop, id, now);
            cell.people += 1;
            cell.uninsured += u64::from(!insured);
            cell.direct += u64::from(direct);
            cell.medicaid += u64::from(medicaid);
        }
        serde_json::to_writer(&mut output, &row)?;
        writeln!(output)?;
    }
    Ok(())
}
