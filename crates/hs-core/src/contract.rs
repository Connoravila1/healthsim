//! Contract building blocks (DESIGN.md section 6).
//!
//! A product is **not** a hard-coded type: it is a [`ProductSpec`], a
//! combination of building blocks that the policy rules check for legality
//! (the legality check itself lives in the market crate). Firms search this
//! space; every spec a firm launches is logged with its
//! [`ProductSpec::describe`] text so a person can review it.
//!
//! Money fields are cents.

use crate::care::ServiceLine;
use crate::care::ConditionCode;
use crate::ids::{ProviderId, RegionId};
use crate::units::Money;
use serde::{Deserialize, Serialize};

/// Provider network shape.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Network {
    /// Any provider; no network restriction (out-of-network cost-sharing does not apply).
    Open,
    /// Most providers (about 80% by volume).
    Broad,
    /// A selective subset (about 40% by volume) in exchange for lower prices.
    Narrow,
    /// Only these providers (e.g. a direct-primary-care clinic or a warranty provider).
    Only {
        /// The covered providers.
        providers: Vec<ProviderId>,
    },
}

/// What is covered.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Scope {
    /// Service lines covered; empty means all.
    #[serde(default)]
    pub services: Vec<ServiceLine>,
    /// Conditions covered; empty means all.
    #[serde(default)]
    pub conditions: Vec<ConditionCode>,
    /// Provider network.
    pub network: Network,
    /// Regions where the product is sold and usable; empty means everywhere.
    #[serde(default)]
    pub regions: Vec<RegionId>,
}

/// How the product pays for care.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PaymentMode {
    /// Pays (a share of) each bill at the negotiated rate.
    FeeForService,
    /// Pays the provider a fixed monthly amount per enrolled person.
    Capitation {
        /// Per member per month (cents).
        per_member_month: Money,
    },
    /// Pays a single price for a whole episode of care.
    BundledEpisode,
    /// Pays at most this fraction of a reference price (e.g. Medicare rate);
    /// the member pays the rest if the provider charges more.
    ReferencePrice {
        /// Fraction of the reference price paid (1.0 = reference price).
        fraction: f32,
    },
    /// Pays the member a fixed sum when a trigger fires, regardless of bills.
    CashIndemnity {
        /// Lump sum (cents).
        amount: Money,
    },
}

/// What event causes the product to pay.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Trigger {
    /// A medical bill for covered care (conventional insurance).
    MedicalBill,
    /// A diagnosis of one of these conditions (critical-illness style).
    Diagnosis {
        /// Triggering conditions.
        conditions: Vec<ConditionCode>,
    },
    /// The member is reclassified to a higher risk class (Cochrane health-status insurance).
    RiskReclassification {
        /// Pays when risk class is at least this (1..=10).
        min_class: u8,
    },
    /// Death of the member (life-insurance-like).
    Death,
    /// Disability level reaches this weight (0..=1).
    Disability {
        /// Minimum disability weight.
        min_level: f32,
    },
    /// Loss of function or pain relief measure drops below a threshold (Hanson-style
    /// life-maintenance contracts): modelled as disability level, with an
    /// obligation to fund care that restores function.
    FunctionMeasure {
        /// Triggers when disability weight exceeds this.
        threshold: f32,
    },
}

/// Cost-sharing terms. Each element may be scaled by income.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CostSharing {
    /// Annual deductible (cents).
    pub deductible: Money,
    /// Share of costs the member pays after the deductible, `0..=1`.
    pub coinsurance: f32,
    /// Flat copay for a primary-care visit (cents).
    pub copay_primary: Money,
    /// Annual maximum the member pays out of pocket (cents).
    pub oop_max: Money,
    /// If `true`, deductible, copay and oop_max are scaled by the member's
    /// income relative to the national median income.
    #[serde(default)]
    pub income_scaled: bool,
}

/// How long the contract lasts and renews.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Duration {
    /// One year; the insurer may re-price or decline at renewal.
    Annual,
    /// A fixed number of years at fixed terms.
    MultiYear {
        /// Length in years.
        years: u8,
    },
    /// Renewable every year by the member regardless of health; premium
    /// changes apply to the whole class, not the individual.
    GuaranteedRenewable,
    /// For the member's life.
    Lifetime,
}

/// How the premium is set.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Pricing {
    /// Individual expected cost plus loading.
    RiskRated,
    /// The same for everyone in the pool.
    CommunityRated,
    /// Premiums higher than expected cost early so they can stay level or fall
    /// later (front-loaded, level-premium); the surplus is reserved.
    FrontLoaded {
        /// Years over which the loading is collected.
        years: u8,
    },
    /// Premium varies by age band up to a maximum ratio between oldest and youngest.
    AgeBanded {
        /// Maximum oldest-to-youngest premium ratio.
        max_ratio: f32,
    },
}

/// What the member can take along when leaving.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Portability {
    /// Nothing; coverage ends on leaving.
    None,
    /// A lump-sum settlement of the accrued value.
    LumpSumSettlement,
    /// The right to transfer the contract to another employer, insurer or pool.
    TransferRights,
}

/// A product design: all the building blocks.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProductSpec {
    /// Short marketing name chosen by the firm.
    pub name: String,
    /// What is covered.
    pub scope: Scope,
    /// How it pays.
    pub payment: PaymentMode,
    /// What triggers payment.
    pub trigger: Trigger,
    /// Cost sharing.
    pub cost_sharing: CostSharing,
    /// Duration and renewal.
    pub duration: Duration,
    /// Premium setting.
    pub pricing: Pricing,
    /// Portability.
    pub portability: Portability,
    /// Provider warranty: the provider pays for complications for this many
    /// days after treatment (0 = none).
    #[serde(default)]
    pub warranty_days: u16,
    /// Further products bundled into this one (their terms apply to their own scope).
    #[serde(default)]
    pub bundled: Vec<ProductSpec>,
}

fn list_or_all<T: std::fmt::Display>(items: &[T], all: &str) -> String {
    if items.is_empty() {
        all.to_string()
    } else {
        items.iter().map(|i| i.to_string()).collect::<Vec<_>>().join(", ")
    }
}

impl ProductSpec {
    /// Compare the economic terms of two designs, including every bundled benefit.
    /// Rebranding a plan does not create a new contract.
    pub fn same_terms(&self, other: &Self) -> bool {
        self.scope == other.scope
            && self.payment == other.payment
            && self.trigger == other.trigger
            && self.cost_sharing == other.cost_sharing
            && self.duration == other.duration
            && self.pricing == other.pricing
            && self.portability == other.portability
            && self.warranty_days == other.warranty_days
            && self.bundled.len() == other.bundled.len()
            && self.bundled.iter().zip(&other.bundled).all(|(a, b)| a.same_terms(b))
    }

    /// A conventional comprehensive major-medical plan, a useful starting
    /// point for firms and for tests.
    pub fn standard_major_medical(name: &str) -> ProductSpec {
        ProductSpec {
            name: name.to_string(),
            scope: Scope { services: vec![], conditions: vec![], network: Network::Broad, regions: vec![] },
            payment: PaymentMode::FeeForService,
            trigger: Trigger::MedicalBill,
            cost_sharing: CostSharing {
                deductible: Money::from_whole_dollars(1_500),
                coinsurance: 0.2,
                copay_primary: Money::from_whole_dollars(30),
                oop_max: Money::from_whole_dollars(8_000),
                income_scaled: false,
            },
            duration: Duration::Annual,
            pricing: Pricing::AgeBanded { max_ratio: 3.0 },
            portability: Portability::None,
            warranty_days: 0,
            bundled: vec![],
        }
    }

    /// A human-readable description of the contract, for logs and the UI.
    /// Deterministic; also what an LLM decider is shown.
    pub fn describe(&self) -> String {
        let mut s = format!("\"{}\": ", self.name);
        let services = list_or_all(&self.scope.services, "all services");
        let conditions = if self.scope.conditions.is_empty() {
            "all conditions".to_string()
        } else {
            format!("conditions {}", self.scope.conditions.iter().map(|c| c.0.to_string()).collect::<Vec<_>>().join(", "))
        };
        let network = match &self.scope.network {
            Network::Open => "any provider".to_string(),
            Network::Broad => "broad network".to_string(),
            Network::Narrow => "narrow network".to_string(),
            Network::Only { providers } => format!("only {} named provider(s)", providers.len()),
        };
        let regions = if self.scope.regions.is_empty() {
            "all regions".to_string()
        } else {
            format!("regions {}", list_or_all(&self.scope.regions, ""))
        };
        s += &format!("covers {services}, {conditions}; {network}; {regions}. ");
        s += &match &self.trigger {
            Trigger::MedicalBill => "Pays when you have a medical bill".to_string(),
            Trigger::Diagnosis { conditions } => format!(
                "Pays when diagnosed with condition(s) {}",
                conditions.iter().map(|c| c.0.to_string()).collect::<Vec<_>>().join(", ")
            ),
            Trigger::RiskReclassification { min_class } => {
                format!("Pays when your health risk class rises to {min_class} or worse")
            }
            Trigger::Death => "Pays on death".to_string(),
            Trigger::Disability { min_level } => format!("Pays when disability weight reaches {min_level:.2}"),
            Trigger::FunctionMeasure { threshold } => {
                format!("Pays for care restoring function when disability exceeds {threshold:.2}")
            }
        };
        s += &match &self.payment {
            PaymentMode::FeeForService => ", per service.".to_string(),
            PaymentMode::Capitation { per_member_month } => format!(", by capitation of {per_member_month} per member-month."),
            PaymentMode::BundledEpisode => ", with one bundled price per episode.".to_string(),
            PaymentMode::ReferencePrice { fraction } => {
                format!(", up to {:.0}% of the reference price.", fraction * 100.0)
            }
            PaymentMode::CashIndemnity { amount } => format!(", as a cash payment of {amount}."),
        };
        let cs = &self.cost_sharing;
        s += &format!(
            " Cost sharing: deductible {}, coinsurance {:.0}%, primary-care copay {}, out-of-pocket maximum {}{}.",
            cs.deductible,
            cs.coinsurance * 100.0,
            cs.copay_primary,
            cs.oop_max,
            if cs.income_scaled { " (scaled to income)" } else { "" }
        );
        s += &match self.duration {
            Duration::Annual => " Annual term.".to_string(),
            Duration::MultiYear { years } => format!(" {years}-year term."),
            Duration::GuaranteedRenewable => " Guaranteed renewable.".to_string(),
            Duration::Lifetime => " Lifetime term.".to_string(),
        };
        s += &match self.pricing {
            Pricing::RiskRated => " Risk-rated premium.".to_string(),
            Pricing::CommunityRated => " Community-rated premium.".to_string(),
            Pricing::FrontLoaded { years } => format!(" Front-loaded premium over {years} years."),
            Pricing::AgeBanded { max_ratio } => format!(" Age-banded premium (max ratio {max_ratio:.1}:1)."),
        };
        s += match self.portability {
            Portability::None => "",
            Portability::LumpSumSettlement => " Lump-sum settlement when you leave.",
            Portability::TransferRights => " Transferable to another employer or insurer.",
        };
        if self.warranty_days > 0 {
            s += &format!(" Provider warranty on complications for {} days.", self.warranty_days);
        }
        if !self.bundled.is_empty() {
            s += &format!(
                " Bundles: [{}]",
                self.bundled.iter().map(|b| b.describe()).collect::<Vec<_>>().join(" | ")
            );
        }
        s
    }

    /// Check internal consistency (ranges only; legality under a policy is the market crate's job).
    pub fn validate(&self) -> Result<(), String> {
        let cs = &self.cost_sharing;
        if !(0.0..=1.0).contains(&cs.coinsurance) {
            return Err(format!("coinsurance {} outside 0..=1", cs.coinsurance));
        }
        if cs.deductible.is_negative() || cs.copay_primary.is_negative() || cs.oop_max.is_negative() {
            return Err("negative cost-sharing amount".into());
        }
        if let Trigger::RiskReclassification { min_class } = self.trigger
            && !(1..=10).contains(&min_class) {
                return Err(format!("risk class {min_class} outside 1..=10"));
            }
        if let Trigger::Disability { min_level } = self.trigger
            && !(0.0..=1.0).contains(&min_level) {
                return Err(format!("disability level {min_level} outside 0..=1"));
            }
        if let Pricing::AgeBanded { max_ratio } = self.pricing
            && max_ratio < 1.0 {
                return Err(format!("age-band ratio {max_ratio} below 1"));
            }
        for b in &self.bundled {
            b.validate()?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn standard_plan_describes_and_validates() {
        let p = ProductSpec::standard_major_medical("Bronze");
        p.validate().unwrap();
        let d = p.describe();
        assert!(d.contains("\"Bronze\""));
        assert!(d.contains("$1,500.00"));
        assert!(d.contains("coinsurance 20%"));
        assert_eq!(d, p.describe(), "deterministic");
    }

    #[test]
    fn exotic_products_describe() {
        let mut p = ProductSpec::standard_major_medical("Reclass");
        p.trigger = Trigger::RiskReclassification { min_class: 8 };
        p.payment = PaymentMode::CashIndemnity { amount: Money::from_whole_dollars(250_000) };
        p.duration = Duration::Lifetime;
        p.warranty_days = 90;
        p.bundled.push(ProductSpec::standard_major_medical("Inner"));
        let d = p.describe();
        assert!(d.contains("risk class rises to 8"));
        assert!(d.contains("$250,000.00"));
        assert!(d.contains("warranty"));
        assert!(d.contains("Bundles"));
        p.validate().unwrap();
        p.cost_sharing.coinsurance = 1.5;
        assert!(p.validate().is_err());
    }

    #[test]
    fn serde_round_trip() {
        let mut p = ProductSpec::standard_major_medical("X");
        p.scope.network = Network::Only { providers: vec![ProviderId(3)] };
        let j = serde_json::to_string(&p).unwrap();
        assert_eq!(serde_json::from_str::<ProductSpec>(&j).unwrap(), p);
    }
}
