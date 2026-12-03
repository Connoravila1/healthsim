//! Calibration targets: reading `calibration/targets_*.toml`, computing the simulated value of each
//! metric (YearMetrics fields and the `derived:` metrics), and the report.

use hs_core::metrics::{AgeBand, RunResult, Summary};
use serde::Deserialize;
use std::collections::BTreeMap;

/// One `[[target]]` of a targets file.
#[derive(Clone, Debug, Deserialize)]
pub struct Target {
    pub id: String,
    pub metric: String,
    pub year: i32,
    pub value: f64,
    #[serde(default)]
    pub low: Option<f64>,
    #[serde(default)]
    pub high: Option<f64>,
    /// Relative pass band around `value`.
    #[serde(default)]
    pub tolerance: Option<f64>,
    /// Absolute pass band (rates near zero, changes).
    #[serde(default)]
    pub abs_tolerance: Option<f64>,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub note: String,
}

impl Target {
    pub fn informational(&self) -> bool {
        self.note.trim_start().starts_with("UNVERIFIED")
    }
}

#[derive(Deserialize)]
struct TargetFile {
    #[serde(default)]
    target: Vec<Target>,
}

/// Read the targets of a file.
pub fn load_targets(path: &str) -> Result<Vec<Target>, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
    toml::from_str::<TargetFile>(&text).map(|f| f.target).map_err(|e| format!("{path}: {e}"))
}

/// The `derived:` metrics the runner computes, with their definitions (shown by `calibrate --help`).
pub const DERIVED: &[(&str, &str)] = &[
    ("nhe_per_capita_usd", "(spending_total + admin_costs.total) / population, dollars; public health spending is not modelled"),
    ("phc_out_of_pocket_per_capita_usd / phc_medicare_per_capita_usd / phc_medicaid_per_capita_usd", "care paid by the indicated payer per living resident, annual dollars"),
    ("phc_share_out_of_pocket", "spending_by_payer.out_of_pocket / spending_total"),
    ("phc_share_private_insurance", "spending_by_payer.private_insurance / spending_total"),
    ("phc_share_public_total", "spending_by_payer.public / spending_total"),
    ("phc_share_other_third_party", "(charity + uncompensated) / spending_total"),
    ("insurer_admin_share_of_nhe", "admin_costs.insurer_admin / (spending_total + admin_costs.total)"),
    ("medical_bankruptcies_per_100k", "medical_bankruptcies / population * 100000"),
    ("crude_death_rate_per_100k", "deaths_total / population * 100000"),
    ("pandemic_share_of_deaths", "deaths with the pandemic as underlying cause / total deaths in the same year"),
    ("deaths_ratio_to_2019", "total deaths in the year / total deaths in 2019 (same run)"),
    ("uninsured_rate_change_vs_2019", "uninsured_rate(year) - uninsured_rate(2019), same run"),
    ("uninsured_rate_age_0_18", "year-end share of people aged 0-18 with no covering holding"),
    ("uninsured_rate_age_65_plus", "year-end share of people aged 65 and over with no covering holding"),
    ("medical_debt_collections_outstanding_usd_per_capita", "medical_debt_outstanding / population, dollars (all medical debt, not only debt in collections)"),
    ("nhe_growth_rate", "growth of (spending_total + admin_costs.total) from the previous year"),
    ("self_funded_share_of_covered_workers", "self_funded_worker_share: covered workers in self-funded plans / covered workers"),
    ("survey_coverage_*", "share of living person-months uninsured or holding employer, direct purchase, Medicare or Medicaid insurance during the interview year"),
    ("coverage_share_employer", "share of people holding an employer (group) product at year end; a person holding several sources counts in each, as in Census coverage-type tables"),
    ("coverage_share_medicaid", "share holding Medicaid/CHIP at year end (any holding, overlaps with other sources)"),
    ("coverage_share_medicare", "share holding Medicare at year end (any holding, overlaps)"),
    ("coverage_share_direct_purchase", "share holding an individual-segment product (marketplace or off-exchange) at year end (overlaps)"),
    ("marketplace_aptc_enrollment_share", "February share of covered marketplace members receiving an advance premium tax credit, including dependents on the subsidized policy"),
    ("marketplace_avg_premium_after_aptc_monthly_usd", "January member-paid marketplace premiums per effectuated member; CMS open-enrollment targets include plan selections"),
    ("nhe_growth_hospital_care / nhe_growth_dental", "growth in modeled total spending on hospital or dental service lines from the preceding year"),
    ("marketplace_enrollment_share", "share holding an on-exchange individual product at year end"),
    ("medicare_enrollment_share", "same as coverage_share_medicare"),
    ("medicaid_chip_enrollment_share", "same as coverage_share_medicaid"),
    ("medicaid_expansion_jurisdictions", "count of states and DC with expansion in effect at year end, when dated rules are enabled"),
    ("uninsured_gap_nonexp_minus_exp", "uninsured share of comparison states minus January 2014 expansion states"),
    ("did_uninsured_rate_expansion_vs_non", "early expansion minus comparison uninsured rate change since 2013"),
    ("did_uninsured_rate_under65_expansion_vs_non", "same difference in changes for residents under 65"),
    ("uninsured_rate_age_19_64", "year-end share of people aged 19-64 with no covering holding"),
    ("uninsured_rate_fpl_*", "year-end uninsured share by household income / poverty line (fpl_lt100, lt138, 100_199, 200_299, 300_399, ge400)"),
    ("phc_share_medicare / medicaid / other_health_programs", "public payments by the paying product's program / spending_total (dual-eligible episodes are booked to the main product)"),
    ("nhe_share_*", "payer dollars / (spending_total + insurer admin); private insurance includes insurer admin; other is the remainder (the model has no investment or public health)"),
    ("spending_share_top_1pct / 5pct / 10pct / bottom_50pct", "share of settled payments ranked across everyone alive during the year, including zero spenders; the simulation includes institutional care and estimates recoveries on financed balances"),
    ("esi_offer_rate_*", "share of firms with 3 or more workers offering coverage, by true headcount (3-9, 3-49, 50-199, 200+, overall)"),
    ("esi_avg_premium_single_usd / family", "mean annual gross premium of enrolled workers with self-only / family coverage"),
    ("esi_worker_contribution_single_usd / family", "mean annual worker-paid premium of enrolled workers"),
    ("esi_worker_premium_share_single / family / nhe", "worker-paid / gross premium of enrolled workers (nhe: all enrolled)"),
    ("esi_avg_deductible_single_usd", "mean deductible of the products of workers with self-only coverage and a deductible"),
    ("hdhp_savings_option_share_of_covered_workers", "share of enrolled workers whose product is an HDHP"),
    ("marketplace_benchmark_premium_monthly_usd", "second-lowest silver premium, mean over regions, rating age 40, monthly dollars before subsidies"),
    ("private_to_medicare_hospital_price_ratio", "delivery's negotiated hospital rates over administered Medicare rates, weighted by physical capacity times the Medicare rate"),
    ("age_adjusted_death_rate_per_100k", "deaths by age band over person-years (year-end population plus half the deaths), standardised to the 2000 US population"),
    ("death_rate_per_100k_age_*", "deaths over person-years in the band (year-end population plus half the deaths)"),
    ("infant_mortality_per_1000_births", "deaths under age 1 / births in the year * 1000"),
    ("medical_debt_collections_prevalence", "share of adults with any medical debt (not only debt in collections)"),
    ("community_hospital_operating_loss_share", "facility-weighted share of active hospitals with receipts whose annual operating costs exceed operating revenue including earned public support"),
    ("community_hospital_system_share", "share of represented active community hospitals affiliated with a health system"),
    ("community_hospitals", "real facilities represented by the active community, academic and critical-access hospitals (Delivery::represented)"),
    ("esi_enrollment_index_2019 / medicaid_chip_enrollment_index_2019", "enrolled people in the year over the same count in 2019 (same run)"),
    ("nhe_growth_private_insurance / out_of_pocket / medicare / medicaid", "growth of that payer's spending from the previous year"),
    ("service_per_capita_usd_<group>", "spending on the service lines of an NHE category per person, dollars (groups: hospital, physician_clinical, prescription_drugs, dental, home_health, nursing_care; billed spending of delivered care, all payers)"),
    ("epop_16plus / epop_25_54", "employment-population ratio at 16 and over / at 25-54 at year end"),
    ("disability_prevalence_18_64", "share of people aged 18-64 in the work-limiting disability state at year end"),
    ("medicare_under65_share", "share of all people under 65 who hold Medicare at year end (divided by the whole population, as the KFF count of beneficiaries under 65 is by the national population)"),
    ("ssi_recipients_share", "share of all people receiving SSI in the last month of the year (all ages)"),
    ("medicaid_disabled_share", "people in the disability state who hold Medicaid at year end, over the whole population"),
    ("medicaid_ltss_per_capita_usd", "Medicaid payments for skilled nursing, long-term care and home health per person, dollars"),
    ("medicaid_disabled_spend_per_enrollee_usd", "Medicaid payments over the year for the care of people in the disability state who hold Medicaid at year end, per such person, dollars (care of the year, not capitation)"),
];

/// Metrics the model cannot produce at all, with the reason (reported separately from "not computed").
pub const NOT_MODELLED: &[(&str, &str)] = &[
    ("nhe_total_usd_bn", "the population is scaled, so only per-capita spending is comparable (see nhe_per_capita_usd)"),
    ("nhe_share_of_gdp", "no GDP level is modelled"),
    ("hospitals_total", "no federal, psychiatric or long-term hospital types"),
    ("community_hospital_beds_per_1000", "capacity is in resource units, not staffed beds"),
    ("physicians_patient_care_per_10k", "no physician headcount: capacity is in resource units"),
    ("rural_hospital_closures_per_year", "exits are not tracked by rural status"),
    ("covid19_underlying_cause_deaths", "national counts require a population weight; see pandemic_share_of_deaths"),
    ("non_medical_insurance_usd_bn", "non-medical insurance products are not modelled"),
    ("government_public_health_activities_usd_bn", "public health activities are not modelled"),
];

/// `YearMetrics` money fields are cents in targets; `scalars()` reports dollars.
const CENTS: &[&str] = &["spending_per_capita", "spending_total", "premiums_collected", "medical_debt_outstanding"];

fn alias(metric: &str) -> &str {
    match metric {
        "avg_unemployment_rate" => "macro.unemployment_rate",
        m => m,
    }
}

/// The simulated value of `metric` in measured year `y` of one run, or `None` if it cannot be computed.
pub fn value_of(r: &RunResult, metric: &str, y: usize, y2019: Option<usize>) -> Option<f64> {
    let ym = r.years.get(y)?;
    let pop = ym.population.max(1) as f64;
    let share = |x: hs_core::units::Money| x.dollars() / ym.spending_total.dollars().max(1e-9);
    let nhe = |m: &hs_core::metrics::YearMetrics| m.spending_total.dollars() + m.admin_costs.total().dollars();
    let Some(name) = metric.strip_prefix("derived:") else {
        let key = alias(metric);
        let v = ym.scalars().into_iter().find(|(k, _)| k == key)?.1;
        return Some(if CENTS.contains(&metric) { v * 100.0 } else { v });
    };
    let group_unins = |bands: &[AgeBand]| -> Option<f64> {
        let (mut n, mut u) = (0.0, 0.0);
        for g in r.groups.iter().filter(|g| g.spec.income_quintile.is_none() && g.spec.risk_band.is_none() && g.spec.employer_size.is_none() && g.spec.flag.is_none()) {
            if g.spec.age_band.is_some_and(|b| bands.contains(&b)) {
                n += g.people as f64;
                u += g.people as f64 * (1.0 - g.coverage_rate);
            }
        }
        (n > 0.0).then(|| u / n)
    };
    match name {
        "nhe_per_capita_usd" => Some(nhe(ym) / pop),
        "phc_out_of_pocket_per_capita_usd" => Some(ym.spending_by_payer.out_of_pocket.dollars() / pop),
        "phc_medicare_per_capita_usd" => Some(ym.extras.get("pay.medicare")? / pop),
        "phc_medicaid_per_capita_usd" => Some(ym.extras.get("pay.medicaid")? / pop),
        "phc_share_out_of_pocket" => Some(share(ym.spending_by_payer.out_of_pocket)),
        "phc_share_private_insurance" => Some(share(ym.spending_by_payer.private_insurance)),
        "phc_share_public_total" => Some(share(ym.spending_by_payer.public)),
        "phc_share_other_third_party" => Some(share(ym.spending_by_payer.charity + ym.spending_by_payer.uncompensated)),
        "insurer_admin_share_of_nhe" => Some(ym.admin_costs.insurer_admin.dollars() / nhe(ym).max(1e-9)),
        "medical_bankruptcies_per_100k" => Some(ym.medical_bankruptcies as f64 / pop * 1e5),
        "crude_death_rate_per_100k" => Some(ym.deaths_total as f64 / pop * 1e5),
        "pandemic_share_of_deaths" => {
            let deaths = ym.extras.get("cause.pandemic").copied()
                .or_else(|| ym.extras.contains_key("health.births").then_some(0.0))?;
            (ym.deaths_total > 0).then(|| deaths / ym.deaths_total as f64)
        }
        "deaths_ratio_to_2019" => {
            let b = r.years.get(y2019?)?;
            (b.deaths_total > 0).then(|| ym.deaths_total as f64 / b.deaths_total as f64)
        }
        "uninsured_rate_change_vs_2019" => Some(ym.uninsured_rate - r.years.get(y2019?)?.uninsured_rate),
        // Year-end shares of the people in the band that year. The age groups follow the people who were in the band
        // when measurement began, so over a long window they age out (2012's children are 19-25 by 2019); they are
        // only a fallback for results that predate the year-end extras.
        "uninsured_rate_age_0_18" => ym.extras.get("unins.age_0_18").copied().or_else(|| group_unins(&[AgeBand::Child])),
        "uninsured_rate_age_65_plus" => ym.extras.get("unins.age_65_plus").copied().or_else(|| group_unins(&[AgeBand::YoungOld, AgeBand::Old])),
        "medical_debt_collections_outstanding_usd_per_capita" => Some(ym.medical_debt_outstanding.dollars() / pop),
        "nhe_growth_rate" => {
            let p = r.years.get(y.checked_sub(1)?)?;
            Some(nhe(ym) / nhe(p).max(1e-9) - 1.0)
        }
        "self_funded_share_of_covered_workers" => Some(ym.self_funded_worker_share),
        _ => extra_metric(r, ym, name, y, y2019),
    }
}

/// Derived metrics read from `YearMetrics::extras` (see `hs_market::extras`).
fn extra_metric(r: &RunResult, ym: &hs_core::metrics::YearMetrics, name: &str, y: usize, y2019: Option<usize>) -> Option<f64> {
    let e = |k: &str| ym.extras.get(k).copied();
    let total = ym.spending_total.dollars().max(1e-9);
    let sp = &ym.spending_by_payer;
    // NHE basis: billed spending plus insurer administration; the model has no investment or public health.
    let nhe = ym.spending_total.dollars() + ym.admin_costs.insurer_admin.dollars();
    let direct = |k: &str| e(k);
    if let Some(group) = name.strip_prefix("service_per_capita_usd_") {
        use hs_core::care::ServiceLine as S;
        let lines: &[S] = match group {
            "hospital" => &[S::InpatientMedical, S::InpatientSurgical, S::Maternity, S::Neonatal, S::Emergency, S::OutpatientSurgery],
            "physician_clinical" => &[S::PrimaryCare, S::UrgentCare, S::SpecialistVisit, S::Imaging, S::Lab, S::OncologyChemo, S::OncologyRadiation, S::MentalHealth, S::SubstanceUse, S::Rehab, S::Telehealth],
            "prescription_drugs" => &[S::PharmacyGeneric, S::PharmacyBrand, S::PharmacySpecialty],
            "dental" => &[S::Dental],
            "home_health" => &[S::HomeHealth],
            "nursing_care" => &[S::SkilledNursing, S::LongTermCare],
            _ => return None,
        };
        let mut sum = 0.0;
        for l in lines {
            for c in ["oop", "private", "medicare", "medicaid", "other_public", "charity", "uncompensated"] {
                sum += e(&format!("dec.svc.{}.{c}", l.slug()))?;
            }
        }
        return Some(sum / ym.population.max(1) as f64);
    }
    if let Some(band) = name.strip_prefix("death_rate_per_100k_age_") {
        return e(&format!("deaths.rate_{band}"));
    }
    if let Some(band) = name.strip_prefix("uninsured_rate_fpl_") {
        return e(&format!("unins.fpl_{band}"));
    }
    match name {
        "survey_coverage_uninsured" | "survey_coverage_employer" | "survey_coverage_direct_purchase" | "survey_coverage_medicare" | "survey_coverage_medicaid" => e(&format!("survey.{}", name.strip_prefix("survey_coverage_")?)),
        "coverage_share_employer" => direct("cov.employer"),
        "coverage_share_medicaid" | "medicaid_chip_enrollment_share" => direct("cov.medicaid"),
        "coverage_share_medicare" | "medicare_enrollment_share" => direct("cov.medicare"),
        "coverage_share_direct_purchase" => direct("cov.direct"),
        "marketplace_enrollment_share" => direct("cov.marketplace"),
        "marketplace_aptc_enrollment_share" => direct("mkt.february_credit_share"),
        "marketplace_avg_premium_after_aptc_monthly_usd" => direct("mkt.january_net_premium"),
        "uninsured_gap_nonexp_minus_exp" => e("unins.non_minus_early.all"),
        "did_uninsured_rate_expansion_vs_non" | "did_uninsured_rate_under65_expansion_vs_non" => {
            let base = r.years.get(y2019?.checked_sub(6)?)?;
            let key = if name.contains("under65") { "unins.non_minus_early.under65" } else { "unins.non_minus_early.all" };
            Some(base.extras.get(key)? - e(key)?)
        }
        "medicaid_expansion_jurisdictions" => direct("medicaid_expansion_jurisdictions"),
        "uninsured_rate_age_19_64" => direct("unins.age_19_64"),
        "phc_share_medicare" => e("pay.medicare").map(|v| v / total),
        "phc_share_medicaid" => e("pay.medicaid").map(|v| v / total),
        "phc_share_other_health_programs" => e("pay.other_public").map(|v| v / total),
        "nhe_share_out_of_pocket" => Some(sp.out_of_pocket.dollars() / nhe.max(1e-9)),
        "nhe_share_private_insurance" => Some((sp.private_insurance.dollars() + ym.admin_costs.insurer_admin.dollars()) / nhe.max(1e-9)),
        "nhe_share_medicare" => e("pay.medicare").map(|v| v / nhe.max(1e-9)),
        "nhe_share_medicaid" => e("pay.medicaid").map(|v| v / nhe.max(1e-9)),
        "nhe_share_other" => {
            let used = sp.out_of_pocket.dollars() + sp.private_insurance.dollars() + ym.admin_costs.insurer_admin.dollars() + e("pay.medicare")? + e("pay.medicaid")?;
            Some((nhe - used) / nhe.max(1e-9))
        }
        "spending_share_top_1pct" => direct("spend.paid_top1"),
        "spending_share_top_5pct" => direct("spend.paid_top5"),
        "spending_share_top_10pct" => direct("spend.paid_top10"),
        "spending_share_bottom_50pct" => direct("spend.paid_bottom50"),
        "esi_offer_rate_firms_overall" => direct("esi.offer_overall"),
        "esi_offer_rate_3_9" => direct("esi.offer_3_9"),
        "esi_offer_rate_3_49" => direct("esi.offer_3_49"),
        "esi_offer_rate_50_199" => direct("esi.offer_50_199"),
        "esi_offer_rate_200_plus" => direct("esi.offer_200_plus"),
        "esi_avg_premium_single_usd" => direct("esi.prem_single"),
        "esi_avg_premium_family_usd" => direct("esi.prem_family"),
        "esi_worker_contribution_single_usd" => direct("esi.contrib_single"),
        "esi_worker_contribution_family_usd" => direct("esi.contrib_family"),
        "esi_worker_premium_share_single" => direct("esi.worker_share_single"),
        "esi_worker_premium_share_family" => direct("esi.worker_share_family"),
        "esi_worker_premium_share_nhe" => direct("esi.worker_share_all"),
        "esi_avg_deductible_single_usd" => direct("esi.deductible_single"),
        "hdhp_savings_option_share_of_covered_workers" => direct("esi.hdhp_share"),
        "marketplace_benchmark_premium_monthly_usd" => direct("mkt.benchmark_monthly"),
        "private_to_medicare_hospital_price_ratio" => direct("price.private_to_medicare_hospital"),
        "age_adjusted_death_rate_per_100k" => direct("deaths.age_adjusted"),
        "infant_mortality_per_1000_births" => direct("deaths.infant_per_1000_births"),
        "medical_debt_collections_prevalence" => direct("debt.medical_prevalence"),
        "community_hospital_operating_loss_share" => direct("hospitals.operating_loss_share"),
        "community_hospital_system_share" => direct("hospitals.system_share"),
        "community_hospitals" => direct("hospitals.community_scaled"),
        "disability_prevalence_18_64" => direct("dis.prevalence_18_64"),
        "epop_16plus" => direct("emp.epop_16plus"),
        "epop_25_54" => direct("emp.epop_25_54"),
        "medicare_under65_share" => direct("cov.medicare_under65"),
        "ssi_recipients_share" => direct("ssi.recipients_share"),
        "medicaid_disabled_share" => Some(e("enr.medicaid_disabled.n")? / ym.population.max(1) as f64),
        "medicaid_ltss_per_capita_usd" => {
            use hs_core::care::ServiceLine as S;
            let mut sum = 0.0;
            for l in [S::SkilledNursing, S::LongTermCare, S::HomeHealth] {
                sum += e(&format!("dec.svc.{}.medicaid", l.slug()))?;
            }
            Some(sum / ym.population.max(1) as f64)
        }
        "medicaid_disabled_spend_per_enrollee_usd" => Some(e("enr.medicaid_disabled.medicaid")? / e("enr.medicaid_disabled.n")?.max(1.0)),
        "esi_enrollment_index_2019" | "medicaid_chip_enrollment_index_2019" => {
            let k = if name.starts_with("esi") { "cov.employer" } else { "cov.medicaid" };
            let base = r.years.get(y2019?)?;
            Some(ym.extras.get(k)? * ym.population as f64 / (base.extras.get(k)? * base.population as f64).max(1e-9))
        }
        "nhe_growth_hospital_care" | "nhe_growth_dental" => {
            let metric = if name == "nhe_growth_hospital_care" { "derived:service_per_capita_usd_hospital" } else { "derived:service_per_capita_usd_dental" };
            let prior = y.checked_sub(1)?;
            let spending = |index: usize| Some(value_of(r, metric, index, y2019)? * r.years.get(index)?.population as f64);
            let previous = spending(prior)?;
            if previous <= 0.0 { return None; }
            Some(spending(y)? / previous - 1.0)
        }
        "nhe_growth_private_insurance" | "nhe_growth_out_of_pocket" | "nhe_growth_medicare" | "nhe_growth_medicaid" => {
            let p = r.years.get(y.checked_sub(1)?)?;
            let f = |m: &hs_core::metrics::YearMetrics| match name {
                "nhe_growth_private_insurance" => Some(m.spending_by_payer.private_insurance.dollars()),
                "nhe_growth_out_of_pocket" => Some(m.spending_by_payer.out_of_pocket.dollars()),
                "nhe_growth_medicare" => m.extras.get("pay.medicare").copied(),
                _ => m.extras.get("pay.medicaid").copied(),
            };
            Some(f(ym)? / f(p)?.max(1e-9) - 1.0)
        }
        _ => None,
    }
}

/// How one target fared.
pub struct Outcome {
    pub target: Target,
    /// Mean over runs; `None` = not computed.
    pub sim: Option<f64>,
    pub spread: Option<Summary>,
    pub pass: Option<bool>,
    pub reason: String,
    /// The model cannot produce this metric at all (as opposed to not yet computing it).
    pub not_modelled: bool,
}

/// Evaluate targets against runs (a scenario's results). `start_year` maps calendar years to measured years.
pub fn evaluate(targets: &[Target], runs: &[RunResult], start_year: Option<i32>) -> Vec<Outcome> {
    targets
        .iter()
        .map(|t| {
            let skip = |reason: &str| Outcome { target: t.clone(), sim: None, spread: None, pass: None, reason: reason.into(), not_modelled: false };
            if let Some((_, why)) = NOT_MODELLED.iter().find(|(m, _)| t.metric.strip_prefix("derived:") == Some(*m)) {
                return Outcome { reason: (*why).into(), not_modelled: true, ..skip("") };
            }
            let Some(sy) = start_year else { return skip("the scenario has no start_year") };
            let y = t.year - sy;
            if y < 0 || runs.first().is_none_or(|r| y as usize >= r.years.len()) {
                return skip("year outside the measured years");
            }
            let y2019 = (2019 - sy >= 0).then_some((2019 - sy) as usize);
            let vals: Vec<f64> = runs.iter().filter_map(|r| value_of(r, &t.metric, y as usize, y2019)).collect();
            if !vals.is_empty() && vals.len() != runs.len() {
                return skip("metric missing from some runs");
            }
            let Some(spread) = Summary::from_samples(&vals) else {
                return skip(if t.metric.starts_with("derived:") { "derived metric not computable from the model's output" } else { "unknown metric" });
            };
            let sim = spread.mean;
            let rel = t.tolerance.map(|tol| (sim - t.value).abs() <= tol * t.value.abs());
            let abs = t.abs_tolerance.map(|tol| (sim - t.value).abs() <= tol);
            let in_band = match (t.low, t.high) {
                (Some(l), Some(h)) => Some(sim >= l.min(h) && sim <= h.max(l)),
                _ => None,
            };
            let pass = [rel, abs, in_band].into_iter().flatten().any(|b| b);
            Outcome { target: t.clone(), sim: Some(sim), spread: Some(spread), pass: Some(pass), reason: String::new(), not_modelled: false }
        })
        .collect()
}

fn fmt(x: f64) -> String {
    if x.abs() >= 1000.0 { format!("{x:.0}") } else if x.abs() >= 10.0 { format!("{x:.1}") } else { format!("{x:.4}") }
}

/// Use the same headline for the CLI and its saved report. Informational
/// targets remain visible in the table with their simulated values.
pub fn headline(outcomes: &[Outcome]) -> String {
    let scored = outcomes.iter().filter(|o| !o.target.informational());
    let passed = scored.clone().filter(|o| o.pass == Some(true)).count();
    let computed = scored.clone().filter(|o| o.sim.is_some()).count();
    let not_modelled = scored.clone().filter(|o| o.not_modelled).count();
    let missing = scored.clone().count() - computed - not_modelled;
    let informational = outcomes.len() - scored.count();
    format!("{passed} of {computed} scored targets pass. {missing} not computed, {not_modelled} not modelled, {informational} informational.")
}

/// The markdown report.
pub fn report(scenario: &str, runs: usize, people: u32, outcomes: &[Outcome], date: &str) -> String {
    let modelled_not = outcomes.iter().filter(|o| o.not_modelled).count();
    let mut s = format!("# Calibration report {date}\n\nScenario `{scenario}`, {runs} runs of {people} people. {}\n\nA target passes when the mean over runs is within its `tolerance` (relative) or `abs_tolerance`, or inside `[low, high]`.\n\n", headline(outcomes));
    s.push_str("| id | metric | year | target | band | simulated (mean) | p5 to p95 | result |\n|---|---|---|---|---|---|---|---|\n");
    for o in outcomes {
        let t = &o.target;
        let band = match (t.low, t.high) {
            (Some(l), Some(h)) => format!("{} to {}", fmt(l), fmt(h)),
            _ => String::new(),
        };
        let (sim, spread, res) = match (o.sim, o.spread, o.pass) {
            (Some(m), Some(sp), Some(p)) => (fmt(m), format!("{} to {}", fmt(sp.p5), fmt(sp.p95)), if p { "pass".to_string() } else { "FAIL".to_string() }),
            _ if o.not_modelled => ("not modelled".into(), String::new(), format!("not modelled ({})", o.reason)),
            _ => ("not computed".into(), String::new(), format!("not computed ({})", o.reason)),
        };
        let res = if t.informational() { format!("informational ({res})") } else { res };
        s.push_str(&format!("| {} | {} | {} | {} | {} | {} | {} | {} |\n", t.id, t.metric, t.year, fmt(t.value), band, sim, spread, res));
    }
    s.push_str("\nSources:\n\n");
    for o in outcomes {
        s.push_str(&format!("* `{}`: {}\n", o.target.id, o.target.source));
    }
    let mut by: BTreeMap<&str, usize> = BTreeMap::new();
    for o in outcomes.iter().filter(|o| o.sim.is_none() && !o.not_modelled) {
        *by.entry(o.reason.as_str()).or_default() += 1;
    }
    if !by.is_empty() {
        s.push_str("\nNot computed, by reason:\n\n");
        for (r, n) in by {
            s.push_str(&format!("* {n}: {r}\n"));
        }
    }
    if modelled_not > 0 {
        s.push_str("\nNot modelled (the model cannot produce the metric):\n\n");
        for o in outcomes.iter().filter(|o| o.not_modelled) {
            s.push_str(&format!("* `{}`: {}\n", o.target.id, o.reason));
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target(metric: &str, value: f64, tol: Option<f64>, abs: Option<f64>, band: Option<(f64, f64)>) -> Target {
        Target { id: "t".into(), metric: metric.into(), year: 2019, value, low: band.map(|b| b.0), high: band.map(|b| b.1), tolerance: tol, abs_tolerance: abs, source: String::new(), note: String::new() }
    }

    fn run(unins: f64, spend_dollars: i64) -> RunResult {
        let mut y = hs_core::metrics::YearMetrics::new(0);
        y.population = 1000;
        y.uninsured_rate = unins;
        y.spending_per_capita = hs_core::units::Money::from_whole_dollars(spend_dollars);
        y.spending_total = hs_core::units::Money::from_whole_dollars(spend_dollars * 1000);
        RunResult { scenario_name: "s".into(), run_index: 0, seed: 1, years: vec![y], groups: vec![], life_histories: vec![], market_history: Default::default(), calibration: None }
    }

    #[test]
    fn dental_spending_growth_uses_total_payments_with_a_changing_population() {
        let mut result = run(0.1, 100);
        for component in ["oop", "private", "medicare", "medicaid", "other_public", "charity", "uncompensated"] {
            result.years[0].extras.insert(format!("dec.svc.dental.{component}"), 10.0);
        }
        let mut next = result.years[0].clone();
        next.population *= 2;
        next.extras.insert("dec.svc.dental.oop".into(), 17.0);
        result.years.push(next);
        assert!(value_of(&result, "derived:nhe_growth_dental", 0, None).is_none());
        assert!((value_of(&result, "derived:nhe_growth_dental", 1, None).unwrap() - 0.1).abs() < 1e-9);
    }

    #[test]
    fn tolerance_and_band_rules() {
        let r = vec![run(0.10, 9000)];
        let t = vec![
            target("uninsured_rate", 0.092, Some(0.05), None, None),
            target("uninsured_rate", 0.092, None, Some(0.01), None),
            target("uninsured_rate", 0.05, Some(0.05), None, Some((0.09, 0.11))),
            target("spending_per_capita", 967_600.0, Some(0.08), None, None),
            target("derived:no_such_thing", 1.0, Some(0.1), None, None),
        ];
        let o = evaluate(&t, &r, Some(2019));
        assert_eq!(o[0].pass, Some(false), "10% is 8.7% away from 9.2%");
        assert_eq!(o[1].pass, Some(true));
        assert_eq!(o[2].pass, Some(true), "inside [low, high]");
        assert_eq!(o[3].pass, Some(true), "$9,000 is 900,000 cents, 7% under the target, inside the 8% band");
        assert!(o[4].sim.is_none());
    }

    #[test]
    fn exclude_unverified_targets_and_partial_seed_results_from_headline() {
        let mut first = run(0.1, 9000);
        first.years[0].extras.insert("cov.direct".into(), 0.1);
        let targets = [
            target("uninsured_rate", 0.1, Some(0.1), None, None),
            Target { note: "UNVERIFIED: proxy".into(), ..target("uninsured_rate", 0.1, Some(0.1), None, None) },
            target("derived:coverage_share_direct_purchase", 0.1, Some(0.1), None, None),
        ];
        let outcomes = evaluate(&targets, &[first, run(0.1, 9000)], Some(2019));
        assert_eq!(headline(&outcomes), "1 of 1 scored targets pass. 1 not computed, 0 not modelled, 1 informational.");
        assert!(report("s", 2, 1000, &outcomes, "d").contains("informational (pass)"));
        assert_eq!(outcomes[2].reason, "metric missing from some runs");
    }

    #[test]
    fn deaths_index_includes_population_growth_as_in_the_observed_count() {
        let mut r = run(0.1, 9000);
        r.years[0].deaths_total = 10;
        let mut next = r.years[0].clone();
        next.population *= 2;
        next.deaths_total = 20;
        r.years.push(next);
        assert_eq!(value_of(&r, "derived:deaths_ratio_to_2019", 1, Some(0)), Some(2.0));
        r.years[0].deaths_total = 0;
        assert_eq!(value_of(&r, "derived:deaths_ratio_to_2019", 1, Some(0)), None);
    }

    #[test]
    fn pandemic_share_distinguishes_zero_deaths_from_missing_cause_data() {
        let mut r = run(0.1, 9000);
        let metric = "derived:pandemic_share_of_deaths";
        r.years[0].deaths_total = 20;
        assert_eq!(value_of(&r, metric, 0, None), None);
        r.years[0].extras.insert("health.births".into(), 0.0);
        assert_eq!(value_of(&r, metric, 0, None), Some(0.0));
        r.years[0].extras.insert("cause.pandemic".into(), 3.0);
        assert_eq!(value_of(&r, metric, 0, None), Some(0.15));
        r.years[0].deaths_total = 0;
        assert_eq!(value_of(&r, metric, 0, None), None);
    }

    #[test]
    fn no_start_year_is_not_computed() {
        let o = evaluate(&[target("uninsured_rate", 0.1, Some(0.1), None, None)], &[run(0.1, 1)], None);
        assert!(o[0].sim.is_none());
    }

    #[test]
    fn targets_files_parse() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../calibration");
        for f in ["targets_2019.toml", "targets_2020_2023.toml"] {
            let t = load_targets(dir.join(f).to_str().unwrap()).unwrap();
            assert!(t.len() > 50, "{f}: {}", t.len());
        }
    }

    #[test]
    fn extras_metrics_and_not_modelled() {
        let mut r = run(0.1, 9000);
        r.years[0].extras.insert("cov.employer".into(), 0.5);
        r.years[0].extras.insert("deaths.rate_25_34".into(), 130.0);
        r.years[0].extras.insert("unins.fpl_lt138".into(), 0.2);
        let t = vec![
            target("derived:coverage_share_employer", 0.55, Some(0.1), None, None),
            target("derived:death_rate_per_100k_age_25_34", 128.8, Some(0.05), None, None),
            target("derived:uninsured_rate_fpl_lt138", 0.154, Some(0.05), None, None),
            target("derived:nhe_share_of_gdp", 0.177, Some(0.05), None, None),
            target("derived:coverage_share_medicare", 0.18, Some(0.05), None, None),
        ];
        let o = evaluate(&t, &[r], Some(2019));
        assert_eq!(o[0].pass, Some(true));
        assert_eq!(o[1].pass, Some(true));
        assert_eq!(o[2].pass, Some(false));
        assert!(o[3].not_modelled && o[3].sim.is_none() && !o[3].reason.is_empty());
        assert!(!o[4].not_modelled && o[4].sim.is_none(), "a missing extra is not computed, not not modelled");
        let text = report("s", 1, 1000, &o, "d");
        assert!(text.contains("1 not modelled") && text.contains("Not modelled (the model cannot"));
    }
}
