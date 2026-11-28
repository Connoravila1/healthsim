//! Decision interface (DESIGN.md sections 7 and 9).
//!
//! Every actor type asks for decisions through one serializable
//! request/response pair so any decider (rule-based, optimizer, learned, an
//! LLM behind a socket, or a replay from a log) can plug in:
//!
//! ```text
//! Decider::decide(&DecisionPoint, &DecisionRequest, &mut StreamRng) -> DecisionResponse
//! ```
//!
//! Requests are **self-describing**: they contain every fact the decider may
//! use (money, health summary, options with prices and terms) and nothing
//! about which scenario or policy label is running, so an LLM answers the
//! situation, not a political frame. They are compact, plain data, and
//! serialise to JSON.
//!
//! # Native fast path vs. external deciders
//!
//! Rule-based behaviour for hundreds of thousands of consumers should not
//! build a request per decision. Domain crates therefore implement their
//! rule-based logic natively and only build requests when
//! [`Ctx::deciders`](crate::ctx::Ctx::deciders) returns an external decider
//! for that actor (an optimizer, learned policy or LLM) for the person in
//! question (see [`DeciderSet::external`]).
//!
//! # Reproducibility
//!
//! A [`DecisionLog`] stores every decision keyed by
//! `(run_id, actor, period, hash of request)`. A [`ReplayDecider`] answers
//! from a log, so replays are identical. A [`LoggingDecider`] wraps a live
//! decider, records everything, and can reuse identical past decisions.
//! The rng handed to deciders is a `Decision`-kind stream and **never** a
//! health stream.

use crate::care::{ServiceLine, Urgency};
use crate::contract::ProductSpec;
use crate::employer::{
    Contribution, EmployerObjectives, EmployerPlan, Eligibility, Financials, Funding, Industry, LaborMarketPosition, PlanTier,
    Sector, SizeBand, WorkforceStats,
};
use crate::enterprise::{CapabilityLegality, EntryOpportunity, NewEnterprise};
use crate::error::{Error, Result};
use crate::ids::{EmployerId, EnterpriseId, FirmId, ProductId, ProviderId, RegionId};
use crate::people::{Sex, Traits};
use crate::rng::{StreamRng, hash_bytes};
use crate::scenario::{ActorKind, DeciderKind};
use crate::units::{Money, Month};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::{BufRead, Write};
use std::path::Path;
use std::sync::{Arc, Mutex};

// ---------------------------------------------------------------------------
// Shared view types
// ---------------------------------------------------------------------------

/// What a decider is told about a person.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PersonView {
    /// Age in whole years.
    pub age_years: u32,
    /// Sex.
    pub sex: Sex,
    /// Region.
    pub region: RegionId,
    /// People in the household.
    pub household_size: u8,
    /// Dependents on the same coverage decision (children, non-earning spouse).
    pub dependents: u8,
    /// Household annual income (cents).
    pub household_income: Money,
    /// Liquid assets (cents).
    pub assets: Money,
    /// Medical debt outstanding (cents).
    pub medical_debt: Money,
    /// Other debt outstanding (cents).
    pub other_debt: Money,
    /// Employment in words ("employed", "unemployed", "retired", ...).
    pub employment: String,
    /// Health as the person knows it.
    pub health: HealthView,
    /// Behavioural traits (an LLM is told them as a persona).
    pub traits: Traits,
}

/// Health summary visible to the person and to deciders.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HealthView {
    /// Risk decile 1..=10 (10 = highest expected cost).
    pub risk_class: u8,
    /// Disability weight 0..=1.
    pub disability: f32,
    /// Known chronic or active conditions, as plain names.
    pub conditions: Vec<String>,
    /// Self-assessed expected medical spending next year (cents).
    pub expected_annual_spend: Money,
}

/// Where a coverage option comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OptionSource {
    /// Offered by an employer.
    Employer,
    /// Bought on an exchange or marketplace.
    Marketplace,
    /// Bought directly from an insurer or firm.
    Direct,
    /// A public program the person is eligible for.
    Public,
    /// A spouse's or parent's employer plan.
    SpousePlan,
    /// Continuation coverage (COBRA) from a former employer.
    Cobra,
    /// Remaining uninsured.
    None,
}

/// One coverage choice.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CoverageOption {
    /// Index used in the response (stable within this request).
    pub id: u32,
    /// Product, if any (`None` for "stay uninsured").
    pub product: Option<ProductId>,
    /// Where it comes from.
    pub source: OptionSource,
    /// Name.
    pub name: String,
    /// Human-readable contract terms ([`ProductSpec::describe`] or a summary).
    pub terms: String,
    /// What the person pays per year after employer contribution and subsidies (cents).
    pub annual_premium_net: Money,
    /// Annual deductible (cents).
    pub deductible: Money,
    /// Coinsurance share paid by the member, `0..=1`.
    pub coinsurance: f32,
    /// Out-of-pocket maximum (cents).
    pub oop_max: Money,
    /// Share of local providers in network, `0..=1`.
    pub network_breadth: f32,
    /// `true` if this is what the person has now (the default if they do nothing).
    pub is_current: bool,
}

/// One coverage the person currently holds, as relevant to a care decision.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ActiveCoverage {
    /// Plan name.
    pub name: String,
    /// Deductible still to be met this year (cents).
    pub deductible_remaining: Money,
    /// Coinsurance share paid by the member.
    pub coinsurance: f32,
    /// Out-of-pocket room remaining this year (cents).
    pub oop_remaining: Money,
}

/// The care being considered.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CareDescription {
    /// Service line.
    pub service: ServiceLine,
    /// Urgency.
    pub urgency: Urgency,
    /// Condition in words.
    pub condition: String,
    /// Whether it makes sense to compare prices before buying.
    pub shoppable: bool,
    /// Months care can wait without extra harm.
    pub deferrable_months: u8,
    /// Plain-language description of what happens if care is skipped
    /// (e.g. "risk of death about 5%, permanent disability likely").
    pub risk_if_forgone: String,
}

/// One place to get the care.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CareOption {
    /// Index used in the response.
    pub id: u32,
    /// Provider.
    pub provider: Option<ProviderId>,
    /// Name or type ("urban hospital", "telehealth clinic").
    pub name: String,
    /// Full price (cents), as known to the patient (`None` if not posted or quoted).
    pub price: Option<Money>,
    /// Expected patient cost after insurance (cents), if computable.
    pub patient_cost_estimate: Option<Money>,
    /// In network for the person's coverage.
    pub in_network: bool,
    /// Expected wait in months.
    pub wait_months: f32,
    /// Perceived quality `0..=1`: the provider's observed reputation, never its latent quality.
    pub quality: f32,
}

/// A bill the person owes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BillView {
    /// Creditor in words ("St. Mary's Hospital", "collection agency").
    pub creditor: String,
    /// Amount owed (cents).
    pub amount: Money,
    /// Months overdue.
    pub months_overdue: u8,
    /// Whether the bill is in collections.
    pub in_collections: bool,
}

/// What a provider is told about itself.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProviderView {
    /// Provider id.
    pub id: ProviderId,
    /// Kind in words ("independent primary care", "hospital system").
    pub kind: String,
    /// Region.
    pub region: RegionId,
    /// Share of capacity used last year, `0..=1+` (above 1 = queues).
    pub utilization: f32,
    /// Cash on hand (cents).
    pub cash: Money,
    /// Share of revenue from each payer type: private, public, self-pay, charity.
    pub payer_mix: [f32; 4],
}

/// A competitor's visible price.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CompetitorPrice {
    /// Their price per unit (cents).
    pub price: Money,
    /// Their capacity utilisation `0..=1+`, if known.
    pub utilization: Option<f32>,
}

/// Constraints a price decision must respect.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PriceConstraints {
    /// Hard cap per unit (cents) if prices are regulated.
    pub max_price: Option<Money>,
    /// Price must be published.
    pub must_post: bool,
    /// One price for all payers.
    pub single_price: bool,
}

/// A product the firm already sells.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProductSummary {
    /// Product id.
    pub id: ProductId,
    /// Contract terms in words.
    pub terms: String,
    /// Current enrollees.
    pub enrollees: u32,
    /// Annual premium charged (cents).
    pub annual_premium: Money,
    /// Claims paid divided by premiums collected, last year.
    pub loss_ratio: f32,
    /// Profit last year (cents; negative = loss).
    pub profit: Money,
}

/// What a firm is told about itself.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FirmView {
    /// Firm id.
    pub id: FirmId,
    /// Capital (cents).
    pub capital: Money,
    /// Products currently sold.
    pub products: Vec<ProductSummary>,
    /// Cost of launching a new product (cents).
    pub launch_cost: Money,
    /// Number of competitor firms.
    pub competitors: u32,
}

/// The benefits an employer has now.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CurrentBenefits {
    /// Funding mode.
    pub funding: Funding,
    /// Plan menu.
    pub plan_menu: Vec<EmployerPlan>,
    /// Premium contribution.
    pub contribution: Contribution,
    /// Eligibility.
    pub eligibility: Eligibility,
    /// Waiting period in days.
    pub waiting_period_days: u16,
    /// Enrolled employees.
    pub enrolled: u32,
    /// Total annual employer cost of the benefit (cents).
    pub annual_cost: Money,
}

/// How past cost changes were passed on, so the decider sees its own history.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PassThroughState {
    /// Change in the total premium (or self-funded cost) per enrollee last year, as a fraction.
    pub last_premium_change: f32,
    /// Change in average wages last year beyond the market, as a fraction.
    pub last_wage_adjustment: f32,
    /// Running estimate of the share of premium changes that has been passed to wages, `0..=1`.
    pub pass_through_estimate: f32,
}

/// What an employer is told about itself.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EmployerView {
    /// Employer id.
    pub id: EmployerId,
    /// Size band.
    pub size_band: SizeBand,
    /// Sector of the economy.
    pub industry: Industry,
    /// Private, public or nonprofit.
    pub sector: Sector,
    /// Share of workers under a union contract.
    pub unionized_share: f32,
    /// Workforce statistics.
    pub workforce: WorkforceStats,
    /// Finances.
    pub finances: Financials,
    /// Labour-market position.
    pub labor_market: LaborMarketPosition,
    /// What it is trying to achieve.
    pub objectives: EmployerObjectives,
    /// Current benefits, if any.
    pub current: Option<CurrentBenefits>,
    /// Pass-through history.
    pub pass_through: PassThroughState,
    /// Whether an employer mandate applies to it, with the penalty if it does not offer
    /// (cents per year in total; `None` = no mandate).
    pub mandate_penalty_if_no_offer: Option<Money>,
}

/// A quote from a carrier, TPA, stop-loss insurer or ICHRA administrator.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BenefitQuote {
    /// Who quotes.
    pub source: EnterpriseId,
    /// What kind of arrangement it supports.
    pub funding: Funding,
    /// Plan option the quote is for (terms in `option`).
    pub option: CoverageOption,
    /// Plan design family.
    pub tier: PlanTier,
    /// Premium for self-only coverage, per enrollee per year (cents); for self-funded, the
    /// expected claims plus fees.
    pub annual_cost_single: Money,
    /// Premium for family coverage per enrollee per year (cents).
    pub annual_cost_family: Money,
    /// Fixed administrative fee per covered member per month (cents), for TPAs and similar.
    pub admin_fee_per_member_month: Money,
    /// Stop-loss premium per year (cents), for self-funded quotes.
    pub stop_loss_premium: Money,
    /// Plain-language note (what the carrier says about experience rating, renewal, and so on).
    pub note: String,
}

/// A worker's job as seen by a decider.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct JobView {
    /// Annual wage (cents).
    pub wage_annual: Money,
    /// Weekly hours.
    pub hours_per_week: u8,
    /// Months at the employer.
    pub tenure_months: u32,
    /// Occupation class.
    pub occupation_class: u8,
    /// Union member.
    pub union_member: bool,
    /// Marginal tax rate `0..=1` (prices the tax exclusion of employer premiums).
    pub marginal_tax_rate: f32,
    /// Size band of the employer.
    pub employer_size: SizeBand,
}

/// A job offer being weighed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct JobOfferView {
    /// Offered annual wage (cents).
    pub wage_annual: Money,
    /// Offered weekly hours.
    pub hours_per_week: u8,
    /// Coverage the new job would give after the waiting period, if any.
    pub benefits: Option<CoverageOption>,
    /// Waiting period before coverage starts, days.
    pub waiting_period_days: u16,
    /// Employer size band.
    pub employer_size: SizeBand,
    /// Plain-language note ("requires moving to another region", and so on).
    pub note: String,
}

// ---------------------------------------------------------------------------
// Requests and responses
// ---------------------------------------------------------------------------

/// Who is deciding, and when. The same data that keys the [`DecisionLog`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ActorRef {
    /// Kind of actor.
    pub kind: ActorKind,
    /// Actor index (person, employer, provider, firm id, raw).
    pub id: u64,
}

/// Where in a run a decision occurs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct DecisionPoint {
    /// Unique id of the run (see [`run_id`](crate::ctx::run_id)).
    pub run_id: u64,
    /// The decider.
    pub actor: ActorRef,
    /// The month of the decision.
    pub period: Month,
}

/// A question for a decider.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum DecisionRequest {
    /// A consumer picks coverage at enrollment (respond [`Action::Coverage`]).
    ChooseCoverage {
        /// The decision maker.
        person: PersonView,
        /// Options, including "uninsured". At least one.
        options: Vec<CoverageOption>,
    },
    /// A consumer decides whether and where to get care (respond [`Action::Care`]).
    SeekCare {
        /// The patient.
        person: PersonView,
        /// What is needed.
        need: CareDescription,
        /// Coverage in force.
        coverage: Vec<ActiveCoverage>,
        /// Places to go; may be empty (nowhere to go).
        options: Vec<CareOption>,
    },
    /// A consumer with unpaid bills decides what to do (respond [`Action::Pay`]).
    PayOrDefault {
        /// The debtor.
        person: PersonView,
        /// Bills owed.
        bills: Vec<BillView>,
        /// Whether a bankruptcy filing is possible now (not barred by a recent one).
        can_file_bankruptcy: bool,
        /// Whether a charity application is possible.
        can_seek_charity: bool,
        /// Whether crowdfunding is possible.
        can_crowdfund: bool,
    },
    /// A provider sets the price of a service (respond [`Action::Price`]).
    SetPrice {
        /// The provider.
        provider: ProviderView,
        /// Service.
        service: ServiceLine,
        /// Current price per unit (cents).
        current_price: Money,
        /// Own cost per unit (cents).
        cost_per_unit: Money,
        /// Units sold last year.
        units_last_year: u64,
        /// Visible competitor prices.
        competitors: Vec<CompetitorPrice>,
        /// Rules that bind.
        constraints: PriceConstraints,
    },
    /// An insurer or product firm reviews its offering (respond [`Action::Product`]).
    DesignProduct {
        /// The firm.
        firm: FirmView,
        /// Building blocks the legal rules allow, as plain text for the decider.
        legal_notes: Vec<String>,
        /// A starting design the decider may modify.
        template: ProductSpec,
    },
    /// An employer decides what benefit to offer (respond [`Action::Benefits`]):
    /// whether to offer, how to fund it, which plans, how much to pay, who is eligible,
    /// and how wages adjust.
    OfferBenefits {
        /// The employer, with its objectives, workforce and history.
        employer: EmployerView,
        /// Quotes from carriers, TPAs, stop-loss insurers and ICHRA administrators.
        quotes: Vec<BenefitQuote>,
        /// Whether ICHRA arrangements are allowed.
        ichra_allowed: bool,
        /// Whether state mandates skip self-funded plans (ERISA).
        erisa_preemption: bool,
    },
    /// A worker chooses among the employer's plans, a spouse's plan, the marketplace, or
    /// no coverage (respond [`Action::Coverage`]). Options carry their `source`.
    ChooseEmployerPlan {
        /// The worker and household.
        person: PersonView,
        /// The worker's job.
        job: JobView,
        /// Options after the employer's contribution, including "decline".
        options: Vec<CoverageOption>,
        /// Whether family coverage is being chosen (dependents on the plan).
        family: bool,
    },
    /// A worker weighs an outside job offer against the current job and its coverage
    /// (respond [`Action::Job`]): the job-lock decision.
    ConsiderJobChange {
        /// The worker and household.
        person: PersonView,
        /// The current job.
        current_job: JobView,
        /// Current employer coverage, if any.
        current_benefits: Option<CoverageOption>,
        /// The offer.
        offer: JobOfferView,
        /// Months the worker has already stayed mainly for coverage.
        job_lock_months: u16,
    },
    /// An entrepreneur considers founding an enterprise (respond [`Action::Found`]).
    /// Free to combine any legal capabilities into a new business model.
    FoundEnterprise {
        /// Openings the market shows: underserved segments, margins, incumbents.
        signals: Vec<EntryOpportunity>,
        /// Every capability kind with its legal status under current rules.
        legal_capabilities: Vec<CapabilityLegality>,
        /// Capital available to the founders (cents).
        founder_capital: Money,
        /// Descriptions of existing business models, so the founder can differentiate.
        existing_models: Vec<String>,
    },
    /// Anything else: a free-form menu (respond [`Action::Choice`]).
    Custom {
        /// What the question is, in words.
        prompt: String,
        /// Structured facts.
        facts: serde_json::Value,
        /// Choices.
        options: Vec<String>,
    },
}

/// How a person decides on care.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CareChoice {
    /// Go to the option with this `id`.
    Go {
        /// Option id.
        option: u32,
    },
    /// Put it off for this many months, then decide again.
    Defer {
        /// Months to wait.
        months: u8,
    },
    /// Do without.
    Forgo,
}

/// Debt-handling decision.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PayDecision {
    /// Amount to pay now across all bills (cents; capped by assets by the caller).
    pub pay: Money,
    /// File for bankruptcy.
    pub file_bankruptcy: bool,
    /// Apply for charity aid.
    pub seek_charity: bool,
    /// Start a crowdfunding appeal.
    pub crowdfund: bool,
}

/// Product management decision.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[allow(clippy::large_enum_variant)] // decisions are rare; boxing would complicate the plain-data contract
pub enum ProductAction {
    /// Keep everything as it is.
    Keep,
    /// Launch a new product at an annual premium.
    Launch {
        /// The design.
        spec: ProductSpec,
        /// Annual premium for a standard enrollee (cents).
        annual_premium: Money,
    },
    /// Withdraw a product.
    Retire {
        /// Product to retire.
        product: ProductId,
    },
    /// Re-price a product.
    Reprice {
        /// Product to re-price.
        product: ProductId,
        /// New annual premium for a standard enrollee (cents).
        annual_premium: Money,
    },
}

/// Employer benefit decision.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BenefitsOffer {
    /// Offer coverage at all.
    pub offer: bool,
    /// Funding mode (with the chosen carrier, TPA, stop-loss, allowance or providers).
    pub funding: Funding,
    /// Plan menu.
    pub plan_menu: Vec<EmployerPlan>,
    /// Premium contribution.
    pub contribution: Contribution,
    /// Eligibility rules.
    pub eligibility: Eligibility,
    /// Waiting period in days.
    pub waiting_period_days: u16,
    /// Change in wages as a fraction (negative = wages cut to pay for benefits).
    pub wage_adjustment: f32,
}

/// The decision itself.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
#[allow(clippy::large_enum_variant)] // decisions are rare; boxing would complicate the plain-data contract
pub enum Action {
    /// Chosen coverage option id.
    Coverage {
        /// Option id.
        option: u32,
    },
    /// Care choice.
    Care(CareChoice),
    /// Debt handling.
    Pay(PayDecision),
    /// New price per unit (cents).
    Price {
        /// The price.
        price: Money,
    },
    /// Product action.
    Product(ProductAction),
    /// Employer benefit.
    Benefits(BenefitsOffer),
    /// Result of `ConsiderJobChange`: take the new job or stay.
    Job {
        /// `true` to take the new job.
        accept: bool,
    },
    /// Result of `FoundEnterprise`: the new enterprise, or `None` to not found one.
    /// Wire form: `{"type": "found", "enterprise": {..} | null}`.
    Found {
        /// The enterprise to found, or `None` to not found one.
        enterprise: Option<NewEnterprise>,
    },
    /// Index into a `Custom` request's options.
    Choice {
        /// Chosen index.
        index: usize,
    },
}

/// A decider's answer: the action and optionally why.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DecisionResponse {
    /// The decision.
    pub action: Action,
    /// Free-text reason (LLM deciders show their reasoning here; not used by the model).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

impl DecisionResponse {
    /// A response with no reason.
    pub fn new(action: Action) -> Self {
        DecisionResponse { action, reason: None }
    }
}

/// Canonical hash of a request: FNV/splitmix over its JSON. Stable across
/// runs and platforms. Two requests with the same facts hash identically.
pub fn request_hash(req: &DecisionRequest) -> u64 {
    // Struct fields serialise in declaration order, so this is canonical.
    let bytes = serde_json::to_vec(req).expect("requests always serialise");
    hash_bytes(&bytes)
}

/// Anything that can answer [`DecisionRequest`]s.
///
/// `rng` is a `Decision`-kind stream the caller derived for this actor and
/// period; deciders that need randomness (choice noise, tie-breaks) draw
/// from it and never from anywhere else.
pub trait Decider: Send + Sync {
    /// Answer one request.
    fn decide(&self, at: &DecisionPoint, req: &DecisionRequest, rng: &mut StreamRng) -> DecisionResponse;
}

/// A decider that gives a fixed answer chosen by a function (for tests and simple baselines).
pub struct FnDecider<F>(pub F)
where
    F: Fn(&DecisionPoint, &DecisionRequest, &mut StreamRng) -> DecisionResponse + Send + Sync;

impl<F> Decider for FnDecider<F>
where
    F: Fn(&DecisionPoint, &DecisionRequest, &mut StreamRng) -> DecisionResponse + Send + Sync,
{
    fn decide(&self, at: &DecisionPoint, req: &DecisionRequest, rng: &mut StreamRng) -> DecisionResponse {
        (self.0)(at, req, rng)
    }
}

// ---------------------------------------------------------------------------
// Decider registry
// ---------------------------------------------------------------------------

/// Per-actor-kind external deciders available to a run. `None` for a kind
/// means "use the domain crate's native rule-based logic".
#[derive(Clone, Default)]
pub struct DeciderSet {
    consumer: Option<Arc<dyn Decider>>,
    insurer: Option<Arc<dyn Decider>>,
    provider: Option<Arc<dyn Decider>>,
    employer: Option<Arc<dyn Decider>>,
    firm: Option<Arc<dyn Decider>>,
    /// Number of consumers (by id order) routed to the external consumer decider (LLM sample); `None` = all.
    consumer_sample: Option<u32>,
    /// Modules requested by the scenario (for the run manifest).
    kinds: Option<crate::scenario::DeciderAssignment>,
}

impl std::fmt::Debug for DeciderSet {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DeciderSet")
            .field("consumer", &self.consumer.is_some())
            .field("insurer", &self.insurer.is_some())
            .field("provider", &self.provider.is_some())
            .field("employer", &self.employer.is_some())
            .field("firm", &self.firm.is_some())
            .field("consumer_sample", &self.consumer_sample)
            .finish()
    }
}

impl DeciderSet {
    /// All native rule-based logic.
    pub fn native() -> Self {
        Self::default()
    }

    /// Install an external decider for an actor kind. For `Consumer`, `sample`
    /// is how many consumers (those with the lowest hash order, chosen by
    /// [`DeciderSet::consumer_uses_external`]) it handles; `None` = all.
    pub fn set(&mut self, kind: ActorKind, decider: Arc<dyn Decider>, sample: Option<u32>) {
        match kind {
            ActorKind::Consumer => {
                self.consumer = Some(decider);
                self.consumer_sample = sample;
            }
            ActorKind::Insurer => self.insurer = Some(decider),
            ActorKind::Provider => self.provider = Some(decider),
            ActorKind::Employer => self.employer = Some(decider),
            ActorKind::Firm => self.firm = Some(decider),
        }
    }

    /// Record which modules the scenario asked for (informational).
    pub fn with_assignment(mut self, a: crate::scenario::DeciderAssignment) -> Self {
        self.kinds = Some(a);
        self
    }

    /// The scenario's requested modules, if recorded.
    pub fn assignment(&self) -> Option<&crate::scenario::DeciderAssignment> {
        self.kinds.as_ref()
    }

    /// The external decider for a kind, if any.
    pub fn external(&self, kind: ActorKind) -> Option<&Arc<dyn Decider>> {
        match kind {
            ActorKind::Consumer => self.consumer.as_ref(),
            ActorKind::Insurer => self.insurer.as_ref(),
            ActorKind::Provider => self.provider.as_ref(),
            ActorKind::Employer => self.employer.as_ref(),
            ActorKind::Firm => self.firm.as_ref(),
        }
    }

    /// `true` if this consumer's decisions go to the external consumer decider.
    /// The sampled set is a fixed pseudo-random subset by consumer id (stable
    /// across scenarios and runs with the same `seed`) so matched twins can be
    /// identified; with `sample = Some(k)` out of `population` consumers each
    /// is selected with probability `k / population`.
    pub fn consumer_uses_external(&self, seed: u64, person: u64, population: u64) -> bool {
        if self.consumer.is_none() {
            return false;
        }
        match self.consumer_sample {
            None => true,
            Some(k) => {
                let h = crate::rng::hash_combine(crate::rng::hash_combine(seed, 0x6c6c6d), person);
                (h as f64 / u64::MAX as f64) * (population.max(1) as f64) < k as f64
            }
        }
    }

    /// Convenience: what the scenario asked for a kind.
    pub fn requested(&self, kind: ActorKind) -> Option<&DeciderKind> {
        self.kinds.as_ref().map(|k| k.get(kind))
    }
}

// ---------------------------------------------------------------------------
// Decision log
// ---------------------------------------------------------------------------

/// Key under which a decision is stored and found again.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct DecisionKey {
    /// Run id.
    pub run_id: u64,
    /// Actor.
    pub actor: ActorRef,
    /// Month.
    pub period: Month,
    /// [`request_hash`] of the request.
    pub request_hash: u64,
}

impl DecisionKey {
    /// Key for a point and request.
    pub fn new(at: &DecisionPoint, req: &DecisionRequest) -> Self {
        DecisionKey { run_id: at.run_id, actor: at.actor, period: at.period, request_hash: request_hash(req) }
    }
}

/// One line of the log.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DecisionRecord {
    /// Run id, as lower-case hex (hex keeps 64-bit values safe in JSON consumers).
    pub run_id: String,
    /// Actor.
    pub actor: ActorRef,
    /// Month.
    pub period: Month,
    /// Request hash as hex.
    pub request_hash: String,
    /// The request (kept for audit and for replay by exact match).
    pub request: DecisionRequest,
    /// The response.
    pub response: DecisionResponse,
}

fn hex(v: u64) -> String {
    format!("{v:016x}")
}

impl DecisionRecord {
    /// Build a record.
    pub fn new(at: &DecisionPoint, req: &DecisionRequest, response: DecisionResponse) -> Self {
        DecisionRecord {
            run_id: hex(at.run_id),
            actor: at.actor,
            period: at.period,
            request_hash: hex(request_hash(req)),
            request: req.clone(),
            response,
        }
    }

    fn key(&self) -> Option<DecisionKey> {
        Some(DecisionKey {
            run_id: u64::from_str_radix(&self.run_id, 16).ok()?,
            actor: self.actor,
            period: self.period,
            request_hash: u64::from_str_radix(&self.request_hash, 16).ok()?,
        })
    }
}

/// Append-only log of decisions with an index for replay.
///
/// The first record for a key is the one replayed; later identical keys are
/// kept in the file but ignored for lookup.
#[derive(Clone, Debug, Default)]
pub struct DecisionLog {
    records: Vec<DecisionRecord>,
    index: HashMap<DecisionKey, usize>,
}

impl DecisionLog {
    /// An empty log.
    pub fn new() -> Self {
        Self::default()
    }

    /// Append a record.
    pub fn append(&mut self, rec: DecisionRecord) {
        if let Some(k) = rec.key() {
            self.index.entry(k).or_insert(self.records.len());
        }
        self.records.push(rec);
    }

    /// Record a decision.
    pub fn record(&mut self, at: &DecisionPoint, req: &DecisionRequest, response: DecisionResponse) {
        self.append(DecisionRecord::new(at, req, response));
    }

    /// The logged response for this exact situation, if any.
    pub fn lookup(&self, at: &DecisionPoint, req: &DecisionRequest) -> Option<&DecisionResponse> {
        self.index.get(&DecisionKey::new(at, req)).map(|&i| &self.records[i].response)
    }

    /// All records in append order.
    pub fn records(&self) -> &[DecisionRecord] {
        &self.records
    }

    /// Number of records.
    pub fn len(&self) -> usize {
        self.records.len()
    }

    /// `true` if empty.
    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }

    /// Write as JSON lines, one record per line.
    pub fn write_jsonl<W: Write>(&self, mut w: W) -> Result<()> {
        for r in &self.records {
            serde_json::to_writer(&mut w, r)?;
            w.write_all(b"\n").map_err(|e| Error::io("<writer>", e))?;
        }
        Ok(())
    }

    /// Read JSON lines (blank lines are skipped).
    pub fn read_jsonl<R: BufRead>(r: R) -> Result<Self> {
        let mut log = DecisionLog::new();
        for line in r.lines() {
            let line = line.map_err(|e| Error::io("<reader>", e))?;
            if line.trim().is_empty() {
                continue;
            }
            log.append(serde_json::from_str(&line)?);
        }
        Ok(log)
    }

    /// Write to a file (creating or truncating it).
    pub fn save(&self, path: impl AsRef<Path>) -> Result<()> {
        let path = path.as_ref();
        let f = std::fs::File::create(path).map_err(|e| Error::io(path, e))?;
        self.write_jsonl(std::io::BufWriter::new(f))
    }

    /// Read from a file.
    pub fn load(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref();
        let f = std::fs::File::open(path).map_err(|e| Error::io(path, e))?;
        Self::read_jsonl(std::io::BufReader::new(f))
    }
}

/// Answers from a [`DecisionLog`]. When a decision is not in the log it uses
/// `fallback`, or panics if none is set (a replay that diverges from its log
/// is a bug that must not pass silently).
pub struct ReplayDecider {
    log: DecisionLog,
    fallback: Option<Box<dyn Decider>>,
    misses: std::sync::atomic::AtomicU64,
}

impl ReplayDecider {
    /// Strict replay: any miss panics.
    pub fn strict(log: DecisionLog) -> Self {
        ReplayDecider { log, fallback: None, misses: Default::default() }
    }

    /// Replay with a live decider for decisions not in the log.
    pub fn with_fallback(log: DecisionLog, fallback: Box<dyn Decider>) -> Self {
        ReplayDecider { log, fallback: Some(fallback), misses: Default::default() }
    }

    /// Number of decisions that were not in the log.
    pub fn misses(&self) -> u64 {
        self.misses.load(std::sync::atomic::Ordering::Relaxed)
    }
}

impl Decider for ReplayDecider {
    fn decide(&self, at: &DecisionPoint, req: &DecisionRequest, rng: &mut StreamRng) -> DecisionResponse {
        if let Some(r) = self.log.lookup(at, req) {
            return r.clone();
        }
        self.misses.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        match &self.fallback {
            Some(f) => f.decide(at, req, rng),
            None => panic!(
                "replay miss: no logged decision for run {:016x}, actor {:?}, {} (request hash {:016x})",
                at.run_id,
                at.actor,
                at.period,
                request_hash(req)
            ),
        }
    }
}

/// Wraps a decider, recording every decision in a log. With
/// `reuse_identical`, a decision already logged for exactly the same
/// situation is returned instead of asking the inner decider again (saves
/// LLM calls; identical situations get identical answers).
pub struct LoggingDecider<D: Decider> {
    inner: D,
    log: Mutex<DecisionLog>,
    reuse_identical: bool,
}

impl<D: Decider> LoggingDecider<D> {
    /// Wrap `inner`, starting from an empty log.
    pub fn new(inner: D, reuse_identical: bool) -> Self {
        Self::with_log(inner, DecisionLog::new(), reuse_identical)
    }

    /// Wrap `inner`, continuing an existing log.
    pub fn with_log(inner: D, log: DecisionLog, reuse_identical: bool) -> Self {
        LoggingDecider { inner, log: Mutex::new(log), reuse_identical }
    }

    /// Take the log, leaving an empty one behind.
    pub fn take_log(&self) -> DecisionLog {
        std::mem::take(&mut *self.log.lock().expect("decision log poisoned"))
    }

    /// Clone of the current log.
    pub fn snapshot(&self) -> DecisionLog {
        self.log.lock().expect("decision log poisoned").clone()
    }
}

impl<D: Decider> Decider for LoggingDecider<D> {
    fn decide(&self, at: &DecisionPoint, req: &DecisionRequest, rng: &mut StreamRng) -> DecisionResponse {
        if self.reuse_identical
            && let Some(r) = self.log.lock().expect("decision log poisoned").lookup(at, req) {
                return r.clone();
            }
        let resp = self.inner.decide(at, req, rng);
        self.log.lock().expect("decision log poisoned").record(at, req, resp.clone());
        resp
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn found_action_round_trips_through_json() {
        let r = DecisionResponse { action: Action::Found { enterprise: None }, reason: Some("no gap".into()) };
        let j = serde_json::to_string(&r).unwrap();
        assert!(j.contains("\"enterprise\":null"), "{j}");
        let back: DecisionResponse = serde_json::from_str(&j).unwrap();
        assert_eq!(back, r);
    }

    use super::*;
    use crate::rng::{StreamKind, stream};

    fn person() -> PersonView {
        PersonView {
            age_years: 41,
            sex: Sex::Male,
            region: RegionId(2),
            household_size: 3,
            dependents: 2,
            household_income: Money::from_whole_dollars(72_000),
            assets: Money::from_whole_dollars(4_000),
            medical_debt: Money::ZERO,
            other_debt: Money::from_whole_dollars(9_000),
            employment: "employed".into(),
            health: HealthView {
                risk_class: 6,
                disability: 0.0,
                conditions: vec!["type 2 diabetes".into()],
                expected_annual_spend: Money::from_whole_dollars(6_000),
            },
            traits: Traits::default(),
        }
    }

    fn employer_requests() -> Vec<DecisionRequest> {
        use crate::employer::{Employer, WorkforceStats};
        let job = JobView {
            wage_annual: Money::from_whole_dollars(50_000),
            hours_per_week: 40,
            tenure_months: 30,
            occupation_class: 3,
            union_member: false,
            marginal_tax_rate: 0.22,
            employer_size: SizeBand::Mid,
        };
        let opt = match coverage_request(2000) {
            DecisionRequest::ChooseCoverage { options, .. } => options,
            _ => unreachable!(),
        };
        let e = Employer::new(EmployerId(1), Industry(4), Sector::Private, RegionId(1), WorkforceStats { headcount: 80, ..Default::default() });
        vec![
            DecisionRequest::OfferBenefits {
                employer: EmployerView {
                    id: e.id,
                    size_band: e.size_band,
                    industry: e.industry,
                    sector: e.sector,
                    unionized_share: 0.0,
                    workforce: e.workforce.clone(),
                    finances: e.finances,
                    labor_market: e.labor_market,
                    objectives: e.objectives,
                    current: None,
                    pass_through: PassThroughState::default(),
                    mandate_penalty_if_no_offer: Some(Money::from_whole_dollars(100_000)),
                },
                quotes: vec![],
                ichra_allowed: true,
                erisa_preemption: true,
            },
            DecisionRequest::ChooseEmployerPlan { person: person(), job, options: opt.clone(), family: true },
            DecisionRequest::ConsiderJobChange {
                person: person(),
                current_job: job,
                current_benefits: opt.first().cloned(),
                offer: JobOfferView {
                    wage_annual: Money::from_whole_dollars(60_000),
                    hours_per_week: 40,
                    benefits: None,
                    waiting_period_days: 90,
                    employer_size: SizeBand::Micro,
                    note: String::new(),
                },
                job_lock_months: 14,
            },
        ]
    }

    #[test]
    fn employer_responses_round_trip() {
        let offer = BenefitsOffer {
            offer: true,
            funding: Funding::SelfFunded { tpa: Some(EnterpriseId(2)), pbm: None, stop_loss: None, attachment_point: Money(5) },
            plan_menu: vec![],
            contribution: Contribution { single_share: 0.8, family_share: 0.6, flat_amounts: None },
            eligibility: Eligibility { min_hours: 30, covers_part_time: false, covers_spouses: true, covers_retirees: false },
            waiting_period_days: 60,
            wage_adjustment: -0.01,
        };
        for a in [Action::Benefits(offer), Action::Job { accept: true }] {
            let r = DecisionResponse::new(a);
            let j = serde_json::to_string(&r).unwrap();
            assert_eq!(serde_json::from_str::<DecisionResponse>(&j).unwrap(), r);
        }
    }

    fn coverage_request(premium: i64) -> DecisionRequest {
        let opt = |id, name: &str, prem| CoverageOption {
            id,
            product: if id == 0 { None } else { Some(ProductId(id)) },
            source: if id == 0 { OptionSource::None } else { OptionSource::Marketplace },
            name: name.into(),
            terms: "terms".into(),
            annual_premium_net: Money::from_whole_dollars(prem),
            deductible: Money::from_whole_dollars(2_000),
            coinsurance: 0.2,
            oop_max: Money::from_whole_dollars(8_000),
            network_breadth: 0.8,
            is_current: id == 0,
        };
        DecisionRequest::ChooseCoverage { person: person(), options: vec![opt(0, "uninsured", 0), opt(1, "silver", premium)] }
    }

    fn at(period: u32) -> DecisionPoint {
        DecisionPoint { run_id: 0xDEAD_BEEF, actor: ActorRef { kind: ActorKind::Consumer, id: 17 }, period: Month(period) }
    }

    #[test]
    fn request_hash_depends_on_content() {
        assert_eq!(request_hash(&coverage_request(3000)), request_hash(&coverage_request(3000)));
        assert_ne!(request_hash(&coverage_request(3000)), request_hash(&coverage_request(3001)));
    }

    #[test]
    fn log_write_read_replay() {
        let always_one = FnDecider(|_, _, _| DecisionResponse {
            action: Action::Coverage { option: 1 },
            reason: Some("cheap enough".into()),
        });
        let logger = LoggingDecider::new(always_one, false);
        let mut rng = stream(1, StreamKind::Decision, 17, 0, 0);
        for p in [0u32, 12, 24] {
            logger.decide(&at(p), &coverage_request(3000 + p as i64), &mut rng);
        }
        let log = logger.take_log();
        assert_eq!(log.len(), 3);

        let mut buf = Vec::new();
        log.write_jsonl(&mut buf).unwrap();
        let text = String::from_utf8(buf.clone()).unwrap();
        assert_eq!(text.lines().count(), 3);
        let back = DecisionLog::read_jsonl(std::io::Cursor::new(buf)).unwrap();
        assert_eq!(back.records(), log.records());

        let replay = ReplayDecider::strict(back);
        let r = replay.decide(&at(12), &coverage_request(3012), &mut rng);
        assert_eq!(r.action, Action::Coverage { option: 1 });
        assert_eq!(r.reason.as_deref(), Some("cheap enough"));
        assert_eq!(replay.misses(), 0);
    }

    #[test]
    #[should_panic(expected = "replay miss")]
    fn strict_replay_panics_on_miss() {
        let replay = ReplayDecider::strict(DecisionLog::new());
        let mut rng = stream(1, StreamKind::Decision, 17, 0, 0);
        replay.decide(&at(0), &coverage_request(1), &mut rng);
    }

    #[test]
    fn replay_fallback_counts_misses() {
        let fb = FnDecider(|_, _, _| DecisionResponse::new(Action::Coverage { option: 0 }));
        let replay = ReplayDecider::with_fallback(DecisionLog::new(), Box::new(fb));
        let mut rng = stream(1, StreamKind::Decision, 17, 0, 0);
        let r = replay.decide(&at(0), &coverage_request(1), &mut rng);
        assert_eq!(r.action, Action::Coverage { option: 0 });
        assert_eq!(replay.misses(), 1);
    }

    #[test]
    fn reuse_identical_decisions() {
        use std::sync::atomic::{AtomicU32, Ordering};
        let calls = Arc::new(AtomicU32::new(0));
        let c2 = calls.clone();
        let inner = FnDecider(move |_, _, _| {
            c2.fetch_add(1, Ordering::SeqCst);
            DecisionResponse::new(Action::Coverage { option: 1 })
        });
        let d = LoggingDecider::new(inner, true);
        let mut rng = stream(1, StreamKind::Decision, 17, 0, 0);
        d.decide(&at(0), &coverage_request(10), &mut rng);
        d.decide(&at(0), &coverage_request(10), &mut rng);
        d.decide(&at(0), &coverage_request(11), &mut rng);
        assert_eq!(calls.load(Ordering::SeqCst), 2);
        assert_eq!(d.snapshot().len(), 2);
    }

    #[test]
    fn requests_and_responses_roundtrip_json() {
        let reqs = vec![
            coverage_request(5),
            employer_requests().remove(0),
            employer_requests().remove(1),
            employer_requests().remove(2),
            DecisionRequest::FoundEnterprise {
                signals: vec![],
                legal_capabilities: vec![CapabilityLegality {
                    kind: crate::enterprise::CapabilityKind::Employ,
                    legality: crate::enterprise::Legality::Legal,
                }],
                founder_capital: Money(1),
                existing_models: vec![],
            },
            DecisionRequest::Custom { prompt: "p".into(), facts: serde_json::json!({"a": 1}), options: vec!["x".into()] },
            DecisionRequest::DesignProduct {
                firm: FirmView {
                    id: FirmId(1),
                    capital: Money::from_whole_dollars(10_000_000),
                    products: vec![],
                    launch_cost: Money::from_whole_dollars(500_000),
                    competitors: 4,
                },
                legal_notes: vec!["guaranteed issue applies".into()],
                template: ProductSpec::standard_major_medical("T"),
            },
        ];
        for r in reqs {
            let j = serde_json::to_string(&r).unwrap();
            assert_eq!(serde_json::from_str::<DecisionRequest>(&j).unwrap(), r);
        }
        let resp = DecisionResponse::new(Action::Pay(PayDecision {
            pay: Money(1),
            file_bankruptcy: true,
            seek_charity: false,
            crowdfund: true,
        }));
        let j = serde_json::to_string(&resp).unwrap();
        assert_eq!(serde_json::from_str::<DecisionResponse>(&j).unwrap(), resp);
    }

    #[test]
    fn consumer_sample_is_stable_and_sized() {
        let mut set = DeciderSet::native();
        assert!(!set.consumer_uses_external(1, 5, 1000));
        set.set(ActorKind::Consumer, Arc::new(FnDecider(|_, _, _| DecisionResponse::new(Action::Choice { index: 0 }))), Some(100));
        let n = (0..10_000u64).filter(|p| set.consumer_uses_external(7, *p, 10_000)).count();
        assert!((n as f64 - 100.0).abs() < 40.0, "{n}");
        assert_eq!(set.consumer_uses_external(7, 3, 10_000), set.consumer_uses_external(7, 3, 10_000));
    }
}
