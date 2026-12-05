//! `hs-core`: the shared foundation of healthsim.
//!
//! * [`units`]: money in cents, months, ages.
//! * [`ids`]: typed identifiers.
//! * [`rng`]: counter-based common random numbers (read its module docs first).
//! * [`params`]: the parameter registry with sources and evidence grades.
//! * [`people`]: the columnar population store.
//! * [`care`]: the contract between the health crate and the market crate.
//! * [`contract`]: product building blocks.
//! * [`employer`]: employers and employer-sponsored insurance in detail.
//! * [`enterprise`]: enterprises defined by capabilities (actor types can emerge).
//! * [`macroecon`]: macro conditions, regimes and shocks (exogenous).
//! * [`policy`]: scenario policy switches.
//! * [`scenario`]: scenario files.
//! * [`decide`]: the decision interface, log and replay.
//! * [`metrics`]: the result schema and aggregation.
//! * [`sink`]: counters and events collected during a run.
//! * [`ctx`]: the per-run context.

#[cfg(feature = "bundled")]
pub mod bundled;
pub mod care;
pub mod contract;
pub mod ctx;
pub mod decide;
pub mod employer;
pub mod enterprise;
pub mod error;
pub mod explore;
pub mod hospital_inventory;
pub mod household_inventory;
pub mod ids;
pub mod macroecon;
pub mod metrics;
pub mod par;
pub mod params;
pub mod people;
pub mod policy;
pub mod residence;
pub mod rng;
pub mod scenario;
pub mod sink;
pub mod time;
pub mod units;

pub use error::{Error, Result};

/// The most commonly used items.
pub mod prelude {
    pub use crate::care::{
        CareNeed, CareResult, CareSystem, ConditionCode, Consequence, EpisodeId, ForgoneReason, HealthModel,
        PayerSplit, ServiceLine, Urgency,
    };
    pub use crate::ctx::Ctx;
    pub use crate::ids::*;
    pub use crate::people::{EmploymentStatus, HolderRole, Holding, NewPerson, People, Sex, Traits};
    pub use crate::policy::{Policy, PolicyTimeline};
    pub use crate::rng::{RunSeeds, StreamKind, StreamRng, sample};
    pub use crate::scenario::{ActorKind, Scenario};
    pub use crate::units::{Money, Month, Year};
}
