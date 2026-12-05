//! The non-health life course: work, retirement, households, wealth and firms, month by month.
//!
//! [`LifeCourse::step_month`] advances the population one month. Randomness comes from
//! `StreamKind::Life` (scenario-invariant), one stream per person per month from which a fixed
//! number of uniforms is drawn up front, so a person's exogenous draws never depend on what happened
//! to anyone else or on any scenario-dependent state. Scenario-dependent inputs (health-driven work
//! capacity, access to coverage before 65) only move *thresholds*, never the draws.
//! No `Decision` stream is used: acceptance of outside job offers is decided by the coverage and
//! market crates (`ConsiderJobChange`) and applied with [`LifeCourse::apply_job_change`].
//!
//! # Mechanisms
//!
//! * **Labour market tied to the macro state.** Layoffs scale with `(u / u_ref)^e` and the regime,
//!   concentrated in cyclical industries (`population.industry.NN.cyclicality`) and in firms
//!   above their headcount target; quits fall as unemployment rises; the job-finding probability
//!   falls with unemployment and with the length of the spell; hires go to firms with openings
//!   (target headcount above current), so a downturn cuts openings as well as raising layoffs. An
//!   integral correction (`tracking_kappa`) nudges the simulated unemployment rate toward the
//!   macro path, which is an input.
//! * **Firms.** Headcount targets follow GDP growth (Okun-style) and firm-specific noise that is
//!   larger for small firms; firms die with size-dependent hazards that rise in recessions and crises
//!   (their workers are laid off); births reuse dormant or dead slots (see
//!   [`crate::synth::Synthesized::employers`]), fewer in downturns. The sample is of workers, so births are
//!   counted in workers: each is one sampled worker at a new firm whose size is drawn size-biased, in the size
//!   mix of the exits (micro, small, mid, self-employed), so job turnover does not drift toward micro firms. `workforce` statistics, size
//!   bands, vacancy and quit rates are refreshed every month.
//! * **Life events.** Leaving school, entering the labour force at 18, retirement (hazard by age,
//!   shifted for ages 55 to 64 by a caller-supplied coverage-access signal), partnership and
//!   divorce, children leaving home, and widowhood handled by clearing links to dead partners.
//! * **Health to work.** A work capacity below `capacity_hours_cut` cuts hours (and pay) in
//!   proportion; below `capacity_exit` workers leave work with disability income after a waiting period;
//!   they search again once capacity is restored.
//! * **Money.** Wages grow with the macro wage path plus an experience term; other income is
//!   indexed to CPI; saving rises with income (rates are net of average expense shocks and card interest,
//!   which are credited back); retirees spend assets down; unemployed people draw down assets (then borrow);
//!   random expense shocks hit everyone; assets earn cash and equity returns by wealth class; home
//!   equity follows house prices; unsecured debt accrues interest and is amortised from assets.
//!   Marginal tax rates are refreshed each January.
//!
//! # Simplifications
//!
//! * Unemployment duration, health exit date, usual hours, last full wage and transient (UI,
//!   disability) income are kept in side columns of this struct, not in `People`.
//! * Hiring ignores industry persistence: a displaced worker may be hired by any firm with openings.
//! * Partnerships are formed between unpartnered heterosexual adults of the same region; same-sex
//!   couples exist in the initial population but new ones are not formed.
//! * Money is not pooled across household members in the saving and drawdown flows.
//! * Births and deaths of people belong to the health crate; newborns are picked up automatically and
//!   reach adulthood at 18 (education drawn then, tilted by the head's education).
//! * Medical debt is untouched here (the delivery and coverage crates own it).

use crate::config::{PopParams, dis_band};
use crate::employers::{BAND_MIN, fill_employer, refresh_scaled};
use crate::finance::refresh_all_marginal_rates;
use crate::occupation;
use crate::regions::RegionProfile;
use crate::synth::{NO_PARTNER, Synthesized, age_curve, labor_band};
use crate::tax::Filing;
use crate::util::{band, inv_norm_cdf};
use hs_core::ctx::Ctx;
use hs_core::employer::{Employer, Industry, Sector, WorkforceStats};
use hs_core::ids::{EmployerId, PersonId, RegionId};
use hs_core::metrics::LifeEventKind;
use hs_core::params::ParamSet;
use hs_core::people::{EmploymentStatus, People, PersonFlags, Sex};
use hs_core::rng::{StreamKind, hash_combine, sample};
use hs_core::units::{Money, Month};

/// A worker's outside job offer, produced by [`LifeCourse::step_month`]. The coverage and market
/// crates decide whether to accept (`ConsiderJobChange`); if so call [`LifeCourse::apply_job_change`].
/// Offers expire at the next `step_month`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct JobOffer {
    /// The worker receiving the offer.
    pub person: PersonId,
    /// The employer making it.
    pub employer: EmployerId,
    /// Offered annual wage (cents).
    pub wage_annual: Money,
    /// Offered weekly hours.
    pub hours_per_week: u8,
    /// Month the offer was made.
    pub month: Month,
}

/// Why a person's employer changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChangeKind {
    /// Laid off by a firm that continues.
    Layoff,
    /// Laid off because the firm closed.
    FirmClosed,
    /// Quit and moved straight to another employer.
    JobToJob,
    /// Quit or left work without a new job.
    QuitToSearch,
    /// Hired (from unemployment, school or non-participation).
    Hire,
    /// Retired.
    Retire,
    /// Left work because of poor health.
    HealthExit,
    /// Left the labour force.
    LeftLaborForce,
}

/// One change of employer or employment status this month, for the coverage crate (COBRA, new
/// eligibility) and for reporting.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EmploymentChange {
    /// The person.
    pub person: PersonId,
    /// Previous employer, if any.
    pub from: Option<EmployerId>,
    /// New employer, if any.
    pub to: Option<EmployerId>,
    /// What happened.
    pub kind: ChangeKind,
}

/// Counts of the last month's events.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MonthStats {
    /// Layoffs (including firm closures).
    pub layoffs: u32,
    /// Quits (to another job or to search).
    pub quits: u32,
    /// Hires from outside employment.
    pub hires: u32,
    /// Job-to-job moves.
    pub job_to_job: u32,
    /// Retirements.
    pub retirements: u32,
    /// Exits from work for health reasons.
    pub health_exits: u32,
    /// Returns to the labour force after a health exit.
    pub health_returns: u32,
    /// People entering the work-limiting disability state (from unmodelled causes or by a health exit from work).
    pub disability_onsets: u32,
    /// People leaving the work-limiting disability state under 65 (recovery).
    pub disability_exits: u32,
    /// Young people entering adulthood.
    pub new_adults: u32,
    /// Partnerships formed.
    pub partnerships: u32,
    /// Partnerships ended.
    pub divorces: u32,
    /// People leaving their parents' household.
    pub left_home: u32,
    /// Firms closed.
    pub firm_deaths: u32,
    /// Firms started.
    pub firm_births: u32,
    /// Outside offers produced.
    pub offers: u32,
    /// People entering the labour force as job seekers (school leavers, re-entrants).
    pub labor_entries: u32,
    /// People leaving the labour force (not retirement or health).
    pub labor_exits: u32,
    /// Unemployment rate in the simulated population at the start of the month.
    pub unemployment_rate: f64,
}

const DRAWS: usize = 22;
const SALT_PERSON: u32 = 1;
const SALT_FIRM: u32 = 2;
const SALT_BIRTHS: u32 = 3;
const SALT_NEWFIRM: u32 = 4;
const SALT_PAIRING: u32 = 5;
const NO_EDU: u8 = u8::MAX;
const GLOBAL_ENTITY: u64 = 0xFFFF_FFFF_FFFF;

/// The monthly life-course engine; owns the side columns that `People` does not carry.
#[derive(Clone, Debug)]
pub struct LifeCourse {
    state_economies: Option<std::sync::Arc<crate::state_profile::StateEconomies>>,
    cfg: PopParams,
    regions: Vec<RegionProfile>,
    // ---- per-person side columns (indexed by PersonId)
    education: Vec<u8>,
    partner: Vec<u32>,
    home_equity: Vec<Money>,
    full_wage: Vec<Money>,
    usual_hours: Vec<u8>,
    unemp_months: Vec<u16>,
    health_exit: Vec<u32>,
    transient_income: Vec<Money>,
    /// How a person entered the disability state: 0 not in it, 1 unmodelled cause (stays until the exit hazard
    /// fires), 2 health-driven exit from work (follows the health crate's work capacity).
    dis_origin: Vec<u8>,
    // ---- per-employer side columns
    target: Vec<f32>,
    active: Vec<bool>,
    generation: Vec<u32>,
    quit_rate_ema: Vec<f32>,
    sole: Vec<bool>,
    ind_quit_rel: Vec<f64>,
    // ---- outputs of the last month
    offers: Vec<JobOffer>,
    changes: Vec<EmploymentChange>,
    stats: MonthStats,
    /// Smoothed monthly rate at which labour-force members of each labour band and sex leave for reasons other than
    /// health or retirement (from work, and from unemployment), measured in the simulation; negative until measured.
    lf_out: [[f64; 2]; crate::config::LABOR_BANDS],
    /// Smoothed ratio of labour-force members to people who may re-enter (out of the labour force, not students, not
    /// work-limited, not after a health exit), by labour band and sex; negative until measured.
    lf_ratio: [[f64; 2]; crate::config::LABOR_BANDS],
    pending_seekers: Vec<u32>,
    /// Sampled workers currently attached to each employer.
    sampled: Vec<u32>,
    /// True size of the real firm each employer stands for, and the sample it had then.
    base_true: Vec<u32>,
    base_sampled: Vec<u32>,
    /// Log of the integral correction pulling simulated unemployment toward the macro rate.
    track: f64,
}

#[inline]
fn u_to_z(u: f64) -> f64 {
    inv_norm_cdf(u.clamp(1e-9, 1.0 - 1e-9))
}

impl LifeCourse {
    /// Build from the parameters and a fresh synthesis.
    pub fn new(params: &ParamSet, synth: &Synthesized) -> LifeCourse {
        let mut cfg = PopParams::from_params(params);
        if let Some((profile, year)) = synth.starting_profile { profile.apply(&mut cfg, year); }
        LifeCourse::from_config(cfg, synth)
    }

    /// Build from resolved parameters (see [`LifeCourse::new`]).
    pub fn from_config(cfg: PopParams, synth: &Synthesized) -> LifeCourse {
        let p = &synth.people;
        let n = p.len();
        let mut full_wage = Vec::with_capacity(n);
        let mut usual_hours = Vec::with_capacity(n);
        for i in 0..n {
            let age = p.age_years(PersonId(i as u32), Month::ZERO) as f64;
            let edu = synth.education[i] as usize;
            if p.employment[i].is_employed() {
                full_wage.push(p.wage_annual[i]);
                usual_hours.push(p.hours_per_week[i]);
            } else {
                let region = &synth.regions[p.region[i].idx()];
                let market = synth.state_economies.as_ref().map_or(&cfg, |s| s.for_residence(p.households.residence(p.household[i])));
                let w = market.money.median_ft[edu] * age_curve(&cfg, age) * region.income_index.powf(cfg.money.region_elasticity);
                full_wage.push(Money::from_dollars(w));
                usual_hours.push(cfg.labor.ft_hours.0 as u8);
            }
        }
        // People who start in the disability state out of the labour force draw their disability income as transient
        // income, so leaving the state takes it away again.
        let transient_income: Vec<Money> = (0..n)
            .map(|i| {
                let limited = p.flags[i].contains(hs_core::people::PersonFlags::WORK_LIMITED);
                if limited && p.employment[i] == EmploymentStatus::NotInLaborForce && p.age_years(PersonId(i as u32), Month::ZERO) >= 25 {
                    p.income[i].non_negative()
                } else {
                    Money::ZERO
                }
            })
            .collect();
        let avg_quit: f64 = cfg.labor.industries.iter().map(|i| i.emp_share * i.quit_rate).sum::<f64>().max(1e-9);
        let ind_quit_rel = cfg.labor.industries.iter().map(|i| i.quit_rate / avg_quit).collect();
        let ne = synth.employers.len();
        let target = synth
            .employers
            .iter()
            .zip(&synth.sampled)
            .map(|(e, s)| *s as f32 * (1.0 + cfg.labor.industries[e.industry.0 as usize].vacancy_rate as f32))
            .collect();
        let active = synth.sampled.iter().map(|s| *s > 0).collect();
        let quit_rate_ema = synth.employers.iter().map(|e| e.labor_market.quit_rate).collect();
        LifeCourse {
            state_economies: synth.state_economies.clone(),
            regions: synth.regions.clone(),
            education: synth.education.clone(),
            partner: synth.partner.clone(),
            home_equity: synth.home_equity.clone(),
            full_wage,
            usual_hours,
            unemp_months: vec![0; n],
            health_exit: vec![0; n],
            transient_income,
            dis_origin: (0..n).map(|i| p.flags[i].contains(PersonFlags::WORK_LIMITED) as u8).collect(),
            target,
            active,
            generation: vec![0; ne],
            quit_rate_ema,
            sole: synth.sole_proprietor.clone(),
            ind_quit_rel,
            offers: Vec::new(),
            changes: Vec::new(),
            stats: MonthStats::default(),
            lf_out: [[-1.0; 2]; crate::config::LABOR_BANDS],
            lf_ratio: [[-1.0; 2]; crate::config::LABOR_BANDS],
            pending_seekers: Vec::new(),
            sampled: synth.sampled.clone(),
            base_true: synth.employers.iter().map(|e| e.workforce.headcount).collect(),
            base_sampled: synth.sampled.clone(),
            track: 0.0,
            cfg,
        }
    }

    /// Outside job offers produced by the last `step_month`.
    pub fn offers(&self) -> &[JobOffer] {
        &self.offers
    }

    /// Take (and clear) the offers produced by the last `step_month`.
    pub fn take_offers(&mut self) -> Vec<JobOffer> {
        std::mem::take(&mut self.offers)
    }

    /// Changes of employer or employment status in the last `step_month`.
    pub fn employment_changes(&self) -> &[EmploymentChange] {
        &self.changes
    }

    /// Counts of the last month's events.
    pub fn last_month(&self) -> &MonthStats {
        &self.stats
    }

    /// Partner of `p`, if any (raw ids in [`Synthesized::partner`]; maintained here).
    pub fn partner_of(&self, p: PersonId) -> Option<PersonId> {
        self.partner.get(p.idx()).copied().filter(|x| *x != NO_PARTNER).map(PersonId)
    }

    /// Education level of `p` (0 below high school .. 4 graduate); `None` for a child not yet adult.
    pub fn education_of(&self, p: PersonId) -> Option<u8> {
        self.education.get(p.idx()).copied().filter(|e| *e != NO_EDU)
    }

    /// Home equity of `p`.
    pub fn home_equity_of(&self, p: PersonId) -> Money {
        self.home_equity.get(p.idx()).copied().unwrap_or(Money::ZERO)
    }

    /// `true` if the employer slot currently holds an operating firm.
    pub fn is_active(&self, e: EmployerId) -> bool {
        self.active.get(e.idx()).copied().unwrap_or(false)
    }

    /// How many times the employer slot has been reused by a new firm (0 for the original firm).
    /// A coverage crate keeping per-employer state should reset it when this changes.
    pub fn firm_generation(&self, e: EmployerId) -> u32 {
        self.generation.get(e.idx()).copied().unwrap_or(0)
    }

    /// Current target of the firm's sampled workforce (openings are the target minus the sampled headcount).
    pub fn headcount_target(&self, e: EmployerId) -> f32 {
        self.target.get(e.idx()).copied().unwrap_or(0.0)
    }

    /// Sampled people currently employed by the employer. Its `workforce.headcount` is the size of
    /// the real firm it stands for (see the `employers` module docs); this is the number of
    /// simulated workers it has.
    pub fn sampled_headcount(&self, e: EmployerId) -> u32 {
        self.sampled.get(e.idx()).copied().unwrap_or(0)
    }

    /// `true` if the employer is a one-person (self-employed) firm.
    pub fn is_sole_proprietor(&self, e: EmployerId) -> bool {
        self.sole.get(e.idx()).copied().unwrap_or(false)
    }

    fn ensure_len(&mut self, people: &People) {
        let n = people.len();
        if self.education.len() < n {
            self.education.resize(n, NO_EDU);
            self.partner.resize(n, NO_PARTNER);
            self.home_equity.resize(n, Money::ZERO);
            self.full_wage.resize(n, Money::ZERO);
            self.usual_hours.resize(n, self.cfg.labor.ft_hours.0 as u8);
            self.unemp_months.resize(n, 0);
            self.health_exit.resize(n, 0);
            self.transient_income.resize(n, Money::ZERO);
            self.dis_origin.resize(n, 0);
        }
    }

    /// Set up an adult who was added to `people` after the start rather than born into it (an immigrant): draws
    /// education, a full-time wage for the person's age and region, and the labour-market state. Arrivals under 65 who
    /// take part in the labour force start as job seekers (hired by firms with openings like anyone else, so an
    /// arrival does not conjure jobs); students under 25 and people outside the labour force are drawn with the
    /// native rates for their age and sex; arrivals at 65 or more are retired with no pension income (new arrivals do
    /// not qualify for Social Security). Children keep the child status and are handled at 18 like native children.
    /// `u` is four uniforms: education, participation, wage, student.
    /// Job capacity, for diagnostics: (active firm agents, free agent slots, summed target headcount of the active
    /// agents in sampled workers, sampled workers employed at them).
    pub fn capacity(&self) -> (usize, usize, f64, u64) {
        let act = self.active.iter().filter(|a| **a).count();
        let tgt: f64 = self.target.iter().zip(&self.active).filter(|(_, a)| **a).map(|(t, _)| t.round() as f64).sum();
        let samp: u64 = self.sampled.iter().zip(&self.active).filter(|(_, a)| **a).map(|(s, _)| *s as u64).sum();
        (act, self.active.len() - act, tgt, samp)
    }

    pub fn admit_arrival(&mut self, people: &mut People, id: PersonId, now: Month, u: [f64; 4]) {
        self.ensure_len(people);
        let i = id.idx();
        let age = people.age_years(id, now);
        if age < 18 {
            return;
        }
        let cfg = self.state_economies.as_ref().map_or(&self.cfg, |s| s.for_residence(people.households.residence(people.household[i])));
        let money = &cfg.money;
        let edu = weighted_u(u[0], &money.education[0]);
        self.education[i] = edu as u8;
        let lb = labor_band(age);
        let lfpr = if people.sex[i] == Sex::Male { cfg.labor.lfpr_male[lb] } else { cfg.labor.lfpr_female[lb] };
        let region_income = self.regions[people.region[i].idx()].income_index;
        let w = money.median_ft[edu] * age_curve(cfg, age as f64) * region_income.powf(money.region_elasticity) * (money.wage_sigma * u_to_z(u[2])).exp();
        self.full_wage[i] = Money::from_dollars(w);
        people.employment[i] = if age >= 65 {
            EmploymentStatus::Retired
        } else if u[1] < lfpr {
            self.unemp_months[i] = 0;
            EmploymentStatus::Unemployed
        } else if age < 25 && u[3] < (cfg.labor.student_share[0] / (1.0 - lfpr).max(1e-9)).min(1.0) {
            EmploymentStatus::Student
        } else {
            EmploymentStatus::NotInLaborForce
        };
    }

    /// Apply an accepted outside offer: the worker moves to the offer's employer at its wage and hours,
    /// tenure restarts and the job-lock counter is reset. ESI fields on `People` are left for the
    /// coverage crate to reconcile (it can compare the old and new employer). Returns `false` (and
    /// changes nothing) if the person is not employed, the employer is closed, or it is the same employer.
    pub fn apply_job_change(&mut self, people: &mut People, employers: &mut [Employer], offer: &JobOffer, now: Month) -> bool {
        let i = offer.person.idx();
        let to = offer.employer.idx();
        if !self.ensure_ok(people, i, to) {
            return false;
        }
        let Some(from) = people.employment[i].employer() else { return false };
        if from == offer.employer || !self.active[to] {
            return false;
        }
        apply_job_change(people, employers, offer, now);
        self.sampled[from.idx()] = self.sampled[from.idx()].saturating_sub(1);
        self.sampled[to] += 1;
        for k in [from.idx(), to] {
            let c = self.sampled[k];
            let (bt, bs) = (self.base_true[k], self.base_sampled[k]);
            let t = if c == 0 { 0 } else if self.sole[k] { 1 } else if bs >= 5 { (bt as f64 * c as f64 / bs as f64).round() as u32 } else { bt.max(c) };
            employers[k].workforce.headcount = t.max(c);
            employers[k].refresh_size_band();
        }
        self.full_wage[i] = offer.wage_annual;
        self.usual_hours[i] = offer.hours_per_week;
        self.changes.push(EmploymentChange { person: offer.person, from: Some(from), to: Some(offer.employer), kind: ChangeKind::JobToJob });
        true
    }

    /// Recompute workforce statistics, setting each employer's `headcount` to its true size: the
    /// size of the real firm it stands for, scaled with the sampled workforce for grouped agents
    /// (base sample of five or more) and held fixed (never below the sample) for single-worker agents.
    fn rescale(&mut self, people: &People, employers: &mut [Employer], now: Month, wages: bool) {
        let ft = self.cfg.firm.ft_threshold;
        let (bt, bs, sole) = (&self.base_true, &self.base_sampled, &self.sole);
        let rep = |e: usize, c: u32| -> u32 {
            if c == 0 {
                0
            } else if sole.get(e).copied().unwrap_or(false) {
                1
            } else if bs[e] >= 5 {
                (bt[e] as f64 * c as f64 / bs[e] as f64).round() as u32
            } else {
                bt[e].max(c)
            }
        };
        self.sampled = refresh_scaled(people, employers, now, ft, wages, &rep);
    }

    fn ensure_ok(&mut self, people: &People, i: usize, to: usize) -> bool {
        self.ensure_len(people);
        i < people.len() && to < self.active.len() && people.alive[i]
    }

    /// Advance one month. `work_capacity(p)` is the person's current capacity to work, `0..=1`
    /// (the health crate's answer; scenario-dependent). Retirement before 65 uses a neutral
    /// coverage-access signal; use [`step_month_with`](Self::step_month_with) to supply one.
    pub fn step_month(&mut self, ctx: &mut Ctx, people: &mut People, employers: &mut [Employer], work_capacity: &dyn Fn(PersonId) -> f32) {
        let neutral = self.cfg.life.retire_access_ref as f32;
        self.step_month_with(ctx, people, employers, work_capacity, &move |_| neutral);
    }

    /// As [`step_month`](Self::step_month) with a hook for retirement before 65.
    /// `pre65_access(p)` is in `0..=1`: how accessible coverage is to `p` without a job
    /// (retiree plans, subsidised individual market, public programmes), as determined by the
    /// scenario. Ages 55 to 64 scale the retirement hazard by
    /// `1 + retire_access_elasticity * (access - retire_access_ref)`, the "job lock before 65" channel.
    pub fn step_month_with(
        &mut self,
        ctx: &mut Ctx,
        people: &mut People,
        employers: &mut [Employer],
        work_capacity: &dyn Fn(PersonId) -> f32,
        pre65_access: &dyn Fn(PersonId) -> f32,
    ) {
        self.ensure_len(people);
        let now = ctx.month;
        let mac = *ctx.macro_state();
        self.stats = MonthStats::default();
        self.offers.clear();
        self.changes.clear();
        self.rescale(people, employers, now, false);
        self.step_firms(ctx, employers, &mac);
        let drivers = self.drivers(people, &mac);
        self.stats.unemployment_rate = drivers.u_sim;
        self.step_people(ctx, people, employers, work_capacity, pre65_access, &mac, &drivers);
        self.step_pairs(ctx, people);
        self.rescale(people, employers, now, false);
        self.update_firm_labor_market(employers);
        if now.month_of_year() == ctx.annual_month {
            self.rescale(people, employers, now, true);
            refresh_all_marginal_rates(people, &self.partner, &self.cfg, &self.regions, now);
            for e in employers.iter_mut() {
                if self.active[e.id.idx()] && e.workforce.headcount > 0 {
                    // payroll from the people store
                    e.finances.payroll = Money::from_dollars(e.workforce.median_wage.dollars() * e.workforce.headcount as f64);
                }
            }
        }
        let s = &self.stats;
        ctx.sink.add("life.layoffs", s.layoffs as f64);
        ctx.sink.add("life.quits", s.quits as f64);
        ctx.sink.add("life.hires", s.hires as f64);
        ctx.sink.add("life.retirements", s.retirements as f64);
        ctx.sink.add("life.health_exits", s.health_exits as f64);
        ctx.sink.add("life.disability_onsets", s.disability_onsets as f64);
        ctx.sink.add("life.disability_exits", s.disability_exits as f64);
        ctx.sink.add("life.partnerships", s.partnerships as f64);
        ctx.sink.add("life.divorces", s.divorces as f64);
        ctx.sink.add("life.firm_deaths", s.firm_deaths as f64);
        ctx.sink.add("life.firm_births", s.firm_births as f64);
        ctx.sink.set_gauge("life.unemployment_rate", s.unemployment_rate);
    }

    // ------------------------------------------------------------------ drivers

    fn drivers(&mut self, people: &People, mac: &hs_core::macroecon::MacroState) -> Drivers {
        let l = self.cfg.life.clone();
        let (mut emp, mut unemp) = (0u64, 0u64);
        for i in 0..people.len() {
            if !people.alive[i] {
                continue;
            }
            match people.employment[i] {
                EmploymentStatus::Employed { .. } => emp += 1,
                EmploymentStatus::Unemployed => unemp += 1,
                _ => {}
            }
        }
        let u_sim = if emp + unemp > 0 { unemp as f64 / (emp + unemp) as f64 } else { 0.0 };
        let u = mac.unemployment_rate.max(0.005);
        self.track = (self.track + l.kappa * (u - u_sim) / u.max(0.01)).clamp(-1.1, 1.1);
        let corr = self.track.exp();
        Drivers {
            u_sim,
            layoff_mult: (u / l.u_ref).powf(l.layoff_elasticity) * l.layoff_regime[mac.regime.index()],
            quit_mult: (l.u_ref / u).powf(l.quit_elasticity),
            find_mult: (l.u_ref / u).powf(l.find_elasticity),
            tight: (l.u_ref / u).powf(l.offer_tightness),
            corr,
        }
    }

    // ------------------------------------------------------------------ firms

    fn step_firms(&mut self, ctx: &mut Ctx, employers: &mut [Employer], mac: &hs_core::macroecon::MacroState) {
        let l = self.cfg.life.clone();
        let ri = mac.regime.index();
        let now = ctx.month;
        let mut free: Vec<usize> = Vec::new();
        // Sampled workers expected to lose their firm this year, by the single-worker agents' band (micro, small, mid)
        // and, last, the self-employed.
        let mut exits = [0.0f64; 4];
        #[allow(clippy::needless_range_loop)]
        for e in 0..employers.len() {
            if !self.active[e] {
                free.push(e);
                continue;
            }
            let band = employers[e].size_band.index();
            let cyc = self.cfg.labor.industries[employers[e].industry.0 as usize].cyclicality;
            let mut rng = ctx.rng(StreamKind::Life, e as u64 | ((self.generation[e] as u64) << 32), SALT_FIRM);
            let (u_g, u_d) = (sample::uniform(&mut rng), sample::uniform(&mut rng));
            let growth = l.trend_target + l.employment_beta * (mac.gdp_growth - l.trend_gdp) * cyc;
            let noise = l.firm_growth_sd[band] * u_to_z(u_g) / 12f64.sqrt();
            if !self.sole[e] {
                self.target[e] = (self.target[e] as f64 * (growth / 12.0 + noise).exp()).max(0.0) as f32;
            }
            // Revenue follows nominal growth.
            let nominal = mac.gdp_growth + mac.cpi_inflation;
            employers[e].finances.revenue = employers[e].finances.revenue.mul_f64(1.0 + nominal * cyc.min(1.5) / 12.0);
            let exit_year = (l.firm_exit[band] * l.firm_exit_regime[ri] * (1.0 + 0.5 * (cyc - 1.0))).clamp(0.0, 0.95);
            // Grouped agents (several sampled workers of different real firms) never close wholesale.
            let groupe = !self.sole[e] && self.base_sampled[e] >= 5;
            let exit_base = l.firm_exit[band] * (1.0 + 0.5 * (cyc - 1.0));
            if self.sole[e] {
                exits[3] += exit_base * self.sampled[e] as f64;
            } else if band < 3 {
                exits[band] += exit_base * self.sampled[e] as f64;
            }
            if !groupe && u_d < sample::annual_to_monthly_prob(exit_year) {
                self.close_firm(&mut employers[e]);
                self.stats.firm_deaths += 1;
                free.push(e);
            }
        }
        // Births into free slots. The sample is of workers, so a birth is one sampled worker at a new firm whose size is
        // drawn size-biased. Entry replaces exit worker for worker in the normal course (the sampled workers a firm of
        // each size class loses at its baseline exit hazard), at the ratio of the birth rate to the micro-firm exit
        // rate, and moves with the regime's birth multiplier alone.
        let mut rng = ctx.rng(StreamKind::Life, GLOBAL_ENTITY, SALT_BIRTHS);
        let total_exit: f64 = exits.iter().sum();
        let band_w: Vec<f64> = if total_exit > 0.0 { exits.to_vec() } else { vec![1.0, 0.0, 0.0, 0.0] };
        let lambda = l.firm_birth / l.firm_exit[0].max(1e-6) * l.firm_birth_regime[ri] * total_exit / 12.0;
        let births = sample::poisson(&mut rng, lambda) as usize;
        free.sort_unstable();
        // Never reuse a slot closed this very month: its workers are still being laid off.
        free.retain(|&slot| self.sampled[slot] == 0);
        for &slot in free.iter().take(births) {
            let pick = crate::util::pick(&mut rng, &band_w);
            self.open_firm(ctx, &mut employers[slot], now, pick.min(2), pick == 3);
            self.stats.firm_births += 1;
        }
    }

    fn close_firm(&mut self, e: &mut Employer) {
        let i = e.id.idx();
        self.active[i] = false;
        self.target[i] = 0.0;
        e.funding = hs_core::employer::Funding::None;
        e.plan_menu.clear();
        e.broker = None;
    }

    fn open_firm(&mut self, ctx: &Ctx, e: &mut Employer, now: Month, band: usize, sole: bool) {
        let i = e.id.idx();
        self.generation[i] += 1;
        let mut rng = ctx.rng(StreamKind::Life, e.id.raw() | ((self.generation[i] as u64) << 32), SALT_NEWFIRM);
        let w: Vec<f64> = self.cfg.labor.industries.iter().map(|x| x.emp_share * (1.0 - x.public_share)).collect();
        let ind = crate::util::pick(&mut rng, &w);
        let wr: Vec<f64> = self.regions.iter().map(|r| r.population_share).collect();
        let region = crate::util::pick(&mut rng, &wr);
        // One sampled worker at a real firm of the start-up size, drawn size-biased as at synthesis.
        let size = crate::util::bounded_power_law(&mut rng, self.cfg.firm.size_exponent[band] - 1.0, BAND_MIN[band] as f64, BAND_MIN[band + 1] as f64).floor().min(BAND_MIN[band + 1] as f64 - 1.0);
        let size = if sole { 1.0 } else { size };
        *e = Employer::new(e.id, Industry(ind as u8), Sector::Private, RegionId(region as u8), WorkforceStats::default());
        e.workforce.headcount = 0;
        self.base_true[i] = size as u32;
        self.base_sampled[i] = 1;
        self.sampled[i] = 0;
        self.target[i] = 1.0;
        self.active[i] = true;
        self.sole[i] = sole;
        self.quit_rate_ema[i] = self.cfg.labor.industries[ind].quit_rate as f32;
        // Attributes as at synthesis; headcount 0 is treated as 1 for revenue.
        let premium = self.cfg.firm.wage_premium_size[0] + self.cfg.firm.wage_premium_sd * sample::standard_normal(&mut rng);
        fill_employer(&mut rng, &self.cfg, e, premium, Money::ZERO);
        let _ = now;
    }

    fn update_firm_labor_market(&mut self, employers: &mut [Employer]) {
        for e in employers.iter_mut() {
            let i = e.id.idx();
            if !self.active[i] {
                e.labor_market.vacancy_rate = 0.0;
                continue;
            }
            let h = self.sampled[i] as f32;
            let open = (self.target[i].round() - h).max(0.0);
            e.labor_market.vacancy_rate = if h > 0.0 { open / h } else { open.min(1.0) };
            e.labor_market.quit_rate = self.quit_rate_ema[i];
        }
    }

    // ------------------------------------------------------------------ people

    #[allow(clippy::too_many_arguments)]
    fn step_people(
        &mut self,
        ctx: &mut Ctx,
        people: &mut People,
        employers: &mut [Employer],
        work_capacity: &dyn Fn(PersonId) -> f32,
        pre65_access: &dyn Fn(PersonId) -> f32,
        mac: &hs_core::macroecon::MacroState,
        d: &Drivers,
    ) {
        let n = people.len();
        let now = ctx.month;
        let state_economies = self.state_economies.clone();
        let cfg = self.cfg.clone();
        let cfg = &cfg;
        let l = &cfg.life;
        // Reference unemployment rate of each labour band (the economy-wide reference scaled by the band's relative
        // unemployment, normalised over the labour force as at synthesis), for the participation balance below.
        let u_band: [f64; crate::config::LABOR_BANDS] = {
            let (mut lf, mut ue) = (0.0, 0.0);
            for age in 16..95u32 {
                let b5 = ((age / 5) as usize).min(crate::config::AGE_BANDS - 1);
                let share = cfg.age_share[b5] / if b5 == crate::config::AGE_BANDS - 1 { 10.0 } else { 5.0 };
                let lb = labor_band(age);
                let lfpr = 0.5 * (cfg.labor.lfpr_male[lb] + cfg.labor.lfpr_female[lb]);
                lf += share * lfpr;
                ue += share * lfpr * cfg.labor.unemp_mult[lb];
            }
            let norm = if lf > 0.0 { ue / lf } else { 1.0 };
            std::array::from_fn(|b| (l.u_ref * cfg.labor.unemp_mult[b] / norm).clamp(0.0, 0.6))
        };
        let money = &cfg.money;
        let ne = employers.len();
        // Live headcounts, targets and cumulative openings for hiring.
        let mut head: Vec<i64> = self.sampled.iter().map(|&c| c as i64).collect();
        let tgt: Vec<i64> = (0..ne).map(|e| if self.active[e] { self.target[e].round() as i64 } else { 0 }).collect();
        let mut cum: Vec<f64> = Vec::with_capacity(ne);
        let mut acc = 0.0;
        for e in 0..ne {
            acc += (tgt[e] - head[e]).max(0) as f64;
            cum.push(acc);
        }
        let open_total = acc;
        let mut quits_by_firm = vec![0u32; ne];
        let wage_m = mac.wage_growth * l.wage_pass_through / 12.0;
        let cpi_m = mac.cpi_inflation / 12.0;
        let cash_rate = (mac.policy_rate + money.cash_spread).max(0.0);
        let house_m = mac.house_price_return / 12.0;
        let start = if n > 0 { (hash_combine(ctx.seed(), now.0 as u64) % n as u64) as usize } else { 0 };
        let mut seekers: Vec<u32> = Vec::new();
        // Labour-force members and their non-health, non-retirement exits this month, by labour band and sex.
        let mut lf_tally = [[[0u64; 3]; 2]; crate::config::LABOR_BANDS];

        // Picks an employer with openings from a uniform; None if there is none.
        let pick_employer = |u: f64, head: &[i64], tgt: &[i64]| -> Option<usize> {
            if open_total <= 0.0 {
                return None;
            }
            let x = u * open_total;
            let e = cum.partition_point(|c| *c <= x).min(ne - 1);
            (tgt[e] - head[e] > 0).then_some(e)
        };

        for step in 0..n {
            let i = (start + step) % n;
            if !people.alive[i] {
                continue;
            }
            let pid = PersonId(i as u32);
            let mut rng = ctx.rng(StreamKind::Life, pid.raw(), SALT_PERSON);
            let u: [f64; DRAWS] = std::array::from_fn(|_| sample::uniform(&mut rng));
            let age_m = people.age_months(pid, now).0;
            let age = age_m / 12;
            let sex = people.sex[i];
            if self.partner[i] != NO_PARTNER && !people.alive[self.partner[i] as usize] {
                self.partner[i] = NO_PARTNER;
            }
            let lb = labor_band(age);
            let market = state_economies.as_ref().map_or(cfg, |s| s.for_residence(people.households.residence(people.household[i])));
            let lfpr = if sex == Sex::Male { market.labor.lfpr_male[lb] } else { market.labor.lfpr_female[lb] };
            let si = (sex == Sex::Female) as usize;
            if matches!(people.employment[i], EmploymentStatus::Employed { .. } | EmploymentStatus::Unemployed) && age >= 16 {
                lf_tally[lb][si][0] += 1;
            } else if people.employment[i] == EmploymentStatus::NotInLaborForce
                && (16..62).contains(&age)
                && !people.flags[i].contains(PersonFlags::WORK_LIMITED)
                && self.health_exit[i] == 0
            {
                lf_tally[lb][si][2] += 1;
            }
            let region_income = self.regions[people.region[i].idx()].income_index;
            let region_state = self.regions[people.region[i].idx()].state_tax_rate;

            // Other income (everything but the wage) is indexed to CPI.
            let old_wage = people.wage_annual[i];
            let mut other = people.income[i] - old_wage;
            if other > Money::ZERO {
                other = other.mul_f64(1.0 + cpi_m);
            }
            let mut new_wage = old_wage;

            // ---- work-limiting disability state: unmodelled onset, recovery, and the end of the state at 65
            let dp = &cfg.life.disability;
            let mut force_exit = false;
            if age >= 65 {
                if people.flags[i].contains(PersonFlags::WORK_LIMITED) {
                    // Disability benefits convert to retirement benefits; Medicare comes by age from here on.
                    people.flags[i].remove(PersonFlags::WORK_LIMITED);
                    self.dis_origin[i] = 0;
                    if people.employment[i] == EmploymentStatus::NotInLaborForce {
                        other = (other - self.transient_income[i]).non_negative();
                        self.transient_income[i] = Money::ZERO;
                        self.health_exit[i] = 0;
                        people.employment[i] = EmploymentStatus::Retired;
                        other += self.retirement_income(age, self.education[i], [u[16], u[17], u[18], u[19]]);
                    }
                }
            } else if !people.flags[i].contains(PersonFlags::WORK_LIMITED) {
                if u[20] < annual_hazard(dp.onset[dis_band(age)]) {
                    people.flags[i].insert(PersonFlags::WORK_LIMITED);
                    self.dis_origin[i] = 1;
                    self.stats.disability_onsets += 1;
                    ctx.sink.life_event(pid, now, LifeEventKind::Other, "disability begins", None);
                    match people.employment[i] {
                        EmploymentStatus::Employed { .. } => force_exit = true,
                        EmploymentStatus::Unemployed | EmploymentStatus::NotInLaborForce if age >= 18 => {
                            people.employment[i] = EmploymentStatus::NotInLaborForce;
                            if self.health_exit[i] == 0 {
                                self.health_exit[i] = now.0 + 1;
                            }
                        }
                        _ => {}
                    }
                }
            } else if self.dis_origin[i] == 1 && u[21] < annual_hazard(dp.exit[dis_band(age)]) && (work_capacity(pid) as f64) >= l.capacity.2 {
                people.flags[i].remove(PersonFlags::WORK_LIMITED);
                self.dis_origin[i] = 0;
                self.stats.disability_exits += 1;
                ctx.sink.life_event(pid, now, LifeEventKind::Other, "disability ends", None);
                if self.health_exit[i] == 0 {
                    // Started in the state, or was never counted as a health exit: the disability income stops.
                    other = (other - self.transient_income[i]).non_negative();
                    self.transient_income[i] = Money::ZERO;
                    if people.employment[i] == EmploymentStatus::NotInLaborForce && (18..62).contains(&age) {
                        people.employment[i] = EmploymentStatus::Unemployed;
                        self.unemp_months[i] = 0;
                    }
                }
            }
            // Capacity of a person whose limitation has a cause the health crate does not model.
            let cap_limit = if self.dis_origin[i] == 1 && people.flags[i].contains(PersonFlags::WORK_LIMITED) { dp.work_cap } else { 1.0 };

            match people.employment[i] {
                EmploymentStatus::Child => {
                    if age_m == 18 * 12 {
                        self.stats.new_adults += 1;
                        if self.education[i] == NO_EDU {
                            let head_edu = self.education[people.household_head(people.household[i]).idx()];
                            let base = &market.money.education[0];
                            let w: [f64; 5] = std::array::from_fn(|e| {
                                let he = if head_edu == NO_EDU { 2.0 } else { head_edu as f64 };
                                base[e] * (cfg.money.parent_tilt * (e as f64 - 2.0) * (he - 2.0)).exp()
                            });
                            self.education[i] = weighted_u(u[14], &w) as u8;
                        }
                        let stu = (cfg.labor.student_share[0] / (1.0 - lfpr).max(1e-9)).min(1.0);
                        people.employment[i] = if people.flags[i].contains(PersonFlags::WORK_LIMITED) {
                            EmploymentStatus::NotInLaborForce
                        } else if u[0] < lfpr {
                            self.unemp_months[i] = 0;
                            EmploymentStatus::Unemployed
                        } else if u[1] < stu {
                            EmploymentStatus::Student
                        } else {
                            EmploymentStatus::NotInLaborForce
                        };
                        let edu = self.education[i] as usize;
                        let w = market.money.median_ft[edu] * age_curve(cfg, 18.0) * region_income.powf(money.region_elasticity) * (money.wage_sigma * u_to_z(u[2])).exp();
                        self.full_wage[i] = Money::from_dollars(w);
                        ctx.sink.life_event(pid, now, LifeEventKind::EmploymentChange, "reached adulthood", None);
                    }
                }
                EmploymentStatus::Student => {
                    let k = if age < 22 { 0 } else if age < 25 { 1 } else { 2 };
                    if u[0] < l.student_exit[k] {
                        people.employment[i] = if u[1] < lfpr.max(0.05) && !people.flags[i].contains(PersonFlags::WORK_LIMITED) {
                            self.unemp_months[i] = 0;
                            self.stats.labor_entries += 1;
                            EmploymentStatus::Unemployed
                        } else {
                            EmploymentStatus::NotInLaborForce
                        };
                    }
                }
                EmploymentStatus::Employed { employer } => {
                    let e = employer.idx();
                    let ind_i = employers[e].industry.0 as usize;
                    let ip = &cfg.labor.industries[ind_i];
                    people.job_tenure_months[i] += 1;
                    // Pay: growth on the full-hours wage.
                    let usual = self.usual_hours[i].max(1);
                    let hrs = people.hours_per_week[i];
                    let mut full = if hrs >= usual {
                        self.usual_hours[i] = hrs;
                        old_wage
                    } else {
                        self.full_wage[i]
                    };
                    let exp_g = if age < 30 { l.experience_growth[0] } else if age < 45 { l.experience_growth[1] } else { l.experience_growth[2] };
                    full = full.mul_f64(1.0 + wage_m + exp_g / 12.0);
                    self.full_wage[i] = full;
                    let usual = self.usual_hours[i].max(1);
                    // Health.
                    let cap = (work_capacity(pid) as f64).min(cap_limit);
                    let (cut, exit_c, ret_c) = (l.capacity.0, l.capacity.1, l.capacity.2);
                    let mut hours = usual;
                    if cap < cut {
                        hours = ((usual as f64 * cap / cut).round() as u8).max(10).min(usual);
                    }
                    let mut left: Option<ChangeKind> = None;
                    if force_exit || (cap < exit_c && u[15] < l.capacity_monthly.0 * (1.0 - cap / exit_c).clamp(0.0, 1.0).max(0.2)) {
                        left = Some(ChangeKind::HealthExit);
                    }
                    let _ = ret_c;
                    // Retirement.
                    if left.is_none() && age >= 55 {
                        let mut h = annual_hazard(l.retire_annual_for(age));
                        if age < 65 {
                            let f = 1.0 + l.retire_access_elasticity * (pre65_access(pid) as f64 - l.retire_access_ref);
                            h *= f.clamp(0.2, 3.0);
                        }
                        if u[9] < h {
                            left = Some(ChangeKind::Retire);
                        }
                    }
                    // Closure, layoffs, quits, exits.
                    if left.is_none() && !self.active[e] {
                        left = Some(ChangeKind::FirmClosed);
                    }
                    let mut j2j_to: Option<usize> = None;
                    if left.is_none() {
                        let pressure = if tgt[e] > 0 { (head[e] as f64 / tgt[e] as f64).clamp(0.5, 2.0).powi(2) } else { 1.0 };
                        let cyc_mult = (1.0 + (d.layoff_mult - 1.0) * ip.cyclicality).max(0.1);
                        let tenure_mult = if people.job_tenure_months[i] < 12 { l.new_hire_layoff } else { 1.0 };
                        let h_layoff = (l.layoff * cyc_mult * tenure_mult * d.corr * pressure).min(0.5);
                        let qa = l.quit_age[if age < 25 { 0 } else if age < 35 { 1 } else if age < 55 { 2 } else { 3 }];
                        let h_quit = (l.quit * self.ind_quit_rel[ind_i] * qa * d.quit_mult).min(0.5);
                        let en = if age < 25 { l.emp_to_nilf[0] } else if age < 55 { l.emp_to_nilf[1] } else { l.emp_to_nilf[2] };
                        let h_nilf = en * if sex == Sex::Female { l.emp_to_nilf_female } else { 1.0 };
                        if u[0] < h_layoff {
                            left = Some(ChangeKind::Layoff);
                        } else if u[0] < h_layoff + h_quit {
                            quits_by_firm[e] += 1;
                            self.stats.quits += 1;
                            if u[1] < l.quit_to_job {
                                j2j_to = pick_employer(u[3], &head, &tgt).filter(|&t| t != e);
                            }
                            left = Some(if j2j_to.is_some() { ChangeKind::JobToJob } else { ChangeKind::QuitToSearch });
                        } else if u[0] < h_layoff + h_quit + h_nilf {
                            left = Some(ChangeKind::LeftLaborForce);
                        }
                    }
                    match left {
                        None => {
                            new_wage = full.mul_f64(hours as f64 / usual as f64);
                            people.hours_per_week[i] = hours;
                            // Outside offers.
                            let age_f = if age < 30 { l.offer_age.0 } else if age >= 55 { l.offer_age.1 } else { 1.0 };
                            if u[6] < (l.offer * d.tight * age_f).min(0.5)
                                && let Some(t) = pick_employer(u[7], &head, &tgt)
                                && t != e
                            {
                                let w = full.mul_f64((l.offer_uplift.0 + l.offer_uplift.1 * u_to_z(u[8])).exp());
                                self.offers.push(JobOffer {
                                    person: pid,
                                    employer: EmployerId(t as u32),
                                    wage_annual: w,
                                    hours_per_week: usual,
                                    month: now,
                                });
                                self.stats.offers += 1;
                            }
                        }
                        Some(kind) => {
                            head[e] -= 1;
                            let from = Some(employer);
                            self.full_wage[i] = full;
                            people.hours_per_week[i] = 0;
                            people.job_tenure_months[i] = 0;
                            people.union_member[i] = false;
                            new_wage = Money::ZERO;
                            let mut to = None;
                            match kind {
                                ChangeKind::JobToJob => {
                                    let t = j2j_to.unwrap();
                                    head[t] += 1;
                                    let nw = full.mul_f64((l.offer_uplift.0 + l.offer_uplift.1 * u_to_z(u[8])).exp());
                                    new_wage = nw.mul_f64(1.0);
                                    to = Some(EmployerId(t as u32));
                                    people.employment[i] = EmploymentStatus::Employed { employer: EmployerId(t as u32) };
                                    people.hours_per_week[i] = usual;
                                    people.union_member[i] = u[14] < employers[t].unionized_share as f64;
                                    people.job_lock_months[i] = 0;
                                    self.full_wage[i] = nw;
                                    self.stats.job_to_job += 1;
                                }
                                ChangeKind::Retire => {
                                    people.employment[i] = EmploymentStatus::Retired;
                                    self.stats.retirements += 1;
                                    other += self.retirement_income(age, self.education[i], [u[16], u[17], u[18], u[19]]);
                                }
                                ChangeKind::HealthExit => {
                                    people.employment[i] = EmploymentStatus::NotInLaborForce;
                                    self.health_exit[i] = now.0 + 1;
                                    self.stats.health_exits += 1;
                                    // Leaving work because of health puts the person in the disability state; it follows the
                                    // health crate's capacity unless an unmodelled limitation is already there.
                                    if (18..65).contains(&age) && !people.flags[i].contains(PersonFlags::WORK_LIMITED) {
                                        people.flags[i].insert(PersonFlags::WORK_LIMITED);
                                        self.dis_origin[i] = 2;
                                        self.stats.disability_onsets += 1;
                                    }
                                }
                                ChangeKind::LeftLaborForce => {
                                    people.employment[i] = EmploymentStatus::NotInLaborForce;
                                    self.stats.labor_exits += 1;
                                    lf_tally[lb][si][1] += 1;
                                }
                                ChangeKind::Layoff | ChangeKind::FirmClosed | ChangeKind::QuitToSearch => {
                                    people.employment[i] = EmploymentStatus::Unemployed;
                                    self.unemp_months[i] = 0;
                                    if u[10] < money.ui.0 && kind != ChangeKind::QuitToSearch {
                                        let ui = (full.dollars() * 0.45).min(money.ui.1 * 3.0);
                                        self.transient_income[i] = Money::from_dollars(ui);
                                        other += self.transient_income[i];
                                    }
                                    if kind != ChangeKind::QuitToSearch {
                                        self.stats.layoffs += 1;
                                    }
                                }
                                ChangeKind::Hire => {}
                            }
                            self.changes.push(EmploymentChange { person: pid, from, to, kind });
                            ctx.sink.life_event_with(pid, now, LifeEventKind::EmploymentChange, None, || format!("{kind:?}"));
                        }
                    }
                }
                EmploymentStatus::Unemployed => {
                    self.unemp_months[i] = self.unemp_months[i].saturating_add(1);
                    let months = self.unemp_months[i] as f64;
                    if months >= l.ui_months && self.transient_income[i] > Money::ZERO {
                        other = (other - self.transient_income[i]).non_negative();
                        self.transient_income[i] = Money::ZERO;
                    }
                    let p_find = (l.find * d.find_mult / d.corr / (1.0 + months / l.find_duration)).min(0.95);
                    if u[1] < p_find
                        && let Some(t) = pick_employer(u[3], &head, &tgt)
                    {
                        head[t] += 1;
                        let wage = self.full_wage[i].mul_f64((1.0 - l.displacement_loss) * (l.rehire_noise * u_to_z(u[8])).exp());
                        new_wage = wage;
                        let hours = self.usual_hours[i];
                        people.hours_per_week[i] = hours;
                        people.employment[i] = EmploymentStatus::Employed { employer: EmployerId(t as u32) };
                        people.job_tenure_months[i] = 0;
                        people.union_member[i] = u[14] < employers[t].unionized_share as f64;
                        people.job_lock_months[i] = 0;
                        if people.occupation_class[i] == 0 {
                            let prof = cfg.labor.industries[employers[t].industry.0 as usize].profile;
                            people.occupation_class[i] = occupation::code(weighted_u(u[13], &cfg.labor.occupation[prof]) as u8 + 1, false);
                        }
                        other = (other - self.transient_income[i]).non_negative();
                        self.transient_income[i] = Money::ZERO;
                        self.full_wage[i] = wage;
                        if people.marginal_tax_rate[i] < 0.05 {
                            let w = wage.dollars();
                            people.marginal_tax_rate[i] = cfg.tax.marginal_rate(Filing::Single, w, w, w, false, region_state) as f32;
                        }
                        self.stats.hires += 1;
                        self.changes.push(EmploymentChange { person: pid, from: None, to: Some(EmployerId(t as u32)), kind: ChangeKind::Hire });
                        ctx.sink.life_event(pid, now, LifeEventKind::EmploymentChange, "hired", None);
                    } else if u[2] < l.unemp_to_nilf {
                        self.stats.labor_exits += 1;
                        lf_tally[lb][si][1] += 1;
                        people.employment[i] = EmploymentStatus::NotInLaborForce;
                        other = (other - self.transient_income[i]).non_negative();
                        self.transient_income[i] = Money::ZERO;
                    }
                }
                EmploymentStatus::NotInLaborForce => {
                    let exited = self.health_exit[i];
                    if exited > 0 {
                        // Disability income after the waiting period; search again once capacity is restored.
                        let waited = now.0.saturating_sub(exited - 1) as f64;
                        if waited >= l.ssdi.0 && self.transient_income[i] == Money::ZERO && age < 66 {
                            let b = (self.full_wage[i].dollars() * l.ssdi.1).min(l.ssdi.2);
                            self.transient_income[i] = Money::from_dollars(b);
                            other += self.transient_income[i];
                        }
                        let cap = (work_capacity(pid) as f64).min(cap_limit);
                        if cap >= l.capacity.2 && u[1] < l.capacity_monthly.1 {
                            if self.dis_origin[i] == 2 {
                                people.flags[i].remove(PersonFlags::WORK_LIMITED);
                                self.dis_origin[i] = 0;
                                self.stats.disability_exits += 1;
                            }
                            self.health_exit[i] = 0;
                            self.unemp_months[i] = 0;
                            other = (other - self.transient_income[i]).non_negative();
                            self.transient_income[i] = Money::ZERO;
                            people.employment[i] = EmploymentStatus::Unemployed;
                            self.stats.health_returns += 1;
                        }
                    } else if age >= 62 && !people.flags[i].contains(PersonFlags::WORK_LIMITED) && u[9] < annual_hazard(l.retire_annual_for(age)) {
                        people.employment[i] = EmploymentStatus::Retired;
                        other += self.retirement_income(age, self.education[i], [u[16], u[17], u[18], u[19]]);
                    } else if (16..62).contains(&age) && !people.flags[i].contains(PersonFlags::WORK_LIMITED) {
                        let out = if age < 25 { l.emp_to_nilf[0] } else if age < 55 { l.emp_to_nilf[1] } else { l.emp_to_nilf[2] };
                        let out = out * if sex == Sex::Female { l.emp_to_nilf_female } else { 1.0 };
                        // Balance: inflow = outflow x lfpr / (1 - lfpr) keeps participation near the synthesised rates. The
                        // outflow is the rate at which this band's labour force actually leaves (from work and from
                        // unemployment; not for health or retirement, which stay emergent), as measured in the simulation
                        // and smoothed; before the first measurement, the structural rate at the band's reference
                        // unemployment. Balancing an assumed exit rate from work alone left a steady leak through
                        // unemployment that took prime-age participation from 89% to about 75% in a few years.
                        let ub = u_band[lb];
                        let measured = self.lf_out[lb][si];
                        let out_lf = if measured >= 0.0 { measured } else { (1.0 - ub) * out + ub * l.unemp_to_nilf };
                        // Entries must replace the exits of the whole labour force, but only part of those out of it may
                        // re-enter (students, the work-limited and people after a health exit are excluded), so the rate
                        // is scaled by the measured ratio of the labour force to that pool; before it is measured, by the
                        // synthesised lfpr / (1 - lfpr).
                        let ratio = if self.lf_ratio[lb][si] >= 0.0 { self.lf_ratio[lb][si] } else { lfpr / (1.0 - lfpr).max(0.05) };
                        let inflow = (out_lf * ratio).min(0.5);
                        if u[2] < inflow {
                            self.stats.labor_entries += 1;
                            people.employment[i] = EmploymentStatus::Unemployed;
                            self.unemp_months[i] = 0;
                        }
                    }
                }
                EmploymentStatus::Retired => {
                    if age_m == 62 * 12 {
                        other += self.retirement_income(age, self.education[i], [u[16], u[17], u[18], u[19]]);
                    }
                }
            }

            // ---- income bookkeeping
            if new_wage != old_wage {
                people.wage_annual[i] = new_wage;
            }
            people.income[i] = new_wage + other;

            // ---- money (adults)
            if age >= 18 {
                let status = people.employment[i];
                let income_y = people.income[i].dollars();
                let rel = (income_y.max(5_000.0)) / money.ref_income;
                let avg_tax = people.marginal_tax_rate[i] as f64 * money.avg_tax_ratio;
                // Take-home pay is net of the health tax the coverage crate levied last month (taxes above what the
                // reference system's general revenue already pays); the household saves its usual share of what is left.
                let net_m = (income_y * (1.0 - avg_tax)).max(income_y * money.net_floor) / 12.0 - people.health_tax[i].dollars();
                let rate = saving_rate(&money.save_rate, rel);
                let mut delta = if matches!(status, EmploymentStatus::Unemployed) {
                    let spend = money.unemployed_spend * self.full_wage[i].dollars() * (1.0 - avg_tax) / 12.0;
                    net_m - spend
                } else {
                    rate * net_m
                };
                // Saving rates are net of the average unexpected expense, so the shock is mean-preserving:
                // the expected cost is credited back and the realised cost deducted.
                let (p_shock, med_shock, sd_shock) = money.expense_shock;
                let k = rel.sqrt().clamp(0.3, 2.0);
                delta += k * p_shock * med_shock * (0.5 * sd_shock * sd_shock).exp();
                if u[10] < p_shock {
                    delta -= k * med_shock * (sd_shock * u_to_z(u[11])).exp();
                }
                let a = people.assets[i].dollars();
                if status == EmploymentStatus::Retired {
                    delta -= a.max(0.0) * money.retiree_drawdown / 12.0;
                }
                if a > 0.0 {
                    let cls = if a < money.class_threshold[0] { 0 } else if a < money.class_threshold[1] { 1 } else if a < money.class_threshold[2] { 2 } else { 3 };
                    let eq = money.equity_share[cls];
                    delta += a * ((1.0 - eq) * cash_rate + eq * mac.equity_return) / 12.0;
                }
                let mut assets = a + delta;
                let mut debt = people.debt_unsecured[i].dollars();
                if assets < 0.0 {
                    debt += -assets;
                    assets = 0.0;
                }
                if debt > 0.0 {
                    // Interest on revolving debt is paid out of current consumption of a worker with income (the
                    // saving rates are net of it); it capitalises only for people without work income.
                    if !people.employment[i].is_employed() || income_y <= 0.0 {
                        debt *= 1.0 + money.card_apr / 12.0;
                    }
                    let pay = (debt * money.min_payment).min(assets.max(0.0)).min(debt);
                    assets -= pay;
                    debt -= pay;
                }
                people.assets[i] = Money::from_dollars(assets);
                people.debt_unsecured[i] = Money::from_dollars(debt);
                let eq = self.home_equity[i];
                if eq > Money::ZERO {
                    self.home_equity[i] = eq.mul_f64(1.0 + house_m).non_negative();
                }
            }

            // ---- households
            if age >= 18 {
                let hh = people.household[i];
                let is_head = people.household_head(hh) == pid;
                let members = people.households.members[hh.idx()].len();
                // Leaving the parental home.
                if !is_head && members > 1 && self.partner[i] == NO_PARTNER && age < 35 {
                    let h = l.leave_home[if age < 22 { 0 } else if age < 26 { 1 } else { 2 }];
                    if u[12] < h {
                        people.split_into_new_household(pid);
                        self.stats.left_home += 1;
                        ctx.sink.life_event(pid, now, LifeEventKind::Household, "left the parental home", None);
                    }
                } else if self.partner[i] == NO_PARTNER && (18..65).contains(&age) {
                    let h = annual_hazard(l.marriage_for(age));
                    if u[12] < h {
                        seekers.push(i as u32);
                    }
                }
                // Divorce, decided once per couple by the lower id.
                let pt = self.partner[i];
                if pt != NO_PARTNER && (i as u32) < pt && people.household[pt as usize] == hh {
                    let h = annual_hazard(if age < 35 { l.divorce[0] } else if age < 55 { l.divorce[1] } else { l.divorce[2] });
                    if u[13] < h {
                        self.divorce(ctx, people, i, pt as usize, u[14]);
                    }
                }
            }
        }
        // Smoothed labour-force exit rates (a 12-month exponential average; cells with too few members keep the last value).
        for (b, cells) in lf_tally.iter().enumerate() {
            for (si, c) in cells.iter().enumerate() {
                if c[0] >= 20 {
                    let x = c[1] as f64 / c[0] as f64;
                    let o = &mut self.lf_out[b][si];
                    *o = if *o < 0.0 { x } else { *o + (x - *o) / 12.0 };
                    if c[2] >= 5 {
                        let r = c[0] as f64 / c[2] as f64;
                        let o = &mut self.lf_ratio[b][si];
                        *o = if *o < 0.0 { r } else { *o + (r - *o) / 12.0 };
                    }
                }
            }
        }
        // Firm quit-rate statistic.
        let m = self.cfg.life.quit_ema_months.max(1.0) as f32;
        for e in 0..ne {
            if !self.active[e] {
                continue;
            }
            let h = (head[e].max(1)) as f32;
            let x = quits_by_firm[e] as f32 / h * 12.0;
            self.quit_rate_ema[e] += (x - self.quit_rate_ema[e]) / m;
        }
        self.pending_seekers = seekers;
    }
}

struct Drivers {
    u_sim: f64,
    layoff_mult: f64,
    quit_mult: f64,
    find_mult: f64,
    tight: f64,
    corr: f64,
}

impl LifeCourse {
    /// Social Security and pension income of a new retiree (annual dollars as `Money`).
    /// `u` = uniforms for (SS receipt, SS amount, pension receipt, pension amount).
    fn retirement_income(&self, age: u32, edu: u8, u: [f64; 4]) -> Money {
        let m = &self.cfg.money;
        let mut total = 0.0;
        let ss_p = if age >= 67 { m.ss_prob.0 } else if age >= 62 { m.ss_prob.1 } else { 0.0 };
        if u[0] < ss_p {
            let e = if edu == NO_EDU { 1 } else { edu as usize };
            let ed = (m.median_ft[e] / m.median_ft[1]).powf(m.ss_edu_elasticity);
            total += m.ss_median * ed * (m.ss_sigma * u_to_z(u[1])).exp();
        }
        if age >= 55 && u[2] < m.pension.0 {
            total += m.pension.1 * (m.pension.2 * u_to_z(u[3])).exp();
        }
        Money::from_dollars(total)
    }

    /// End the partnership of `a` and `b` (same household): one leaves, children go to the mother with
    /// probability `children_with_mother`, assets and home equity are split evenly.
    fn divorce(&mut self, ctx: &mut Ctx, people: &mut People, a: usize, b: usize, u: f64) {
        let now = ctx.month;
        let hh = people.household[a];
        let head = people.household_head(hh).idx();
        let (stay, leave) = if head == b { (b, a) } else { (a, b) };
        let pooled = people.assets[a] + people.assets[b];
        let half = Money::from_cents(pooled.cents() / 2);
        people.assets[stay] = pooled - half;
        people.assets[leave] = half;
        let eq = self.home_equity[a] + self.home_equity[b];
        let eq_half = Money::from_cents(eq.cents() / 2);
        self.home_equity[stay] = eq - eq_half;
        self.home_equity[leave] = eq_half;
        people.end_marriage(PersonId(a as u32));
        self.partner[a] = NO_PARTNER;
        self.partner[b] = NO_PARTNER;
        let mother = if people.sex[stay] == Sex::Female { stay } else if people.sex[leave] == Sex::Female { leave } else { stay };
        let father = if mother == stay { leave } else { stay };
        let custodian = if u < self.cfg.life.children_with_mother { mother } else { father };
        let new_h = people.split_into_new_household(PersonId(leave as u32));
        if custodian == leave {
            let kids: Vec<PersonId> = people.households.members[hh.idx()]
                .iter()
                .copied()
                .filter(|p| people.alive[p.idx()] && people.age_years(*p, now) < 18
                    && (!people.has_family_roster() || people.children_of(PersonId(leave as u32)).contains(p)))
                .collect();
            for k in kids {
                people.move_to_household(k, new_h);
            }
        }
        self.stats.divorces += 1;
        ctx.sink.life_event(PersonId(a as u32), now, LifeEventKind::Household, "partnership ended", None);
        ctx.sink.life_event(PersonId(b as u32), now, LifeEventKind::Household, "partnership ended", None);
    }

    /// Match this month's partner seekers within regions by sex and age, and merge their households.
    fn step_pairs(&mut self, ctx: &mut Ctx, people: &mut People) {
        let seekers = std::mem::take(&mut self.pending_seekers);
        if seekers.len() < 2 {
            return;
        }
        let now = ctx.month;
        let max_gap = self.cfg.life.marriage_gap;
        let mut keyed: Vec<(u8, u8, u32, u32)> = seekers
            .iter()
            .map(|&p| {
                let i = p as usize;
                (people.region[i].0, (people.sex[i] == Sex::Female) as u8, people.age_months(PersonId(p), now).0, p)
            })
            .collect();
        keyed.sort_unstable();
        let mut rng = ctx.rng(StreamKind::Life, GLOBAL_ENTITY, SALT_PAIRING);
        let mut start = 0;
        while start < keyed.len() {
            let region = keyed[start].0;
            let end = start + keyed[start..].partition_point(|k| k.0 == region);
            let group = &keyed[start..end];
            let men: Vec<&(u8, u8, u32, u32)> = group.iter().filter(|k| k.1 == 0).collect();
            let women: Vec<&(u8, u8, u32, u32)> = group.iter().filter(|k| k.1 == 1).collect();
            let mut used = vec![false; women.len()];
            // Men in a rotated order so that nobody is systematically first.
            let off = if men.is_empty() { 0 } else { (sample::uniform(&mut rng) * men.len() as f64) as usize };
            for s in 0..men.len() {
                let m = men[(off + s) % men.len()];
                let mut best: Option<(u32, usize)> = None;
                for (wi, w) in women.iter().enumerate() {
                    if used[wi] {
                        continue;
                    }
                    let gap = m.2.abs_diff(w.2);
                    if gap as f64 <= max_gap * 12.0 && best.is_none_or(|b| gap < b.0) {
                        best = Some((gap, wi));
                    }
                }
                if let Some((_, wi)) = best {
                    used[wi] = true;
                    self.partner_up(ctx, people, m.3 as usize, women[wi].3 as usize);
                }
            }
            start = end;
        }
    }

    fn partner_up(&mut self, ctx: &mut Ctx, people: &mut People, a: usize, b: usize) {
        if self.partner[a] != NO_PARTNER || self.partner[b] != NO_PARTNER || !people.alive[a] || !people.alive[b] {
            return;
        }
        let (ha, hb) = (people.household[a], people.household[b]);
        if ha != hb {
            // The household of the higher earner hosts; the other household joins it if its member is the head.
            let inc = |p: usize| people.income[p];
            let (host, mover) = if inc(a) >= inc(b) { (a, b) } else { (b, a) };
            let host_h = people.household[host];
            let mover_h = people.household[mover];
            if people.household_head(mover_h).idx() == mover {
                let members: Vec<PersonId> = people.living_members(mover_h).collect();
                for m in members {
                    people.move_to_household(m, host_h);
                }
            } else {
                people.move_to_household(PersonId(mover as u32), host_h);
            }
        }
        people.marry(PersonId(a as u32), PersonId(b as u32));
        self.partner[a] = b as u32;
        self.partner[b] = a as u32;
        self.stats.partnerships += 1;
        let now = ctx.month;
        ctx.sink.life_event(PersonId(a as u32), now, LifeEventKind::Household, "formed a partnership", None);
        ctx.sink.life_event(PersonId(b as u32), now, LifeEventKind::Household, "formed a partnership", None);
    }
}

/// Monthly probability equivalent to an annual one.
#[inline]
fn annual_hazard(p_annual: f64) -> f64 {
    sample::annual_to_monthly_prob(p_annual)
}

/// Index drawn from `weights` using a given uniform.
fn weighted_u(u: f64, weights: &[f64]) -> usize {
    let total: f64 = weights.iter().sum();
    let mut x = u * total;
    for (i, w) in weights.iter().enumerate() {
        if x < *w {
            return i;
        }
        x -= *w;
    }
    weights.len().saturating_sub(1)
}

/// Saving rate at relative income `rel`, interpolated in `ln rel` through the rates at 0.3x, 1x and 3x.
fn saving_rate(rates: &[f64; 3], rel: f64) -> f64 {
    let x = rel.max(1e-3).ln();
    let (x0, x1, x2) = (0.3f64.ln(), 0.0, 3.0f64.ln());
    if x <= x0 {
        rates[0]
    } else if x <= x1 {
        rates[0] + (rates[1] - rates[0]) * (x - x0) / (x1 - x0)
    } else if x <= x2 {
        rates[1] + (rates[2] - rates[1]) * (x - x1) / (x2 - x1)
    } else {
        rates[2]
    }
}

/// Move a worker to the offer's employer: new wage and hours, tenure restarts, job-lock counter reset,
/// union membership redrawn from the new employer's share. Leaves firm headcounts alone (they are
/// true firm sizes, see the `employers` module docs) and ESI fields for the coverage crate. Prefer [`LifeCourse::apply_job_change`], which also
/// keeps the life course's own bookkeeping in step.
pub fn apply_job_change(people: &mut People, employers: &mut [Employer], offer: &JobOffer, now: Month) {
    let i = offer.person.idx();
    let to = offer.employer.idx();
    let old_wage = people.wage_annual[i];
    let other = people.income[i] - old_wage;
    let t = &employers[to];
    let u = hs_core::rng::hash_combine(offer.person.raw() ^ 0x6a6f_6263_6867, now.0 as u64) as f64 / u64::MAX as f64;
    people.union_member[i] = u < t.unionized_share as f64;
    people.employment[i] = EmploymentStatus::Employed { employer: offer.employer };
    people.wage_annual[i] = offer.wage_annual;
    people.hours_per_week[i] = offer.hours_per_week;
    people.job_tenure_months[i] = 0;
    people.job_lock_months[i] = 0;
    people.income[i] = offer.wage_annual + other;
}

impl crate::config::LifeParams {
    /// Annual retirement probability of a worker of `age` (55 and over).
    pub fn retire_annual_for(&self, age: u32) -> f64 {
        let i = band(age as f64, &[55.0, 58.0, 62.0, 65.0, 66.0, 70.0]);
        if age < 55 { 0.0 } else { self.retire[i] }
    }
    /// Annual partnership probability of an unpartnered adult of `age`.
    pub fn marriage_for(&self, age: u32) -> f64 {
        self.marriage[band(age as f64, &[18.0, 25.0, 35.0, 45.0, 55.0, 65.0])]
    }
}
