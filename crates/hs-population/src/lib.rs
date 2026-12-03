//! `hs-population`: the synthetic US population, its employers, and the non-health life course.
//!
//! * [`synth::synthesize`] builds people, households, employers and regions from published
//!   aggregate distributions (Census, BLS, SUSB, SCF, IRS). It uses only scenario-invariant
//!   `Population` random streams, so the same seed gives the same people in every scenario.
//!   A future `from_microdata` path can replace it without changing callers, because callers only see
//!   [`synth::Synthesized`].
//! * [`life::LifeCourse`] evolves work, households, wealth and firms month by month.
//!
//! All numbers are in `params/population/*.toml` with sources and evidence grades.

pub mod config;
pub mod employers;
mod finance;
pub mod life;
pub mod occupation;
pub mod regions;
mod state_profile;
pub mod synth;
pub mod tax;
pub mod util;

pub use employers::{refresh_scaled, refresh_workforce_counts, refresh_workforce_stats};
pub use regions::{RegionClass, RegionProfile};
pub use synth::{NO_PARTNER, Synthesized, start_unemployment, synthesize, synthesize_with};
pub use life::{ChangeKind, EmploymentChange, JobOffer, LifeCourse, MonthStats, apply_job_change};
