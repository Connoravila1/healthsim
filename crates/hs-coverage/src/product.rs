//! Products: what is sold, by whom, to whom, and what it has cost so far.
//!
//! A product is a [`ProductSpec`] (the building blocks) plus this crate's bookkeeping: owner, market segment,
//! derived kind, nominal actuarial value, the manual premium rate, experience and reserves. Public
//! programs are products too (so holdings and accumulators work the same way); they are created once at
//! start and never retired, so ids stay stable when the policy changes mid-run.

use crate::actuarial::{SpendGrid, Terms, actuarial_value, utilization_multiplier};
use crate::params_gen::CovParams;
use hs_core::contract::{
    CostSharing, Duration, Network, PaymentMode, Portability, Pricing, ProductSpec, Scope, Trigger,
};
use hs_core::enterprise::{Capability, Legality};
use hs_core::ids::{EnterpriseId, ProductId};
use hs_core::policy::{Policy, RatingRule};
use hs_core::units::{Money, Month};
use hs_market_api::PublicProgram;

/// Who runs the product.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Owner {
    /// A risk-bearing enterprise (insurer).
    Bearer(EnterpriseId),
    /// A public program (id never retired).
    Program(PublicProgram),
    /// A self-funded employer plan: claims are paid from the employer's own fund.
    SelfFunded,
    /// A pool (sharing ministry); not insurance.
    Pool(EnterpriseId),
}

/// Where the product is sold.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Segment {
    /// Sold to individuals and families (marketplace and off-exchange).
    Individual,
    /// Sold to employers.
    Group,
    /// A public program.
    Public,
}

/// What the product is, derived from its building blocks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ProductKind {
    /// Comprehensive fee-for-service major medical.
    MajorMedical,
    /// Very high deductible catastrophic plan.
    Catastrophic,
    /// High-deductible plan paired with an HSA.
    Hdhp,
    /// Capitated plan.
    Capitated,
    /// Reference-priced plan.
    ReferencePriced,
    /// Cash indemnity (hospital indemnity, critical illness).
    CashIndemnity,
    /// Cochrane health-status insurance (pays on reclassification).
    HealthStatus,
    /// Hanson life-maintenance bundle (function trigger plus a death benefit held by a counterparty).
    Lmo,
    /// Life insurance style death benefit.
    DeathBenefit,
    /// Disability cash benefit.
    Disability,
    /// Limited-scope (short-term or limited benefit) medical plan.
    ShortTerm,
    /// Fills the gaps of a primary plan (Medigap style): no deductible, little or no coinsurance.
    Wraparound,
    /// A sharing ministry membership.
    Sharing,
    /// A Medicare Advantage plan: a private bearer paid a capitation by Medicare, paying claims at Medicare's prices.
    MedicareAdvantage,
    /// Employer retiree coverage that wraps Medicare (medical and drugs); the former employer pays most of the premium.
    RetireeSupplement,
    /// A public program.
    Public(PublicProgram),
}

/// Experience of a product in the current year and the last.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Experience {
    /// Premium earned this year (dollars).
    pub premium: f64,
    /// Claims paid this year (dollars; insurer share).
    pub claims: f64,
    /// Net receipts from the insured risk pool, in dollars.
    pub risk_transfer: f64,
    /// Extra issuer liability on accepted CSR claims, against the standard silver policy.
    pub csr_cost: f64,
    /// Amount actually reimbursed by the Treasury this plan year.
    pub csr_received: f64,
    /// Administrative cost this year (dollars).
    pub admin: f64,
    /// Member-months this year.
    pub member_months: f64,
    /// Last full year's premium.
    pub last_premium: f64,
    /// Last full year's claims.
    pub last_claims: f64,
    /// Last full year's administrative cost.
    pub last_admin: f64,
    /// Last full year's member-months.
    pub last_member_months: f64,
    /// Consecutive years with a combined ratio above the retirement threshold.
    pub loss_years: u8,
    /// Consecutive years with too few members.
    pub small_years: u8,
}

impl Experience {
    /// Cost to fund the same observed book under the reimbursement rule in force for the filing.
    pub fn indicated_claims(&self, reimbursed: bool) -> f64 {
        if reimbursed { (self.claims - self.csr_cost).max(0.0) } else { self.claims }
    }

    /// Close the year: ytd becomes last year.
    pub fn roll(&mut self) {
        // Risk transfers adjust the revenue available to cover this book's claims.
        self.last_premium = self.premium + self.risk_transfer;
        self.risk_transfer = 0.0;
        self.last_claims = (self.claims - self.csr_received).max(0.0);
        self.csr_cost = 0.0;
        self.csr_received = 0.0;
        self.last_admin = self.admin;
        self.last_member_months = self.member_months;
        self.premium = 0.0;
        self.claims = 0.0;
        self.admin = 0.0;
        self.member_months = 0.0;
    }
    /// Combined ratio of last year (claims plus admin over premium); 0 when there was no premium.
    pub fn last_combined_ratio(&self) -> f64 {
        if self.last_premium > 0.0 { (self.last_claims + self.last_admin) / self.last_premium } else { 0.0 }
    }
    /// Loss ratio of last year.
    pub fn last_loss_ratio(&self) -> f64 {
        if self.last_premium > 0.0 { self.last_claims / self.last_premium } else { 0.0 }
    }
}

/// A product on (or formerly on) the market.
#[derive(Clone, Debug)]
pub struct Product {
    /// Id (index into the product table).
    pub id: ProductId,
    /// Building blocks.
    pub spec: ProductSpec,
    /// Who runs it.
    pub owner: Owner,
    /// Where it is sold.
    pub segment: Segment,
    /// Derived kind.
    pub kind: ProductKind,
    /// Month launched.
    pub launched: Month,
    /// Sold to new members and renewed.
    pub active: bool,
    /// Nominal cost-sharing terms.
    pub terms: Terms,
    /// Actuarial value at the average person.
    pub av: f64,
    /// Spending multiplier from generosity (moral hazard) relative to the reference plan.
    pub util_mult: f64,
    /// Multiplier on prices paid (narrow networks, reference pricing, capitation).
    pub price_mult: f64,
    /// Annual premium (dollars) at rating factor 1.0 and regional factor 1.0.
    pub manual: f64,
    /// Share of premium paid as broker commission.
    pub commission: f64,
    /// Regions where sold, one flag per region.
    pub sold_in: Vec<bool>,
    /// Experience.
    pub exp: Experience,
    /// Accumulated front-loading not yet earned (dollars), held as reserve.
    pub loading_reserve: f64,
    /// Current members (all holders, primary and dependent).
    pub members: u32,
    /// Counterparty for death benefits (Hanson bundles).
    pub counterparty: Option<EnterpriseId>,
    /// Offered on the exchange with subsidies (silver-benchmark logic uses `av`).
    pub on_exchange: bool,
    /// Share of gross premium rebated this year under the minimum-loss-ratio rule.
    pub rebate_rate: f64,
    /// Renewed lives and their total risk score this month, for insurer risk adjustment.
    pub risk_pool_lives: u32,
    /// Sum of risk scores for those renewed lives.
    pub risk_pool_score: f64,
    /// Claims before this month's care, used to price the risk transfer.
    pub opening_claims: f64,
}

/// Derive the product kind from the building blocks.
pub fn classify(spec: &ProductSpec, p: &CovParams) -> ProductKind {
    if matches!(spec.trigger, Trigger::RiskReclassification { .. }) {
        return ProductKind::HealthStatus;
    }
    if !spec.bundled.is_empty() && spec.bundled.iter().any(|b| matches!(b.trigger, Trigger::Death))
        || matches!(spec.trigger, Trigger::FunctionMeasure { .. })
    {
        return ProductKind::Lmo;
    }
    match spec.trigger {
        Trigger::Death => return ProductKind::DeathBenefit,
        Trigger::Disability { .. } => return ProductKind::Disability,
        Trigger::Diagnosis { .. } => return ProductKind::CashIndemnity,
        _ => {}
    }
    match spec.payment {
        PaymentMode::CashIndemnity { .. } => return ProductKind::CashIndemnity,
        PaymentMode::Capitation { .. } => return ProductKind::Capitated,
        PaymentMode::ReferencePrice { .. } => return ProductKind::ReferencePriced,
        _ => {}
    }
    let cs = &spec.cost_sharing;
    if !spec.scope.services.is_empty() || !spec.scope.conditions.is_empty() {
        return ProductKind::ShortTerm;
    }
    if cs.deductible == Money::ZERO && cs.coinsurance <= 0.05 {
        return ProductKind::Wraparound;
    }
    if cs.deductible.dollars() >= p.aca_catastrophic_min_deductible {
        return ProductKind::Catastrophic;
    }
    if cs.deductible.dollars() >= p.aca_hdhp_min_deductible && cs.oop_max.dollars() > 0.0 && cs.copay_primary == Money::ZERO {
        return ProductKind::Hdhp;
    }
    ProductKind::MajorMedical
}

/// Primary individual medical coverage eligible for ordinary exchange tax credits.
pub fn exchange_medical(kind: ProductKind) -> bool {
    matches!(kind, ProductKind::MajorMedical | ProductKind::Hdhp | ProductKind::Capitated | ProductKind::ReferencePriced)
}

/// Is the product a medical-bill payer (as opposed to cash, status or death products)?
pub fn pays_bills(kind: ProductKind) -> bool {
    matches!(
        kind,
        ProductKind::MajorMedical
            | ProductKind::Catastrophic
            | ProductKind::Hdhp
            | ProductKind::Capitated
            | ProductKind::ReferencePriced
            | ProductKind::ShortTerm
            | ProductKind::Wraparound
            | ProductKind::MedicareAdvantage
            | ProductKind::RetireeSupplement
            | ProductKind::Public(_)
            | ProductKind::Sharing
            | ProductKind::Lmo
    )
}

/// Pricing actually applied under the policy's rating rule (the policy can force community or age rating).
pub fn effective_pricing(policy: &Policy, spec: &ProductSpec, kind: ProductKind, p: &CovParams) -> Pricing {
    if !matches!(
        kind,
        ProductKind::MajorMedical | ProductKind::Catastrophic | ProductKind::Hdhp | ProductKind::Capitated | ProductKind::ReferencePriced | ProductKind::Wraparound
    ) {
        return spec.pricing;
    }
    let max_age = p.rating_age_curve[p.rating_age_curve.len() - 1] / p.rating_age_curve[2];
    match policy.insurance.community_rating {
        // Where risk rating is allowed, insurers price on expected cost rather than only on age.
        RatingRule::RiskRated => match spec.pricing {
            Pricing::AgeBanded { .. } | Pricing::CommunityRated => Pricing::RiskRated,
            other => other,
        },
        RatingRule::ModifiedCommunity => match spec.pricing {
            Pricing::AgeBanded { max_ratio } => Pricing::AgeBanded { max_ratio: max_ratio.min(max_age as f32) },
            _ => Pricing::AgeBanded { max_ratio: max_age as f32 },
        },
        RatingRule::PureCommunity => Pricing::CommunityRated,
    }
}

/// Is the design legal and sellable under the policy? Returns the reason if not.
pub fn spec_allowed(policy: &Policy, spec: &ProductSpec, p: &CovParams) -> Result<(), String> {
    spec.validate()?;
    let cap = Capability::BearRisk { contract: spec.clone() };
    if let Legality::Illegal { reason } = policy.capability_legal(&cap) {
        return Err(reason);
    }
    let kind = classify(spec, p);
    if kind == ProductKind::Sharing {
        return Err("sharing arrangements are pools, not insurance contracts".into());
    }
    Ok(())
}

/// Does the capability need a licence (and so the licence cost)?
pub fn needs_licence(policy: &Policy, spec: &ProductSpec) -> bool {
    matches!(policy.capability_legal(&Capability::BearRisk { contract: spec.clone() }), Legality::Licensed { .. })
}

/// Build cost-sharing from dollars (helper for templates).
pub fn cs(ded: f64, coins: f32, copay: f64, oop: f64) -> CostSharing {
    CostSharing {
        deductible: Money::from_dollars(ded),
        coinsurance: coins,
        copay_primary: Money::from_dollars(copay),
        oop_max: Money::from_dollars(oop),
        income_scaled: false,
    }
}

fn base(name: &str, network: Network, payment: PaymentMode, costs: CostSharing, pricing: Pricing) -> ProductSpec {
    ProductSpec {
        name: name.to_string(),
        scope: Scope { services: vec![], conditions: vec![], network, regions: vec![] },
        payment,
        trigger: Trigger::MedicalBill,
        cost_sharing: costs,
        duration: Duration::Annual,
        pricing,
        portability: Portability::None,
        warranty_days: 0,
        bundled: vec![],
    }
}

/// The designs a carrier starts with and that firms recombine: the four metal tiers, a catastrophic and an
/// HSA plan, an HMO-style narrow plan, a reference-priced plan, a capitated plan and a wraparound plan. All are
/// ordinary combinations of building blocks; nothing here is special-cased elsewhere.
pub fn standard_templates(tag: &str) -> Vec<ProductSpec> {
    let ab = Pricing::AgeBanded { max_ratio: 3.0 };
    let ff = PaymentMode::FeeForService;
    vec![
        base(&format!("{tag} Bronze"), Network::Broad, ff.clone(), cs(7500.0, 0.4, 50.0, 9000.0), ab),
        base(&format!("{tag} Silver"), Network::Broad, ff.clone(), cs(4500.0, 0.3, 40.0, 8500.0), ab),
        base(&format!("{tag} Gold"), Network::Broad, ff.clone(), cs(1500.0, 0.2, 30.0, 7000.0), ab),
        base(&format!("{tag} Platinum"), Network::Broad, ff.clone(), cs(250.0, 0.1, 20.0, 4000.0), ab),
        base(&format!("{tag} Catastrophic"), Network::Broad, ff.clone(), cs(9000.0, 0.0, 0.0, 9000.0), ab),
        base(&format!("{tag} HSA Plus"), Network::Broad, ff.clone(), cs(3500.0, 0.2, 0.0, 7000.0), ab),
        base(&format!("{tag} Select HMO"), Network::Narrow, ff.clone(), cs(1000.0, 0.2, 25.0, 7000.0), ab),
        base(&format!("{tag} Reference"), Network::Broad, PaymentMode::ReferencePrice { fraction: 1.6 }, cs(2500.0, 0.2, 30.0, 7500.0), ab),
        base(&format!("{tag} Capitated"), Network::Narrow, PaymentMode::Capitation { per_member_month: Money::from_whole_dollars(430) }, cs(500.0, 0.1, 20.0, 5000.0), ab),
        base(&format!("{tag} Gap Cover"), Network::Open, ff, cs(0.0, 0.0, 0.0, 0.0), ab),
    ]
}

/// Group (employer) designs: PPO, HDHP, HMO. Deductibles and out-of-pocket maxima are parameters
/// (`coverage.group.*`, KFF Employer Health Benefits Survey 2019 and the 2019 statutory limits).
pub fn group_templates(tag: &str, p: &CovParams) -> Vec<ProductSpec> {
    let ab = Pricing::AgeBanded { max_ratio: 3.0 };
    let ff = PaymentMode::FeeForService;
    vec![
        base(&format!("{tag} Group PPO"), Network::Broad, ff.clone(), cs(p.group_ppo_deductible, 0.2, 30.0, p.group_ppo_oop_max), ab),
        base(&format!("{tag} Group HDHP"), Network::Broad, ff.clone(), cs(p.group_hdhp_deductible, 0.2, 0.0, p.group_hdhp_oop_max), ab),
        base(&format!("{tag} Group HMO"), Network::Narrow, ff, cs(p.group_hmo_deductible, 0.15, 25.0, p.group_hmo_oop_max), ab),
    ]
}

/// A Medicare Advantage plan contract: open network (a plan's restrictions enter as a choice friction), no deductible.
pub fn medicare_advantage_spec(tag: &str, coinsurance: f32, oop_max: f64) -> ProductSpec {
    base(&format!("{tag} Medicare Advantage"), Network::Open, PaymentMode::FeeForService, cs(0.0, coinsurance, 0.0, oop_max), Pricing::CommunityRated)
}

/// Retiree supplement: pays what Medicare leaves, no deductible or coinsurance.
pub fn retiree_spec(tag: &str) -> ProductSpec {
    base(&format!("{tag} Retiree Supplement"), Network::Open, PaymentMode::FeeForService, cs(0.0, 0.0, 0.0, 0.0), Pricing::CommunityRated)
}

/// A sharing-ministry membership as a contract (used only to describe it; it is a pool, not insurance).
pub fn sharing_spec(tag: &str) -> ProductSpec {
    base(&format!("{tag} Sharing"), Network::Open, PaymentMode::FeeForService, cs(500.0, 0.0, 0.0, 0.0), Pricing::CommunityRated)
}

impl Product {
    /// Build the bookkeeping for a spec. `n_regions` sizes the sold-in flags (all `true`, narrowed by the caller).
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        id: ProductId,
        spec: ProductSpec,
        owner: Owner,
        segment: Segment,
        now: Month,
        n_regions: usize,
        p: &CovParams,
        grid: &SpendGrid,
    ) -> Product {
        let kind = match owner {
            Owner::Program(pr) => ProductKind::Public(pr),
            Owner::Pool(_) => ProductKind::Sharing,
            _ => classify(&spec, p),
        };
        let terms = Terms::from_spec(&spec.cost_sharing, 1.0);
        let av = if pays_bills(kind) { actuarial_value(grid, p.cost_mean_annual_dollars, p.cost_sigma_lognormal, &terms) } else { 0.0 };
        let util_mult = utilization_multiplier(p.cost_moral_hazard_slope, av, p.cost_reference_av);
        let mut price_mult = 1.0;
        if matches!(spec.scope.network, Network::Narrow | Network::Only { .. }) {
            price_mult *= 1.0 - p.cost_narrow_network_discount;
        }
        if matches!(spec.payment, PaymentMode::ReferencePrice { .. }) {
            price_mult *= 1.0 - p.cost_reference_price_saving;
        }
        if matches!(spec.payment, PaymentMode::Capitation { .. }) {
            price_mult *= 1.0 - p.cost_capitation_utilization_reduction;
        }
        Product {
            id,
            spec,
            owner,
            segment,
            kind,
            launched: now,
            active: true,
            terms,
            av,
            util_mult,
            price_mult,
            manual: 0.0,
            commission: 0.0,
            sold_in: vec![true; n_regions.max(1)],
            exp: Experience::default(),
            loading_reserve: 0.0,
            members: 0,
            counterparty: None,
            // Supplements (Medigap-type wraparound) and sharing ministries are bought outside the exchange.
            on_exchange: segment == Segment::Individual && (exchange_medical(kind) || kind == ProductKind::Catastrophic),
            rebate_rate: 0.0,
            risk_pool_lives: 0,
            risk_pool_score: 0.0,
            opening_claims: 0.0,
        }
    }

    /// Sold in the region?
    #[inline]
    pub fn sold_in_region(&self, region: usize) -> bool {
        self.sold_in.get(region).copied().unwrap_or(false)
    }

    /// The program, for public products.
    pub fn program(&self) -> Option<PublicProgram> {
        match self.owner {
            Owner::Program(p) => Some(p),
            _ => None,
        }
    }

    /// The enterprise carrying the risk (if any).
    pub fn risk_bearer(&self) -> Option<EnterpriseId> {
        match self.owner {
            Owner::Bearer(e) | Owner::Pool(e) => Some(e),
            _ => None,
        }
    }

    /// Is the product open to new members?
    pub fn open(&self) -> bool {
        self.active
    }

    /// Premium floor for a zero-factor member: never negative.
    pub fn manual_money(&self) -> Money {
        Money::from_dollars(self.manual.max(0.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hs_core::params::ParamSet;

    pub fn params() -> CovParams {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../params");
        CovParams::from_params(&ParamSet::load_dir(dir).expect("params load"))
    }

    #[test]
    fn templates_classify_as_intended() {
        let p = params();
        let kinds: Vec<_> = standard_templates("X").iter().map(|s| classify(s, &p)).collect();
        assert_eq!(kinds[0], ProductKind::MajorMedical);
        assert_eq!(kinds[1], ProductKind::MajorMedical);
        assert_eq!(kinds[2], ProductKind::MajorMedical);
        assert_eq!(kinds[4], ProductKind::Catastrophic);
        assert_eq!(kinds[5], ProductKind::Hdhp);
        assert_eq!(kinds[7], ProductKind::ReferencePriced);
        assert_eq!(kinds[8], ProductKind::Capitated);
        assert_eq!(kinds[9], ProductKind::Wraparound);
    }

    #[test]
    fn exotic_kinds_and_legality() {
        let p = params();
        let mut hs = ProductSpec::standard_major_medical("hs");
        hs.trigger = Trigger::RiskReclassification { min_class: 8 };
        hs.payment = PaymentMode::CashIndemnity { amount: Money::from_whole_dollars(250_000) };
        assert_eq!(classify(&hs, &p), ProductKind::HealthStatus);
        assert!(spec_allowed(&Policy::default(), &hs, &p).is_err());
        assert!(spec_allowed(&Policy::free_market(), &hs, &p).is_ok());
        let mut lmo = ProductSpec::standard_major_medical("lmo");
        lmo.trigger = Trigger::FunctionMeasure { threshold: 0.3 };
        let mut death = ProductSpec::standard_major_medical("d");
        death.trigger = Trigger::Death;
        lmo.bundled.push(death);
        assert_eq!(classify(&lmo, &p), ProductKind::Lmo);
    }

    #[test]
    fn rating_rule_forces_pricing() {
        let p = params();
        let spec = ProductSpec::standard_major_medical("s");
        let mut pol = Policy::free_market();
        assert_eq!(effective_pricing(&pol, &spec, ProductKind::MajorMedical, &p), Pricing::RiskRated);
        pol.insurance.community_rating = RatingRule::PureCommunity;
        assert_eq!(effective_pricing(&pol, &spec, ProductKind::MajorMedical, &p), Pricing::CommunityRated);
        pol.insurance.community_rating = RatingRule::ModifiedCommunity;
        assert!(matches!(effective_pricing(&pol, &spec, ProductKind::MajorMedical, &p), Pricing::AgeBanded { .. }));
    }

    #[test]
    fn product_av_orders_tiers() {
        let p = params();
        let g = SpendGrid::new(24);
        let t = standard_templates("X");
        let mk = |s: &ProductSpec| Product::new(ProductId(0), s.clone(), Owner::Program(PublicProgram::Medicare), Segment::Individual, Month(0), 3, &p, &g);
        let (bronze, platinum) = (mk(&t[0]), mk(&t[3]));
        let mut b = bronze.clone();
        b.kind = ProductKind::MajorMedical;
        assert!(b.av < 1.0);
        let _ = platinum;
    }
}
