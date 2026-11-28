//! Nash bargaining between a provider (or system) and a payer over one
//! unit price. Pure functions; the caller supplies every input.
//!
//! # Model
//! For one service line the payer would pay `p` per unit.
//! * The provider's **reservation price** `R` is what it can earn without the
//!   contract: average cost plus a required margin, plus (a) the *out-of-network option*:
//!   the reachable share of its volume (emergency, ancillary) that it can still bill
//!   out of network, at a share of the chargemaster when patients are unprotected, but only at
//!   the regional median in-network rate when surprise-billing protection applies;
//!   (b) *cost shifting*: a share of the shortfall of public prices below cost,
//!   spread over private volume (contested; parameter `cost_shift_rate`);
//!   (c) a *capacity hold-out*: a capacity-constrained provider holds out for part of
//!   the gap between the regional price and its reservation.
//! * The payer's **walk-away price** `T` is what excluding the provider
//!   would cost it: the regional price of substitutes `p_sub` plus the
//!   enrollee-value loss `L` of excluding a must-have provider
//!   (`L = loss_scale * share^exponent`, plus a bonus above the must-have share)
//!   times the gap to the payer's value ceiling `V`, with steering friction,
//!   noise, a reputation premium, and capped by any reference price.
//! * With provider bargaining weight `beta`, the Nash solution of
//!   `max (p - R)^beta (T - p)^(1 - beta)` is `p = beta T + (1 - beta) R`
//!   if `T >= R`; otherwise there is no zone of agreement and the provider stays out of network.
//!
//! `beta` falls with the payer's enrollment share (a large payer bargains
//! harder) and rises with the provider's aggressiveness.
//!
//! Higher provider share raises `L`, hence `T` and `p`: consolidation raises
//! prices. Surprise-billing protection lowers `R`. A bigger payer lowers
//! `beta`.

use crate::params::BargainP;
use crate::types::Ownership;

/// Enrollee-value loss from excluding a provider with a given local share.
pub fn leverage_loss(p: &BargainP, share: f64) -> f64 {
    let s = share.clamp(0.0, 1.0);
    let base = p.loss_scale * s.powf(p.loss_exponent);
    let bonus = if s >= p.must_have_share { p.must_have_bonus } else { 0.0 };
    (base + bonus).min(1.0)
}

/// Provider bargaining weight.
pub fn provider_weight(p: &BargainP, ownership: Ownership, aggressiveness: f64, payer_share: f64, pe_bump: f64) -> f64 {
    let own = match ownership {
        Ownership::Nonprofit => p.nonprofit_weight,
        Ownership::Public => p.public_weight,
        Ownership::PrivateEquity => 1.0 + p.pe_boost + pe_bump,
        _ => 1.0,
    };
    let w = p.provider_weight * (0.75 + 0.5 * aggressiveness.clamp(0.0, 1.0)) * own * (1.0 - p.payer_share_slope * payer_share.clamp(0.0, 1.0));
    w.clamp(0.05, 0.95)
}

/// Required margin over average cost by ownership.
pub fn required_margin(p: &BargainP, ownership: Ownership) -> f64 {
    match ownership {
        Ownership::Nonprofit => p.margin_nonprofit,
        Ownership::ForProfit => p.margin_forprofit,
        Ownership::PrivateEquity => p.margin_pe,
        Ownership::PhysicianOwned => p.margin_physician,
        Ownership::Public => p.margin_public,
    }
}

/// Everything the bargain needs for one (provider, payer, service).
#[derive(Clone, Copy, Debug)]
pub struct PriceInputs {
    /// Provider's average cost per unit.
    pub ac: f64,
    /// Required margin over cost.
    pub margin: f64,
    /// Price an out-of-network bill would yield per unit.
    pub oon_pay: f64,
    /// Public shortfall (cost minus public price, floored at zero) per unit.
    pub public_shortfall: f64,
    /// Public share of the provider's volume, `0..1`.
    pub public_share: f64,
    /// Provider's trailing load over capacity.
    pub util: f64,
    /// Regional price of substitutes for this payer.
    pub p_sub: f64,
    /// Payer's value ceiling per unit.
    pub value: f64,
    /// Enrollee-value loss from excluding the provider (see [`leverage_loss`]).
    pub loss: f64,
    /// Multiplicative noise on the walk-away price (around 1).
    pub noise: f64,
    /// Reputation premium on the walk-away price (fraction).
    pub quality_adj: f64,
    /// Reference-price cap on the walk-away price.
    pub ref_cap: Option<f64>,
}

/// Provider reservation price.
pub fn reservation(p: &BargainP, i: &PriceInputs) -> f64 {
    // Cost per unit excludes billing, collection and write-off costs; the price floor must cover them too.
    let base = i.ac * (1.0 + i.margin + p.overhead_allowance);
    let oon = p.oon_reachable_share * (i.oon_pay - base).max(0.0);
    let shift = if i.public_share < 0.98 {
        p.cost_shift_rate * i.public_shortfall * i.public_share / (1.0 - i.public_share).max(0.02)
    } else {
        0.0
    };
    let r0 = base + oon + shift;
    let holdout = if i.util > 0.9 { p.capacity_holdout * (i.p_sub - r0).max(0.0) } else { 0.0 };
    r0 + holdout
}

/// Payer walk-away price.
pub fn walk_away(p: &BargainP, i: &PriceInputs) -> f64 {
    let t = (i.p_sub + i.loss * (i.value - i.p_sub).max(0.0)) * (1.0 + p.steering_friction) * i.noise * (1.0 + i.quality_adj);
    match i.ref_cap {
        Some(c) => t.min(c),
        None => t,
    }
}

/// Nash price per unit, or `None` when there is no zone of agreement.
pub fn nash_price(p: &BargainP, i: &PriceInputs, beta: f64) -> Option<f64> {
    let r = reservation(p, i);
    let t = walk_away(p, i);
    if t + 1e-9 < r {
        None
    } else {
        Some(beta * t + (1.0 - beta) * r)
    }
}
