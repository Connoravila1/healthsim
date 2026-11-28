//! Parameters of the composer, resolved once from `params/market/market.toml`.

use hs_core::params::ParamSet;

/// Care-seeking, choice and entrepreneurship settings (see `params/market/market.toml` for sources).
#[derive(Clone, Debug)]
pub struct MarketParams {
    /// Pre-cost probability of seeking care per urgency, in `Urgency::ALL` order.
    pub base_p: [f64; 5],
    pub trust_weight: f64,
    pub severity_weight: f64,
    pub cost_weight: f64,
    pub cost_exponent: f64,
    pub present_bias_cost_mult: f64,
    pub emergent_cost_discount: f64,
    pub seek_wait_weight: f64,
    pub literacy_preventive_weight: f64,
    pub unaffordable_liquidity_multiple: f64,
    pub coinsurance_guess: f64,
    pub oon_share: f64,
    pub income_floor: f64,
    pub price_weight: f64,
    pub price_floor: f64,
    pub unposted_price_mult: f64,
    pub unshoppable_price_mult: f64,
    pub wait_weight: f64,
    pub distance_weight: f64,
    pub reputation_weight: f64,
    pub network_bonus: f64,
    pub noise_scale: f64,
    pub advisor_noise_cut: f64,
    pub unmet_threshold: f64,
    pub utilization_threshold: f64,
    pub margin_threshold: f64,
    pub provider_rate: f64,
    pub provider_max_per_region_year: u32,
    pub uninsured_threshold: f64,
    pub insurer_rate: f64,
    pub ministry_rate: f64,
    pub advisor_rate: f64,
    pub inform_rate: f64,
    pub lender_rate: f64,
    pub debt_threshold: f64,
    pub capital_months_of_claims: f64,
    pub target_members_per_insurer: f64,
    pub advisor_capital: f64,
    pub evaluate_share: f64,
    pub pre65_unaffordable_share: f64,
}

impl MarketParams {
    /// Resolve every `market.*` key.
    ///
    /// # Panics
    /// If a key is missing.
    pub fn from_params(p: &ParamSet) -> MarketParams {
        let g = |k: &str| p.get(&format!("market.{k}"));
        MarketParams {
            base_p: [g("seek.base_p.emergent"), g("seek.base_p.urgent"), g("seek.base_p.scheduled"), g("seek.base_p.preventive"), g("seek.base_p.maintenance")],
            trust_weight: g("seek.trust_weight"),
            severity_weight: g("seek.severity_weight"),
            cost_weight: g("seek.cost_weight"),
            cost_exponent: g("seek.cost_exponent"),
            present_bias_cost_mult: g("seek.present_bias_cost_mult"),
            emergent_cost_discount: g("seek.emergent_cost_discount"),
            seek_wait_weight: g("seek.wait_weight"),
            literacy_preventive_weight: g("seek.literacy_preventive_weight"),
            unaffordable_liquidity_multiple: g("seek.unaffordable_liquidity_multiple"),
            coinsurance_guess: g("seek.coinsurance_guess"),
            oon_share: g("seek.oon_share"),
            income_floor: g("seek.income_floor_dollars"),
            price_weight: g("choice.price_weight"),
            price_floor: g("choice.price_floor_dollars"),
            unposted_price_mult: g("choice.unposted_price_mult"),
            unshoppable_price_mult: g("choice.unshoppable_price_mult"),
            wait_weight: g("choice.wait_weight"),
            distance_weight: g("choice.distance_weight"),
            reputation_weight: g("choice.reputation_weight"),
            network_bonus: g("choice.network_bonus"),
            noise_scale: g("choice.noise_scale"),
            advisor_noise_cut: g("choice.advisor_noise_cut"),
            unmet_threshold: g("entry.unmet_threshold"),
            utilization_threshold: g("entry.utilization_threshold"),
            margin_threshold: g("entry.margin_threshold"),
            provider_rate: g("entry.provider_rate"),
            provider_max_per_region_year: g("entry.provider_max_per_region_year") as u32,
            uninsured_threshold: g("entry.uninsured_threshold"),
            insurer_rate: g("entry.insurer_rate"),
            ministry_rate: g("entry.ministry_rate"),
            advisor_rate: g("entry.advisor_rate"),
            inform_rate: g("entry.inform_rate"),
            lender_rate: g("entry.lender_rate"),
            debt_threshold: g("entry.debt_threshold"),
            capital_months_of_claims: g("entry.capital_months_of_claims"),
            target_members_per_insurer: g("entry.target_members_per_insurer"),
            advisor_capital: g("entry.advisor_capital_dollars"),
            evaluate_share: g("jobs.evaluate_share"),
            pre65_unaffordable_share: g("pre65.unaffordable_premium_share"),
        }
    }
}
