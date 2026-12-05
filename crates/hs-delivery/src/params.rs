//! Parameters resolved from `params/delivery/*.toml` into plain struct fields.
//!
//! Nothing here is a modelling number: every value is read from the parameter
//! registry (with source and evidence grade) when [`DeliveryParams::from_params`]
//! runs, so hot loops never look up strings.

use crate::types::{Clinician, Ownership, ProviderType};
use hs_core::care::ServiceLine;
use hs_core::params::ParamSet;

macro_rules! group {
    ($(#[$m:meta])* $name:ident, $prefix:literal, { $($f:ident),* $(,)? }) => {
        $(#[$m])*
        #[derive(Clone, Debug)]
        pub struct $name { $( #[doc = concat!("`delivery.", $prefix, ".", stringify!($f), "`")] pub $f: f64, )* }
        impl $name {
            fn load(p: &ParamSet) -> Self {
                $name { $( $f: p.get(concat!("delivery.", $prefix, ".", stringify!($f))), )* }
            }
        }
    };
}

group!(
    /// `delivery.scale.*`
    ScaleP, "scale", { market_population, min_people_per_agent, national_population });
group!(
    /// `delivery.region.*`
    RegionP, "region", { urbanicity_mean, urbanicity_sd, dominance_mean, dominance_sd, rural_urbanicity_below,
    academic_urbanicity_above, urban_km, rural_km, inter_region_km });
group!(
    /// `delivery.workforce.*` (global part)
    WorkP, "workforce", { wage_scarcity_response, wage_growth_floor, wage_growth_cap, immigration_rate,
    immigration_wage_elasticity, reciprocity_none, reciprocity_compacts, reciprocity_universal, mobility,
    np_scope_restricted, np_scope_reduced, np_scope_full, np_per_physician_fte, support_wage_index,
    ai_max_share_supervised, ai_max_share_autonomous, ai_adoption_rate, ai_cost_fraction, ai_quality_delta,
    ai_supervised_capacity_factor, ed_min_fte_phys, ed_min_fte_nurse });
group!(
    /// `delivery.queue.*`
    QueueP, "queue", { rho_cap, urgent_max_wait_days, emergent_overflow, max_wait_days, overload_start,
    overload_quality_penalty, quality_noise_sd, elective_suspension_severity, utilization_ewma, chunk_share,
    standing_lag_days, emergent_boarding_days, dialysis_elastic_share, elastic_cost_premium });
group!(
    /// `delivery.price.*`
    PriceP, "price", { cash_discount, chargemaster_ratchet, chargemaster_over_max_rate, cash_markup_base,
    market_power_markup, posted_markup_max, posted_markup_min, posted_competition_beta, posted_discipline,
    medicaid_to_medicare, critical_access_cost_multiple, site_neutral_tolerance, reference_tolerance, oon_billed_share,
    initial_private_over_cost });
group!(
    /// `delivery.bargain.*`
    BargainP, "bargain", { provider_weight, payer_share_slope, loss_scale, loss_exponent, must_have_share,
    must_have_bonus, payer_value_multiple, noise_sd, steering_friction, quality_premium, cost_shift_rate,
    oon_collect_rate, oon_reachable_share, pe_boost, capacity_holdout, margin_nonprofit, margin_forprofit,
    margin_pe, margin_physician, margin_public, overhead_allowance, nonprofit_weight, public_weight, provisional_new_payer });
group!(
    /// `delivery.admin.*`
    AdminP, "admin", { payer_fragmentation_gamma, selfpay_collection_multiplier, mix_ewma });
group!(
    /// `delivery.charity.*`
    CharityP, "charity", { nonprofit_share_of_expenses, public_share_of_expenses, forprofit_share_of_expenses,
    discount, prepay_fraction, emergent_voluntary_nonprofit, emergent_voluntary_public, emergent_voluntary_forprofit });
group!(
    /// `delivery.finance.*`
    FinanceP, "finance", { initial_cash_months, depreciation_rate, risk_premium_nonprofit, risk_premium_forprofit,
    risk_premium_pe, payout_forprofit, payout_pe, payout_physician, reserve_months, insolvency_floor_months,
    insolvency_grace_months, public_subsidy_share, system_sweep_share, system_bailout_max_share,
    distressed_sale_practice, distressed_sale_hospital, distressed_sale_rural });
group!(
    /// `delivery.invest.*`
    InvestP, "invest", { expand_util, expand_step, shrink_util, shrink_step, hurdle_premium, con_denial_prob });
group!(
    /// `delivery.entry.*`
    EntryP, "entry", { response, max_prob, size_fraction, wait_trigger_days, unserved_potential, cash_surgical_extra, gap_trigger });
group!(
    /// `delivery.merger.*`
    MergerP, "merger", { propensity, price_revenue_multiple, horizon_years, antitrust_max_share, synergy,
    practice_system_share, hospital_system_share, max_dominant_share, pe_platforms_per_region, pe_equity,
    pe_leverage_base, pe_reference_rate, pe_leverage_rate_elasticity, pe_lbo_debt_share, pe_price_bump,
    pe_quality_effect });
group!(
    /// `delivery.reputation.*`
    RepP, "reputation", { prior_weight, rating_prob, rating_noise_sd, ratings_boost, max_count });
group!(
    /// `delivery.quality.*`
    QualityP, "quality", { spend_max, gain, decay, floor, reward_reputation, reward_warranty, reward_risk_bearing, pe_cut });
group!(
    /// `delivery.tourism.*` and `delivery.offers.*`
    TourismP, "tourism", { max_offers, min_saving });

/// Per service line.
#[derive(Clone, Debug)]
pub struct ServiceParams {
    /// Units demanded per 1000 people per month.
    pub demand_per_1000: f64,
    /// Units of capacity per 1000 people per month, at national average supply density.
    pub supply_per_1000: f64,
    /// Supply density of the most rural region relative to the most urban one.
    pub rural_ratio: f64,
    /// Non-labour marginal cost per unit (USD).
    pub nonlabor: f64,
    /// Support labour per unit of capacity (USD, wage indexed).
    pub support: f64,
    /// Capital cost per unit of monthly capacity per month (USD).
    pub capital: f64,
    /// Physician FTE per 1000 units of monthly capacity.
    pub fte_phys: f64,
    /// Nurse and allied FTE per 1000 units.
    pub fte_nurse: f64,
    /// Share of physician FTE an NP/PA could substitute at full independence.
    pub np_sub: f64,
    /// Scheduling lead time at low load, days.
    pub base_wait: f64,
    /// Medicare-type fee over unit cost.
    pub medicare_ratio: f64,
    /// Billing complexity multiplier.
    pub complexity: f64,
}

/// Per provider type.
#[derive(Clone, Debug)]
pub struct TypeParams {
    /// Agents per 100,000 market population.
    pub agents_per_100k: f64,
    /// Urban skew.
    pub urban_bias: f64,
    /// Lognormal sigma of size.
    pub size_sigma: f64,
    /// Medicaid participation probability.
    pub medicaid_accept: f64,
    /// Medicare participation probability.
    pub medicare_accept: f64,
    /// Base billing cost as a fraction of revenue.
    pub admin_frac: f64,
    /// Annual cost per payer contract (real-scale USD).
    pub contract_cost: f64,
    /// Initial debt to assets.
    pub debt_to_assets: f64,
    /// Utilisation at which average cost per unit is struck.
    pub target_util: f64,
    /// Cost level relative to the reference cost structure (ambulatory sites run leaner than hospital outpatient departments).
    pub cost_level: f64,
    /// Default warranty days.
    pub warranty_days: f64,
    /// Posts prices by choice.
    pub posts_prices: bool,
    /// Mean latent quality of new providers.
    pub quality_mean: f64,
    /// Sd of latent quality.
    pub quality_sd: f64,
    /// Chargemaster over unit cost.
    pub chargemaster_mult: f64,
}

/// Per clinician category.
#[derive(Clone, Debug)]
pub struct CategoryParams {
    /// Initial annual wage (USD).
    pub wage: f64,
    /// Years from entry decision to practice.
    pub training_years: usize,
    /// Retirement rate per year.
    pub retire_rate: f64,
    /// Initial supply over demand minus one.
    pub initial_slack: f64,
    /// Entry elasticity to wages.
    pub entry_wage_elasticity: f64,
    /// Cap on entrants relative to baseline (times the policy multiplier for physicians).
    pub slot_cap_ratio: f64,
}

/// Every delivery parameter, resolved.
#[derive(Clone, Debug)]
pub struct DeliveryParams {
    /// Scale and sizing.
    pub scale: ScaleP,
    /// Region profile.
    pub region: RegionP,
    /// Nominal payroll level at the origin relative to the base compensation year.
    pub initial_wage_index: f64,
    /// Workforce (global).
    pub work: WorkP,
    /// Queues and quality under load.
    pub queue: QueueP,
    /// Pricing.
    pub price: PriceP,
    /// Bargaining.
    pub bargain: BargainP,
    /// Provider administration.
    pub admin: AdminP,
    /// Charity and treat-without-payment.
    pub charity: CharityP,
    /// Finance.
    pub finance: FinanceP,
    /// Investment.
    pub invest: InvestP,
    /// Entry.
    pub entry: EntryP,
    /// Mergers and private equity.
    pub merger: MergerP,
    /// Reputation.
    pub rep: RepP,
    /// Quality investment.
    pub quality: QualityP,
    /// Medical tourism.
    pub tourism: TourismP,
    /// Most offers returned per need.
    pub max_offers: usize,
    /// Per service line, in [`ServiceLine::ALL`] order.
    pub svc: Vec<ServiceParams>,
    /// Per provider type, in [`ProviderType::ALL`] order.
    pub ty: Vec<TypeParams>,
    /// `share[type][service]`: relative national volume weight.
    pub share: Vec<Vec<f64>>,
    /// `own[type][ownership]`: ownership weights.
    pub own: Vec<[f64; 5]>,
    /// Per clinician category.
    pub cat: Vec<CategoryParams>,
}

impl DeliveryParams {
    /// Read every `delivery.*` parameter.
    ///
    /// # Panics
    /// If a parameter is missing (the message names the key).
    pub fn from_params(p: &ParamSet) -> DeliveryParams {
        let svc = ServiceLine::ALL
            .iter()
            .map(|s| {
                let k = |f: &str| p.get(&format!("delivery.service.{}.{f}", s.slug()));
                ServiceParams {
                    demand_per_1000: k("demand_per_1000_month"),
                    supply_per_1000: k("supply_per_1000_month"),
                    rural_ratio: k("rural_supply_ratio"),
                    nonlabor: k("nonlabor_cost"),
                    support: k("support_labor_cost"),
                    capital: k("capital_cost_month"),
                    fte_phys: k("fte_phys"),
                    fte_nurse: k("fte_nurse"),
                    np_sub: k("np_substitutable"),
                    base_wait: k("base_wait_days"),
                    medicare_ratio: k("medicare_to_cost"),
                    complexity: k("claim_complexity"),
                }
            })
            .collect();
        let ty = ProviderType::ALL
            .iter()
            .map(|t| {
                let k = |f: &str| p.get(&format!("delivery.type.{}.{f}", t.slug()));
                TypeParams {
                    agents_per_100k: k("agents_per_100k"),
                    urban_bias: k("urban_bias"),
                    size_sigma: k("size_sigma"),
                    medicaid_accept: k("medicaid_accept"),
                    medicare_accept: k("medicare_accept"),
                    admin_frac: k("admin_frac_base"),
                    contract_cost: k("contract_cost_annual"),
                    debt_to_assets: k("debt_to_assets"),
                    target_util: k("target_utilization"),
                    cost_level: k("cost_level"),
                    warranty_days: k("warranty_days"),
                    posts_prices: k("posts_prices") > 0.5,
                    quality_mean: k("quality_mean"),
                    quality_sd: k("quality_sd"),
                    chargemaster_mult: k("chargemaster_mult"),
                }
            })
            .collect();
        let share = ProviderType::ALL
            .iter()
            .map(|t| {
                ServiceLine::ALL
                    .iter()
                    .map(|s| p.try_get(&format!("delivery.share.{}.{}", t.slug(), s.slug())).unwrap_or(0.0))
                    .collect()
            })
            .collect();
        let own = ProviderType::ALL
            .iter()
            .map(|t| {
                let mut w = [0.0; 5];
                for o in Ownership::ALL {
                    w[o.index()] = p.get(&format!("delivery.own.{}.{}", t.slug(), o.slug()));
                }
                w
            })
            .collect();
        let cat = Clinician::ALL
            .iter()
            .map(|c| {
                let k = |f: &str| p.get(&format!("delivery.workforce.{}.{f}", c.slug()));
                CategoryParams {
                    wage: k("wage"),
                    training_years: k("training_years").round().max(1.0) as usize,
                    retire_rate: k("retire_rate"),
                    initial_slack: k("initial_slack"),
                    entry_wage_elasticity: k("entry_wage_elasticity"),
                    slot_cap_ratio: k("slot_cap_ratio"),
                }
            })
            .collect();
        DeliveryParams {
            scale: ScaleP::load(p),
            region: RegionP::load(p),
            initial_wage_index: p.try_get("delivery.workforce.initial_wage_index").unwrap_or(1.0),
            work: WorkP::load(p),
            queue: QueueP::load(p),
            price: PriceP::load(p),
            bargain: BargainP::load(p),
            admin: AdminP::load(p),
            charity: CharityP::load(p),
            finance: FinanceP::load(p),
            invest: InvestP::load(p),
            entry: EntryP::load(p),
            merger: MergerP::load(p),
            rep: RepP::load(p),
            quality: QualityP::load(p),
            tourism: TourismP::load(p),
            max_offers: p.get("delivery.offers.max_per_need").round().max(1.0) as usize,
            svc,
            ty,
            share,
            own,
            cat,
        }
    }
}
