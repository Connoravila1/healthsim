//! Historical Medicaid eligibility. State-specific markets share residence across households
//! and providers. National scenarios use address weights from the available opening ACS or earlier Census counts. The policy
//! clock changes eligibility; the household keeps its assignment as the law changes.

use crate::util::{salt, u01};
use hs_core::ids::HouseholdId;
use hs_core::rng::{RunSeeds, StreamKind};
use hs_core::units::Month;
use std::collections::BTreeMap;
use std::sync::OnceLock;

#[derive(Clone, Copy, Default)]
pub(crate) struct Limits {
    pub child: f64,
    pub parent: f64,
    pub childless: f64,
    /// Local demonstration limit for nonpregnant adults without dependent children.
    pub demonstration_childless: f64,
    pub demonstration_parent: f64,
    pub maternity: f64,
    pub postpartum_months: u32,
}

struct State {
    postal: &'static str,
    population: [u32; 3],
    counties: Vec<County>,
    expansion: Option<i32>,
    first_procedural_month: i32,
    limits: Vec<(i32, Limits)>,
}

struct County {
    fips: &'static str,
    cumulative: [u32; 3],
    waivers: Vec<AdultWaiver>,
}

struct AdultWaiver {
    start: i32,
    end: i32,
    known_by_year: i32,
    limit: f64,
    childless_only: bool,
}

fn month_index(date: &str) -> i32 {
    let year: i32 = date[..4].parse().unwrap();
    let month: i32 = date[5..7].parse().unwrap();
    year * 12 + month - 1
}

fn states() -> &'static [State] {
    static STATES: OnceLock<Vec<State>> = OnceLock::new();
    STATES.get_or_init(|| {
        let mut states: Vec<_> = hs_core::residence::states().iter().map(|s|
            State { postal: s.postal, population: s.counts, counties: vec![], expansion: None, first_procedural_month: 0, limits: vec![] }
        ).collect();
        let ids: BTreeMap<_, _> = states.iter().enumerate().map(|(i, s)| (s.postal, i)).collect();
        for row in include_str!("../../../data/states/county_markets.csv").lines().skip(1) {
            let mut fields = row.split(',');
            let state = &mut states[ids[fields.next().unwrap()]];
            let fips = fields.next().unwrap();
            let count_2010: u32 = fields.nth(1).unwrap().parse().unwrap();
            let count_2008: u32 = fields.next().unwrap().parse().unwrap();
            let count_2000: u32 = fields.next().unwrap().parse().unwrap();
            let counts = [count_2000, count_2008, count_2010];
            let prior = state.counties.last().map_or([0; 3], |c| c.cumulative);
            let cumulative = std::array::from_fn(|i| counts[i] + prior[i]);
            assert!(cumulative.iter().zip(state.population).all(|(&n, total)| n <= total));
            state.counties.push(County { fips, cumulative, waivers: vec![] });
        }
        for row in include_str!("../../../data/states/county_adult_waivers.csv").lines().skip(1) {
            let mut fields = row.split(',');
            let fips = fields.next().unwrap();
            let county = states.iter_mut().flat_map(|s| &mut s.counties).find(|c| c.fips == fips).unwrap();
            county.waivers.push(AdultWaiver {
                start: month_index(fields.next().unwrap()), end: month_index(fields.next().unwrap()),
                known_by_year: fields.next().unwrap().parse().unwrap(), limit: fields.next().unwrap().parse().unwrap(),
                childless_only: fields.next().unwrap().parse().unwrap(),
            });
        }
        for row in include_str!("../../../data/states/unwinding_2023.csv").lines().skip(1) {
            let (postal, month) = row.split_once(',').unwrap();
            states[ids[postal]].first_procedural_month = 2023 * 12 + month.parse::<i32>().unwrap() - 1;
        }
        let mut events = vec![Vec::new(); states.len()];
        // Only the first four columns are codes, dates or numbers. The trailing
        // free-text source notes can contain quoted commas.
        for line in include_str!("../../../data/states/policy_events.csv").lines().skip(1) {
            let mut fields = line.splitn(5, ',');
            let (postal, date, rule, value) = (fields.next().unwrap(), fields.next().unwrap(), fields.next().unwrap(), fields.next().unwrap());
            if !matches!(rule, "medicaid_expansion" | "chip_child_fpl" | "medicaid_parent_fpl" | "medicaid_childless_adult_fpl" | "medicaid_pregnancy_fpl" | "medicaid_postpartum_months") {
                continue;
            }
            let i = ids[postal];
            let month = month_index(date);
            if rule == "medicaid_expansion" {
                if value == "1" { states[i].expansion = Some(month); }
            } else {
                events[i].push((month, rule, value.parse::<u16>().unwrap()));
            }
        }
        for (state, changes) in states.iter_mut().zip(events) {
            let mut timeline = BTreeMap::<i32, Vec<_>>::new();
            for (mut month, rule, pct) in changes {
                // Some January survey snapshots list the upcoming 138% expansion
                // threshold before implementation (e.g. Michigan, April 2014).
                if matches!(rule, "medicaid_parent_fpl" | "medicaid_childless_adult_fpl") && pct == 138 && month >= 2014 * 12
                    && let Some(start) = state.expansion
                {
                    month = month.max(start);
                }
                timeline.entry(month).or_default().push((rule, pct));
            }
            let mut limits = Limits::default();
            for (month, changes) in timeline {
                for (rule, pct) in changes {
                    let limit = f64::from(pct) / 100.0;
                    match rule {
                        "chip_child_fpl" => limits.child = limit,
                        "medicaid_parent_fpl" => limits.parent = limit,
                        "medicaid_pregnancy_fpl" => limits.maternity = limit,
                        "medicaid_postpartum_months" => limits.postpartum_months = u32::from(pct),
                        "medicaid_childless_adult_fpl" => limits.childless = limit,
                        _ => unreachable!(),
                    }
                }
                state.limits.push((month, limits));
            }
        }
        states
    })
}

/// Continuous eligibility after a completed determination under a state demonstration.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RenewalWaiver { Oregon, Washington }

#[derive(Clone, Copy)]
pub(crate) struct History {
    first: i32,
    last: i32,
    seeds: RunSeeds,
    fixed_state: Option<&'static State>,
    fixed_county: Option<&'static County>,
    without_expansion: bool,
    pub current: Month,
}

impl History {
    pub fn new(first: i32, last: i32, seeds: RunSeeds) -> Self { Self { first, last, seeds, fixed_state: None, fixed_county: None, without_expansion: false, current: Month::ZERO } }

    pub fn with_market(mut self, postal: Option<&str>, without_expansion: bool) -> Self {
        self.fixed_state = postal.map(|code| states().iter().find(|s| s.postal == code).expect("validated state"));
        self.fixed_county = None;
        self.without_expansion = without_expansion;
        self
    }

    pub fn with_county(mut self, fips: Option<&str>) -> Self {
        self.fixed_county = fips.map(|code| self.fixed_state.expect("validated county state").counties.iter()
            .find(|c| c.fips == code).expect("validated county"));
        self
    }

    pub(crate) fn set_last_year(&mut self, last: i32) {
        self.last = last;
    }

    fn month(self, now: Month) -> i32 {
        (self.first * 12 + now.0 as i32).min(self.last * 12 + 11)
    }

    pub fn magi_in_force(self, now: Month) -> bool { self.month(now) >= 2014 * 12 }

    pub fn resident_market(self, household: HouseholdId) -> (&'static str, i32) {
        (self.postal(household), self.month(self.current) / 12)
    }

    /// Residence weights for a quote reported at a reference age without a named household.
    pub fn rating_markets(self) -> impl Iterator<Item = ((&'static str, i32), u32)> {
        let year = self.month(self.current) / 12;
        states().iter().filter(move |s| self.fixed_state.is_none_or(|fixed| fixed.postal == s.postal))
            .map(move |s| ((s.postal, year), s.population[hs_core::residence::vintage(self.first)]))
    }

    fn state(self, h: HouseholdId) -> &'static State {
        if let Some(state) = self.fixed_state { return state; }
        &states()[hs_core::residence::state_index(&self.seeds, h, self.first)]
    }

    pub fn postal(self, household: HouseholdId) -> &'static str {
        self.state(household).postal
    }

    pub fn renewal_waiver(self, residence: HouseholdId, now: Month) -> Option<RenewalWaiver> {
        let effective = self.month(now);
        if effective < 2023 * 12 + 5 { return None; }
        match self.postal(residence) {
            "OR" if effective >= 2023 * 12 + 6 => Some(RenewalWaiver::Oregon),
            "WA" => Some(RenewalWaiver::Washington),
            _ => None,
        }
    }

    /// July implementation recognized April–June approvals. Use the calendar date,
    /// including in forecasts which hold the last known policy vintage constant.
    pub fn oregon_waiver_rollout(self, residence: HouseholdId) -> Option<Month> {
        if self.first > 2023 || self.last < 2023 || self.postal(residence) != "OR" { return None; }
        Some(Month(((2023 - self.first) * 12 + 6) as u32))
    }

    /// Temporary coverage for incumbents spans April 2023 through June 2024.
    pub fn bridge_incumbent(self, residence: HouseholdId, enrolled: Month, now: Month) -> bool {
        let first = 2023 * 12 + 3;
        (first..2024 * 12 + 6).contains(&(self.first * 12 + now.0 as i32))
            && self.month(now) >= first && self.first * 12 + (enrolled.0 as i32) < first && self.postal(residence) == "OR"
    }

    /// Marketplace eligibility uses the guideline published before the annual enrollment
    /// period. Respect the scenario's last known policy year when looking up historical law.
    pub fn exchange_guideline(self, household: HouseholdId, now: Month, size: usize) -> Option<f64> {
        self.guideline(household, self.first + (now.0 / 12) as i32 - 1, size)
    }

    /// The benefit month selects the published poverty schedule for ordinary MAGI Medicaid.
    pub fn magi_guideline(self, household: HouseholdId, now: Month, size: usize) -> Option<f64> {
        let year = self.first + (now.0 / 12) as i32;
        let effective_month = match self.postal(household) {
            "CA" if year == 2014 => 3,
            "CA" if year >= 2015 => 0,
            "OR" if year >= 2017 => 2,
            "WA" if year >= 2014 => 3,
            _ => return None,
        };
        self.guideline(household, year - i32::from(now.month_of_year() < effective_month), size)
    }

    fn guideline(self, household: HouseholdId, year: i32, size: usize) -> Option<f64> {
        if year > self.last { return None; }
        type Areas = BTreeMap<(i32, &'static str), [u32; 9]>;
        static GUIDELINES: OnceLock<Areas> = OnceLock::new();
        let areas = GUIDELINES.get_or_init(|| {
            include_str!("../../../data/states/poverty_guidelines.csv").lines().skip(1).map(|line| {
                let mut fields = line.split(',');
                let year = fields.next().unwrap().parse().unwrap();
                let area = fields.next().unwrap();
                let amounts = std::array::from_fn(|_| fields.next().unwrap().parse().unwrap());
                ((year, area), amounts)
            }).collect()
        });
        let area = match self.postal(household) { "AK" => "ak", "HI" => "hi", _ => "us" };
        let amounts = areas.get(&(year, area))?;
        let base = amounts[size.clamp(1, 8) - 1];
        Some(f64::from(base) + size.saturating_sub(8) as f64 * f64::from(amounts[8]))
    }

    pub fn limits(self, h: HouseholdId, now: Month) -> (Limits, bool) {
        let state = self.state(h);
        let month = self.month(now);
        let end = state.limits.partition_point(|(date, _)| *date <= month);
        let mut limits = state.limits[end - 1].1;
        let expanded = state.expansion.is_some_and(|d| d <= month);
        if self.without_expansion && expanded {
            let before = state.limits.partition_point(|(date, _)| *date < state.expansion.unwrap());
            let prior = state.limits[before - 1].1;
            limits.parent = prior.parent;
            limits.childless = prior.childless;
        }
        // Calendar sunsets known at the forecast origin still occur on the expansion-off path.
        let calendar = self.first * 12 + now.0 as i32;
        if !state.counties.is_empty() {
            let county = self.fixed_county.or_else(|| {
                let draw = u01(&self.seeds, StreamKind::Population, h.raw(), 0, salt::COUNTY_RESIDENCE);
                let v = if self.first == 2011 { 1 } else { hs_core::residence::vintage(self.first) };
                let resident = (draw * f64::from(state.population[v])) as u32;
                state.counties.get(state.counties.partition_point(|c| c.cumulative[v] <= resident))
            });
            if let Some(rule) = county.and_then(|c| c.waivers.iter()
                .filter(|r| r.known_by_year <= self.last && (r.start..r.end).contains(&calendar))
                .max_by_key(|r| r.start)) {
                limits.demonstration_childless = rule.limit;
                if !rule.childless_only { limits.demonstration_parent = rule.limit; }
            }
        }
        (limits, expanded && !self.without_expansion)
    }

    /// Announced timing for the first adverse eligibility decision, in months
    /// from cohort initiation to the first month without benefits.
    pub fn unwind_notice_months(self, residence: HouseholdId, start: Month) -> Option<u32> {
        if self.month(start) != 2023 * 12 + 3 { return None; }
        match self.postal(residence) {
            "OR" => Some(3),
            "WA" => Some(1),
            _ => None,
        }
    }

    /// The February 2023 state plans delayed paperwork-based closures beyond the
    /// federal floor. Other eligibility determinations could take effect in April.
    pub fn procedural_delay(self, h: HouseholdId, start: Month) -> u32 {
        if self.month(start) != 2023 * 12 + 3 { return 0; }
        (self.state(h).first_procedural_month - (2023 * 12 + 3)) as u32
    }

    pub fn count(self, now: Month) -> usize {
        if self.without_expansion { return 0; }
        states().iter().filter(|s| s.expansion.is_some_and(|d| d <= self.month(now))).count()
    }

    // Fixed comparison groups used by the ACS targets, including in pre-reform years.
    pub fn early_vs_non(self, h: HouseholdId) -> Option<bool> {
        match self.state(h).expansion {
            Some(d) if d == 2014 * 12 => Some(true),
            Some(d) if d < 2020 * 12 => None,
            _ => Some(false),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn household(h: History, postal: &str) -> HouseholdId {
        (0..100_000).map(HouseholdId).find(|&id| h.state(id).postal == postal).unwrap()
    }

    #[test]
    fn county_demonstration_precedes_statewide_expansion_and_expires_on_both_paths() {
        let base = History::new(2010, 2019, RunSeeds::new(17, "aca"));
        let il = base.with_market(Some("IL"), false);
        let mo = base.with_market(Some("MO"), false);
        let within = |id| il.limits(id, Month(37)).0.demonstration_childless > 0.0;
        let cook = (0..1000).map(HouseholdId).find(|&id| within(id)).unwrap();
        let other = (0..1000).map(HouseholdId).find(|&id| !within(id)).unwrap();
        for no_expansion in [false, true] {
            let market = base.with_market(Some("IL"), no_expansion);
            assert_eq!(market.limits(cook, Month(36)).0.demonstration_childless, 0.0);
            for month in 37..48 {
                let (limits, statewide) = market.limits(cook, Month(month));
                assert_eq!(limits.demonstration_childless, 1.33);
                assert_eq!(limits.childless, 0.0);
                assert!(!statewide);
                assert_eq!(market.limits(other, Month(month)).0.demonstration_childless, 0.0);
                assert_eq!(mo.limits(cook, Month(month)).0.demonstration_childless, 0.0);
            }
            assert_eq!(market.limits(cook, Month(48)).0.demonstration_childless, 0.0);
            assert_eq!(market.limits(cook, Month(48)).1, !no_expansion);
        }
        let mut frozen = il;
        frozen.set_last_year(2011);
        assert_eq!(frozen.limits(cook, Month(37)).0.demonstration_childless, 0.0);
        frozen.set_last_year(2013);
        assert_eq!(frozen.limits(cook, Month(48)).0.demonstration_childless, 0.0);
    }

    #[test]
    fn county_markets_follow_their_own_rules_and_respect_the_forecast_vintage() {
        let ca = History::new(2010, 2019, RunSeeds::new(17, "aca")).with_market(Some("CA"), true);
        let kern = ca.with_county(Some("06029"));
        let fresno = ca.with_county(Some("06019"));
        for id in [HouseholdId(0), HouseholdId(100)] {
            for (month, expected) in [(17, 0.0), (18, 1.0), (37, 1.0), (38, 1.33), (47, 1.33), (48, 0.0)] {
                let (rules, statewide) = kern.limits(id, Month(month));
                assert_eq!((rules.demonstration_childless, rules.demonstration_parent), (expected, expected));
                assert!(!statewide);
                assert_eq!(fresno.limits(id, Month(month)).0.demonstration_childless, 0.0);
            }
            let mut vintage = kern;
            vintage.set_last_year(2012);
            assert_eq!(vintage.limits(id, Month(38)).0.demonstration_childless, 1.0);
            assert_eq!(vintage.limits(id, Month(48)).0.demonstration_childless, 0.0);
        }
    }

    #[test]
    fn state_market_applies_the_same_law_to_residents_and_preserves_other_eligibility_rules() {
        let base = History::new(2010, 2019, RunSeeds::new(17, "aca"));
        let market = base.with_market(Some("KY"), false);
        let control = base.with_market(Some("KY"), true);
        for id in [HouseholdId(0), HouseholdId(901)] {
            let (before, _) = market.limits(id, Month(47));
            let (after, expanded) = market.limits(id, Month(48));
            let (withheld, control_expanded) = control.limits(id, Month(48));
            assert!(expanded && !control_expanded);
            assert_eq!(after.childless, 1.38);
            assert_eq!(withheld.childless, before.childless);
            assert_eq!(withheld.child, after.child);
        }
    }

    #[test]
    fn unwind_waivers_follow_residence_enrollment_date_and_the_known_policy_vintage() {
        let id = HouseholdId(1);
        let history = History::new(2023, 2024, RunSeeds::new(17, "waiver"));
        let or = history.with_market(Some("OR"), false);
        let wa = history.with_market(Some("WA"), false);
        assert!(or.bridge_incumbent(id, Month(1), Month(3)));
        assert!(!or.bridge_incumbent(id, Month(3), Month(3)));
        assert!(!or.bridge_incumbent(id, Month(1), Month(18)));
        assert!(!wa.bridge_incumbent(id, Month(1), Month(3)));
        assert_eq!(or.renewal_waiver(id, Month(5)), None);
        assert_eq!(wa.renewal_waiver(id, Month(5)), Some(RenewalWaiver::Washington));
        assert_eq!(or.renewal_waiver(id, Month(6)), Some(RenewalWaiver::Oregon));
        assert_eq!(or.magi_guideline(id, Month(3), 1), Some(14_580.0));
        let mut earlier = or;
        earlier.set_last_year(2022);
        assert!(!earlier.bridge_incumbent(id, Month(1), Month(3)));
        assert_eq!(earlier.renewal_waiver(id, Month(6)), None);
    }

    #[test]
    fn marketplace_plan_year_uses_the_preceding_guideline_and_household_residence() {
        let base = History::new(2017, 2018, RunSeeds::new(17, "market"));
        let id = HouseholdId(0);
        let us = base.with_market(Some("OH"), false);
        assert_eq!(us.exchange_guideline(id, Month(11), 1), Some(11_880.0));
        assert_eq!(us.exchange_guideline(id, Month(11), 8), Some(40_890.0));
        assert_eq!(us.exchange_guideline(id, Month(11), 9), Some(45_050.0));
        assert_eq!(us.exchange_guideline(id, Month(12), 1), Some(12_060.0));
        assert_eq!(base.with_market(Some("AK"), false).exchange_guideline(id, Month(12), 1), Some(15_060.0));
        assert_eq!(base.with_market(Some("HI"), false).exchange_guideline(id, Month(12), 1), Some(13_860.0));
        assert_eq!(us.exchange_guideline(id, Month(36), 1), None);
    }

    #[test]
    fn dates_and_comparison_groups_do_not_anticipate_later_expansions() {
        let h = History::new(2010, 2019, RunSeeds::new(17, "aca"));
        assert_eq!(states().len(), 51);
        assert_eq!(states().iter().map(|s| s.population[2]).sum::<u32>(), 308745538);
        assert_eq!(h.count(Month(47)), 0);
        assert_eq!(h.count(Month(48)), 25);
        let mi = household(h, "MI");
        assert_eq!(h.limits(mi, Month(50)).0.childless, 0.0);
        assert!(!h.limits(mi, Month(50)).1);
        assert!(h.limits(mi, Month(51)).1);
        assert_eq!(h.limits(mi, Month(51)).0.childless, 1.38);
        assert_eq!(h.early_vs_non(mi), None);
        assert_eq!(h.early_vs_non(household(h, "CA")), Some(true));
        assert_eq!(h.early_vs_non(household(h, "TX")), Some(false));
        let freeze = History::new(2010, 2013, RunSeeds::new(17, "control"));
        assert_eq!(freeze.state(mi).postal, "MI");
        assert_eq!(freeze.count(Month(119)), 0);
        assert_eq!(freeze.limits(mi, Month(119)).0.parent, 0.64);
        assert_eq!(h.limits(household(h, "WI"), Month(48)).0.childless, 1.0);
    }
}
