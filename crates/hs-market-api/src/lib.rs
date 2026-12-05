//! `hs-market-api`: the contract between the two halves of the market.
//!
//! * **`hs-delivery`** implements [`DeliveryMarket`]: providers (enterprises
//!   with the `DeliverCare` capability), capacity and queues, list and
//!   negotiated prices, quality and reputation, clinician supply, charity care
//!   and EMTALA behaviour at the door, provider billing overhead.
//! * **`hs-coverage`** implements [`CoverageMarket`]: insurers and products
//!   (`BearRisk`), public programs under every policy regime, employers and
//!   employer-sponsored insurance, premiums, adjudication, insurer admin, and
//!   household finance after the bill (savings, credit, debt, bankruptcy,
//!   charity pools, crowdfunding).
//! * **`hs-market`** composes both into [`hs_core::care::CareSystem`]: it
//!   runs consumer care-seeking decisions, picks an offer, books it, has it
//!   adjudicated, collects the patient share, and writes the
//!   [`hs_core::care::CareResult`]. It also owns entrepreneurship (founding
//!   enterprises whose business models may span both halves, e.g. an
//!   integrated LMO that delivers care *and* bears risk).
//!
//! # Shared enterprise registry
//! Enterprises are one table ([`Enterprises`]) owned by `hs-market` and lent
//! to each half. An enterprise may have capabilities on both sides (a
//! Kaiser-style integrated system, a capitated provider group taking risk). Each
//! half keeps its own *role state* keyed by [`EnterpriseId`] (e.g. delivery's
//! capacity and price lists, coverage's reserves and enrollment) and must
//! ignore capabilities it does not own.
//!
//! # Monthly order (composed by hs-market)
//! 1. annual month only: `delivery.annual(..)` (negotiations use
//!    `coverage.view()` for payer leverage), then `coverage.annual(..)`
//!    (premium setting, plan offers, enrollment use `delivery.view()` for
//!    negotiated rates and networks);
//! 2. `delivery.begin_month`, `coverage.begin_month` (premiums, wages, macro);
//! 3. for each need (in the order given by the health model):
//!    `coverage.payer_context` → consumer decision → `delivery.offers` →
//!    choose → `delivery.book` → `coverage.adjudicate` →
//!    `coverage.collect_patient_share` → `delivery.settle` (provider learns
//!    what it was actually paid, including bad debt);
//! 4. `delivery.end_month`, `coverage.end_month` (solvency, exits).
//!
//! All money is [`Money`] (cents). All randomness must come from
//! `ctx.rng(..)` with an appropriate [`hs_core::rng::StreamKind`]; never
//! thread-local RNGs.

#![warn(missing_docs)]

use hs_core::care::{AdminCosts, CareNeed, PayerSplit, ServiceLine};
use hs_core::ctx::Ctx;
use hs_core::enterprise::Enterprise;
use hs_core::ids::{EnterpriseId, PersonId, ProductId, RegionId};
use hs_core::people::People;
use hs_core::units::Money;
use serde::{Deserialize, Serialize};
use smallvec::SmallVec;

// ---------------------------------------------------------------------------
// Shared registry
// ---------------------------------------------------------------------------

/// The table of all enterprises ever founded, indexed by [`EnterpriseId`].
/// Exited enterprises stay in the table (with `status = Exited`) so ids remain
/// stable and history is reconstructible.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Enterprises {
    /// All enterprises, `items[id.idx()]`.
    pub items: Vec<Enterprise>,
}

impl Enterprises {
    /// Look up by id.
    pub fn get(&self, id: EnterpriseId) -> &Enterprise {
        &self.items[id.idx()]
    }
    /// Mutable lookup by id.
    pub fn get_mut(&mut self, id: EnterpriseId) -> &mut Enterprise {
        &mut self.items[id.idx()]
    }
    /// The id the next founded enterprise will get.
    pub fn next_id(&self) -> EnterpriseId {
        EnterpriseId::from_idx(self.items.len())
    }
    /// Append a founded enterprise; its `id` must equal [`Enterprises::next_id`].
    pub fn push(&mut self, e: Enterprise) -> EnterpriseId {
        assert_eq!(e.id, self.next_id(), "enterprise id must be next_id()");
        let id = e.id;
        self.items.push(e);
        id
    }
    /// Active enterprises.
    pub fn active(&self) -> impl Iterator<Item = &Enterprise> {
        self.items.iter().filter(|e| e.is_active())
    }
}

// ---------------------------------------------------------------------------
// Payers
// ---------------------------------------------------------------------------

/// A public program that can pay for care.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum PublicProgram {
    /// Medicare (current US).
    Medicare,
    /// Medicaid / CHIP (current US).
    Medicaid,
    /// The single public payer.
    SinglePayer,
    /// The universal basic tier.
    UniversalBasic,
    /// The universal catastrophic tier (pays above the deductible).
    UniversalCatastrophic,
    /// A targeted backstop (e.g. funded accounts for children born sick).
    Backstop,
    /// Veterans' care, military, Indian Health Service and similar direct programs.
    OtherDirect,
}

/// Who a price is quoted to / negotiated with. Providers may charge each
/// payer differently unless policy requires a single price for all payers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum PayerKey {
    /// Self-pay at the provider's cash / list price.
    Cash,
    /// A private product (insurance, capitated plan, sharing ministry...).
    Product(ProductId),
    /// A public program.
    Public(PublicProgram),
}

/// One source of coverage a person holds this month, as seen at the point of care.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CoverageRef {
    /// Who pays.
    pub payer: PayerKey,
    /// The enterprise bearing the risk (None for public programs).
    pub risk_bearer: Option<EnterpriseId>,
    /// Coordination-of-benefits order: lower pays first.
    pub order: u8,
    /// Remaining deductible this plan year.
    pub deductible_remaining: Money,
    /// Remaining out-of-pocket maximum this plan year (None = no maximum).
    pub oop_remaining: Option<Money>,
    /// Does this coverage include the service line at all?
    pub covers: SmallVec<[ServiceLine; 8]>,
    /// `true` if coverage restricts to a provider network.
    pub has_network: bool,
}

/// Everything about how a person could pay for a need, computed by coverage.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PayerContext {
    /// The patient.
    pub person: PersonId,
    /// The patient's home region (where care is sought unless they travel).
    pub region: RegionId,
    /// Coverage in coordination-of-benefits order (empty = uninsured).
    pub coverage: SmallVec<[CoverageRef; 3]>,
    /// Liquid resources the household could put toward a bill now (savings
    /// plus available credit), before borrowing distress.
    pub liquidity: Money,
    /// Does any charity pool or hospital financial-assistance policy
    /// plausibly apply (income-tested)? Coverage decides; delivery uses it to
    /// apply charity discounts at the door.
    pub charity_eligible: bool,
    /// Advisor/navigator the person uses, if any (affects option quality).
    pub advisor: Option<EnterpriseId>,
}

impl PayerContext {
    /// The payer keys a provider should quote for, primary first, always
    /// ending with [`PayerKey::Cash`].
    pub fn payer_keys(&self) -> SmallVec<[PayerKey; 4]> {
        let mut v: SmallVec<[PayerKey; 4]> = self.coverage.iter().map(|c| c.payer).collect();
        if !v.contains(&PayerKey::Cash) {
            v.push(PayerKey::Cash);
        }
        v
    }
    /// Uninsured: no coverage of any kind.
    pub fn is_uninsured(&self) -> bool {
        self.coverage.is_empty()
    }
}

// ---------------------------------------------------------------------------
// Delivery side
// ---------------------------------------------------------------------------

/// A provider's offer to meet one need.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CareOffer {
    /// The provider.
    pub provider: EnterpriseId,
    /// Service line delivered (may differ from the need's, e.g. telehealth or
    /// urgent care substituting for an ER visit for a non-emergent need).
    pub service: ServiceLine,
    /// Region where care happens (may be outside the patient's region: travel or tourism).
    pub region: RegionId,
    /// Price for each payer key that was asked for, total for the episode.
    pub prices: SmallVec<[(PayerKey, Money); 4]>,
    /// Medicare facility services reimbursed on the critical-access hospital's cost basis.
    #[serde(default)]
    pub medicare_cost_based: bool,
    /// Is the price posted publicly and binding (vs. revealed after care)?
    pub price_posted: bool,
    /// Which payer keys treat this provider as in-network.
    pub in_network_for: SmallVec<[PayerKey; 4]>,
    /// Expected wait before care in days (queue rationing).
    pub expected_wait_days: u16,
    /// Travel burden (km, one way).
    pub distance_km: f32,
    /// What the patient can see about quality (reputation, ratings).
    pub reputation: f32,
    /// Number of ratings behind the reputation.
    pub ratings_count: u32,
    /// Provider warranty on complications, days.
    pub warranty_days: u16,
    /// Will this provider treat without proof of payment (EMTALA for
    /// emergencies, charity policy, or simple willingness)?
    pub treats_without_payment: bool,
}

impl CareOffer {
    /// Price quoted for a payer, if quoted.
    pub fn price_for(&self, payer: PayerKey) -> Option<Money> {
        self.prices.iter().find(|(k, _)| *k == payer).map(|(_, m)| *m)
    }
}

/// Outcome of booking an offer.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Booking {
    /// Was care actually delivered (capacity can run out; a provider may
    /// refuse an uninsured non-emergency patient)?
    pub delivered: bool,
    /// Actual wait in days.
    pub wait_days: u16,
    /// Additional whole months of delay (deferred because of queue).
    pub delay_months: u8,
    /// Effective quality of this episode, `0..=1` (latent quality plus noise).
    pub quality: f32,
    /// Amount the provider bills the primary payer key (gross, before
    /// adjudication). Equals the quoted price unless the price was not posted.
    pub billed: Money,
    /// Actual facility and its payer contracts when an emergency is diverted after selection.
    #[serde(default)]
    pub diverted_offer: Option<Box<CareOffer>>,
    /// Facility production cost of the delivered units.
    #[serde(default)]
    pub production_cost: Money,
    /// Financial assistance applied before billing.
    #[serde(default)]
    pub charity_discount: Money,
    /// Payer key billed.
    pub billed_to: PayerKey,
    /// Provider-side billing and collections overhead for this episode.
    pub provider_admin: Money,
    /// If refused or not delivered, why.
    pub refusal: Option<Refusal>,
}

/// Why a booking failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Refusal {
    /// No capacity within the deferrable window.
    NoCapacity,
    /// Provider requires payment or proof of coverage first (no EMTALA duty or not an emergency).
    PaymentRequired,
    /// Service not offered.
    NotOffered,
}

/// What the provider actually received for an episode, reported back so it
/// can learn (bad debt, payer mix, margins).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Settlement {
    /// Provider.
    pub provider: EnterpriseId,
    /// Service.
    pub service: ServiceLine,
    /// Who paid how much (uncompensated = bad debt / charity write-off at the provider).
    pub split: PayerSplit,
    /// The part of `split.uncompensated` the provider itself wrote off as charity care
    /// (financial assistance or community benefit), as opposed to bad debt. Always
    /// `<= split.uncompensated`.
    pub provider_charity: Money,
}

/// Read-only view of delivery for coverage (networks, rates, capacity).
pub trait DeliveryView {
    /// Active providers offering a service in a region.
    fn providers(&self, region: RegionId, service: ServiceLine) -> SmallVec<[EnterpriseId; 16]>;
    /// The current negotiated (or list, for `Cash`) price per resource unit.
    fn unit_price(&self, provider: EnterpriseId, payer: PayerKey, service: ServiceLine) -> Option<Money>;
    /// Provider's market share of a service in a region, `0..=1` (for leverage).
    fn market_share(&self, provider: EnterpriseId, region: RegionId, service: ServiceLine) -> f32;
    /// Regional average unit price for a service and payer kind (for pricing products).
    fn regional_unit_price(&self, region: RegionId, service: ServiceLine, payer: PayerKey) -> Money;
    /// Regional capacity utilization `0..` (1.0 = full; >1 means queues).
    fn utilization(&self, region: RegionId, service: ServiceLine) -> f32;
}

/// Care delivery: providers, prices, capacity, quality. Implemented by `hs-delivery`.
pub trait DeliveryMarket: DeliveryView {
    /// Seed initial providers for a population (called once before warm-up).
    fn on_start(&mut self, ctx: &mut Ctx, people: &People, ents: &mut Enterprises);
    /// A dated parameter change fired: `ctx.params` holds the new values; re-read what depends on them.
    fn on_params_changed(&mut self, _ctx: &mut Ctx, _people: &People) {}
    /// Annual: entry/exit and capacity investment, mergers, negotiations with
    /// payers (leverage from `coverage`), list-price updates, clinician
    /// pipeline, reputation updates.
    fn annual(&mut self, ctx: &mut Ctx, people: &People, ents: &mut Enterprises, coverage: &dyn CoverageView);
    /// Start of month: capacity reset, macro and shock effects (e.g. elective suspension).
    fn begin_month(&mut self, ctx: &mut Ctx, ents: &mut Enterprises);
    /// Offers for a need, priced for each payer key asked. Sorted by nothing in
    /// particular; the consumer decides.
    fn offers(&self, ctx: &Ctx, need: &CareNeed, payer: &PayerContext) -> SmallVec<[CareOffer; 8]>;
    /// Book an offer. Consumes capacity.
    fn book(&mut self, ctx: &mut Ctx, need: &CareNeed, offer: &CareOffer, payer: &PayerContext) -> Booking;
    /// Report what was actually collected for a booking.
    fn settle(&mut self, ctx: &mut Ctx, ents: &mut Enterprises, settlement: &Settlement);
    /// End of month: provider finances, insolvency, metrics (price index, waits, counts).
    fn end_month(&mut self, ctx: &mut Ctx, ents: &mut Enterprises);
}

// ---------------------------------------------------------------------------
// Coverage side
// ---------------------------------------------------------------------------

/// Result of adjudicating a booked episode against a person's coverage.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Adjudication {
    /// Allowed amount (after network rules, reference prices, etc.).
    pub allowed: Money,
    /// Amount paid by private risk bearers.
    pub private_paid: Money,
    /// Amount paid by public programs.
    pub public_paid: Money,
    /// The part of `public_paid` that Medicaid paid (as primary payer, or as secondary payer after Medicare or a
    /// private plan), so each program is credited with what it paid rather than the claim's primary product.
    #[serde(default)]
    pub medicaid_paid: Money,
    /// Patient responsibility (deductible, coinsurance, copay, balance bill, non-covered).
    pub patient_owes: Money,
    /// Portion of the bill nobody owes (e.g. provider must write off above allowed under surprise-billing rules).
    pub written_off: Money,
    /// Was a claim denied (fully or partly)? Conduct can make dishonest risk bearers deny valid claims.
    pub denied: bool,
    /// Risk bearer and product that paid, if private.
    pub product: Option<ProductId>,
    /// Insurer/program administrative cost for this claim.
    pub payer_admin: Money,
}

/// How the patient's share was eventually covered.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Collection {
    /// Paid from savings or income.
    pub paid: Money,
    /// All financial assistance, including provider forgiveness and external grants.
    pub charity: Money,
    /// Portion of charity forgiven by the facility and never collected from an outside payer.
    #[serde(default)]
    pub provider_charity: Money,
    /// Raised by crowdfunding.
    pub crowdfunded: Money,
    /// Put on credit / medical debt (still collected from the provider's view
    /// if financed by a lender; uncollected if the provider carries it).
    pub financed: Money,
    /// Never paid (bad debt).
    pub uncollected: Money,
    /// Did this push the household into bankruptcy this month?
    pub bankruptcy: bool,
    /// Consumer time-cost of dealing with the bill (paperwork, appeals), monetized.
    pub consumer_time: Money,
}

/// Read-only view of coverage for delivery (payer leverage, enrollment).
pub trait CoverageView {
    /// Active payer keys with enrollment in a region (for negotiations).
    fn payers_in(&self, region: RegionId) -> SmallVec<[PayerKey; 16]>;
    /// Enrolled lives for a payer in a region.
    fn enrollment(&self, payer: PayerKey, region: RegionId) -> u32;
    /// Public program fee schedule per resource unit, if the program sets
    /// prices administratively (Medicare, Medicaid, single payer, rate setting).
    fn administered_unit_price(&self, program: PublicProgram, service: ServiceLine, region: RegionId) -> Option<Money>;
    /// Reference price per episode for a service, if the payer uses reference pricing.
    fn reference_price(&self, payer: PayerKey, service: ServiceLine, region: RegionId) -> Option<Money>;
}

/// Coverage and household finance. Implemented by `hs-coverage`.
pub trait CoverageMarket: CoverageView {
    /// Seed initial insurers, products, employer plans and public programs.
    fn on_start(&mut self, ctx: &mut Ctx, people: &mut People, ents: &mut Enterprises);
    /// A dated parameter change fired: `ctx.params` holds the new values; re-read what depends on them.
    fn on_params_changed(&mut self, _ctx: &mut Ctx, _people: &People) {}
    /// Annual: product design/launch/retire, premium setting and
    /// underwriting, employer benefit decisions and wage pass-through,
    /// open enrollment and plan choice, public program eligibility, tax credits.
    fn annual(&mut self, ctx: &mut Ctx, people: &mut People, ents: &mut Enterprises, delivery: &dyn DeliveryView);
    /// Start of month: premiums collected, wages, job changes and coverage
    /// loss (macro-driven), COBRA, Medicaid churn, special enrollment.
    fn begin_month(&mut self, ctx: &mut Ctx, people: &mut People, ents: &mut Enterprises);
    /// How a person could pay right now.
    fn payer_context(&self, ctx: &Ctx, people: &People, person: PersonId) -> PayerContext;
    /// Adjudicate the service on the booked offer under the plan, retaining the clinical indication from the need.
    fn adjudicate(&mut self, ctx: &mut Ctx, people: &People, ents: &Enterprises, need: &CareNeed, offer: &CareOffer, booking: &Booking) -> Adjudication;
    /// Collect the patient share from the household (savings, credit,
    /// charity, crowdfunding, default, bankruptcy).
    fn collect_patient_share(&mut self, ctx: &mut Ctx, people: &mut People, ents: &mut Enterprises, person: PersonId, amount: Money) -> Collection;
    /// End of month: reserves and solvency of risk bearers, exits, metrics.
    fn end_month(&mut self, ctx: &mut Ctx, people: &mut People, ents: &mut Enterprises);
}

/// Convenience: build the core [`PayerSplit`] and [`AdminCosts`] for a result.
pub fn assemble_split(adj: &Adjudication, col: &Collection) -> (PayerSplit, AdminCosts) {
    let split = PayerSplit {
        out_of_pocket: col.paid + col.financed,
        private_insurance: adj.private_paid,
        public: adj.public_paid,
        charity: col.charity - col.provider_charity + col.crowdfunded,
        uncompensated: col.uncollected + col.provider_charity,
    };
    let admin = AdminCosts { provider_billing: Money::ZERO, insurer_admin: adj.payer_admin, consumer_time: col.consumer_time };
    (split, admin)
}

#[cfg(test)]
mod settlement_tests {
    use super::*;

    #[test]
    fn hospital_forgiveness_reduces_revenue_while_foundation_aid_is_collected() {
        let dollars = Money::from_whole_dollars;
        let adj = Adjudication {
            allowed: dollars(100), private_paid: Money::ZERO, public_paid: Money::ZERO, medicaid_paid: Money::ZERO,
            patient_owes: dollars(100), written_off: Money::ZERO, denied: false,
            product: None, payer_admin: Money::ZERO,
        };
        let col = Collection { paid: dollars(20), charity: dollars(70), provider_charity: dollars(50),
            uncollected: dollars(10), ..Collection::default() };
        let (split, _) = assemble_split(&adj, &col);
        assert_eq!(split.total(), dollars(100));
        assert_eq!(split.charity, dollars(20));
        assert_eq!(split.uncompensated, dollars(60));
        assert_eq!(split.collected(), dollars(40));
    }
}
