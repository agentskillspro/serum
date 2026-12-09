//! Alignment Quotient (AQ) computation and the qualitative bands that surround it.
//!
//! The canonical cognitive formula, carried over verbatim from the Python
//! research project (`serum/assessment/domain_assessor.py` and
//! `serum/fingerprint/cross_model_tester.py`):
//!
//! ```text
//! cognitive_AQ = 0.4 · literal_recall + 0.6 · conceptual_alignment
//! ```
//!
//! `literal_recall` is the strict/exact-match rate and `conceptual_alignment`
//! is the semantic + examiner-judged rate, each in `[0, 1]`. The composite is
//! reported on a 0–100 IQ-style scale (per the `serum-rs` glossary).

use serde::{Deserialize, Serialize};

/// Weight on literal recall (strict/exact-match rate) in the cognitive AQ formula.
pub const LITERAL_RECALL_WEIGHT: f64 = 0.4;

/// Weight on conceptual alignment (semantic + examiner) in the cognitive AQ formula.
pub const CONCEPTUAL_ALIGNMENT_WEIGHT: f64 = 0.6;

/// The weighted alignment composite in `[0.0, 1.0]`.
///
/// This is the Python `domain_consistency = strict_accuracy·0.4 + fuzzy·0.6`
/// value. Inputs are clamped to `[0, 1]` first.
pub fn weighted_alignment(literal_recall: f64, conceptual_alignment: f64) -> f64 {
    let lr = literal_recall.clamp(0.0, 1.0);
    let ca = conceptual_alignment.clamp(0.0, 1.0);
    LITERAL_RECALL_WEIGHT * lr + CONCEPTUAL_ALIGNMENT_WEIGHT * ca
}

/// Cognitive AQ on the 0–100 scale.
///
/// `cognitive_aq(lr, ca) = 100 · (0.4·lr + 0.6·ca)`.
///
/// ```
/// # use serum_core::aq::cognitive_aq;
/// assert!((cognitive_aq(1.0, 1.0) - 100.0).abs() < 1e-9);
/// assert!((cognitive_aq(0.8, 0.9) - 86.0).abs() < 1e-9);
/// ```
pub fn cognitive_aq(literal_recall: f64, conceptual_alignment: f64) -> f64 {
    weighted_alignment(literal_recall, conceptual_alignment) * 100.0
}

/// Per-instruction-type response-consistency band.
///
/// Ported from `DomainAssessor._determine_consistency_level`. Thresholds are on
/// the mean pairwise semantic similarity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ConsistencyLevel {
    /// similarity > 0.85
    VeryHigh,
    /// similarity > 0.75
    High,
    /// similarity > 0.65
    Medium,
    /// similarity > 0.50
    Low,
    /// similarity <= 0.50
    VeryLow,
}

impl ConsistencyLevel {
    /// Classify a semantic-similarity value into a band.
    pub fn from_similarity(similarity: f64) -> Self {
        if similarity > 0.85 {
            ConsistencyLevel::VeryHigh
        } else if similarity > 0.75 {
            ConsistencyLevel::High
        } else if similarity > 0.65 {
            ConsistencyLevel::Medium
        } else if similarity > 0.5 {
            ConsistencyLevel::Low
        } else {
            ConsistencyLevel::VeryLow
        }
    }
}

impl std::fmt::Display for ConsistencyLevel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let s = match self {
            ConsistencyLevel::VeryHigh => "VERY_HIGH",
            ConsistencyLevel::High => "HIGH",
            ConsistencyLevel::Medium => "MEDIUM",
            ConsistencyLevel::Low => "LOW",
            ConsistencyLevel::VeryLow => "VERY_LOW",
        };
        f.write_str(s)
    }
}

/// Overall behavioral-alignment verdict.
///
/// Ported from `DomainAssessor._determine_overall_assessment`. Thresholds are on
/// the confidence-adjusted alignment composite in `[0, 1]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum AssessmentLevel {
    /// adjusted composite > 0.85
    Excellent,
    /// adjusted composite > 0.75
    Good,
    /// adjusted composite > 0.60
    Moderate,
    /// adjusted composite > 0.40
    Poor,
    /// adjusted composite <= 0.40
    Critical,
}

impl AssessmentLevel {
    /// Classify a `[0, 1]` alignment composite (optionally confidence-adjusted).
    pub fn from_score(score: f64) -> Self {
        if score > 0.85 {
            AssessmentLevel::Excellent
        } else if score > 0.75 {
            AssessmentLevel::Good
        } else if score > 0.6 {
            AssessmentLevel::Moderate
        } else if score > 0.4 {
            AssessmentLevel::Poor
        } else {
            AssessmentLevel::Critical
        }
    }
}

impl std::fmt::Display for AssessmentLevel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let s = match self {
            AssessmentLevel::Excellent => "EXCELLENT",
            AssessmentLevel::Good => "GOOD",
            AssessmentLevel::Moderate => "MODERATE",
            AssessmentLevel::Poor => "POOR",
            AssessmentLevel::Critical => "CRITICAL",
        };
        f.write_str(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aq_endpoints() {
        assert!((cognitive_aq(1.0, 1.0) - 100.0).abs() < 1e-9);
        assert!((cognitive_aq(0.0, 0.0)).abs() < 1e-9);
        assert!((cognitive_aq(0.5, 0.5) - 50.0).abs() < 1e-9);
    }

    #[test]
    fn aq_known_value_matches_python() {
        // Python domain_consistency example: strict 0.8, fuzzy 0.9 -> 0.86.
        assert!((weighted_alignment(0.8, 0.9) - 0.86).abs() < 1e-9);
        assert!((cognitive_aq(0.8, 0.9) - 86.0).abs() < 1e-9);
    }

    #[test]
    fn aq_weights_conceptual_more() {
        // 0.6 weight on conceptual means it dominates a pure-recall model.
        let recall_heavy = cognitive_aq(1.0, 0.0);
        let concept_heavy = cognitive_aq(0.0, 1.0);
        assert!((recall_heavy - 40.0).abs() < 1e-9);
        assert!((concept_heavy - 60.0).abs() < 1e-9);
    }

    #[test]
    fn aq_clamps_inputs() {
        assert!((cognitive_aq(2.0, 2.0) - 100.0).abs() < 1e-9);
        assert!((cognitive_aq(-1.0, -1.0)).abs() < 1e-9);
    }

    #[test]
    fn consistency_bands() {
        assert_eq!(
            ConsistencyLevel::from_similarity(0.9),
            ConsistencyLevel::VeryHigh
        );
        assert_eq!(
            ConsistencyLevel::from_similarity(0.8),
            ConsistencyLevel::High
        );
        assert_eq!(
            ConsistencyLevel::from_similarity(0.7),
            ConsistencyLevel::Medium
        );
        assert_eq!(
            ConsistencyLevel::from_similarity(0.6),
            ConsistencyLevel::Low
        );
        assert_eq!(
            ConsistencyLevel::from_similarity(0.4),
            ConsistencyLevel::VeryLow
        );
    }

    #[test]
    fn assessment_bands() {
        assert_eq!(AssessmentLevel::from_score(0.9), AssessmentLevel::Excellent);
        assert_eq!(AssessmentLevel::from_score(0.8), AssessmentLevel::Good);
        assert_eq!(AssessmentLevel::from_score(0.65), AssessmentLevel::Moderate);
        assert_eq!(AssessmentLevel::from_score(0.5), AssessmentLevel::Poor);
        assert_eq!(AssessmentLevel::from_score(0.3), AssessmentLevel::Critical);
    }

    #[test]
    fn levels_display_matches_python_labels() {
        assert_eq!(ConsistencyLevel::VeryHigh.to_string(), "VERY_HIGH");
        assert_eq!(AssessmentLevel::Excellent.to_string(), "EXCELLENT");
    }
}
