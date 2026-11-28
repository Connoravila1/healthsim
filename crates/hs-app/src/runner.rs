//! Running scenarios without blocking the UI.
//!
//! * [`Runner`]: what the simulation provides (the later `hs-sim` crate
//!   implements it; [`crate::demo::DemoRunner`] stands in until then).
//! * [`RunManager`]: a queue of jobs. One job runs at a time on a background
//!   thread; the UI polls once per frame. Where there are no threads (the browser) a runner that offers a
//!   [`Stepper`] is advanced in time-boxed slices from `poll` instead, so the UI keeps drawing.
//!
//! # Implementing `Runner` in `hs-sim`
//!
//! `run` receives the validated scenario and returns one `RunResult` per Monte-Carlo
//! run (`scenario.runs` of them, `run_index` 0..runs, `seed = scenario.run_seed(i)`).
//! Report progress with [`Progress::report`] (at least once per run, ideally every few
//! simulated months). **Cancellation**: the manager drops the receiving end of the
//! progress channel, so `Progress::report` starts returning `Err(cancelled)`; propagate it
//! with `?` and stop. Override [`Runner::name`] and keep [`Runner::is_demo`] `false`.

use crate::io::{self, RunMeta};
use hs_core::error::Error;
use hs_core::metrics::RunResult;
use hs_core::scenario::Scenario;
use hs_core::Result;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex};
use hs_core::time::{Duration, Instant};

/// How long one call of [`RunManager::poll`] may spend advancing an inline job (one frame at 60 Hz is 16 ms).
pub const SLICE: Duration = Duration::from_millis(12);

/// Progress of a job.
#[derive(Clone, Debug, PartialEq)]
pub struct Progress {
    /// Run in progress, 0-based.
    pub run: u32,
    /// Runs in the job.
    pub of: u32,
    /// Fraction of the current run done, `0..=1`.
    pub fraction: f32,
    /// A short status line.
    pub message: String,
}

impl Progress {
    /// Progress of the whole job, `0..=1`.
    pub fn overall(&self) -> f32 {
        ((self.run as f32 + self.fraction.clamp(0.0, 1.0)) / self.of.max(1) as f32).clamp(0.0, 1.0)
    }

    /// Send this progress; fails with the cancellation error when the job was cancelled.
    pub fn report(self, tx: &Sender<Progress>) -> Result<()> {
        tx.send(self).map_err(|_| cancelled())
    }
}

/// The error a runner returns when it notices the job was cancelled.
pub fn cancelled() -> Error {
    Error::Invalid(vec![CANCELLED.to_string()])
}

const CANCELLED: &str = "cancelled";

/// A simulation engine the app can drive.
pub trait Runner: Send {
    /// Run every Monte-Carlo run of `scenario`, reporting progress, and return the results.
    fn run(&self, scenario: &Scenario, progress: Sender<Progress>) -> Result<Vec<RunResult>>;
    /// Name shown in the UI and saved with the results.
    fn name(&self) -> &str {
        "runner"
    }
    /// `true` if the numbers are synthetic (the UI labels them DEMO DATA).
    fn is_demo(&self) -> bool {
        false
    }
    /// A sliced version of the job for targets without threads; `None` if the runner only runs on a thread.
    fn stepper(&self, _scenario: &Scenario) -> Option<Box<dyn Stepper>> {
        None
    }
}

/// What a [`Stepper`] reports after a slice.
pub enum StepOutcome {
    /// Not finished; here is where it stands.
    Running(Progress),
    /// Every Monte-Carlo run is done.
    Done(Vec<RunResult>),
}

/// A job that advances in small slices on the calling thread. Dropping it cancels the job.
pub trait Stepper {
    /// Advance for about `budget` (at least one simulated month), then return.
    fn step(&mut self, budget: Duration) -> Result<StepOutcome>;
}

/// Where a job stands.
#[derive(Clone, Debug, PartialEq)]
pub enum JobState {
    /// Waiting for its turn.
    Queued,
    /// Running on the background thread.
    Running,
    /// Cancel requested; waiting for the runner to notice.
    Cancelling,
    /// Finished and saved.
    Done,
    /// Failed with a message.
    Failed(String),
    /// Cancelled.
    Cancelled,
}

impl JobState {
    /// `true` for states that will not change again.
    pub fn is_final(&self) -> bool {
        matches!(self, JobState::Done | JobState::Failed(_) | JobState::Cancelled)
    }
}

/// One queued or finished run request.
pub struct Job {
    /// Unique id.
    pub id: u64,
    /// The scenario to run.
    pub scenario: Scenario,
    /// State.
    pub state: JobState,
    /// Latest progress.
    pub progress: Option<Progress>,
    /// When it started.
    pub started: Option<Instant>,
    /// How long it took (set when final).
    pub elapsed: Option<Duration>,
    /// Where results were saved.
    pub dir: Option<PathBuf>,
    /// Numbers are synthetic.
    pub demo: bool,
    progress_rx: Option<Receiver<Progress>>,
    events_rx: Option<Receiver<Event>>,
    stepper: Option<Box<dyn Stepper>>,
}

enum Event {
    Finished { dir: PathBuf, results: Vec<RunResult>, meta: RunMeta },
    Failed(String),
}

/// A finished job's results, handed to the app to show.
pub struct Finished {
    /// Job id.
    pub job: u64,
    /// The scenario that ran.
    pub scenario: Scenario,
    /// Directory the results were saved in.
    pub dir: PathBuf,
    /// All runs.
    pub results: Vec<RunResult>,
    /// Provenance.
    pub meta: RunMeta,
}

/// Queue and background worker.
pub struct RunManager {
    runner: Arc<Mutex<Box<dyn Runner>>>,
    runner_name: String,
    runner_demo: bool,
    root: PathBuf,
    inline: bool,
    /// All jobs, oldest first.
    pub jobs: Vec<Job>,
    next_id: u64,
}

impl RunManager {
    /// A manager that saves under `<root>/runs`.
    pub fn new(runner: Box<dyn Runner>, root: PathBuf) -> RunManager {
        let (runner_name, runner_demo) = (runner.name().to_string(), runner.is_demo());
        RunManager { runner: Arc::new(Mutex::new(runner)), runner_name, runner_demo, root, inline: cfg!(target_arch = "wasm32"), jobs: Vec::new(), next_id: 1 }
    }

    /// Advance jobs in slices from `poll` instead of on a thread (the default on wasm32). Such jobs keep their
    /// results in memory and save nothing.
    pub fn set_inline(&mut self, on: bool) {
        self.inline = on;
    }

    /// `true` when jobs are advanced from `poll`, so the UI should repaint every frame while busy.
    pub fn is_inline(&self) -> bool {
        self.inline
    }

    /// Name of the runner.
    pub fn runner_name(&self) -> &str {
        &self.runner_name
    }

    /// `true` if the runner produces synthetic data.
    pub fn is_demo(&self) -> bool {
        self.runner_demo
    }

    /// Add a scenario to the queue; returns the job id.
    pub fn queue(&mut self, scenario: Scenario) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        self.jobs.push(Job {
            id,
            scenario,
            state: JobState::Queued,
            progress: None,
            started: None,
            elapsed: None,
            dir: None,
            demo: self.runner_demo,
            progress_rx: None,
            events_rx: None,
            stepper: None,
        });
        id
    }

    /// Cancel a queued or running job (never blocks).
    pub fn cancel(&mut self, id: u64) {
        if let Some(j) = self.jobs.iter_mut().find(|j| j.id == id) {
            match j.state {
                JobState::Queued => j.state = JobState::Cancelled,
                JobState::Running if j.stepper.is_some() => {
                    j.stepper = None;
                    j.state = JobState::Cancelled;
                    j.elapsed = j.started.map(|s| s.elapsed());
                }
                JobState::Running => {
                    j.state = JobState::Cancelling;
                    j.progress_rx = None; // the runner's next report fails: that is the signal
                }
                _ => {}
            }
        }
    }

    /// Remove finished jobs from the list.
    pub fn clear_finished(&mut self) {
        self.jobs.retain(|j| !j.state.is_final());
    }

    /// `true` while anything is queued or running.
    pub fn busy(&self) -> bool {
        self.jobs.iter().any(|j| !j.state.is_final())
    }

    /// Advance the queue: read progress, collect finished jobs, start the next. Call every frame.
    pub fn poll(&mut self) -> Vec<Finished> {
        let mut done = Vec::new();
        for j in &mut self.jobs {
            if let Some(st) = &mut j.stepper {
                match st.step(SLICE) {
                    Ok(StepOutcome::Running(p)) => j.progress = Some(p),
                    Ok(StepOutcome::Done(results)) => {
                        j.elapsed = j.started.map(|s| s.elapsed());
                        j.stepper = None;
                        let meta = RunMeta::for_scenario(&j.scenario, &self.runner_name, self.runner_demo);
                        let dir = io::memory_dir(&j.scenario, &meta);
                        j.state = JobState::Done;
                        j.dir = Some(dir.clone());
                        done.push(Finished { job: j.id, scenario: j.scenario.clone(), dir, results, meta });
                    }
                    Err(e) => {
                        j.elapsed = j.started.map(|s| s.elapsed());
                        j.stepper = None;
                        j.state = if e.to_string().contains(CANCELLED) { JobState::Cancelled } else { JobState::Failed(e.to_string()) };
                    }
                }
                continue;
            }
            if let Some(rx) = &j.progress_rx {
                while let Ok(p) = rx.try_recv() {
                    j.progress = Some(p);
                }
            }
            let Some(erx) = &j.events_rx else { continue };
            let ev = match erx.try_recv() {
                Ok(e) => Some(e),
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) => Some(Event::Failed("the run thread stopped unexpectedly".into())),
            };
            let Some(ev) = ev else { continue };
            j.elapsed = j.started.map(|s| s.elapsed());
            j.events_rx = None;
            j.progress_rx = None;
            match ev {
                Event::Finished { dir, results, meta } if j.state != JobState::Cancelling => {
                    j.state = JobState::Done;
                    j.dir = Some(dir.clone());
                    done.push(Finished { job: j.id, scenario: j.scenario.clone(), dir, results, meta });
                }
                Event::Finished { .. } => j.state = JobState::Cancelled,
                Event::Failed(m) if m.contains(CANCELLED) || j.state == JobState::Cancelling => j.state = JobState::Cancelled,
                Event::Failed(m) => j.state = JobState::Failed(m),
            }
        }
        if !self.jobs.iter().any(|j| matches!(j.state, JobState::Running | JobState::Cancelling))
            && let Some(i) = self.jobs.iter().position(|j| j.state == JobState::Queued)
        {
            self.start(i);
        }
        done
    }

    fn start(&mut self, i: usize) {
        if self.inline {
            let stepper = self.runner.lock().ok().and_then(|r| r.stepper(&self.jobs[i].scenario));
            if let Some(st) = stepper {
                let j = &mut self.jobs[i];
                j.state = JobState::Running;
                j.started = Some(Instant::now());
                j.stepper = Some(st);
                return;
            }
        }
        let (ptx, prx) = mpsc::channel();
        let (etx, erx) = mpsc::channel();
        let runner = Arc::clone(&self.runner);
        let root = self.root.clone();
        let (name, demo) = (self.runner_name.clone(), self.runner_demo);
        let scenario = self.jobs[i].scenario.clone();
        let j = &mut self.jobs[i];
        j.state = JobState::Running;
        j.started = Some(Instant::now());
        j.progress_rx = Some(prx);
        j.events_rx = Some(erx);
        std::thread::spawn(move || {
            let outcome = match runner.lock() {
                Ok(r) => r.run(&scenario, ptx),
                Err(_) => Err(Error::Invalid(vec!["the runner panicked earlier".into()])),
            };
            let event = match outcome {
                Ok(results) => {
                    let meta = RunMeta::for_scenario(&scenario, &name, demo);
                    match io::save_results(&root, &scenario, &results, &meta) {
                        Ok(dir) => Event::Finished { dir, results, meta },
                        Err(e) => Event::Failed(e),
                    }
                }
                Err(e) => Event::Failed(e.to_string()),
            };
            let _ = etx.send(event);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demo::DemoRunner;

    fn tiny(name: &str, runs: u32) -> Scenario {
        Scenario { name: name.into(), population_size: 2_000, years: 2, warmup_years: 1, runs, life_history_sample: 5, ..Scenario::default() }
    }

    fn temp_root(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("hs-app-test-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn wait_for(m: &mut RunManager, f: impl Fn(&RunManager) -> bool) -> Vec<Finished> {
        let start = Instant::now();
        let mut all = Vec::new();
        while !f(m) {
            all.extend(m.poll());
            assert!(start.elapsed() < Duration::from_secs(30), "timed out");
            std::thread::sleep(Duration::from_millis(5));
        }
        all
    }

    #[test]
    fn demo_job_runs_saves_and_reloads() {
        let root = temp_root("demo");
        let mut m = RunManager::new(Box::new(DemoRunner::instant()), root.clone());
        assert!(m.is_demo());
        let id = m.queue(tiny("t1", 3));
        let done = wait_for(&mut m, |m| !m.busy());
        assert_eq!(done.len(), 1);
        assert_eq!(done[0].job, id);
        assert_eq!(done[0].results.len(), 3);
        assert_eq!(m.jobs[0].state, JobState::Done);
        let loaded = io::load_results(&done[0].dir).unwrap();
        assert_eq!(loaded.runs.len(), 3);
        assert!(loaded.meta.demo);
        assert_eq!(loaded.runs[1].seed, done[0].results[1].seed);
        assert_eq!(loaded.runs[1].years[1].spending_total, done[0].results[1].years[1].spending_total);
        assert_eq!(loaded.runs[1].life_histories, done[0].results[1].life_histories);
        assert!(loaded.scenario.is_some());
        assert_eq!(io::list_saved(&root).len(), 1);
        let _ = std::fs::remove_dir_all(root);
    }

    struct Slow;
    impl Runner for Slow {
        fn run(&self, _s: &Scenario, tx: Sender<Progress>) -> Result<Vec<RunResult>> {
            for i in 0..1000 {
                Progress { run: 0, of: 1, fraction: i as f32 / 1000.0, message: "working".into() }.report(&tx)?;
                std::thread::sleep(Duration::from_millis(5));
            }
            Ok(vec![])
        }
    }

    #[test]
    fn cancel_stops_a_running_job_and_the_queue_continues() {
        let root = temp_root("cancel");
        let mut m = RunManager::new(Box::new(Slow), root.clone());
        let a = m.queue(tiny("a", 1));
        let b = m.queue(tiny("b", 1));
        m.poll();
        assert_eq!(m.jobs[0].state, JobState::Running);
        assert_eq!(m.jobs[1].state, JobState::Queued);
        m.cancel(b);
        assert_eq!(m.jobs[1].state, JobState::Cancelled);
        m.cancel(a);
        assert_eq!(m.jobs[0].state, JobState::Cancelling);
        wait_for(&mut m, |m| !m.busy());
        assert_eq!(m.jobs[0].state, JobState::Cancelled);
        assert!(io::list_saved(&root).is_empty(), "cancelled jobs save nothing");
        let _ = std::fs::remove_dir_all(root);
    }

    /// Runs a few slices, then finishes; the second slice can be cancelled.
    struct Sliced(u32);
    impl Stepper for Sliced {
        fn step(&mut self, _budget: Duration) -> Result<StepOutcome> {
            self.0 += 1;
            if self.0 < 3 {
                return Ok(StepOutcome::Running(Progress { run: 0, of: 1, fraction: self.0 as f32 / 3.0, message: "slice".into() }));
            }
            Ok(StepOutcome::Done(vec![crate::demo::demo_run(&tiny("s", 1), 0)]))
        }
    }
    struct SlicedRunner;
    impl Runner for SlicedRunner {
        fn run(&self, _s: &Scenario, _tx: Sender<Progress>) -> Result<Vec<RunResult>> {
            Err(Error::Invalid(vec!["must not run on a thread".into()]))
        }
        fn stepper(&self, _s: &Scenario) -> Option<Box<dyn Stepper>> {
            Some(Box::new(Sliced(0)))
        }
    }

    #[test]
    fn inline_jobs_advance_from_poll_keep_results_in_memory_and_cancel() {
        let root = temp_root("inline");
        let mut m = RunManager::new(Box::new(SlicedRunner), root.clone());
        m.set_inline(true);
        assert!(m.is_inline());
        let a = m.queue(tiny("a", 1));
        assert!(m.poll().is_empty(), "the first poll only starts the job");
        assert_eq!(m.jobs[0].state, JobState::Running);
        assert!(m.poll().is_empty());
        assert!((m.jobs[0].progress.as_ref().unwrap().overall() - 1.0 / 3.0).abs() < 1e-6);
        assert!(m.poll().is_empty());
        let done = m.poll();
        assert_eq!(done.len(), 1);
        assert_eq!(done[0].job, a);
        assert_eq!(m.jobs[0].state, JobState::Done);
        assert!(!done[0].dir.exists(), "nothing is written to disk");
        assert!(io::list_saved(&root).is_empty());
        let b = m.queue(tiny("b", 1));
        m.poll();
        m.poll();
        m.cancel(b);
        assert_eq!(m.jobs[1].state, JobState::Cancelled);
        assert!(!m.busy());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn progress_overall_combines_run_and_fraction() {
        let p = Progress { run: 1, of: 4, fraction: 0.5, message: String::new() };
        assert!((p.overall() - 0.375).abs() < 1e-6);
    }
}
