//! Policy search: a space of discrete policy switches, candidates evaluated cheaply first and carefully
//! after, a robustness check across assumption draws, and the `noteworthy` findings (see [`crate::noteworthy`]).
//!
//! All candidates of one run index **fork from the same warm-up world** (the current US system warmed up
//! under the scenario's own initial policy), so the warm-up is paid once per run and the candidates differ
//! only through the policy they switch to at the start of measurement. That makes every comparison paired.

use crate::montecarlo::{BYTES_PER_PERSON, BYTES_PER_RUN_FIXED, max_concurrent_runs, memory_budget};
use crate::world::{SimOptions, World};
use hs_core::error::{Error, Result};
use hs_core::explore::{Candidate, SearchResults};
use hs_core::metrics::RunResult;
use hs_core::params::ParamSet;
use hs_core::policy::*;
use hs_core::scenario::Scenario;
use hs_core::units::Money;
use rayon::prelude::*;
use std::collections::BTreeMap;

/// Objective keys, all minimised (see `hs_core::explore`).
pub const OBJECTIVES: [&str; 6] = ["spending_per_capita", "deaths_per_100k", "uninsured_rate", "forgone_needs_per_100k", "medical_bankruptcies_per_100k", "admin_share"];

/// One level of one dimension: a label and the edit it makes to the policy.
pub struct Level {
    /// Short description ("single payer").
    pub label: &'static str,
    /// The edit.
    pub apply: fn(&mut Policy),
}

/// One policy dimension; level 0 is the current US setting.
pub struct Dim {
    /// Name ("coverage").
    pub name: &'static str,
    /// Levels, ordered so that adjacent levels are neighbours (when `ordered`).
    pub levels: Vec<Level>,
    /// `true` when the levels are points on one numeric scale (a rate, a limit); `false` for categorical
    /// regimes, whose levels are not neighbours of each other. Only ordered dimensions are checked for cliffs.
    pub ordered: bool,
}

/// A point in the space: one level index per dimension.
pub type Vector = Vec<u8>;

fn lv(label: &'static str, apply: fn(&mut Policy)) -> Level {
    Level { label, apply }
}

/// The standard search space.
pub fn standard_space() -> Vec<Dim> {
    vec![
        Dim {
            name: "coverage",
            ordered: false,
            levels: vec![
                lv("current US programs", |_| {}),
                lv("single payer", |p| *p = Policy::single_payer()),
                lv("universal basic package", |p| p.coverage = PublicCoverage::UniversalBasic),
                lv("catastrophic cover, $5,000 deductible", |p| p.coverage = PublicCoverage::UniversalCatastrophic { deductible: Deductible::Flat { amount: Money::from_whole_dollars(5_000) } }),
                lv("catastrophic cover, deductible 10% of income", |p| p.coverage = PublicCoverage::UniversalCatastrophic { deductible: Deductible::IncomeScaled { threshold: Money::from_whole_dollars(1_000), rate: 0.10 } }),
                lv("mandate with subsidies", |p| p.coverage = PublicCoverage::MandateSubsidy),
                lv("no public programs", |p| p.coverage = PublicCoverage::None),
            ],
        },
        Dim { name: "employer_exclusion",
            ordered: false, levels: vec![lv("employer exclusion kept", |_| {}), lv("employer exclusion removed", |p| p.tax.employer_exclusion = false)] },
        Dim {
            name: "rating",
            ordered: false,
            levels: vec![lv("modified community rating", |_| {}), lv("risk-rated premiums", |p| p.insurance.community_rating = RatingRule::RiskRated), lv("pure community rating", |p| p.insurance.community_rating = RatingRule::PureCommunity)],
        },
        Dim { name: "guaranteed_issue",
            ordered: false, levels: vec![lv("guaranteed issue", |_| {}), lv("no guaranteed issue", |p| p.insurance.guaranteed_issue = false)] },
        Dim {
            name: "all_payer_rates",
            ordered: true,
            levels: vec![
                lv("negotiated prices", |_| {}),
                lv("all-payer rates at 150% of Medicare", |p| p.prices.all_payer_rate_setting = RateSetting::MedicareMultiple { multiple: 1.5 }),
                lv("all-payer rates at Medicare level", |p| p.prices.all_payer_rate_setting = RateSetting::MedicareMultiple { multiple: 1.0 }),
            ],
        },
        Dim { name: "price_rules",
            ordered: false, levels: vec![lv("posted prices", |_| {}), lv("one price for all payers", |p| p.prices.single_price_all_payers = true)] },
        Dim { name: "certificate_of_need",
            ordered: true, levels: vec![lv("certificate-of-need laws kept", |_| {}), lv("certificate-of-need laws repealed", |p| p.supply.certificate_of_need = 0.0)] },
        Dim { name: "np_scope",
            ordered: false, levels: vec![lv("nurse-practitioner scope as today", |_| {}), lv("full nurse-practitioner practice", |p| p.supply.np_scope = NpScope::Full)] },
        Dim { name: "emtala",
            ordered: false, levels: vec![lv("emergency-care obligation kept", |_| {}), lv("emergency-care obligation removed", |p| p.emergency.emtala = false)] },
        Dim { name: "safety_net",
            ordered: false, levels: vec![lv("charity as the safety net", |_| {}), lv("Medicaid-like safety net", |p| p.safety_net = SafetyNet::MedicaidLike)] },
        Dim { name: "hsa",
            ordered: true, levels: vec![lv("HSA limits as today", |_| {}), lv("HSAs open to all plans, no limit", |p| p.tax.hsa = HsaRules { enabled: true, require_hdhp: false, limit_multiplier: 1000.0 })] },
        Dim { name: "employer_mandate",
            ordered: false, levels: vec![lv("employer mandate kept", |_| {}), lv("employer mandate removed", |p| p.employer.mandate = None)] },
    ]
}

/// The policy a vector stands for (levels applied in dimension order on the current US policy).
pub fn policy_of(space: &[Dim], v: &[u8]) -> Policy {
    let mut p = Policy::current_us();
    for (d, l) in space.iter().zip(v) {
        (d.levels[*l as usize].apply)(&mut p);
    }
    p
}

/// A readable name: the non-default levels, or "current US".
pub fn name_of(space: &[Dim], v: &[u8]) -> String {
    let parts: Vec<&str> = space.iter().zip(v).filter(|(_, l)| **l > 0).map(|(d, l)| d.levels[*l as usize].label).collect();
    if parts.is_empty() { "current US".to_string() } else { parts.join("; ") }
}

/// Outcomes of one candidate in one run.
#[derive(Clone, Debug, Default)]
pub struct RunEval {
    /// Objective values in [`OBJECTIVES`] order.
    pub objectives: [f64; 6],
    /// Share of each group's person-months uninsured, by group label (income, age, risk groups).
    pub group_uninsured: BTreeMap<String, f64>,
    /// Money-conservation residual of the care episodes (cents; zero when the books balance).
    pub residual_cents: i64,
    /// Coverage-payment gaps (cents).
    pub collection_gaps: i64,
    /// Providers and firms at the end divided by at the start of measurement.
    pub provider_ratio: f64,
    /// Firms at the end over the start.
    pub firm_ratio: f64,
    /// Premiums collected per person per year (dollars), last measured year.
    pub premium_per_capita: f64,
    /// Administrative share, last year.
    pub admin_share: f64,
    /// Population change over the measured period (end over start).
    pub population_ratio: f64,
}

/// One candidate over all runs.
#[derive(Clone, Debug, Default)]
pub struct Eval {
    /// Mean of the objectives over runs.
    pub mean: [f64; 6],
    /// Per-run values (for paired noise).
    pub runs: Vec<RunEval>,
}

impl Eval {
    fn from_runs(runs: Vec<RunEval>) -> Eval {
        let mut mean = [0.0; 6];
        for r in &runs {
            for (m, x) in mean.iter_mut().zip(r.objectives) {
                *m += x / runs.len().max(1) as f64;
            }
        }
        Eval { mean, runs }
    }
    /// Mean of a group's uninsured share over runs.
    pub fn group_uninsured(&self, label: &str) -> Option<f64> {
        let v: Vec<f64> = self.runs.iter().filter_map(|r| r.group_uninsured.get(label).copied()).collect();
        (!v.is_empty()).then(|| v.iter().sum::<f64>() / v.len() as f64)
    }
    /// Mean over runs of a per-run quantity.
    pub fn mean_of(&self, f: impl Fn(&RunEval) -> f64) -> f64 {
        self.runs.iter().map(f).sum::<f64>() / self.runs.len().max(1) as f64
    }
}

/// Reduce a finished run to the objectives and diagnostics.
pub fn eval_run(r: &RunResult, residual_cents: i64, gaps: i64) -> RunEval {
    let n = r.years.len().max(1) as f64;
    let pop: f64 = r.years.iter().map(|y| y.population as f64).sum::<f64>().max(1.0);
    let sum = |f: &dyn Fn(&hs_core::metrics::YearMetrics) -> f64| r.years.iter().map(f).sum::<f64>();
    let objectives = [
        sum(&|y| y.spending_per_capita.dollars()) / n,
        sum(&|y| y.deaths_attributable_to_forgone_care) / pop * 1e5,
        sum(&|y| y.uninsured_rate) / n,
        sum(&|y| y.forgone_by_urgency.iter().sum::<u64>() as f64) / pop * 1e5,
        sum(&|y| y.medical_bankruptcies as f64) / pop * 1e5,
        sum(&|y| y.admin_share) / n,
    ];
    let (first, last) = (r.years.first(), r.years.last());
    let ratio = |a: Option<f64>, b: Option<f64>| match (a, b) {
        (Some(a), Some(b)) if b > 0.0 => a / b,
        _ => 1.0,
    };
    let group_uninsured = r
        .groups
        .iter()
        .filter(|g| g.spec.flag.is_none() && g.spec.employer_size.is_none() && [g.spec.age_band.is_some(), g.spec.income_quintile.is_some(), g.spec.risk_band.is_some()].iter().filter(|b| **b).count() == 1 && g.person_months > 0)
        .map(|g| (g.label.clone(), 1.0 - g.coverage_rate))
        .collect();
    RunEval {
        objectives,
        group_uninsured,
        residual_cents,
        collection_gaps: gaps,
        provider_ratio: ratio(last.map(|y| y.provider_count as f64), first.map(|y| y.provider_count as f64)),
        firm_ratio: ratio(last.map(|y| y.firm_count as f64), first.map(|y| y.firm_count as f64)),
        premium_per_capita: last.map_or(0.0, |y| y.premiums_collected.dollars() / (y.population.max(1) as f64)),
        admin_share: last.map_or(0.0, |y| y.admin_share),
        population_ratio: ratio(last.map(|y| y.population as f64), first.map(|y| y.population as f64)),
    }
}

/// `a` dominates `b`: no worse on every objective and better on one.
pub fn dominates(a: &[f64], b: &[f64]) -> bool {
    a.iter().zip(b).all(|(x, y)| x <= y) && a.iter().zip(b).any(|(x, y)| x < y)
}

/// Indices not dominated by any other row (identical rows do not dominate each other).
pub fn non_dominated(rows: &[[f64; 6]], objectives: &[usize]) -> Vec<bool> {
    let pick = |r: &[f64; 6]| objectives.iter().map(|k| r[*k]).collect::<Vec<f64>>();
    let p: Vec<Vec<f64>> = rows.iter().map(pick).collect();
    (0..p.len()).map(|i| !(0..p.len()).any(|j| j != i && dominates(&p[j], &p[i]))).collect()
}

/// A cheap model that scores vectors before any simulation (lower is better); an extension point for a
/// learned surrogate. Candidates it scores worst are dropped before the screening stage.
pub trait Surrogate: Sync {
    /// A score for `v`, or `None` for no opinion.
    fn score(&self, space: &[Dim], v: &[u8]) -> Option<f64>;
}

/// No surrogate: every candidate is simulated.
pub struct NoSurrogate;
impl Surrogate for NoSurrogate {
    fn score(&self, _: &[Dim], _: &[u8]) -> Option<f64> {
        None
    }
}

/// Search settings.
#[derive(Clone)]
pub struct SearchConfig {
    /// The scenario the search runs in: population, years, warm-up, seed, initial policy (the reference).
    pub scenario: Scenario,
    /// Random candidates beyond the structured ones (reference, single switches, pairs).
    pub random: usize,
    /// Runs for the final evaluation.
    pub runs: u32,
    /// Measured years in the screening stage.
    pub screen_years: u32,
    /// Share of random candidates that survive screening.
    pub keep: f64,
    /// Assumption draws for the robustness check (0 = skip).
    pub draws: u32,
    /// Seed of the search's own choices.
    pub seed: u64,
    /// The objectives the non-dominated flags refer to (keys of [`OBJECTIVES`]).
    pub objectives: Vec<String>,
}

/// The evaluated space: everything [`crate::noteworthy`] needs.
pub struct Evaluated {
    /// The dimensions.
    pub space: Vec<Dim>,
    /// Candidate vectors (index 0 is the reference).
    pub vectors: Vec<Vector>,
    /// Their evaluations (final stage).
    pub evals: Vec<Eval>,
    /// Indices into `objectives` used for dominance.
    pub objective_idx: Vec<usize>,
    /// Robustness per candidate, if computed.
    pub robustness: Vec<Option<f64>>,
}

fn split_mix(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = x;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

fn u01(seed: u64, a: u64, b: u64) -> f64 {
    (split_mix(split_mix(seed ^ a.wrapping_mul(0x1000_0000_01B3)) ^ b) >> 11) as f64 / (1u64 << 53) as f64
}

/// The structured candidates: the reference, every single switch and the pairs of first switches of the
/// first six dimensions (so interactions can be measured against the single switches).
pub fn structured(space: &[Dim]) -> Vec<Vector> {
    let n = space.len();
    let mut out = vec![vec![0u8; n]];
    for (d, dim) in space.iter().enumerate() {
        for l in 1..dim.levels.len() {
            let mut v = vec![0u8; n];
            v[d] = l as u8;
            out.push(v);
        }
    }
    let top: Vec<usize> = (0..n.min(8)).collect();
    for (a, i) in top.iter().enumerate() {
        for j in top.iter().skip(a + 1) {
            let mut v = vec![0u8; n];
            v[*i] = 1;
            v[*j] = 1;
            out.push(v);
        }
    }
    out
}

/// Random vectors (each dimension at a random level, biased towards "no change" so candidates are not all
/// radical), distinct from `existing`.
pub fn random_vectors(space: &[Dim], count: usize, seed: u64, existing: &[Vector]) -> Vec<Vector> {
    let mut out: Vec<Vector> = Vec::new();
    let mut k = 0u64;
    while out.len() < count && k < count as u64 * 50 + 100 {
        let v: Vector = space
            .iter()
            .enumerate()
            .map(|(d, dim)| if u01(seed, k, d as u64) < 0.45 { 0 } else { (u01(seed ^ 0xABCD, k, d as u64) * dim.levels.len() as f64) as u8 % dim.levels.len() as u8 })
            .collect();
        k += 1;
        if !existing.contains(&v) && !out.contains(&v) {
            out.push(v);
        }
    }
    out
}

fn pool_for(population: u32) -> Result<rayon::ThreadPool> {
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
    // Several clones of a warmed world live at once; allow as many tasks as memory fits.
    let n = max_concurrent_runs(population, memory_budget(), cores);
    rayon::ThreadPoolBuilder::new().num_threads(n).build().map_err(|e| Error::Invalid(vec![e.to_string()]))
}

/// Build the warm worlds (one per run index) under the scenario's own initial policy.
pub fn warm_worlds(scenario: &Scenario, params: &ParamSet, runs: u32, opts: &SimOptions) -> Result<Vec<World>> {
    let pool = pool_for(scenario.population_size)?;
    pool.install(|| {
        (0..runs)
            .into_par_iter()
            .map(|i| {
                let mut w = World::new(scenario, params, i, opts)?;
                w.run_months(scenario.warmup_months().0);
                Ok(w)
            })
            .collect()
    })
}

/// Evaluate `vectors` over the given warm worlds for `years` measured years.
pub fn evaluate(space: &[Dim], vectors: &[Vector], warm: &[World], years: u32, population: u32, progress: &(dyn Fn(usize) + Sync)) -> Result<Vec<Eval>> {
    let pool = pool_for(population)?;
    let done = std::sync::atomic::AtomicUsize::new(0);
    let warm: Vec<std::sync::Mutex<&World>> = warm.iter().map(std::sync::Mutex::new).collect();
    let tasks: Vec<(usize, usize)> = (0..vectors.len()).flat_map(|c| (0..warm.len()).map(move |r| (c, r))).collect();
    let runs: Vec<(usize, RunEval)> = pool.install(|| {
        tasks
            .par_iter()
            .map(|(c, r)| {
                let mut w = warm[*r].lock().unwrap().fork();
                w.set_policy_timeline(PolicyTimeline::constant(policy_of(space, &vectors[*c])));
                w.run_months(years * 12);
                let (residual, gaps) = (w.flows.iter().map(|f| f.residual()).sum::<i64>(), w.flows.iter().map(|f| f.collection_gaps as i64).sum::<i64>());
                let ev = eval_run(&w.finish(), residual, gaps);
                progress(done.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1);
                (*c, ev)
            })
            .collect()
    });
    let mut by: Vec<Vec<RunEval>> = vec![Vec::new(); vectors.len()];
    for (c, e) in runs {
        by[c].push(e);
    }
    Ok(by.into_iter().map(Eval::from_runs).collect())
}

/// Memory a search needs (bytes) for the given warm worlds; used to refuse hopeless settings early.
pub fn estimated_memory(population: u32, runs: u32) -> u64 {
    runs as u64 * (BYTES_PER_RUN_FIXED + BYTES_PER_PERSON * population as u64)
}

/// Draw an assumption set: each parameter is, with probability `p_change`, replaced by a uniform draw
/// from its `[low, high]` range.
pub fn draw_params(base: &ParamSet, seed: u64, draw: u32, p_change: f64) -> Result<ParamSet> {
    let mut over = BTreeMap::new();
    for (k, p) in base.iter().enumerate() {
        if p.high > p.low && u01(seed, draw as u64, k as u64 * 2) < p_change {
            over.insert(p.key.clone(), p.low + (p.high - p.low) * u01(seed, draw as u64, k as u64 * 2 + 1));
        }
    }
    base.with_overrides(&over)
}

/// Run the search.
pub fn run_search(cfg: &SearchConfig, params: &ParamSet, opts: &SimOptions, surrogate: &dyn Surrogate, say: &(dyn Fn(&str) + Sync)) -> Result<(SearchResults, Evaluated)> {
    let space = standard_space();
    let sc = &cfg.scenario;
    sc.validate()?;
    let objective_idx: Vec<usize> = cfg.objectives.iter().filter_map(|o| OBJECTIVES.iter().position(|k| k == o)).collect();
    if objective_idx.is_empty() {
        return Err(Error::Invalid(vec!["no known objectives".into()]));
    }
    let base = structured(&space);
    let mut rand = random_vectors(&space, cfg.random, cfg.seed, &base);
    if rand.first().and_then(|v| surrogate.score(&space, v)).is_some() {
        let mut scored: Vec<(f64, Vector)> = rand.drain(..).map(|v| (surrogate.score(&space, &v).unwrap_or(0.0), v)).collect();
        scored.sort_by(|a, b| a.0.total_cmp(&b.0));
        rand = scored.into_iter().map(|(_, v)| v).collect();
    }
    // Stage 1: screening on one run and a short horizon.
    let screen_runs = 1;
    say(&format!("warming up {screen_runs} world for screening"));
    let screen_world = warm_worlds(sc, params, screen_runs, opts)?;
    let screen_years = cfg.screen_years.clamp(1, sc.years);
    say(&format!("screening {} random candidates for {screen_years} years", rand.len()));
    let quiet = |_: usize| {};
    let screened = evaluate(&space, &rand, &screen_world, screen_years, sc.population_size, &quiet)?;
    drop(screen_world);
    let rows: Vec<[f64; 6]> = screened.iter().map(|e| e.mean).collect();
    let mut rank: Vec<(usize, usize)> = (0..rows.len())
        .map(|i| (i, (0..rows.len()).filter(|j| *j != i && dominates(&objective_pick(&rows[*j], &objective_idx), &objective_pick(&rows[i], &objective_idx))).count()))
        .collect();
    rank.sort_by_key(|(i, d)| (*d, *i));
    let keep = ((rows.len() as f64 * cfg.keep).ceil() as usize).min(rows.len());
    let mut vectors = base;
    vectors.extend(rank.iter().take(keep).map(|(i, _)| rand[*i].clone()));
    // Stage 2: all kept and structured candidates over all runs and the full horizon.
    say(&format!("warming up {} worlds", cfg.runs));
    let warm = warm_worlds(sc, params, cfg.runs, opts)?;
    say(&format!("evaluating {} candidates x {} runs over {} years", vectors.len(), cfg.runs, sc.years));
    let total = vectors.len() * warm.len();
    let progress = |n: usize| {
        if n.is_multiple_of(10) || n == total {
            say(&format!("  {n}/{total} runs"));
        }
    };
    let evals = evaluate(&space, &vectors, &warm, sc.years, sc.population_size, &progress)?;
    drop(warm);
    let rows: Vec<[f64; 6]> = evals.iter().map(|e| e.mean).collect();
    let nd = non_dominated(&rows, &objective_idx);
    // Robustness across assumption draws, for the non-dominated candidates and the reference.
    let mut robustness: Vec<Option<f64>> = vec![None; vectors.len()];
    if cfg.draws > 0 {
        let subset: Vec<usize> = (0..vectors.len()).filter(|i| nd[*i] || *i == 0).collect();
        let sub_vectors: Vec<Vector> = subset.iter().map(|i| vectors[*i].clone()).collect();
        let mut stays = vec![0u32; subset.len()];
        for d in 0..cfg.draws {
            say(&format!("assumption draw {}/{}", d + 1, cfg.draws));
            let p = draw_params(params, cfg.seed, d, 0.15)?;
            let w = warm_worlds(&Scenario { runs: 1, ..sc.clone() }, &p, 1, opts)?;
            let ev = evaluate(&space, &sub_vectors, &w, sc.years.min(cfg.screen_years.max(2)), sc.population_size, &quiet)?;
            let r: Vec<[f64; 6]> = ev.iter().map(|e| e.mean).collect();
            for (k, s) in non_dominated(&r, &objective_idx).into_iter().enumerate() {
                stays[k] += s as u32;
            }
        }
        for (k, i) in subset.iter().enumerate() {
            robustness[*i] = Some(stays[k] as f64 / cfg.draws as f64);
        }
    }
    let candidates: Vec<Candidate> = vectors
        .iter()
        .enumerate()
        .map(|(i, v)| Candidate {
            id: format!("c{i:03}"),
            name: Some(name_of(&space, v)),
            policy: policy_of(&space, v),
            objectives: OBJECTIVES.iter().zip(evals[i].mean).map(|(k, x)| (k.to_string(), x)).collect(),
            non_dominated: nd[i],
            robustness: robustness[i],
        })
        .collect();
    let ev = Evaluated { space, vectors, evals, objective_idx, robustness };
    let noteworthy = crate::noteworthy::noteworthy(&ev, &candidates);
    let results = SearchResults {
        demo: false,
        created: crate::timestamp(),
        objectives: cfg.objectives.clone(),
        reference: Some("c000".into()),
        draws: (cfg.draws > 0).then_some(cfg.draws),
        candidates,
        noteworthy,
    };
    Ok((results, ev))
}

fn objective_pick(r: &[f64; 6], idx: &[usize]) -> Vec<f64> {
    idx.iter().map(|k| r[*k]).collect()
}
