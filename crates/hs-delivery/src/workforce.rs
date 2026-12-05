//! Clinician supply of one region: stocks, wages, training pipelines,
//! immigration, and the staffing fill that limits provider capacity.
//!
//! # Mechanism
//! Each [`Clinician`] category has a stock of FTE, a wage and a pipeline of
//! trainees (`training_years` long). Each year
//! 1. a fraction retires;
//! 2. the cohort at the end of the pipeline graduates into the stock;
//! 3. new entrants are decided: applicants respond to the wage (elasticity),
//!    but physician entrants are capped by residency slots, which scale with
//!    `policy.supply.residency_cap_multiplier`; the cohort enters the pipeline
//!    and arrives `training_years` later;
//! 4. foreign-trained physicians arrive (two-year licensing lag), scaled by
//!    licensing reciprocity and relative wages;
//! 5. wages grow with the macro wage growth plus a response to scarcity
//!    (demand over supply).
//!
//! Provider demand for FTE comes from capacity by service line (see
//! [`crate::Delivery`]); `fill = min(1, stock / demand)` limits every
//! provider's staffed capacity. NP/PA scope and AI substitution move demand
//! between categories.

use crate::params::DeliveryParams;
use crate::types::Clinician;
use hs_core::policy::{LicensingReciprocity, Policy};
use std::collections::VecDeque;

/// Labour pool of a region (FTE in simulation scale).
#[derive(Clone, Debug)]
pub struct Workforce {
    /// Stock of practising FTE.
    pub stock: [f64; 5],
    /// Annual wage by category (USD, current prices).
    pub wage: [f64; 5],
    /// Initial wage by category (reference for elasticities).
    pub wage0: [f64; 5],
    /// Trainees by years remaining (front = graduates next year).
    pub pipeline: [VecDeque<f64>; 5],
    /// Demand for FTE by category (set by the provider roll-up).
    pub demand: [f64; 5],
    /// Share of demanded FTE that can be employed, `0..=1`.
    pub fill: [f64; 5],
    /// Entrants decided last year.
    pub entrants_last: [f64; 5],
    /// Immigrants arriving last year (all physician categories).
    pub immigrants_last: f64,
}

impl Workforce {
    /// A pool in steady state against `demand`: stock = demand x (1 + initial slack), a pipeline
    /// that replaces retirements, wages at their initial levels.
    pub fn new(p: &DeliveryParams, demand: [f64; 5]) -> Workforce {
        let mut stock = [0.0; 5];
        let mut wage = [0.0; 5];
        let pipeline = std::array::from_fn(|c| {
            let cp = &p.cat[c];
            stock[c] = demand[c] * (1.0 + cp.initial_slack);
            wage[c] = cp.wage * p.initial_wage_index;
            let cohort = (cp.retire_rate * demand[c]).max(0.0);
            VecDeque::from(vec![cohort; cp.training_years])
        });
        let mut w = Workforce {
            stock,
            wage,
            wage0: wage,
            pipeline,
            demand,
            fill: [1.0; 5],
            entrants_last: [0.0; 5],
            immigrants_last: 0.0,
        };
        w.update_fill();
        w
    }

    /// Recompute `fill` from `stock` and `demand`.
    pub fn update_fill(&mut self) {
        for c in 0..5 {
            self.fill[c] = if self.demand[c] <= 1e-12 { 1.0 } else { (self.stock[c] / self.demand[c]).clamp(0.0, 1.0) };
        }
    }

    /// Set the demand and refresh the fill.
    pub fn set_demand(&mut self, demand: [f64; 5]) {
        self.demand = demand;
        self.update_fill();
    }

    /// Annual update (see the module docs). `wage_growth` is the macro nominal wage growth.
    pub fn annual_step(&mut self, p: &DeliveryParams, policy: &Policy, wage_growth: f64) {
        let reciprocity = match policy.supply.licensing_reciprocity {
            LicensingReciprocity::None => p.work.reciprocity_none,
            LicensingReciprocity::Compacts => p.work.reciprocity_compacts,
            LicensingReciprocity::Universal => p.work.reciprocity_universal,
        };
        self.immigrants_last = 0.0;
        for c in Clinician::ALL {
            let i = c.index();
            let cp = &p.cat[i];
            // 1-2: retire and graduate
            self.stock[i] -= self.stock[i] * cp.retire_rate;
            let graduates = self.pipeline[i].pop_front().unwrap_or(0.0);
            self.stock[i] += graduates;
            // 3: entrants respond to the wage, physicians are capped by residency slots
            let rel = (self.wage[i] / self.wage0[i]).max(0.05);
            let base = cp.retire_rate * self.demand[i].max(self.stock[i]);
            let applicants = base * rel.powf(cp.entry_wage_elasticity);
            let mult = if c.is_physician() { policy.supply.residency_cap_multiplier as f64 } else { 1.0 };
            let cap = base * cp.slot_cap_ratio * mult;
            let entrants = applicants.min(cap).max(0.0);
            self.pipeline[i].push_back(entrants);
            self.entrants_last[i] = entrants;
            // 4: immigration of foreign-trained physicians
            if c.is_physician() {
                let imm = self.stock[i] * p.work.immigration_rate * reciprocity * rel.powf(p.work.immigration_wage_elasticity);
                let slot = 1.min(self.pipeline[i].len().saturating_sub(1));
                if let Some(q) = self.pipeline[i].get_mut(slot) {
                    *q += imm;
                }
                self.immigrants_last += imm;
            }
            // 5: wages
            let scarcity = if self.stock[i] <= 1e-12 { 1.0 } else { self.demand[i] / self.stock[i] - 1.0 };
            let adj = (p.work.wage_scarcity_response * scarcity).clamp(p.work.wage_growth_floor, p.work.wage_growth_cap);
            self.wage[i] *= (1.0 + wage_growth + adj).max(0.5);
            self.stock[i] = self.stock[i].max(0.0);
        }
        self.update_fill();
    }
}

/// Move clinicians between regions in response to wage gaps. `pools` are all regions' workforces; total stock is conserved.
pub fn relocate(pools: &mut [Workforce], mobility: f64) {
    if pools.len() < 2 || mobility <= 0.0 {
        return;
    }
    for c in 0..5 {
        let total: f64 = pools.iter().map(|w| w.stock[c]).sum();
        if total <= 1e-9 {
            continue;
        }
        // Compare wages in units of each region's own wage growth: relative to the stock-weighted mean.
        let mean_rel: f64 = pools.iter().map(|w| (w.wage[c] / w.wage0[c]) * w.stock[c]).sum::<f64>() / total;
        let raw: Vec<f64> = pools
            .iter()
            .map(|w| mobility * w.stock[c] * (2.0 * ((w.wage[c] / w.wage0[c]) / mean_rel - 1.0)).tanh())
            .collect();
        let sum_raw: f64 = raw.iter().sum();
        for (w, r) in pools.iter_mut().zip(&raw) {
            let adj = r - sum_raw * (w.stock[c] / total);
            w.stock[c] = (w.stock[c] + adj).max(0.0);
        }
        for w in pools.iter_mut() {
            w.update_fill();
        }
    }
}
