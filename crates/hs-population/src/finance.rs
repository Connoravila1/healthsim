//! Pass 3 of the synthesis: taxes, transfers, assets, debts and behavioural traits.
//!
//! These need final incomes, so they run after the employer pass. Each household uses one
//! `Population` stream (period 3) keyed by its index.
//!
//! # Wealth model (SCF-shaped)
//!
//! Wealth is drawn per *tax unit* (a couple, or one adult) and split equally among its adults.
//! Liquid savings are a two-part distribution: with a probability that falls with income and age
//! (logistic) a unit holds a near-zero balance (below `near_zero_cap`); otherwise liquid savings equal
//! the unit's income times an age-specific median ratio times a log-normal factor (sigma about 1.6)
//! with a Pareto tail above the 95th percentile. The result is strongly right-skewed with a low
//! median and many households with almost nothing, which matters for medical debt and bankruptcy.
//! Home equity, unsecured debt and medical debt are drawn the same way from the SCF-based parameters.
//!
//! # Behavioural traits and their correlations (all `Assumption` unless noted in the params)
//!
//! With `ses` the standardised log of equivalised household income and `edu` the education level (0-4):
//! risk aversion (log-normal) rises with age, falls with `ses`, higher for women; present bias beta
//! (capped at 1) rises slightly with `ses`; health literacy (logistic) rises with `edu` and `ses` and
//! falls after 60; inertia rises with age and falls with literacy; network size (log-normal) rises with
//! `ses` and falls after 65; care seeking rises with literacy, `ses`, age and for women.
//! Loadings are in `params/population/traits.toml`; the sign of each follows the literature cited
//! there, the size is an assumption.

use crate::config::PopParams;
use crate::regions::RegionProfile;
use crate::synth::{Builder, NO_PARTNER, PERIOD_FIN, wealth_band};
use crate::tax::Filing;
use crate::util::{dollars, logistic, tailed_lognormal};
use hs_core::ids::PersonId;
use hs_core::people::{EmploymentStatus, Sex};
use hs_core::rng::{RunSeeds, StreamKind, StreamRng, sample};
use hs_core::units::{Money, Month};
use smallvec::SmallVec;

/// Split `total` into `n` parts that sum exactly to it (the first part takes the remainder).
fn split_equally(total: Money, n: usize) -> impl Iterator<Item = Money> {
    let each = total.cents() / n.max(1) as i64;
    let rem = total.cents() - each * n as i64;
    (0..n).map(move |i| Money::from_cents(each + if i == 0 { rem } else { 0 }))
}

/// Liquid savings (dollars) of a tax unit.
pub(crate) fn draw_liquid(rng: &mut StreamRng, cfg: &PopParams, unit_income: f64, age: u32) -> f64 {
    let m = &cfg.money;
    let y = unit_income.max(5_000.0);
    let rel = y / m.ref_income;
    let age_adj = m.near_zero.2 * (age as f64 - 40.0).clamp(-30.0, 40.0);
    let p0 = logistic(m.near_zero.0 - m.near_zero.1 * rel.ln() - age_adj);
    let (u_zero, u_small) = (sample::uniform(rng), sample::uniform(rng));
    let tail = tailed_lognormal(rng, m.liquid_sigma, m.wealth_tail.0, m.wealth_tail.1);
    if u_zero < p0 {
        u_small * m.near_zero.3
    } else {
        m.liquid_ratio[wealth_band(age)] * y * rel.powf(m.wealth_income_elasticity) * tail
    }
}

/// Tax units of one household (a couple, or one adult each; children belong to the head's unit).
pub(crate) struct Units {
    /// Unit index of each member (children: the head's unit).
    pub unit_of: SmallVec<[usize; 8]>,
    /// Number of units.
    pub n: usize,
    /// Wages per unit (dollars).
    pub wages: Vec<f64>,
    /// Taxable non-wage income per unit.
    pub taxable_other: Vec<f64>,
    /// Total income per unit.
    pub income: Vec<f64>,
    /// Adults per unit.
    pub adults: Vec<usize>,
    /// Age of the oldest adult per unit.
    pub oldest: Vec<u32>,
    /// Children under 18 in the household.
    pub kids: usize,
}

/// Group a household's members into tax units and total their incomes.
pub(crate) fn tax_units(people: &hs_core::people::People, partner: &[u32], members: &[usize], ages: &[u32], retiree_taxable: f64) -> Units {
    let mut unit_of: SmallVec<[usize; 8]> = SmallVec::new();
    let mut n_units = 0usize;
    for (k, &i) in members.iter().enumerate() {
        if ages[k] < 18 {
            unit_of.push(0);
            continue;
        }
        let pt = partner[i];
        let mate = if pt == NO_PARTNER { None } else { members.iter().position(|&x| x as u32 == pt) };
        match mate {
            Some(j) if j < k && ages[j] >= 18 => unit_of.push(unit_of[j]),
            _ => {
                unit_of.push(n_units);
                n_units += 1;
            }
        }
    }
    let n = n_units.max(1);
    let mut u = Units {
        unit_of,
        n,
        wages: vec![0.0; n],
        taxable_other: vec![0.0; n],
        income: vec![0.0; n],
        adults: vec![0; n],
        oldest: vec![0; n],
        kids: ages.iter().filter(|a| **a < 18).count(),
    };
    for (k, &i) in members.iter().enumerate() {
        if ages[k] < 18 {
            continue;
        }
        let un = u.unit_of[k];
        let w = people.wage_annual[i].dollars();
        let inc = people.income[i].dollars();
        u.wages[un] += w;
        u.income[un] += inc;
        let share = match people.employment[i] {
            EmploymentStatus::Retired => retiree_taxable,
            EmploymentStatus::NotInLaborForce => 0.0,
            _ => 1.0,
        };
        u.taxable_other[un] += (inc - w) * share;
        u.adults[un] += 1;
        u.oldest[un] = u.oldest[un].max(ages[k]);
    }
    u
}

/// Set `marginal_tax_rate` for each adult from the unit's filing status and income.
pub(crate) fn set_marginal_rates(people: &mut hs_core::people::People, cfg: &PopParams, members: &[usize], ages: &[u32], u: &Units, state_rate: f64) {
    for (k, &i) in members.iter().enumerate() {
        if ages[k] < 18 {
            continue;
        }
        let un = u.unit_of[k];
        let filing = if u.adults[un] >= 2 {
            Filing::Joint
        } else if un == u.unit_of[0] && u.kids > 0 {
            Filing::HeadOfHousehold
        } else {
            Filing::Single
        };
        let taxable = u.wages[un] + u.taxable_other[un];
        let own = people.wage_annual[i].dollars();
        let selfemp = crate::occupation::is_self_employed(people.occupation_class[i]);
        people.marginal_tax_rate[i] = cfg.tax.marginal_rate(filing, taxable, own, u.wages[un], selfemp, state_rate) as f32;
    }
}

/// Recompute every living adult's marginal tax rate from current incomes (used by the life course each year).
pub(crate) fn refresh_all_marginal_rates(people: &mut hs_core::people::People, partner: &[u32], cfg: &PopParams, regions: &[RegionProfile], now: Month) {
    for h in 0..people.households.len() {
        let members: SmallVec<[usize; 8]> = people.households.members[h].iter().filter(|p| people.alive[p.idx()]).map(|p| p.idx()).collect();
        if members.is_empty() {
            continue;
        }
        let ages: SmallVec<[u32; 8]> = members.iter().map(|&i| people.age_years(PersonId(i as u32), now)).collect();
        let units = tax_units(people, partner, &members, &ages, cfg.money.retiree_taxable);
        let state = regions[people.region[members[0]].idx()].state_tax_rate;
        set_marginal_rates(people, cfg, &members, &ages, &units, state);
    }
}

/// Process every household.
pub(crate) fn finish_households(b: &mut Builder, cfg: &PopParams, regions: &[RegionProfile], seeds: &RunSeeds) {
    let n = b.people.len();
    b.home_equity = vec![Money::ZERO; n];
    for h in 0..b.people.households.len() {
        finish_household(b, cfg, regions, seeds, h);
    }
}

fn finish_household(b: &mut Builder, cfg: &PopParams, regions: &[RegionProfile], seeds: &RunSeeds, h: usize) {
    let m = &cfg.money;
    let members: SmallVec<[usize; 8]> = b.people.households.members[h].iter().map(|p| p.idx()).collect();
    let mut rng = seeds.stream(StreamKind::Population, h as u64, PERIOD_FIN, 1);
    let region = &regions[b.people.region[members[0]].idx()];
    let age = |i: usize| b.people.age_years(PersonId(i as u32), Month::ZERO);
    let ages: SmallVec<[u32; 8]> = members.iter().map(|&i| age(i)).collect();

    // ---- tax units
    let mut units = tax_units(&b.people, &b.partner, &members, &ages, m.retiree_taxable);
    let kids = units.kids;
    // Transfers to households with children, phased out with earnings; paid to the head.
    let earned: f64 = units.wages.iter().sum();
    let transfer = if kids > 0 {
        m.transfer.0 * (kids as f64).min(m.transfer.2) * (1.0 - earned / m.transfer.1).max(0.0)
    } else {
        0.0
    };
    if transfer > 0.0 {
        let head = members[0];
        b.people.income[head] += dollars(transfer);
        units.income[units.unit_of[0]] += transfer;
    }
    set_marginal_rates(&mut b.people, cfg, &members, &ages, &units, region.state_tax_rate);
    let (unit_of, n_units, income, oldest) = (&units.unit_of, units.n, &units.income, &units.oldest);

    // ---- wealth per unit, split among the unit's adults
    let mut rels = vec![1.0f64; n_units];
    for u in 0..n_units {
        let ids: SmallVec<[usize; 4]> = members.iter().enumerate().filter(|(k, _)| ages[*k] >= 18 && unit_of[*k] == u).map(|(_, &i)| i).collect();
        if ids.is_empty() {
            continue;
        }
        let y = income[u].max(5_000.0);
        let rel = y / m.ref_income;
        rels[u] = rel;
        let a = oldest[u];
        let wb = wealth_band(a);
        let liquid = draw_liquid(&mut rng, cfg, income[u], a);
        let own_p = (m.home_own[wb] * rel.powf(m.home_own_income_elasticity)).min(0.95);
        let (u_own, z) = (sample::uniform(&mut rng), sample::standard_normal(&mut rng));
        let equity = if u_own < own_p { m.home_equity[wb] * (m.home_equity_sigma * z).exp() } else { 0.0 };
        for (share, &i) in split_equally(dollars(liquid), ids.len()).zip(ids.iter()) {
            b.people.assets[i] = share;
        }
        for (share, &i) in split_equally(dollars(equity), ids.len()).zip(ids.iter()) {
            b.home_equity[i] = share;
        }
    }

    // ---- debts per adult
    for (k, &i) in members.iter().enumerate() {
        let (u_un, z_un, u_med, z_med) = (
            sample::uniform(&mut rng),
            sample::standard_normal(&mut rng),
            sample::uniform(&mut rng),
            sample::standard_normal(&mut rng),
        );
        if ages[k] < 18 {
            continue;
        }
        let rel = rels[unit_of[k]];
        let wb = wealth_band(ages[k]);
        if u_un < m.unsecured_prob[wb] {
            b.people.debt_unsecured[i] = dollars(m.unsecured.0 * rel.powf(m.unsecured.2) * (m.unsecured.1 * z_un).exp());
        }
        let p_med = (m.medical.0 * rel.powf(m.medical.1) * region.uninsured_tilt.powf(m.medical.4)).clamp(0.0, 0.5);
        if u_med < p_med {
            b.people.debt_medical[i] = dollars(m.medical.2 * (m.medical.3 * z_med).exp());
        }
    }

    // ---- traits
    let hh_income: f64 = members.iter().map(|&i| b.people.income[i].dollars()).sum();
    let equiv = hh_income / (members.len() as f64).sqrt();
    let ses = ((equiv.max(3_000.0) / (m.ref_income / 1.6)).ln() / 0.75).clamp(-3.0, 3.0);
    let t = &cfg.traits;
    for (k, &i) in members.iter().enumerate() {
        let a = ages[k] as f64;
        let edu = b.education[i] as f64;
        let female = if b.people.sex[i] == Sex::Female { 1.0 } else { 0.0 };
        let z: [f64; 6] = std::array::from_fn(|_| sample::standard_normal(&mut rng));
        let risk = (t.risk.0.ln() + t.risk.1 * z[0] + t.risk.2 * (a - 40.0) + t.risk.3 * ses + t.risk.4 * female).exp().clamp(0.3, 8.0);
        let bias = (t.bias.0 + t.bias.1 * z[1] + t.bias.2 * ses).clamp(0.3, 1.0);
        let lit = logistic(t.literacy.0 + t.literacy.1 * (edu - 2.0) + t.literacy.2 * ses + t.literacy.3 * (a - 60.0).max(0.0) + t.literacy.4 * z[2]);
        let inertia = (t.inertia.0 + t.inertia.1 * (a - 45.0) + t.inertia.2 * (lit - 0.5) + t.inertia.3 * z[3]).clamp(0.0, 1.0);
        let network = (t.network.0.ln() + t.network.1 * z[4] + t.network.2 * ses + t.network.3 * (a - 65.0).max(0.0)).exp();
        let care = (t.care.0 + t.care.1 * female + t.care.2 * (lit - 0.5) + t.care.3 * ses + t.care.4 * (a - 30.0).clamp(0.0, 50.0) + t.care.5 * z[5])
            .clamp(0.0, 1.0);
        let p = &mut b.people;
        p.risk_aversion[i] = risk as f32;
        p.present_bias[i] = bias as f32;
        p.health_literacy[i] = lit as f32;
        p.inertia[i] = inertia as f32;
        p.network_size[i] = network as f32;
        p.care_seeking[i] = care as f32;
    }
}
