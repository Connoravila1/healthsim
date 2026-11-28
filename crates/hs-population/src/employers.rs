//! Employer population: firms by size band and industry, workers assigned to them.
//!
//! # Method
//!
//! Each [`Employer`] is an *agent* standing for one real firm, or for a group of real firms of the
//! same industry, sector and size band (see "Sampled workers and true size" below). Employed
//! workers (not self-employed) are grouped by industry and ownership sector (private, public,
//! nonprofit). Each worker draws a firm-size band with probability proportional to the SUSB
//! employment share of that band, tilted by the industry's large-firm tilt (private and nonprofit)
//! or by the government size mix, so the size distribution of **employment** matches SUSB at any
//! sample size. The size of the worker's real firm is then drawn from the size-biased version of
//! the band's bounded power law (the exponent is fitted to the mean firm size of the band, so the
//! firm-count distribution is right too).
//!
//! # Sampled workers and true size
//!
//! A sample of 20,000 people holds a handful of the workers of any large real firm. So:
//!
//! * `Employer::workforce.headcount` and `Employer::size_band` hold the **true size** of the real
//!   firm the agent represents. Firm decisions (offer, self-funding, ERISA, COBRA, rating) must use
//!   these two fields. Revenue, payroll and the full/part-time split are scaled to the true size.
//! * The number of sampled workers attached to the agent is the count of people whose
//!   `EmploymentStatus::Employed { employer }` points at it; [`Synthesized::sampled`](crate::Synthesized::sampled)
//!   and [`LifeCourse::sampled_headcount`](crate::LifeCourse::sampled_headcount) report it. Age mix, risk and
//!   median wage describe the sampled workers (shares and medians do not need scaling).
//! * Micro, small and mid firms (under 200 workers) are one agent per sampled worker (a sampled
//!   worker's coworkers are almost never also sampled). Large and jumbo firms are grouped: the
//!   sampled workers of one industry, sector and band share agents of up to
//!   `population.firm.max_sampled_per_agent` workers, and the agent's true size is drawn by a
//!   low-discrepancy sequence from the size-biased distribution, so the mean true size of a worker's
//!   employer is stable across sample sizes. Each self-employed worker forms a one-person firm (see
//!   [`crate::synth::Synthesized::sole_proprietor`]).
//!
//! Employers are returned with `Funding::None` and an empty plan menu; benefits are the
//! coverage crate's decision. A few dormant slots (headcount 0) are appended for firm births.

use crate::config::PopParams;
use crate::regions::RegionProfile;
use crate::synth::{Builder, NO_IND, PERIOD_EMP};
use crate::util::{bounded_power_law_at, pick};
use hs_core::employer::{Employer, EmployerObjectives, Industry, Sector, SizeBand, WorkforceStats};
use hs_core::ids::{EmployerId, RegionId};
use hs_core::metrics::AgeBand;
use hs_core::people::{EmploymentStatus, People};
use hs_core::rng::{RunSeeds, StreamKind, StreamRng, hash_combine, sample};
use hs_core::units::{Money, Month};

/// Index of a sector in per-sector arrays (private, public, nonprofit).
pub(crate) fn sector_index(s: Sector) -> usize {
    match s {
        Sector::Private => 0,
        Sector::Public => 1,
        Sector::Nonprofit => 2,
    }
}

fn sector_of(i: u8) -> Sector {
    match i {
        1 => Sector::Public,
        2 => Sector::Nonprofit,
        _ => Sector::Private,
    }
}

pub(crate) const BAND_MIN: [usize; 5] = [1, 10, 50, 200, 1000];
/// Golden-ratio conjugate: step of the Kronecker sequence that stratifies true sizes of grouped agents.
const PHI: f64 = 0.618_033_988_749_894_9;

/// Fill an employer's union share, finances, labour-market position and objectives from the
/// industry, sector and size. `premium` is the firm's log wage premium over the market; `payroll`
/// its annual wage bill. Returns nothing; consumes a fixed number of draws.
pub(crate) fn fill_employer(rng: &mut StreamRng, cfg: &PopParams, e: &mut Employer, premium: f64, payroll: Money) {
    let ind = &cfg.labor.industries[e.industry.0 as usize];
    let band = SizeBand::of(e.workforce.headcount).index();
    let f = &cfg.firm;
    let z = |r: &mut StreamRng| sample::standard_normal(r);
    // Union coverage: a firm is unionised with probability scaled by industry and size.
    let rate = if e.sector == Sector::Public { cfg.labor.public_union_rate } else { ind.union_rate_private };
    let q = (rate * f.union_size_mult[band] / f.union_coverage).clamp(0.0, 0.95);
    let (u_union, u_cov) = (sample::uniform(rng), sample::uniform(rng));
    e.unionized_share = if u_union < q { (f.union_coverage * (0.7 + 0.6 * u_cov)).min(1.0) as f32 } else { 0.0 };
    // Finances.
    let hc = e.workforce.headcount.max(1) as f64;
    let revenue = hc * ind.revenue_per_worker * (f.revenue_sigma * z(rng)).exp();
    let margin = match e.sector {
        Sector::Public => 0.0,
        Sector::Private => ind.margin_mean + f.margin_sd * z(rng),
        Sector::Nonprofit => 0.3 * ind.margin_mean + f.margin_sd * z(rng),
    }
    .clamp(-0.5, 0.4);
    let cash = revenue / 12.0 * f.cash_months * (0.5 * z(rng)).exp();
    e.finances.revenue = Money::from_dollars(revenue);
    e.finances.payroll = payroll;
    e.finances.profit_margin = margin as f32;
    e.finances.cash = Money::from_dollars(cash);
    // Labour market position.
    e.labor_market.vacancy_rate = (ind.vacancy_rate * (f.quit_noise * z(rng)).exp()) as f32;
    e.labor_market.quit_rate = (ind.quit_rate * (f.quit_noise * z(rng)).exp()) as f32;
    e.labor_market.wage_premium_vs_market = premium as f32;
    e.labor_market.benefits_as_recruiting_weight = (f.benefits_weight.0 + f.benefits_weight.1 * z(rng)).clamp(0.0, 1.0) as f32;
    // Objectives: sector means with firm-level log-normal noise, normalised.
    let base = &f.objectives[sector_index(e.sector)];
    let mut w = [0.0f64; 5];
    for i in 0..5 {
        w[i] = base[i] * (f.objectives_noise * z(rng)).exp();
    }
    let s: f64 = w.iter().sum();
    e.objectives = EmployerObjectives {
        cost_weight: (w[0] / s) as f32,
        retention_weight: (w[1] / s) as f32,
        productivity_weight: (w[2] / s) as f32,
        worker_welfare_weight: (w[3] / s) as f32,
        compliance_risk_aversion: (w[4] / s) as f32,
    };
}

struct Ctx<'a> {
    cfg: &'a PopParams,
    seeds: &'a RunSeeds,
    nreg: usize,
}

/// Create one employer agent from its sampled workers: applies the firm wage premium, sets
/// employment and union membership of the workers, and fills the employer's attributes.
/// `true_size` is the size of the real firm the agent stands for (at least the sample).
#[allow(clippy::too_many_arguments)]
fn make_firm(b: &mut Builder, cx: &Ctx, employers: &mut Vec<Employer>, ind: usize, sec: u8, pids: &[u32], true_size: u32, sole: bool) {
    let id = EmployerId::from_idx(employers.len());
    let mut rng = cx.seeds.stream(StreamKind::Population, id.raw(), PERIOD_EMP, 3);
    let true_size = true_size.max(pids.len() as u32);
    let band = SizeBand::of(true_size).index();
    let premium = if sole { 0.0 } else { cx.cfg.firm.wage_premium_size[band] + cx.cfg.firm.wage_premium_sd * sample::standard_normal(&mut rng) };
    let factor = premium.exp();
    let mut seen = vec![false; cx.nreg];
    let mut payroll = Money::ZERO;
    for &p in pids {
        let i = p as usize;
        let old = b.people.wage_annual[i];
        let new = old.mul_f64(factor);
        b.people.wage_annual[i] = new;
        b.people.income[i] = b.people.income[i] - old + new;
        b.people.employment[i] = EmploymentStatus::Employed { employer: id };
        payroll += new;
        seen[b.people.region[i].idx()] = true;
    }
    // The real firm's wage bill: the sampled wages scaled up to its true size.
    let payroll = payroll.mul_f64(true_size as f64 / pids.len().max(1) as f64);
    let first = seen.iter().position(|s| *s).unwrap_or(0);
    let stats = WorkforceStats { headcount: true_size, ..WorkforceStats::default() };
    let mut e = Employer::new(id, Industry(ind as u8), sector_of(sec), RegionId(first as u8), stats);
    e.regions = seen.iter().enumerate().filter(|(_, s)| **s).map(|(r, _)| RegionId(r as u8)).take(20).collect();
    fill_employer(&mut rng, cx.cfg, &mut e, premium, payroll);
    if sole {
        e.unionized_share = 0.0;
    }
    for &p in pids {
        let mut r = cx.seeds.stream(StreamKind::Population, p as u64, PERIOD_EMP, 4);
        b.people.union_member[p as usize] = sample::bernoulli(&mut r, e.unionized_share as f64);
    }
    employers.push(e);
}

/// Upper end (exclusive) of a size band, in workers.
fn band_hi(band: usize, cfg: &PopParams) -> f64 {
    if band == 4 { cfg.firm.jumbo_max } else { BAND_MIN[band + 1] as f64 }
}

/// Pass 2: assign every worker to an employer agent. Returns the employers (including dormant
/// slots) and the sole-proprietor flags. Headcounts and size bands hold true firm sizes; the sampled
/// counts are recovered by [`refresh_scaled`] in the caller.
pub(crate) fn assign_employers(b: &mut Builder, cfg: &PopParams, regions: &[RegionProfile], seeds: &RunSeeds) -> (Vec<Employer>, Vec<bool>) {
    let cx = Ctx { cfg, seeds, nreg: regions.len() };
    let n = b.people.len();
    let mut employers: Vec<Employer> = Vec::new();
    let mut sole: Vec<bool> = Vec::new();
    let mut groups: Vec<Vec<u32>> = vec![Vec::new(); Industry::COUNT as usize * 3];
    let mut owners: Vec<u32> = Vec::new();
    for i in 0..n {
        let ind = b.industry[i];
        if ind == NO_IND {
            continue;
        }
        if b.selfemp[i] {
            owners.push(i as u32);
        } else {
            groups[ind as usize * 3 + b.sector[i] as usize].push(i as u32);
        }
    }
    for &p in &owners {
        let ind = b.industry[p as usize] as usize;
        make_firm(b, &cx, &mut employers, ind, 0, &[p], 1, true);
        sole.push(true);
    }
    let hash = |pid: u32| hash_combine(seeds.world, pid as u64 | 0x6a6f_6200_0000_0000);
    let max_agent = cfg.firm.max_sampled_per_agent.max(1.0) as usize;
    // Running index of grouped agents per band: the Kronecker sequence is indexed by it.
    let mut counter = [0u64; 5];
    let phase = sample::uniform(&mut seeds.stream(StreamKind::Population, 0, PERIOD_EMP, 7));
    for ind in 0..Industry::COUNT as usize {
        for sec in 0..3u8 {
            let g = &groups[ind * 3 + sec as usize];
            if g.is_empty() {
                continue;
            }
            let weights: [f64; 5] = if sec == 1 {
                cfg.firm.emp_share_public
            } else {
                let tilt = cfg.labor.industries[ind].large_firm_tilt;
                std::array::from_fn(|k| cfg.firm.emp_share_private[k] * cfg.firm.band_correction[k] * tilt.powf(k as f64 - 2.0))
            };
            let mut pools: [Vec<u32>; 5] = Default::default();
            for &p in g {
                let mut r = seeds.stream(StreamKind::Population, p as u64, PERIOD_EMP, 1);
                let band = pick(&mut r, &weights);
                if band <= 2 {
                    // One agent per sampled worker, at the size of the worker's real firm: a draw
                    // from the size-biased density (exponent a - 1).
                    let mut rs = seeds.stream(StreamKind::Population, p as u64, PERIOD_EMP, 5);
                    let u = sample::uniform(&mut rs);
                    let hi = band_hi(band, cfg);
                    let s = bounded_power_law_at(u, cfg.firm.size_exponent[band] - 1.0, BAND_MIN[band] as f64, hi).floor();
                    let s = (s as u32).clamp(BAND_MIN[band] as u32, hi as u32 - 1);
                    make_firm(b, &cx, &mut employers, ind, sec, &[p], s, false);
                    sole.push(false);
                } else {
                    pools[band].push(p);
                }
            }
            for band in 3..5 {
                let pool = &mut pools[band];
                if pool.is_empty() {
                    continue;
                }
                pool.sort_by_key(|&p| hash(p));
                let k = pool.len().div_ceil(max_agent);
                let hi = band_hi(band, cfg);
                for j in 0..k {
                    let (s0, e0) = (pool.len() * j / k, pool.len() * (j + 1) / k);
                    let u = (phase + counter[band] as f64 * PHI).fract();
                    counter[band] += 1;
                    let size = bounded_power_law_at(u, cfg.firm.size_exponent[band] - 1.0, BAND_MIN[band] as f64, hi).round() as u32;
                    let size = size.clamp(BAND_MIN[band] as u32, hi as u32 - 1);
                    make_firm(b, &cx, &mut employers, ind, sec, &pool[s0..e0], size, false);
                    sole.push(false);
                }
            }
        }
    }
    // Dormant slots for firm births.
    let live = employers.len();
    let dormant = (live as f64 * cfg.firm.dormant_share).ceil() as usize;
    for k in 0..dormant {
        let id = EmployerId::from_idx(employers.len());
        let ind = k % Industry::COUNT as usize;
        let reg = RegionId((k % regions.len()) as u8);
        employers.push(Employer::new(id, Industry(ind as u8), Sector::Private, reg, WorkforceStats::default()));
        sole.push(false);
    }
    (employers, sole)
}

/// Recompute every employer's [`WorkforceStats`] (headcount, full/part-time split, median wage,
/// wage dispersion, age mix, mean risk score) and size band from the people store, treating the
/// sampled workers as the whole firm (headcount = number of people attached). O(people) plus a
/// partial sort of each employer's wages. `ft_threshold` is the weekly hours at or above which a
/// worker counts as full-time. A synthesized world represents real firms at their true size; use
/// [`refresh_scaled`] (or [`crate::LifeCourse`], which does) to keep that.
pub fn refresh_workforce_stats(people: &People, employers: &mut [Employer], now: Month, ft_threshold: u8) {
    refresh(people, employers, now, ft_threshold, true, None);
}

/// As [`refresh_workforce_stats`] but only the cheap counts (headcount, full/part-time, age mix,
/// risk score); median wage and dispersion are left as they were.
pub fn refresh_workforce_counts(people: &People, employers: &mut [Employer], now: Month, ft_threshold: u8) {
    refresh(people, employers, now, ft_threshold, false, None);
}

/// As [`refresh_workforce_stats`] (with `wages`) or [`refresh_workforce_counts`], but every
/// employer's `headcount` is set to `true_size(index, sampled_count)`, the size of the real firm it
/// stands for, and the full/part-time split is scaled to it. Returns the sampled counts.
pub fn refresh_scaled(people: &People, employers: &mut [Employer], now: Month, ft_threshold: u8, wages: bool, true_size: &dyn Fn(usize, u32) -> u32) -> Vec<u32> {
    refresh(people, employers, now, ft_threshold, wages, Some(true_size))
}

fn refresh(people: &People, employers: &mut [Employer], now: Month, ft_threshold: u8, wages: bool, rep: Option<&dyn Fn(usize, u32) -> u32>) -> Vec<u32> {
    let ne = employers.len();
    let mut head = vec![0u32; ne];
    let mut ft = vec![0u32; ne];
    let mut age_mix = vec![[0u32; 6]; ne];
    let mut risk = vec![0f64; ne];
    for i in 0..people.len() {
        if !people.alive[i] {
            continue;
        }
        if let EmploymentStatus::Employed { employer } = people.employment[i] {
            let e = employer.idx();
            if e >= ne {
                continue;
            }
            head[e] += 1;
            if people.hours_per_week[i] >= ft_threshold {
                ft[e] += 1;
            }
            let age = people.age_years(hs_core::ids::PersonId(i as u32), now);
            let band = AgeBand::ALL.iter().position(|b| *b == AgeBand::of(age)).unwrap_or(0);
            age_mix[e][band] += 1;
            risk[e] += people.risk_score[i] as f64;
        }
    }
    let mut wage_buf: Vec<f32> = Vec::new();
    let mut offsets: Vec<usize> = Vec::new();
    if wages {
        offsets = Vec::with_capacity(ne + 1);
        let mut acc = 0usize;
        for h in &head {
            offsets.push(acc);
            acc += *h as usize;
        }
        offsets.push(acc);
        wage_buf = vec![0.0; acc];
        let mut fill = offsets.clone();
        for i in 0..people.len() {
            if !people.alive[i] {
                continue;
            }
            if let EmploymentStatus::Employed { employer } = people.employment[i]
                && employer.idx() < ne
            {
                let e = employer.idx();
                wage_buf[fill[e]] = people.wage_annual[i].dollars() as f32;
                fill[e] += 1;
            }
        }
    }
    for (e, emp) in employers.iter_mut().enumerate() {
        let h = head[e];
        let w = &mut emp.workforce;
        match rep {
            Some(f) => {
                let t = f(e, h).max(h);
                let share = if h > 0 { ft[e] as f64 / h as f64 } else { 0.0 };
                w.headcount = t;
                w.full_time = ((t as f64 * share).round() as u32).min(t);
                w.part_time = t - w.full_time;
            }
            None => {
                w.headcount = h;
                w.full_time = ft[e];
                w.part_time = h - ft[e];
            }
        }
        if h > 0 {
            for (k, m) in w.age_mix.iter_mut().enumerate() {
                *m = age_mix[e][k] as f32 / h as f32;
            }
            w.mean_risk_score = (risk[e] / h as f64) as f32;
        } else {
            w.age_mix = [0.0; 6];
            w.mean_risk_score = 1.0;
        }
        if wages {
            let s = &mut wage_buf[offsets[e]..offsets[e + 1]];
            if s.is_empty() {
                w.median_wage = Money::ZERO;
                w.wage_dispersion = 0.0;
            } else {
                let mid = s.len() / 2;
                s.select_nth_unstable_by(mid, |a, b| a.total_cmp(b));
                w.median_wage = Money::from_dollars(s[mid] as f64);
                let ln: Vec<f64> = s.iter().map(|x| (*x as f64).max(1.0).ln()).collect();
                let mean = ln.iter().sum::<f64>() / ln.len() as f64;
                let var = ln.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / ln.len() as f64;
                w.wage_dispersion = var.sqrt() as f32;
            }
        }
        emp.refresh_size_band();
    }
    head
}
