//! Enterprises: market actors defined by what they *do*, not by a fixed type.
//!
//! There is no `Hospital`, `Insurer` or `Charity` type. An [`Enterprise`] has
//! a [`BusinessModel`], a bundle of [`Capability`]s (deliver care, bear risk,
//! advise, finance, pool, ...) aimed at a [`SegmentSpec`], with a revenue basis
//! and a legal form. Familiar actors are particular bundles: a hospital is
//! `DeliverCare` (+ `Employ`), an insurer is `BearRisk`, a sharing ministry
//! is `Pool{SharingMinistry}`. New combinations (a clinic that also bears
//! risk, a lender that brokers medical tourism) can be found by entrepreneurs
//! (rule-based, optimizer or LLM, through
//! [`DecisionRequest::FoundEnterprise`](crate::decide::DecisionRequest::FoundEnterprise))
//! and the policy rules say which capabilities are legal
//! ([`capability_legal`](crate::policy::capability_legal)).
//!
//! [`Conduct::honesty`] lets bad actors emerge (a sharing plan that refuses
//! valid claims, a broker hiding commissions) so that fraud enforcement in
//! the policy has something to act on.

use crate::care::ServiceLine;
use crate::contract::ProductSpec;
use crate::ids::{EnterpriseId, RegionId};
use crate::metrics::{AgeBand, RiskBand};
use crate::units::{Money, Month};
use serde::{Deserialize, Serialize};
use smallvec::SmallVec;

/// The building blocks of a risk-bearing contract. Same type as
/// [`ProductSpec`]; the alias names the role it plays in `Capability::BearRisk`.
pub type ContractSpec = ProductSpec;

/// How an advisor is paid.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FeeBasis {
    /// Fees paid by the client only.
    FeeOnly,
    /// Commission paid by the product seller (a conflict of interest).
    Commission,
    /// A flat subscription.
    Subscription,
}

/// What an information service provides.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InformKind {
    /// Price comparison for shoppable care and plans.
    PriceComparison,
    /// Quality ratings of providers.
    QualityRatings,
}

/// What kind of finance is offered.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FinanceKind {
    /// Credit for medical bills (payment plans, medical credit cards).
    MedicalCredit,
    /// Income-share agreements or loans against future earnings.
    IncomeShareOrLoan,
}

/// What kind of pool of members.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PoolKind {
    /// Members help each other with stated rules.
    MutualAid,
    /// Faith-based cost sharing (no legal obligation to pay).
    SharingMinistry,
    /// Donor-funded aid with eligibility rules.
    Charity,
}

/// Rules of a pool.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PoolRules {
    /// Fraction of eligible requests that are paid, in `0..=1`. Honest pools
    /// pay what their rules promise; see [`Conduct::honesty`].
    pub promised_share_paid: f32,
    /// Largest single grant (cents); `None` = unlimited up to funds.
    pub max_grant: Option<Money>,
    /// Pre-existing conditions are excluded from eligibility.
    pub excludes_preexisting: bool,
    /// Monthly contribution per member (cents).
    pub monthly_contribution: Money,
}

/// What a broker brokers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BrokerKind {
    /// Arranges care in other regions or countries at lower prices.
    MedicalTourism,
    /// Contracts directly between employers or individuals and providers, bypassing insurers.
    DirectContracting,
}

/// What a holder of obligations does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HoldKind {
    /// The counterparty to death-benefit contracts (Hanson's life-maintenance organisations).
    DeathBenefitCounterparty,
}

/// Something an enterprise can do. A business model is a bundle of these.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "capability", rename_all = "snake_case")]
pub enum Capability {
    /// Deliver these service lines with a capacity in resource units per month.
    DeliverCare {
        /// Service lines delivered.
        services: Vec<ServiceLine>,
        /// Monthly capacity in the units of [`CareNeed::base_units`](crate::care::CareNeed::base_units).
        capacity_units: f32,
    },
    /// Sell insurance-like contracts and bear the risk.
    BearRisk {
        /// The contract offered.
        contract: ContractSpec,
    },
    /// Insure the insurers.
    Reinsure,
    /// Advise buyers (navigators, brokers).
    Advise {
        /// How the advisor is paid.
        fee_basis: FeeBasis,
    },
    /// Publish information.
    Inform {
        /// What information.
        kind: InformKind,
    },
    /// Lend or advance money.
    Finance {
        /// What kind.
        kind: FinanceKind,
    },
    /// Pool members' money.
    Pool {
        /// What kind of pool.
        kind: PoolKind,
        /// Its rules.
        rules: PoolRules,
    },
    /// Broker arrangements between others.
    Broker {
        /// What kind.
        kind: BrokerKind,
    },
    /// Hold long-dated obligations.
    Hold {
        /// What kind.
        kind: HoldKind,
    },
    /// Employ people (and so be an employer that may offer benefits).
    Employ,
}

/// A capability without its parameters, for counting and "first appearance" tracking.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CapabilityKind {
    /// [`Capability::DeliverCare`].
    DeliverCare,
    /// [`Capability::BearRisk`].
    BearRisk,
    /// [`Capability::Reinsure`].
    Reinsure,
    /// [`Capability::Advise`] with a fee basis.
    Advise(FeeBasis),
    /// [`Capability::Inform`].
    Inform(InformKind),
    /// [`Capability::Finance`].
    Finance(FinanceKind),
    /// [`Capability::Pool`].
    Pool(PoolKind),
    /// [`Capability::Broker`].
    Broker(BrokerKind),
    /// [`Capability::Hold`].
    Hold(HoldKind),
    /// [`Capability::Employ`].
    Employ,
}

impl Capability {
    /// The parameter-free kind (sub-kinds such as `Pool(MutualAid)` are distinct).
    pub fn kind(&self) -> CapabilityKind {
        match self {
            Capability::DeliverCare { .. } => CapabilityKind::DeliverCare,
            Capability::BearRisk { .. } => CapabilityKind::BearRisk,
            Capability::Reinsure => CapabilityKind::Reinsure,
            Capability::Advise { fee_basis } => CapabilityKind::Advise(*fee_basis),
            Capability::Inform { kind } => CapabilityKind::Inform(*kind),
            Capability::Finance { kind } => CapabilityKind::Finance(*kind),
            Capability::Pool { kind, .. } => CapabilityKind::Pool(*kind),
            Capability::Broker { kind } => CapabilityKind::Broker(*kind),
            Capability::Hold { kind } => CapabilityKind::Hold(*kind),
            Capability::Employ => CapabilityKind::Employ,
        }
    }

    /// One-line human-readable description.
    pub fn describe(&self) -> String {
        match self {
            Capability::DeliverCare { services, capacity_units } => {
                let s: Vec<&str> = services.iter().map(|s| s.label()).collect();
                format!("delivers {} (capacity {capacity_units:.0} units/month)", s.join(", "))
            }
            Capability::BearRisk { contract } => format!("bears risk: {}", contract.describe()),
            Capability::Reinsure => "reinsures risk-bearers".to_string(),
            Capability::Advise { fee_basis } => format!("advises buyers ({fee_basis:?})"),
            Capability::Inform { kind } => format!("provides information ({kind:?})"),
            Capability::Finance { kind } => format!("finances ({kind:?})"),
            Capability::Pool { kind, rules } => format!(
                "runs a {kind:?} pool (contribution {}, promises to pay {:.0}% of eligible requests{})",
                rules.monthly_contribution,
                rules.promised_share_paid * 100.0,
                if rules.excludes_preexisting { ", excluding pre-existing conditions" } else { "" }
            ),
            Capability::Broker { kind } => format!("brokers ({kind:?})"),
            Capability::Hold { kind } => format!("holds obligations ({kind:?})"),
            Capability::Employ => "employs people".to_string(),
        }
    }
}

/// Who the enterprise aims at. Empty/`None` means "anyone".
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SegmentSpec {
    /// Age band.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub age_band: Option<AgeBand>,
    /// Income quintile 1..=5.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub income_quintile: Option<u8>,
    /// Risk band.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub risk_band: Option<RiskBand>,
    /// Regions served; empty = everywhere.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub regions: Vec<RegionId>,
}

impl SegmentSpec {
    /// Description such as `"age 18-34, income Q1, high risk"` or `"everyone"`.
    pub fn describe(&self) -> String {
        let mut p = Vec::new();
        if let Some(b) = self.age_band {
            p.push(format!("age {}", b.label()));
        }
        if let Some(q) = self.income_quintile {
            p.push(format!("income Q{q}"));
        }
        if let Some(r) = self.risk_band {
            p.push(r.label().to_string());
        }
        if !self.regions.is_empty() {
            p.push(format!("{} region(s)", self.regions.len()));
        }
        if p.is_empty() { "everyone".into() } else { p.join(", ") }
    }
}

/// Main source of revenue.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RevenueBasis {
    /// Premiums or membership contributions.
    Premiums,
    /// Fees for services delivered.
    FeesForService,
    /// Subscriptions.
    Subscription,
    /// Commissions.
    Commission,
    /// Interest or share of income.
    InterestOrIncomeShare,
    /// Donations and grants.
    Donations,
    /// Spread between what buyers pay and sellers receive.
    Spread,
}

/// Legal form.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LegalForm {
    /// Owned by investors; profits are distributed.
    ForProfit,
    /// No distribution of profits.
    Nonprofit,
    /// Owned by its members/customers.
    Mutual,
}

/// What an enterprise is and does.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BusinessModel {
    /// Short name chosen by the founder.
    pub name: String,
    /// What the enterprise does.
    pub capabilities: SmallVec<[Capability; 3]>,
    /// Whom it serves.
    pub target_segment: SegmentSpec,
    /// How it earns.
    pub revenue_basis: RevenueBasis,
    /// Ownership form.
    pub legal_form: LegalForm,
}

impl BusinessModel {
    /// Kinds of all capabilities.
    pub fn capability_kinds(&self) -> impl Iterator<Item = CapabilityKind> + '_ {
        self.capabilities.iter().map(Capability::kind)
    }

    /// `true` if the model includes the capability kind.
    pub fn has(&self, kind: CapabilityKind) -> bool {
        self.capability_kinds().any(|k| k == kind)
    }

    /// Human-readable description of the whole model, for logs and the UI.
    pub fn describe(&self) -> String {
        format!(
            "\"{}\" ({:?}, revenue from {:?}) serving {}: {}",
            self.name,
            self.legal_form,
            self.revenue_basis,
            self.target_segment.describe(),
            self.capabilities.iter().map(Capability::describe).collect::<Vec<_>>().join("; ")
        )
    }

    /// A conventional insurer model around a contract (a helper for seeding baselines and tests).
    pub fn insurer(name: &str, contract: ContractSpec) -> BusinessModel {
        BusinessModel {
            name: name.to_string(),
            capabilities: SmallVec::from_vec(vec![Capability::BearRisk { contract }]),
            target_segment: SegmentSpec::default(),
            revenue_basis: RevenueBasis::Premiums,
            legal_form: LegalForm::ForProfit,
        }
    }
}

/// How (dis)honestly and aggressively an enterprise behaves.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Conduct {
    /// `0..=1`. The probability that the enterprise honours an obligation it
    /// is bound to (pays a valid claim, discloses a commission, delivers the
    /// promised care). `1.0` is fully honest; low values are predatory or
    /// fraudulent. Fraud enforcement in the policy detects and penalises
    /// dishonest conduct.
    pub honesty: f32,
    /// `0..=1`. How hard it pushes margins up (higher prices, tighter claims review) when it can.
    pub margin_aggressiveness: f32,
}

impl Default for Conduct {
    fn default() -> Self {
        Conduct { honesty: 1.0, margin_aggressiveness: 0.5 }
    }
}

/// Why an enterprise stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExitReason {
    /// Ran out of capital.
    Insolvent,
    /// Founders chose to close.
    Voluntary,
    /// Merged into another.
    Merged,
    /// Shut down for fraud or by regulators.
    Shuttered,
}

/// Lifecycle state.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum EnterpriseStatus {
    /// Operating.
    Active,
    /// Stopped in `month`.
    Exited {
        /// When.
        month: Month,
        /// Why.
        reason: ExitReason,
    },
}

/// A market actor.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Enterprise {
    /// Identifier.
    pub id: EnterpriseId,
    /// What it is.
    pub model: BusinessModel,
    /// Capital on hand (cents; may go negative before insolvency is declared).
    pub capital: Money,
    /// Month founded.
    pub founded: Month,
    /// Regions where it operates (empty = everywhere).
    pub regions: Vec<RegionId>,
    /// How it behaves.
    pub conduct: Conduct,
    /// Lifecycle.
    pub status: EnterpriseStatus,
    /// **Latent** quality of what it delivers, `0..=1`. Drawn by the market crate
    /// and known only to the model: patients cannot see it, they see
    /// [`reputation`](Enterprise::reputation). Care results carry the effective value in
    /// [`CareResult::quality`](crate::care::CareResult::quality).
    pub latent_quality: f32,
    /// **Observed** reputation, `0..=1`: what patients and advisors know,
    /// learned from ratings and word of mouth. Starts at the prior (0.5) and
    /// converges toward latent quality as `ratings_count` grows.
    pub reputation: f32,
    /// Number of ratings behind the reputation.
    pub ratings_count: u32,
}

impl Enterprise {
    /// `true` while operating.
    pub fn is_active(&self) -> bool {
        matches!(self.status, EnterpriseStatus::Active)
    }
}

/// Whether a capability may be exercised under a policy.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum Legality {
    /// Allowed freely.
    Legal,
    /// Not allowed.
    Illegal {
        /// Why.
        reason: String,
    },
    /// Allowed with a licence, which costs time and capital (the market crate prices it).
    Licensed {
        /// What the licence requires.
        requirement: String,
    },
}

impl Legality {
    /// `true` unless illegal.
    pub fn is_allowed(&self) -> bool {
        !matches!(self, Legality::Illegal { .. })
    }
}

/// A capability kind with its legality, as given to entrepreneurs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CapabilityLegality {
    /// Capability kind.
    pub kind: CapabilityKind,
    /// Its legal status.
    pub legality: Legality,
}

/// What an entrepreneur sees about a possible opening: an underserved segment.
/// Produced by the market crate each annual period; consumed by entry logic
/// of any decider type ([`DecisionRequest::FoundEnterprise`](crate::decide::DecisionRequest::FoundEnterprise)).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EntryOpportunity {
    /// The segment.
    pub segment: SegmentSpec,
    /// People in the segment.
    pub segment_size: u64,
    /// Share of the segment's need that goes unmet, `0..=1` (uninsured, forgone care, unaffordable bills).
    pub unmet_demand: f32,
    /// Average profit margin (profit / revenue) of incumbents serving the segment; `None` if none do.
    pub observed_margin: Option<f32>,
    /// Number of active enterprises serving it.
    pub incumbents: u32,
    /// Plain-language note on what the segment lacks (for an LLM entrepreneur).
    pub note: String,
}

/// Alias: the same struct under its signal name.
pub type MarketSignal = EntryOpportunity;

/// A founding decision.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NewEnterprise {
    /// The business model.
    pub model: BusinessModel,
    /// Capital the founders put in (cents).
    pub capital: Money,
    /// Regions to operate in (empty = everywhere).
    pub regions: Vec<RegionId>,
    /// Intended conduct. (A rule-based or optimising founder usually picks honest conduct;
    /// the dishonest tail comes from `Conduct` draws in the market crate.)
    pub conduct: Conduct,
    /// Latent quality `0..=1`. Set by the market crate (drawn per enterprise); a founder
    /// decider's value is only a hint. Default 0.5.
    #[serde(default = "default_quality")]
    pub latent_quality: f32,
}

fn default_quality() -> f32 {
    0.5
}

impl NewEnterprise {
    /// Instantiate as an active enterprise.
    pub fn found(self, id: EnterpriseId, month: Month) -> Enterprise {
        Enterprise {
            id,
            model: self.model,
            capital: self.capital,
            founded: month,
            regions: self.regions,
            conduct: self.conduct,
            status: EnterpriseStatus::Active,
            latent_quality: self.latent_quality.clamp(0.0, 1.0),
            reputation: 0.5,
            ratings_count: 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pool(kind: PoolKind) -> Capability {
        Capability::Pool {
            kind,
            rules: PoolRules {
                promised_share_paid: 0.9,
                max_grant: None,
                excludes_preexisting: true,
                monthly_contribution: Money::from_whole_dollars(150),
            },
        }
    }

    #[test]
    fn model_describes_and_has_kinds() {
        let m = BusinessModel {
            name: "Clinic+Plan".into(),
            capabilities: SmallVec::from_vec(vec![
                Capability::DeliverCare { services: vec![ServiceLine::PrimaryCare, ServiceLine::Lab], capacity_units: 900.0 },
                Capability::BearRisk { contract: ProductSpec::standard_major_medical("In-house") },
                pool(PoolKind::SharingMinistry),
            ]),
            target_segment: SegmentSpec { income_quintile: Some(2), ..Default::default() },
            revenue_basis: RevenueBasis::Subscription,
            legal_form: LegalForm::Mutual,
        };
        let d = m.describe();
        assert!(d.contains("Clinic+Plan") && d.contains("income Q2") && d.contains("primary care") && d.contains("SharingMinistry"));
        assert!(m.has(CapabilityKind::BearRisk));
        assert!(m.has(CapabilityKind::Pool(PoolKind::SharingMinistry)));
        assert!(!m.has(CapabilityKind::Pool(PoolKind::Charity)));
        let j = serde_json::to_string(&m).unwrap();
        assert_eq!(serde_json::from_str::<BusinessModel>(&j).unwrap(), m);
    }

    #[test]
    fn found_and_exit() {
        let ne = NewEnterprise {
            model: BusinessModel::insurer("X", ProductSpec::standard_major_medical("p")),
            capital: Money::from_whole_dollars(5_000_000),
            regions: vec![],
            conduct: Conduct::default(),
            latent_quality: 0.8,
        };
        let mut e = ne.found(EnterpriseId(4), Month(12));
        assert!(e.is_active());
        e.status = EnterpriseStatus::Exited { month: Month(30), reason: ExitReason::Insolvent };
        assert!(!e.is_active());
        assert_eq!(e.conduct.honesty, 1.0);
        assert_eq!((e.latent_quality, e.reputation, e.ratings_count), (0.8, 0.5, 0));
        let j = serde_json::to_string(&e).unwrap();
        assert_eq!(serde_json::from_str::<Enterprise>(&j).unwrap(), e);
    }
}
