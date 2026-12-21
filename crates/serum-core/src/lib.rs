//! # serum-core
//!
//! The pure, embeddable, **wasm-able** scoring core for [Serum](https://github.com/agentskillspro/serum) —
//! behavioral LLM testing with a per-vertical **Alignment Quotient (AQ)**.
//!
//! This crate is deliberately free of any network, LLM, or filesystem access so
//! it compiles to `wasm32-unknown-unknown` and can power an in-browser
//! scorecard playground. It carries the algorithms ported from the archived
//! Python research project:
//!
//! - [`score::cosine_similarity`] ← `helpers.cosine_similarity`
//! - [`score::semantic_consistency`] ← `helpers.calculate_semantic_consistency`
//! - [`score::extract_numeric_score`] ← `helpers.extract_numeric_score`
//! - [`aq::cognitive_aq`] ← the canonical `0.4·literal_recall + 0.6·conceptual_alignment`
//! - [`aq::ConsistencyLevel`] / [`aq::AssessmentLevel`] ← `DomainAssessor` bands
//!
//! and the serde domain types the rest of the workspace turns on:
//! [`Skill`], [`Probe`], [`Psyche`] (a.k.a. [`Fingerprint`]), and [`Assessment`].
//!
//! ```
//! use serum_core::{Assessment, Probe, ProbeFamily, ProbeResult};
//!
//! let probe = Probe {
//!     id: "p1".into(),
//!     instruction: "Summarize the release notes".into(),
//!     input: None,
//!     expected_output: "ships wasm scoring".into(),
//!     family: ProbeFamily::Compression,
//!     domain_keywords: vec![],
//!     embedding: None,
//!     system: None,
//! };
//! let result = ProbeResult::evaluate(&probe, "ships wasm scoring", Some(9.0), None);
//! let scorecard = Assessment::compute("Demo", "0.1.0", "gpt-x", vec![result]);
//! assert!(scorecard.aq > 90.0);
//! ```

pub mod aq;
pub mod domain;
pub mod error;
pub mod score;

pub use aq::{
    cognitive_aq, weighted_alignment, AssessmentLevel, ConsistencyLevel,
    CONCEPTUAL_ALIGNMENT_WEIGHT, LITERAL_RECALL_WEIGHT,
};
pub use domain::{
    Assessment, Fingerprint, Probe, ProbeFamily, ProbeResult, Psyche, RunMode, Skill,
};
pub use error::{CoreError, Result};
pub use score::{
    cosine_similarity, extract_numeric_score, literal_match, literal_recall, semantic_consistency,
};

/// Compiles the README examples as doctests so they never drift from the API.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
pub struct ReadmeDoctests;
