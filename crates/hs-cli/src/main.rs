//! `healthsim-cli`: run, compare, calibrate, replay and search from the command line.

mod calibrate;

use hs_core::metrics::{Aggregate, PairedDifference, RunResult, paired_difference};
use hs_core::scenario::Scenario;
use hs_sim::search::{NoSurrogate, OBJECTIVES, SearchConfig, run_search};
use hs_sim::{PhaseTimes, SimOptions, load_params, run_scenario};
use std::collections::BTreeMap;
use std::path::PathBuf;

const HELP: &str = "healthsim-cli: run the health-system simulation from the command line.

USAGE
  healthsim-cli run <scenario.toml> [options]         run a scenario and print a summary
  healthsim-cli compare <a.toml> <b.toml> [options]   run both with the same seeds and print paired differences (A minus B)
  healthsim-cli calibrate [scenario.toml] [options]   score a scenario against calibration targets (see `calibrate --help`)
  healthsim-cli replay <results.json> [scenario.toml] show a saved run; with a scenario, re-run and check it is identical
  healthsim-cli search [scenario.toml] [options]      search policy space and write candidates and noteworthy findings
  healthsim-cli bundle [scenarios-dir] [options]      run every scenario in the directory (default scenarios/) with shared seeds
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
    const FLAGS: [&str; 3] = ["--timings", "--quiet", "--help"];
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
    if let Some(v) = o.num::<u32>("--years")? {
        s.years = v;
    }
    if let Some(v) = o.num::<u32>("--warmup")? {
        s.warmup_years = v;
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

fn cmd_compare(o: &Opts) -> Result<(), String> {
    let (pa, pb) = (o.pos.first().ok_or("compare needs two scenario files")?, o.pos.get(1).ok_or("compare needs two scenario files")?);
    let (a, b) = (load_scenario(pa, o)?, load_scenario(pb, o)?);
    if a.seed != b.seed {
        eprintln!("warning: the scenarios have different seeds ({} and {}), so runs are not paired", a.seed, b.seed);
    }
    let p = params(o)?;
    let (ra, ta) = run_it(&a, &p, o)?;
    let (rb, tb) = run_it(&b, &p, o)?;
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
    let computed = outcomes.iter().filter(|x| x.sim.is_some()).count();
    let passed = outcomes.iter().filter(|x| x.pass == Some(true)).count();
    let nm = outcomes.iter().filter(|x| x.not_modelled).count();
    println!("{passed} of {computed} computed targets pass; {} not computed; {nm} not modelled. Report: {out}", outcomes.len() - computed - nm);
    for x in outcomes.iter().filter(|x| x.pass == Some(false)) {
        println!("  FAIL {:44} target {:>12.4} simulated {:>12.4}", x.target.id, x.target.value, x.sim.unwrap_or(f64::NAN));
    }
    if o.flag("--timings") {
        print_times(&times);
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
    let scenarios = hs_sim::bundle::standard_scenarios(dir).map_err(|e| e.to_string())?;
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
            "replay" => cmd_replay(&o),
            "search" => cmd_search(&o),
            "bundle" => cmd_bundle(&o),
            other => Err(format!("unknown command `{other}`; try --help")),
        }),
    };
    if let Err(e) = result {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}
