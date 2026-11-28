//! Read-side and programme API of [`HealthSystem`].

use crate::common::*;
use crate::prevention::Intervention;
use crate::state::{fl, stage_label};
use crate::system::HealthSystem;
use hs_core::care::{CareNeed, ConditionCode};
use hs_core::ctx::Ctx;
use hs_core::ids::PersonId;
use hs_core::people::People;

/// One active condition of a person.
#[derive(Clone, Debug, PartialEq)]
pub struct ConditionSummary {
    /// Which condition.
    pub cond: Cond,
    /// Stage (meaning depends on the condition).
    pub stage: u8,
    /// Human-readable stage.
    pub stage_label: &'static str,
    /// Diagnosed.
    pub diagnosed: bool,
    /// Under control (chronic conditions) or in remission.
    pub controlled: bool,
    /// Months since onset (saturating).
    pub months: u16,
}

/// Display name of a condition or episode code.
pub fn condition_name(c: ConditionCode) -> String {
    if c.0 == 0 {
        return "preventive care".to_string();
    }
    if let Some(cond) = Cond::from_code(c) {
        return cond.name().to_string();
    }
    if let Some(i) = Intervention::from_code(c) {
        return format!("prevention programme ({})", i.key().replace('_', " "));
    }
    match c.0 {
        139 => return "care of the work-limiting disability".to_string(),
        140 => return "dental care (preventive)".to_string(),
        141 => return "dental care (basic)".to_string(),
        142 => return "dental care (major)".to_string(),
        143 => return "skilled nursing stay".to_string(),
        144 => return "home health care".to_string(),
        145 => return "hospice care".to_string(),
        _ => {}
    }
    format!("episode {}", c.0)
}

impl HealthSystem {
    fn ph(&self, p: PersonId) -> Option<&crate::state::PersonHealth> {
        self.store.get(p.idx())
    }

    /// The person's active conditions.
    pub fn conditions(&self, p: PersonId) -> Vec<ConditionSummary> {
        let Some(ph) = self.ph(p) else { return Vec::new() };
        (0..NC)
            .filter_map(|i| {
                let s = ph.c[i];
                if !s.has() {
                    return None;
                }
                let cond = Cond::ALL[i];
                Some(ConditionSummary {
                    cond,
                    stage: s.stage,
                    stage_label: stage_label(cond, s.stage),
                    diagnosed: s.dx(),
                    controlled: s.flag(fl::CTRL),
                    months: s.months,
                })
            })
            .collect()
    }

    /// Expected annual cost (USD, national average prices) of the person's current state.
    pub fn expected_annual_cost(&self, p: PersonId) -> f32 {
        self.ph(p).map_or(0.0, |ph| ph.cost_exp)
    }

    /// Fraction of normal work the person can do this month (`0..=1`).
    pub fn work_capacity(&self, p: PersonId) -> f32 {
        self.ph(p).map_or(1.0, |ph| ph.work_cap)
    }

    /// The prevention score (`0..=1`).
    pub fn prevention_score(&self, p: PersonId) -> f32 {
        self.ph(p).map_or(0.0, |ph| ph.prevention)
    }

    /// Frailty (`0..=1`).
    pub fn frailty(&self, p: PersonId) -> f32 {
        self.ph(p).map_or(0.0, |ph| ph.frailty)
    }

    /// Dependency level for long-term care (0 none, 1..=3).
    pub fn ltc_level(&self, p: PersonId) -> u8 {
        self.ph(p).map_or(0, |ph| ph.ltc_level)
    }

    /// Months of informal (family) long-term care the person has received.
    pub fn informal_care_months(&self, p: PersonId) -> u32 {
        self.ph(p).map_or(0, |ph| ph.informal_months as u32)
    }

    /// Whether the person has the condition.
    pub fn has_condition(&self, p: PersonId, c: Cond) -> bool {
        self.ph(p).is_some_and(|ph| ph.c[c.idx()].has())
    }

    /// Offer a prevention programme to a living person. Returns the care need that the payer
    /// must include in the month's `resolve` call (the effect is applied from its result in
    /// `apply_results`); `None` for a dead or unknown person.
    pub fn offer_prevention(&mut self, ctx: &Ctx, people: &People, p: PersonId, i: Intervention) -> Option<CareNeed> {
        let idx = p.idx();
        if idx >= self.store.len() || !people.alive[idx] {
            return None;
        }
        let month = ctx.month;
        let ph = &mut self.store[idx];
        Some(self.prm.program_need(ph, p, month, i))
    }
}

impl HealthSystem {
    /// The detailed state of a person (for reports and tests).
    pub fn person_state(&self, p: PersonId) -> Option<&crate::state::PersonHealth> {
        self.ph(p)
    }
}
