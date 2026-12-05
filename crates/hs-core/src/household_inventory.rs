//! Household composition in ACS public-use files released before a historical simulation.
use std::collections::BTreeMap;
use std::sync::OnceLock;

/// A weighted distribution of co-resident households and individual group-quarters residents.
#[derive(Debug)]
pub struct OpeningHouseholds {
    survey_year: i32,
    households: u32,
    group_residents: u32,
    private: Vec<&'static [u8]>,
    group: Vec<&'static [u8]>,
}

impl OpeningHouseholds {
    /// Number of occupied households plus individually represented group-quarters residents.
    pub fn addresses(&self) -> u32 { self.households + self.group_residents }

    /// Draw a complete roster. Each person has age, sex/relationship, and subfamily membership.
    pub fn sample(&self, setting_draw: f64, household_draw: f64) -> &'static [u8] {
        let pool = if setting_draw * f64::from(self.addresses()) < f64::from(self.households) {
            &self.private
        } else {
            &self.group
        };
        pool[(household_draw * pool.len() as f64) as usize]
    }
}

/// Latest one-year survey released before the January opening for this state or county.
pub fn at_origin(market: &str, first_year: i32) -> Option<&'static OpeningHouseholds> {
    type Inventories = BTreeMap<&'static str, Vec<OpeningHouseholds>>;
    static MARKETS: OnceLock<Inventories> = OnceLock::new();
    let markets = MARKETS.get_or_init(|| {
        let bytes = include_bytes!("../../../data/population/acs_opening_households.bin");
        let mut inventories = Inventories::new();
        for line in include_str!("../../../data/population/acs_opening_households.csv").lines().skip(1) {
            let mut fields = line.split(',');
            let market = fields.next().unwrap();
            let survey_year = fields.next().unwrap().parse().unwrap();
            let households = fields.next().unwrap().parse().unwrap();
            let group_residents = fields.next().unwrap().parse().unwrap();
            let private_draws: usize = fields.next().unwrap().parse().unwrap();
            let group_draws: usize = fields.next().unwrap().parse().unwrap();
            let start: usize = fields.next().unwrap().parse().unwrap();
            let length: usize = fields.next().unwrap().parse().unwrap();
            let mut block = &bytes[start..start + length];
            let mut samples = Vec::with_capacity(private_draws + group_draws);
            while let Some((&size, rest)) = block.split_first() {
                assert!(size > 0);
                let (roster, next) = rest.split_at(3 * usize::from(size));
                samples.push(roster);
                block = next;
            }
            assert_eq!(samples.len(), private_draws + group_draws);
            let group = samples.split_off(private_draws);
            assert!(households > 0 && !samples.is_empty());
            assert_eq!(group_residents > 0, !group.is_empty());
            inventories.entry(market).or_default().push(OpeningHouseholds {
                survey_year, households, group_residents, private: samples, group,
            });
        }
        inventories
    });
    markets.get(market)?.iter().filter(|p| p.survey_year + 2 <= first_year).max_by_key(|p| p.survey_year)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_opening_has_only_vintage_available_rosters_and_valid_residents() {
        assert!(at_origin("CA", 2009).is_none());
        assert_eq!(at_origin("CA", 2016).unwrap().survey_year, 2008);
        assert_eq!(at_origin("CA", 2017).unwrap().survey_year, 2015);
        assert_ne!(at_origin("06019", 2010).unwrap().addresses(), at_origin("06029", 2010).unwrap().addresses());
        for line in include_str!("../../../data/population/acs_opening_households.csv").lines().skip(1) {
            let mut columns = line.split(',');
            let market = columns.next().unwrap();
            let year: i32 = columns.next().unwrap().parse().unwrap();
            let roster = at_origin(market, year+2).unwrap();
            assert_eq!(roster.private.len(), 2048);
            assert!(roster.private.iter().all(|r| r[1] % 32 == 0 && r.chunks_exact(3).all(|m| m[1] % 32 < 16)));
            assert!(roster.group.iter().all(|r| r.len() == 3 && matches!(r[1] % 32, 16 | 17)));
        }
    }
}
