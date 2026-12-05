//! Net international migration: people who arrive after the start of a run.
//!
//! The health model supplies births and deaths. A closed population ages and shrinks (births fall short of deaths
//! once the baby-boom cohorts are old), whereas the US population has grown about half a percent a year, a bit more
//! than half of it from net international migration (Census Bureau, about 0.6 to 1.0 million people a year against
//! 3.7 million births and 2.85 million deaths in 2019). Without this flow a 20-year run drifts to a population that
//! is older and 10 percent smaller than the one the calibration was fitted to.
//!
//! # Mechanism
//! * The number of arrivals in a month is Poisson with mean `rate x starting population / 12`. It is a flow in
//!   persons, not a rate on the current population, so it does not depend on a scenario's deaths; every draw comes
//!   from the scenario-invariant `Population` stream, so every scenario sees the same arrivals under a seed.
//! * Each arrival's age band, age, sex and region are drawn (regions in proportion to their starting population).
//! * Adults get education, a full-time wage and a labour-market state from the life course
//!   ([`hs_population::life::LifeCourse::admit_arrival`]); they have no assets, no coverage and start as job seekers,
//!   so they are hired only into openings and take up coverage through a job, a special enrollment period after
//!   one starts, or the next open enrollment.
//! * Children join the household of an arrival aged 25 to 54 that month; a child with no such parent waits for the
//!   next month.
//! * Health is initialised by the health model when it first sees the new person, at the native prevalence for the
//!   age and sex.
//!
//! # Simplifications
//! * Arrivals have the native distribution of education, health and traits (immigrants differ from natives in
//!   education, healthy-immigrant effects and coverage eligibility; none of that is modelled).
//! * Arrivals are individuals or children added to an arriving adult's household; no couples arrive together, and no
//!   one emigrates (the flow is the net of arrivals and departures, entered as arrivals).
//! * Immigration eligibility rules for public programmes (five-year bars, emergency Medicaid) are not modelled:
//!   arrivals qualify for public coverage like anyone else with the same income.

use hs_core::ctx::Ctx;
use hs_core::ids::{PersonId, RegionId};
use hs_core::params::ParamSet;
use hs_core::people::{NewPerson, People, Sex};
use hs_core::rng::{sample, StreamKind};
use hs_population::life::LifeCourse;

/// Age bands of arrivals: first and last age (the last band is 65 to 84).
const BANDS: [(u32, u32); 7] = [(0, 17), (18, 24), (25, 34), (35, 44), (45, 54), (55, 64), (65, 84)];
const BAND_KEYS: [&str; 7] = ["0_17", "18_24", "25_34", "35_44", "45_54", "55_64", "65_plus"];
const SALT_COUNT: u32 = 0x1311;
const SALT_ADULT: u32 = 0x1312;
const SALT_CHILD: u32 = 0x1313;

/// The arrivals of one run.
#[derive(Clone, Debug)]
pub struct Immigration {
    per_month: f64,
    age_share: [f64; 7],
    female_share: f64,
    region_weight: Vec<f64>,
    pending_children: u32,
    /// People who arrived so far.
    pub arrived: u64,
}

impl Immigration {
    /// Resolve the parameters and the regional weights from the people at the start.
    pub fn new(params: &ParamSet, people: &People) -> Immigration {
        let mut age_share: [f64; 7] = std::array::from_fn(|b| params.get(&format!("population.immigration.age_share.{}", BAND_KEYS[b])));
        let total: f64 = age_share.iter().sum();
        if total > 0.0 {
            age_share.iter_mut().for_each(|s| *s /= total);
        }
        let n_regions = people.region.iter().map(|r| r.idx() + 1).max().unwrap_or(1);
        let mut region_weight = vec![0.0; n_regions];
        let mut alive = 0usize;
        for i in 0..people.len() {
            if people.alive[i] {
                region_weight[people.region[i].idx()] += 1.0;
                alive += 1;
            }
        }
        Immigration {
            per_month: params.get("population.immigration.annual_rate") * alive as f64 / 12.0,
            age_share,
            female_share: params.get("population.immigration.female_share"),
            region_weight,
            pending_children: 0,
            arrived: 0,
        }
    }

    /// Add this month's arrivals to `people` (call before the health model's monthly step, which picks them up).
    /// Returns how many arrived.
    pub fn step(&mut self, ctx: &mut Ctx, people: &mut People, life: &mut LifeCourse) -> u32 {
        let now = ctx.month;
        let n = sample::poisson(&mut ctx.rng(StreamKind::Population, u64::MAX, SALT_COUNT), self.per_month);
        let mut children = self.pending_children;
        self.pending_children = 0;
        let mut parents: Vec<PersonId> = Vec::new();
        let mut added = 0u32;
        for k in 0..n {
            let mut g = ctx.rng(StreamKind::Population, k as u64, SALT_ADULT);
            let u: [f64; 12] = std::array::from_fn(|_| sample::uniform(&mut g));
            let mut band = 0;
            let mut x = u[0];
            for (b, s) in self.age_share.iter().enumerate() {
                band = b;
                if x < *s {
                    break;
                }
                x -= *s;
            }
            if band == 0 {
                children += 1;
                continue;
            }
            let (lo, hi) = BANDS[band];
            let age = lo + ((u[1] * (hi - lo + 1) as f64) as u32).min(hi - lo);
            let sex = if u[2] < self.female_share { Sex::Female } else { Sex::Male };
            let region = pick_region(&self.region_weight, u[3]);
            let birth = now.0 as i32 - (age * 12 + (u[4] * 12.0) as u32) as i32;
            let mut np = NewPerson::new(birth, sex, RegionId(region as u8));
            np.traits.care_seeking = (0.3 + 0.4 * u[5]) as f32;
            np.traits.health_literacy = (0.3 + 0.4 * u[6]) as f32;
            let id = people.add_person(np);
            life.admit_arrival(people, id, now, [u[7], u[8], u[9], u[10]]);
            if (25..=54).contains(&age) {
                parents.push(id);
            }
            added += 1;
        }
        for j in 0..children {
            let mut g = ctx.rng(StreamKind::Population, j as u64, SALT_CHILD);
            let u: [f64; 4] = std::array::from_fn(|_| sample::uniform(&mut g));
            if parents.is_empty() {
                self.pending_children += 1;
                continue;
            }
            let parent = parents[((u[0] * parents.len() as f64) as usize).min(parents.len() - 1)];
            let age = (u[1] * 18.0) as u32;
            let sex = if u[2] < 0.49 { Sex::Female } else { Sex::Male };
            let birth = now.0 as i32 - (age * 12 + (u[3] * 12.0) as u32) as i32;
            let mut np = NewPerson::new(birth, sex, people.region[parent.idx()]);
            np.household = Some(people.household[parent.idx()]);
            np.traits.care_seeking = people.care_seeking[parent.idx()];
            np.traits.health_literacy = people.health_literacy[parent.idx()];
            let child = people.add_person(np);
            people.link_parent(parent, child);
            added += 1;
        }
        self.arrived += added as u64;
        ctx.sink.add("population.immigrants", added as f64);
        added
    }
}

fn pick_region(weights: &[f64], u: f64) -> usize {
    let total: f64 = weights.iter().sum();
    let mut x = u * total;
    for (r, w) in weights.iter().enumerate() {
        if x < *w {
            return r;
        }
        x -= *w;
    }
    weights.len().saturating_sub(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pick_region_follows_weights() {
        let w = [1.0, 3.0];
        assert_eq!(pick_region(&w, 0.1), 0);
        assert_eq!(pick_region(&w, 0.3), 1);
        assert_eq!(pick_region(&w, 0.999), 1);
    }
}
