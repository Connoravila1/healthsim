//! `hs-app`: the native desktop interface of healthsim.
//!
//! Non-UI logic: [`analysis`] (result sets, metrics, paired comparison, group
//! tables), [`io`] (workspace files and saved results), [`runner`] (the
//! `Runner` trait and the background queue), [`demo`] (synthetic results),
//! [`scenario_edit`] (editable scenario drafts). UI: [`style`], [`plots`],
//! [`app`] and [`views`].
//!
//! To connect the real simulation, implement [`runner::Runner`] in `hs-sim`
//! and start the app with [`app::run_native_with`].

pub mod analysis;
pub mod app;
pub mod demo;
pub mod explore;
pub mod explore_model;
pub mod io;
pub mod plots;
pub mod real;
pub mod runner;
pub mod scenario_edit;
pub mod style;
pub mod views;

pub use app::{run_native, run_native_with};
pub use runner::{Progress, Runner};
