//! Output schema: what a run produces and the UI and analysis consume.
//!
//! * [`RunResult`]: everything from one run of one scenario (JSON via serde;
//!   the layout is columnar-friendly so Parquet export can be added later).
//! * [`YearMetrics`]: one row per measured year.
//! * [`GroupMetrics`]: the "left behind" view, by group.
//! * [`LifeHistory`]: event lists for sampled people.
//! * [`MarketHistory`]: product, firm and provider events and price paths.
//! * [`Aggregate`] and [`PairedDifference`]: across-run summaries and
//!   scenario A minus scenario B for the same seeds.
//!
//! Years in [`RunResult::years`] are **measured years only** (warm-up is
//! excluded) and numbered from 0. Money is cents; rates are fractions.

use crate::care::{AdminCosts, CareNeed, CareResult, PayerSplit, ServiceLine, Urgency};
use crate::contract::ProductSpec;
use crate::error::{Error, Result};
use crate::macroecon::{MacroState, Regime};
use crate::employer::{Employer, SizeBand};
use crate::enterprise::{BusinessModel, CapabilityKind};
use crate::ids::{EnterpriseId, FirmId, PersonId, ProductId, ProviderId};
use crate::people::{EsiStatus, People, PersonFlags, Sex};
use crate::sink::{YearSnapshot, keys};
use crate::units::{Money, Month};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

// ---------------------------------------------------------------------------
// Per-year metrics
// ---------------------------------------------------------------------------

/// All headline numbers for one measured year.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct YearMetrics {
    /// Measured year, 0-based (warm-up excluded).
    pub year: u32,
    /// Living people at year end.
    pub population: u64,
    /// Care episodes (needs) raised in the year.
    pub care_episodes: u64,
    /// Total price of care delivered (cents).
    pub spending_total: Money,
    /// Who paid it.
    pub spending_by_payer: PayerSplit,
    /// Premiums collected by private insurers and public premium revenue (cents).
    pub premiums_collected: Money,
    /// `spending_total / population` (cents).
    pub spending_per_capita: Money,
    /// Living people without coverage at year end.
    pub uninsured_count: u64,
    /// `uninsured_count / population`.
    pub uninsured_rate: f64,
    /// Insured people whose coverage is inadequate (market crate defines:
    /// out-of-pocket exposure above a share of income); a year-end gauge.
    pub underinsured_count: u64,
    /// `underinsured_count / population`.
    pub underinsured_rate: f64,
    /// Needs that went entirely unmet, by urgency in [`Urgency::ALL`] order.
    pub forgone_by_urgency: [u64; Urgency::COUNT],
    /// Needs met later than their deferrable window.
    pub delayed_care_episodes: u64,
    /// Deaths from all causes in the year.
    pub deaths_total: u64,
    /// Expected deaths attributable to forgone or delayed care (fractional: sum of
    /// attributable hazard, a model-based estimate).
    pub deaths_attributable_to_forgone_care: f64,
    /// Disability-adjusted life years lost in the year (years of life lost + years lived with disability).
    pub dalys_lost: f64,
    /// Bankruptcy filings attributed to medical debt.
    pub medical_bankruptcies: u64,
    /// Medical debt outstanding at year end (cents).
    pub medical_debt_outstanding: Money,
    /// Spending by charities and charity care (cents).
    pub charity_spending: Money,
    /// Money raised through crowdfunding (cents).
    pub crowdfunding_raised: Money,
    /// Price index per service line in [`ServiceLine::ALL`] order, 1.0 at the
    /// start of the measured period.
    pub price_index: Vec<f64>,
    /// Active providers at year end.
    pub provider_count: u64,
    /// Active product firms at year end.
    pub firm_count: u64,
    /// Products on the market at year end.
    pub product_count: u64,
    /// Administrative cost, **in addition to** `spending_total`, by who bears it.
    pub admin_costs: AdminCosts,
    /// `admin_costs.total() / (spending_total + admin_costs.total())`.
    pub admin_share: f64,
    /// Mean total queue wait in days of delivered care, per service line in
    /// [`ServiceLine::ALL`] order (0 where nothing was delivered). Counts `queue_wait_days`
    /// plus 30 days per month of `delay_months`.
    pub mean_wait_days_by_service: Vec<f64>,
    /// Sum of wait days per service line (accumulator behind the mean).
    #[serde(default)]
    pub wait_days_sum: Vec<f64>,
    /// Delivered episodes per service line (accumulator behind the mean).
    #[serde(default)]
    pub wait_episodes: Vec<u64>,
    /// Share of employers offering coverage, by [`SizeBand`] in `SizeBand::ALL` order.
    pub esi_offer_rate_by_size: [f64; SizeBand::COUNT],
    /// Share of employed workers who are offered ESI.
    pub esi_worker_offer_rate: f64,
    /// Share of offered workers enrolled (as policyholders).
    pub esi_takeup_rate: f64,
    /// Share of coverage-offering employers that self-fund.
    pub self_funded_share: f64,
    /// Share of covered workers (enrolled in their employer's plan) whose employer self-funds; KFF counts workers, not firms.
    #[serde(default)]
    pub self_funded_worker_share: f64,
    /// Employer health spending per enrolled worker (cents); employers' year-to-date cost over enrollees.
    pub employer_spend_per_enrollee: Money,
    /// Premium contributions paid by workers (cents).
    pub worker_premium_contributions: Money,
    /// The market crate's estimate of the share of premium increases passed to wages, `0..=1`.
    pub wage_pass_through_estimate: f64,
    /// Workers who declined better-paying moves because of coverage, during the year.
    pub job_lock_declined_moves: u64,
    /// Workers at year end with a positive job-lock counter.
    pub job_lock_workers: u64,
    /// People on COBRA at year end.
    pub cobra_enrollees: u64,
    /// Employers that dropped coverage during the year.
    pub employers_dropping_coverage: u64,
    /// Months of the year spent in each [`Regime`], in [`Regime::ALL`] order (so charts can shade recessions).
    pub regime_months: [u32; Regime::COUNT],
    /// Average unemployment rate over the year (macro context, exogenous).
    pub avg_unemployment_rate: f64,
    /// Average CPI inflation over the year (annualised fraction).
    pub avg_cpi_inflation: f64,
    /// Average policy rate over the year (annualised fraction).
    pub avg_policy_rate: f64,
    /// Average baseline medical price inflation over the year.
    pub avg_medical_price_inflation: f64,
    /// Sums behind the macro averages (unemployment, cpi, policy rate, medical inflation).
    #[serde(default)]
    pub macro_sums: [f64; 4],
    /// Wages paid to all employees (cents).
    pub wages_total: Money,
    /// Employer spending on employee health benefits (cents), for the wage-premium tradeoff.
    pub employer_health_cost_total: Money,
    /// Government health spending (cents).
    pub government_spending: Money,
    /// Taxes collected for health (cents).
    pub health_taxes: Money,
    /// Further yearly measures computed from the state at year end (coverage by source, uninsured by age and
    /// income, spending by program, spending concentration, ESI and marketplace detail, death rates by age).
    /// Keys are listed in `hs-sim`'s `extras` module; they appear in `scalars()` as `extra.<key>`.
    #[serde(default)]
    pub extras: BTreeMap<String, f64>,
}

impl YearMetrics {
    /// An empty record for measured year `year`.
    pub fn new(year: u32) -> Self {
        YearMetrics {
            year,
            population: 0,
            care_episodes: 0,
            spending_total: Money::ZERO,
            spending_by_payer: PayerSplit::ZERO,
            premiums_collected: Money::ZERO,
            spending_per_capita: Money::ZERO,
            uninsured_count: 0,
            uninsured_rate: 0.0,
            underinsured_count: 0,
            underinsured_rate: 0.0,
            forgone_by_urgency: [0; Urgency::COUNT],
            delayed_care_episodes: 0,
            deaths_total: 0,
            deaths_attributable_to_forgone_care: 0.0,
            dalys_lost: 0.0,
            medical_bankruptcies: 0,
            medical_debt_outstanding: Money::ZERO,
            charity_spending: Money::ZERO,
            crowdfunding_raised: Money::ZERO,
            price_index: vec![1.0; ServiceLine::COUNT],
            provider_count: 0,
            firm_count: 0,
            product_count: 0,
            admin_costs: AdminCosts::ZERO,
            admin_share: 0.0,
            mean_wait_days_by_service: vec![0.0; ServiceLine::COUNT],
            wait_days_sum: vec![0.0; ServiceLine::COUNT],
            wait_episodes: vec![0; ServiceLine::COUNT],
            esi_offer_rate_by_size: [0.0; SizeBand::COUNT],
            esi_worker_offer_rate: 0.0,
            esi_takeup_rate: 0.0,
            self_funded_share: 0.0,
            self_funded_worker_share: 0.0,
            employer_spend_per_enrollee: Money::ZERO,
            worker_premium_contributions: Money::ZERO,
            wage_pass_through_estimate: 0.0,
            job_lock_declined_moves: 0,
            job_lock_workers: 0,
            cobra_enrollees: 0,
            employers_dropping_coverage: 0,
            regime_months: [0; Regime::COUNT],
            avg_unemployment_rate: 0.0,
            avg_cpi_inflation: 0.0,
            avg_policy_rate: 0.0,
            avg_medical_price_inflation: 0.0,
            macro_sums: [0.0; 4],
            wages_total: Money::ZERO,
            employer_health_cost_total: Money::ZERO,
            government_spending: Money::ZERO,
            health_taxes: Money::ZERO,
            extras: BTreeMap::new(),
        }
    }

    /// Accumulate the macro state of one month (call every month of the year).
    pub fn observe_macro(&mut self, s: &MacroState) {
        self.regime_months[s.regime.index()] += 1;
        self.macro_sums[0] += s.unemployment_rate;
        self.macro_sums[1] += s.cpi_inflation;
        self.macro_sums[2] += s.policy_rate;
        self.macro_sums[3] += s.medical_price_inflation;
    }

    /// Accumulate one need and its result (call every month for every pair).
    pub fn observe_care(&mut self, need: &CareNeed, result: &CareResult) {
        self.care_episodes += 1;
        self.spending_total += result.price_paid_total;
        self.spending_by_payer += result.payer_split;
        self.admin_costs += result.admin_cost;
        if result.received {
            let i = need.service.index();
            self.wait_days_sum[i] += result.queue_wait_days as f64 + 30.0 * result.delay_months as f64;
            self.wait_episodes[i] += 1;
        }
        if !result.received {
            self.forgone_by_urgency[need.urgency.index()] += 1;
        } else if result.is_delayed(need) {
            self.delayed_care_episodes += 1;
        }
    }

    /// Record year-end population-based quantities: living population,
    /// uninsured count at `now` (the last month of the year) and medical debt.
    pub fn observe_people(&mut self, people: &People, now: Month) {
        let mut pop = 0u64;
        let mut unins = 0u64;
        let mut debt = Money::ZERO;
        for p in people.alive_ids() {
            pop += 1;
            if !people.has_insurance(p, now) {
                unins += 1;
            }
            debt += people.debt_medical[p.idx()];
        }
        self.population = pop;
        self.uninsured_count = unins;
        self.medical_debt_outstanding = debt;
    }

    /// Record year-end employer-sponsored-insurance statistics from the employer table
    /// (indexed by `EmployerId`) and the people store: offer rates by size band, worker offer
    /// and take-up rates, self-funded share, spend per enrollee, job-lock workers and COBRA enrollees.
    /// Call after [`observe_people`](YearMetrics::observe_people).
    pub fn observe_employment(&mut self, employers: &[Employer], people: &People, now: Month) {
        let mut by_size = [0u32; SizeBand::COUNT];
        let mut offering_by_size = [0u32; SizeBand::COUNT];
        let (mut offering, mut self_funded) = (0u32, 0u32);
        let mut spend = Money::ZERO;
        for e in employers {
            by_size[e.size_band.index()] += 1;
            if e.offers_coverage() {
                offering_by_size[e.size_band.index()] += 1;
                offering += 1;
                self_funded += e.funding.is_self_funded() as u32;
                spend += e.finances.health_cost_ytd;
            }
        }
        for i in 0..SizeBand::COUNT {
            self.esi_offer_rate_by_size[i] =
                if by_size[i] > 0 { offering_by_size[i] as f64 / by_size[i] as f64 } else { 0.0 };
        }
        self.self_funded_share = if offering > 0 { self_funded as f64 / offering as f64 } else { 0.0 };
        let (mut employed, mut offered, mut enrolled, mut enrolled_sf) = (0u64, 0u64, 0u64, 0u64);
        let (mut locked, mut cobra) = (0u64, 0u64);
        for p in people.alive_ids() {
            let i = p.idx();
            if people.employment[i].is_employed() {
                employed += 1;
                if people.offered_esi[i] {
                    offered += 1;
                    if matches!(people.esi_takeup[i], EsiStatus::EnrolledSelf | EsiStatus::EnrolledFamily) {
                        enrolled += 1;
                        if people.employer(p).and_then(|e| employers.get(e.idx())).is_some_and(|e| e.funding.is_self_funded()) {
                            enrolled_sf += 1;
                        }
                    }
                }
            }
            if people.job_lock_months[i] > 0 {
                locked += 1;
            }
            if people.on_cobra(p, now) {
                cobra += 1;
            }
        }
        self.self_funded_worker_share = if enrolled > 0 { enrolled_sf as f64 / enrolled as f64 } else { 0.0 };
        self.esi_worker_offer_rate = if employed > 0 { offered as f64 / employed as f64 } else { 0.0 };
        self.esi_takeup_rate = if offered > 0 { enrolled as f64 / offered as f64 } else { 0.0 };
        self.employer_spend_per_enrollee = if enrolled > 0 { spend.ratio(1, enrolled as i64) } else { Money::ZERO };
        self.job_lock_workers = locked;
        self.cobra_enrollees = cobra;
    }

    /// Fold in the sink's counters and gauges for the year (see [`keys`]).
    pub fn apply_snapshot(&mut self, snap: &YearSnapshot) {
        let c = |k: &str| snap.counters.get(k).copied().unwrap_or(0.0);
        let g = |k: &str| snap.gauges.get(k).copied().unwrap_or(0.0);
        self.premiums_collected = Money::from_cents(c(keys::PREMIUMS_COLLECTED).round() as i64);
        self.deaths_total = c(keys::DEATHS_TOTAL).round() as u64;
        self.deaths_attributable_to_forgone_care = c(keys::DEATHS_ATTRIBUTABLE);
        self.dalys_lost = c(keys::DALYS_LOST);
        self.medical_bankruptcies = c(keys::BANKRUPTCIES_MEDICAL).round() as u64;
        self.charity_spending = Money::from_cents(c(keys::CHARITY_SPEND).round() as i64);
        self.crowdfunding_raised = Money::from_cents(c(keys::CROWDFUNDING_RAISED).round() as i64);
        self.admin_costs += AdminCosts {
            provider_billing: Money::from_cents(c(keys::ADMIN_PROVIDER).round() as i64),
            insurer_admin: Money::from_cents(c(keys::ADMIN_INSURER).round() as i64),
            consumer_time: Money::from_cents(c(keys::ADMIN_CONSUMER_TIME).round() as i64),
        };
        self.worker_premium_contributions = Money::from_cents(c(keys::ESI_WORKER_PREMIUMS).round() as i64);
        self.employers_dropping_coverage = c(keys::ESI_EMPLOYERS_DROPPING).round() as u64;
        self.job_lock_declined_moves = c(keys::JOB_LOCK_DECLINED_MOVES).round() as u64;
        self.wage_pass_through_estimate = g(keys::WAGE_PASS_THROUGH);
        self.wages_total = Money::from_cents(c(keys::WAGES_TOTAL).round() as i64);
        self.employer_health_cost_total = Money::from_cents(c(keys::EMPLOYER_HEALTH_COST).round() as i64);
        self.government_spending = Money::from_cents(c(keys::GOVERNMENT_SPEND).round() as i64);
        self.health_taxes = Money::from_cents(c(keys::HEALTH_TAXES).round() as i64);
        self.underinsured_count = g(keys::UNDERINSURED).round() as u64;
        self.provider_count = g(keys::PROVIDERS).round() as u64;
        self.firm_count = g(keys::FIRMS).round() as u64;
        self.product_count = g(keys::PRODUCTS).round() as u64;
        if snap.price_index.len() == ServiceLine::COUNT {
            self.price_index = snap.price_index.clone();
        }
    }

    /// Compute derived ratios (`spending_per_capita`, rates). Call last.
    pub fn finalize(&mut self) {
        let pop = self.population.max(1);
        self.spending_per_capita = self.spending_total.ratio(1, pop as i64);
        self.uninsured_rate = self.uninsured_count as f64 / pop as f64;
        self.underinsured_rate = self.underinsured_count as f64 / pop as f64;
        let months = self.regime_months.iter().sum::<u32>().max(1) as f64;
        self.avg_unemployment_rate = self.macro_sums[0] / months;
        self.avg_cpi_inflation = self.macro_sums[1] / months;
        self.avg_policy_rate = self.macro_sums[2] / months;
        self.avg_medical_price_inflation = self.macro_sums[3] / months;
        let admin = self.admin_costs.total().cents() as f64;
        let all = self.spending_total.cents() as f64 + admin;
        self.admin_share = if all > 0.0 { admin / all } else { 0.0 };
        for i in 0..ServiceLine::COUNT {
            self.mean_wait_days_by_service[i] =
                if self.wait_episodes[i] > 0 { self.wait_days_sum[i] / self.wait_episodes[i] as f64 } else { 0.0 };
        }
    }

    /// Every metric as `(name, value)`; names are stable keys used by [`Aggregate`].
    /// Money values are in dollars (for readable axes); counts and rates as they are.
    pub fn scalars(&self) -> Vec<(String, f64)> {
        let mut v: Vec<(String, f64)> = Vec::with_capacity(48);
        let mut push = |k: &str, x: f64| v.push((k.to_string(), x));
        push("population", self.population as f64);
        push("care_episodes", self.care_episodes as f64);
        push("spending_total", self.spending_total.dollars());
        push("spending_oop", self.spending_by_payer.out_of_pocket.dollars());
        push("spending_private_insurance", self.spending_by_payer.private_insurance.dollars());
        push("spending_public", self.spending_by_payer.public.dollars());
        push("spending_charity", self.spending_by_payer.charity.dollars());
        push("spending_uncompensated", self.spending_by_payer.uncompensated.dollars());
        push("premiums_collected", self.premiums_collected.dollars());
        push("spending_per_capita", self.spending_per_capita.dollars());
        push("uninsured_count", self.uninsured_count as f64);
        push("uninsured_rate", self.uninsured_rate);
        push("underinsured_count", self.underinsured_count as f64);
        push("underinsured_rate", self.underinsured_rate);
        for u in Urgency::ALL {
            push(&format!("forgone.{}", format!("{u:?}").to_lowercase()), self.forgone_by_urgency[u.index()] as f64);
        }
        push("forgone.total", self.forgone_by_urgency.iter().sum::<u64>() as f64);
        push("delayed_care_episodes", self.delayed_care_episodes as f64);
        push("deaths_total", self.deaths_total as f64);
        push("deaths_attributable_to_forgone_care", self.deaths_attributable_to_forgone_care);
        push("dalys_lost", self.dalys_lost);
        push("medical_bankruptcies", self.medical_bankruptcies as f64);
        push("medical_debt_outstanding", self.medical_debt_outstanding.dollars());
        push("charity_spending", self.charity_spending.dollars());
        push("crowdfunding_raised", self.crowdfunding_raised.dollars());
        push("provider_count", self.provider_count as f64);
        push("firm_count", self.firm_count as f64);
        push("product_count", self.product_count as f64);
        push("admin_provider_billing", self.admin_costs.provider_billing.dollars());
        push("admin_insurer", self.admin_costs.insurer_admin.dollars());
        push("admin_consumer_time", self.admin_costs.consumer_time.dollars());
        push("admin_total", self.admin_costs.total().dollars());
        push("admin_share", self.admin_share);
        for r in Regime::ALL {
            push(&format!("macro.regime_months.{}", r.name()), self.regime_months[r.index()] as f64);
        }
        push("macro.unemployment_rate", self.avg_unemployment_rate);
        push("macro.cpi_inflation", self.avg_cpi_inflation);
        push("macro.policy_rate", self.avg_policy_rate);
        push("macro.medical_price_inflation", self.avg_medical_price_inflation);
        for s in SizeBand::ALL {
            push(&format!("esi_offer_rate.{}", s.label()), self.esi_offer_rate_by_size[s.index()]);
        }
        push("esi_worker_offer_rate", self.esi_worker_offer_rate);
        push("esi_takeup_rate", self.esi_takeup_rate);
        push("self_funded_share", self.self_funded_share);
        push("self_funded_worker_share", self.self_funded_worker_share);
        push("employer_spend_per_enrollee", self.employer_spend_per_enrollee.dollars());
        push("worker_premium_contributions", self.worker_premium_contributions.dollars());
        push("wage_pass_through_estimate", self.wage_pass_through_estimate);
        push("job_lock_declined_moves", self.job_lock_declined_moves as f64);
        push("job_lock_workers", self.job_lock_workers as f64);
        push("cobra_enrollees", self.cobra_enrollees as f64);
        push("employers_dropping_coverage", self.employers_dropping_coverage as f64);
        push("wages_total", self.wages_total.dollars());
        push("employer_health_cost_total", self.employer_health_cost_total.dollars());
        push("government_spending", self.government_spending.dollars());
        push("health_taxes", self.health_taxes.dollars());
        for (s, x) in ServiceLine::ALL.iter().zip(&self.price_index) {
            push(&format!("price_index.{}", s.slug()), *x);
        }
        for (s, x) in ServiceLine::ALL.iter().zip(&self.mean_wait_days_by_service) {
            push(&format!("mean_wait_days.{}", s.slug()), *x);
        }
        for (k, x) in &self.extras {
            push(&format!("extra.{k}"), *x);
        }
        v
    }
}

impl ServiceLine {
    /// Machine-friendly name (`oncology_chemotherapy`, `pharmacy_brand`), stable for metric keys.
    pub fn slug(self) -> String {
        self.label().replace(": ", "_").replace([' ', '-'], "_")
    }
}

// ---------------------------------------------------------------------------
// Groups
// ---------------------------------------------------------------------------

/// Age band at the start of measurement.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgeBand {
    /// 0 to 17.
    Child,
    /// 18 to 34.
    YoungAdult,
    /// 35 to 49.
    MidAdult,
    /// 50 to 64.
    PreRetirement,
    /// 65 to 74.
    YoungOld,
    /// 75 and over.
    Old,
}

impl AgeBand {
    /// All bands.
    pub const ALL: [AgeBand; 6] =
        [AgeBand::Child, AgeBand::YoungAdult, AgeBand::MidAdult, AgeBand::PreRetirement, AgeBand::YoungOld, AgeBand::Old];
    /// The band containing `age_years`.
    pub fn of(age_years: u32) -> AgeBand {
        match age_years {
            0..=17 => AgeBand::Child,
            18..=34 => AgeBand::YoungAdult,
            35..=49 => AgeBand::MidAdult,
            50..=64 => AgeBand::PreRetirement,
            65..=74 => AgeBand::YoungOld,
            _ => AgeBand::Old,
        }
    }
    /// Label such as `"18-34"`.
    pub fn label(self) -> &'static str {
        match self {
            AgeBand::Child => "0-17",
            AgeBand::YoungAdult => "18-34",
            AgeBand::MidAdult => "35-49",
            AgeBand::PreRetirement => "50-64",
            AgeBand::YoungOld => "65-74",
            AgeBand::Old => "75+",
        }
    }
}

/// Baseline health class band (from the risk decile 1..=10).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RiskBand {
    /// Deciles 1 to 3: low expected cost.
    Low,
    /// Deciles 4 to 7.
    Medium,
    /// Deciles 8 to 10: high expected cost (includes the sick).
    High,
}

impl RiskBand {
    /// All bands.
    pub const ALL: [RiskBand; 3] = [RiskBand::Low, RiskBand::Medium, RiskBand::High];
    /// Band of a risk class.
    pub fn of(risk_class: u8) -> RiskBand {
        match risk_class {
            0..=3 => RiskBand::Low,
            4..=7 => RiskBand::Medium,
            _ => RiskBand::High,
        }
    }
    /// Label.
    pub fn label(self) -> &'static str {
        match self {
            RiskBand::Low => "low risk",
            RiskBand::Medium => "medium risk",
            RiskBand::High => "high risk",
        }
    }
}

/// A binary attribute used to define groups.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GroupFlag {
    /// Born with a congenital condition.
    CongenitalCondition,
    /// Seriously ill at simulation start.
    SickAtStart,
    /// Never held any coverage during the whole run (evaluated at end of run).
    NeverInsured,
    /// Has a positive job-lock counter (stayed in a job mainly for coverage).
    JobLocked,
}

/// A group definition: each present dimension must match; `None` means "any".
#[derive(Clone, Debug, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct GroupSpec {
    /// Age band at the start of measurement.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub age_band: Option<AgeBand>,
    /// Income quintile at baseline, 1 (lowest) to 5.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub income_quintile: Option<u8>,
    /// Baseline risk band.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub risk_band: Option<RiskBand>,
    /// Attribute that must hold.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flag: Option<GroupFlag>,
    /// Size band of the person's employer (employed people only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub employer_size: Option<SizeBand>,
}

/// The facts of one person that group membership depends on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GroupAttrs {
    /// Age in whole years at the start of measurement.
    pub age_years: u32,
    /// Baseline income quintile (1..=5; 0 = unknown).
    pub income_quintile: u8,
    /// Baseline risk class (1..=10; 0 = unknown).
    pub baseline_risk_class: u8,
    /// Flags (use the flags **at end of run** so `EVER_INSURED` is final).
    pub flags: PersonFlags,
    /// Size band of the employer, if employed (set with [`GroupAttrs::with_employer_size`]).
    pub employer_size: Option<SizeBand>,
    /// Job-lock counter is positive (end of run).
    pub job_locked: bool,
}

impl GroupAttrs {
    /// Collect a person's attributes. `baseline` is the month at which ages are measured
    /// (the first measured month).
    pub fn of(people: &People, p: PersonId, baseline: Month) -> GroupAttrs {
        GroupAttrs {
            age_years: people.age_years(p, baseline),
            income_quintile: people.baseline_income_quintile[p.idx()],
            baseline_risk_class: people.baseline_risk_class[p.idx()],
            flags: people.flags[p.idx()],
            employer_size: None,
            job_locked: people.job_lock_months[p.idx()] > 0,
        }
    }

    /// Add the employer's size band (looked up by the caller from the employer table).
    pub fn with_employer_size(mut self, size: Option<SizeBand>) -> GroupAttrs {
        self.employer_size = size;
        self
    }
}

impl GroupSpec {
    /// `true` if a person with these attributes belongs to the group.
    pub fn matches(&self, a: &GroupAttrs) -> bool {
        self.age_band.is_none_or(|b| AgeBand::of(a.age_years) == b)
            && self.income_quintile.is_none_or(|q| a.income_quintile == q)
            && self.risk_band.is_none_or(|b| RiskBand::of(a.baseline_risk_class) == b)
            && self.employer_size.is_none_or(|s| a.employer_size == Some(s))
            && self.flag.is_none_or(|f| match f {
                GroupFlag::CongenitalCondition => a.flags.contains(PersonFlags::CONGENITAL),
                GroupFlag::SickAtStart => a.flags.contains(PersonFlags::SICK_AT_START),
                GroupFlag::NeverInsured => !a.flags.contains(PersonFlags::EVER_INSURED),
                GroupFlag::JobLocked => a.job_locked,
            })
    }

    /// Readable label such as `"age 18-34, income Q1, high risk, sick at start"`.
    pub fn label(&self) -> String {
        let mut parts: Vec<String> = Vec::new();
        if let Some(b) = self.age_band {
            parts.push(format!("age {}", b.label()));
        }
        if let Some(q) = self.income_quintile {
            parts.push(format!("income Q{q}"));
        }
        if let Some(r) = self.risk_band {
            parts.push(r.label().to_string());
        }
        if let Some(s) = self.employer_size {
            parts.push(format!("employer size {}", s.label()));
        }
        if let Some(f) = self.flag {
            parts.push(
                match f {
                    GroupFlag::CongenitalCondition => "born with congenital condition",
                    GroupFlag::SickAtStart => "sick at start",
                    GroupFlag::NeverInsured => "never insured",
                    GroupFlag::JobLocked => "job-locked",
                }
                .to_string(),
            );
        }
        if parts.is_empty() { "everyone".to_string() } else { parts.join(", ") }
    }

    /// The standard set of groups every run reports: everyone, each single
    /// dimension, each flag, and the full age x income x risk cross (90 cells).
    pub fn standard_set() -> Vec<GroupSpec> {
        let mut v = vec![GroupSpec::default()];
        for b in AgeBand::ALL {
            v.push(GroupSpec { age_band: Some(b), ..Default::default() });
        }
        for q in 1..=5u8 {
            v.push(GroupSpec { income_quintile: Some(q), ..Default::default() });
        }
        for r in RiskBand::ALL {
            v.push(GroupSpec { risk_band: Some(r), ..Default::default() });
        }
        for s in SizeBand::ALL {
            v.push(GroupSpec { employer_size: Some(s), ..Default::default() });
        }
        for f in [GroupFlag::CongenitalCondition, GroupFlag::SickAtStart, GroupFlag::NeverInsured, GroupFlag::JobLocked] {
            v.push(GroupSpec { flag: Some(f), ..Default::default() });
        }
        for b in AgeBand::ALL {
            for q in 1..=5u8 {
                for r in RiskBand::ALL {
                    v.push(GroupSpec { age_band: Some(b), income_quintile: Some(q), risk_band: Some(r), ..Default::default() });
                }
            }
        }
        v
    }
}

/// Outcomes of one group over the measured period ("left behind" analysis).
/// Counts cover everyone in the group at the start of measurement (including
/// those who die later).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GroupMetrics {
    /// Group definition.
    pub spec: GroupSpec,
    /// `spec.label()`.
    pub label: String,
    /// People in the group at the start of measurement.
    pub people: u64,
    /// Person-months lived in the measured period.
    pub person_months: u64,
    /// Person-months with coverage.
    pub insured_person_months: u64,
    /// `insured_person_months / person_months`.
    pub coverage_rate: f64,
    /// Members who never held coverage during the measured period.
    pub never_insured: u64,
    /// Deaths.
    pub deaths: u64,
    /// Expected deaths attributable to forgone or delayed care.
    pub deaths_attributable_to_forgone_care: f64,
    /// Medical bankruptcies.
    pub bankruptcies: u64,
    /// Needs forgone entirely.
    pub forgone_episodes: u64,
    /// DALYs lost.
    pub dalys_lost: f64,
    /// Out-of-pocket spending total (cents).
    pub oop_total: Money,
    /// Total income earned by members while alive in the period (cents).
    pub income_total: Money,
    /// `oop_total / income_total`: the average out-of-pocket burden.
    pub oop_burden: f64,
    /// Medical debt outstanding at the end among survivors (cents).
    pub medical_debt_end: Money,
}

impl GroupMetrics {
    /// An empty record for a group.
    pub fn new(spec: GroupSpec) -> Self {
        GroupMetrics {
            label: spec.label(),
            spec,
            people: 0,
            person_months: 0,
            insured_person_months: 0,
            coverage_rate: 0.0,
            never_insured: 0,
            deaths: 0,
            deaths_attributable_to_forgone_care: 0.0,
            bankruptcies: 0,
            forgone_episodes: 0,
            dalys_lost: 0.0,
            oop_total: Money::ZERO,
            income_total: Money::ZERO,
            oop_burden: 0.0,
            medical_debt_end: Money::ZERO,
        }
    }

    /// Compute derived ratios. Call after accumulating.
    pub fn finalize(&mut self) {
        self.coverage_rate = if self.person_months == 0 { 0.0 } else { self.insured_person_months as f64 / self.person_months as f64 };
        self.oop_burden = if self.income_total.cents() <= 0 { 0.0 } else { self.oop_total.cents() as f64 / self.income_total.cents() as f64 };
    }
}

// ---------------------------------------------------------------------------
// Life histories
// ---------------------------------------------------------------------------

/// What happened in a life event.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LifeEventKind {
    /// Born (during the run).
    Birth,
    /// Diagnosed with a condition.
    Diagnosis,
    /// Care received.
    CareReceived,
    /// Care needed and not received.
    CareForgone,
    /// Care received late.
    CareDelayed,
    /// Coverage gained, lost or changed.
    CoverageChange,
    /// Job gained, lost or changed.
    EmploymentChange,
    /// Medical debt incurred or sent to collections.
    MedicalDebt,
    /// Bankruptcy filed.
    Bankruptcy,
    /// Crowdfunding appeal.
    CrowdfundingAttempt,
    /// Aid from a charity.
    CharityAid,
    /// A notable decision (LLM deciders put their reason in `detail`).
    Decision,
    /// Household change (marriage, birth of a child, leaving home).
    Household,
    /// Died.
    Death,
    /// Anything else.
    Other,
}

/// One entry of a person's history.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LifeEvent {
    /// When.
    pub month: Month,
    /// What kind of event.
    pub kind: LifeEventKind,
    /// Human-readable detail.
    pub detail: String,
    /// Money involved, if any (cents; sign by context).
    pub amount: Option<Money>,
}

/// A sampled person's whole story, in chronological order.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LifeHistory {
    /// The person (same id in every scenario with the same seed: the same life).
    pub person: PersonId,
    /// Birth month relative to simulation start (negative = before).
    pub birth_month: i32,
    /// Sex.
    pub sex: Sex,
    /// Events, sorted by month (stable within a month).
    pub events: Vec<LifeEvent>,
}

// ---------------------------------------------------------------------------
// Market history
// ---------------------------------------------------------------------------

/// What happened in the market.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MarketEventKind {
    /// A product was launched.
    ProductLaunched,
    /// A product was withdrawn.
    ProductExited,
    /// A firm entered.
    FirmEntered,
    /// A firm exited (failure or merger).
    FirmExited,
    /// A provider entered.
    ProviderEntered,
    /// A provider exited.
    ProviderExited,
    /// A provider-insurer price agreement was reached or broke down.
    Negotiation,
    /// An enterprise was founded (any business model).
    EnterpriseFounded,
    /// An enterprise stopped.
    EnterpriseExited,
    /// A capability was exercised by some enterprise for the first time in the run:
    /// an actor *type* emerged.
    CapabilityFirstAppearance,
    /// Anything else worth logging.
    Other,
}

/// A market event, with a human-readable description for review.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MarketEvent {
    /// When.
    pub month: Month,
    /// Kind.
    pub kind: MarketEventKind,
    /// Firm involved.
    pub firm: Option<FirmId>,
    /// Product involved.
    pub product: Option<ProductId>,
    /// Provider involved.
    pub provider: Option<ProviderId>,
    /// Enterprise involved.
    #[serde(default)]
    pub enterprise: Option<EnterpriseId>,
    /// Business model, for founding events.
    #[serde(default)]
    pub model: Option<BusinessModel>,
    /// Capability, for first-appearance events.
    #[serde(default)]
    pub capability: Option<CapabilityKind>,
    /// Human-readable description (for products: the contract in words).
    pub description: String,
    /// The full design for product launches.
    pub spec: Option<ProductSpec>,
}

impl MarketEvent {
    /// A product launch with its contract description generated from `spec`.
    pub fn product_launched(month: Month, firm: FirmId, product: ProductId, spec: ProductSpec) -> MarketEvent {
        MarketEvent {
            month,
            kind: MarketEventKind::ProductLaunched,
            firm: Some(firm),
            product: Some(product),
            provider: None,
            enterprise: None,
            model: None,
            capability: None,
            description: spec.describe(),
            spec: Some(spec),
        }
    }
}

/// A point of the price path.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PricePoint {
    /// Month of observation.
    pub month: Month,
    /// Price index per service line in [`ServiceLine::ALL`] order (1.0 = start of measurement).
    pub index: Vec<f64>,
}

/// The first time a capability was seen: an actor type emerged.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CapabilityAppearance {
    /// Capability kind.
    pub capability: CapabilityKind,
    /// Month of first appearance.
    pub month: Month,
    /// The enterprise that brought it.
    pub enterprise: EnterpriseId,
    /// Human-readable business model of that enterprise.
    pub description: String,
}

/// Everything that happened in the market during a run.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MarketHistory {
    /// Events in chronological order.
    pub events: Vec<MarketEvent>,
    /// First month each capability appeared in any enterprise, in order of appearance
    /// (also present as `CapabilityFirstAppearance` events).
    #[serde(default)]
    pub first_appearances: Vec<CapabilityAppearance>,
    /// Price index paths (one point per record, typically yearly or quarterly).
    pub price_paths: Vec<PricePoint>,
}

// ---------------------------------------------------------------------------
// Calibration
// ---------------------------------------------------------------------------

/// One calibration or validation target and how the run did.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CalibrationCheck {
    /// Short name ("uninsured_rate_overall").
    pub name: String,
    /// Source of the target.
    pub source: String,
    /// Target value.
    pub target: f64,
    /// Value the run produced.
    pub simulated: f64,
    /// Allowed relative error (`|sim - target| <= tolerance * |target|`).
    pub tolerance: f64,
    /// Whether the check passed.
    pub passed: bool,
}

impl CalibrationCheck {
    /// Build a check and evaluate it.
    pub fn new(name: &str, source: &str, target: f64, simulated: f64, tolerance: f64) -> Self {
        let passed = (simulated - target).abs() <= tolerance * target.abs();
        CalibrationCheck { name: name.into(), source: source.into(), target, simulated, tolerance, passed }
    }
}

// ---------------------------------------------------------------------------
// Run result
// ---------------------------------------------------------------------------

/// Everything produced by one run of one scenario.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RunResult {
    /// Scenario name.
    pub scenario_name: String,
    /// Run number within the scenario.
    pub run_index: u32,
    /// Run seed (see [`run_seed`](crate::rng::run_seed)); equal across scenarios for paired runs.
    pub seed: u64,
    /// One entry per measured year.
    pub years: Vec<YearMetrics>,
    /// Group outcomes over the measured period.
    pub groups: Vec<GroupMetrics>,
    /// Sampled life histories.
    pub life_histories: Vec<LifeHistory>,
    /// Market events and price paths.
    pub market_history: MarketHistory,
    /// Calibration or validation checks, if the run evaluated them.
    pub calibration: Option<Vec<CalibrationCheck>>,
}

impl RunResult {
    /// Serialise to compact JSON.
    pub fn to_json_string(&self) -> Result<String> {
        Ok(serde_json::to_string(self)?)
    }

    /// Serialise to indented JSON.
    pub fn to_json_pretty(&self) -> Result<String> {
        Ok(serde_json::to_string_pretty(self)?)
    }

    /// Parse JSON.
    pub fn from_json_str(s: &str) -> Result<Self> {
        Ok(serde_json::from_str(s)?)
    }

    /// Write JSON to a file.
    pub fn write_json(&self, path: impl AsRef<Path>) -> Result<()> {
        let path = path.as_ref();
        let f = std::fs::File::create(path).map_err(|e| Error::io(path, e))?;
        serde_json::to_writer(std::io::BufWriter::new(f), self)?;
        Ok(())
    }

    /// Read JSON from a file.
    pub fn read_json(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref();
        let f = std::fs::File::open(path).map_err(|e| Error::io(path, e))?;
        Ok(serde_json::from_reader(std::io::BufReader::new(f))?)
    }

    /// Complete yearly series with index zero at the first measured year.
    pub fn series(&self) -> BTreeMap<String, Vec<f64>> {
        self.aligned_series(&death_count_keys(std::iter::once(self)), self.years.len())
    }

    fn aligned_series(&self, death_keys: &BTreeSet<&str>, years: usize) -> BTreeMap<String, Vec<f64>> {
        let mut out: BTreeMap<String, Vec<f64>> = BTreeMap::new();
        for y in self.years.iter().take(years) {
            for (k, v) in y.scalars() {
                out.entry(k).or_default().push(v);
            }
            // health_extras writes births every year it tracks causes, and only
            // writes positive cause counts. An absent count then means zero.
            if y.extras.contains_key("health.births") {
                for &k in death_keys {
                    if !y.extras.contains_key(k) {
                        out.entry(format!("extra.{k}")).or_default().push(0.0);
                    }
                }
            }
        }
        // Other missing observations are unknown. A Vec<f64> indexed by year
        // cannot represent a gap by moving the next observation to its left.
        out.retain(|_, v| v.len() == years);
        out
    }
}

fn death_count_keys<'a>(runs: impl Iterator<Item = &'a RunResult>) -> BTreeSet<&'a str> {
    runs.flat_map(|r| &r.years).flat_map(|y| y.extras.keys())
        .map(String::as_str)
        .filter(|k| k.starts_with("cause.") || k.starts_with("cause_attrib.") || k.starts_with("cause_band."))
        .collect()
}

// ---------------------------------------------------------------------------
// Aggregation across runs
// ---------------------------------------------------------------------------

/// Distribution summary of a metric across runs.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Summary {
    /// Number of samples.
    pub n: usize,
    /// Mean.
    pub mean: f64,
    /// Minimum.
    pub min: f64,
    /// 5th percentile (linear interpolation).
    pub p5: f64,
    /// Median.
    pub p50: f64,
    /// 95th percentile.
    pub p95: f64,
    /// Maximum.
    pub max: f64,
}

/// The `q`-quantile (`0..=1`) of **sorted** data by linear interpolation
/// between closest ranks (the "type 7" definition used by R and NumPy).
/// Panics on empty input.
pub fn percentile(sorted: &[f64], q: f64) -> f64 {
    assert!(!sorted.is_empty(), "percentile of empty data");
    let q = q.clamp(0.0, 1.0);
    let pos = q * (sorted.len() - 1) as f64;
    let lo = pos.floor() as usize;
    let hi = pos.ceil() as usize;
    sorted[lo] + (sorted[hi] - sorted[lo]) * (pos - lo as f64)
}

impl Summary {
    /// Summarise samples (NaNs are dropped). `None` if no usable samples.
    pub fn from_samples(samples: &[f64]) -> Option<Summary> {
        let mut s: Vec<f64> = samples.iter().copied().filter(|x| !x.is_nan()).collect();
        if s.is_empty() {
            return None;
        }
        s.sort_by(f64::total_cmp);
        let n = s.len();
        Some(Summary {
            n,
            mean: s.iter().sum::<f64>() / n as f64,
            min: s[0],
            p5: percentile(&s, 0.05),
            p50: percentile(&s, 0.5),
            p95: percentile(&s, 0.95),
            max: s[n - 1],
        })
    }
}

/// Summary of every metric of a scenario across its runs, per year.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Aggregate {
    /// Scenario name.
    pub scenario_name: String,
    /// Number of runs aggregated.
    pub runs: usize,
    /// `metric name -> per-year summaries` (index = measured year).
    pub metrics: BTreeMap<String, Vec<Summary>>,
}

impl Aggregate {
    /// Aggregate runs of one scenario. Years beyond the shortest run are ignored.
    /// Errors if `runs` is empty or mixes scenarios.
    pub fn from_runs(runs: &[RunResult]) -> Result<Aggregate> {
        let first = runs.first().ok_or_else(|| Error::NotComparable("no runs to aggregate".into()))?;
        if runs.iter().any(|r| r.scenario_name != first.scenario_name) {
            return Err(Error::NotComparable("runs from different scenarios".into()));
        }
        let years = runs.iter().map(|r| r.years.len()).min().unwrap_or(0);
        let keys = death_count_keys(runs.iter());
        let series: Vec<_> = runs.iter().map(|r| r.aligned_series(&keys, years)).collect();
        let metrics = summarize_by_year(series.iter().map(|s| s.iter().map(|(k, v)| (k.as_str(), v.as_slice()))));
        Ok(Aggregate { scenario_name: first.scenario_name.clone(), runs: runs.len(), metrics })
    }

    /// Summaries of one metric across years.
    pub fn series(&self, metric: &str) -> Option<&[Summary]> {
        self.metrics.get(metric).map(Vec::as_slice)
    }
}

fn summarize_by_year<'a, I, J>(per_run: I) -> BTreeMap<String, Vec<Summary>>
where
    I: Iterator<Item = J>,
    J: Iterator<Item = (&'a str, &'a [f64])>,
{
    let mut collected: BTreeMap<&str, Vec<&[f64]>> = BTreeMap::new();
    let mut n_runs = 0;
    for run in per_run {
        n_runs += 1;
        for (k, v) in run {
            collected.entry(k).or_default().push(v);
        }
    }
    collected
        .into_iter()
        .filter(|(_, runs)| runs.len() == n_runs)
        .map(|(k, runs)| {
            let years = runs.iter().map(|r| r.len()).min().unwrap_or(0);
            let per_year = (0..years)
                .filter_map(|y| {
                    let samples: Vec<f64> = runs.iter().map(|r| r[y]).collect();
                    Summary::from_samples(&samples)
                })
                .collect();
            (k.to_string(), per_year)
        })
        .collect()
}

/// Summary of the difference of one metric (A minus B) in one year across paired runs.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct PairedSummary {
    /// Distribution of per-run differences `A - B`.
    pub diff: Summary,
    /// Share of pairs in which A is strictly greater than B.
    pub share_a_greater: f64,
}

/// Paired comparison of two scenarios over identical seeds: for each run
/// index present in both, `A - B` of every metric, summarised per year.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PairedDifference {
    /// Name of scenario A.
    pub a_name: String,
    /// Name of scenario B.
    pub b_name: String,
    /// Number of run pairs.
    pub pairs: usize,
    /// `metric -> per-year summaries of (A - B)`.
    pub metrics: BTreeMap<String, Vec<PairedSummary>>,
}

/// Compare two sets of runs pairwise by `run_index`. Errors if a pair has
/// different seeds (the runs would not share health events) or nothing pairs.
pub fn paired_difference(a: &[RunResult], b: &[RunResult]) -> Result<PairedDifference> {
    let a_name = a.first().map(|r| r.scenario_name.clone()).unwrap_or_default();
    let b_name = b.first().map(|r| r.scenario_name.clone()).unwrap_or_default();
    let b_by_index: BTreeMap<u32, &RunResult> = b.iter().map(|r| (r.run_index, r)).collect();
    let mut diffs: Vec<BTreeMap<String, Vec<f64>>> = Vec::new();
    let pairs: Vec<_> = a.iter().filter_map(|ra| Some((ra, *b_by_index.get(&ra.run_index)?))).collect();
    let years = pairs.iter().map(|(ra, rb)| ra.years.len().min(rb.years.len())).min().unwrap_or(0);
    let keys = death_count_keys(pairs.iter().flat_map(|&(ra, rb)| [ra, rb]));
    for (ra, rb) in pairs {
        if ra.seed != rb.seed {
            return Err(Error::NotComparable(format!(
                "run {} has seed {} in A but {} in B; paired comparison needs the same seed",
                ra.run_index, ra.seed, rb.seed
            )));
        }
        let (sa, sb) = (ra.aligned_series(&keys, years), rb.aligned_series(&keys, years));
        let mut d: BTreeMap<String, Vec<f64>> = BTreeMap::new();
        for (k, va) in &sa {
            if let Some(vb) = sb.get(k) {
                d.insert(k.clone(), va.iter().zip(vb).map(|(x, y)| x - y).collect());
            }
        }
        diffs.push(d);
    }
    if diffs.is_empty() {
        return Err(Error::NotComparable("no run indices in common".into()));
    }
    let summaries = summarize_by_year(diffs.iter().map(|s| s.iter().map(|(k, v)| (k.as_str(), v.as_slice()))));
    // Recompute share_a_greater per year alongside.
    let metrics = summaries
        .into_iter()
        .map(|(k, per_year)| {
            let paired = per_year
                .into_iter()
                .enumerate()
                .map(|(y, diff)| {
                    let greater = diffs.iter().filter(|d| d.get(&k).and_then(|v| v.get(y)).is_some_and(|x| *x > 0.0)).count();
                    PairedSummary { diff, share_a_greater: greater as f64 / diffs.len() as f64 }
                })
                .collect();
            (k, paired)
        })
        .collect();
    Ok(PairedDifference { a_name, b_name, pairs: diffs.len(), metrics })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::care::{ConditionCode, Consequence, EpisodeId, ForgoneReason};

    fn run(name: &str, idx: u32, seed: u64, spending: &[i64]) -> RunResult {
        RunResult {
            scenario_name: name.into(),
            run_index: idx,
            seed,
            years: spending
                .iter()
                .enumerate()
                .map(|(i, s)| {
                    let mut y = YearMetrics::new(i as u32);
                    y.spending_total = Money::from_whole_dollars(*s);
                    y
                })
                .collect(),
            groups: vec![],
            life_histories: vec![],
            market_history: MarketHistory::default(),
            calibration: None,
        }
    }

    #[test]
    fn percentiles() {
        let s: Vec<f64> = (1..=101).map(|x| x as f64).collect();
        assert_eq!(percentile(&s, 0.0), 1.0);
        assert_eq!(percentile(&s, 0.5), 51.0);
        assert_eq!(percentile(&s, 1.0), 101.0);
        assert!((percentile(&[0.0, 10.0], 0.25) - 2.5).abs() < 1e-12);
        let sum = Summary::from_samples(&s).unwrap();
        assert_eq!(sum.n, 101);
        assert!((sum.p5 - 6.0).abs() < 1e-9 && (sum.p95 - 96.0).abs() < 1e-9);
        assert!((sum.mean - 51.0).abs() < 1e-12);
        assert_eq!(Summary::from_samples(&[f64::NAN]), None);
        assert_eq!(Summary::from_samples(&[]), None);
    }

    #[test]
    fn aggregate_across_runs() {
        let runs: Vec<RunResult> = (0..5).map(|i| run("s", i, 100 + i as u64, &[100 * (i as i64 + 1), 200])).collect();
        let agg = Aggregate::from_runs(&runs).unwrap();
        assert_eq!(agg.runs, 5);
        let sp = agg.series("spending_total").unwrap();
        assert_eq!(sp.len(), 2);
        assert_eq!(sp[0].p50, 300.0);
        assert_eq!(sp[0].mean, 300.0);
        assert_eq!(sp[0].min, 100.0);
        assert_eq!(sp[1].p5, 200.0);
        assert!(agg.series("price_index.primary_care").is_some());
        assert!(Aggregate::from_runs(&[]).is_err());
        let mixed = vec![run("a", 0, 1, &[1]), run("b", 1, 2, &[1])];
        assert!(Aggregate::from_runs(&mixed).is_err());
    }

    #[test]
    fn paired_differences_use_same_seeds() {
        let a: Vec<RunResult> = (0..4).map(|i| run("A", i, 7 + i as u64, &[1000 + 10 * i as i64])).collect();
        let b: Vec<RunResult> = (0..4).map(|i| run("B", i, 7 + i as u64, &[900 + 10 * i as i64])).collect();
        let d = paired_difference(&a, &b).unwrap();
        assert_eq!(d.pairs, 4);
        let s = &d.metrics["spending_total"][0];
        assert_eq!(s.diff.mean, 100.0);
        assert_eq!(s.diff.p5, 100.0, "the common run noise cancels exactly");
        assert_eq!(s.share_a_greater, 1.0);
        // Different seeds are rejected.
        let c: Vec<RunResult> = (0..4).map(|i| run("C", i, 99 + i as u64, &[0])).collect();
        assert!(paired_difference(&a, &c).is_err());
        assert!(paired_difference(&a, &[]).is_err());
    }

    #[test]
    fn rare_deaths_keep_their_year_across_runs_and_policies() {
        let mut late = run("s", 0, 7, &[0, 0, 0]);
        for y in &mut late.years { y.extras.insert("health.births".into(), 0.0); }
        let zero = late.clone();
        let mut other_seed = zero.clone();
        other_seed.run_index = 1;
        other_seed.seed = 8;
        late.years[2].extras.insert("cause.asthma".into(), 2.0);
        late.years[1].extras.insert("optional_rate".into(), 0.6);
        let a = [late, other_seed.clone()];
        let b = [zero, other_seed];
        let agg = Aggregate::from_runs(&a).unwrap();
        assert_eq!(agg.metrics["extra.cause.asthma"][2].mean, 1.0);
        assert!(!agg.metrics.contains_key("extra.optional_rate"));
        let d = paired_difference(&a, &b).unwrap();
        let series = &d.metrics["extra.cause.asthma"];
        assert_eq!(series.iter().map(|s| s.diff.mean).collect::<Vec<_>>(), [0.0, 0.0, 1.0]);
        assert_eq!(series[2].share_a_greater, 0.5);
    }

    #[test]
    fn year_metrics_accumulate() {
        let need = CareNeed {
            person: PersonId(0),
            month: Month(0),
            condition: ConditionCode(1),
            episode_id: EpisodeId(1),
            service: ServiceLine::Imaging,
            urgency: Urgency::Urgent,
            base_units: 1.0,
            shoppable: false,
            deferrable_months: 0,
            consequence_if_forgone: Consequence::NONE,
        };
        let mut ok = CareResult::forgone(&need, ForgoneReason::NotSought);
        ok.received = true;
        ok.forgone_reason = None;
        ok.price_paid_total = Money(1000);
        ok.payer_split.private_insurance = Money(900);
        ok.payer_split.out_of_pocket = Money(100);
        ok.queue_wait_days = 10;
        ok.admin_cost.provider_billing = Money(40);
        let late = CareResult { delay_months: 2, queue_wait_days: 0, ..ok.clone() };
        let forgone = CareResult::forgone(&need, ForgoneReason::Unaffordable);

        let mut y = YearMetrics::new(0);
        let mut ms = MacroState::default();
        for i in 0..12 {
            ms.regime = if i < 3 { Regime::Recession } else { Regime::Expansion };
            ms.unemployment_rate = 0.05;
            y.observe_macro(&ms);
        }
        y.observe_care(&need, &ok);
        y.observe_care(&need, &late);
        y.observe_care(&need, &forgone);
        assert_eq!(y.care_episodes, 3);
        assert_eq!(y.spending_total, Money(2000));
        assert_eq!(y.spending_by_payer.private_insurance, Money(1800));
        assert_eq!(y.forgone_by_urgency[Urgency::Urgent.index()], 1);
        assert_eq!(y.delayed_care_episodes, 1);

        let mut ppl = People::new();
        for _ in 0..4 {
            ppl.add_person(crate::people::NewPerson::new(-240, Sex::Male, crate::ids::RegionId(0)));
        }
        ppl.mark_dead(PersonId(3), Month(5));
        ppl.debt_medical[0] = Money(500);
        y.observe_people(&ppl, Month(11));
        assert_eq!((y.population, y.uninsured_count), (3, 3));
        assert_eq!(y.medical_debt_outstanding, Money(500));

        // Employment statistics.
        use crate::employer::{Employer, EmployerPlan, Funding, Industry, PlanTier, Sector, WorkforceStats};
        use crate::ids::{EmployerId, EnterpriseId, ProductId, RegionId as Rg};
        let mut ep = People::new();
        for i in 0..4u32 {
            let mut np = crate::people::NewPerson::new(-300, Sex::Male, Rg(0));
            np.employment = crate::people::EmploymentStatus::Employed { employer: EmployerId(0) };
            let p = ep.add_person(np);
            ep.offered_esi[p.idx()] = i < 3;
            if i < 2 {
                ep.esi_takeup[p.idx()] = EsiStatus::EnrolledSelf;
            }
            if i == 3 {
                ep.job_lock_months[p.idx()] = 5;
                ep.cobra_until[p.idx()] = Some(Month(20));
            }
        }
        let mut offering = Employer::new(EmployerId(0), Industry(1), Sector::Private, Rg(0), WorkforceStats { headcount: 60, ..Default::default() });
        offering.funding = Funding::SelfFunded { tpa: None, pbm: None, stop_loss: None, attachment_point: Money(1) };
        offering.plan_menu.push(EmployerPlan { product: ProductId(1), tier: PlanTier::Hdhp, hsa_contribution: Money::ZERO });
        offering.finances.health_cost_ytd = Money(10_000);
        let mut none = Employer::new(EmployerId(1), Industry(1), Sector::Private, Rg(0), WorkforceStats { headcount: 5, ..Default::default() });
        none.funding = Funding::FullyInsured { carrier: EnterpriseId(1) };
        y.observe_employment(&[offering, none], &ep, Month(11));
        assert_eq!(y.esi_offer_rate_by_size[SizeBand::Mid.index()], 1.0);
        assert_eq!(y.esi_offer_rate_by_size[SizeBand::Micro.index()], 0.0);
        assert_eq!(y.self_funded_share, 1.0);
        assert!((y.esi_worker_offer_rate - 0.75).abs() < 1e-12);
        assert!((y.esi_takeup_rate - 2.0 / 3.0).abs() < 1e-12);
        assert_eq!(y.employer_spend_per_enrollee, Money(5_000));
        assert_eq!((y.job_lock_workers, y.cobra_enrollees), (1, 1));

        let mut sink = crate::sink::Sink::new(1, 0, 1);
        sink.add(keys::JOB_LOCK_DECLINED_MOVES, 7.0);
        sink.set_gauge(keys::WAGE_PASS_THROUGH, 0.4);
        sink.add(keys::DEATHS_TOTAL, 2.0);
        sink.add_money(keys::PREMIUMS_COLLECTED, Money(777));
        sink.set_gauge(keys::PROVIDERS, 42.0);
        sink.add_money(keys::ADMIN_INSURER, Money(60));
        sink.add_money(keys::WAGES_TOTAL, Money(1_000_000));
        sink.set_price_index(ServiceLine::Lab, 1.25);
        y.apply_snapshot(&sink.close_year());
        y.finalize();
        assert_eq!(y.deaths_total, 2);
        assert_eq!(y.premiums_collected, Money(777));
        assert_eq!(y.provider_count, 42);
        assert_eq!(y.regime_months, [9, 3, 0, 0]);
        assert_eq!(y.job_lock_declined_moves, 7);
        assert!((y.wage_pass_through_estimate - 0.4).abs() < 1e-12);
        assert!((y.avg_unemployment_rate - 0.05).abs() < 1e-12);
        assert_eq!(y.admin_costs.provider_billing, Money(80));
        assert_eq!(y.admin_costs.insurer_admin, Money(60));
        assert_eq!(y.wages_total, Money(1_000_000));
        assert!((y.admin_share - 140.0 / 2140.0).abs() < 1e-12);
        // (10 days + 0) and (0 + 60 days) over two delivered imaging episodes.
        assert_eq!(y.mean_wait_days_by_service[ServiceLine::Imaging.index()], 35.0);
        assert_eq!(y.mean_wait_days_by_service[ServiceLine::Lab.index()], 0.0);
        assert_eq!(y.price_index[ServiceLine::Lab.index()], 1.25);
        assert_eq!(y.spending_per_capita, Money(667));
        assert!((y.uninsured_rate - 1.0).abs() < 1e-12);
        assert_eq!(y.scalars().len(), y.scalars().iter().map(|(k, _)| k).collect::<std::collections::BTreeSet<_>>().len());
    }

    #[test]
    fn groups() {
        let set = GroupSpec::standard_set();
        assert_eq!(set.len(), 1 + 6 + 5 + 3 + 5 + 4 + 90);
        let a = GroupAttrs { age_years: 40, income_quintile: 1, baseline_risk_class: 9, flags: PersonFlags::SICK_AT_START, employer_size: Some(SizeBand::Mid), job_locked: true };
        let matching: Vec<String> = set.iter().filter(|g| g.matches(&a)).map(GroupSpec::label).collect();
        assert!(matching.contains(&"everyone".to_string()));
        assert!(matching.contains(&"age 35-49, income Q1, high risk".to_string()));
        assert!(matching.contains(&"sick at start".to_string()));
        assert!(matching.contains(&"employer size 50-199".to_string()));
        assert!(matching.contains(&"job-locked".to_string()));
        assert!(matching.contains(&"never insured".to_string()));
        assert!(!matching.contains(&"born with congenital condition".to_string()));
        let mut g = GroupMetrics::new(GroupSpec::default());
        g.person_months = 100;
        g.insured_person_months = 75;
        g.oop_total = Money(50);
        g.income_total = Money(1000);
        g.finalize();
        assert_eq!(g.coverage_rate, 0.75);
        assert_eq!(g.oop_burden, 0.05);
    }

    #[test]
    fn run_result_json_round_trip_and_calibration() {
        let mut r = run("s", 0, 5, &[10, 20]);
        r.calibration = Some(vec![CalibrationCheck::new("x", "src", 100.0, 104.0, 0.05), CalibrationCheck::new("y", "src", 100.0, 120.0, 0.05)]);
        r.life_histories.push(LifeHistory {
            person: PersonId(3),
            birth_month: -300,
            sex: Sex::Female,
            events: vec![LifeEvent { month: Month(4), kind: LifeEventKind::Bankruptcy, detail: "d".into(), amount: Some(Money(1)) }],
        });
        r.market_history.events.push(MarketEvent::product_launched(
            Month(12),
            FirmId(1),
            ProductId(9),
            ProductSpec::standard_major_medical("P"),
        ));
        let j = r.to_json_string().unwrap();
        assert_eq!(RunResult::from_json_str(&j).unwrap(), r);
        let c = r.calibration.as_ref().unwrap();
        assert!(c[0].passed && !c[1].passed);
        assert!(r.market_history.events[0].description.contains("\"P\""));
    }
}
