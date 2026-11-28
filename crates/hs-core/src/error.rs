//! Error type shared by every `hs-core` module.

use std::path::PathBuf;

/// Everything that can go wrong while loading or validating configuration,
/// parameters, scenarios and decision logs.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// A file could not be read or written.
    #[error("i/o error on {path}: {source}")]
    Io {
        /// File or directory involved.
        path: PathBuf,
        /// Underlying error.
        #[source]
        source: std::io::Error,
    },
    /// A TOML document could not be parsed.
    #[error("TOML parse error in {origin}: {message}")]
    Toml {
        /// File name or a description of where the text came from.
        origin: String,
        /// Parser message.
        message: String,
    },
    /// A TOML document could not be produced.
    #[error("TOML serialize error: {0}")]
    TomlSer(String),
    /// A JSON document could not be parsed or produced.
    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),
    /// A parameter definition is malformed (range, duplicate key, ...).
    #[error("invalid parameter '{key}': {reason}")]
    Param {
        /// The parameter key.
        key: String,
        /// What is wrong.
        reason: String,
    },
    /// A parameter key was looked up (or overridden) but is not defined.
    #[error("unknown parameter '{0}'")]
    UnknownParam(String),
    /// A scenario, policy or request failed validation. One entry per problem.
    #[error("invalid configuration: {}", .0.join("; "))]
    Invalid(Vec<String>),
    /// Two result sets cannot be compared (different seeds, run counts, ...).
    #[error("results are not comparable: {0}")]
    NotComparable(String),
}

/// `Result` alias using [`Error`].
pub type Result<T, E = Error> = std::result::Result<T, E>;

impl Error {
    pub(crate) fn io(path: impl Into<PathBuf>, source: std::io::Error) -> Self {
        Error::Io { path: path.into(), source }
    }
}
