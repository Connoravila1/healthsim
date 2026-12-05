//! Starting conditions from prior ACS surveys. A vintage enters only after its release.
use crate::config::PopParams;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::sync::OnceLock;

#[derive(Debug, Deserialize)]
pub(crate) struct StateProfile {
    state: String,
    year: i32,
    age_share: [f64; 18],
    male_share: [f64; 18],
    labor: [[f64; 8]; 2],
    schooling: [[f64; 5]; 3],
    wage: [f64; 5],
}

impl StateProfile {
    pub(crate) fn at(state: &str, first_year: i32) -> Option<&'static Self> {
        static PROFILES: OnceLock<BTreeMap<String, Vec<StateProfile>>> = OnceLock::new();
        let profiles = PROFILES.get_or_init(|| {
            let mut profiles = BTreeMap::<String, Vec<StateProfile>>::new();
            for line in include_str!("../../../data/population/acs_state_starts.jsonl").lines()
                .chain(include_str!("../../../data/population/acs_county_starts.jsonl").lines()) {
                let p: StateProfile = serde_json::from_str(line).expect("embedded ACS profile");
                profiles.entry(p.state.clone()).or_default().push(p);
            }
            profiles
        });
        profiles.get(state)?.iter().filter(|p| p.year + 2 <= first_year).max_by_key(|p| p.year)
    }

    pub(crate) fn apply(&self, cfg: &mut PopParams, first_year: i32) {
        // The March 2012 release of Census 2010 urban areas was unavailable at
        // the January 2010 origin. Census 2000 uses the contemporary definition.
        let census = if first_year >= 2013 { 2 } else { 1 };
        let row = include_str!("../../../data/population/state_rural.csv").lines()
            .skip(1).find(|line| line.split(',').next() == Some(self.state.as_str()))
            .expect("rural share for historical state");
        let rural: f64 = row.split(',').nth(census).unwrap().parse().unwrap();
        let classes = &mut cfg.region.classes;
        let urban_and_suburban = classes[0].share + classes[1].share;
        if urban_and_suburban > 0.0 {
            classes[0].share = (1.0 - rural) * classes[0].share / urban_and_suburban;
            classes[1].share = 1.0 - rural - classes[0].share;
            classes[2].share = rural;
        }
        cfg.age_share = self.age_share;
        cfg.male_share = self.male_share;
        self.apply_economy(cfg, first_year);
    }

    fn apply_economy(&self, cfg: &mut PopParams, first_year: i32) {
        cfg.labor.lfpr_male = self.labor[0];
        cfg.labor.lfpr_female = self.labor[1];
        cfg.money.education = self.schooling;
        // Move survey-year pay to the most recent December known at simulation start.
        let mut reference = None;
        let mut latest = None;
        for line in include_str!("../../../data/population/starting_wages.csv").lines().skip(1) {
            let mut fields = line.split(',');
            let year: i32 = fields.next().unwrap().parse().unwrap();
            let average: f64 = fields.next().unwrap().parse().unwrap();
            let december: f64 = fields.next().unwrap().parse().unwrap();
            if year == self.year { reference = Some(average); }
            if year < first_year { latest = Some(december); }
        }
        let index = latest.unwrap() / reference.unwrap();
        cfg.money.median_ft = self.wage.map(|w| w * index);
    }
}

/// Origin-vintage economic conditions by state in a national simulation. A household's
/// residence uses the same population draw as its Medicaid and individual-market rules.
#[derive(Clone, Debug)]
pub(crate) struct StateEconomies {
    first_year: i32,
    seeds: hs_core::rng::RunSeeds,
    parameters: Vec<(PopParams, &'static hs_core::household_inventory::OpeningHouseholds, f64)>,
}

impl StateEconomies {
    pub fn at(first_year: i32, seeds: hs_core::rng::RunSeeds, base: &PopParams) -> Option<Self> {
        let mut parameters = Vec::new();
        for state in hs_core::residence::states() {
            let profile = StateProfile::at(state.postal, first_year)?;
            let mut cfg = base.clone();
            profile.apply_economy(&mut cfg, first_year);
            cfg.age_share = profile.age_share;
            cfg.male_share = profile.male_share;
            let norm = crate::synth::unemployment_norm(&cfg);
            let roster = hs_core::household_inventory::at_origin(state.postal, first_year)?;
            parameters.push((cfg, roster, norm));
        }
        Some(Self { first_year, seeds, parameters })
    }

    pub fn for_residence(&self, home: hs_core::ids::HouseholdId) -> &PopParams {
        self.opening_market(home).0
    }

    pub fn opening_market(&self, home: hs_core::ids::HouseholdId) -> (&PopParams, &'static hs_core::household_inventory::OpeningHouseholds, f64) {
        let (cfg, roster, norm) = &self.parameters[hs_core::residence::state_index(&self.seeds, home, self.first_year)];
        (cfg, *roster, *norm)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn nationally_assigned_workers_use_their_own_states_origin_profile() {
        use hs_core::{ids::HouseholdId, params::ParamSet, rng::RunSeeds};
        let base = PopParams::from_params(&ParamSet::load_dir(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../params/population")).unwrap());
        let seeds = RunSeeds::new(7, "historical");
        assert!(StateEconomies::at(2009, seeds, &base).is_none());
        for year in [2010, 2017] {
            let economies = StateEconomies::at(year, seeds, &base).unwrap();
            for postal in ["CA", "MS"] {
                let home = (0..10000).map(HouseholdId).find(|&h|
                    hs_core::residence::states()[hs_core::residence::state_index(&seeds, h, year)].postal == postal).unwrap();
                let person = economies.for_residence(home);
                let mut fixed = base.clone();
                StateProfile::at(postal, year).unwrap().apply(&mut fixed, year);
                assert_eq!(person.money.education, fixed.money.education);
                assert_eq!(person.money.median_ft, fixed.money.median_ft);
                assert_eq!(person.labor.lfpr_female, fixed.labor.lfpr_female);
                assert_eq!(person.labor.lfpr_male, fixed.labor.lfpr_male);
                assert_eq!(person.age_share, fixed.age_share);
            }
        }
    }

    #[test]
    fn census_profiles_are_historical_and_normalized() {
        assert!(StateProfile::at("06019", 2009).is_none());
        let fresno = StateProfile::at("06019", 2010).unwrap();
        let kern = StateProfile::at("06029", 2010).unwrap();
        assert_ne!(fresno.wage, kern.wage);
        assert!([fresno, kern].iter().all(|p| (p.age_share.iter().sum::<f64>() - 1.0).abs() < 1e-10));
        assert!(StateProfile::at("KY", 2009).is_none());
        assert_eq!(StateProfile::at("KY", 2016).unwrap().year, 2008);
        for row in include_str!("../../../data/states/population_2010.csv").lines().skip(1) {
            let state = row.split_once(',').unwrap().0;
            for year in [2010, 2017] {
                let p = StateProfile::at(state, year).unwrap();
                assert_eq!(p.year, year-2);
                assert!((p.age_share.iter().sum::<f64>()-1.0).abs()<1e-10);
                assert!(p.wage.iter().all(|&w| w>0.0));
            }
        }
    }
}
