//! `healthsim-cli`: run, compare, calibrate, replay and search from the command line.

mod calibrate;
mod fit;
mod forecast;

use hs_core::metrics::{Aggregate, PairedDifference, RunResult, paired_difference};
use hs_core::scenario::Scenario;
use hs_sim::search::{NoSurrogate, OBJECTIVES, SearchConfig, run_search};
use hs_sim::{PhaseTimes, SimOptions, load_params, run_scenario};
use std::collections::BTreeMap;
use std::path::PathBuf;

const HELP: &str = "healthsim-cli: run the health-system simulation from the command line.

USAGE
  healthsim-cli forecast <scenario.toml> --origin YEAR [--information unchanged|policy|outlook|supplied|all] [--outlook FILE] [--observations FILE] [--out FILE]
                                                     forecast the following calendar year (forecast --help)
  healthsim-cli run <scenario.toml> [options]         run a scenario and print a summary
  healthsim-cli compare <a.toml> <b.toml> [options]   run both with the same seeds and print paired differences (A minus B)
  healthsim-cli compare <history.toml> --freeze-after YEAR   compare rollout with end-of-year policy and dated parameters held fixed
  healthsim-cli calibrate [scenario.toml] [options]   score a scenario against calibration targets (see `calibrate --help`)
  healthsim-cli fit [scenario.toml] [options]         fit free parameters to the calibration targets by history matching (see `fit --help`)
  healthsim-cli replay <results.json> [scenario.toml] show a saved run; with a scenario, re-run and check it is identical
  healthsim-cli search [scenario.toml] [options]      search policy space and write candidates and noteworthy findings
  healthsim-cli bundle [scenarios-dir] [options]      run every scenario in the directory (default scenarios/) with shared seeds
  healthsim-cli sweep [scenario.toml] [options]       run a fixed sample of policy-lever combinations for the web page
                                                      and write the precomputed results the web app opens with

COMMON OPTIONS
  --runs N        Monte-Carlo runs (overrides the scenario)
  --people N      simulated people (overrides the scenario)
  --years N       measured years (overrides the scenario)
  --warmup N      warm-up years (overrides the scenario)
  --seed N        base seed (overrides the scenario)
  --set KEY=VALUE parameter override (repeatable; must lie inside the parameter's range)
  --params DIR    parameter directory (default: the workspace params/)
  --out PATH      where to write results (run: JSON array of runs; compare: paired difference JSON)
  --timings       print where the wall time went, by phase
  --quiet         no progress messages

BUNDLE OPTIONS (defaults: 20000 people, 2 runs, 20 years, 4 life histories per run; see docs/WEB.md)
  --people N --runs N --years N --life-histories N --params DIR
  --out DIR       where to write index.json and one <scenario>.json each (default crates/hs-app/assets/results)

SEARCH OPTIONS
  --candidates N  random candidates besides the structured ones (default 40)
  --draws N       assumption draws for the robustness check (default 6, 0 = skip)
  --screen-years N  measured years in the cheap first stage (default 2)
  --objectives A,B,..  objectives to minimise (default: spending_per_capita,deaths_per_100k,uninsured_rate)
                  keys: spending_per_capita deaths_per_100k uninsured_rate forgone_needs_per_100k
                  medical_bankruptcies_per_100k admin_share
";

const FIT_HELP: &str = "healthsim-cli fit [scenario.toml] [options]

Searches the parameters' sourced ranges for settings that bring the model within the calibration targets, by
history matching in waves (see docs/FIT.md). Scores each point per target by implausibility and writes, in --out:
  evals.jsonl   every evaluation (parameter values, per-target model value, implausibility, pass); appended as they finish
  summary.md    best point, pass counts, and the table of targets no evaluated point reached
  best/params/  a copy of the parameter directory with the best point written in (use with `calibrate --params`)
  best/fit_overlay.toml   the fitted values with default and range
Options:
  --out DIR           output directory (required)
  --params DIR        parameter directory (default: the workspace params/)
  --targets FILE      targets (repeatable; default calibration/targets_2019.toml)
  --people N --runs N size of a screening evaluation (default 10000 x 1)
  --budget N          screening evaluations in total (default 64), spread over --waves W (default 4)
  --confirm-top N     re-run the N most promising points at --confirm-people (default 30000) x --confirm-runs (default 2)
  --cutoff X          implausibility cutoff (default 3); --rank K uses the K-th largest value (default 2)
  --free FILE         parameter keys to vary, one per line (# comments); default: Assumption-graded or tunable parameters
                      in --free-prefix (default coverage.,market.), minus structural ones; --max-free N keeps a random N
  --seed N            seed of the sampler and of the simulation (common random numbers: every point uses the same run seeds)
  --threads N         CPU threads (default all); points are evaluated in parallel, `runs` threads each
  --resume            continue the fit in --out (same settings required)
  --years N, --warmup N   as for run
  --quiet
";

const CALIBRATE_HELP: &str = "healthsim-cli calibrate [scenario.toml] [options]

Runs the scenario (default scenarios/history/us_2019_2023.toml, whose measured year 0 is 2019) and scores it against
calibration targets (default calibration/targets_2019.toml; --targets FILE may be given more than once).
Options: --runs --people --years --warmup --seed --set --params --quiet --timings, and
  --report PATH   where to write the report (default calibration/report-<date>.md)

A target passes when the mean over runs is within its `tolerance` (relative to `value`) or `abs_tolerance`,
or inside `[low, high]`. Targets the model cannot compute are reported as \"not computed\".

Metrics: a YearMetrics field name (money fields in cents, as in the targets files; `avg_unemployment_rate` is
`macro.unemployment_rate`), or `derived:<name>` computed from YearMetrics and the group results:
";

struct Opts {
    pos: Vec<String>,
    kv: BTreeMap<String, Vec<String>>,
    flags: Vec<String>,
}

fn parse(args: &[String]) -> Result<Opts, String> {
    const FLAGS: [&str; 4] = ["--timings", "--quiet", "--help", "--resume"];
    let mut o = Opts { pos: vec![], kv: BTreeMap::new(), flags: vec![] };
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if FLAGS.contains(&a.as_str()) {
            o.flags.push(a.clone());
        } else if a.starts_with("--") {
            let v = args.get(i + 1).ok_or_else(|| format!("{a} needs a value"))?;
            o.kv.entry(a.clone()).or_default().push(v.clone());
            i += 1;
        } else {
            o.pos.push(a.clone());
        }
        i += 1;
    }
    Ok(o)
}

impl Opts {
    fn flag(&self, f: &str) -> bool {
        self.flags.iter().any(|x| x == f)
    }
    fn get(&self, k: &str) -> Option<&str> {
        self.kv.get(k).and_then(|v| v.last()).map(String::as_str)
    }
    fn num<T: std::str::FromStr>(&self, k: &str) -> Result<Option<T>, String> {
        self.get(k).map(|v| v.parse::<T>().map_err(|_| format!("{k}: `{v}` is not a number"))).transpose()
    }
}

fn load_scenario(path: &str, o: &Opts) -> Result<Scenario, String> {
    let mut s = Scenario::load(path).map_err(|e| e.to_string())?;
    if let Some(v) = o.num::<u32>("--runs")? {
        s.runs = v;
    }
    if let Some(v) = o.num::<u32>("--people")? {
        s.population_size = v;
    }
    if let Some(v) = o.num::<u32>("--warmup")? {
        s.warmup_years = v;
    }
    if let Some(years) = o.num::<u32>("--years")? {
        if years > 0 && years < s.years && let Some(start) = s.start_year {
            let last = start.checked_add(years as i32 - 1).ok_or("calendar year overflow")?;
            s = frozen_history(&s, last)?;
            s.macro_spec.shocks.retain(|sh| sh.month.0 < (s.warmup_years + years) * 12);
        }
        s.years = years;
    }
    if let Some(v) = o.num::<u64>("--seed")? {
        s.seed = v;
    }
    for kv in o.kv.get("--set").into_iter().flatten() {
        let (k, v) = kv.split_once('=').ok_or_else(|| format!("--set {kv}: expected KEY=VALUE"))?;
        s.param_overrides.insert(k.to_string(), v.parse().map_err(|_| format!("--set {kv}: value is not a number"))?);
    }
    s.validate().map_err(|e| e.to_string())?;
    Ok(s)
}

fn params(o: &Opts) -> Result<hs_core::params::ParamSet, String> {
    let dir = o.get("--params").map(PathBuf::from).unwrap_or_else(hs_sim::default_params_dir);
    load_params(dir).map_err(|e| e.to_string())
}

fn run_it(s: &Scenario, base: &hs_core::params::ParamSet, o: &Opts) -> Result<(Vec<RunResult>, PhaseTimes), String> {
    let opts = SimOptions { timings: o.flag("--timings"), ..Default::default() };
    let quiet = o.flag("--quiet");
    let started = std::time::Instant::now();
    let last = std::sync::atomic::AtomicU32::new(0);
    let name = s.name.clone();
    let progress = move |run: u32, f: f32| {
        if !quiet && f >= 0.999 && last.swap(run + 1, std::sync::atomic::Ordering::Relaxed) <= run {
            eprintln!("  {name}: run {} finished ({:.0}s)", run + 1, started.elapsed().as_secs_f64());
        }
        true
    };
    if !quiet {
        eprintln!("{}: {} runs of {} people in {} regions (scenario asks for {}), {} warm-up + {} measured years", s.name, s.runs, s.population_size, hs_sim::effective_regions(s), s.regions, s.warmup_years, s.years);
    }
    run_scenario(s, base, &opts, &progress).map_err(|e| e.to_string())
}

fn print_times(t: &PhaseTimes) {
    let total: f64 = t.0.iter().filter(|(k, _)| !k.contains('.')).map(|(_, v)| v.as_secs_f64()).sum();
    println!("\nWhere the time went (summed over runs; `market.*` are inside resolve and the market steps):");
    let mut v: Vec<_> = t.0.iter().collect();
    v.sort_by(|a, b| b.1.cmp(a.1));
    for (k, d) in v {
        println!("  {k:26} {:9.2}s {:5.1}%", d.as_secs_f64(), 100.0 * d.as_secs_f64() / total.max(1e-9));
    }
}

const SUMMARY: [(&str, &str); 10] = [
    ("spending_per_capita", "spending per person ($)"),
    ("uninsured_rate", "uninsured share"),
    ("underinsured_rate", "underinsured share"),
    ("deaths_attributable_to_forgone_care", "deaths from forgone care"),
    ("forgone.total", "forgone needs"),
    ("medical_bankruptcies", "medical bankruptcies"),
    ("admin_share", "admin share of cost"),
    ("provider_count", "providers"),
    ("firm_count", "risk-bearing firms"),
    ("macro.unemployment_rate", "unemployment rate"),
];

fn print_summary(runs: &[RunResult], start_year: Option<i32>) -> Result<(), String> {
    let agg = Aggregate::from_runs(runs).map_err(|e| e.to_string())?;
    let years = agg.metrics.values().next().map_or(0, Vec::len);
    print!("{:38}", format!("{} ({} runs)", agg.scenario_name, agg.runs));
    for y in 0..years {
        print!("{:>12}", start_year.map_or(format!("year {y}"), |s| (s + y as i32).to_string()));
    }
    println!();
    for (k, label) in SUMMARY {
        if let Some(v) = agg.series(k) {
            print!("{label:38}");
            for s in v {
                print!("{:>12}", if s.mean.abs() < 10.0 { format!("{:.4}", s.mean) } else { format!("{:.0}", s.mean) });
            }
            println!();
        }
    }
    Ok(())
}

fn print_paired(d: &PairedDifference, start_year: Option<i32>) {
    println!("\n{} minus {} ({} paired runs, same seeds). Mean difference, with 5th to 95th percentile of the per-run differences:", d.a_name, d.b_name, d.pairs);
    for (k, label) in SUMMARY {
        if let Some(v) = d.metrics.get(k) {
            println!("{label}");
            for (y, s) in v.iter().enumerate() {
                println!("    {:>8}  {:>12.4}  [{:.4}, {:.4}]  A greater in {:.0}% of pairs", start_year.map_or(format!("year {y}"), |s| (s + y as i32).to_string()), s.diff.mean, s.diff.p5, s.diff.p95, s.share_a_greater * 100.0);
            }
        }
    }
}

fn write_json<T: serde::Serialize>(path: &str, v: &T) -> Result<(), String> {
    if let Some(p) = std::path::Path::new(path).parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(p).map_err(|e| e.to_string())?;
    }
    let f = std::fs::File::create(path).map_err(|e| format!("{path}: {e}"))?;
    serde_json::to_writer(std::io::BufWriter::new(f), v).map_err(|e| e.to_string())
}

fn cmd_run(o: &Opts) -> Result<(), String> {
    let path = o.pos.first().ok_or("run needs a scenario file")?;
    let s = load_scenario(path, o)?;
    let (runs, times) = run_it(&s, &params(o)?, o)?;
    print_summary(&runs, s.start_year)?;
    if let Some(out) = o.get("--out") {
        write_json(out, &runs)?;
        eprintln!("wrote {out}");
    }
    if o.flag("--timings") {
        print_times(&times);
    }
    Ok(())
}

/// Keep macro conditions and the simulation clock running while holding the dated
/// policy inputs (including parameter schedules) at the end of the specified year.
fn frozen_history(original: &Scenario, year: i32) -> Result<Scenario, String> {
    let first = original.month0_year().ok_or("--freeze-after requires a dated scenario")?;
    if year < first || i64::from(year) >= i64::from(first) + i64::from(original.total_months() / 12) - 1 {
        return Err("--freeze-after needs a year inside the simulation with a later year to compare".into());
    }
    policy_through(original, year)
}

fn policy_through(original: &Scenario, year: i32) -> Result<Scenario, String> {
    let first = original.month0_year().ok_or("policy cutoff requires a dated scenario")?;
    let boundary = u32::try_from((i64::from(year) - i64::from(first) + 1) * 12).map_err(|_| "invalid policy cutoff")?;
    let mut frozen = original.clone();
    let changes = original.policy.changes().iter().take_while(|c| c.month.0 < boundary).cloned().collect();
    frozen.policy = hs_core::policy::PolicyTimeline::new(original.policy.initial().clone(), changes).map_err(|e| e.to_string())?;
    original.param_events().map_err(|e| e.to_string())?;
    for schedule in &mut frozen.param_schedule {
        schedule.values.retain(|y, _| y.parse::<i32>().is_ok_and(|y| y <= year));
    }
    frozen.state_medicaid_through = frozen.state_medicaid_through.map(|last| last.min(year));
    Ok(frozen)
}

fn cmd_compare(o: &Opts) -> Result<(), String> {
    let a = load_scenario(o.pos.first().ok_or("compare needs a scenario")?, o)?;
    let freeze = o.num::<i32>("--freeze-after")?;
    let b = match (freeze, o.pos.get(1)) {
        (Some(year), None) => frozen_history(&a, year)?,
        (None, Some(path)) => load_scenario(path, o)?,
        _ => return Err("compare takes two scenarios, or one historical scenario with --freeze-after YEAR".into()),
    };
    if a.seed != b.seed {
        eprintln!("warning: the scenarios have different seeds ({} and {}), so runs are not paired", a.seed, b.seed);
    }
    let p = params(o)?;
    let (ra, ta) = run_it(&a, &p, o)?;
    let (mut rb, tb) = run_it(&b, &p, o)?;
    if let Some(year) = freeze {
        // Rename only the output. All streams, including market and choice draws,
        // are keyed by the original scenario name while both branches run.
        for run in &mut rb { run.scenario_name = format!("{} (policy through {year})", b.name); }
    }
    print_summary(&ra, a.start_year)?;
    println!();
    print_summary(&rb, b.start_year)?;
    let d = paired_difference(&ra, &rb).map_err(|e| e.to_string())?;
    print_paired(&d, a.start_year);
    if let Some(out) = o.get("--out") {
        write_json(out, &d)?;
        eprintln!("wrote {out}");
    }
    if o.flag("--timings") {
        let mut t = ta;
        t.merge(&tb);
        print_times(&t);
    }
    Ok(())
}

fn cmd_calibrate(o: &Opts) -> Result<(), String> {
    if o.flag("--help") {
        print!("{CALIBRATE_HELP}");
        for (n, d) in calibrate::DERIVED {
            println!("  derived:{n:48} {d}");
        }
        println!("\nMetrics the model cannot produce are reported as \"not modelled\" with a reason:");
        for (n, d) in calibrate::NOT_MODELLED {
            println!("  derived:{n:48} {d}");
        }
        println!("\nOther derived metrics named in the targets files are reported as \"not computed\".");
        return Ok(());
    }
    let path = o.pos.first().map_or("scenarios/history/us_2019_2023.toml", String::as_str);
    let mut s = load_scenario(path, o)?;
    if s.start_year.is_none() {
        s.start_year = Some(2019);
    }
    let files: Vec<&str> = o.kv.get("--targets").map(|v| v.iter().map(String::as_str).collect()).unwrap_or_else(|| vec!["calibration/targets_2019.toml"]);
    let mut targets = Vec::new();
    for f in &files {
        targets.extend(calibrate::load_targets(f)?);
    }
    let (runs, times) = run_it(&s, &params(o)?, o)?;
    let outcomes = calibrate::evaluate(&targets, &runs, s.start_year);
    let date = hs_sim::timestamp();
    let text = calibrate::report(&s.name, runs.len(), s.population_size, &outcomes, &date);
    let out = o.get("--report").map(String::from).unwrap_or_else(|| format!("calibration/report-{}.md", &date[..8]));
    std::fs::write(&out, &text).map_err(|e| format!("{out}: {e}"))?;
    println!("{} Report: {out}", calibrate::headline(&outcomes));
    for x in outcomes.iter().filter(|x| !x.target.informational() && x.pass == Some(false)) {
        println!("  FAIL {:44} target {:>12.4} simulated {:>12.4}", x.target.id, x.target.value, x.sim.unwrap_or(f64::NAN));
    }
    if o.flag("--timings") {
        print_times(&times);
    }
    Ok(())
}

fn cmd_fit(o: &Opts) -> Result<(), String> {
    if o.flag("--help") {
        print!("{FIT_HELP}");
        return Ok(());
    }
    let out = PathBuf::from(o.get("--out").ok_or("fit needs --out DIR")?);
    let path = o.pos.first().map_or("scenarios/history/us_2019_2023.toml", String::as_str);
    // The scenario's own people and runs are replaced by the screening size below.
    let mut s = load_scenario(path, o)?;
    if s.start_year.is_none() {
        s.start_year = Some(2019);
    }
    let files: Vec<&str> = o.kv.get("--targets").map(|v| v.iter().map(String::as_str).collect()).unwrap_or_else(|| vec!["calibration/targets_2019.toml"]);
    let mut targets = Vec::new();
    for f in &files {
        targets.extend(calibrate::load_targets(f)?);
    }
    targets.retain(|t| !t.informational());
    if targets.is_empty() {
        return Err("fit needs at least one scored target".into());
    }
    let params_dir = o.get("--params").map(PathBuf::from).unwrap_or_else(hs_sim::default_params_dir);
    let base = params(o)?;
    let prefixes: Vec<String> = o.get("--free-prefix").map(|v| v.split(',').map(String::from).collect()).unwrap_or_else(|| fit::DEFAULT_PREFIXES.iter().map(|x| x.to_string()).collect());
    let seed = s.seed;
    let free = fit::select_free(&base, o.get("--free"), &prefixes, o.num::<usize>("--max-free")?.unwrap_or(0), seed)?;
    let screen = (o.num::<u32>("--people")?.unwrap_or(10_000), o.num::<u32>("--runs")?.unwrap_or(1));
    let confirm = (o.num::<u32>("--confirm-people")?.unwrap_or(30_000), o.num::<u32>("--confirm-runs")?.unwrap_or(2));
    let waves = o.num::<usize>("--waves")?.unwrap_or(4).max(1);
    let budget = o.num::<usize>("--budget")?.unwrap_or(64);
    if budget < waves {
        return Err(format!("--budget {budget} is smaller than --waves {waves}"));
    }
    let plan = fit::Plan { budget, waves, cutoff: o.num::<f64>("--cutoff")?.unwrap_or(3.0), rank: o.num::<usize>("--rank")?.unwrap_or(2).max(1), seed, confirm_top: o.num::<usize>("--confirm-top")?.unwrap_or(0), screen, confirm };
    let threads = o.num::<usize>("--threads")?.unwrap_or_else(hs_core::par::cores).max(1);
    let label = format!("Scenario `{}`, targets {}, base parameters {}, seed {}, {} measured years.", s.name, files.join(", "), params_dir.display(), seed, s.years);
    let job = fit::Job { plan, free, targets, out, params_dir, threads, resume: o.flag("--resume"), label, quiet: o.flag("--quiet") };
    if !job.quiet {
        eprintln!("fit: {} free parameters, {} targets, {} screening evaluations in {} waves ({} people x {} runs), {} threads", job.free.len(), job.targets.len(), budget, waves, screen.0, screen.1, threads);
    }
    let opts = SimOptions::default();
    let eval = |p: &[f64], (people, runs): (u32, u32)| -> Result<Vec<fit::Obs>, String> {
        let mut sc = s.clone();
        sc.population_size = people;
        sc.runs = runs;
        for (f, v) in job.free.iter().zip(p) {
            sc.param_overrides.insert(f.key.clone(), *v);
        }
        let (results, _) = run_scenario(&sc, &base, &opts, &|_, _| true).map_err(|e| e.to_string())?;
        Ok(fit::observe(&job.targets, &results, sc.start_year))
    };
    let recs = fit::run_fit(&job, &eval)?;
    let best = recs.iter().filter(|r| r.stage == "confirm").chain(recs.iter().filter(|r| r.stage == "screen")).max_by_key(|r| (r.stage == "confirm", r.passed));
    if let Some(b) = best {
        println!("{} evaluations. Best by pass count: evaluation {} ({}), {} of {} computed targets pass. Summary: {}/summary.md; overlay: {}/best/params", recs.len(), b.id, b.stage, b.passed, b.computed, job.out.display(), job.out.display());
    }
    Ok(())
}

fn cmd_replay(o: &Opts) -> Result<(), String> {
    let path = o.pos.first().ok_or("replay needs a results file")?;
    let text = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
    let runs: Vec<RunResult> = serde_json::from_str::<Vec<RunResult>>(&text).or_else(|_| serde_json::from_str::<RunResult>(&text).map(|r| vec![r])).map_err(|e| format!("{path}: {e}"))?;
    let start = o.pos.get(1).map(|p| load_scenario(p, o)).transpose()?;
    print_summary(&runs, start.as_ref().and_then(|s| s.start_year))?;
    if let Some(r) = runs.first() {
        let events: usize = r.life_histories.iter().map(|h| h.events.len()).sum();
        println!("\nrun {}: seed {}, {} life histories ({events} events), {} market events", r.run_index, r.seed, r.life_histories.len(), r.market_history.events.len());
    }
    if let Some(s) = start {
        let base = params(o)?;
        let mut bad = 0;
        for r in &runs {
            let (again, _) = hs_sim::run_one(&s, &base, r.run_index, &SimOptions::default()).map_err(|e| e.to_string())?;
            let same = serde_json::to_string(&again).map_err(|e| e.to_string())? == serde_json::to_string(r).map_err(|e| e.to_string())?;
            println!("replay of run {}: {}", r.run_index, if same { "identical" } else { "DIFFERENT" });
            bad += !same as u32;
        }
        if bad > 0 {
            return Err(format!("{bad} run(s) did not replay identically (was the scenario or the parameters changed?)"));
        }
    }
    Ok(())
}

fn cmd_search(o: &Opts) -> Result<(), String> {
    let path = o.pos.first().map_or("scenarios/baseline_us.toml", String::as_str);
    let mut s = load_scenario(path, o)?;
    if o.get("--people").is_none() {
        s.population_size = s.population_size.min(5_000);
    }
    if o.get("--years").is_none() {
        s.years = s.years.min(5);
    }
    if o.get("--warmup").is_none() {
        s.warmup_years = s.warmup_years.min(3);
    }
    if o.get("--runs").is_none() {
        s.runs = s.runs.min(4);
    }
    let objectives: Vec<String> = o.get("--objectives").map(|v| v.split(',').map(String::from).collect()).unwrap_or_else(|| vec!["spending_per_capita".into(), "deaths_per_100k".into(), "uninsured_rate".into()]);
    for k in &objectives {
        if !OBJECTIVES.contains(&k.as_str()) {
            return Err(format!("unknown objective `{k}`"));
        }
    }
    let cfg = SearchConfig {
        runs: s.runs,
        random: o.num::<usize>("--candidates")?.unwrap_or(40),
        screen_years: o.num::<u32>("--screen-years")?.unwrap_or(2),
        keep: 0.5,
        draws: o.num::<u32>("--draws")?.unwrap_or(6),
        seed: s.seed,
        objectives,
        scenario: s,
    };
    let quiet = o.flag("--quiet");
    let say = move |m: &str| {
        if !quiet {
            eprintln!("{m}");
        }
    };
    let opts = SimOptions { timings: false, ..Default::default() };
    let (results, _) = run_search(&cfg, &params(o)?, &opts, &NoSurrogate, &say).map_err(|e| e.to_string())?;
    let out = o.get("--out").map(String::from).unwrap_or_else(|| "search/latest.json".into());
    write_json(&out, &results)?;
    let nd = results.candidates.iter().filter(|c| c.non_dominated).count();
    println!("{} candidates, {} non-dominated, {} noteworthy findings. Wrote {out}", results.candidates.len(), nd, results.noteworthy.len());
    for n in results.noteworthy.iter().take(12) {
        println!("  [{:?}] {}", n.kind, n.explanation);
    }
    Ok(())
}

fn cmd_sweep(o: &Opts) -> Result<(), String> {
    use hs_sim::sweep;
    let path = o.pos.first().map_or("scenarios/baseline_us.toml", String::as_str);
    let mut s = load_scenario(path, o)?;
    if o.get("--people").is_none() {
        s.population_size = 5_000;
    }
    if o.get("--years").is_none() {
        s.years = 5;
    }
    if o.get("--warmup").is_none() {
        s.warmup_years = s.warmup_years.min(3);
    }
    if o.get("--runs").is_none() {
        s.runs = 2;
    }
    let count = o.num::<usize>("--count")?.unwrap_or(2_000);
    let (i, n) = match o.get("--shard") {
        None => (0, 1),
        Some(v) => {
            let (a, b) = v.split_once('/').ok_or_else(|| format!("--shard {v}: expected i/n, for example 3/16"))?;
            let (a, b) = (a.parse::<u32>().map_err(|e| e.to_string())?, b.parse::<u32>().map_err(|e| e.to_string())?);
            if b == 0 || a >= b {
                return Err(format!("--shard {v}: need 0 <= i < n"));
            }
            (a, b)
        }
    };
    let space = hs_sim::search::standard_space();
    let all = sweep::sample(&space, count, s.seed);
    let mine = sweep::shard_of(&all, i, n);
    let quiet = o.flag("--quiet");
    if !quiet {
        eprintln!("sweep shard {i}/{n}: {} of {} combinations, {} runs of {} people, {} years each", mine.len(), all.len(), s.runs, s.population_size, s.years);
    }
    let opts = SimOptions { timings: false, ..Default::default() };
    let warm = hs_sim::search::warm_worlds(&s, &params(o)?, s.runs, &opts).map_err(|e| e.to_string())?;
    let total = mine.len() * warm.len();
    let started = std::time::Instant::now();
    let progress = |k: usize| {
        if !quiet && (k % 20 == 0 || k == total) {
            eprintln!("  {k}/{total} ({:.0}s)", started.elapsed().as_secs_f64());
        }
    };
    let points = sweep::run_points(&space, &mine, &warm, s.years, s.population_size, &progress).map_err(|e| e.to_string())?;
    let shard = sweep::SweepShard {
        created: hs_sim::timestamp(),
        people: s.population_size,
        years: s.years,
        runs: s.runs,
        shard: (i, n),
        sample: all.len(),
        dims: sweep::dims_of(&space),
        points,
    };
    let out = o.get("--out").map(String::from).unwrap_or_else(|| format!("search/sweep-{i}-of-{n}.json"));
    write_json(&out, &shard)?;
    println!("wrote {out}: {} combinations", shard.points.len());
    Ok(())
}

fn cmd_bundle(o: &Opts) -> Result<(), String> {
    let dir = o.pos.first().map_or("scenarios", String::as_str);
    let mut opts = hs_sim::bundle::BundleOptions::default();
    if let Some(v) = o.num::<u32>("--people")? {
        opts.people = v;
    }
    if let Some(v) = o.num::<u32>("--runs")? {
        opts.runs = v;
    }
    if let Some(v) = o.num::<u32>("--years")? {
        opts.years = v;
    }
    if let Some(v) = o.num::<u32>("--life-histories")? {
        opts.life_history_sample = v;
    }
    let out = o.get("--out").unwrap_or("crates/hs-app/assets/results");
    let mut scenarios = hs_sim::bundle::standard_scenarios(dir).map_err(|e| e.to_string())?;
    // `--only a,b` runs part of the bundle (one machine per scenario); every part keeps the reference's seed so
    // the parts still pair, and web/merge_results.py joins their index files.
    if let Some(only) = o.get("--only") {
        let seed = scenarios[0].seed;
        let keep: Vec<&str> = only.split(',').map(str::trim).collect();
        scenarios.retain(|s| keep.contains(&s.name.as_str()));
        if scenarios.is_empty() {
            return Err(format!("--only {only}: no such scenario in {dir}"));
        }
        for s in &mut scenarios {
            s.seed = seed;
        }
    }
    let quiet = o.flag("--quiet");
    if !quiet {
        eprintln!("bundling {} scenarios from {dir}: {} runs of {} people, {} years each, seed shared with {}", scenarios.len(), opts.runs, opts.people, opts.years, scenarios[0].name);
    }
    let started = std::time::Instant::now();
    let last = std::sync::Mutex::new(String::new());
    let progress = |name: &str, run: u32, f: f32| {
        if !quiet && f >= 0.999 {
            let key = format!("{name}/{run}");
            if let Ok(mut l) = last.lock()
                && *l != key
            {
                eprintln!("  {name}: run {} finished ({:.0}s)", run + 1, started.elapsed().as_secs_f64());
                *l = key;
            }
        }
        true
    };
    let bundle = hs_sim::bundle::build(scenarios, &params(o)?, &opts, &progress).map_err(|e| e.to_string())?;
    let index = bundle.write_dir(out).map_err(|e| e.to_string())?;
    eprintln!("wrote {out}/index.json and {} scenario files ({:.1} MB)", index.sets.len(), index.sets.iter().map(|s| s.bytes).sum::<u64>() as f64 / 1e6);
    Ok(())
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some((cmd, rest)) = args.split_first() else {
        print!("{HELP}");
        return;
    };
    let result = match cmd.as_str() {
        "--help" | "-h" | "help" => {
            print!("{HELP}");
            Ok(())
        }
        c => parse(rest).and_then(|o| match c {
            "run" => cmd_run(&o),
            "compare" => cmd_compare(&o),
            "calibrate" => cmd_calibrate(&o),
            "forecast" => forecast::command(&o),
            "fit" => cmd_fit(&o),
            "replay" => cmd_replay(&o),
            "search" => cmd_search(&o),
            "bundle" => cmd_bundle(&o),
            "sweep" => cmd_sweep(&o),
            other => Err(format!("unknown command `{other}`; try --help")),
        }),
    };
    if let Err(e) = result {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod history_tests {
    use super::*;

    #[test]
    fn pre_reform_fit_stops_before_implementation() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scenarios/history/us_2012_2019_aca.toml");
        let opts = parse(&["--years".to_string(), "2".to_string()]).unwrap();
        let s = load_scenario(path.to_str().unwrap(), &opts).unwrap();
        assert_eq!(s.total_months(), 48);
        assert_eq!(s.state_medicaid_through, Some(2013));
        assert!(s.param_events().unwrap().iter().all(|(m, _)| m.0 < 48));
        assert!(s.policy.changes().iter().all(|c| c.month.0 < 48));
    }

    #[test]
    fn frozen_control_shares_pre_reform_institutions_and_random_streams() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scenarios/history/us_2012_2019_aca.toml");
        let actual = Scenario::load(path).unwrap();
        let frozen = frozen_history(&actual, 2013).unwrap();
        assert_eq!(actual.name, frozen.name);
        assert_eq!(actual.seed, frozen.seed);
        assert_eq!(actual.macro_spec, frozen.macro_spec);
        assert_eq!(frozen.state_medicaid_through, Some(2013));
        let last = hs_core::units::Month(47);
        assert_eq!(frozen.policy.policy_at(last), actual.policy.policy_at(last));
        assert_eq!(frozen.policy.policy_at(last), frozen.policy.policy_at(last + 1));
        assert_ne!(actual.policy.policy_at(last + 1), frozen.policy.policy_at(last + 1));
        assert_eq!(actual.param_events().unwrap().into_iter().filter(|(m, _)| *m <= last).collect::<Vec<_>>(), frozen.param_events().unwrap());
    }
}
