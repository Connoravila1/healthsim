//! Expected resource use, in dollars at national average prices, used to rank
//! people by expected cost (`risk_score`, `risk_class`) and to price insurance.
//! It is a *proxy*: the health crate does not know market prices.

use crate::common::*;
use crate::curves::{Loader, SexCurve};
use crate::params::Params;
use crate::state::PersonHealth;

/// Cost parameters.
#[derive(Clone, Debug)]
pub struct CostParams {
    /// Mean annual spending of a person with no condition modelled here, by age and sex (USD).
    pub healthy: SexCurve,
    /// Annual cost of a pregnancy and delivery (USD), spread over the pregnancy months.
    pub pregnancy: f32,
    /// Annual cost of long-term care by dependency level (USD).
    pub ltc: [f32; 3],
    /// Annual expected cost of acute events as a multiple of `healthy` per unit frailty.
    pub frailty_mult: f32,
    /// Annual cost (USD) of the recurring care of the work-limiting disability state.
    pub disability: f32,
}

impl CostParams {
    /// Load.
    pub fn load(ld: &Loader) -> Self {
        CostParams {
            healthy: ld.sex_curve("health.costs.healthy_baseline_usd", 1.0),
            pregnancy: ld.f("health.costs.pregnancy_usd"),
            ltc: std::array::from_fn(|i| ld.f(&format!("health.costs.long_term_care_usd.l{}", i + 1))),
            frailty_mult: ld.f("health.costs.frailty_multiplier"),
            disability: ld.f("health.costs.disability_state_usd"),
        }
    }
}

impl Params {
    /// Expected annual cost (USD) of this person given their conditions.
    pub fn expected_cost(&self, who: &Who, ph: &PersonHealth) -> f32 {
        let mut c = self.costs.healthy.at(who.age, who.female) * (1.0 + self.costs.frailty_mult * ph.frailty);
        for cp in &self.chron {
            let s = &ph.c[cp.spec().cond.idx()];
            if s.has() {
                c += self.chronic_cost(cp, s, ph);
            }
        }
        for i in 0..5 {
            let cnd = Cond::cancer(i);
            let s = &ph.c[cnd.idx()];
            if s.has() {
                c += self.cancer.cost(cnd, s) * ph.cost_mult;
            }
        }
        if ph.preg_month > 0 {
            c += self.costs.pregnancy;
        }
        if ph.ltc_level > 0 {
            c += self.costs.ltc[ph.ltc_level as usize - 1];
        }
        if who.limited {
            c += self.costs.disability / (1.0 + self.disability.overlap * ph.serious_burden() as f32);
        }
        c
    }
}
