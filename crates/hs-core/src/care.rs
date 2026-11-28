//! The care contract: the interface between the health crate (`hs-health`)
//! and the market crate (`hs-market`).
//!
//! # Monthly loop
//!
//! The simulation crate drives one month like this (everything single-threaded
//! at this level; implementations may use rayon internally for per-person work
//! as long as they keep results deterministic):
//!
//! 1. `ctx.month` is set. If `ctx.is_annual_month()`, call
//!    [`CareSystem::annual`] (open enrollment, contract negotiation, employer
//!    benefit decisions, firm product launches, provider entry/exit).
//! 2. [`CareSystem::begin_month`]: premiums due, lapses, labour-market and
//!    income updates (draws from `Life` streams), coverage start/stop.
//! 3. [`HealthModel::step_month`]: births, deaths from background causes,
//!    incidence, progression, accidents (all `Health` streams). Updates the
//!    health summary columns in [`People`] and returns this month's
//!    [`CareNeed`]s. People who died are marked via [`People::mark_dead`].
//! 4. [`CareSystem::resolve`]: decides, for each need, whether care happens,
//!    where, at what price and who pays. Returns **exactly one
//!    [`CareResult`] per need, in the same order**.
//! 5. [`HealthModel::apply_results`]: applies consequences (cure, progression,
//!    mortality hazard and disability from forgone/delayed care using
//!    [`CareNeed::consequence_if_forgone`]).
//! 6. [`CareSystem::end_month`]: collections, default, bankruptcy, charity,
//!    crowdfunding, bad-debt write-offs.
//! 7. The simulation crate records metrics (see [`crate::metrics`]).
//!
//! Care needs that are deferrable can be carried over by the market crate (it
//! re-presents them next month with `delay_months` increasing); the health
//! crate sees only the final result.
//!
//! # Division of labour
//!
//! * The **health crate** decides *what is needed* (and what happens to the
//!   body if it is or is not delivered) but knows nothing about prices or insurance.
//! * The **market crate** decides *what is delivered, by whom, at what price,
//!   paid by whom* but knows nothing about physiology.

use crate::ctx::Ctx;
use crate::ids::{PersonId, ProductId, ProviderId};
use crate::people::People;
use crate::units::{Money, Month};
use serde::{Deserialize, Serialize};

macro_rules! service_lines {
    ($( $(#[$m:meta])* $v:ident => $label:literal ),* $(,)?) => {
        /// A category of care with its own price index and capacity.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        #[serde(rename_all = "snake_case")]
        pub enum ServiceLine {
            $( $(#[$m])* $v, )*
        }
        impl ServiceLine {
            /// Every service line, in declaration order (the order of per-service-line arrays).
            pub const ALL: &'static [ServiceLine] = &[ $( ServiceLine::$v, )* ];
            /// Number of service lines (length of per-service-line arrays).
            pub const COUNT: usize = Self::ALL.len();
            /// Human-readable name.
            pub const fn label(self) -> &'static str {
                match self { $( ServiceLine::$v => $label, )* }
            }
        }
    };
}

service_lines! {
    /// Routine primary-care visit (office or clinic).
    PrimaryCare => "primary care",
    /// Walk-in urgent care.
    UrgentCare => "urgent care",
    /// Emergency department visit (subject to EMTALA when enabled).
    Emergency => "emergency",
    /// Inpatient medical admission.
    InpatientMedical => "inpatient medical",
    /// Inpatient surgical admission.
    InpatientSurgical => "inpatient surgical",
    /// Outpatient / ambulatory surgery.
    OutpatientSurgery => "outpatient surgery",
    /// Imaging (X-ray, CT, MRI, ultrasound).
    Imaging => "imaging",
    /// Laboratory tests.
    Lab => "lab",
    /// Specialist office visit.
    SpecialistVisit => "specialist visit",
    /// Chemotherapy (infusion or oral regimens administered as a service).
    OncologyChemo => "oncology: chemotherapy",
    /// Radiation therapy.
    OncologyRadiation => "oncology: radiation",
    /// Dialysis sessions.
    Dialysis => "dialysis",
    /// Mental health care (therapy, psychiatry).
    MentalHealth => "mental health",
    /// Substance-use treatment.
    SubstanceUse => "substance use",
    /// Maternity care and delivery.
    Maternity => "maternity",
    /// Neonatal intensive and special care.
    Neonatal => "neonatal",
    /// Rehabilitation (physical, occupational).
    Rehab => "rehab",
    /// Long-term care (nursing home, home health, custodial).
    LongTermCare => "long-term care",
    /// Generic prescription drugs.
    PharmacyGeneric => "pharmacy: generic",
    /// Brand-name prescription drugs.
    PharmacyBrand => "pharmacy: brand",
    /// Specialty drugs (biologics, orphan drugs).
    PharmacySpecialty => "pharmacy: specialty",
    /// Telehealth visit (physician, NP, or AI-assisted).
    Telehealth => "telehealth",
    /// Skilled nursing facility stay after a hospital admission (care-days); post-acute care, distinct from custodial long-term care.
    SkilledNursing => "skilled nursing",
    /// Home health and home- and community-based care (visits and hours), with the equipment that goes with it.
    HomeHealth => "home health",
    /// Hospice care in the last months of life (care-days).
    Hospice => "hospice",
    /// Dental care: preventive, basic and major (see [`ConditionCode::DENTAL_PREVENTIVE`]).
    Dental => "dental",
}

impl ServiceLine {
    /// Position in [`ServiceLine::ALL`], for indexing per-service-line arrays.
    #[inline]
    pub const fn index(self) -> usize {
        self as usize
    }
    /// `true` for lines delivered in a hospital bed.
    #[inline]
    pub const fn is_inpatient(self) -> bool {
        matches!(
            self,
            ServiceLine::InpatientMedical | ServiceLine::InpatientSurgical | ServiceLine::Maternity | ServiceLine::Neonatal
        )
    }
    /// `true` for the post-acute and end-of-life lines that follow a hospital stay or serious illness
    /// (skilled nursing, home health and hospice); long-term custodial care is not one of them.
    #[inline]
    pub const fn is_post_acute(self) -> bool {
        matches!(self, ServiceLine::SkilledNursing | ServiceLine::HomeHealth | ServiceLine::Hospice)
    }
    /// `true` for the three pharmacy lines.
    #[inline]
    pub const fn is_pharmacy(self) -> bool {
        matches!(self, ServiceLine::PharmacyGeneric | ServiceLine::PharmacyBrand | ServiceLine::PharmacySpecialty)
    }
}

impl std::fmt::Display for ServiceLine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.label())
    }
}

/// How quickly care is needed, which also determines the legal and practical
/// rules that apply (EMTALA covers `Emergent`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Urgency {
    /// Life or limb at risk now; needed the same month (ambulance, ED).
    Emergent,
    /// Needed within weeks; short delay is harmful.
    Urgent,
    /// Planned care that can wait for scheduling (elective surgery, work-up).
    Scheduled,
    /// Screening, vaccination, well visits: benefit is statistical and long-term.
    Preventive,
    /// Ongoing management of a chronic condition (insulin, dialysis, blood-pressure drugs).
    Maintenance,
}

impl Urgency {
    /// Every urgency in declaration order (the order of per-urgency arrays).
    pub const ALL: [Urgency; 5] =
        [Urgency::Emergent, Urgency::Urgent, Urgency::Scheduled, Urgency::Preventive, Urgency::Maintenance];
    /// Length of per-urgency arrays.
    pub const COUNT: usize = 5;
    /// Position in [`Urgency::ALL`].
    #[inline]
    pub const fn index(self) -> usize {
        self as usize
    }
}

/// A condition identifier. The health crate owns the numbering (a table
/// `ConditionCode -> name` lives there); core treats it as opaque, except that
/// `0` means "no specific condition" (routine and preventive care).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ConditionCode(pub u16);

impl ConditionCode {
    /// No specific condition.
    pub const NONE: ConditionCode = ConditionCode(0);
    /// Dental care of the preventive tier (exam, cleaning, x-rays). The dental codes are reserved here because the
    /// coverage crate prices benefit tiers by them.
    pub const DENTAL_PREVENTIVE: ConditionCode = ConditionCode(140);
    /// Dental care of the basic tier (fillings, extractions, root canals).
    pub const DENTAL_BASIC: ConditionCode = ConditionCode(141);
    /// Dental care of the major tier (crowns, bridges, dentures, implants).
    pub const DENTAL_MAJOR: ConditionCode = ConditionCode(142);
    /// Tier of a dental code: 1 preventive, 2 basic, 3 major, 0 if the code is not a dental code.
    #[inline]
    pub const fn dental_tier(self) -> u8 {
        match self.0 {
            140 => 1,
            141 => 2,
            142 => 3,
            _ => 0,
        }
    }
}

/// Identifier of a care episode: one illness event, treatment course or
/// pregnancy, under which several [`CareNeed`]s may be raised. Unique within
/// a run. The health crate allocates them; a simple scheme is
/// `(person << 24) | per-person counter`, or [`EpisodeId::from_parts`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct EpisodeId(pub u64);

impl EpisodeId {
    /// Deterministic id from the person and a per-person episode counter
    /// (so ids do not depend on processing order).
    #[inline]
    pub const fn from_parts(person: PersonId, counter: u32) -> EpisodeId {
        EpisodeId(((person.0 as u64) << 32) | counter as u64)
    }
    /// The person encoded by [`EpisodeId::from_parts`].
    #[inline]
    pub const fn person_part(self) -> PersonId {
        PersonId((self.0 >> 32) as u32)
    }
}

/// What happens to the patient if this need is **not** met (forgone) or met
/// late. Produced by the health crate, interpreted by the health crate in
/// [`HealthModel::apply_results`]; the market crate only reports them in
/// metrics. All fields are `>= 0` and describe the effect of **never**
/// receiving the care for this need; for delayed care the health model scales
/// them (see [`Consequence::scaled`]).
#[derive(Clone, Copy, Debug, PartialEq, Default, Serialize, Deserialize)]
pub struct Consequence {
    /// Added probability of death attributable to forgoing this care, `0..=1`,
    /// over the following 12 months (additive to the baseline hazard).
    pub added_mortality_hazard: f32,
    /// Added permanent disability weight `0..=1` (additive to
    /// [`People::disability`], capped at 1 by the health model).
    pub added_disability: f32,
    /// Multiplier-minus-one on disease progression speed while untreated:
    /// `0.5` means progression is 50% faster. `0` = no acceleration.
    pub progression_acceleration: f32,
    /// Factor by which the cost of future treatment of this condition is
    /// multiplied if care is forgone now (e.g. `3.0` for untreated infection
    /// that later needs admission). `1.0` = no change.
    pub later_cost_multiplier: f32,
}

impl Consequence {
    /// No consequence (preventive/discretionary care with no modelled downside).
    pub const NONE: Consequence = Consequence {
        added_mortality_hazard: 0.0,
        added_disability: 0.0,
        progression_acceleration: 0.0,
        later_cost_multiplier: 1.0,
    };

    /// The consequence scaled by `fraction` (`0..=1`): hazard, disability and
    /// acceleration scale linearly; the cost multiplier is interpolated
    /// between 1 and its full value. Used for delayed care.
    pub fn scaled(&self, fraction: f32) -> Consequence {
        let f = fraction.clamp(0.0, 1.0);
        Consequence {
            added_mortality_hazard: self.added_mortality_hazard * f,
            added_disability: self.added_disability * f,
            progression_acceleration: self.progression_acceleration * f,
            later_cost_multiplier: 1.0 + (self.later_cost_multiplier - 1.0) * f,
        }
    }
}

/// A request for care, raised by the health model.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CareNeed {
    /// Who needs care.
    pub person: PersonId,
    /// Month in which the need arises.
    pub month: Month,
    /// Condition driving the need ([`ConditionCode::NONE`] for routine care).
    pub condition: ConditionCode,
    /// Episode this need belongs to (several needs can share an episode).
    pub episode_id: EpisodeId,
    /// Kind of service.
    pub service: ServiceLine,
    /// How urgent.
    pub urgency: Urgency,
    /// Volume of resources needed, in **resource units** the market prices
    /// (one unit = one typical encounter / bed-day / session / month of drugs
    /// for that service line). Fractions allowed.
    pub base_units: f32,
    /// `true` if a patient could reasonably compare prices before buying
    /// (scheduled imaging, elective surgery, labs); `false` for emergencies.
    pub shoppable: bool,
    /// Months the care can wait with no extra harm (0 = no tolerance). Waiting
    /// longer scales the consequence up.
    pub deferrable_months: u8,
    /// Effect on the patient if the care is never received.
    pub consequence_if_forgone: Consequence,
}

/// How a payment was split among payers. All amounts are non-negative and
/// should sum to [`CareResult::price_paid_total`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct PayerSplit {
    /// Paid by the patient or household (including amounts later borrowed).
    pub out_of_pocket: Money,
    /// Paid by private insurance (employer-sponsored or individual).
    pub private_insurance: Money,
    /// Paid by a public program (Medicare, Medicaid, single payer, subsidy).
    pub public: Money,
    /// Paid by charity or mutual aid (including hospital charity care).
    pub charity: Money,
    /// Billed but never collected (bad debt / uncompensated care).
    pub uncompensated: Money,
}

impl PayerSplit {
    /// The all-zero split.
    pub const ZERO: PayerSplit = PayerSplit {
        out_of_pocket: Money::ZERO,
        private_insurance: Money::ZERO,
        public: Money::ZERO,
        charity: Money::ZERO,
        uncompensated: Money::ZERO,
    };
    /// Sum of all five parts.
    pub fn total(&self) -> Money {
        self.out_of_pocket + self.private_insurance + self.public + self.charity + self.uncompensated
    }
    /// Everything except the uncompensated part.
    pub fn collected(&self) -> Money {
        self.total() - self.uncompensated
    }
}

impl std::ops::Add for PayerSplit {
    type Output = PayerSplit;
    fn add(self, o: PayerSplit) -> PayerSplit {
        PayerSplit {
            out_of_pocket: self.out_of_pocket + o.out_of_pocket,
            private_insurance: self.private_insurance + o.private_insurance,
            public: self.public + o.public,
            charity: self.charity + o.charity,
            uncompensated: self.uncompensated + o.uncompensated,
        }
    }
}
impl std::ops::AddAssign for PayerSplit {
    fn add_assign(&mut self, o: PayerSplit) {
        *self = *self + o;
    }
}
impl std::iter::Sum for PayerSplit {
    fn sum<I: Iterator<Item = PayerSplit>>(iter: I) -> PayerSplit {
        iter.fold(PayerSplit::ZERO, |a, b| a + b)
    }
}

/// Administrative cost of handling one episode or one period, kept **separate
/// from care spending** (it is not part of `price_paid_total` or [`PayerSplit`]).
/// Showing who bears it lets overhead from many payers and contracts be an
/// emergent output. All amounts in cents.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AdminCosts {
    /// Borne by providers: billing, coding, prior authorisation, collections.
    pub provider_billing: Money,
    /// Borne by insurers and public payers: claims handling, utilisation review, marketing.
    pub insurer_admin: Money,
    /// Optional valued time cost to consumers (paperwork, phone calls, waiting on hold).
    pub consumer_time: Money,
}

impl AdminCosts {
    /// All zero.
    pub const ZERO: AdminCosts =
        AdminCosts { provider_billing: Money::ZERO, insurer_admin: Money::ZERO, consumer_time: Money::ZERO };
    /// Sum of the three parts.
    pub fn total(&self) -> Money {
        self.provider_billing + self.insurer_admin + self.consumer_time
    }
}

impl std::ops::Add for AdminCosts {
    type Output = AdminCosts;
    fn add(self, o: AdminCosts) -> AdminCosts {
        AdminCosts {
            provider_billing: self.provider_billing + o.provider_billing,
            insurer_admin: self.insurer_admin + o.insurer_admin,
            consumer_time: self.consumer_time + o.consumer_time,
        }
    }
}
impl std::ops::AddAssign for AdminCosts {
    fn add_assign(&mut self, o: AdminCosts) {
        *self = *self + o;
    }
}
impl std::iter::Sum for AdminCosts {
    fn sum<I: Iterator<Item = AdminCosts>>(iter: I) -> AdminCosts {
        iter.fold(AdminCosts::ZERO, |a, b| a + b)
    }
}

/// Why a need was not met.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ForgoneReason {
    /// The person decided not to seek care (symptoms, trust, inertia).
    NotSought,
    /// The person decided the expected bill was too high (or could not pay up front).
    Unaffordable,
    /// The person was turned away because they could not pay (no EMTALA duty applied).
    Refused,
    /// No provider with capacity within reach (shortage, supply rules).
    NoCapacity,
    /// The service is not offered at all (unlicensed, not approved).
    NotAvailable,
    /// The person died before the care could happen.
    Died,
}

/// The market's answer to one [`CareNeed`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CareResult {
    /// The episode of the need this answers.
    pub episode_id: EpisodeId,
    /// The patient (copied from the need, so a result is self-contained).
    pub person: PersonId,
    /// Service line (copied from the need).
    pub service: ServiceLine,
    /// `true` if any care was delivered.
    pub received: bool,
    /// Months between the need's month and delivery (0 = same month). Meaning
    /// only if `received`. The market may defer a need for several months.
    pub delay_months: u8,
    /// Provider that delivered the care, if any.
    pub provider: Option<ProviderId>,
    /// Main product that paid, if any (for attribution of coverage effects).
    pub product: Option<ProductId>,
    /// Total price of the care delivered (what providers billed at the
    /// negotiated or posted rate). Zero if not received.
    pub price_paid_total: Money,
    /// Who bore `price_paid_total`.
    pub payer_split: PayerSplit,
    /// The part of `payer_split.public` that Medicaid paid (primary or secondary).
    pub medicaid_paid: Money,
    /// Why care was forgone; `None` when received.
    pub forgone_reason: Option<ForgoneReason>,
    /// Effective quality of the care delivered for this episode, `0..=1`
    /// (the provider's latent quality, adjusted for crowding and the like).
    /// The health model scales outcomes with it. Zero when not received.
    /// Patients cannot observe it; they see only reputation.
    pub quality: f32,
    /// Days spent waiting in a capacity queue **within** the delivery, on top of
    /// `delay_months` (which counts whole months the need was deferred). A system
    /// that rations by queue instead of price shows up here. Zero if not received.
    pub queue_wait_days: u16,
    /// Administrative cost attributable to this episode (not part of the price).
    pub admin_cost: AdminCosts,
}

impl CareResult {
    /// A result for a need that was not met.
    pub fn forgone(need: &CareNeed, reason: ForgoneReason) -> CareResult {
        CareResult {
            episode_id: need.episode_id,
            person: need.person,
            service: need.service,
            received: false,
            delay_months: 0,
            provider: None,
            product: None,
            price_paid_total: Money::ZERO,
            payer_split: PayerSplit::ZERO,
            medicaid_paid: Money::ZERO,
            forgone_reason: Some(reason),
            quality: 0.0,
            queue_wait_days: 0,
            admin_cost: AdminCosts::ZERO,
        }
    }

    /// `true` if received no later than the need's `deferrable_months`.
    pub fn is_timely(&self, need: &CareNeed) -> bool {
        self.received && self.delay_months <= need.deferrable_months
    }

    /// `true` if received but later than `deferrable_months`.
    pub fn is_delayed(&self, need: &CareNeed) -> bool {
        self.received && self.delay_months > need.deferrable_months
    }

    /// `true` if the split sums to the price (use in debug assertions).
    pub fn split_is_consistent(&self) -> bool {
        self.payer_split.total() == self.price_paid_total
    }
}

/// The health side of the simulation. Implemented by `hs-health`.
///
/// Random draws must come from `Health` / `Population` streams only, via
/// [`Ctx::rng`], so that they are common across scenarios (see [`crate::rng`]).
pub trait HealthModel {
    /// Called once after the initial population exists and before month 0.
    /// Allocate per-person state (`people.health_slot`), set the health
    /// summary columns, flags (`CONGENITAL`, `SICK_AT_START`), then the caller
    /// takes `People::snapshot_baseline`. Default: nothing.
    fn on_start(&mut self, _ctx: &mut Ctx, _people: &mut People) {}

    /// Advance one month for all living people: deaths from background and
    /// condition-specific causes (call [`People::mark_dead`]), births (call
    /// [`People::add_person`]), incidence, progression, accidents. Update the
    /// health summary columns. Return the month's care needs, sorted by
    /// `(person, episode_id, service)` so results are reproducible.
    fn step_month(&mut self, ctx: &mut Ctx, people: &mut People) -> Vec<CareNeed>;

    /// Apply the market's answers to the needs returned by this month's
    /// [`step_month`](HealthModel::step_month). `needs[i]` pairs with
    /// `results[i]`. Update disease state, mortality, disability and the
    /// summary columns; record deaths attributable to forgone or delayed care
    /// with the sink counters in [`crate::sink::keys`].
    fn apply_results(&mut self, ctx: &mut Ctx, people: &mut People, needs: &[CareNeed], results: &[CareResult]);
}

/// The market side of the simulation: households, employers, insurers,
/// providers, charities, labour market and government finance. Implemented
/// by `hs-market`.
pub trait CareSystem {
    /// Called once after the initial population exists and before month 0:
    /// create employers, providers, firms, products; give people their
    /// initial holdings. Default: nothing.
    fn on_start(&mut self, _ctx: &mut Ctx, _people: &mut People) {}

    /// Annual events, run in the month where `ctx.is_annual_month()` holds,
    /// before [`begin_month`](CareSystem::begin_month): open enrollment,
    /// provider-insurer negotiation, employer benefit decisions, product
    /// launches and withdrawals, provider entry and exit, price updates,
    /// annual premium setting, policy-driven public enrollment.
    fn annual(&mut self, ctx: &mut Ctx, people: &mut People);

    /// Start-of-month bookkeeping: premiums, lapses, renewals, labour market
    /// and income dynamics (`Life` streams), household formation.
    /// Default: nothing.
    fn begin_month(&mut self, _ctx: &mut Ctx, _people: &mut People) {}

    /// Decide the fate of every need this month. **Must return exactly
    /// `needs.len()` results, `results[i]` answering `needs[i]`.** Updates
    /// money columns of [`People`] (assets, medical debt) for the person's
    /// share, and provider/insurer books.
    fn resolve(&mut self, ctx: &mut Ctx, people: &mut People, needs: &[CareNeed]) -> Vec<CareResult>;

    /// End-of-month settlement: collections and default, bankruptcy,
    /// crowdfunding, charity aid, write-offs, tax collection. Default: nothing.
    fn end_month(&mut self, _ctx: &mut Ctx, _people: &mut People) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn service_line_indexing() {
        assert_eq!(ServiceLine::ALL.len(), ServiceLine::COUNT);
        for (i, s) in ServiceLine::ALL.iter().enumerate() {
            assert_eq!(s.index(), i);
        }
        assert!(ServiceLine::Neonatal.is_inpatient());
        assert!(ServiceLine::Hospice.is_post_acute() && !ServiceLine::LongTermCare.is_post_acute());
        assert_eq!(ServiceLine::SkilledNursing.slug(), "skilled_nursing");
        assert_eq!(ConditionCode::DENTAL_MAJOR.dental_tier(), 3);
        assert_eq!(ConditionCode::NONE.dental_tier(), 0);
        assert!(ServiceLine::PharmacyBrand.is_pharmacy());
        assert!(!ServiceLine::Lab.is_inpatient());
        let json = serde_json::to_string(&ServiceLine::OncologyChemo).unwrap();
        assert_eq!(json, "\"oncology_chemo\"");
    }

    #[test]
    fn urgency_indexing() {
        for (i, u) in Urgency::ALL.iter().enumerate() {
            assert_eq!(u.index(), i);
        }
        assert_eq!(Urgency::ALL.len(), Urgency::COUNT);
    }

    #[test]
    fn episode_ids_roundtrip() {
        let e = EpisodeId::from_parts(PersonId(77), 3);
        assert_eq!(e.person_part(), PersonId(77));
        assert_ne!(e, EpisodeId::from_parts(PersonId(77), 4));
    }

    #[test]
    fn admin_costs_add() {
        let a = AdminCosts { provider_billing: Money(5), insurer_admin: Money(7), consumer_time: Money(1) };
        assert_eq!((a + a).total(), Money(26));
        assert_eq!([a, a].into_iter().sum::<AdminCosts>(), a + a);
    }

    #[test]
    fn payer_split_sums() {
        let s = PayerSplit {
            out_of_pocket: Money(100),
            private_insurance: Money(700),
            public: Money(100),
            charity: Money(50),
            uncompensated: Money(50),
        };
        assert_eq!(s.total(), Money(1000));
        assert_eq!(s.collected(), Money(950));
        assert_eq!((s + s).total(), Money(2000));
        assert_eq!([s, s, s].into_iter().sum::<PayerSplit>().total(), Money(3000));
    }

    #[test]
    fn consequence_scaling_and_timeliness() {
        let c = Consequence { added_mortality_hazard: 0.2, added_disability: 0.4, progression_acceleration: 1.0, later_cost_multiplier: 3.0 };
        let half = c.scaled(0.5);
        assert!((half.added_mortality_hazard - 0.1).abs() < 1e-6);
        assert!((half.later_cost_multiplier - 2.0).abs() < 1e-6);
        assert_eq!(c.scaled(0.0), Consequence { later_cost_multiplier: 1.0, ..Consequence::default() });
        assert_eq!(c.scaled(5.0), c);

        let need = CareNeed {
            person: PersonId(1),
            month: Month(3),
            condition: ConditionCode(10),
            episode_id: EpisodeId(1),
            service: ServiceLine::Imaging,
            urgency: Urgency::Scheduled,
            base_units: 1.0,
            shoppable: true,
            deferrable_months: 2,
            consequence_if_forgone: c,
        };
        let mut r = CareResult::forgone(&need, ForgoneReason::Unaffordable);
        assert!(!r.is_timely(&need) && !r.is_delayed(&need));
        r.received = true;
        r.delay_months = 2;
        assert!(r.is_timely(&need));
        r.delay_months = 3;
        assert!(r.is_delayed(&need));
        assert!(r.split_is_consistent());
    }
}
