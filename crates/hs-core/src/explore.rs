//! The file format of policy-search results (`healthsim-cli search` writes it, the Explore page reads it).
//!
//! The same types as `hs-app`'s `explore_model`; they live here so the runner can write them without
//! depending on the UI crate. Objective keys are all minimised: `spending_per_capita` (dollars per person per
//! year), `deaths_per_100k`, `uninsured_rate`, `forgone_needs_per_100k`, `medical_bankruptcies_per_100k`, `admin_share`.

use crate::policy::Policy;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// One search run: candidates and what is noteworthy about them.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SearchResults {
    /// `true` for synthetic data made by the demo generator.
    #[serde(default)]
    pub demo: bool,
    /// Timestamp of the search (any readable string).
    #[serde(default)]
    pub created: String,
    /// Objective keys the non-dominated flags refer to.
    #[serde(default)]
    pub objectives: Vec<String>,
    /// Id of the reference candidate (Current US), when the search includes it.
    #[serde(default)]
    pub reference: Option<String>,
    /// Number of assumption draws behind `robustness`.
    #[serde(default)]
    pub draws: Option<u32>,
    /// Every evaluated candidate.
    pub candidates: Vec<Candidate>,
    /// What the search found worth a look.
    #[serde(default)]
    pub noteworthy: Vec<Noteworthy>,
}

/// One candidate policy and its results.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Candidate {
    /// Unique id within the file.
    pub id: String,
    /// Readable name (defaults to the id).
    #[serde(default)]
    pub name: Option<String>,
    /// The complete policy.
    pub policy: Policy,
    /// Mean outcome per objective key.
    pub objectives: BTreeMap<String, f64>,
    /// Not dominated by any other candidate on the listed objectives.
    #[serde(default)]
    pub non_dominated: bool,
    /// Share of assumption draws in which it stays non-dominated (0 to 1).
    #[serde(default)]
    pub robustness: Option<f64>,
}

/// The kinds of noteworthy finding, in display order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NoteKind {
    /// Candidates on the trade-off frontier.
    Frontier,
    /// Two settings that only work together (or cancel).
    Interaction,
    /// A small change with a large jump in outcome.
    Cliff,
    /// Who gains and who loses differs sharply.
    Distributional,
    /// Similar policies with very different outcomes.
    UnexpectedNeighbors,
    /// The best candidate of a cluster of similar ones.
    ClusterBest,
    /// Probably an artefact; flagged for review, not a result.
    Suspicious,
}

impl NoteKind {
    /// All kinds in display order.
    pub const ALL: [NoteKind; 7] = [
        NoteKind::Frontier,
        NoteKind::Interaction,
        NoteKind::Cliff,
        NoteKind::Distributional,
        NoteKind::UnexpectedNeighbors,
        NoteKind::ClusterBest,
        NoteKind::Suspicious,
    ];

    /// Heading shown above the group.
    pub fn heading(self) -> &'static str {
        match self {
            NoteKind::Frontier => "Trade-off frontier",
            NoteKind::Interaction => "Settings that work together",
            NoteKind::Cliff => "Cliffs",
            NoteKind::Distributional => "Who gains and who loses",
            NoteKind::UnexpectedNeighbors => "Unexpected neighbours",
            NoteKind::ClusterBest => "Best of a cluster",
            NoteKind::Suspicious => "Flagged for review",
        }
    }
}

/// One noteworthy finding.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Noteworthy {
    /// What kind of finding.
    pub kind: NoteKind,
    /// The candidates involved (ids).
    pub candidates: Vec<String>,
    /// Short title.
    #[serde(default)]
    pub title: String,
    /// The key numbers.
    #[serde(default)]
    pub numbers: Vec<KeyNumber>,
    /// One plain sentence.
    pub explanation: String,
}

/// A labelled number in a finding.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct KeyNumber {
    /// What the number is.
    pub label: String,
    /// The value.
    pub value: f64,
    /// How to print it: `dollars`, `share`, `count` or `number`.
    #[serde(default)]
    pub unit: String,
}
