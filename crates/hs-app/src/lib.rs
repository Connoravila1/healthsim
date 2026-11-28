//! `hs-app`: the native desktop interface of healthsim.
//!
//! Non-UI logic: [`analysis`] (result sets, metrics, paired comparison, group
//! tables), [`io`] (workspace files and saved results), [`runner`] (the
//! `Runner` trait and the background queue), [`demo`] (synthetic results),
//! [`scenario_edit`] (editable scenario drafts). UI: [`style`], [`plots`],
//! [`app`] and [`views`].
//!
//! The same crate builds for the browser (`web` feature, wasm32): see [`web`].
//!
//! To connect the real simulation, implement [`runner::Runner`] in `hs-sim`
//! and start the app with [`app::run_native_with`].

pub mod analysis;
pub mod compare_calc;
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
pub mod web;

#[cfg(not(target_arch = "wasm32"))]
pub use app::{run_native, run_native_with};
pub use runner::{Progress, Runner};
