//! State comparisons with a common population, economy and seed across policy paths.
use hs_core::policy::PolicyTimeline;
use hs_core::scenario::Scenario;
use hs_sim::{SimOptions, World, default_params_dir, load_params};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::io::{self, Write};

#[derive(Default, Serialize)]
struct SurveyCell {
    people: u64,
    uninsured: u64,
    direct: u64,
    medicaid: u64,
}

impl SurveyCell {
    fn record(&mut self, c: &hs_market::extras::Covers) {
        self.people += 1;
        self.uninsured += u64::from(!c.insured());
        self.direct += u64::from(c.direct);
        self.medicaid += u64::from(c.medicaid);
    }
}

#[derive(Default, Serialize)]
struct DecemberSurvey {
    early: SurveyCell,
    non: SurveyCell,
    low: SurveyCell,
    middle: SurveyCell,
    older: SurveyCell,
    younger: SurveyCell,
}

impl DecemberSurvey {
    fn record(&mut self, age: u32, ratio: f64, early: Option<bool>, sources: &hs_market::extras::Covers) {
        if ratio < 1.38 {
            self.low.record(sources);
            match early {
                Some(true) => self.early.record(sources),
                Some(false) => self.non.record(sources),
                None => {}
            }
        } else if (2.50..4.00).contains(&ratio) {
            self.middle.record(sources);
        } else if (4.01..=5.00).contains(&ratio) {
            if (50..=64).contains(&age) { self.older.record(sources); }
            if (26..=39).contains(&age) { self.younger.record(sources); }
        }
    }
}

fn year_end_thresholds() -> BTreeMap<(i32, usize, bool), Vec<f64>> {
    include_str!("../../../data/population/census_annual_thresholds.csv").lines().skip(1).map(|row| {
        let mut fields = row.split(',');
        let key = (fields.next().unwrap().parse().unwrap(), fields.next().unwrap().parse().unwrap(), fields.next() == Some("1"));
        (key, fields.take_while(|v| !v.is_empty()).map(|v| v.parse().unwrap()).collect())
    }).collect()
}

#[derive(Serialize)]
struct CarrierBooks {
    id: u32,
    name: String,
    founded: u32,
    status: hs_core::enterprise::EnterpriseStatus,
    capital: f64,
    premiums_ytd: f64,
    claims_ytd: f64,
    admin_ytd: f64,
    transfers_ytd: f64,
    reinsurance_net_ytd: f64,
    group_plans: usize,
    group_members: u32,
    group_premiums_ytd: f64,
    group_claims_ytd: f64,
}

fn carrier_books(world: &World, now: hs_core::units::Month) -> Vec<CarrierBooks> {
    let coverage = &world.market.coverage;
    coverage.bearers().iter().filter_map(|(&id, b)| {
        let firm = world.market.ents.get(id);
        if let hs_core::enterprise::EnterpriseStatus::Exited { month, .. } = firm.status && month < now {
            return None;
        }
        let group: Vec<_> = b.products.iter().map(|pid| &coverage.products()[pid.idx()])
            .filter(|p| p.segment == hs_coverage::product::Segment::Group).collect();
        Some(CarrierBooks {
            id: id.0, name: firm.model.name.clone(), founded: firm.founded.0, status: firm.status, capital: firm.capital.dollars(),
            premiums_ytd: b.premium_ytd.dollars(), claims_ytd: b.claims_ytd.dollars(), admin_ytd: b.admin_ytd.dollars(),
            transfers_ytd: (b.risk_transfer_ytd + b.csr_received_ytd).dollars(),
            reinsurance_net_ytd: (b.reins_recovered_ytd - b.reins_paid_ytd).dollars(),
            group_plans: group.iter().filter(|p| p.active).count(), group_members: group.iter().map(|p| p.members).sum(),
            group_premiums_ytd: group.iter().map(|p| p.exp.premium).sum(), group_claims_ytd: group.iter().map(|p| p.exp.claims).sum(),
        })
    }).collect()
}

#[derive(Serialize)]
struct IndividualMarket {
    medical_sellers: usize,
    exchange_sellers_by_region: Vec<usize>,
    exchange_members: u64,
    off_exchange_members: u64,
}

fn individual_market(world: &World, regions: usize) -> IndividualMarket {
    use hs_coverage::product::{Owner, ProductKind, Segment, exchange_medical};
    let coverage = &world.market.coverage;
    let mut sellers = BTreeSet::new();
    let mut by_region = vec![BTreeSet::new(); regions];
    let (mut exchange_members, mut off_exchange_members) = (0, 0);
    for plan in coverage.products().iter().filter(|p| p.active && p.segment == Segment::Individual
        && (exchange_medical(p.kind) || p.kind == ProductKind::Catastrophic)) {
        let Owner::Bearer(b) = plan.owner else { continue; };
        sellers.insert(b);
        if coverage.exchange_open() && plan.on_exchange {
            exchange_members += u64::from(plan.members);
            for (region, active) in by_region.iter_mut().enumerate() {
                if plan.sold_in_region(region) { active.insert(b); }
            }
        } else {
            off_exchange_members += u64::from(plan.members);
        }
    }
    IndividualMarket { medical_sellers: sellers.len(), exchange_sellers_by_region: by_region.iter().map(BTreeSet::len).collect(),
        exchange_members, off_exchange_members }
}

#[derive(Serialize)]
struct HospitalFiling {
    id: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    opening_facility: Option<u32>,
    system_id: Option<u32>,
    ownership: hs_delivery::Ownership,
    cash: i64,
    patient_revenue: i64,
    subsidy_received: i64,
    gross_charges: i64,
    operating_expense: i64,
    labor: i64,
    nonlabor: i64,
    capital: i64,
    interest: i64,
    admin: i64,
    contracting: i64,
    charity: i64,
    bad_debt: i64,
    admissions: u64,
}

fn hospital_filings(world: &World) -> Vec<HospitalFiling> {
    world.market.delivery.providers_iter().filter(|p| p.ptype.is_hospital()).map(|p| {
        let b = &p.books;
        HospitalFiling { id: p.id.0, opening_facility: p.opening_facility,
            system_id: p.system.map(|s| s.0), ownership: p.ownership, cash: world.market.ents.get(p.id).capital.cents(),
            patient_revenue: b.revenue.cents(), subsidy_received: p.operating_support_month.cents(),
            gross_charges: b.gross_charges.cents(), operating_expense: b.costs().cents(),
            labor: b.labor.cents(), nonlabor: b.nonlabor.cents(), capital: b.capital.cents(),
            interest: b.interest.cents(), admin: b.admin.cents(), contracting: b.contracting.cents(),
            charity: b.charity.cents(), bad_debt: b.bad_debt.cents(), admissions: b.admissions }
    }).collect()
}

#[derive(Default, Serialize)]
struct Administrative {
    exchange_lives: u64,
    exchange_assisted_lives: u64,
    exchange_gross_cents: i64,
    exchange_credit_cents: i64,
    medicaid_lives: u64,
    medicaid_first_observed_entries: u64,
    medicaid_repeat_entries: u64,
    medicaid_living_exits: u64,
    medicaid_county_waiver_only: u64,
    medicaid_deaths: u64,
    low_income_adults: u64,
    low_income_uninsured: u64,
    low_income_noninstitutional_group: u64,
    uninsured_noninstitutional_group: u64,
}

/// Compare consecutive observed month-end rolls, including deaths and births.
#[derive(Default)]
struct MedicaidRolls {
    previous: Vec<bool>,
    ever_covered: Vec<bool>,
    initialized: bool,
}

impl MedicaidRolls {
    fn record(&mut self, world: &World, now: hs_core::units::Month, county_waivers: bool, row: &mut Administrative) {
        let people = &world.people;
        self.previous.resize(people.len(), false);
        self.ever_covered.resize(people.len(), false);
        for id in people.ids() {
            let i = id.idx();
            let alive = people.is_alive(id);
            let enrolled = alive && hs_market::extras::survey_sources(&world.market, people, id, now).medicaid;
            row.medicaid_lives += u64::from(enrolled);
            if enrolled && county_waivers && world.market.coverage.eligible_only_under_county_waiver(people, id, now) {
                row.medicaid_county_waiver_only += 1;
            }
            if self.initialized && enrolled != self.previous[i] {
                if enrolled {
                    if self.ever_covered[i] { row.medicaid_repeat_entries += 1; }
                    else { row.medicaid_first_observed_entries += 1; }
                } else if alive {
                    row.medicaid_living_exits += 1;
                } else {
                    row.medicaid_deaths += 1;
                }
            }
            self.ever_covered[i] |= enrolled;
            self.previous[i] = enrolled;
        }
        self.initialized = true;
    }
}

#[derive(Serialize)]
struct Observation<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    administrative: Option<Administrative>,
    #[serde(skip_serializing_if = "Option::is_none")]
    december_survey: Option<DecemberSurvey>,
    #[serde(skip_serializing_if = "Option::is_none")]
    carrier_books: Option<Vec<CarrierBooks>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    individual_market: Option<IndividualMarket>,
    state: &'a str,
    path: &'a str,
    seed: u32,
    initial_people: u32,
    year: i32,
    month: u32,
    hospital_cost: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    hospital_all_payer_cost: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    hospital_filings: Option<Vec<HospitalFiling>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    hospital_books_reset: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    county: Option<&'a str>,
    admissions: u64,
    benchmark_premium_age_27: f64,
    csr_reimbursed: f64,
    employer_plus_one: u64,
    self_funded_plus_one: u64,
    // Firm size (<50, 50–999, 1000+) by whether a carrier sells group coverage in the employer's region.
    // The two counts are enrolled employees and employees on the employer's own risk.
    employer_market: [[[u64; 2]; 2]; 3],
    low: SurveyCell,
    middle: SurveyCell,
    older: SurveyCell,
    younger: SurveyCell,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    low_income_cells: Vec<[u64; 7]>,
}

fn apply_path(sc: &mut Scenario, path: &str) -> Result<(), Box<dyn Error>> {
    if matches!(path, "never-fund-csr" | "continue-csr") {
        let mut initial = sc.policy.initial().clone();
        let mut changes = sc.policy.changes().to_vec();
        if path == "never-fund-csr" { initial.benefits.reimburse_exchange_cost_sharing = false; }
        let mut found = false;
        for change in &mut changes {
            if let Some(benefits) = change.patch.0.get_mut("benefits").and_then(|v| v.as_table_mut())
                && (path == "never-fund-csr" || benefits.get("reimburse_exchange_cost_sharing").and_then(|v| v.as_bool()) == Some(false))
            {
                found |= benefits.remove("reimburse_exchange_cost_sharing").is_some();
            }
        }
        if !found { return Err(format!("no CSR funding event in {path}").into()); }
        sc.policy = PolicyTimeline::new(initial, changes)?;
        return Ok(());
    }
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

// Census ACS Subject Definitions, Appendix A, 1982 base thresholds.
// The survey adjustment is the mean CPI-U for the preceding twelve months.
fn poverty_base(size: usize, children: usize, head_age: u32) -> f64 {
    let row: &[u32] = match (size, head_age >= 65) {
        (1, false) => &[5019], (1, true) => &[4626],
        (2, false) => &[6460, 6649], (2, true) => &[5831, 6624],
        (3, _) => &[7546, 7765, 7772], (4, _) => &[9950, 10113, 9783, 9817],
        (5, _) => &[11999, 12174, 11801, 11512, 11336],
        (6, _) => &[13801, 13856, 13570, 13297, 12890, 12649],
        (7, _) => &[15880, 15979, 15637, 15399, 14955, 14437, 13869],
        (8, _) => &[17760, 17917, 17595, 17312, 16911, 16402, 15872, 15738],
        _ => &[21364, 21468, 21182, 20943, 20549, 20008, 19518, 19397, 18649],
    };
    f64::from(row[children.min(row.len()-1)])
}

/// Related residents share Census poverty status. Unrelated residents and secondary
/// families at the same address have their own twelve-month income history.
fn count_county_uninsured(world: &World, now: hs_core::units::Month, factor: f64, incomes: &[f64], row: &mut Administrative) {
    use hs_core::people::PersonFlags;
    let people = &world.people;
    for h in people.households.ids() {
        let mut pending: Vec<_> = people.living_members(h).collect();
        while let Some(first) = pending.pop() {
            let mut family = vec![first];
            let mut next = 0;
            while next < family.len() {
                let relative = family[next];
                pending.retain(|&p| {
                    if people.related(relative, p) { family.push(p); false } else { true }
                });
                next += 1;
            }
            let head = if family.contains(&people.household_head(h)) { people.household_head(h) }
                else { *family.iter().min_by_key(|id| (people.birth_month[id.idx()], id.0)).unwrap() };
            let children = family.iter().filter(|&&p| people.age_years(p, now) < 18).count();
            let threshold = (poverty_base(family.len(), children, people.age_years(head, now)) * factor).round();
            let income = family.iter().map(|p| incomes[p.idx()] / 12.0).sum::<f64>();
            if income.max(0.0) > 1.38 * threshold { continue; }
            for id in family {
                let flags = people.flags[id.idx()];
                if !(18..=64).contains(&people.age_years(id, now)) || flags.contains(PersonFlags::OPENING_INSTITUTION) { continue; }
                let uninsured = !hs_market::extras::survey_sources(&world.market, people, id, now).insured();
                row.low_income_adults += 1;
                row.low_income_uninsured += u64::from(uninsured);
                if flags.contains(PersonFlags::OPENING_OTHER_GROUP_QUARTERS) {
                    row.low_income_noninstitutional_group += 1;
                    row.uninsured_noninstitutional_group += u64::from(uninsured);
                }
            }
        }
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let [scenario, state, path, seed, people, macro_path @ ..] = args.as_slice() else {
        return Err("expected scenario state policy-path seed initial-people [macro-path]".into());
    };
    let mut sc = Scenario::load(scenario)?;
    match (macro_path, &mut sc.macro_spec.mode) {
        ([], _) => {}
        ([file], hs_core::macroecon::MacroMode::Historical { path, .. }) => path.clone_from(file),
        _ => return Err("a single macro-path override requires historical mode".into()),
    }
    sc.historical_state = (state != "US").then(|| state.clone());
    sc.historical_county = std::env::var("HEALTHSIM_HISTORICAL_COUNTY").ok().or(sc.historical_county);
    sc.population_size = people.parse()?;
    sc.life_history_sample = 0;
    apply_path(&mut sc, path)?;
    sc.validate()?;
    let first = sc.month0_year().ok_or("expected calendar years")?;
    let baseline = std::env::var("HEALTHSIM_BASELINE_YEAR").ok().map(|s| s.parse::<i32>()).transpose()?;
    let administrative = std::env::var_os("HEALTHSIM_ADMINISTRATIVE").is_some();
    let audit_carriers = std::env::var_os("HEALTHSIM_CARRIER_BOOKS").is_some();
    let thresholds = std::env::var_os("HEALTHSIM_DECEMBER_SURVEY").map(|_| year_end_thresholds());
    let regions = usize::from(hs_sim::world::effective_regions(&sc));
    let seed = seed.parse()?;
    let params = load_params(default_params_dir())?;
    let mut world = World::new(&sc, &params, seed, &SimOptions::default())?;
    let mut output = io::BufWriter::new(io::stdout().lock());
    let mut inflation = std::collections::BTreeMap::new();
    for row in include_str!("../../../data/population/acs_poverty_factors.csv").lines().skip(1) {
        let mut fields = row.split(',');
        let year: i32 = fields.next().unwrap().parse()?;
        let factors: Vec<f64> = fields.map(str::parse).collect::<Result<_, _>>()?;
        inflation.insert(year, factors);
    }
    // ACS income is the previous twelve months of each current family member's
    // income. Keep individual histories so marriage and separation move income
    // with the person. Use current income only for unobserved pre-start months.
    let mut income_history: Vec<[f64; 12]> = Vec::new();
    let mut income_sum: Vec<f64> = Vec::new();
    let mut medicaid_rolls = MedicaidRolls::default();
    while !world.finished() {
        let now = world.month();
        let year = first + (now.0 / 12) as i32;
        if baseline.is_some_and(|end| year > end) { break; }
        let prior_cost = world.market.hospital_uncompensated_cost;
        let prior_all_payer = world.market.hospital_all_payer_uncompensated_cost;
        let prior_admissions = world.market.hospital_admissions;
        let prior_csr = world.market.coverage.ledger().csr_reimbursements;
        let hospital_books_reset = sc.historical_county.as_ref().map(|_| world.ctx.is_annual_month() && now.0 >= 12);
        world.step_month();
        let mut row = Observation {
            administrative: administrative.then(|| {
                let paid = world.market.coverage.paid_exchange();
                Administrative { exchange_lives: paid.lives, exchange_assisted_lives: paid.assisted_lives,
                    exchange_gross_cents: paid.gross.cents(), exchange_credit_cents: paid.credits.cents(), ..Default::default() }
            }),
            december_survey: (now.month_of_year() == 11 && thresholds.as_ref().is_some_and(|t| t.contains_key(&(year, 1, false))))
                .then(DecemberSurvey::default),
            carrier_books: audit_carriers.then(|| carrier_books(&world, now)),
            individual_market: thresholds.as_ref().map(|_| individual_market(&world, regions)),
            state, path, seed, initial_people: sc.population_size, year, month: now.month_of_year() + 1,
            hospital_cost: (world.market.hospital_uncompensated_cost - prior_cost).dollars(),
            hospital_all_payer_cost: sc.historical_county.as_ref().map(|_| (world.market.hospital_all_payer_uncompensated_cost - prior_all_payer).dollars()),
            hospital_filings: sc.historical_county.as_ref().map(|_| hospital_filings(&world)),
            hospital_books_reset,
            county: sc.historical_county.as_deref(),
            admissions: world.market.hospital_admissions - prior_admissions,
            benchmark_premium_age_27: world.market.coverage.benchmark_premium_monthly(27),
            csr_reimbursed: (world.market.coverage.ledger().csr_reimbursements - prior_csr).dollars(),
            employer_plus_one: 0, self_funded_plus_one: 0, employer_market: Default::default(),
            low: Default::default(), middle: Default::default(),
            older: Default::default(), younger: Default::default(),
            low_income_cells: if Some(year) == baseline { vec![[0; 7]; 36] } else { Vec::new() },
        };
        let pop = &world.people;
        for (i, income) in pop.income.iter().enumerate() {
            let dollars = income.dollars();
            if i == income_history.len() {
                income_history.push([dollars; 12]);
                income_sum.push(12.0 * dollars);
            }
        }
        let factor = inflation.get(&row.year).ok_or("missing survey poverty factor")?[now.month_of_year() as usize];
        let coverage = &world.market.coverage;
        let mut carrier_regions = std::collections::BTreeSet::new();
        for p in coverage.products() {
            if p.active && p.segment == hs_coverage::product::Segment::Group
                && let hs_coverage::product::Owner::Bearer(carrier) = p.owner
                && world.market.ents.get(carrier).is_active()
            {
                carrier_regions.extend(p.sold_in.iter().enumerate().filter_map(|(region, &sold)| sold.then_some(region)));
            }
        }
        if let Some(admin) = &mut row.administrative {
            medicaid_rolls.record(&world, now, sc.historical_county.is_some(), admin);
            if sc.historical_county.is_some() {
                count_county_uninsured(&world, now, factor, &income_sum, admin);
            }
        }
        for id in pop.alive_ids() {
            let flow = coverage.premium_flow(id);
            if let hs_coverage::state::Source::Employer(employer) = coverage.source_of(id)
                && pop.employer(id) == Some(employer)
                && let Some(firm) = world.market.employers.get(employer.idx())
                && firm.sector != hs_core::employer::Sector::Public && flow.lives == 2
                && let Some(pid) = flow.product
                && coverage.products()[pid.idx()].segment == hs_coverage::product::Segment::Group
                && pop.active_holdings(id, now).any(|h| h.product == pid)
            {
                row.employer_plus_one += 1;
                let funded = u64::from(coverage.products()[pid.idx()].owner == hs_coverage::product::Owner::SelfFunded);
                row.self_funded_plus_one += funded;
                let size = usize::from(firm.workforce.headcount >= 50) + usize::from(firm.workforce.headcount >= 1000);
                let region = firm.regions.first().map_or(0, |r| r.idx());
                let cell = &mut row.employer_market[size][usize::from(carrier_regions.contains(&region))];
                cell[0] += 1;
                cell[1] += funded;
            }
            let age = pop.age_years(id, now);
            if !(19..=64).contains(&age) { continue; }
            let h = pop.household[id.idx()];
            let size = pop.living_members(h).count();
            let last_year = pop.living_members(h).map(|id| income_sum[id.idx()] / 12.0).sum::<f64>();
            let children = pop.living_members(h).filter(|&m| pop.age_years(m, now) < 18).count();
            let head_age = pop.age_years(pop.household_head(h), now);
            if let Some(interview) = row.december_survey.as_mut() {
                // Include this December, replacing the preceding December in the rolling sum.
                let calendar_income = pop.living_members(h).map(|member| {
                    let i = member.idx();
                    (income_sum[i] + pop.income[i].dollars() - income_history[i][11]) / 12.0
                }).sum::<f64>();
                let limits = &thresholds.as_ref().unwrap()[&(year, size.clamp(1, 9), size <= 2 && head_age >= 65)];
                let annual = limits[children.min(limits.len() - 1)];
                // Match the three-decimal precision of the published SIPP income ratio.
                let ratio = (1000.0 * calendar_income.max(0.0) / annual).round() / 1000.0;
                let sources = hs_market::extras::survey_sources(&world.market, pop, id, now);
                interview.record(age, ratio, coverage.aca_expansion_cohort(pop.households.residence(h)), &sources);
            }
            let ratio = last_year.max(0.0) / (poverty_base(size, children, head_age) * factor).round();
            let pov = (100.0 * ratio).round() as u32;
            let cell = match (pov, age) {
                (0..=137, _) => &mut row.low,
                (250..=399, _) => &mut row.middle,
                (401..=500, 50..=64) => &mut row.older,
                (401..=500, 26..=39) => &mut row.younger,
                _ => continue,
            };
            let coverage = hs_market::extras::survey_sources(&world.market, pop, id, now);
            cell.record(&coverage);
            if pov < 138 && !row.low_income_cells.is_empty() {
                let age_band = usize::from(age >= 26) + usize::from(age >= 50);
                let poverty_band = usize::from(pov >= 50) + usize::from(pov >= 100);
                let employed = pop.employment[id.idx()].is_employed();
                let group = ((age_band * 3 + poverty_band) * 2 + usize::from(children > 0)) * 2 + usize::from(employed);
                let eligible = world.market.coverage.medicaid_eligibility(pop, id, now).0;
                let counts = [true, !coverage.insured(), coverage.medicaid, coverage.employer, coverage.direct, coverage.medicare, eligible];
                for (value, flag) in row.low_income_cells[group].iter_mut().zip(counts) { *value += u64::from(flag); }
            }
        }
        for (i, income) in pop.income.iter().enumerate() {
            let slot = &mut income_history[i][now.month_of_year() as usize];
            income_sum[i] += income.dollars() - *slot;
            *slot = income.dollars();
        }
        serde_json::to_writer(&mut output, &row)?;
        writeln!(output)?;
    }
    Ok(())
}
