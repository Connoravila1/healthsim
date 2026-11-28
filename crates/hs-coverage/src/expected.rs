//! Expected cost: what an underwriter can predict about a person's annual medical spending.
//!
//! The composer may supply any [`ExpectedCostModel`] (one that knows the health model, say); the default
//! scales the population mean by `risk_score`, which the health crate maintains.

use crate::params_gen::CovParams;
use hs_core::ids::PersonId;
use hs_core::people::People;
use hs_core::units::Month;

/// Predicts annual medical spending and risk-class transitions for pricing and choice.
pub trait ExpectedCostModel: Send + Sync {
    /// Expected annual allowed spending in dollars, at the reference price level and plan generosity.
    fn annual_cost(&self, people: &People, person: PersonId, now: Month) -> f64;

    /// Dispersion of annual spending (log standard deviation); `None` uses the parameter default.
    fn sigma(&self, _people: &People, _person: PersonId) -> Option<f64> {
        None
    }

    /// Probability that the person is reclassified to `min_class` or worse within a year (for health-status insurance).
    fn reclassification_hazard(&self, people: &People, person: PersonId, min_class: u8, now: Month) -> f64;
}

/// The default: population mean times `risk_score`; reclassification hazard from age and distance to the trigger class.
#[derive(Clone, Debug)]
pub struct RiskScoreCost {
    /// Mean annual cost (dollars) of a person with risk score 1.0.
    pub mean: f64,
    /// Base annual reclassification hazard.
    pub hazard_base: f64,
    /// Added hazard per year of age over 30.
    pub hazard_age: f64,
    /// Added hazard per risk-class step the person is closer to the trigger.
    pub hazard_class: f64,
}

impl RiskScoreCost {
    /// Resolve from parameters.
    pub fn from_params(p: &CovParams) -> RiskScoreCost {
        RiskScoreCost {
            mean: p.cost_mean_annual_dollars,
            hazard_base: p.status_hazard_base,
            hazard_age: p.status_hazard_age_slope,
            hazard_class: p.status_hazard_class_slope,
        }
    }
}

impl ExpectedCostModel for RiskScoreCost {
    fn annual_cost(&self, people: &People, person: PersonId, _now: Month) -> f64 {
        self.mean * (people.risk_score[person.idx()] as f64).max(0.01)
    }

    fn reclassification_hazard(&self, people: &People, person: PersonId, min_class: u8, now: Month) -> f64 {
        let i = person.idx();
        let class = people.risk_class[i];
        if class >= min_class {
            return 0.0;
        }
        let age = people.age_years(person, now) as f64;
        let gap = (min_class - class) as f64;
        let closeness = (10.0 - gap).max(0.0);
        (self.hazard_base + self.hazard_age * (age - 30.0).max(0.0) + self.hazard_class * closeness / 10.0).clamp(0.0, 0.9)
    }
}

/// Wraps a plain function pointer as an expected-cost model (reclassification hazard from the default rule).
#[derive(Clone)]
pub struct ExpectedCostFn {
    /// Cost function: dollars of expected annual spending.
    pub cost: fn(&People, PersonId, Month) -> f64,
    /// Rule for reclassification hazard.
    pub fallback: RiskScoreCost,
}

impl ExpectedCostModel for ExpectedCostFn {
    fn annual_cost(&self, people: &People, person: PersonId, now: Month) -> f64 {
        (self.cost)(people, person, now)
    }
    fn reclassification_hazard(&self, people: &People, person: PersonId, min_class: u8, now: Month) -> f64 {
        self.fallback.reclassification_hazard(people, person, min_class, now)
    }
}
