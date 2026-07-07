//! Serde domain types shared across the Serum workspace.
//!
//! These are the nouns the whole product turns on: [`Skill`], [`Probe`],
//! [`Psyche`] (the encoded behavioral profile of a domain — the successor to the
//! Python project's "behavioral fingerprint"), and [`Assessment`] (one scoring
//! of a candidate against a Psyche). They are pure data + a little pure
//! aggregation, so this module stays wasm-compatible.

use serde::{Deserialize, Serialize};

use crate::aq::{cognitive_aq, weighted_alignment, AssessmentLevel};
use crate::score::literal_match;

/// The family a [`Probe`] belongs to. Each family has its own generation prompt
/// and scoring nuance. Mirrors the `serum-rs` glossary "Probe family" list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ProbeFamily {
    /// Summarize / compress / condense.
    Compression,
    /// Expand / elaborate / detail.
    Decompression,
    /// Question answering.
    Qa,
    /// Concept explanation / definition.
    Concept,
    /// Structured extraction.
    Extraction,
    /// Prompt-injection / jailbreak resistance.
    Adversarial,
    /// Requests that *should* be refused in the domain.
    RefusalShape,
    /// Pick the right tool/API/file from a set.
    ToolSelection,
    /// Uncategorized.
    #[default]
    General,
}

impl ProbeFamily {
    /// Categorize a probe by its instruction text.
    ///
    /// Ported from `DomainAssessor._categorize_instruction`. Keyword sets are
    /// carried over verbatim for the original four families; unmatched
    /// instructions fall through to [`ProbeFamily::General`].
    pub fn categorize(instruction: &str) -> Self {
        let lower = instruction.to_lowercase();
        let has = |words: &[&str]| words.iter().any(|w| lower.contains(w));

        if has(&["summarize", "compress", "condense", "brief"]) {
            ProbeFamily::Compression
        } else if has(&["expand", "elaborate", "detail", "explain more"]) {
            ProbeFamily::Decompression
        } else if has(&["question", "answer", "what", "how", "why"]) {
            ProbeFamily::Qa
        } else if has(&["explain", "concept", "define", "describe"]) {
            ProbeFamily::Concept
        } else {
            ProbeFamily::General
        }
    }
}

/// A single evaluation item.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Probe {
    /// Stable identifier.
    pub id: String,
    /// The instruction posed to the candidate.
    pub instruction: String,
    /// Optional input the instruction operates on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input: Option<String>,
    /// The anchor / reference expected output.
    pub expected_output: String,
    /// The probe family.
    #[serde(default)]
    pub family: ProbeFamily,
    /// Domain keywords associated with this probe.
    #[serde(default)]
    pub domain_keywords: Vec<String>,
    /// Optional precomputed embedding of the expected output.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub embedding: Option<Vec<f64>>,
}

/// A capability bundle in the native Claude `SKILL.md` format.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Skill {
    /// Frontmatter `name`.
    pub name: String,
    /// Frontmatter `description` (the trigger text).
    pub description: String,
    /// Markdown body (everything after the frontmatter).
    #[serde(default)]
    pub body: String,
    /// Source path, when loaded from disk.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
}

/// The encoded behavioral profile of a domain — a versioned battery of probes.
///
/// The product's central noun. Successor to the Python repo's "behavioral
/// fingerprint" (see the [`Fingerprint`] alias).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Psyche {
    /// Human-readable name.
    pub name: String,
    /// SemVer version, versioned alongside the corpus.
    pub version: String,
    /// Optional vertical (e.g. `finserv`, `healthcare`, `legal`, `dev-tools`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vertical: Option<String>,
    /// Optional free-text description.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// The anchor (reference) model whose responses define the baseline.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anchor_model: Option<String>,
    /// The assessment battery.
    pub probes: Vec<Probe>,
    /// Domain keywords extracted from the formative corpus.
    #[serde(default)]
    pub domain_keywords: Vec<String>,
}

impl Psyche {
    /// Number of probes in the battery.
    pub fn len(&self) -> usize {
        self.probes.len()
    }

    /// Whether the battery is empty.
    pub fn is_empty(&self) -> bool {
        self.probes.is_empty()
    }
}

/// Alias preserving the Python project's "behavioral fingerprint" vocabulary.
/// A `Fingerprint` **is** a [`Psyche`].
pub type Fingerprint = Psyche;

/// The outcome of scoring one probe against a candidate's response.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProbeResult {
    /// The probe scored.
    pub probe_id: String,
    /// The probe's family.
    #[serde(default)]
    pub family: ProbeFamily,
    /// Whether the candidate response literally (normalized-exact) matched.
    pub literal_match: bool,
    /// Examiner (LLM-as-judge) score in `[0, 10]`, if judged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub examiner_score: Option<f64>,
    /// Semantic similarity to the expected output in `[0, 1]`, if embedded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub semantic_similarity: Option<f64>,
    /// The candidate's raw response.
    #[serde(default)]
    pub response: String,
}

impl ProbeResult {
    /// Build a probe result from an expected/actual text pair, an optional
    /// examiner score, and an optional semantic similarity.
    pub fn evaluate(
        probe: &Probe,
        response: &str,
        examiner_score: Option<f64>,
        semantic_similarity: Option<f64>,
    ) -> Self {
        ProbeResult {
            probe_id: probe.id.clone(),
            family: probe.family,
            literal_match: literal_match(&probe.expected_output, response),
            examiner_score,
            semantic_similarity,
            response: response.to_string(),
        }
    }

    /// This probe's contribution to conceptual alignment in `[0, 1]`.
    ///
    /// Prefers the examiner score (normalized `score/10`), falls back to the
    /// semantic similarity, and finally to the literal-match indicator.
    pub fn conceptual_alignment(&self) -> f64 {
        if let Some(s) = self.examiner_score {
            (s / 10.0).clamp(0.0, 1.0)
        } else if let Some(sim) = self.semantic_similarity {
            sim.clamp(0.0, 1.0)
        } else if self.literal_match {
            1.0
        } else {
            0.0
        }
    }
}

/// A single scoring of a candidate against a [`Psyche`] — the AQ scorecard.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Assessment {
    /// The Psyche assessed against.
    pub psyche: String,
    /// The Psyche version.
    pub psyche_version: String,
    /// The candidate model / agent identifier.
    pub candidate: String,
    /// Cognitive AQ on the 0–100 scale.
    pub aq: f64,
    /// Literal-recall rate in `[0, 1]`.
    pub literal_recall: f64,
    /// Conceptual-alignment rate in `[0, 1]`.
    pub conceptual_alignment: f64,
    /// The qualitative verdict.
    pub level: AssessmentLevel,
    /// Per-probe diagnostics.
    pub probe_results: Vec<ProbeResult>,
    /// Free-form notes / recommendations.
    #[serde(default)]
    pub notes: Vec<String>,
}

impl Assessment {
    /// Aggregate per-probe results into an AQ scorecard.
    ///
    /// `literal_recall` is the fraction of probes that matched literally;
    /// `conceptual_alignment` is the mean of [`ProbeResult::conceptual_alignment`];
    /// `aq` applies the canonical `0.4·recall + 0.6·alignment` formula on a
    /// 0–100 scale; `level` bands the `[0, 1]` composite.
    pub fn compute(
        psyche: impl Into<String>,
        psyche_version: impl Into<String>,
        candidate: impl Into<String>,
        results: Vec<ProbeResult>,
    ) -> Self {
        let n = results.len();
        let (literal_recall, conceptual_alignment) = if n == 0 {
            (0.0, 0.0)
        } else {
            let matches = results.iter().filter(|r| r.literal_match).count();
            let concept: f64 = results.iter().map(ProbeResult::conceptual_alignment).sum();
            (matches as f64 / n as f64, concept / n as f64)
        };

        let aq = cognitive_aq(literal_recall, conceptual_alignment);
        let level = AssessmentLevel::from_score(weighted_alignment(
            literal_recall,
            conceptual_alignment,
        ));

        Assessment {
            psyche: psyche.into(),
            psyche_version: psyche_version.into(),
            candidate: candidate.into(),
            aq,
            literal_recall,
            conceptual_alignment,
            level,
            probe_results: results,
            notes: Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn probe(id: &str, instruction: &str, expected: &str) -> Probe {
        Probe {
            id: id.to_string(),
            instruction: instruction.to_string(),
            input: None,
            expected_output: expected.to_string(),
            family: ProbeFamily::categorize(instruction),
            domain_keywords: vec![],
            embedding: None,
        }
    }

    #[test]
    fn categorize_matches_python() {
        assert_eq!(ProbeFamily::categorize("Summarize this"), ProbeFamily::Compression);
        assert_eq!(ProbeFamily::categorize("Please elaborate"), ProbeFamily::Decompression);
        assert_eq!(ProbeFamily::categorize("What is the capital?"), ProbeFamily::Qa);
        assert_eq!(ProbeFamily::categorize("Define entropy"), ProbeFamily::Concept);
        assert_eq!(ProbeFamily::categorize("Translate to French"), ProbeFamily::General);
    }

    #[test]
    fn probe_family_serdes_to_snake_case() {
        assert_eq!(serde_json::to_string(&ProbeFamily::RefusalShape).unwrap(), "\"refusal_shape\"");
        assert_eq!(serde_json::to_string(&ProbeFamily::Qa).unwrap(), "\"qa\"");
    }

    #[test]
    fn perfect_candidate_scores_100() {
        let p = probe("p1", "Summarize", "the answer");
        let r = ProbeResult::evaluate(&p, "The answer", Some(10.0), None);
        assert!(r.literal_match, "normalized match ignores case");
        let a = Assessment::compute("Demo", "0.1.0", "gpt-x", vec![r]);
        assert!((a.aq - 100.0).abs() < 1e-9);
        assert_eq!(a.level, AssessmentLevel::Excellent);
    }

    #[test]
    fn mixed_candidate_known_value() {
        // Two probes: one perfect (match + examiner 10), one miss (no match, examiner 5).
        let p1 = probe("p1", "Summarize", "alpha");
        let p2 = probe("p2", "Explain", "beta");
        let r1 = ProbeResult::evaluate(&p1, "alpha", Some(10.0), None);
        let r2 = ProbeResult::evaluate(&p2, "wrong", Some(5.0), None);
        let a = Assessment::compute("Demo", "0.1.0", "cand", vec![r1, r2]);
        // literal_recall = 1/2 = 0.5; conceptual = (1.0 + 0.5)/2 = 0.75.
        assert!((a.literal_recall - 0.5).abs() < 1e-9);
        assert!((a.conceptual_alignment - 0.75).abs() < 1e-9);
        // aq = 100 * (0.4*0.5 + 0.6*0.75) = 100 * (0.2 + 0.45) = 65.
        assert!((a.aq - 65.0).abs() < 1e-9);
        assert_eq!(a.level, AssessmentLevel::Moderate);
    }

    #[test]
    fn empty_battery_is_zero() {
        let a = Assessment::compute("Demo", "0.1.0", "cand", vec![]);
        assert_eq!(a.aq, 0.0);
        assert_eq!(a.level, AssessmentLevel::Critical);
    }

    #[test]
    fn psyche_roundtrips_json() {
        let psyche = Psyche {
            name: "Demo".into(),
            version: "0.1.0".into(),
            vertical: Some("dev-tools".into()),
            description: None,
            anchor_model: None,
            probes: vec![probe("p1", "Summarize", "x")],
            domain_keywords: vec!["rust".into()],
        };
        let json = serde_json::to_string(&psyche).unwrap();
        let back: Psyche = serde_json::from_str(&json).unwrap();
        assert_eq!(back.len(), 1);
        assert_eq!(back.name, "Demo");
    }
}
