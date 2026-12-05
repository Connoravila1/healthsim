//! State residence shared by historical household synthesis, policy and measurement.
use crate::ids::HouseholdId;
use crate::rng::{RunSeeds, StreamKind, first_uniform};
use std::sync::OnceLock;

/// Census vintages available on January 1. State apportionment counts came out
/// in December 2010. The county release followed in March 2011.
pub fn vintage(origin_year: i32) -> usize {
    match origin_year { ..=2009 => 0, 2010 => 1, _ => 2 }
}

/// State resident counts in the 2000 census, July 2008 estimate and 2010 census.
pub struct StatePopulation {
    /// State postal abbreviation.
    pub postal: &'static str,
    /// Resident counts in date order.
    pub counts: [u32; 3],
    cumulative: [u32; 3],
    address_weights: [u32; 2],
}

/// All 50 states and DC in Census FIPS order.
pub fn states() -> &'static [StatePopulation] {
    static STATES: OnceLock<Vec<StatePopulation>> = OnceLock::new();
    STATES.get_or_init(|| {
        let earlier = include_str!("../../../data/states/population_before_2010.csv").lines().skip(1);
        let later = include_str!("../../../data/states/population_2010.csv").lines().skip(1);
        assert_eq!(earlier.clone().count(), later.clone().count());
        let mut cumulative = [0; 3];
        let mut addresses = [0; 2];
        earlier.zip(later).map(|(past, present)| {
            let mut fields = past.split(',');
            let (postal, census_2010) = present.split_once(',').unwrap();
            assert_eq!(fields.next(), Some(postal));
            let counts = [fields.next().unwrap().parse().unwrap(), fields.next().unwrap().parse().unwrap(), census_2010.parse().unwrap()];
            for (sum, n) in cumulative.iter_mut().zip(counts) { *sum += n; }
            for (v, origin) in [2010, 2017].into_iter().enumerate() {
                addresses[v] += crate::household_inventory::at_origin(postal, origin).expect("state household weights").addresses();
            }
            StatePopulation { postal, counts, cumulative, address_weights: addresses }
        }).collect()
    })
}

/// Draw a new address with opening household weights when whole-household rosters are available.
pub fn state_index(seeds: &RunSeeds, household: HouseholdId, origin_year: i32) -> usize {
    let states = states();
    let v = vintage(origin_year);
    let kind = StreamKind::Population;
    let draw = first_uniform(seeds.seed_for(kind), kind, household.raw(), 0, 0x119);
    let cumulative = |s: &StatePopulation| match origin_year {
        ..=2009 => s.cumulative[v],
        2010..=2016 => s.address_weights[0],
        _ => s.address_weights[1],
    };
    let address = (draw * f64::from(cumulative(states.last().unwrap()))) as u32;
    states.partition_point(|s| cumulative(s) <= address)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn origin_weights_reconcile_to_the_published_resident_totals() {
        assert_eq!(states().len(), 51);
        assert_eq!(states().last().unwrap().cumulative, [281421906, 304059724, 308745538]);
        assert_eq!([vintage(2007), vintage(2010), vintage(2011)], [0, 1, 2]);
    }
}
