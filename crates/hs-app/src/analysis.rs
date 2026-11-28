//! Non-UI logic between results on disk and what the views draw: result
//! sets, metric catalog and number formatting, reductions over years,
//! paired comparisons, group tables, life-history and market summaries.

use crate::io::{LoadedResults, MarkerSpec, Res, RunMeta};
use hs_core::enterprise::{BrokerKind, CapabilityKind, FeeBasis, FinanceKind, HoldKind, InformKind, PoolKind};
use hs_core::macroecon::Regime;
use hs_core::metrics::{
    Aggregate, GroupMetrics, GroupSpec, LifeEventKind, LifeHistory, MarketEventKind, RunResult, Summary,
};
use hs_core::scenario::Scenario;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

// ---------------------------------------------------------------------------
// Metric catalog and formatting
// ---------------------------------------------------------------------------

/// How a metric's number is written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fmt {
    /// Dollars (large values abbreviated).
    Dollars,
    /// A count.
    Count,
    /// A fraction shown as a percentage.
    Rate,
    /// A plain number.
    Number,
    /// An index near 1.
    Index,
    /// Days.
    Days,
}

/// Which direction is better, for coloring differences (never a judgement of policy: only of the metric).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Better {
    /// Lower is better (deaths, bankruptcies).
    Lower,
    /// Higher is better (coverage).
    Higher,
    /// No direction (spending, prices).
    Neutral,
}

/// One metric as the UI knows it.
#[derive(Clone, Debug)]
pub struct MetricInfo {
    /// Key in `YearMetrics::scalars`.
    pub key: String,
    /// Display name.
    pub label: String,
    /// Number format.
    pub fmt: Fmt,
    /// Amounts that accumulate over a year, so a sum over years is meaningful.
    pub flow: bool,
    /// Direction of "better".
    pub better: Better,
}

const CATALOG: &[(&str, &str, Fmt, bool, Better)] = &[
    ("spending_per_capita", "Spending per person ($ per year)", Fmt::Dollars, true, Better::Neutral),
    ("spending_total", "Total spending ($ per year)", Fmt::Dollars, true, Better::Neutral),
    ("uninsured_rate", "Uninsured rate (share of people)", Fmt::Rate, false, Better::Lower),
    ("underinsured_rate", "Underinsured rate (share of people)", Fmt::Rate, false, Better::Lower),
    ("uninsured_count", "Uninsured people (count)", Fmt::Count, false, Better::Lower),
    ("forgone.total", "Needs forgone entirely (count per year)", Fmt::Count, true, Better::Lower),
    ("delayed_care_episodes", "Care delayed (episodes per year)", Fmt::Count, true, Better::Lower),
    ("deaths_total", "Deaths (count per year)", Fmt::Count, true, Better::Lower),
    ("deaths_attributable_to_forgone_care", "Deaths from forgone care (count per year)", Fmt::Number, true, Better::Lower),
    ("dalys_lost", "DALYs lost (healthy years lost per year)", Fmt::Count, true, Better::Lower),
    ("medical_bankruptcies", "Medical bankruptcies (count per year)", Fmt::Count, true, Better::Lower),
    ("medical_debt_outstanding", "Medical debt outstanding ($, end of year)", Fmt::Dollars, false, Better::Lower),
    ("charity_spending", "Charity spending ($ per year)", Fmt::Dollars, true, Better::Neutral),
    ("crowdfunding_raised", "Crowdfunding raised ($ per year)", Fmt::Dollars, true, Better::Neutral),
    ("admin_total", "Administrative cost ($ per year)", Fmt::Dollars, true, Better::Lower),
    ("admin_share", "Administrative share of all cost (share of dollars)", Fmt::Rate, false, Better::Lower),
    ("government_spending", "Government spending ($ per year)", Fmt::Dollars, true, Better::Neutral),
    ("health_taxes", "Health taxes ($ per year)", Fmt::Dollars, true, Better::Neutral),
    ("premiums_collected", "Premiums collected ($ per year)", Fmt::Dollars, true, Better::Neutral),
    ("worker_premium_contributions", "Worker premium contributions ($ per year)", Fmt::Dollars, true, Better::Neutral),
    ("employer_health_cost_total", "Employer health cost ($ per year)", Fmt::Dollars, true, Better::Neutral),
    ("wages_total", "Wages paid ($ per year)", Fmt::Dollars, true, Better::Neutral),
    ("employer_spend_per_enrollee", "Employer spend per enrollee ($ per year)", Fmt::Dollars, false, Better::Neutral),
    ("esi_worker_offer_rate", "Workers offered coverage (share of workers)", Fmt::Rate, false, Better::Higher),
    ("esi_takeup_rate", "Offered workers enrolled (share of offered)", Fmt::Rate, false, Better::Higher),
    ("self_funded_share", "Self-funded share (share of offering employers)", Fmt::Rate, false, Better::Neutral),
    ("wage_pass_through_estimate", "Premium-to-wage pass-through (share of the increase)", Fmt::Rate, false, Better::Neutral),
    ("job_lock_workers", "Job-locked workers (count)", Fmt::Count, false, Better::Lower),
    ("job_lock_declined_moves", "Moves declined for coverage (count per year)", Fmt::Count, true, Better::Lower),
    ("cobra_enrollees", "On COBRA (count)", Fmt::Count, false, Better::Neutral),
    ("employers_dropping_coverage", "Employers dropping coverage (count per year)", Fmt::Count, true, Better::Lower),
    ("provider_count", "Providers (count)", Fmt::Count, false, Better::Neutral),
    ("firm_count", "Product firms (count)", Fmt::Count, false, Better::Neutral),
    ("product_count", "Products (count)", Fmt::Count, false, Better::Neutral),
    ("spending_oop", "Out of pocket ($ per year)", Fmt::Dollars, true, Better::Neutral),
    ("spending_private_insurance", "Private insurance ($ per year)", Fmt::Dollars, true, Better::Neutral),
    ("spending_public", "Public programs ($ per year)", Fmt::Dollars, true, Better::Neutral),
    ("spending_charity", "Charity ($ per year)", Fmt::Dollars, true, Better::Neutral),
    ("spending_uncompensated", "Uncompensated ($ per year)", Fmt::Dollars, true, Better::Lower),
    ("macro.unemployment_rate", "Unemployment (share of the labour force)", Fmt::Rate, false, Better::Neutral),
    ("population", "Population (people)", Fmt::Count, false, Better::Neutral),
    ("forgone.total.per_100k", "Needs forgone entirely per 100,000 people", Fmt::Number, true, Better::Lower),
    ("delayed_care_episodes.per_100k", "Care delayed per 100,000 people", Fmt::Number, true, Better::Lower),
    ("deaths_total.per_100k", "Deaths per 100,000 people", Fmt::Number, true, Better::Lower),
    ("deaths_attributable_to_forgone_care.per_100k", "Deaths from forgone care per 100,000 people", Fmt::Number, true, Better::Lower),
    ("dalys_lost.per_100k", "DALYs lost per 100,000 people", Fmt::Number, true, Better::Lower),
    ("medical_bankruptcies.per_100k", "Medical bankruptcies per 100,000 people", Fmt::Number, true, Better::Lower),
    ("uninsured_count.per_100k", "Uninsured people per 100,000 people", Fmt::Number, false, Better::Lower),
    ("job_lock_workers.per_100k", "Job-locked workers per 100,000 people", Fmt::Number, false, Better::Lower),
    ("job_lock_declined_moves.per_100k", "Moves declined for coverage per 100,000 people", Fmt::Number, true, Better::Lower),
    ("cobra_enrollees.per_100k", "On COBRA per 100,000 people", Fmt::Number, false, Better::Neutral),
];

/// The headline metrics, in card order.
pub const HEADLINE: [&str; 8] = [
    "spending_per_capita",
    "uninsured_rate",
    "deaths_attributable_to_forgone_care.per_100k",
    "medical_bankruptcies.per_100k",
    "dalys_lost.per_100k",
    "admin_share",
    "forgone.total.per_100k",
    "medical_debt_outstanding",
];

/// Counts that also get a per-100,000-people version (`<key>.per_100k`), so populations of different sizes compare.
pub const PER_100K: [&str; 10] = [
    "forgone.total",
    "delayed_care_episodes",
    "deaths_total",
    "deaths_attributable_to_forgone_care",
    "dalys_lost",
    "medical_bankruptcies",
    "uninsured_count",
    "job_lock_workers",
    "job_lock_declined_moves",
    "cobra_enrollees",
];

/// Add the `.per_100k` series next to the counts they come from (needs the `population` series).
fn add_per_100k(runs: &mut [BTreeMap<String, Vec<f64>>], agg: &mut Aggregate) {
    for m in runs.iter_mut() {
        let Some(pop) = m.get("population").cloned() else { continue };
        for key in PER_100K {
            if let Some(v) = m.get(key) {
                let d: Vec<f64> = v.iter().zip(&pop).map(|(x, p)| if *p > 0.0 { x / p * 100_000.0 } else { f64::NAN }).collect();
                m.insert(format!("{key}.per_100k"), d);
            }
        }
    }
    for key in PER_100K {
        let dk = format!("{key}.per_100k");
        let years = runs.iter().filter_map(|m| m.get(&dk)).map(Vec::len).min().unwrap_or(0);
        let sums: Vec<Summary> = (0..years).filter_map(|y| Summary::from_samples(&runs.iter().filter_map(|m| m.get(&dk).map(|v| v[y])).collect::<Vec<_>>())).collect();
        if sums.len() == years && years > 0 {
            agg.metrics.insert(dk, sums);
        }
    }
}

/// What the UI knows about `key` (unknown keys get a label made from the key).
pub fn metric_info(key: &str) -> MetricInfo {
    if let Some((k, l, f, flow, b)) = CATALOG.iter().find(|c| c.0 == key) {
        return MetricInfo { key: k.to_string(), label: l.to_string(), fmt: *f, flow: *flow, better: *b };
    }
    let (fmt, label) = if let Some(s) = key.strip_prefix("price_index.") {
        (Fmt::Index, format!("Price index: {} (start of measurement = 1)", s.replace('_', " ")))
    } else if let Some(s) = key.strip_prefix("mean_wait_days.") {
        (Fmt::Days, format!("Wait: {} (days)", s.replace('_', " ")))
    } else if let Some(s) = key.strip_prefix("esi_offer_rate.") {
        (Fmt::Rate, format!("Offer rate, {s} employees (share of employers)"))
    } else {
        (Fmt::Number, key.replace(['_', '.'], " "))
    };
    MetricInfo { key: key.to_string(), label, fmt, flow: false, better: Better::Neutral }
}

/// Write `v` with thousands separators and no decimals.
pub fn group_digits(v: f64) -> String {
    let neg = v < 0.0;
    let s = format!("{:.0}", v.abs());
    let mut out = String::new();
    for (i, c) in s.chars().rev().enumerate() {
        if i > 0 && i % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    let out: String = out.chars().rev().collect();
    if neg { format!("-{out}") } else { out }
}

fn abbreviate(v: f64, prefix: &str) -> String {
    let a = v.abs();
    let (d, s) = if a >= 1e12 {
        (1e12, "T")
    } else if a >= 1e9 {
        (1e9, "B")
    } else if a >= 1e6 {
        (1e6, "M")
    } else {
        return format!("{prefix}{}", group_digits(v));
    };
    let x = v / d;
    let dec = if x.abs() >= 100.0 { 0 } else if x.abs() >= 10.0 { 1 } else { 2 };
    format!("{prefix}{x:.dec$}{s}")
}

/// Format a value of the given kind.
pub fn format_value(fmt: Fmt, v: f64) -> String {
    if !v.is_finite() {
        return "n/a".into();
    }
    match fmt {
        Fmt::Dollars => abbreviate(v, "$").replace("$-", "-$"),
        Fmt::Count => abbreviate(v, ""),
        Fmt::Rate => format!("{:.1}%", v * 100.0),
        Fmt::Number => {
            if v.abs() >= 1000.0 {
                abbreviate(v, "")
            } else if v.abs() >= 10.0 {
                format!("{v:.1}")
            } else {
                format!("{v:.2}")
            }
        }
        Fmt::Index => format!("{v:.3}"),
        Fmt::Days => format!("{v:.1} d"),
    }
}

/// A signed difference (`+`/`-` always shown); rates as percentage points.
pub fn format_delta(fmt: Fmt, v: f64) -> String {
    if !v.is_finite() {
        return "n/a".into();
    }
    let body = match fmt {
        Fmt::Rate => format!("{:.2} pts", v.abs() * 100.0),
        _ => format_value(fmt, v.abs()),
    };
    if v < 0.0 { format!("\u{2212}{body}") } else if v > 0.0 { format!("+{body}") } else { body }
}

/// A signed difference in as few characters as is still clear: "+$7.1k", "\u{2212}3.1 pts".
pub fn format_delta_compact(fmt: Fmt, v: f64) -> String {
    if !v.is_finite() {
        return "n/a".into();
    }
    let a = v.abs();
    let sign = if v < 0.0 { "\u{2212}" } else if v > 0.0 { "+" } else { "" };
    let (div, suffix) = if a >= 1e9 { (1e9, "B") } else if a >= 1e6 { (1e6, "M") } else if a >= 1e3 && fmt == Fmt::Dollars || a >= 1e4 { (1e3, "k") } else { (1.0, "") };
    let n = |x: f64| if suffix.is_empty() && x.abs() < 100.0 { format!("{x:.2}") } else if suffix.is_empty() { group_digits(x) } else { format!("{x:.1}{suffix}") };
    match fmt {
        Fmt::Rate => format!("{sign}{:.1} pts", a * 100.0),
        Fmt::Dollars => format!("{sign}${}", n(a / div)),
        _ => format!("{sign}{}", n(a / div)),
    }
}

/// "lo to hi" for two signed differences, with the unit once at the end for rates.
pub fn format_range_compact(fmt: Fmt, lo: f64, hi: f64) -> String {
    if fmt == Fmt::Rate {
        let (a, b) = (format_delta_compact(fmt, lo), format_delta_compact(fmt, hi));
        return format!("{} to {b}", a.trim_end_matches(" pts"));
    }
    format!("{} to {}", format_delta_compact(fmt, lo), format_delta_compact(fmt, hi))
}

/// `mean (p5 to p95)` text.
pub fn format_range(fmt: Fmt, s: &Summary) -> String {
    format!("{} ({} to {})", format_value(fmt, s.mean), format_value(fmt, s.p5), format_value(fmt, s.p95))
}

/// How a yearly series is turned into one number per run.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Reduction {
    /// The last measured year.
    #[default]
    Final,
    /// Average over measured years.
    Mean,
    /// Sum over measured years (flows only).
    Sum,
}

impl Reduction {
    /// All options.
    pub const ALL: [Reduction; 3] = [Reduction::Final, Reduction::Mean, Reduction::Sum];
    /// Menu label.
    pub fn label(self) -> &'static str {
        match self {
            Reduction::Final => "Final year",
            Reduction::Mean => "Average over years",
            Reduction::Sum => "Total over years",
        }
    }
    /// Reduce one run's series (`Sum` falls back to `Mean` for stocks).
    pub fn apply(self, series: &[f64], flow: bool) -> Option<f64> {
        if series.is_empty() {
            return None;
        }
        Some(match self {
            Reduction::Final => *series.last()?,
            Reduction::Sum if flow => series.iter().sum(),
            Reduction::Sum | Reduction::Mean => series.iter().sum::<f64>() / series.len() as f64,
        })
    }
}

// ---------------------------------------------------------------------------
// Result sets
// ---------------------------------------------------------------------------

/// Whether the baseline behind a result set has been checked against targets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CalibrationStatus {
    /// Every check passed.
    Passing,
    /// At least one check failed.
    Failing,
    /// The runs carry no calibration checks.
    Unchecked,
}

/// The groups of one result set, aggregated over runs.
#[derive(Clone, Debug)]
pub struct GroupRow {
    /// Group definition.
    pub spec: GroupSpec,
    /// `spec.label()`.
    pub label: String,
    /// People in the group at the start (mean over runs).
    pub people: f64,
    /// Per metric summary over runs, in [`GroupMetric::ALL`] order.
    pub stats: Vec<Option<Summary>>,
}

/// A per-group outcome the "left behind" views can show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GroupMetric {
    /// Share of person-months with coverage.
    Coverage,
    /// Share of members who never held coverage.
    NeverInsured,
    /// Deaths per 1,000 members.
    Deaths,
    /// Deaths attributable to forgone care per 1,000 members.
    AttributableDeaths,
    /// Medical bankruptcies per 1,000 members.
    Bankruptcies,
    /// Forgone needs per member.
    Forgone,
    /// DALYs lost per member.
    Dalys,
    /// Out-of-pocket share of income.
    OopBurden,
    /// Medical debt at the end per member (dollars).
    DebtEnd,
}

impl GroupMetric {
    /// All metrics, in column order.
    pub const ALL: [GroupMetric; 9] = [
        GroupMetric::Coverage,
        GroupMetric::NeverInsured,
        GroupMetric::Deaths,
        GroupMetric::AttributableDeaths,
        GroupMetric::Bankruptcies,
        GroupMetric::Forgone,
        GroupMetric::Dalys,
        GroupMetric::OopBurden,
        GroupMetric::DebtEnd,
    ];
    /// Full name with its unit.
    pub fn label(self) -> &'static str {
        match self {
            GroupMetric::Coverage => "Covered (share of person-months)",
            GroupMetric::NeverInsured => "Never insured (share of members)",
            GroupMetric::Deaths => "Deaths per 100,000 members",
            GroupMetric::AttributableDeaths => "Forgone-care deaths per 100,000 members",
            GroupMetric::Bankruptcies => "Bankruptcies per 100,000 members",
            GroupMetric::Forgone => "Forgone needs per member",
            GroupMetric::Dalys => "DALYs lost per member",
            GroupMetric::OopBurden => "Out-of-pocket share of income",
            GroupMetric::DebtEnd => "Medical debt per member ($)",
        }
    }
    /// Column heading (the full name is the hover text).
    pub fn short(self) -> &'static str {
        match self {
            GroupMetric::Coverage => "Covered",
            GroupMetric::NeverInsured => "Never insured",
            GroupMetric::Deaths => "Deaths /100k",
            GroupMetric::AttributableDeaths => "Forgone-care deaths /100k",
            GroupMetric::Bankruptcies => "Bankruptcies /100k",
            GroupMetric::Forgone => "Forgone needs",
            GroupMetric::Dalys => "DALYs lost",
            GroupMetric::OopBurden => "Out-of-pocket share",
            GroupMetric::DebtEnd => "Medical debt ($)",
        }
    }
    /// Number format.
    pub fn fmt(self) -> Fmt {
        match self {
            GroupMetric::Coverage | GroupMetric::NeverInsured | GroupMetric::OopBurden => Fmt::Rate,
            GroupMetric::DebtEnd => Fmt::Dollars,
            GroupMetric::Deaths | GroupMetric::AttributableDeaths | GroupMetric::Bankruptcies => Fmt::Count,
            _ => Fmt::Number,
        }
    }
    /// Higher is better only for coverage.
    pub fn better(self) -> Better {
        if self == GroupMetric::Coverage { Better::Higher } else { Better::Lower }
    }
    /// Value for one run's group.
    pub fn value(self, g: &GroupMetrics) -> f64 {
        let n = g.people.max(1) as f64;
        match self {
            GroupMetric::Coverage => g.coverage_rate,
            GroupMetric::NeverInsured => g.never_insured as f64 / n,
            GroupMetric::Deaths => g.deaths as f64 / n * 100_000.0,
            GroupMetric::AttributableDeaths => g.deaths_attributable_to_forgone_care / n * 100_000.0,
            GroupMetric::Bankruptcies => g.bankruptcies as f64 / n * 100_000.0,
            GroupMetric::Forgone => g.forgone_episodes as f64 / n,
            GroupMetric::Dalys => g.dalys_lost / n,
            GroupMetric::OopBurden => g.oop_burden,
            GroupMetric::DebtEnd => g.medical_debt_end.dollars() / n,
        }
    }
    /// Position in [`GroupMetric::ALL`].
    pub fn index(self) -> usize {
        GroupMetric::ALL.iter().position(|m| *m == self).unwrap_or(0)
    }
}

/// Which dimension a group definition constrains.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GroupKind {
    /// Everyone.
    Everyone,
    /// A single dimension (age, income, risk, employer size).
    Single,
    /// A flag such as never insured.
    Flag,
    /// The full age x income x risk cell.
    Cross,
    /// Anything else.
    Other,
}

/// Classify a group definition.
pub fn group_kind(s: &GroupSpec) -> GroupKind {
    let dims = [s.age_band.is_some(), s.income_quintile.is_some(), s.risk_band.is_some(), s.employer_size.is_some(), s.flag.is_some()];
    match dims.iter().filter(|d| **d).count() {
        0 => GroupKind::Everyone,
        1 if s.flag.is_some() => GroupKind::Flag,
        1 => GroupKind::Single,
        3 if s.age_band.is_some() && s.income_quintile.is_some() && s.risk_band.is_some() && s.flag.is_none() => GroupKind::Cross,
        _ => GroupKind::Other,
    }
}

/// A dated vertical marker on a chart.
#[derive(Clone, Debug, PartialEq)]
pub struct ChartMarker {
    /// Position on the measured-year axis (year 0 starts at 0.0).
    pub x: f64,
    /// Text.
    pub label: String,
    /// `true` for a policy change, `false` for a shock.
    pub policy: bool,
}

/// One scenario's runs with everything the views derive from them.
#[derive(Debug)]
pub struct ResultSet {
    /// Unique id within the session.
    pub id: u64,
    /// Scenario name.
    pub name: String,
    /// Where it was loaded from or saved to.
    pub dir: Option<PathBuf>,
    /// All runs.
    pub runs: Vec<RunResult>,
    /// Provenance.
    pub meta: RunMeta,
    /// The scenario, when known.
    pub scenario: Option<Scenario>,
    /// Summaries across runs per year.
    pub agg: Aggregate,
    /// Yearly series of every run (parallel to `runs`).
    pub per_run: Vec<BTreeMap<String, Vec<f64>>>,
    /// Group table across runs.
    pub groups: Vec<GroupRow>,
    /// Index into the scenario color palette (assigned by the app; stable for the session).
    pub color: usize,
}

impl ResultSet {
    /// Build from loaded files.
    pub fn from_loaded(id: u64, l: LoadedResults) -> Res<ResultSet> {
        ResultSet::build(id, l.runs, l.meta, l.scenario, Some(l.dir))
    }

    /// Build from runs (aggregates, group table).
    pub fn build(id: u64, runs: Vec<RunResult>, meta: RunMeta, scenario: Option<Scenario>, dir: Option<PathBuf>) -> Res<ResultSet> {
        let mut agg = Aggregate::from_runs(&runs).map_err(|e| e.to_string())?;
        let mut per_run: Vec<_> = runs.iter().map(RunResult::series).collect();
        add_per_100k(&mut per_run, &mut agg);
        let groups = build_groups(&runs);
        Ok(ResultSet { id, name: human_name(&agg.scenario_name), dir, runs, meta, scenario, agg, per_run, groups, color: 0 })
    }

    /// `true` for synthetic demo numbers.
    pub fn is_demo(&self) -> bool {
        self.meta.demo
    }

    /// Calibration status from the runs' checks.
    pub fn calibration(&self) -> CalibrationStatus {
        let mut any = false;
        for r in &self.runs {
            if let Some(c) = &r.calibration {
                any = true;
                if c.iter().any(|x| !x.passed) {
                    return CalibrationStatus::Failing;
                }
            }
        }
        if any { CalibrationStatus::Passing } else { CalibrationStatus::Unchecked }
    }

    /// Number of measured years (shortest run).
    pub fn n_years(&self) -> usize {
        self.runs.iter().map(|r| r.years.len()).min().unwrap_or(0)
    }

    /// The date of simulation month `abs_month` (months since the simulation began, warm-up included).
    pub fn date(&self, abs_month: i64) -> String {
        date_label(abs_month - self.warmup_months() as i64, self.meta.start_year)
    }

    /// Months of warm-up before measurement.
    pub fn warmup_months(&self) -> u32 {
        self.meta.warmup_years * 12
    }

    /// Summaries per year of one metric.
    pub fn series(&self, key: &str) -> Option<&[Summary]> {
        self.agg.series(key)
    }

    /// One reduced number per run (in run order).
    pub fn reduced(&self, key: &str, red: Reduction) -> Vec<f64> {
        let flow = metric_info(key).flow;
        self.per_run.iter().filter_map(|m| m.get(key).and_then(|s| red.apply(s, flow))).collect()
    }

    /// Distribution across runs of a reduced metric.
    pub fn summary(&self, key: &str, red: Reduction) -> Option<Summary> {
        Summary::from_samples(&self.reduced(key, red))
    }

    /// Policy-change and shock markers on the measured-year axis.
    pub fn markers(&self) -> Vec<ChartMarker> {
        let w = self.warmup_months() as f64;
        let conv = |m: &MarkerSpec, policy: bool| ChartMarker { x: (m.month as f64 - w) / 12.0, label: m.label.clone(), policy };
        self.meta.policy_changes.iter().map(|m| conv(m, true)).chain(self.meta.shocks.iter().map(|m| conv(m, false))).collect()
    }

    /// Mean months per year in each regime (for shading).
    pub fn regime_months(&self) -> Vec<[f64; 4]> {
        let names = Regime::ALL.map(|r| format!("macro.regime_months.{}", r.name()));
        (0..self.n_years())
            .map(|y| {
                let mut a = [0.0; 4];
                for (i, n) in names.iter().enumerate() {
                    a[i] = self.series(n).and_then(|s| s.get(y)).map(|s| s.mean).unwrap_or(0.0);
                }
                a
            })
            .collect()
    }

    /// The group row with this label.
    pub fn group(&self, label: &str) -> Option<&GroupRow> {
        self.groups.iter().find(|g| g.label == label)
    }
}

fn build_groups(runs: &[RunResult]) -> Vec<GroupRow> {
    let Some(first) = runs.first() else { return vec![] };
    let mut index: BTreeMap<String, usize> = BTreeMap::new();
    type Acc = (GroupSpec, String, Vec<f64>, Vec<Vec<f64>>);
    let mut rows: Vec<Acc> = Vec::new();
    for g in &first.groups {
        index.insert(g.label.clone(), rows.len());
        rows.push((g.spec.clone(), g.label.clone(), vec![], vec![vec![]; GroupMetric::ALL.len()]));
    }
    for r in runs {
        for g in &r.groups {
            let Some(&i) = index.get(&g.label) else { continue };
            rows[i].2.push(g.people as f64);
            for m in GroupMetric::ALL {
                rows[i].3[m.index()].push(m.value(g));
            }
        }
    }
    rows.into_iter()
        .map(|(spec, label, people, vals)| GroupRow {
            spec,
            label,
            people: if people.is_empty() { 0.0 } else { people.iter().sum::<f64>() / people.len() as f64 },
            stats: vals.iter().map(|v| Summary::from_samples(v)).collect(),
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Paired comparison of reduced values
// ---------------------------------------------------------------------------

/// A minus B over paired runs, for one reduced metric.
#[derive(Clone, Copy, Debug)]
pub struct PairedReduced {
    /// Number of run pairs.
    pub pairs: usize,
    /// Distribution of per-run differences.
    pub diff: Summary,
    /// Share of pairs with A above B.
    pub share_a_greater: f64,
    /// The p5 to p95 range of the difference excludes zero.
    pub excludes_zero: bool,
}

/// Pair runs by index and check seeds (the same rule as `hs_core::metrics::paired_difference`).
pub fn paired_reduced(a: &ResultSet, b: &ResultSet, key: &str, red: Reduction) -> Res<PairedReduced> {
    let flow = metric_info(key).flow;
    let b_by: BTreeMap<u32, usize> = b.runs.iter().enumerate().map(|(i, r)| (r.run_index, i)).collect();
    let mut diffs = Vec::new();
    for (ia, ra) in a.runs.iter().enumerate() {
        let Some(&ib) = b_by.get(&ra.run_index) else { continue };
        if ra.seed != b.runs[ib].seed {
            return Err(format!(
                "run {} has seed {} in {} but {} in {}: paired comparison needs the same seed",
                ra.run_index, ra.seed, a.name, b.runs[ib].seed, b.name
            ));
        }
        let va = a.per_run[ia].get(key).and_then(|s| red.apply(s, flow));
        let vb = b.per_run[ib].get(key).and_then(|s| red.apply(s, flow));
        if let (Some(x), Some(y)) = (va, vb) {
            diffs.push(x - y);
        }
    }
    let diff = Summary::from_samples(&diffs).ok_or("no runs in common")?;
    let greater = diffs.iter().filter(|d| **d > 0.0).count() as f64 / diffs.len() as f64;
    Ok(PairedReduced { pairs: diffs.len(), diff, share_a_greater: greater, excludes_zero: diff.p5 > 0.0 || diff.p95 < 0.0 })
}

/// Per-year distribution of the paired difference `a - b` of one metric (runs paired by index, seeds checked).
pub fn paired_series(a: &ResultSet, b: &ResultSet, key: &str) -> Res<Vec<Summary>> {
    let b_by: BTreeMap<u32, usize> = b.runs.iter().enumerate().map(|(i, r)| (r.run_index, i)).collect();
    let mut per_year: Vec<Vec<f64>> = Vec::new();
    for (ia, ra) in a.runs.iter().enumerate() {
        let Some(&ib) = b_by.get(&ra.run_index) else { continue };
        if ra.seed != b.runs[ib].seed {
            return Err(format!("run {} has seed {} in {} but {} in {}: paired comparison needs the same seed", ra.run_index, ra.seed, a.name, b.runs[ib].seed, b.name));
        }
        let (Some(x), Some(y)) = (a.per_run[ia].get(key), b.per_run[ib].get(key)) else { continue };
        for (i, (u, v)) in x.iter().zip(y).enumerate() {
            if per_year.len() <= i {
                per_year.push(Vec::new());
            }
            per_year[i].push(u - v);
        }
    }
    let out: Vec<Summary> = per_year.iter().filter_map(|d| Summary::from_samples(d)).collect();
    if out.is_empty() { Err("no runs in common".into()) } else { Ok(out) }
}

// ---------------------------------------------------------------------------
// Lives
// ---------------------------------------------------------------------------

/// One line of the person list.
#[derive(Clone, Debug, PartialEq)]
pub struct PersonSummary {
    /// Person id (raw).
    pub id: u32,
    /// Number of events.
    pub events: usize,
    /// Month of death.
    pub died: Option<u32>,
    /// Filed for bankruptcy.
    pub bankrupt: bool,
    /// Needs that went unmet.
    pub forgone: usize,
    /// Decisions with a reason (language-model deciders).
    pub reasons: usize,
}

/// Summarise a history.
pub fn person_summary(h: &LifeHistory) -> PersonSummary {
    let count = |k: LifeEventKind| h.events.iter().filter(|e| e.kind == k).count();
    PersonSummary {
        id: h.person.0,
        events: h.events.len(),
        died: h.events.iter().find(|e| e.kind == LifeEventKind::Death).map(|e| e.month.0),
        bankrupt: count(LifeEventKind::Bankruptcy) > 0,
        forgone: count(LifeEventKind::CareForgone),
        reasons: h.events.iter().filter(|e| e.kind == LifeEventKind::Decision && !e.detail.trim().is_empty()).count(),
    }
}

/// The name shown for a scenario: a readable title for the known scenario names,
/// otherwise the file-style name with underscores turned into spaces.
pub fn human_name(raw: &str) -> String {
    match raw {
        "" | "untitled" | "my_scenario" => "Untitled scenario".into(),
        "current_us" | "baseline_us" => "Current US".into(),
        "single_payer" => "Single payer".into(),
        "free_market" => "Free market".into(),
        "free_market_no_emtala" => "Free market (no EMTALA)".into(),
        "mostly_free_market" => "Mostly free market".into(),
        "universal_basic" => "Universal basic".into(),
        "universal_catastrophic" => "Universal catastrophic".into(),
        "mandate_subsidies" | "mandate_with_subsidies" | "mandate_subsidy" => "Mandate with subsidies".into(),
        "ucc_flat" => "Universal catastrophic (flat)".into(),
        "ucc_income" => "Universal catastrophic (income-scaled)".into(),
        "transition_us_to_single_payer" => "Current US to single payer".into(),
        "us_2008_crisis" => "Current US, 2008-style crisis".into(),
        "us_covid" => "Current US, COVID-like pandemic".into(),
        "us_2019_2023" => "US 2019–2023 (history)".into(),
        "us_2012_2019_aca" => "US 2012–2019, ACA (history)".into(),
        other => {
            let t = other.replace(['_', '-'], " ");
            let mut c = t.chars();
            c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
        }
    }
}

const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/// A date from `month` months after the start of measurement (negative is warm-up):
/// "Mar 2026" when the start year is known, otherwise "Year 8, Mar".
pub fn date_label(month: i64, start_year: Option<i32>) -> String {
    let (y, m) = (month.div_euclid(12), MONTHS[month.rem_euclid(12) as usize]);
    match start_year {
        Some(s) => format!("{m} {}", s as i64 + y),
        None if y >= 0 => format!("Year {}, {m}", y + 1),
        None => format!("{} year{} before start, {m}", -y, if y == -1 { "" } else { "s" }),
    }
}

/// The axis label of measured year `i` (0-based): the calendar year or "Year 1".
pub fn year_label(i: i64, start_year: Option<i32>) -> String {
    match start_year {
        Some(s) => format!("{}", s as i64 + i),
        None => format!("Year {}", i + 1),
    }
}

/// Display name of an event kind.
pub fn life_kind_label(k: LifeEventKind) -> &'static str {
    match k {
        LifeEventKind::Birth => "Born",
        LifeEventKind::Diagnosis => "Diagnosis",
        LifeEventKind::CareReceived => "Care received",
        LifeEventKind::CareForgone => "Care forgone",
        LifeEventKind::CareDelayed => "Care delayed",
        LifeEventKind::CoverageChange => "Coverage",
        LifeEventKind::EmploymentChange => "Job",
        LifeEventKind::MedicalDebt => "Debt",
        LifeEventKind::Bankruptcy => "Bankruptcy",
        LifeEventKind::CrowdfundingAttempt => "Crowdfunding",
        LifeEventKind::CharityAid => "Charity aid",
        LifeEventKind::Decision => "Decision",
        LifeEventKind::Household => "Household",
        LifeEventKind::Death => "Death",
        LifeEventKind::Other => "Other",
    }
}

/// The history of `person` in a run (the run with the given index, else the first).
pub fn history_of(set: &ResultSet, run: usize, person: u32) -> Option<&LifeHistory> {
    set.runs.get(run.min(set.runs.len().saturating_sub(1)))?.life_histories.iter().find(|h| h.person.0 == person)
}

// ---------------------------------------------------------------------------
// Market
// ---------------------------------------------------------------------------

/// Readable name of a capability kind.
pub fn capability_label(c: CapabilityKind) -> String {
    match c {
        CapabilityKind::DeliverCare => "Deliver care".into(),
        CapabilityKind::BearRisk => "Bear risk (insurance-like)".into(),
        CapabilityKind::Reinsure => "Reinsure".into(),
        CapabilityKind::Advise(FeeBasis::FeeOnly) => "Advise, fee only".into(),
        CapabilityKind::Advise(FeeBasis::Commission) => "Advise, commission".into(),
        CapabilityKind::Advise(FeeBasis::Subscription) => "Advise, subscription".into(),
        CapabilityKind::Inform(InformKind::PriceComparison) => "Inform: price comparison".into(),
        CapabilityKind::Inform(InformKind::QualityRatings) => "Inform: quality ratings".into(),
        CapabilityKind::Finance(FinanceKind::MedicalCredit) => "Finance: medical credit".into(),
        CapabilityKind::Finance(FinanceKind::IncomeShareOrLoan) => "Finance: income share or loan".into(),
        CapabilityKind::Pool(PoolKind::MutualAid) => "Pool: mutual aid".into(),
        CapabilityKind::Pool(PoolKind::SharingMinistry) => "Pool: sharing ministry".into(),
        CapabilityKind::Pool(PoolKind::Charity) => "Pool: charity".into(),
        CapabilityKind::Broker(BrokerKind::MedicalTourism) => "Broker: medical tourism".into(),
        CapabilityKind::Broker(BrokerKind::DirectContracting) => "Broker: direct contracting".into(),
        CapabilityKind::Hold(HoldKind::DeathBenefitCounterparty) => "Death-benefit counterparty".into(),
        CapabilityKind::Employ => "Employ".into(),
    }
}

/// Across runs of one set: how often a capability first appeared, and when.
#[derive(Clone, Debug, PartialEq)]
pub struct Emergence {
    /// Share of runs in which it appeared.
    pub share_of_runs: f64,
    /// Median first month (simulation months) among runs where it appeared.
    pub median_month: f64,
}

/// Emergence of every capability seen in `set`.
pub fn emergence(set: &ResultSet) -> BTreeMap<CapabilityKind, Emergence> {
    let mut months: BTreeMap<CapabilityKind, Vec<f64>> = BTreeMap::new();
    for r in &set.runs {
        for a in &r.market_history.first_appearances {
            months.entry(a.capability).or_default().push(a.month.0 as f64);
        }
    }
    let n = set.runs.len().max(1) as f64;
    months
        .into_iter()
        .map(|(k, mut v)| {
            v.sort_by(f64::total_cmp);
            let med = hs_core::metrics::percentile(&v, 0.5);
            (k, Emergence { share_of_runs: v.len() as f64 / n, median_month: med })
        })
        .collect()
}

/// Founded and exited enterprises per measured year in one run (`years` may start below 0 for warm-up events).
pub fn enterprise_flows(run: &RunResult, warmup_months: u32) -> BTreeMap<i32, (u32, u32)> {
    let mut out: BTreeMap<i32, (u32, u32)> = BTreeMap::new();
    for e in &run.market_history.events {
        let y = (e.month.0 as i64 - warmup_months as i64).div_euclid(12) as i32;
        match e.kind {
            MarketEventKind::EnterpriseFounded | MarketEventKind::FirmEntered | MarketEventKind::ProviderEntered => out.entry(y).or_default().0 += 1,
            MarketEventKind::EnterpriseExited | MarketEventKind::FirmExited | MarketEventKind::ProviderExited => out.entry(y).or_default().1 += 1,
            _ => {}
        }
    }
    out
}

/// Display name of a market event kind.
pub fn market_kind_label(k: MarketEventKind) -> &'static str {
    match k {
        MarketEventKind::ProductLaunched => "Product launched",
        MarketEventKind::ProductExited => "Product exited",
        MarketEventKind::FirmEntered => "Firm entered",
        MarketEventKind::FirmExited => "Firm exited",
        MarketEventKind::ProviderEntered => "Provider entered",
        MarketEventKind::ProviderExited => "Provider exited",
        MarketEventKind::Negotiation => "Negotiation",
        MarketEventKind::EnterpriseFounded => "Enterprise founded",
        MarketEventKind::EnterpriseExited => "Enterprise exited",
        MarketEventKind::CapabilityFirstAppearance => "New actor type",
        MarketEventKind::Other => "Other",
    }
}

// ---------------------------------------------------------------------------
// Sensitivity
// ---------------------------------------------------------------------------

/// One Sobol result: how much of a metric's variance a parameter explains.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SobolEntry {
    /// Parameter key.
    pub param_key: String,
    /// Metric key (as in `YearMetrics::scalars`).
    pub metric: String,
    /// First-order index.
    pub first_order: f64,
    /// Total-order index.
    pub total_order: f64,
}

/// Read a `sensitivity.json` (a JSON array of [`SobolEntry`]).
pub fn load_sobol(path: &std::path::Path) -> Res<Vec<SobolEntry>> {
    let t = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    serde_json::from_str(&t).map_err(|e| format!("{}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use hs_core::metrics::{MarketHistory, YearMetrics};
    use hs_core::units::Money;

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

    fn set(name: &str, id: u64, base: i64) -> ResultSet {
        let runs = (0..5).map(|i| run(name, i, 10 + i as u64, &[base + i as i64, base * 2])).collect();
        ResultSet::build(id, runs, RunMeta::default(), None, None).unwrap()
    }

    #[test]
    fn reductions_over_years() {
        let s = set("a", 1, 100);
        let fin = s.summary("spending_total", Reduction::Final).unwrap();
        assert_eq!(fin.mean, 200.0);
        let mean = s.summary("spending_total", Reduction::Mean).unwrap();
        assert_eq!(mean.mean, (102.0 + 200.0) / 2.0);
        let sum = s.summary("spending_total", Reduction::Sum).unwrap();
        assert_eq!(sum.mean, 302.0);
        // Stocks fall back to the average.
        assert_eq!(Reduction::Sum.apply(&[0.1, 0.3], false), Some(0.2));
        assert_eq!(Reduction::Final.apply(&[], true), None);
    }

    #[test]
    fn paired_reduced_uses_common_seeds() {
        let (a, b) = (set("a", 1, 100), set("b", 2, 90));
        let p = paired_reduced(&a, &b, "spending_total", Reduction::Final).unwrap();
        assert_eq!(p.pairs, 5);
        assert_eq!(p.diff.mean, 20.0);
        assert!(p.excludes_zero);
        assert_eq!(p.share_a_greater, 1.0);
        let mut c = set("c", 3, 90);
        c.runs[0].seed = 999;
        assert!(paired_reduced(&a, &c, "spending_total", Reduction::Final).is_err());
    }

    #[test]
    fn formatting() {
        assert_eq!(format_value(Fmt::Dollars, 14_523.4), "$14,523");
        assert_eq!(format_value(Fmt::Dollars, 4.2e12), "$4.20T");
        assert_eq!(format_value(Fmt::Dollars, -2.5e9), "-$2.50B");
        assert_eq!(format_value(Fmt::Rate, 0.0854), "8.5%");
        assert_eq!(format_delta(Fmt::Rate, -0.031), "\u{2212}3.10 pts");
        assert_eq!(format_delta(Fmt::Count, 1200.0), "+1,200");
        assert_eq!(group_digits(-1234567.0), "-1,234,567");
        assert_eq!(metric_info("price_index.primary_care").fmt, Fmt::Index);
        assert_eq!(metric_info("spending_total").label, "Total spending ($ per year)");
    }

    #[test]
    fn human_names() {
        assert_eq!(human_name("current_us"), "Current US");
        assert_eq!(human_name("my_scenario"), "Untitled scenario");
        assert_eq!(human_name("some_new_policy"), "Some new policy");
    }

    #[test]
    fn compact_deltas() {
        assert_eq!(format_delta_compact(Fmt::Dollars, 7079.0), "+$7.1k");
        assert_eq!(format_delta_compact(Fmt::Dollars, -7400.0), "\u{2212}$7.4k");
        assert_eq!(format_delta_compact(Fmt::Rate, 0.0728), "+7.3 pts");
        assert_eq!(format_range_compact(Fmt::Rate, 0.068, 0.079), "+6.8 to +7.9 pts");
    }

    #[test]
    fn per_100k_series_are_derived() {
        let m = metric_info("deaths_total.per_100k");
        assert!(m.label.contains("per 100,000 people"));
        assert!(HEADLINE.iter().all(|k| metric_info(k).label.contains('(') || metric_info(k).label.contains("per 100,000")));
    }

    #[test]
    fn dates() {
        assert_eq!(date_label(2, Some(2026)), "Mar 2026");
        assert_eq!(date_label(14, Some(2026)), "Mar 2027");
        assert_eq!(date_label(-1, Some(2026)), "Dec 2025");
        assert_eq!(date_label(86, None), "Year 8, Mar");
        assert_eq!(date_label(-10, None), "1 year before start, Mar");
        assert_eq!(year_label(0, None), "Year 1");
        assert_eq!(year_label(3, Some(2026)), "2029");
    }

    #[test]
    fn group_kinds() {
        let all = GroupSpec::standard_set();
        assert_eq!(group_kind(&all[0]), GroupKind::Everyone);
        assert_eq!(all.iter().filter(|g| group_kind(g) == GroupKind::Cross).count(), 90);
        assert_eq!(all.iter().filter(|g| group_kind(g) == GroupKind::Flag).count(), 4);
        assert_eq!(all.iter().filter(|g| group_kind(g) == GroupKind::Single).count(), 6 + 5 + 3 + 5);
    }

    #[test]
    fn markers_use_measured_axis() {
        let mut s = set("a", 1, 1);
        s.meta.warmup_years = 5;
        s.meta.policy_changes.push(MarkerSpec { month: 60 + 18, label: "x".into() });
        let m = s.markers();
        assert_eq!(m.len(), 1);
        assert!((m[0].x - 1.5).abs() < 1e-9 && m[0].policy);
    }

    #[test]
    fn sobol_entries_round_trip() {
        let e = vec![SobolEntry { param_key: "a.b".into(), metric: "deaths_total".into(), first_order: 0.4, total_order: 0.6 }];
        let j = serde_json::to_string(&e).unwrap();
        assert_eq!(serde_json::from_str::<Vec<SobolEntry>>(&j).unwrap(), e);
    }
}
