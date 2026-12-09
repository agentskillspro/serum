//! Error types for `serum-core`.

use thiserror::Error;

/// Errors raised by the pure scoring core.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum CoreError {
    /// A vector operation received mismatched dimensions.
    #[error("vector dimension mismatch: {a} vs {b}")]
    DimensionMismatch {
        /// Length of the first vector.
        a: usize,
        /// Length of the second vector.
        b: usize,
    },

    /// A score value fell outside its expected range.
    #[error("score {value} out of range [{min}, {max}]")]
    ScoreOutOfRange {
        /// The offending value.
        value: f64,
        /// Inclusive lower bound.
        min: f64,
        /// Inclusive upper bound.
        max: f64,
    },

    /// A battery ([`crate::Psyche`]) is malformed — see [`crate::Psyche::validate`].
    #[error("invalid battery: {0}")]
    InvalidPsyche(String),

    /// (De)serialization failure.
    #[error("serialization error: {0}")]
    Serde(#[from] serde_json::Error),
}

/// Convenience result alias.
pub type Result<T> = std::result::Result<T, CoreError>;
