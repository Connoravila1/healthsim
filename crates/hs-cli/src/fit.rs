//! `healthsim-cli fit`: history matching of model parameters against calibration targets.
//!
//! Waves of points are drawn inside the parameters' sourced `[low, high]` ranges (wave 1 over the whole
//! range by Latin hypercube, later waves inside the bounding box of the points no target finds implausible,
//! with some exploration outside it), each point is scored target by target with an implausibility measure,
//! and every evaluation is appended to `evals.jsonl` as it finishes so a killed run loses little and
//! `--resume` continues. Targets that no evaluated point gets near are reported separately: they point to a
//! wrong mechanism rather than a mistuned number.

use crate::calibrate::{self, Target};
use hs_core::params::{Evidence, ParamSet};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

/// Implausibility is clipped here in the weighted score so one hopeless target cannot hide the rest.
const SCORE_CLIP: f64 = 10.0;
/// Share of each later wave drawn from the whole parameter space instead of the non-implausible region.
const EXPLORE: f64 = 0.25;
/// The non-implausible box is widened by this share of its width on each side.
const BOX_MARGIN: f64 = 0.10;

// ---------------------------------------------------------------------------------------------- random

/// SplitMix64: a small, fast generator whose streams are fixed by a seed (no extra dependency).
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64, wave: u64, stream: u64) -> Rng {
        let mut r = Rng(seed ^ 0x9E37_79B9_7F4A_7C15u64.wrapping_mul(wave + 1) ^ 0xD1B5_4A32_D192_ED03u64.wrapping_mul(stream + 1));
        r.next_u64();
        r
    }
    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    /// Uniform in `[0, 1)`.
    pub fn unit(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next_u64() % n.max(1) as u64) as usize
    }
}

/// Latin hypercube sample of `n` points in `d` dimensions on the unit cube: in every dimension exactly one
/// point falls in each of the `n` equal strata.
pub fn lhs(n: usize, d: usize, rng: &mut Rng) -> Vec<Vec<f64>> {
    let mut pts = vec![vec![0.0; d]; n];
    for j in 0..d {
        let mut perm: Vec<usize> = (0..n).collect();
        for i in (1..n).rev() {
            perm.swap(i, rng.below(i + 1));
        }
        for (i, p) in pts.iter_mut().enumerate() {
            p[j] = (perm[i] as f64 + rng.unit()) / n as f64;
        }
    }
    pts
}

// ---------------------------------------------------------------------------------------------- parameters

/// One parameter the fit may vary.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Free {
    pub key: String,
    pub low: f64,
    pub high: f64,
    pub default: f64,
    pub evidence: Evidence,
}

/// Units that mark discrete or structural quantities, which a continuous search should not vary.
const STRUCTURAL_UNITS: [&str; 5] = ["enterprises", "month of year", "risk class", "designs per", "members"];
/// Domains searched by default: the market and coverage layers, where the unfitted numbers sit. The macro
/// paths, the policy switches and the health and population baselines are not searched unless named.
pub const DEFAULT_PREFIXES: [&str; 2] = ["coverage.", "market."];

fn tunable(p: &hs_core::params::Param) -> bool {
    p.note.to_lowercase().contains("tunable") || p.source.to_lowercase().contains("tunable")
}

/// The parameters to vary. With `file` (one key per line, `#` comments) exactly those keys; otherwise every
/// parameter in `prefixes` with `low < high` that is graded Assumption or marked tunable in its note, minus
/// structural ones. `max_free` (0 = no limit) keeps a seeded random subset.
pub fn select_free(params: &ParamSet, file: Option<&str>, prefixes: &[String], max_free: usize, seed: u64) -> Result<Vec<Free>, String> {
    let mk = |p: &hs_core::params::Param| Free { key: p.key.clone(), low: p.low, high: p.high, default: p.value, evidence: p.evidence };
    let mut out: Vec<Free> = Vec::new();
    if let Some(path) = file {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
        for line in text.lines() {
            let key = line.split('#').next().unwrap_or("").trim();
            if key.is_empty() {
                continue;
            }
            let p = params.param(key).ok_or_else(|| format!("{path}: unknown parameter `{key}`"))?;
            if p.low >= p.high {
                return Err(format!("{path}: `{key}` has low == high and cannot be varied"));
            }
            if !out.iter().any(|f| f.key == key) {
                out.push(mk(p));
            }
        }
    } else {
        for p in params.iter().filter(|p| p.low < p.high && prefixes.iter().any(|x| p.key.starts_with(x.as_str()))) {
            let structural = STRUCTURAL_UNITS.iter().any(|u| p.unit.contains(u)) || p.key.contains(".switch") || p.key.ends_with("_enabled");
            if (p.evidence == Evidence::Assumption || tunable(p)) && !structural {
                out.push(mk(p));
            }
        }
    }
    if max_free > 0 && out.len() > max_free {
        let mut rng = Rng::new(seed, 9_999, 1);
        for i in (1..out.len()).rev() {
            out.swap(i, rng.below(i + 1));
        }
        out.truncate(max_free);
    }
    out.sort_by(|a, b| a.key.cmp(&b.key));
    if out.is_empty() {
        return Err("no free parameters selected".into());
    }
    Ok(out)
}

/// Per-dimension `[lo, hi]` search box.
type Bounds = Vec<(f64, f64)>;

fn scale(unit: &[f64], b: &Bounds, free: &[Free]) -> Vec<f64> {
    unit.iter().zip(b).zip(free).map(|((u, (lo, hi)), f)| (lo + u * (hi - lo)).clamp(f.low, f.high)).collect()
}

// ---------------------------------------------------------------------------------------------- scoring

/// What an evaluation saw for one target: the model's mean, the variance of that mean, and the pass rule.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Obs {
    pub model: Option<f64>,
    pub var: Option<f64>,
    pub pass: Option<bool>,
}

/// One target of one evaluation, as stored.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct TargetEval {
    pub id: String,
    pub model: Option<f64>,
    pub imp: Option<f64>,
    pub pass: Option<bool>,
}

/// Standard deviation of the target's own band: half of the widest distance from `value` to an
/// edge of the pass band, so the band edge sits at implausibility 2 when the model is noise-free.
pub fn target_sd(t: &Target) -> f64 {
    let rel = t.tolerance.map_or(0.0, |x| x * t.value.abs());
    let abs = t.abs_tolerance.unwrap_or(0.0);
    let band = match (t.low, t.high) {
        (Some(l), Some(h)) => (t.value - l.min(h)).abs().max((h.max(l) - t.value).abs()),
        _ => 0.0,
    };
    let w = rel.max(abs).max(band);
    (if w > 0.0 { w } else { 1e-3 * t.value.abs() + 1e-12 }) / 2.0
}

/// `|model - target| / sqrt(target band variance + model variance of the mean)`.
pub fn implausibility(t: &Target, model: f64, model_var: f64) -> f64 {
    (model - t.value).abs() / (target_sd(t).powi(2) + model_var).sqrt()
}

/// Variance of a mean of `vals` (one per run). One run has no spread to estimate, so a 2% relative noise
/// level stands in; with more runs the estimate has a floor of 0.2% of the mean.
pub fn model_variance(vals: &[f64]) -> f64 {
    let n = vals.len() as f64;
    let mean = vals.iter().sum::<f64>() / n.max(1.0);
    let floor = |rel: f64| (rel * mean).powi(2);
    if vals.len() < 2 {
        return floor(0.02);
    }
    let s2 = vals.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / (n - 1.0);
    (s2 / n).max(floor(0.002))
}

/// One finished evaluation: the point, how every target fared and the totals.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct EvalRecord {
    pub id: usize,
    pub wave: usize,
    /// `screen` or `confirm`.
    pub stage: String,
    pub people: u32,
    pub runs: u32,
    pub params: BTreeMap<String, f64>,
    pub targets: Vec<TargetEval>,
    pub passed: usize,
    pub computed: usize,
    /// Largest implausibility over the computed targets.
    pub max_imp: f64,
    /// Mean of the squared, clipped implausibilities.
    pub score: f64,
    pub secs: f64,
}

/// Score observations against targets.
pub fn score_obs(targets: &[Target], obs: &[Obs]) -> (Vec<TargetEval>, usize, usize, f64, f64) {
    let mut ev = Vec::with_capacity(targets.len());
    let (mut passed, mut computed, mut max_imp, mut sum) = (0, 0, 0.0f64, 0.0);
    for (t, o) in targets.iter().zip(obs) {
        let imp = o.model.map(|m| implausibility(t, m, o.var.unwrap_or(0.0)));
        if let Some(i) = imp {
            computed += 1;
            max_imp = max_imp.max(i);
            sum += i.min(SCORE_CLIP).powi(2);
        }
        passed += (o.pass == Some(true)) as usize;
        ev.push(TargetEval { id: t.id.clone(), model: o.model, imp, pass: o.pass });
    }
    (ev, passed, computed, max_imp, sum / computed.max(1) as f64)
}

/// The `rank`-th largest implausibility among `matchable` targets (the largest for rank 1); 0 if none.
pub fn rank_imp(r: &EvalRecord, matchable: &[bool], rank: usize) -> f64 {
    let mut v: Vec<f64> = r.targets.iter().zip(matchable).filter(|(_, m)| **m).filter_map(|(t, _)| t.imp).collect();
    v.sort_by(|a, b| b.total_cmp(a));
    v.get(rank.max(1) - 1).copied().unwrap_or(0.0)
}

/// Targets that some evaluation brought within the cutoff; the others cannot be matched by these parameters
/// and are left out of the implausibility test (they are reported as unreachable).
pub fn matchable(recs: &[&EvalRecord], n_targets: usize, cutoff: f64) -> Vec<bool> {
    (0..n_targets).map(|j| recs.iter().any(|r| r.targets.get(j).and_then(|t| t.imp).is_some_and(|i| i <= cutoff))).collect()
}

/// Settings of the search itself.
#[derive(Clone, Debug)]
pub struct Plan {
    pub budget: usize,
    pub waves: usize,
    pub cutoff: f64,
    pub rank: usize,
    pub seed: u64,
    pub confirm_top: usize,
    pub screen: (u32, u32),
    pub confirm: (u32, u32),
}

/// Evaluations in wave `w` (the first wave takes the remainder).
pub fn wave_size(plan: &Plan, w: usize) -> usize {
    let base = plan.budget / plan.waves;
    if w == 0 { plan.budget - base * (plan.waves - 1) } else { base }
}

/// The non-implausible points among screening records, best score first; if fewer than `min_keep` pass the
/// test the best `min_keep` by score stand in. The flag says whether the real test supplied them.
pub fn non_implausible<'a>(recs: &[&'a EvalRecord], n_targets: usize, plan: &Plan, min_keep: usize) -> (Vec<&'a EvalRecord>, bool) {
    let m = matchable(recs, n_targets, plan.cutoff);
    let mut sorted: Vec<&EvalRecord> = recs.to_vec();
    sorted.sort_by(|a, b| a.score.total_cmp(&b.score).then(a.id.cmp(&b.id)));
    let ok: Vec<&EvalRecord> = sorted.iter().copied().filter(|r| rank_imp(r, &m, plan.rank) <= plan.cutoff).collect();
    if ok.len() >= min_keep {
        (ok, true)
    } else {
        (sorted.into_iter().take(min_keep).collect(), false)
    }
}

/// The points of wave `w`, as parameter values in `free` order. Wave 0 is the defaults plus a Latin
/// hypercube over the whole ranges; later waves draw most points inside the box around the non-implausible
/// points of earlier screening evaluations and the rest over the whole ranges.
pub fn plan_wave(plan: &Plan, free: &[Free], prior: &[&EvalRecord], n_targets: usize, w: usize) -> Vec<Vec<f64>> {
    let n = wave_size(plan, w);
    let whole: Bounds = free.iter().map(|f| (f.low, f.high)).collect();
    let mut rng = Rng::new(plan.seed, w as u64, 0);
    let d = free.len();
    if w == 0 || prior.is_empty() {
        let mut pts = Vec::with_capacity(n);
        if w == 0 {
            pts.push(free.iter().map(|f| f.default).collect());
        }
        let k = n - pts.len();
        pts.extend(lhs(k, d, &mut rng).iter().map(|u| scale(u, &whole, free)));
        return pts;
    }
    let (keep, _) = non_implausible(prior, n_targets, plan, (n / 5).max(3));
    let b: Bounds = free
        .iter()
        .map(|f| {
            let vals: Vec<f64> = keep.iter().filter_map(|r| r.params.get(&f.key).copied()).collect();
            let (lo, hi) = vals.iter().fold((f64::MAX, f64::MIN), |(a, b), v| (a.min(*v), b.max(*v)));
            let pad = ((hi - lo) * BOX_MARGIN).max(if hi <= lo { 0.02 * (f.high - f.low) } else { 0.0 });
            ((lo - pad).max(f.low), (hi + pad).min(f.high))
        })
        .collect();
    let n_explore = ((n as f64 * EXPLORE).round() as usize).min(n);
    let mut pts: Vec<Vec<f64>> = lhs(n - n_explore, d, &mut rng).iter().map(|u| scale(u, &b, free)).collect();
    pts.extend(lhs(n_explore, d, &mut rng).iter().map(|u| scale(u, &whole, free)));
    pts
}

/// Screening records to confirm: half by score, the rest by pass count.
pub fn pick_confirm<'a>(screen: &[&'a EvalRecord], n: usize) -> Vec<&'a EvalRecord> {
    let mut by_score: Vec<&EvalRecord> = screen.to_vec();
    by_score.sort_by(|a, b| a.score.total_cmp(&b.score).then(a.id.cmp(&b.id)));
    let mut out: Vec<&EvalRecord> = by_score.iter().copied().take(n.div_ceil(2)).collect();
    let mut by_pass: Vec<&EvalRecord> = screen.to_vec();
    by_pass.sort_by(|a, b| b.passed.cmp(&a.passed).then(a.score.total_cmp(&b.score)).then(a.id.cmp(&b.id)));
    for r in by_pass {
        if out.len() >= n {
            break;
        }
        if !out.iter().any(|o| o.id == r.id) {
            out.push(r);
        }
    }
    out
}

// ---------------------------------------------------------------------------------------------- the run

/// Evaluate a point (values in `free` order) at the given `(people, runs)`; returns one `Obs` per target.
pub type Evaluator<'a> = dyn Fn(&[f64], (u32, u32)) -> Result<Vec<Obs>, String> + Sync + 'a;

/// Everything `run_fit` needs besides the evaluator.
pub struct Job {
    pub plan: Plan,
    pub free: Vec<Free>,
    pub targets: Vec<Target>,
    pub out: PathBuf,
    pub params_dir: PathBuf,
    pub threads: usize,
    pub resume: bool,
    /// What the output records about where the numbers came from (scenario, targets, sizes).
    pub label: String,
    pub quiet: bool,
}

#[derive(Serialize, Deserialize, PartialEq, Debug)]
struct State {
    seed: u64,
    budget: usize,
    waves: usize,
    cutoff: f64,
    rank: usize,
    screen: (u32, u32),
    confirm: (u32, u32),
    keys: Vec<String>,
    targets: Vec<String>,
    label: String,
}

fn state_of(job: &Job) -> State {
    let p = &job.plan;
    State { seed: p.seed, budget: p.budget, waves: p.waves, cutoff: p.cutoff, rank: p.rank, screen: p.screen, confirm: p.confirm, keys: job.free.iter().map(|f| f.key.clone()).collect(), targets: job.targets.iter().map(|t| t.id.clone()).collect(), label: job.label.clone() }
}

/// Records already on disk (a torn last line from a killed run is ignored), sorted by id.
pub fn read_records(path: &Path) -> Vec<EvalRecord> {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    let mut v: Vec<EvalRecord> = text.lines().filter_map(|l| serde_json::from_str(l).ok()).collect();
    v.sort_by_key(|r| r.id);
    v.dedup_by_key(|r| r.id);
    v
}

/// Run the whole fit; returns all records. Writes `evals.jsonl`, `state.json`, `summary.md`, `best/`.
pub fn run_fit(job: &Job, eval: &Evaluator) -> Result<Vec<EvalRecord>, String> {
    let out = &job.out;
    std::fs::create_dir_all(out).map_err(|e| format!("{}: {e}", out.display()))?;
    let (jsonl, state_path) = (out.join("evals.jsonl"), out.join("state.json"));
    let state = state_of(job);
    let existing = read_records(&jsonl);
    if state_path.exists() || !existing.is_empty() {
        if !job.resume {
            return Err(format!("{} already holds a fit; pass --resume to continue it or choose another --out", out.display()));
        }
        let old: State = serde_json::from_str(&std::fs::read_to_string(&state_path).map_err(|e| format!("{}: {e}", state_path.display()))?).map_err(|e| format!("{}: {e}", state_path.display()))?;
        if old != state {
            return Err(format!("--resume: the settings differ from those in {} (seed, budget, waves, sizes, free parameters or targets changed)", state_path.display()));
        }
    }
    std::fs::write(&state_path, serde_json::to_string_pretty(&state).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    let mut recs = existing;
    let say = |m: &str| {
        if !job.quiet {
            eprintln!("{m}");
        }
    };
    if !recs.is_empty() {
        say(&format!("resuming with {} evaluations on disk", recs.len()));
    }
    let n_t = job.targets.len();
    let mut start = 0;
    for w in 0..job.plan.waves {
        let n = wave_size(&job.plan, w);
        let prior: Vec<&EvalRecord> = recs.iter().filter(|r| r.stage == "screen" && r.wave < w).collect();
        let pts = plan_wave(&job.plan, &job.free, &prior, n_t, w);
        let jobs: Vec<Todo> = pts.into_iter().enumerate().filter(|(i, _)| !recs.iter().any(|r| r.id == start + i)).map(|(i, p)| (start + i, w, p, "screen".to_string(), job.plan.screen)).collect();
        say(&format!("wave {} of {}: {} of {} points to evaluate", w + 1, job.plan.waves, jobs.len(), n));
        run_batch(job, eval, jobs, &mut recs, &jsonl)?;
        start += n;
        write_outputs(job, &recs)?;
    }
    if job.plan.confirm_top > 0 {
        let screen: Vec<&EvalRecord> = recs.iter().filter(|r| r.stage == "screen").collect();
        let picks: Vec<(usize, Vec<f64>)> = pick_confirm(&screen, job.plan.confirm_top).iter().enumerate().map(|(i, r)| (job.plan.budget + i, job.free.iter().map(|f| r.params[&f.key]).collect())).collect();
        let jobs: Vec<_> = picks.into_iter().filter(|(id, _)| !recs.iter().any(|r| r.id == *id)).map(|(id, p)| (id, job.plan.waves, p, "confirm".to_string(), job.plan.confirm)).collect();
        say(&format!("confirm: {} points at {} people x {} runs", jobs.len(), job.plan.confirm.0, job.plan.confirm.1));
        run_batch(job, eval, jobs, &mut recs, &jsonl)?;
    }
    write_outputs(job, &recs)?;
    Ok(recs)
}

type Todo = (usize, usize, Vec<f64>, String, (u32, u32));

/// Evaluate `jobs` on worker threads; each finished record is appended to the file at once.
fn run_batch(job: &Job, eval: &Evaluator, jobs: Vec<Todo>, recs: &mut Vec<EvalRecord>, jsonl: &Path) -> Result<(), String> {
    use std::io::Write;
    if jobs.is_empty() {
        return Ok(());
    }
    let size = jobs[0].4;
    // One evaluation already uses up to `runs` threads inside the simulator.
    let workers = (job.threads / size.1.max(1) as usize).clamp(1, jobs.len());
    let next = std::sync::atomic::AtomicUsize::new(0);
    let (tx, rx) = std::sync::mpsc::channel::<Result<EvalRecord, String>>();
    let mut file = std::fs::OpenOptions::new().create(true).append(true).open(jsonl).map_err(|e| format!("{}: {e}", jsonl.display()))?;
    let total = jobs.len();
    let mut err = None;
    std::thread::scope(|s| {
        for _ in 0..workers {
            let tx = tx.clone();
            let (jobs, next) = (&jobs, &next);
            s.spawn(move || {
                loop {
                    let i = next.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    let Some((id, wave, p, stage, (people, runs))) = jobs.get(i) else { break };
                    let t0 = std::time::Instant::now();
                    let r = eval(p, (*people, *runs)).map(|obs| {
                        let (targets, passed, computed, max_imp, score) = score_obs(&job.targets, &obs);
                        let params = job.free.iter().zip(p).map(|(f, v)| (f.key.clone(), *v)).collect();
                        EvalRecord { id: *id, wave: *wave, stage: stage.clone(), people: *people, runs: *runs, params, targets, passed, computed, max_imp, score, secs: t0.elapsed().as_secs_f64() }
                    });
                    let failed = r.is_err();
                    if tx.send(r).is_err() || failed {
                        break;
                    }
                }
            });
        }
        drop(tx);
        let mut done = 0;
        for r in rx {
            match r {
                Ok(rec) => {
                    done += 1;
                    if let Ok(line) = serde_json::to_string(&rec) {
                        let _ = writeln!(file, "{line}").and_then(|_| file.flush());
                    }
                    if !job.quiet {
                        eprintln!("  eval {:>4} ({done}/{total}): {} of {} pass, max implausibility {:.1}, score {:.2}, {:.0}s", rec.id, rec.passed, rec.computed, rec.max_imp, rec.score, rec.secs);
                    }
                    recs.push(rec);
                }
                Err(e) => {
                    err.get_or_insert(e);
                    next.store(usize::MAX / 2, std::sync::atomic::Ordering::SeqCst);
                }
            }
        }
    });
    recs.sort_by_key(|r| r.id);
    err.map_or(Ok(()), Err)
}

// ---------------------------------------------------------------------------------------------- outputs

/// The best record of a stage by pass count (ties: lower score), and by score.
fn best<'a>(recs: &[&'a EvalRecord]) -> (Option<&'a EvalRecord>, Option<&'a EvalRecord>) {
    let by_pass = recs.iter().copied().min_by(|a, b| b.passed.cmp(&a.passed).then(a.score.total_cmp(&b.score)).then(a.id.cmp(&b.id)));
    let by_score = recs.iter().copied().min_by(|a, b| a.score.total_cmp(&b.score).then(a.id.cmp(&b.id)));
    (by_pass, by_score)
}

/// Best records over the highest fidelity available: the confirmed points if any, else the screening ones.
fn best_pool(recs: &[EvalRecord]) -> Vec<&EvalRecord> {
    let c: Vec<&EvalRecord> = recs.iter().filter(|r| r.stage == "confirm").collect();
    if c.is_empty() { recs.iter().filter(|r| r.stage == "screen").collect() } else { c }
}

fn write_outputs(job: &Job, recs: &[EvalRecord]) -> Result<(), String> {
    std::fs::write(job.out.join("summary.md"), summary(job, recs)).map_err(|e| e.to_string())?;
    let (by_pass, by_score) = best(&best_pool(recs));
    if let Some(b) = by_pass {
        let values: BTreeMap<String, f64> = b.params.clone();
        let header = format!("Best point of the fit by targets passed: evaluation {} ({} stage, {} people x {} runs), {} of {} targets pass. {}", b.id, b.stage, b.people, b.runs, b.passed, b.computed, job.label);
        write_overlay(&job.params_dir, &job.out.join("best/params"), &values, &format!("evaluation {}", b.id), &job.free)?;
        std::fs::write(job.out.join("best/fit_overlay.toml"), overlay_toml(&values, &header, &job.free)).map_err(|e| e.to_string())?;
    }
    if let Some(b) = by_score.filter(|b| by_pass.is_none_or(|p| p.id != b.id)) {
        let header = format!("Best point of the fit by weighted score: evaluation {} ({} stage), {} of {} targets pass, score {:.3}. {}", b.id, b.stage, b.passed, b.computed, b.score, job.label);
        std::fs::write(job.out.join("best/fit_overlay_by_score.toml"), overlay_toml(&b.params, &header, &job.free)).map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn num(x: f64) -> String {
    format!("{x:?}")
}

/// A TOML listing of the fitted values, with default, range and provenance.
pub fn overlay_toml(values: &BTreeMap<String, f64>, header: &str, free: &[Free]) -> String {
    let mut s = format!("# {header}\n# Values from `healthsim-cli fit`; each lies inside the parameter's sourced [low, high].\n# To use them, run calibrate with --params best/params (a full copy of params/ with these values).\n\n");
    for f in free {
        if let Some(v) = values.get(&f.key) {
            let _ = writeln!(s, "[[fit]]\nkey = \"{}\"\nvalue = {}\ndefault = {}\nlow = {}\nhigh = {}\nsource = \"healthsim-cli fit\"\nevidence = \"estimated\"\n", f.key, num(*v), num(f.default), num(f.low), num(f.high));
        }
    }
    s
}

/// Rewrite the value line of one parameter file's text; returns the new text and how many were changed.
pub fn rewrite_values(text: &str, values: &BTreeMap<String, f64>, free: &[Free], header: &str) -> (String, usize) {
    let (mut out, mut n, mut cur) = (String::with_capacity(text.len() + 256), 0, None::<String>);
    for line in text.lines() {
        let t = line.trim_start();
        if t.starts_with("[[param]]") {
            cur = None;
        } else if let Some(rest) = t.strip_prefix("key").map(str::trim_start).and_then(|r| r.strip_prefix('=')) {
            cur = rest.trim().split('"').nth(1).map(String::from);
        } else if t.starts_with("value")
            && t["value".len()..].trim_start().starts_with('=')
            && let Some(k) = cur.as_ref()
            && let Some(v) = values.get(k)
            && let Some(f) = free.iter().find(|f| &f.key == k)
        {
            let _ = writeln!(out, "value = {}   # fit: default was {}; set by healthsim-cli fit ({})", num(*v), num(f.default), header);
            n += 1;
            continue;
        }
        out.push_str(line);
        out.push('\n');
    }
    (out, n)
}

/// A copy of the parameter directory with the fitted values written in and the fit recorded on each line.
pub fn write_overlay(src: &Path, dst: &Path, values: &BTreeMap<String, f64>, header: &str, free: &[Free]) -> Result<(), String> {
    fn walk(src: &Path, dst: &Path, values: &BTreeMap<String, f64>, free: &[Free], header: &str, changed: &mut usize) -> Result<(), String> {
        std::fs::create_dir_all(dst).map_err(|e| format!("{}: {e}", dst.display()))?;
        for e in std::fs::read_dir(src).map_err(|e| format!("{}: {e}", src.display()))? {
            let p = e.map_err(|e| e.to_string())?.path();
            let to = dst.join(p.file_name().unwrap_or_default());
            if p.is_dir() {
                walk(&p, &to, values, free, header, changed)?;
            } else if p.extension().is_some_and(|x| x == "toml") {
                let text = std::fs::read_to_string(&p).map_err(|e| format!("{}: {e}", p.display()))?;
                let (new, n) = rewrite_values(&text, values, free, header);
                *changed += n;
                std::fs::write(&to, new).map_err(|e| e.to_string())?;
            } else {
                std::fs::copy(&p, &to).map_err(|e| e.to_string())?;
            }
        }
        Ok(())
    }
    let mut changed = 0;
    walk(src, dst, values, free, header, &mut changed)?;
    if changed != values.len() {
        return Err(format!("overlay wrote {changed} of {} fitted values (a parameter file has an unexpected layout)", values.len()));
    }
    Ok(())
}

fn fmt(x: f64) -> String {
    if x.abs() >= 1000.0 { format!("{x:.0}") } else if x.abs() >= 10.0 { format!("{x:.1}") } else { format!("{x:.4}") }
}

fn band_text(t: &Target) -> String {
    let mut p = vec![];
    if let Some(x) = t.tolerance {
        p.push(format!("+/-{:.1}%", x * 100.0));
    }
    if let Some(x) = t.abs_tolerance {
        p.push(format!("+/-{}", fmt(x)));
    }
    if let (Some(l), Some(h)) = (t.low, t.high) {
        p.push(format!("{} to {}", fmt(l), fmt(h)));
    }
    p.join(" or ")
}

fn point_table(s: &mut String, free: &[Free], r: &EvalRecord) {
    s.push_str("| parameter | default | fitted | low | high | position in range |\n|---|---|---|---|---|---|\n");
    for f in free {
        if let Some(v) = r.params.get(&f.key) {
            let _ = writeln!(s, "| `{}` | {} | {} | {} | {} | {:.0}% |", f.key, fmt(f.default), fmt(*v), fmt(f.low), fmt(f.high), 100.0 * (v - f.low) / (f.high - f.low).max(1e-300));
        }
    }
}

/// The markdown summary.
pub fn summary(job: &Job, recs: &[EvalRecord]) -> String {
    let screen: Vec<&EvalRecord> = recs.iter().filter(|r| r.stage == "screen").collect();
    let confirm: Vec<&EvalRecord> = recs.iter().filter(|r| r.stage == "confirm").collect();
    let p = &job.plan;
    let secs: f64 = recs.iter().map(|r| r.secs).sum();
    let mut s = format!("# healthsim fit\n\n{}\n\n{} screening evaluations of {} planned ({} people x {} runs), {} confirmation evaluations ({} people x {} runs); {} free parameters, {} targets. Implausibility cutoff {} on the largest value of rank {}. CPU time of evaluations {:.0} min.\n\nImplausibility = |model - target| / sqrt(sd_target^2 + var_model), where sd_target is half the widest half-width of the target's pass band and var_model the variance of the mean over runs. A target passes by the same rule as `calibrate`.\n\n", job.label, screen.len(), p.budget, p.screen.0, p.screen.1, confirm.len(), p.confirm.0, p.confirm.1, job.free.len(), job.targets.len(), p.cutoff, p.rank, secs / 60.0);
    if recs.is_empty() {
        return s;
    }
    let pool = best_pool(recs);
    let (by_pass, by_score) = best(&pool);
    let fid = if confirm.is_empty() { "screening" } else { "confirmation" };
    if let Some(b) = by_pass {
        let _ = writeln!(s, "## Best point ({fid} fidelity, most targets passed)\n\nEvaluation {}: **{} of {} computed targets pass**, score {:.3}, largest implausibility {:.1}. Overlay: `best/params/` (pass to `calibrate --params`) and `best/fit_overlay.toml`.\n", b.id, b.passed, b.computed, b.score, b.max_imp);
        point_table(&mut s, &job.free, b);
        if let Some(c) = by_score.filter(|c| c.id != b.id) {
            let _ = writeln!(s, "\nLowest weighted score: evaluation {} ({} of {} pass, score {:.3}); values in `best/fit_overlay_by_score.toml`.", c.id, c.passed, c.computed, c.score);
        }
    }
    if let Some(d) = screen.iter().find(|r| r.id == 0) {
        let _ = writeln!(s, "\nThe defaults (evaluation 0) pass {} of {}, score {:.3}.", d.passed, d.computed, d.score);
    }
    // Waves.
    s.push_str("\n## Waves\n\n| wave | evaluations | non-implausible (cumulative) | targets matched by some point so far | best pass count |\n|---|---|---|---|---|\n");
    for w in 0..p.waves {
        let upto: Vec<&EvalRecord> = screen.iter().copied().filter(|r| r.wave <= w).collect();
        let here: Vec<&&EvalRecord> = upto.iter().filter(|r| r.wave == w).collect();
        if here.is_empty() {
            continue;
        }
        let m = matchable(&upto, job.targets.len(), p.cutoff);
        let ok = upto.iter().filter(|r| rank_imp(r, &m, p.rank) <= p.cutoff).count();
        let _ = writeln!(s, "| {} | {} | {} | {} of {} | {} |", w + 1, here.len(), ok, m.iter().filter(|x| **x).count(), job.targets.len(), here.iter().map(|r| r.passed).max().unwrap_or(0));
    }
    // Unreachable targets.
    let _ = writeln!(s, "\n## Targets no evaluated point reached\n\nA target is reached when some screening evaluation puts the model within the cutoff ({}) of it. Those listed were not, for any of the {} points tried across the free parameters' whole sourced ranges: a mistuned number cannot explain them, a mechanism probably does.\n", p.cutoff, screen.len());
    s.push_str("| id | metric | year | target | pass band | closest model value | its implausibility | model range seen | gap to target at closest |\n|---|---|---|---|---|---|---|---|---|\n");
    let mut reached = 0;
    let mut none = 0;
    for (j, t) in job.targets.iter().enumerate() {
        let obs: Vec<(f64, f64)> = screen.iter().filter_map(|r| r.targets.get(j)).filter_map(|e| Some((e.model?, e.imp?))).collect();
        let Some(&(m, i)) = obs.iter().min_by(|a, b| a.1.total_cmp(&b.1)) else {
            none += 1;
            continue;
        };
        if i <= p.cutoff {
            reached += 1;
            continue;
        }
        let (lo, hi) = obs.iter().fold((f64::MAX, f64::MIN), |(a, b), (v, _)| (a.min(*v), b.max(*v)));
        let gap = if t.value != 0.0 { format!("{:+.1}%", 100.0 * (m - t.value) / t.value.abs()) } else { fmt(m - t.value) };
        let _ = writeln!(s, "| {} | {} | {} | {} | {} | {} | {:.1} | {} to {} | {} |", t.id, t.metric, t.year, fmt(t.value), band_text(t), fmt(m), i, fmt(lo), fmt(hi), gap);
    }
    let _ = writeln!(s, "\n{reached} targets were reached by some point; {none} could not be computed or are not modelled.");
    // Failing at the best point.
    if let Some(b) = by_pass {
        s.push_str("\n## Targets still failing at the best point\n\n| id | target | model | implausibility |\n|---|---|---|---|\n");
        for (t, e) in job.targets.iter().zip(&b.targets) {
            if e.pass == Some(false) {
                let _ = writeln!(s, "| {} | {} | {} | {:.1} |", t.id, fmt(t.value), e.model.map_or("-".into(), fmt), e.imp.unwrap_or(f64::NAN));
            }
        }
    }
    s
}

// ---------------------------------------------------------------------------------------------- the simulator as evaluator

/// Observations of `runs` against `targets` (mean, variance of the mean, pass).
pub fn observe(targets: &[Target], runs: &[hs_core::metrics::RunResult], start_year: Option<i32>) -> Vec<Obs> {
    let outcomes = calibrate::evaluate(targets, runs, start_year);
    targets
        .iter()
        .zip(outcomes)
        .map(|(t, o)| {
            let Some(model) = o.sim else { return Obs::default() };
            let sy = start_year.unwrap_or(2019);
            let y = (t.year - sy).max(0) as usize;
            let y2019 = (2019 - sy >= 0).then_some((2019 - sy) as usize);
            let vals: Vec<f64> = runs.iter().filter_map(|r| calibrate::value_of(r, &t.metric, y, y2019)).collect();
            Obs { model: Some(model), var: Some(model_variance(&vals)), pass: o.pass }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tgt(id: &str, value: f64, tol: f64) -> Target {
        Target { id: id.into(), metric: "m".into(), year: 2019, value, low: None, high: None, tolerance: Some(tol), abs_tolerance: None, source: String::new(), note: String::new() }
    }

    fn free2() -> Vec<Free> {
        vec![
            Free { key: "a.x".into(), low: 0.0, high: 10.0, default: 5.0, evidence: Evidence::Assumption },
            Free { key: "a.y".into(), low: -1.0, high: 1.0, default: 0.0, evidence: Evidence::Assumption },
        ]
    }

    #[test]
    fn lhs_is_stratified_and_in_bounds() {
        let mut rng = Rng::new(7, 0, 0);
        let (n, d) = (16, 5);
        let pts = lhs(n, d, &mut rng);
        for j in 0..d {
            let mut strata: Vec<usize> = pts.iter().map(|p| (p[j] * n as f64) as usize).collect();
            assert!(pts.iter().all(|p| (0.0..1.0).contains(&p[j])));
            strata.sort();
            assert_eq!(strata, (0..n).collect::<Vec<_>>(), "one point per stratum in dimension {j}");
        }
        assert_eq!(lhs(16, 5, &mut Rng::new(7, 0, 0)), pts, "same seed, same sample");
    }

    #[test]
    fn waves_stay_inside_ranges() {
        let free = free2();
        let plan = Plan { budget: 20, waves: 2, cutoff: 3.0, rank: 1, seed: 3, confirm_top: 0, screen: (1, 1), confirm: (1, 1) };
        let w0 = plan_wave(&plan, &free, &[], 1, 0);
        assert_eq!(w0.len(), 10);
        assert_eq!(w0[0], vec![5.0, 0.0], "the defaults come first");
        let t = vec![tgt("t", 1.0, 0.1)];
        let recs: Vec<EvalRecord> = w0
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let obs = [Obs { model: Some(p[0] / 5.0), var: Some(0.0), pass: Some(false) }];
                let (targets, passed, computed, max_imp, score) = score_obs(&t, &obs);
                EvalRecord { id: i, wave: 0, stage: "screen".into(), people: 1, runs: 1, params: free.iter().zip(p).map(|(f, v)| (f.key.clone(), *v)).collect(), targets, passed, computed, max_imp, score, secs: 0.0 }
            })
            .collect();
        let refs: Vec<&EvalRecord> = recs.iter().collect();
        let w1 = plan_wave(&plan, &free, &refs, 1, 1);
        assert_eq!(w1.len(), 10);
        for p in w0.iter().chain(&w1) {
            for (v, f) in p.iter().zip(&free) {
                assert!(*v >= f.low && *v <= f.high);
            }
        }
        // Wave 1 concentrates where the model is near the target (x near 5).
        let near = w1.iter().filter(|p| (p[0] - 5.0).abs() < 2.5).count();
        assert!(near >= 6, "{near} of 10 inside the non-implausible box");
        assert_eq!(plan_wave(&plan, &free, &refs, 1, 1), w1, "planning is deterministic");
    }

    #[test]
    fn implausibility_uses_band_and_model_noise() {
        let t = tgt("t", 100.0, 0.1);
        assert_eq!(target_sd(&t), 5.0);
        assert!((implausibility(&t, 110.0, 0.0) - 2.0).abs() < 1e-12, "band edge is 2");
        let noisy = implausibility(&t, 110.0, 75.0);
        assert!((noisy - 1.0).abs() < 1e-12, "{noisy}: sqrt(25+75) = 10");
        let banded = Target { low: Some(90.0), high: Some(130.0), tolerance: None, ..tgt("b", 100.0, 0.0) };
        assert_eq!(target_sd(&banded), 15.0, "widest edge distance 30, halved");
        assert!(model_variance(&[1.0]) > 0.0 && model_variance(&[2.0, 2.0]) > 0.0);
        assert!((model_variance(&[1.0, 3.0]) - 1.0).abs() < 1e-12, "sample variance 2 over n = 2");
    }

    #[test]
    fn unmatchable_targets_do_not_block_the_region() {
        let t = vec![tgt("a", 1.0, 0.1), tgt("b", 1.0, 0.1)];
        let mk = |id, a: f64, b: f64| {
            let (targets, passed, computed, max_imp, score) = score_obs(&t, &[Obs { model: Some(a), var: Some(0.0), pass: None }, Obs { model: Some(b), var: Some(0.0), pass: None }]);
            EvalRecord { id, wave: 0, stage: "screen".into(), people: 1, runs: 1, params: BTreeMap::new(), targets, passed, computed, max_imp, score, secs: 0.0 }
        };
        let recs = [mk(0, 1.0, 50.0), mk(1, 9.0, 40.0)];
        let refs: Vec<&EvalRecord> = recs.iter().collect();
        let m = matchable(&refs, 2, 3.0);
        assert_eq!(m, vec![true, false], "b is hit by no point");
        let plan = Plan { budget: 2, waves: 1, cutoff: 3.0, rank: 1, seed: 1, confirm_top: 0, screen: (1, 1), confirm: (1, 1) };
        let (ok, real) = non_implausible(&refs, 2, &plan, 1);
        assert!(real && ok.len() == 1 && ok[0].id == 0);
    }

    #[test]
    fn overlay_rewrites_only_fitted_values() {
        let text = "[[param]]\nkey = \"a.x\"\nvalue = 5\nlow = 0\nhigh = 10\n\n[[param]]\nkey = \"a.z\"\nvalue = 2\nlow = 0\nhigh = 10\n";
        let mut vals = BTreeMap::new();
        vals.insert("a.x".to_string(), 7.5);
        let (new, n) = rewrite_values(text, &vals, &free2(), "evaluation 1");
        assert_eq!(n, 1);
        assert!(new.contains("value = 7.5   # fit: default was 5.0") && new.contains("value = 2\n"));
        let set = ParamSet::from_toml_str(&new.replace("value = 2\n", "value = 2\nunit = \"u\"\nsource = \"s\"\nevidence = \"estimated\"\n").replace("high = 10\n\n", "high = 10\nunit = \"u\"\nsource = \"s\"\nevidence = \"estimated\"\n\n")).unwrap();
        assert_eq!(set.get("a.x"), 7.5);
        assert_eq!(set.get("a.z"), 2.0);
    }

    /// A cheap analytic "model": two targets that depend on the two parameters.
    fn fake(calls: &std::sync::atomic::AtomicUsize) -> impl Fn(&[f64], (u32, u32)) -> Result<Vec<Obs>, String> + Sync + '_ {
        move |p, _| {
            calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(vec![
                Obs { model: Some(p[0] / 5.0), var: Some(0.0), pass: Some((p[0] / 5.0 - 1.0).abs() <= 0.1) },
                Obs { model: Some(10.0 + p[1]), var: Some(0.0), pass: Some(false) },
            ])
        }
    }

    fn job(out: &Path, resume: bool) -> Job {
        let params_dir = out.join("params_src");
        std::fs::create_dir_all(&params_dir).unwrap();
        std::fs::write(params_dir.join("a.toml"), "[[param]]\nkey = \"a.x\"\nvalue = 5\nlow = 0\nhigh = 10\nunit = \"u\"\nsource = \"s\"\nevidence = \"assumption\"\n\n[[param]]\nkey = \"a.y\"\nvalue = 0\nlow = -1\nhigh = 1\nunit = \"u\"\nsource = \"s\"\nevidence = \"assumption\"\n").unwrap();
        Job {
            plan: Plan { budget: 12, waves: 3, cutoff: 3.0, rank: 1, seed: 11, confirm_top: 2, screen: (10, 1), confirm: (20, 2) },
            free: free2(),
            targets: vec![tgt("t1", 1.0, 0.1), tgt("t2", 1.0, 0.1)],
            out: out.to_path_buf(),
            params_dir,
            threads: 4,
            resume,
            label: "test".into(),
            quiet: true,
        }
    }

    #[test]
    fn full_run_writes_outputs_and_resume_continues() {
        let dir = std::env::temp_dir().join(format!("hs-fit-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let calls = std::sync::atomic::AtomicUsize::new(0);
        let recs = run_fit(&job(&dir, false), &fake(&calls)).unwrap();
        assert_eq!(recs.len(), 12 + 2);
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 14);
        for f in ["evals.jsonl", "state.json", "summary.md", "best/fit_overlay.toml", "best/params/a.toml"] {
            assert!(dir.join(f).exists(), "{f}");
        }
        let md = std::fs::read_to_string(dir.join("summary.md")).unwrap();
        assert!(md.contains("Targets no evaluated point reached") && md.contains("| t2 |"), "t2 is unreachable: model is at least 9");
        assert!(!md.contains("| t1 | m |"), "t1 is reachable");
        assert!(recs.iter().all(|r| r.params.iter().all(|(k, v)| { let f = free2().into_iter().find(|f| &f.key == k).unwrap(); *v >= f.low && *v <= f.high })));
        assert!(run_fit(&job(&dir, false), &fake(&calls)).is_err(), "no silent overwrite");

        // Kill after wave 1 and a torn line, then resume: only the missing evaluations are redone and the points are the same.
        let text = std::fs::read_to_string(dir.join("evals.jsonl")).unwrap();
        let first: Vec<&str> = text.lines().take(6).collect();
        std::fs::write(dir.join("evals.jsonl"), format!("{}\n{{\"id\":99,\"wa", first.join("\n"))).unwrap();
        let calls2 = std::sync::atomic::AtomicUsize::new(0);
        let again = run_fit(&job(&dir, true), &fake(&calls2)).unwrap();
        assert_eq!(calls2.load(std::sync::atomic::Ordering::SeqCst), 14 - 6);
        let key = |v: &[EvalRecord]| v.iter().map(|r| (r.id, r.params.clone())).collect::<Vec<_>>();
        assert_eq!(key(&again), key(&recs), "resume reproduces the same points");
        let mut other = job(&dir, true);
        other.plan.seed = 12;
        assert!(run_fit(&other, &fake(&calls2)).unwrap_err().contains("settings differ"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
