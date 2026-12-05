//! Scenario policy switches (DESIGN.md section 8).
//!
//! [`Policy::default`] is the **current US system**. A scenario TOML only
//! lists what it changes. Every field is `serde(default)`.
//!
//! Money amounts in policy files are **cents** (see [`Money`]).
//! Shares and rates are fractions in `0..=1` unless stated.
//!
//! Policies are plain data; the market and health crates interpret them. Core
//! only provides [`Policy::validate`] and a few [`presets`](Policy::free_market).

use crate::error::{Error, Result};
use crate::care::ServiceLine;
use crate::contract::{Pricing, Trigger};
use crate::enterprise::{Capability, FeeBasis, FinanceKind, HoldKind, Legality};
use crate::units::{Money, Month};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Whether `cap` may be exercised under `policy`. A deliberately simple
/// first-order reading of the switches; the market crate may refine it
/// (for example to add region-specific rules) but should start here.
///
/// * Delivering inpatient or surgical care is `Licensed` and, where
///   `supply.certificate_of_need > 0`, requires a certificate of need;
///   all other care delivery requires clinician licensing.
/// * `BearRisk` is `Licensed` (insurer licence and reserves), except:
///   reclassification-triggered (health-status) contracts are illegal unless
///   `insurance.health_status_insurance_legal`; medical-bill contracts may not
///   be risk-rated under any community-rating rule, nor sold at all under
///   `SinglePayer` (they would duplicate the public benefit).
/// * Commission-based advice is illegal under `FiduciaryFeeOnly`; advice is
///   otherwise `Licensed` (broker licence).
/// * Lending and death-benefit holding are `Licensed`; everything else is `Legal`.
pub fn capability_legal(policy: &Policy, cap: &Capability) -> Legality {
    let licensed = |r: &str| Legality::Licensed { requirement: r.to_string() };
    let illegal = |r: &str| Legality::Illegal { reason: r.to_string() };
    match cap {
        Capability::DeliverCare { services, .. } => {
            let heavy = services.iter().any(|s| {
                matches!(
                    s,
                    ServiceLine::InpatientMedical
                        | ServiceLine::InpatientSurgical
                        | ServiceLine::OutpatientSurgery
                        | ServiceLine::Maternity
                        | ServiceLine::Neonatal
                        | ServiceLine::LongTermCare
                )
            });
            if heavy && policy.supply.certificate_of_need > 0.0 {
                licensed("facility licence and certificate of need in regions that require one")
            } else {
                licensed("clinician and facility licensing")
            }
        }
        Capability::BearRisk { contract } => {
            if matches!(contract.trigger, Trigger::RiskReclassification { .. })
                && !policy.insurance.health_status_insurance_legal
            {
                return illegal("health-status insurance is not legal under this policy");
            }
            if matches!(contract.trigger, Trigger::MedicalBill) {
                if matches!(policy.coverage, PublicCoverage::SinglePayer) {
                    return illegal("private coverage duplicating the single-payer benefit is not allowed");
                }
                if contract.pricing == Pricing::RiskRated && policy.insurance.community_rating != RatingRule::RiskRated {
                    return illegal("risk-rated premiums are not allowed under the community-rating rule");
                }
            }
            licensed("insurer licence and capital reserves")
        }
        Capability::Reinsure => licensed("reinsurer licence and capital reserves"),
        Capability::Advise { fee_basis } => {
            if *fee_basis == FeeBasis::Commission && policy.consumer.advisor_fees == AdvisorFeeRules::FiduciaryFeeOnly {
                illegal("commissions are banned for advisors")
            } else {
                licensed("broker or navigator licence")
            }
        }
        Capability::Finance { kind } => match kind {
            FinanceKind::MedicalCredit => licensed("lender licence and consumer-credit rules"),
            FinanceKind::IncomeShareOrLoan => licensed("lender licence; income-share agreements regulated as credit"),
        },
        Capability::Hold { kind: HoldKind::DeathBenefitCounterparty } => {
            licensed("licence to hold long-dated death-benefit obligations")
        }
        Capability::Inform { .. }
        | Capability::Pool { .. }
        | Capability::Broker { .. }
        | Capability::Employ => Legality::Legal,
    }
}

/// The whole policy set of a scenario.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
#[derive(Default)]
pub struct Policy {
    /// What government pays for / provides.
    pub coverage: PublicCoverage,
    /// Tax treatment of health spending.
    pub tax: TaxPolicy,
    /// Rules on what private insurers must/may do.
    pub insurance: InsuranceRules,
    /// Rules on how care is priced.
    pub prices: PriceRules,
    /// Rules on who may supply care.
    pub supply: SupplyRules,
    /// Emergency-care obligations.
    pub emergency: EmergencyRules,
    /// Rules on employers and employer-sponsored coverage.
    pub employer: EmployerRules,
    /// Consumer protection.
    pub consumer: ConsumerProtection,
    /// What catches people the market does not.
    pub safety_net: SafetyNet,
    /// Which benefits the public programs cover beyond the core medical ones (dental, custodial care).
    pub benefits: BenefitRules,
}

/// Public coverage of the benefits the programs differ on. Skilled nursing, home health and hospice follow the
/// programs' own rules (Medicare Part A and B, Medicaid) and need no switch here.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct BenefitRules {
    /// Treasury reimburses qualified health plans for required cost-sharing reductions.
    pub reimburse_exchange_cost_sharing: bool,
    /// Medicare pays for dental care (traditional Medicare does not).
    pub medicare_dental: bool,
    /// Keep Medicaid beneficiaries enrolled between eligibility reviews during a retention mandate.
    pub medicaid_continuous_enrollment: bool,
    /// Review income-based Medicaid enrollment for procedural loss on an annual schedule.
    pub medicaid_magi_annual_renewal: bool,
    /// Medicaid covers adult dental care (preventive and basic tiers); children's dental is always covered.
    pub medicaid_adult_dental: bool,
    /// The universal public plan (single payer, universal basic or catastrophic cover) covers dental care.
    pub universal_dental: bool,
    /// The universal public plan covers long-term custodial care.
    pub universal_long_term_care: bool,
}

impl Default for BenefitRules {
    /// The US as it is: Medicare has no dental benefit, most state Medicaid programs cover some adult dental care,
    /// and the proposals for universal coverage are not in force.
    fn default() -> Self {
        BenefitRules { reimburse_exchange_cost_sharing: false, medicaid_continuous_enrollment: false, medicaid_magi_annual_renewal: true, medicare_dental: false, medicaid_adult_dental: true, universal_dental: false, universal_long_term_care: false }
    }
}

impl BenefitRules {
    /// A universal plan that covers everything, including dental and long-term care (the usual single-payer proposal).
    pub fn comprehensive() -> BenefitRules {
        BenefitRules { reimburse_exchange_cost_sharing: false, medicaid_continuous_enrollment: false, medicaid_magi_annual_renewal: true, medicare_dental: true, medicaid_adult_dental: true, universal_dental: true, universal_long_term_care: true }
    }
}


/// Public coverage regime.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PublicCoverage {
    /// No government health coverage programs at all.
    None,
    /// The US as it is: each program independently switchable.
    CurrentUs {
        /// Medicare (age 65+, some disabled and end-stage renal disease).
        medicare: bool,
        /// Medicaid and CHIP (means-tested, state-run).
        medicaid: bool,
        /// ACA premium tax credits and cost-sharing reductions on exchange plans.
        aca_subsidies: bool,
    },
    /// One public insurer pays all providers; private duplicate coverage is irrelevant or banned.
    SinglePayer,
    /// A basic benefit package for everyone (Einav-Finkelstein), with private top-ups allowed.
    UniversalBasic,
    /// Everyone covered above a deductible (catastrophic coverage), private cover below it.
    UniversalCatastrophic {
        /// Size of the deductible below which the public plan pays nothing.
        deductible: Deductible,
    },
    /// Individual mandate plus income-scaled subsidies for private plans (Swiss or Dutch style).
    MandateSubsidy,
}

impl Default for PublicCoverage {
    fn default() -> Self {
        PublicCoverage::CurrentUs { medicare: true, medicaid: true, aca_subsidies: true }
    }
}

/// Deductible rule of a universal catastrophic plan.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Deductible {
    /// The same dollar deductible for everyone, per person per year.
    Flat {
        /// Annual deductible (cents).
        amount: Money,
    },
    /// Deductible = `max(threshold, rate x annual household income)` per year.
    IncomeScaled {
        /// Minimum deductible (cents).
        threshold: Money,
        /// Share of annual household income, `0..=1`.
        rate: f32,
    },
}

impl Deductible {
    /// Annual deductible for a household with the given annual income.
    pub fn amount_for(&self, household_income: Money) -> Money {
        match self {
            Deductible::Flat { amount } => *amount,
            Deductible::IncomeScaled { threshold, rate } => {
                household_income.non_negative().mul_f64(*rate as f64).max(*threshold)
            }
        }
    }
}

/// Tax treatment of health spending.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TaxPolicy {
    /// Income-based individual shared responsibility payment. Zero rates leave the legacy flat-only scenario in force.
    pub shared_responsibility: SharedResponsibility,
    /// Employer-paid premiums are excluded from employee taxable income.
    pub employer_exclusion: bool,
    /// Health savings account rules.
    pub hsa: HsaRules,
    /// Flat annual credit per person for buying coverage (cents; 0 = none).
    pub flat_credit: Money,
    /// If `true` the credit is paid even when it exceeds tax owed.
    pub flat_credit_refundable: bool,
}

impl Default for TaxPolicy {
    fn default() -> Self {
        TaxPolicy {
            shared_responsibility: Default::default(),
            employer_exclusion: true,
            hsa: HsaRules::default(),
            flat_credit: Money::ZERO,
            flat_credit_refundable: false,
        }
    }
}

/// Annual dollars and shares from the IRS individual shared responsibility worksheet.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SharedResponsibility {
    /// Rate of household income above the filing threshold.
    pub income_rate: f64,
    /// Single filer under 65. The joint threshold in the historical period was twice this amount.
    pub single_filing_threshold: u32,
    /// Unmarried filer with a dependent.
    pub head_filing_threshold: u32,
    /// National average bronze premium for one person per month.
    pub monthly_bronze_cap: u32,
    /// Required premium contribution above which coverage is unaffordable.
    pub affordability_share: f64,
}

impl SharedResponsibility {
    /// Annualized liability for members subject to the payment after coverage and affordability exemptions.
    pub fn annual_amount(&self, income: f64, filing_threshold: f64, flat: f64, adults: u32, children: u32) -> f64 {
        if adults + children == 0 || income <= filing_threshold { return 0.0; }
        let per_person = flat * (f64::from(adults) + 0.5 * f64::from(children)).min(3.0);
        let income_based = self.income_rate * (income - filing_threshold);
        let cap = 12.0 * f64::from(self.monthly_bronze_cap) * f64::from((adults + children).min(5));
        per_person.max(income_based).min(cap)
    }
}

/// Health savings account rules.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct HsaRules {
    /// HSAs exist (tax-free contributions and withdrawals for care).
    pub enabled: bool,
    /// `true` = HSAs require pairing with a high-deductible plan (current law).
    pub require_hdhp: bool,
    /// Multiplier on the statutory contribution limits in the parameters
    /// (`1.0` = current limits, `0.0` = no contributions, large = effectively unlimited).
    pub limit_multiplier: f32,
}

impl Default for HsaRules {
    fn default() -> Self {
        HsaRules { enabled: true, require_hdhp: true, limit_multiplier: 1.0 }
    }
}

/// How insurers may set premiums.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RatingRule {
    /// Premiums may reflect any risk factor, including health status and history.
    RiskRated,
    /// Age bands and tobacco only (ACA individual and small-group market).
    ModifiedCommunity,
    /// One premium for everyone in the pool regardless of age or health.
    PureCommunity,
}

/// A temporary marketplace enrollment opportunity, with inclusive simulation months.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MarketplaceWindow {
    /// First application month.
    pub first: Month,
    /// Last application month.
    pub last: Month,
    /// Postal codes of participating states. Empty applies to all households.
    #[serde(default)]
    pub states: Vec<String>,
}

/// Private insurance regulation.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct InsuranceRules {
    /// Upper age, exclusive, for covering a child living outside the policyholder's home on a group plan.
    /// Zero makes that option unavailable.
    pub nonresident_child_age_limit: u8,
    /// A dated opportunity to enroll in a marketplace plan without a qualifying event.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub marketplace_window: Option<MarketplaceWindow>,
    /// Premium-setting rule (the `community_rating` switch).
    pub community_rating: RatingRule,
    /// Insurers must sell to anyone who applies at the posted price.
    pub guaranteed_issue: bool,
    /// Plans must cover the essential-benefits package.
    pub essential_benefits: bool,
    /// Minimum medical loss ratio: share of premiums that must be spent on care
    /// (`0.0` = none; ACA: 0.80 individual and small group, 0.85 large group).
    pub mlr_min: f32,
    /// Contracts that pay on a change in the buyer's health status (Cochrane-style
    /// reclassification insurance) may be sold.
    pub health_status_insurance_legal: bool,
    /// Catastrophic plans limited to the young or hardship cases (current law).
    pub catastrophic_plan_restricted: bool,
    /// Short-term limited-duration plans restricted in length or renewability.
    pub short_term_restricted: bool,
    /// Insurers may not cancel coverage retroactively because of past illness
    /// or application errors (the `rescission_banned` switch).
    pub rescission_banned: bool,
}

impl Default for InsuranceRules {
    fn default() -> Self {
        InsuranceRules {
            nonresident_child_age_limit: 26,
            marketplace_window: None,
            community_rating: RatingRule::ModifiedCommunity,
            guaranteed_issue: true,
            essential_benefits: true,
            mlr_min: 0.80,
            health_status_insurance_legal: false,
            catastrophic_plan_restricted: true,
            short_term_restricted: true,
            rescission_banned: true,
        }
    }
}

/// All-payer rate setting.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RateSetting {
    /// Prices are negotiated or posted by providers.
    Off,
    /// Every payer pays a regulated schedule equal to this multiple of the Medicare rate.
    MedicareMultiple {
        /// Multiple of the Medicare schedule (1.0 = Medicare rates).
        multiple: f32,
    },
}

/// How care is priced.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PriceRules {
    /// Providers must publish prices (current law applies to hospitals).
    pub posted_prices: bool,
    /// Every payer, insured or not, pays the same price at a given provider.
    pub single_price_all_payers: bool,
    /// Insurers cap what they pay at a reference price for shoppable services.
    pub reference_pricing: bool,
    /// Regulated all-payer rates.
    pub all_payer_rate_setting: RateSetting,
    /// Same price for the same service in a hospital outpatient department
    /// as in an independent office.
    pub site_neutral: bool,
    /// Patients are protected from surprise out-of-network bills.
    pub surprise_billing_protection: bool,
}

impl Default for PriceRules {
    fn default() -> Self {
        PriceRules {
            posted_prices: true,
            single_price_all_payers: false,
            reference_pricing: false,
            all_payer_rate_setting: RateSetting::Off,
            site_neutral: false,
            surprise_billing_protection: true,
        }
    }
}

/// Nurse-practitioner scope of practice.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum NpScope {
    /// NPs need physician supervision everywhere.
    Restricted,
    /// Some independence, collaborative agreements required.
    Reduced,
    /// Full independent practice everywhere.
    Full,
    /// A share of regions allow full practice, the rest are restricted.
    Mixed {
        /// Share of regions with full practice, `0..=1`.
        full_share: f32,
    },
}

/// Recognition of out-of-state licences.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LicensingReciprocity {
    /// Each region licenses separately.
    None,
    /// Interstate compacts for some professions (current US).
    Compacts,
    /// Any licence is valid in every region.
    Universal,
}

/// How AI clinicians may be licensed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AiLicensing {
    /// AI may not deliver care.
    Prohibited,
    /// AI may deliver care under a licensed clinician's supervision (current US).
    SupervisedOnly,
    /// AI may be licensed to practise autonomously within a scope.
    Autonomous,
}

/// Rules on who may supply care.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SupplyRules {
    /// Share of regions that require certificate of need for new facilities,
    /// `0..=1` (current US: roughly 0.7).
    pub certificate_of_need: f32,
    /// New physician-owned hospitals banned from Medicare referrals (ACA).
    pub physician_owned_hospital_ban: bool,
    /// Nurse-practitioner scope.
    pub np_scope: NpScope,
    /// Recognition of out-of-state licences.
    pub licensing_reciprocity: LicensingReciprocity,
    /// Multiplier on funded residency slots (`1.0` = current cap).
    pub residency_cap_multiplier: f32,
    /// AI clinician rules.
    pub ai_clinician_licensing: AiLicensing,
    /// Drugs and devices approved by peer regulators (EMA etc.) may be sold without separate FDA approval.
    pub fda_reciprocity: bool,
}

impl Default for SupplyRules {
    fn default() -> Self {
        SupplyRules {
            certificate_of_need: 0.7,
            physician_owned_hospital_ban: true,
            np_scope: NpScope::Mixed { full_share: 0.5 },
            licensing_reciprocity: LicensingReciprocity::Compacts,
            residency_cap_multiplier: 1.0,
            ai_clinician_licensing: AiLicensing::SupervisedOnly,
            fda_reciprocity: false,
        }
    }
}

/// Emergency-care obligations.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct EmergencyRules {
    /// Hospitals with emergency departments must screen and stabilise anyone
    /// regardless of ability to pay (the bill still exists).
    pub emtala: bool,
}

impl Default for EmergencyRules {
    fn default() -> Self {
        EmergencyRules { emtala: true }
    }
}

/// Serde adapter that writes `Option<T>` as a table `{ kind = "none" }` or
/// `{ kind = "some", ...fields }`. TOML has no null, so a plain `Option` set to `None`
/// would vanish on write and come back as the default value on read.
mod opt_tagged {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    #[derive(Serialize, Deserialize)]
    #[serde(tag = "kind", rename_all = "snake_case")]
    enum Repr<T> {
        None,
        Some(T),
    }

    pub fn serialize<T: Serialize + Clone, S: Serializer>(v: &Option<T>, s: S) -> Result<S::Ok, S::Error> {
        match v {
            None => Repr::<T>::None.serialize(s),
            Some(x) => Repr::Some(x.clone()).serialize(s),
        }
    }

    pub fn deserialize<'de, T: Deserialize<'de>, D: Deserializer<'de>>(d: D) -> Result<Option<T>, D::Error> {
        Ok(match Repr::<T>::deserialize(d)? {
            Repr::None => None,
            Repr::Some(x) => Some(x),
        })
    }
}

/// An employer mandate (Affordable Care Act section 4980H style): large employers
/// that do not offer affordable coverage pay a penalty.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EmployerMandate {
    /// Applies to employers with at least this many full-time-equivalent employees.
    pub fte_threshold: u16,
    /// Hours per week at or above which a worker counts as full time.
    pub hours_threshold: u8,
    /// Annual penalty per full-time employee (cents) when coverage is not offered.
    pub penalty_per_fte: Money,
    /// Coverage is "affordable" if the worker's share of the cheapest self-only premium is at most this
    /// fraction of household income, `0..=1`.
    pub affordability_pct: f32,
}

/// COBRA-style continuation coverage after job loss.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct CobraRules {
    /// Months a former worker may stay on the employer plan.
    pub months: u8,
    /// Administrative fee as a fraction of the full premium on top of 100% (0.02 = pays 102%).
    pub admin_fee_pct: f32,
}

/// Rules on employers and employer-sponsored insurance.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct EmployerRules {
    /// Quote a pooled enrollment tier to workers in self-funded and 50+ employee group plans.
    pub pool_large_group_premiums: bool,
    /// Employer mandate; `None` = no mandate (TOML: `{ kind = "none" }` or `{ kind = "some", ... }`). Current US defaults are the 2026 ACA values
    /// (50 FTEs, 30 hours, $3,340 per FTE (Rev. Proc. 2025-26), 9.96% affordability (Rev. Proc. 2025-25)).
    /// Historical runs override these by year (see `calibration/policy_defaults_check.md`).
    #[serde(with = "opt_tagged")]
    pub mandate: Option<EmployerMandate>,
    /// State insurance mandates do not reach self-funded plans (ERISA preemption).
    pub erisa_preemption: bool,
    /// Employers may fund individual coverage arrangements (ICHRA) instead of a group plan.
    pub ichra_allowed: bool,
    /// Continuation coverage after job loss; `None` = none.
    #[serde(with = "opt_tagged")]
    pub cobra: Option<CobraRules>,
    /// Plans may not favour highly paid employees.
    pub nondiscrimination: bool,
}

impl Default for EmployerRules {
    fn default() -> Self {
        EmployerRules {
            pool_large_group_premiums: true,
            mandate: Some(EmployerMandate {
                fte_threshold: 50,
                hours_threshold: 30,
                penalty_per_fte: Money::from_whole_dollars(3_340),
                affordability_pct: 0.0996,
            }),
            erisa_preemption: true,
            ichra_allowed: true,
            cobra: Some(CobraRules { months: 18, admin_fee_pct: 0.02 }),
            nondiscrimination: true,
        }
    }
}

/// Advisor (broker, navigator) fee rules.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AdvisorFeeRules {
    /// Advisors may charge anything and take undisclosed commissions.
    Unregulated,
    /// Commissions and fees must be disclosed.
    Disclosed,
    /// Advisors paid by the buyer only; commissions banned.
    FiduciaryFeeOnly,
}

/// Consumer protection.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ConsumerProtection {
    /// Strength of fraud enforcement, `0..=1`: the share of fraudulent
    /// contracts or billing practices detected and penalised (0 = none).
    pub fraud_enforcement: f32,
    /// Advisor fee rules.
    pub advisor_fees: AdvisorFeeRules,
}

impl Default for ConsumerProtection {
    fn default() -> Self {
        ConsumerProtection { fraud_enforcement: 0.5, advisor_fees: AdvisorFeeRules::Disclosed }
    }
}

/// What catches people who end up without coverage or means.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SafetyNet {
    /// Nothing.
    None,
    /// Only voluntary charity and hospital charity care.
    #[default]
    CharityOnly,
    /// A funded backstop for people who could not have insured themselves
    /// (for example, accounts for children born sick), in addition to charity.
    BornSickBackstop,
    /// A means-tested public program of the Medicaid type.
    MedicaidLike,
}

impl Policy {
    /// The current US system (same as `Policy::default()`).
    pub fn current_us() -> Policy {
        Policy::default()
    }

    /// A mostly free market: no public programs, no tax preferences, no
    /// insurance mandates or price rules, minimal supply restrictions, charity
    /// only. EMTALA stays **on**; set `emergency.emtala = false` for the
    /// variant without it.
    pub fn free_market() -> Policy {
        Policy {
            coverage: PublicCoverage::None,
            tax: TaxPolicy {
                shared_responsibility: Default::default(),
                employer_exclusion: false,
                hsa: HsaRules { enabled: true, require_hdhp: false, limit_multiplier: 1000.0 },
                flat_credit: Money::ZERO,
                flat_credit_refundable: false,
            },
            insurance: InsuranceRules {
                nonresident_child_age_limit: 26,
                marketplace_window: None,
                community_rating: RatingRule::RiskRated,
                guaranteed_issue: false,
                essential_benefits: false,
                mlr_min: 0.0,
                health_status_insurance_legal: true,
                catastrophic_plan_restricted: false,
                short_term_restricted: false,
                rescission_banned: true,
            },
            prices: PriceRules {
                posted_prices: true,
                single_price_all_payers: false,
                reference_pricing: false,
                all_payer_rate_setting: RateSetting::Off,
                site_neutral: false,
                surprise_billing_protection: false,
            },
            supply: SupplyRules {
                certificate_of_need: 0.0,
                physician_owned_hospital_ban: false,
                np_scope: NpScope::Full,
                licensing_reciprocity: LicensingReciprocity::Universal,
                residency_cap_multiplier: 1000.0,
                ai_clinician_licensing: AiLicensing::Autonomous,
                fda_reciprocity: true,
            },
            emergency: EmergencyRules { emtala: true },
            employer: EmployerRules {
                pool_large_group_premiums: true,
                mandate: None,
                erisa_preemption: true,
                ichra_allowed: true,
                cobra: None,
                nondiscrimination: false,
            },
            consumer: ConsumerProtection { fraud_enforcement: 0.5, advisor_fees: AdvisorFeeRules::Disclosed },
            safety_net: SafetyNet::CharityOnly,
            benefits: BenefitRules { medicaid_adult_dental: false, ..BenefitRules::default() },
        }
    }

    /// Single payer: one public insurer, all-payer rates at Medicare level, no
    /// employer exclusion (nothing to exclude), no private coverage of covered services.
    pub fn single_payer() -> Policy {
        let mut p = Policy { coverage: PublicCoverage::SinglePayer, ..Policy::default() };
        p.tax.employer_exclusion = false;
        p.prices.all_payer_rate_setting = RateSetting::MedicareMultiple { multiple: 1.0 };
        p.prices.single_price_all_payers = true;
        p.safety_net = SafetyNet::None;
        p.benefits = BenefitRules::comprehensive();
        p.employer.mandate = None;
        p.employer.cobra = None;
        p
    }

    /// See [`capability_legal`].
    pub fn capability_legal(&self, cap: &Capability) -> Legality {
        capability_legal(self, cap)
    }

    /// Check ranges and combinations. Returns every problem found.
    pub fn validate(&self) -> Result<()> {
        let mut errs = Vec::new();
        let unit = |name: &str, v: f32, errs: &mut Vec<String>| {
            if !(0.0..=1.0).contains(&v) {
                errs.push(format!("{name} must be within 0..=1, got {v}"));
            }
        };
        if self.insurance.marketplace_window.as_ref().is_some_and(|w| w.first > w.last) {
            errs.push("marketplace_window must end on or after its first month".into());
        }
        let mandate = self.tax.shared_responsibility;
        if !(0.0..=1.0).contains(&mandate.income_rate) || !(0.0..=1.0).contains(&mandate.affordability_share)
            || mandate.income_rate > 0.0 && (mandate.single_filing_threshold == 0 || mandate.head_filing_threshold == 0 || mandate.monthly_bronze_cap == 0 || mandate.affordability_share == 0.0) {
            errs.push("tax.shared_responsibility needs valid rates and positive thresholds and cap when active".into());
        }
        unit("insurance.mlr_min", self.insurance.mlr_min, &mut errs);
        unit("supply.certificate_of_need", self.supply.certificate_of_need, &mut errs);
        unit("consumer.fraud_enforcement", self.consumer.fraud_enforcement, &mut errs);
        if let NpScope::Mixed { full_share } = self.supply.np_scope {
            unit("supply.np_scope.full_share", full_share, &mut errs);
        }
        if let PublicCoverage::UniversalCatastrophic { deductible } = &self.coverage {
            match deductible {
                Deductible::Flat { amount } if amount.is_negative() => {
                    errs.push("coverage.deductible.amount must be >= 0".into())
                }
                Deductible::IncomeScaled { threshold, rate } => {
                    if threshold.is_negative() {
                        errs.push("coverage.deductible.threshold must be >= 0".into());
                    }
                    unit("coverage.deductible.rate", *rate, &mut errs);
                }
                _ => {}
            }
        }
        if let Some(m) = &self.employer.mandate {
            unit("employer.mandate.affordability_pct", m.affordability_pct, &mut errs);
            if m.penalty_per_fte.is_negative() {
                errs.push("employer.mandate.penalty_per_fte must be >= 0".into());
            }
        }
        if self.supply.residency_cap_multiplier < 0.0 {
            errs.push("supply.residency_cap_multiplier must be >= 0".into());
        }
        if self.tax.hsa.limit_multiplier < 0.0 {
            errs.push("tax.hsa.limit_multiplier must be >= 0".into());
        }
        if self.tax.flat_credit.is_negative() {
            errs.push("tax.flat_credit must be >= 0".into());
        }
        if let RateSetting::MedicareMultiple { multiple } = self.prices.all_payer_rate_setting
            && multiple <= 0.0 {
                errs.push("prices.all_payer_rate_setting.multiple must be > 0".into());
            }
        if matches!(self.coverage, PublicCoverage::SinglePayer)
            && matches!(self.safety_net, SafetyNet::MedicaidLike)
        {
            errs.push("safety_net MedicaidLike is redundant under SinglePayer coverage".into());
        }
        if errs.is_empty() { Ok(()) } else { Err(Error::Invalid(errs)) }
    }
}

/// A partial policy: a TOML table holding only the fields to change, merged
/// into the policy in force. Tables merge key by key; a table containing a
/// `kind` key (an enum value such as `coverage`) **replaces** the existing
/// value wholesale, so switching `coverage.kind` never leaves stale fields.
///
/// ```toml
/// [[policy.changes]]
/// month = 120
/// label = "switch to single payer"
/// [policy.changes.patch.coverage]
/// kind = "single_payer"
/// [policy.changes.patch.tax]
/// employer_exclusion = false
/// ```
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PolicyPatch(pub toml::Table);

fn merge_tables(base: &mut toml::Table, patch: &toml::Table) {
    for (k, v) in patch {
        match (base.get_mut(k), v) {
            (Some(toml::Value::Table(b)), toml::Value::Table(p)) if !p.contains_key("kind") => merge_tables(b, p),
            _ => {
                base.insert(k.clone(), v.clone());
            }
        }
    }
}

impl PolicyPatch {
    /// A patch that changes nothing.
    pub fn empty() -> Self {
        PolicyPatch(toml::Table::new())
    }

    /// The patch that turns `from` into `to` (every top-level section that differs,
    /// whole). Convenient for built-in presets and tests.
    pub fn between(from: &Policy, to: &Policy) -> Result<PolicyPatch> {
        let f = toml::Table::try_from(from).map_err(|e| Error::TomlSer(e.to_string()))?;
        let t = toml::Table::try_from(to).map_err(|e| Error::TomlSer(e.to_string()))?;
        let mut out = toml::Table::new();
        for (k, v) in t {
            if f.get(&k) != Some(&v) {
                out.insert(k, v);
            }
        }
        // Sections hold whole values, so tag-bearing tables replace and others merge identically.
        Ok(PolicyPatch(out))
    }

    /// Apply the patch to `base`; errors on unknown fields or invalid results.
    pub fn apply(&self, base: &Policy) -> Result<Policy> {
        let mut t = toml::Table::try_from(base).map_err(|e| Error::TomlSer(e.to_string()))?;
        merge_tables(&mut t, &self.0);
        let p: Policy = t
            .try_into()
            .map_err(|e: toml::de::Error| Error::Toml { origin: "policy patch".into(), message: e.to_string() })?;
        p.validate()?;
        Ok(p)
    }
}

/// A scheduled policy change.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PolicyChange {
    /// Simulation month (counted from month 0 **including warm-up**) in which the change takes
    /// effect: that month is the first to run under the new policy. Use
    /// [`Scenario::warmup_months`](crate::scenario::Scenario::warmup_months) to place changes relative to measurement.
    pub month: Month,
    /// What changes (may be left out when only `param_overrides` change).
    #[serde(default)]
    pub patch: PolicyPatch,
    /// Description for logs and the UI.
    #[serde(default)]
    pub label: String,
    /// Parameter values that apply from this month on (key to value), for facts of the law that live in
    /// `params/` (the enhanced premium credits, Medicaid continuous enrollment, poverty guidelines). Each key
    /// must exist and the value must lie in the parameter's range; components re-read their parameters
    /// when the month arrives.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub param_overrides: BTreeMap<String, f64>,
}

#[derive(Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
#[derive(Default)]
struct RawTimeline {
    initial: Policy,
    changes: Vec<PolicyChange>,
}


/// The policy in force over time: an initial policy and dated changes.
/// Resolved once at construction, so [`policy_at`](PolicyTimeline::policy_at) is a cheap lookup.
/// Serialises as `{ initial = {...}, changes = [...] }`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "RawTimeline", into = "RawTimeline")]
pub struct PolicyTimeline {
    initial: Policy,
    changes: Vec<PolicyChange>,
    /// `(first month, policy)`, starting with `(Month 0, initial)`.
    resolved: Vec<(Month, Policy)>,
}

impl TryFrom<RawTimeline> for PolicyTimeline {
    type Error = Error;
    fn try_from(r: RawTimeline) -> Result<Self> {
        PolicyTimeline::new(r.initial, r.changes)
    }
}
impl From<PolicyTimeline> for RawTimeline {
    fn from(t: PolicyTimeline) -> Self {
        RawTimeline { initial: t.initial, changes: t.changes }
    }
}

impl Default for PolicyTimeline {
    fn default() -> Self {
        PolicyTimeline::constant(Policy::default())
    }
}

impl PolicyTimeline {
    /// A policy that never changes.
    pub fn constant(policy: Policy) -> Self {
        PolicyTimeline { resolved: vec![(Month::ZERO, policy.clone())], initial: policy, changes: vec![] }
    }

    /// Build and resolve a timeline. Changes are sorted by month (stable); every
    /// intermediate policy is validated.
    pub fn new(initial: Policy, mut changes: Vec<PolicyChange>) -> Result<Self> {
        initial.validate()?;
        changes.sort_by_key(|c| c.month);
        let mut resolved = vec![(Month::ZERO, initial.clone())];
        for c in &changes {
            let next = c.patch.apply(&resolved.last().expect("non-empty").1)?;
            resolved.push((c.month, next));
        }
        Ok(PolicyTimeline { initial, changes, resolved })
    }

    /// The policy before any change.
    pub fn initial(&self) -> &Policy {
        &self.initial
    }

    /// The scheduled changes, sorted by month.
    pub fn changes(&self) -> &[PolicyChange] {
        &self.changes
    }

    /// The policy in force during `month`.
    pub fn policy_at(&self, month: Month) -> &Policy {
        let i = self.resolved.partition_point(|(m, _)| *m <= month);
        &self.resolved[i.saturating_sub(1)].1
    }

    /// The change that takes effect exactly in `month` (the transition month), if any.
    pub fn change_at(&self, month: Month) -> Option<&PolicyChange> {
        self.changes.iter().rev().find(|c| c.month == month)
    }

    /// `true` if a change happens in `month`.
    pub fn changes_in(&self, month: Month) -> bool {
        self.change_at(month).is_some()
    }

    /// Check that all resolved policies are valid (already guaranteed by construction).
    pub fn validate(&self) -> Result<()> {
        self.resolved.iter().try_for_each(|(_, p)| p.validate())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_responsibility_worksheet_respects_exemptions_and_caps() {
        let rule = SharedResponsibility { income_rate: 0.025, single_filing_threshold: 10_400, head_filing_threshold: 13_400, monthly_bronze_cap: 272, affordability_share: 0.0816 };
        assert_eq!(rule.annual_amount(10_000.0, 10_400.0, 695.0, 1, 0), 0.0);
        assert_eq!(rule.annual_amount(110_400.0, 10_400.0, 695.0, 1, 0), 2500.0);
        assert_eq!(rule.annual_amount(24_000.0, 20_800.0, 695.0, 1, 1), 1042.5);
        assert_eq!(rule.annual_amount(24_000.0, 20_800.0, 695.0, 2, 6), 2085.0);
        assert_eq!(rule.annual_amount(1_000_000.0, 20_800.0, 695.0, 2, 6), 16_320.0);
        assert_eq!(rule.annual_amount(1_000_000.0, 10_400.0, 695.0, 0, 0), 0.0);
    }

    #[test]
    fn default_is_current_us_and_valid() {
        let p = Policy::default();
        assert_eq!(p, Policy::current_us());
        p.validate().unwrap();
        assert!(p.emergency.emtala);
        assert!(p.tax.employer_exclusion);
        assert!(matches!(p.coverage, PublicCoverage::CurrentUs { medicare: true, medicaid: true, aca_subsidies: true }));
        Policy::free_market().validate().unwrap();
        Policy::single_payer().validate().unwrap();
    }

    #[test]
    fn partial_toml_fills_defaults() {
        let p: Policy = toml::from_str(
            r#"
[emergency]
emtala = false

[coverage]
kind = "universal_catastrophic"
[coverage.deductible]
kind = "income_scaled"
threshold = 100000
rate = 0.1

[supply.np_scope]
kind = "full"
"#,
        )
        .unwrap();
        assert!(!p.emergency.emtala);
        assert!(p.tax.employer_exclusion, "untouched fields keep US defaults");
        assert_eq!(p.supply.np_scope, NpScope::Full);
        match &p.coverage {
            PublicCoverage::UniversalCatastrophic { deductible } => {
                // 10% of $60,000 = $6,000 > $1,000 threshold.
                assert_eq!(deductible.amount_for(Money::from_whole_dollars(60_000)), Money::from_whole_dollars(6_000));
                // Low income: threshold floor applies.
                assert_eq!(deductible.amount_for(Money::from_whole_dollars(5_000)), Money::from_whole_dollars(1_000));
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn toml_round_trip() {
        for p in [Policy::default(), Policy::free_market(), Policy::single_payer()] {
            let text = toml::to_string(&p).unwrap();
            let back: Policy = toml::from_str(&text).unwrap();
            assert_eq!(p, back, "round trip of:\n{text}");
        }
    }

    #[test]
    fn timeline_switches_policy() {
        let tl: PolicyTimeline = toml::from_str(
            r#"
[initial.emergency]
emtala = true

[[changes]]
month = 120
label = "single payer"
[changes.patch.coverage]
kind = "single_payer"
[changes.patch.tax]
employer_exclusion = false

[[changes]]
month = 60
label = "drop emtala"
[changes.patch.emergency]
emtala = false
"#,
        )
        .unwrap();
        assert_eq!(tl.changes()[0].month, Month(60), "sorted");
        assert!(tl.policy_at(Month(0)).emergency.emtala);
        assert!(tl.policy_at(Month(59)).emergency.emtala);
        assert!(!tl.policy_at(Month(60)).emergency.emtala);
        assert!(matches!(tl.policy_at(Month(119)).coverage, PublicCoverage::CurrentUs { .. }));
        let late = tl.policy_at(Month(120));
        assert_eq!(late.coverage, PublicCoverage::SinglePayer);
        assert!(!late.tax.employer_exclusion);
        assert!(!late.emergency.emtala, "earlier changes persist");
        assert!(late.tax.hsa.enabled, "untouched fields persist");
        assert_eq!(tl.change_at(Month(120)).unwrap().label, "single payer");
        assert!(tl.change_at(Month(121)).is_none());
        // Round trip.
        let text = toml::to_string(&tl).unwrap();
        assert_eq!(toml::from_str::<PolicyTimeline>(&text).unwrap(), tl, "{text}");
        // Bad patch is rejected at load.
        assert!(toml::from_str::<PolicyTimeline>("[[changes]]\nmonth=1\n[changes.patch.emergency]\nemtalaa=true\n").is_err());
    }

    #[test]
    fn employer_rules_patch_and_round_trip() {
        let base = Policy::default();
        assert!(base.employer.mandate.is_some() && base.employer.cobra.is_some());
        let patch: PolicyPatch = toml::from_str("[employer.mandate]\nkind = \"none\"\n[employer]\nichra_allowed = false\n").unwrap();
        let p = patch.apply(&base).unwrap();
        assert!(p.employer.mandate.is_none() && !p.employer.ichra_allowed);
        assert!(p.employer.cobra.is_some(), "untouched");
        let text = toml::to_string(&p).unwrap();
        assert_eq!(toml::from_str::<Policy>(&text).unwrap(), p);
    }

    #[test]
    fn patch_between_policies() {
        let (a, b) = (Policy::default(), Policy::free_market());
        let patch = PolicyPatch::between(&a, &b).unwrap();
        assert_eq!(patch.apply(&a).unwrap(), b);
        assert_eq!(PolicyPatch::empty().apply(&a).unwrap(), a);
    }

    #[test]
    fn capability_legality() {
        use crate::contract::ProductSpec;
        use crate::enterprise::PoolKind;
        let mut hs = ProductSpec::standard_major_medical("h");
        hs.trigger = Trigger::RiskReclassification { min_class: 8 };
        let cap = Capability::BearRisk { contract: hs };
        assert!(!Policy::default().capability_legal(&cap).is_allowed());
        assert!(Policy::free_market().capability_legal(&cap).is_allowed());
        let mut rr = ProductSpec::standard_major_medical("r");
        rr.pricing = Pricing::RiskRated;
        let cap = Capability::BearRisk { contract: rr };
        assert!(!Policy::default().capability_legal(&cap).is_allowed());
        assert!(Policy::free_market().capability_legal(&cap).is_allowed());
        let std = Capability::BearRisk { contract: ProductSpec::standard_major_medical("s") };
        assert!(Policy::default().capability_legal(&std).is_allowed());
        assert!(!Policy::single_payer().capability_legal(&std).is_allowed());
        let mut p = Policy::default();
        p.consumer.advisor_fees = AdvisorFeeRules::FiduciaryFeeOnly;
        assert!(!p.capability_legal(&Capability::Advise { fee_basis: FeeBasis::Commission }).is_allowed());
        assert!(p.capability_legal(&Capability::Advise { fee_basis: FeeBasis::FeeOnly }).is_allowed());
        let care = Capability::DeliverCare { services: vec![ServiceLine::InpatientSurgical], capacity_units: 1.0 };
        assert!(matches!(Policy::default().capability_legal(&care), Legality::Licensed { requirement } if requirement.contains("certificate")));
        assert!(matches!(Policy::free_market().capability_legal(&care), Legality::Licensed { requirement } if !requirement.contains("certificate")));
        let _ = PoolKind::Charity;
        assert_eq!(Policy::default().capability_legal(&Capability::Employ), Legality::Legal);
    }

    #[test]
    fn validation_collects_problems() {
        let mut p = Policy::default();
        p.insurance.mlr_min = 1.5;
        p.supply.certificate_of_need = -0.1;
        p.coverage = PublicCoverage::UniversalCatastrophic {
            deductible: Deductible::Flat { amount: Money(-1) },
        };
        match p.validate() {
            Err(Error::Invalid(v)) => assert_eq!(v.len(), 3, "{v:?}"),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn benefit_defaults_state_the_current_us_and_the_comprehensive_proposals() {
        let us = Policy::default().benefits;
        assert!(!us.medicare_dental && us.medicaid_adult_dental && !us.universal_dental && !us.universal_long_term_care);
        assert_eq!(Policy::single_payer().benefits, BenefitRules::comprehensive());
        assert!(!Policy::free_market().benefits.medicaid_adult_dental, "no public programs, no Medicaid dental");
        // A scenario file that leaves the table out gets the defaults; an unknown key is an error.
        let none: Policy = toml::from_str("").unwrap();
        assert_eq!(none.benefits, us);
        let set: Policy = toml::from_str("[benefits]\nmedicare_dental = true\n").unwrap();
        assert!(set.benefits.medicare_dental && set.benefits.medicaid_adult_dental);
        assert!(toml::from_str::<Policy>("[benefits]\nvision = true\n").is_err());
    }
}
