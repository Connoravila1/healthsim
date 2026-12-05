//! Synthesis of the initial population (households, people, employers).
//!
//! # Method
//!
//! The synthesizer is *aggregate-based*: it draws households from published marginal and
//! conditional distributions (Census age and sex, household types and sizes, BLS labour force
//! participation, SCF-shaped wealth) rather than from microdata. A future `from_microdata`
//! path can replace [`synthesize`] as long as it returns the same [`Synthesized`]; callers only
//! see that struct.
//!
//! Three passes, each keyed per entity so that the result depends only on the run seed:
//!
//! 1. **Households and people** (stream `Population`, entity = household index, period 0):
//!    region, type, head, partner, children, adult children and grandparents with consistent ages;
//!    education, labour status, industry, occupation, hours, wage, tenure and non-wage income.
//! 2. **Employers** ([`crate::employers`]): firms by size band and industry, workers assigned so
//!    that both the firm-size distribution of *firms* and of *employment* follow SUSB.
//! 3. **Finances and traits** (period 3): tax units, marginal tax rates, transfers, liquid
//!    assets, home equity, debts and behavioural traits, which need final incomes.
//!
//! Only `StreamKind::Population` is used and the scenario enters only through the numbers of
//! people and regions and the macro starting unemployment, never through policy: identical seeds
//! give identical people in every scenario.
//!
//! Coverage is **not** set here (the coverage crate's `on_start` does it), and
//! `People::snapshot_baseline` is **not** called: the simulation calls it after the health crate has
//! seeded conditions, so that baseline risk classes exist.
//!
//! # Simplifications
//!
//! * Labour force participation depends on age and sex only (no effect of young children, marital
//!   status or education); students do not hold jobs; 16-17 year-olds who work have status
//!   `Employed` and occupation of a below-high-school worker.
//! * People aged 85 and over are spread uniformly over 85 to 94.
//! * Same-age spouses, partner education and employment are drawn independently (no assortative mating).
//! * Self-employed workers each form a one-person firm (a nonemployer firm); the SUSB comparison
//!   applies to the firms with payroll (see [`Synthesized::sole_proprietor`]).
//! * Household wealth and taxes are computed per tax unit (a couple, or one adult); children
//!   belong to the head's unit.
//! * Wages ignore a union premium; the firm wage premium is applied when workers are assigned to firms.

use crate::config::{AGE_BANDS, HeadAge, HouseholdType, LABOR_BANDS, PopParams, WEALTH_BANDS};
use crate::occupation;
use crate::regions::{RegionProfile, build_regions};
use crate::util::{band, below, dollars, pick, tailed_lognormal, trunc_normal};
use hs_core::employer::Employer;
use hs_core::ids::{HouseholdId, RegionId};
use hs_core::macroecon::{MacroMode, MacroState, PathMacro, Regime};
use hs_core::params::ParamSet;
use hs_core::household_inventory::OpeningHouseholds;
use hs_core::people::{EmploymentStatus, JobInfo, NewPerson, People, PersonFlags, Sex, Traits};
use hs_core::rng::{RunSeeds, StreamRng, sample};
use hs_core::scenario::Scenario;
use hs_core::units::{Money, Month};

/// Marker in [`Synthesized::partner`] for "no partner".
pub const NO_PARTNER: u32 = u32::MAX;
/// Marker in builder arrays for "no industry" (not a worker).
pub(crate) const NO_IND: u8 = u8::MAX;
/// Stream period of household structure and person attributes.
pub(crate) const PERIOD_HH: u32 = 0;
/// Stream period of employers and employer-side draws.
pub(crate) const PERIOD_EMP: u32 = 2;
/// Stream period of finances and traits.
pub(crate) const PERIOD_FIN: u32 = 3;

/// Everything the synthesizer produces.
#[derive(Clone, Debug)]
pub struct Synthesized {
    pub(crate) state_economies: Option<std::sync::Arc<crate::state_profile::StateEconomies>>,
    pub(crate) starting_profile: Option<(&'static crate::state_profile::StateProfile, i32)>,
    /// The people, in the columnar store, with no coverage.
    pub people: People,
    /// Employers with workforce, finances, labour-market position and objectives, but
    /// `Funding::None` and an empty plan menu. The last slots are dormant (headcount 0): they are
    /// reused by firm births in the life course.
    pub employers: Vec<Employer>,
    /// Number of sampled people employed by each employer (aligned with `employers`). Each employer
    /// stands for a real firm of `workforce.headcount` workers (and `size_band`), the true size;
    /// only these few of its workers are in the sample. See the `employers` module docs.
    pub sampled: Vec<u32>,
    /// The synthetic regions.
    pub regions: Vec<RegionProfile>,
    /// Education level of each person (0 below high school .. 4 graduate), used by the life course.
    /// For children it is the level they will reach.
    pub education: Vec<u8>,
    /// Raw `PersonId` of each person's partner, or [`NO_PARTNER`].
    pub partner: Vec<u32>,
    /// Home equity of each person (cents; owners' equity is split within the tax unit). The
    /// life course revalues it with house prices.
    pub home_equity: Vec<Money>,
    /// `true` for each employer that is a one-person (self-employed) firm, aligned with `employers`.
    pub sole_proprietor: Vec<bool>,
}

/// Working state shared by the passes.
pub(crate) struct Builder {
    pub people: People,
    pub education: Vec<u8>,
    pub partner: Vec<u32>,
    pub industry: Vec<u8>,
    pub sector: Vec<u8>,
    pub selfemp: Vec<bool>,
    pub home_equity: Vec<Money>,
    /// Persons kept so far, in total and by control cell (the feedback that holds the sample on the census pyramid).
    pub kept: f64,
    pub cell_count: [f64; N_CELLS],
}

/// Unemployment rate at simulation start implied by the scenario's macro specification: the
/// steady state's rate, the expansion mean of a stochastic model, or the first row of a
/// historical path (the default expansion state if the file cannot be read).
pub fn start_unemployment(scenario: &Scenario) -> f64 {
    match &scenario.macro_spec.mode {
        MacroMode::Steady { state } => state.unemployment_rate,
        MacroMode::Stochastic { params } => params.regime_means[Regime::Expansion.index()].unemployment_rate,
        MacroMode::Historical { path, start } => {
            use hs_core::macroecon::MacroModel;
            PathMacro::load_csv(path, *start)
                .map(|m| m.state_at(Month::ZERO).unemployment_rate)
                .unwrap_or(MacroState::default().unemployment_rate)
        }
    }
}

/// Precomputed tables used by every household.
pub(crate) struct Tables {
    pub region_cum: Vec<f64>,
    pub unemp_norm: f64,
    pub head_w_max: f64,
    pub elderly_weights: [f64; 5],
    /// Target population share of each control cell (see [`N_CELLS`]).
    pub cell_target: [f64; N_CELLS],
}

impl Tables {
    fn new(cfg: &PopParams, regions: &[RegionProfile]) -> Tables {
        let mut acc = 0.0;
        let region_cum = regions
            .iter()
            .map(|r| {
                acc += r.population_share;
                acc
            })
            .collect();
        let mut ew = [0.0; 5];
        for (i, w) in ew.iter_mut().enumerate() {
            *w = cfg.age_share[13 + i] * (1.0 + cfg.household.elderly_alone_age_tilt * i as f64);
        }
        Tables {
            region_cum,
            unemp_norm: unemployment_norm(cfg),
            head_w_max: cfg.household.head_age_weight.iter().cloned().fold(f64::MIN, f64::max).max(1e-9),
            elderly_weights: ew,
            cell_target: control_targets(cfg),
        }
    }
}

/// Normalize age-specific jobless rates against the opening labor force.
pub(crate) fn unemployment_norm(cfg: &PopParams) -> f64 {
    let (mut lf, mut ue) = (0.0, 0.0);
    for age in 16..95u32 {
        let b5 = ((age / 5) as usize).min(AGE_BANDS - 1);
        let share = cfg.age_share[b5] / if b5 == AGE_BANDS - 1 { 10.0 } else { 5.0 };
        let lb = labor_band(age);
        let lfpr = 0.5 * (cfg.labor.lfpr_male[lb] + cfg.labor.lfpr_female[lb]);
        lf += share * lfpr;
        ue += share * lfpr * cfg.labor.unemp_mult[lb];
    }
    if lf > 0.0 { ue / lf } else { 1.0 }
}

/// Control cells of the age-sex feedback: 18 five-year bands by sex, then the 65+, 75+ and 85+ totals.
pub(crate) const N_CELLS: usize = 39;

fn control_targets(cfg: &PopParams) -> [f64; N_CELLS] {
    let mut t = [0.0; N_CELLS];
    for b in 0..AGE_BANDS {
        t[2 * b] = cfg.age_share[b] * cfg.male_share[b];
        t[2 * b + 1] = cfg.age_share[b] * (1.0 - cfg.male_share[b]);
    }
    t[36] = cfg.age_share[13..].iter().sum();
    t[37] = cfg.age_share[15..].iter().sum();
    t[38] = cfg.age_share[17];
    t
}

/// The control cells a person of `age` and `sex` counts toward: (band cell, then up to three aggregate cells).
fn control_cells(age: u32, sex: Sex) -> ([usize; 4], usize) {
    let b = ((age / 5) as usize).min(AGE_BANDS - 1);
    let mut c = [2 * b + (sex == Sex::Female) as usize, 0, 0, 0];
    let mut n = 1;
    for (min_age, cell) in [(65, 36), (75, 37), (85, 38)] {
        if age >= min_age {
            c[n] = cell;
            n += 1;
        }
    }
    (c, n)
}

/// Labour-market age band of an age in years.
#[inline]
pub(crate) fn labor_band(age: u32) -> usize {
    band(age as f64, &[16.0, 20.0, 25.0, 35.0, 45.0, 55.0, 65.0, 75.0]).min(LABOR_BANDS - 1)
}

/// Wealth age band of an age in years.
#[inline]
pub(crate) fn wealth_band(age: u32) -> usize {
    band(age as f64, &[18.0, 25.0, 35.0, 45.0, 55.0, 65.0, 75.0]).min(WEALTH_BANDS - 1)
}

#[derive(Clone, Copy, Debug)]
struct Member {
    age_years: u32,
    sex: Sex,
    partner: Option<usize>,
    child_of_head: bool,
}

/// Decode observed relationships to the reference person and within identifiable subfamilies.
fn reported_members(record: &[u8]) -> Vec<Member> {
    let mut members: Vec<_> = record.chunks_exact(3).map(|r| Member {
        age_years: u32::from(r[0]), sex: if r[1] < 32 { Sex::Male } else { Sex::Female },
        partner: None, child_of_head: matches!(r[1] % 32, 2..=4),
    }).collect();
    let pair = |members: &mut [Member], a: usize, b: usize| {
        members[a].partner = Some(b);
        members[b].partner = Some(a);
    };
    if let Some(i) = record.chunks_exact(3).position(|r| matches!(r[1] % 32, 1 | 13)) {
        pair(&mut members, 0, i);
    }
    for subfamily in 1..=4 {
        let mut couple = record.chunks_exact(3).enumerate()
            .filter(|(_, r)| r[2] / 8 == subfamily && matches!(r[2] % 8, 1 | 2)).map(|(i, _)| i);
        if let (Some(a), Some(b), None) = (couple.next(), couple.next(), couple.next()) {
            pair(&mut members, a, b);
        }
    }
    members
}

fn link_reported_relatives(people: &mut People, base: u32, record: &[u8], members: &[Member]) {
    let id = |i: usize| hs_core::ids::PersonId(base + i as u32);
    for (i, r) in record.chunks_exact(3).enumerate() {
        match r[1] % 32 {
            5 | 7 | 9 | 10 => people.link_relative(id(0), id(i)),
            6 => people.link_parent(id(i), id(0)),
            8 => if let Some(partner) = members[0].partner { people.link_parent(id(i), id(partner)); },
            _ => {}
        }
        if r[2] / 8 > 0 && matches!(r[2] % 8, 4..=6) {
            for (j, other) in record.chunks_exact(3).enumerate() {
                if other[2] / 8 == r[2] / 8 && matches!(other[2] % 8, 2 | 3) {
                    people.link_parent(id(j), id(i));
                }
            }
        }
    }
}

fn draw_sex(rng: &mut StreamRng, cfg: &PopParams, age: u32) -> Sex {
    let b = ((age / 5) as usize).min(AGE_BANDS - 1);
    if sample::bernoulli(rng, cfg.male_share[b]) { Sex::Male } else { Sex::Female }
}

fn age_in_band(rng: &mut StreamRng, b: usize) -> u32 {
    if b >= AGE_BANDS - 1 { 85 + below(rng, 10) as u32 } else { (b * 5 + below(rng, 5)) as u32 }
}

/// Head age: truncated normal by type, shifted by the region's age skew, reweighted by the 5-year-band calibration weights.
fn draw_head_age(rng: &mut StreamRng, cfg: &PopParams, t: &Tables, ha: &HeadAge, skew: f64) -> u32 {
    let mut age = ha.mean;
    for _ in 0..24 {
        age = trunc_normal(rng, ha.mean + skew, ha.sd, ha.min, ha.max);
        let b = ((age / 5.0) as usize).clamp(3, AGE_BANDS - 1) - 3;
        if sample::uniform(rng) * t.head_w_max < cfg.household.head_age_weight[b] {
            break;
        }
    }
    age.round().max(ha.min) as u32
}

fn draw_partner(rng: &mut StreamRng, cfg: &PopParams, head_age: u32, head_sex: Sex) -> Member {
    let h = &cfg.household;
    let same = sample::bernoulli(rng, h.same_sex_couple_share);
    let sex = match (head_sex, same) {
        (Sex::Male, false) | (Sex::Female, true) => Sex::Female,
        _ => Sex::Male,
    };
    let gap = sample::normal(rng, h.partner_gap_mean, h.partner_gap_sd);
    let sign = if same {
        if sample::bernoulli(rng, 0.5) { 1.0 } else { -1.0 }
    } else if head_sex == Sex::Male {
        1.0
    } else {
        -1.0
    };
    let age = (head_age as f64 - sign * gap).round().clamp(18.0, 99.0) as u32;
    Member { age_years: age, sex, partner: Some(0), child_of_head: false }
}

/// Children under 18 of a parent aged `pa`: the youngest uniformly within the feasible range, older siblings spaced above.
fn add_children(rng: &mut StreamRng, cfg: &PopParams, members: &mut Vec<Member>, pa: u32, n: usize) {
    let h = &cfg.household;
    let lo = (pa as f64 - h.parent_age_max).max(0.0);
    let hi = (pa as f64 - h.parent_age_min).min(17.0);
    if lo > hi {
        return;
    }
    let mut age = (lo + (sample::uniform(rng) * (hi - lo + 1.0)).floor()).min(hi) as u32;
    for k in 0..n {
        if k > 0 {
            age += 1 + sample::poisson(rng, h.sibling_spacing_mean);
        }
        if age > 17 || (pa as f64 - age as f64) < h.parent_age_min {
            break;
        }
        let sex = draw_sex(rng, cfg, age);
        members.push(Member { age_years: age, sex, partner: None, child_of_head: true });
    }
}

fn maybe_adult_child(rng: &mut StreamRng, cfg: &PopParams, members: &mut Vec<Member>, p: f64, parent_age: u32) {
    let h = &cfg.household;
    if parent_age < 36 || !sample::bernoulli(rng, p) {
        return;
    }
    let mut p_next = 1.0;
    for _ in 0..2 {
        let gap = sample::normal(rng, h.adult_child_gap_mean, h.adult_child_gap_sd);
        let age = parent_age as f64 - gap;
        if (18.0..=34.0).contains(&age) {
            let a = age.round() as u32;
            let sex = draw_sex(rng, cfg, a);
            members.push(Member { age_years: a, sex, partner: None, child_of_head: true });
        }
        p_next *= h.adult_child_second;
        if !sample::bernoulli(rng, h.adult_child_second) {
            break;
        }
    }
    let _ = p_next;
}

fn build_members(rng: &mut StreamRng, cfg: &PopParams, t: &Tables, ty: HouseholdType, skew: f64) -> Vec<Member> {
    let h = &cfg.household;
    let ha = &h.head_age[ty as usize];
    let mut m: Vec<Member> = Vec::with_capacity(6);
    match ty {
        HouseholdType::ElderlyAlone => {
            let b = pick(rng, &t.elderly_weights);
            let age = age_in_band(rng, 13 + b).max(65);
            let sex = if sample::bernoulli(rng, h.elderly_alone_female_share) { Sex::Female } else { Sex::Male };
            m.push(Member { age_years: age, sex, partner: None, child_of_head: false });
        }
        HouseholdType::Single => {
            let age = draw_head_age(rng, cfg, t, ha, skew);
            let sex = draw_sex(rng, cfg, age);
            m.push(Member { age_years: age, sex, partner: None, child_of_head: false });
        }
        HouseholdType::Couple | HouseholdType::CoupleChildren | HouseholdType::Multigenerational => {
            let age = draw_head_age(rng, cfg, t, ha, skew);
            let sex = draw_sex(rng, cfg, age);
            m.push(Member { age_years: age, sex, partner: None, child_of_head: false });
            let with_partner = match ty {
                HouseholdType::Multigenerational => sample::bernoulli(rng, h.multigen_partner_prob),
                _ => true,
            };
            let mut pa = age;
            if with_partner {
                let p = draw_partner(rng, cfg, age, sex);
                pa = pa.min(p.age_years);
                m.push(p);
                m[0].partner = Some(1);
            }
            match ty {
                HouseholdType::Couple => {
                    maybe_adult_child(rng, cfg, &mut m, h.adult_child_prob[0], age.max(pa));
                }
                HouseholdType::CoupleChildren => {
                    let n = pick(rng, &h.children_couple) + 1;
                    add_children(rng, cfg, &mut m, pa, n);
                    maybe_adult_child(rng, cfg, &mut m, h.adult_child_prob[1], age.max(pa));
                }
                _ => {
                    let n = pick(rng, &h.children_multigen);
                    if n > 0 {
                        add_children(rng, cfg, &mut m, pa, n);
                    }
                    let gp_age = |rng: &mut StreamRng| -> u32 {
                        let g = sample::normal(rng, h.multigen_gp_gap_mean, h.multigen_gp_gap_sd);
                        (age as f64 + g).max(age as f64 + 18.0).min(99.0).round() as u32
                    };
                    let a1 = gp_age(rng);
                    if sample::bernoulli(rng, h.multigen_two_gp_prob) {
                        let s1 = if sample::bernoulli(rng, 0.5) { Sex::Female } else { Sex::Male };
                        let s2 = if s1 == Sex::Female { Sex::Male } else { Sex::Female };
                        let a2 = (a1 as f64 + sample::normal(rng, h.partner_gap_mean, h.partner_gap_sd)).round().clamp(age as f64 + 18.0, 99.0) as u32;
                        let i = m.len();
                        m.push(Member { age_years: a1, sex: s1, partner: Some(i + 1), child_of_head: false });
                        m.push(Member { age_years: a2, sex: s2, partner: Some(i), child_of_head: false });
                    } else {
                        let s = if sample::bernoulli(rng, h.multigen_gp_female_share) { Sex::Female } else { Sex::Male };
                        m.push(Member { age_years: a1, sex: s, partner: None, child_of_head: false });
                    }
                }
            }
        }
        HouseholdType::SingleParent => {
            let age = draw_head_age(rng, cfg, t, ha, skew);
            let sex = if sample::bernoulli(rng, h.single_parent_female_share) { Sex::Female } else { Sex::Male };
            m.push(Member { age_years: age, sex, partner: None, child_of_head: false });
            let n = pick(rng, &h.children_single) + 1;
            add_children(rng, cfg, &mut m, age, n);
            maybe_adult_child(rng, cfg, &mut m, h.adult_child_prob[2], age);
        }
        HouseholdType::Shared => {
            let n = pick(rng, &h.shared_adults) + 2;
            let age = draw_head_age(rng, cfg, t, ha, skew);
            let sex = draw_sex(rng, cfg, age);
            m.push(Member { age_years: age, sex, partner: None, child_of_head: false });
            for _ in 1..n {
                let a = trunc_normal(rng, age as f64, h.shared_age_sd, 18.0, 90.0).round() as u32;
                let s = draw_sex(rng, cfg, a);
                m.push(Member { age_years: a, sex: s, partner: None, child_of_head: false });
            }
        }
    }
    m
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Status {
    Child,
    Student,
    Employed,
    Unemployed,
    Nilf,
    Retired,
}

struct Econ {
    status: Status,
    wage: f64,
    hours: u8,
    tenure_months: u32,
    occ: u8,
    industry: u8,
    sector: u8,
    selfemp: bool,
    other: f64,
    /// Starts in the work-limiting disability state.
    limited: bool,
}

fn draw_education(rng: &mut StreamRng, cfg: &PopParams, age: u32, parent_edu: Option<u8>) -> u8 {
    let cohort = if age < 35 { 0 } else if age < 65 { 1 } else { 2 };
    let base = &cfg.money.education[cohort];
    match parent_edu {
        None => pick(rng, base) as u8,
        Some(pe) => {
            let w: [f64; 5] =
                std::array::from_fn(|e| base[e] * (cfg.money.parent_tilt * (e as f64 - 2.0) * (pe as f64 - 2.0)).exp());
            pick(rng, &w) as u8
        }
    }
}

pub(crate) fn age_curve(cfg: &PopParams, age: f64) -> f64 {
    let x = ((age - 35.0) / 10.0).clamp(-1.8, 3.5);
    (cfg.money.age_b1 * x + cfg.money.age_b2 * x * x).exp()
}

/// Industry draw: employment shares tilted toward high-skill industries for educated workers.
pub(crate) fn draw_industry(rng: &mut StreamRng, cfg: &PopParams, edu: u8) -> usize {
    let w: Vec<f64> = cfg
        .labor
        .industries
        .iter()
        .map(|i| i.emp_share * (cfg.labor.skill_slope * i.skill * (edu as f64 - 2.0)).exp())
        .collect();
    pick(rng, &w)
}

/// Full-time-equivalent annual wage in dollars.
pub(crate) fn draw_ft_wage(rng: &mut StreamRng, cfg: &PopParams, age: f64, edu: u8, region_income: f64, industry: usize) -> f64 {
    let m = &cfg.money;
    let base = m.median_ft[edu as usize]
        * age_curve(cfg, age)
        * region_income.powf(m.region_elasticity)
        * cfg.labor.industries[industry].wage_index.powf(m.industry_elasticity);
    (base * tailed_lognormal(rng, m.wage_sigma, m.tail_start, m.tail_alpha)).max(3_000.0)
}

#[allow(clippy::too_many_arguments)]
fn draw_econ(rng: &mut StreamRng, cfg: &PopParams, unemp_norm: f64, u0: f64, region: &RegionProfile, age: u32, sex: Sex, edu: u8) -> Econ {
    let l = &cfg.labor;
    let m = &cfg.money;
    let mut e = Econ {
        status: Status::Child,
        wage: 0.0,
        hours: 0,
        tenure_months: 0,
        occ: 0,
        industry: NO_IND,
        sector: 0,
        selfemp: false,
        other: 0.0,
        limited: false,
    };
    if age < 18 {
        e.limited = sample::bernoulli(rng, m.dis_init.0);
    }
    if age < 16 {
        return e;
    }
    let lb = labor_band(age);
    let mut works = false;
    if age < 18 {
        works = sample::bernoulli(rng, l.employment_16_17);
    } else {
        let lfpr = if sex == Sex::Male { l.lfpr_male[lb] } else { l.lfpr_female[lb] };
        // Students are drawn among those out of the labour force, so participation rates are preserved.
        let stu = if age < 20 { l.student_share[0] } else if age < 25 { l.student_share[1] } else if age < 30 { l.student_share[2] } else { 0.0 };
        let (u_lf, u_stu) = (sample::uniform(rng), sample::uniform(rng));
        if u_lf >= lfpr && u_stu < (stu / (1.0 - lfpr).max(1e-9)).min(1.0) {
            e.status = Status::Student;
            if sample::bernoulli(rng, m.student.0) {
                e.other = m.student.1 * (m.wage_sigma * sample::standard_normal(rng)).exp();
            }
            return e;
        }
        if u_lf < lfpr {
            let up = (u0 * l.unemp_mult[lb] / unemp_norm).clamp(0.0, 0.6);
            if sample::bernoulli(rng, up) {
                e.status = Status::Unemployed;
                if sample::bernoulli(rng, m.ui.0) {
                    e.other = m.ui.1 * (m.ui.2 * sample::standard_normal(rng)).exp();
                }
            } else {
                works = true;
            }
        } else {
            let rs = if age >= 65 { l.retired_share[2] } else if age >= 62 { l.retired_share[1] } else if age >= 55 { l.retired_share[0] } else { 0.0 };
            if sample::bernoulli(rng, rs) {
                e.status = Status::Retired;
                let ed = (m.median_ft[edu as usize] / m.median_ft[1]).powf(m.ss_edu_elasticity);
                let ss_p = if age >= 67 { m.ss_prob.0 } else if age >= 62 { m.ss_prob.1 } else { 0.0 };
                if sample::bernoulli(rng, ss_p) {
                    e.other += m.ss_median * ed * (m.ss_sigma * sample::standard_normal(rng)).exp();
                }
                if sample::bernoulli(rng, m.pension.0) {
                    e.other += m.pension.1 * (m.pension.2 * sample::standard_normal(rng)).exp();
                }
            } else {
                e.status = Status::Nilf;
                if (25..65).contains(&age) && sample::bernoulli(rng, m.ssdi.0) {
                    e.other = m.ssdi.1 * (m.ss_sigma * sample::standard_normal(rng)).exp();
                    e.limited = true;
                } else if (18..65).contains(&age) && sample::bernoulli(rng, m.dis_init.1) {
                    e.limited = true;
                }
            }
        }
    }
    if !works {
        return e;
    }
    // ---- a worker
    e.status = Status::Employed;
    let ind = draw_industry(rng, cfg, if age < 18 { 0 } else { edu });
    let ip = &l.industries[ind];
    let (mut sector, mut selfemp) = (0u8, false);
    if sample::bernoulli(rng, ip.public_share) {
        sector = 1;
    } else if sample::bernoulli(rng, ip.nonprofit_share) {
        sector = 2;
    }
    if sector == 0 && age >= 18 && ip.public_share < 0.9 {
        let p = if age >= 55 { l.self_employed.1 } else { l.self_employed.0 };
        selfemp = sample::bernoulli(rng, p);
    }
    let class = pick(rng, &l.occupation[ip.profile]) as u8 + 1;
    let pt_p = (l.part_time[lb] * if sex == Sex::Female { l.part_time_mult[0] } else { l.part_time_mult[1] }).min(0.95);
    let part_time = age < 18 || sample::bernoulli(rng, pt_p);
    let hours = if part_time {
        trunc_normal(rng, l.pt_hours.0, l.pt_hours.1, 5.0, 34.0)
    } else {
        trunc_normal(rng, l.ft_hours.0, l.ft_hours.1, 35.0, 70.0)
    }
    .round();
    let w_ft = draw_ft_wage(rng, cfg, age as f64, edu, region.income_index, ind);
    let mut wage = w_ft * hours / 40.0;
    if part_time {
        wage *= m.pt_penalty;
    }
    // Exponential tenure with the published median, capped at the years since age 16.
    let median_m = l.tenure_median[lb] * 12.0;
    let mean_m = median_m / std::f64::consts::LN_2;
    let tenure = sample::exponential(rng, 1.0 / mean_m.max(1.0)).min(((age - 16) * 12) as f64).floor();
    e.wage = wage;
    e.hours = hours as u8;
    e.tenure_months = tenure as u32;
    e.occ = occupation::code(class, selfemp);
    e.industry = ind as u8;
    e.sector = sector;
    e.selfemp = selfemp;
    e
}

fn pick_region(rng: &mut StreamRng, t: &Tables) -> usize {
    let u = sample::uniform(rng) * t.region_cum.last().copied().unwrap_or(1.0);
    t.region_cum.partition_point(|c| *c <= u).min(t.region_cum.len() - 1)
}

impl Builder {
    fn with_capacity(n: usize) -> Builder {
        let mut people = People::with_capacity(n);
        people.enable_family_roster();
        Builder {
            people,
            education: Vec::with_capacity(n),
            partner: Vec::with_capacity(n),
            industry: Vec::with_capacity(n),
            sector: Vec::with_capacity(n),
            selfemp: Vec::with_capacity(n),
            home_equity: Vec::new(),
            kept: 0.0,
            cell_count: [0.0; N_CELLS],
        }
    }

    fn synthetic_members(&mut self, rng: &mut StreamRng, cfg: &PopParams, t: &Tables, skew: f64) -> Option<Vec<Member>> {
        let ty = HouseholdType::ALL[pick(rng, &cfg.household.type_share)];
        let members = build_members(rng, cfg, t, ty, skew);
        // Calibration of the age-sex pyramid: a household is kept with a probability that is a product of
        // factors over its members (an exponential tilt, fitted to the Census single-year age-by-sex counts).
        // On top of that, a feedback on the running deficit of each age-sex cell keeps the realised sample
        // close to the census shares (variance control: errors do not random-walk with the sample size).
        let mut log_keep = cfg.age_tilt_base;
        let mut fb = 0.0;
        for m in &members {
            log_keep += cfg.age_tilt[2 * (m.age_years.min(100) as usize) + (m.sex == Sex::Female) as usize];
            let (cells, n) = control_cells(m.age_years, m.sex);
            for &c in &cells[..n] {
                let expect = t.cell_target[c] * self.kept;
                fb += (expect - self.cell_count[c]) / (expect + 4.0).sqrt();
            }
        }
        log_keep += (cfg.age_feedback * fb).clamp(-2.0, 2.0);
        if sample::uniform(rng) >= log_keep.exp().min(1.0) {
            return None;
        }
        for m in &members {
            let (cells, n) = control_cells(m.age_years, m.sex);
            for &c in &cells[..n] {
                self.cell_count[c] += 1.0;
            }
        }
        self.kept += members.len() as f64;

        Some(members)
    }

    /// Draw a whole address, then draw its members' economic attributes from their market.
    fn add_household(&mut self, k: u64, cfg: &PopParams, t: &Tables, regions: &[RegionProfile], seeds: &RunSeeds, u0: f64,
                     economies: Option<&crate::state_profile::StateEconomies>, fixed_roster: Option<&OpeningHouseholds>) {
        let mut rng = seeds.stream(hs_core::rng::StreamKind::Population, k, PERIOD_HH, 1);
        let ri = pick_region(&mut rng, t);
        let region = &regions[ri];
        let market = economies.map(|e| e.opening_market(HouseholdId::from_idx(self.people.households.len())));
        let roster = fixed_roster.or_else(|| market.map(|m| m.1));
        let record = roster.map(|r| r.sample(sample::uniform(&mut rng), sample::uniform(&mut rng)));
        let members = if let Some(record) = record {
            reported_members(record)
        } else {
            let Some(members) = self.synthetic_members(&mut rng, cfg, t, region.age_skew_years) else { return; };
            members
        };
        let (cfg, unemp_norm) = market.map_or((cfg, t.unemp_norm), |(cfg, _, norm)| (cfg, norm));
        // Education: adults first, then children conditioned on the head's level.
        let mut edu = vec![0u8; members.len()];
        for (i, m) in members.iter().enumerate() {
            if m.age_years >= 18 {
                edu[i] = draw_education(&mut rng, cfg, m.age_years, None);
            }
        }
        let head_edu = edu[0];
        for (i, m) in members.iter().enumerate() {
            if m.age_years < 18 {
                edu[i] = draw_education(&mut rng, cfg, 25, Some(head_edu));
            }
        }

        let base = self.people.len() as u32;
        let mut hh: Option<HouseholdId> = None;
        for (i, m) in members.iter().enumerate() {
            let econ = draw_econ(&mut rng, cfg, unemp_norm, u0, region, m.age_years, m.sex, edu[i]);
            let extra = below(&mut rng, 12) as u32;
            let age_months = m.age_years * 12 + extra;
            let mut np = NewPerson::new(-(age_months as i32), m.sex, RegionId(ri as u8));
            np.household = hh;
            np.income = dollars(econ.wage + econ.other);
            np.employment = match econ.status {
                Status::Child => EmploymentStatus::Child,
                Status::Student => EmploymentStatus::Student,
                Status::Employed | Status::Unemployed => EmploymentStatus::Unemployed, // employed: set in pass 2
                Status::Nilf => EmploymentStatus::NotInLaborForce,
                Status::Retired => EmploymentStatus::Retired,
            };
            np.flags = if econ.limited { PersonFlags::WORK_LIMITED } else { PersonFlags::NONE };
            if let Some(record) = record {
                match record[3*i+1] % 32 {
                    16 => np.flags.insert(PersonFlags::OPENING_INSTITUTION),
                    17 => np.flags.insert(PersonFlags::OPENING_OTHER_GROUP_QUARTERS),
                    _ => {}
                }
            }
            np.traits = Traits::default();
            np.job = JobInfo {
                wage_annual: dollars(econ.wage),
                hours_per_week: econ.hours,
                tenure_months: econ.tenure_months,
                occupation_class: econ.occ,
                union_member: false,
                marginal_tax_rate: 0.0,
            };
            let id = self.people.add_person(np);
            if hh.is_none() {
                hh = Some(self.people.household[id.idx()]);
            }
            self.education.push(edu[i]);
            self.partner.push(m.partner.map_or(NO_PARTNER, |j| base + j as u32));
            self.industry.push(econ.industry);
            self.sector.push(econ.sector);
            self.selfemp.push(econ.selfemp);
        }
        let id = |i: usize| hs_core::ids::PersonId(base + i as u32);
        for (i, member) in members.iter().enumerate() {
            if let Some(j) = member.partner && j > i
                && record.is_none_or(|r| r[3*j + 1] % 32 != 13 && r[3*i + 1] % 32 != 13) {
                self.people.marry(id(i), id(j));
            }
        }
        for (i, _) in members.iter().enumerate().filter(|(_, m)| m.child_of_head) {
            self.people.link_parent(id(0), id(i));
            if let Some(partner) = members[0].partner
                && record.is_none_or(|r| r[3*partner + 1] % 32 == 1) {
                self.people.link_parent(id(partner), id(i));
            }
        }
        if let Some(record) = record { link_reported_relatives(&mut self.people, base, record, &members); }
    }
}

/// Generate the population and employers for `scenario`. See the module docs.
///
/// `scenario.population_size` is the target number of people (the last household may overshoot by a
/// few); `scenario.regions` the number of regions. The result is a pure function of the run seed
/// in `seeds.world`, the parameters, the counts, and the start unemployment from the macro spec.
///
/// # Panics
/// If a `population.*` parameter is missing.
pub fn synthesize(scenario: &Scenario, params: &ParamSet, seeds: &RunSeeds) -> Synthesized {
    let mut cfg = PopParams::from_params(params);
    let starting_profile = scenario.historical_state.as_deref().zip(scenario.month0_year())
        .and_then(|(state, year)| scenario.historical_county.as_deref()
            .and_then(|county| crate::state_profile::StateProfile::at(county, year))
            .or_else(|| crate::state_profile::StateProfile::at(state, year)).map(|p| (p, year)));
    if let Some((profile, year)) = starting_profile { profile.apply(&mut cfg, year); }
    let opening = hs_core::hospital_inventory::at_origin(scenario.historical_county.as_deref(), scenario.month0_year());
    let regions = crate::regions::build_regions_for_market(scenario.regions as usize, &cfg, seeds, opening);
    let state_economies = scenario.month0_year().filter(|_| scenario.state_medicaid_through.is_some() && scenario.historical_state.is_none())
        .and_then(|year| crate::state_profile::StateEconomies::at(year, *seeds, &cfg)).map(std::sync::Arc::new);
    let fixed_roster = scenario.historical_state.as_deref().zip(scenario.month0_year()).and_then(|(state, year)| {
        scenario.historical_county.as_deref().and_then(|county| hs_core::household_inventory::at_origin(county, year))
            .or_else(|| hs_core::household_inventory::at_origin(state, year))
    });
    let mut sample = synthesize_in_regions(&cfg, scenario.population_size as usize, regions, start_unemployment(scenario), seeds, state_economies, fixed_roster);
    sample.starting_profile = starting_profile;
    sample
}

/// As [`synthesize`] with resolved parameters and explicit counts (used by tests and calibration).
pub fn synthesize_with(cfg: &PopParams, population: usize, n_regions: usize, u0: f64, seeds: &RunSeeds) -> Synthesized {
    synthesize_in_regions(cfg, population, build_regions(n_regions, cfg, seeds), u0, seeds, None, None)
}

fn synthesize_in_regions(cfg: &PopParams, population: usize, regions: Vec<RegionProfile>, u0: f64, seeds: &RunSeeds,
                         state_economies: Option<std::sync::Arc<crate::state_profile::StateEconomies>>, fixed_roster: Option<&OpeningHouseholds>) -> Synthesized {
    let tables = Tables::new(cfg, &regions);
    let mut b = Builder::with_capacity(population + 8);
    let mut k = 0u64;
    while b.people.len() < population {
        b.add_household(k, cfg, &tables, &regions, seeds, u0, state_economies.as_deref(), fixed_roster);
        k += 1;
    }
    let (mut employers, sole) = crate::employers::assign_employers(&mut b, cfg, &regions, seeds);
    let truth: Vec<u32> = employers.iter().map(|e| e.workforce.headcount).collect();
    let sampled = crate::employers::refresh_scaled(&b.people, &mut employers, Month::ZERO, cfg.firm.ft_threshold, true, &|e, _| truth[e]);
    crate::finance::finish_households(&mut b, cfg, &regions, seeds);
    let Builder { people, education, partner, home_equity, .. } = b;
    debug_assert!(people.is_consistent());
    Synthesized { state_economies, starting_profile: None, people, employers, regions, education, partner, home_equity, sole_proprietor: sole, sampled }
}

/// The members (as `2 * age + female` cell indices) of household draws `0..count` before the age-sex
/// calibration is applied: what the fitting example tilts. Uses the same streams as synthesis.
#[doc(hidden)]
pub fn raw_household_cells(cfg: &PopParams, regions: &[RegionProfile], seeds: &RunSeeds, count: u64) -> Vec<Vec<usize>> {
    let t = Tables::new(cfg, regions);
    (0..count)
        .map(|k| {
            let mut rng = seeds.stream(hs_core::rng::StreamKind::Population, k, PERIOD_HH, 1);
            let ri = pick_region(&mut rng, &t);
            let ty = HouseholdType::ALL[pick(&mut rng, &cfg.household.type_share)];
            build_members(&mut rng, cfg, &t, ty, regions[ri].age_skew_years).iter().map(|m| 2 * (m.age_years.min(100) as usize) + (m.sex == Sex::Female) as usize).collect()
        })
        .collect()
}

#[cfg(test)]
mod reported_family_tests {
    use super::*;
    use hs_core::ids::PersonId;

    #[test]
    fn rosters_preserve_couples_and_link_children_in_a_secondary_family() {
        // Householder, spouse, adult daughter, son-in-law, grandchild, and unrelated housemate.
        let record = [66, 0, 0, 63, 33, 0, 34, 34, 10, 35, 9, 10, 5, 7, 12, 41, 12, 0];
        let members = reported_members(&record);
        assert_eq!(members.iter().map(|m| m.partner).collect::<Vec<_>>(),
                   [Some(1), Some(0), Some(3), Some(2), None, None]);
        assert!(members[2].child_of_head);
        let mut people = People::new();
        for m in &members { people.add_person(NewPerson::new(-(m.age_years as i32 * 12), m.sex, RegionId(0))); }
        link_reported_relatives(&mut people, 0, &record, &members);
        assert_eq!(people.children_of(PersonId(2)), &[PersonId(4)]);
        assert_eq!(people.children_of(PersonId(3)), &[PersonId(4)]);
        assert!(people.children_of(PersonId(5)).is_empty());
    }
}
