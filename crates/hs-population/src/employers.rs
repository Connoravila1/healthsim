//! Employer population: firms by size band and industry, workers assigned to them.
//!
//! # Method
//!
//! Employed workers (not self-employed) are grouped by industry and ownership sector (private,
//! public, nonprofit). Each worker draws a firm-size band with probability proportional to the
//! SUSB employment share of that band, tilted by the industry's large-firm tilt (private and
//! nonprofit) or by the government size mix. Within a group and band, firms are carved off one
//! at a time with sizes from a bounded power law whose exponent is fitted to the mean firm size of
//! the band, so that the firm-size distribution of **employment** (most workers at large firms)
//! and of **firms** (most firms small) both come out right. Micro, small and mid firms are local
//! (workers from one region); large and jumbo firms draw workers from every region. Each
//! self-employed worker forms a one-person firm (see [`crate::synth::Synthesized::sole_proprietor`]).
//!
//! Leftover workers that cannot fill a firm of the band's minimum size join the last firm carved,
//! so every worker has an employer; at small population sizes this can shift a few firms into a
//! lower band (bands are always recomputed from the actual headcount).
//!
//! Employers are returned with `Funding::None` and an empty plan menu; benefits are the
//! coverage crate's decision. A few dormant slots (headcount 0) are appended for firm births.

use crate::config::PopParams;
use crate::regions::RegionProfile;
use crate::synth::{Builder, NO_IND, PERIOD_EMP};
use crate::util::{bounded_power_law, pick};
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

const BAND_MIN: [usize; 5] = [1, 10, 50, 200, 1000];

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

fn carve(len: usize, band: usize, cfg: &PopParams, rng: &mut StreamRng) -> Vec<(usize, usize)> {
    let lo = BAND_MIN[band];
    let hi = if band == 4 { cfg.firm.jumbo_max } else { BAND_MIN[band + 1] as f64 };
    let mut out = Vec::new();
    let mut i = 0;
    while i < len {
        let rem = len - i;
        let size = (bounded_power_law(rng, cfg.firm.size_exponent[band], lo as f64, hi).floor() as usize).max(lo);
        let mut take = size.min(rem);
        if rem - take > 0 && rem - take < lo {
            take = rem;
        }
        out.push((i, i + take));
        i += take;
    }
    out
}

struct Ctx<'a> {
    cfg: &'a PopParams,
    seeds: &'a RunSeeds,
    nreg: usize,
}

/// Create one employer from its workers: applies the firm wage premium, sets employment and union
/// membership of the workers, and fills the employer's attributes.
fn make_firm(b: &mut Builder, cx: &Ctx, employers: &mut Vec<Employer>, ind: usize, sec: u8, pids: &[u32], sole: bool) {
    let id = EmployerId::from_idx(employers.len());
    let mut rng = cx.seeds.stream(StreamKind::Population, id.raw(), PERIOD_EMP, 3);
    let band = SizeBand::of(pids.len() as u32).index();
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
    let first = seen.iter().position(|s| *s).unwrap_or(0);
    let stats = WorkforceStats { headcount: pids.len() as u32, ..WorkforceStats::default() };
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

/// Pass 2: assign every worker to an employer. Returns the employers (including dormant slots) and
/// the sole-proprietor flags.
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
        make_firm(b, &cx, &mut employers, ind, 0, &[p], true);
        sole.push(true);
    }
    let hash = |pid: u32| hash_combine(seeds.world, pid as u64 | 0x6a6f_6200_0000_0000);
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
                pools[pick(&mut r, &weights)].push(p);
            }
            for (band, pool) in pools.iter_mut().enumerate() {
                if pool.is_empty() {
                    continue;
                }
                let local = band <= 2;
                let people: &People = &b.people;
                if local {
                    pool.sort_by_key(|&p| (people.region[p as usize], hash(p)));
                } else {
                    pool.sort_by_key(|&p| hash(p));
                }
                let key = ((ind * 3 + sec as usize) * 8 + band) as u64 | (1 << 40);
                let mut rng = seeds.stream(StreamKind::Population, key, PERIOD_EMP, 2);
                // Runs: one per region for local bands, one in total otherwise. A regional run too
                // small to hold one firm of the band spills into a pooled run (a multi-region firm).
                let mut spill: Vec<u32> = Vec::new();
                let mut start = 0;
                while start < pool.len() {
                    let mut end = pool.len();
                    if local {
                        let r0 = b.people.region[pool[start] as usize];
                        end = start + pool[start..].partition_point(|&p| b.people.region[p as usize] == r0);
                    }
                    let run: Vec<u32> = pool[start..end].to_vec();
                    start = end;
                    if local && run.len() < BAND_MIN[band] {
                        spill.extend(run);
                        continue;
                    }
                    for (s, e) in carve(run.len(), band, cfg, &mut rng) {
                        make_firm(b, &cx, &mut employers, ind, sec, &run[s..e], false);
                        sole.push(false);
                    }
                }
                spill.sort_by_key(|&p| hash(p));
                for (s, e) in carve(spill.len(), band, cfg, &mut rng) {
                    make_firm(b, &cx, &mut employers, ind, sec, &spill[s..e], false);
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
    refresh_workforce_stats(&b.people, &mut employers, Month::ZERO, cfg.firm.ft_threshold);
    (employers, sole)
}

/// Recompute every employer's [`WorkforceStats`] (headcount, full/part-time split, median wage,
/// wage dispersion, age mix, mean risk score) and size band from the people store. O(people) plus a
/// partial sort of each employer's wages. `ft_threshold` is the weekly hours at or above which a
/// worker counts as full-time.
pub fn refresh_workforce_stats(people: &People, employers: &mut [Employer], now: Month, ft_threshold: u8) {
    refresh(people, employers, now, ft_threshold, true);
}

/// As [`refresh_workforce_stats`] but only the cheap counts (headcount, full/part-time, age mix,
/// risk score); median wage and dispersion are left as they were.
pub fn refresh_workforce_counts(people: &People, employers: &mut [Employer], now: Month, ft_threshold: u8) {
    refresh(people, employers, now, ft_threshold, false);
}

fn refresh(people: &People, employers: &mut [Employer], now: Month, ft_threshold: u8, wages: bool) {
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
        w.headcount = h;
        w.full_time = ft[e];
        w.part_time = h - ft[e];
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
}
