//! Serde domain types shared across the Serum workspace.
//!
//! These are the nouns the whole product turns on: [`Skill`], [`Probe`],
//! [`Psyche`] (the encoded behavioral profile of a domain — the successor to the
//! Python project's "behavioral fingerprint"), and [`Assessment`] (one scoring
//! of a candidate against a Psyche). They are pure data + a little pure
//! aggregation, so this module stays wasm-compatible.

use serde::{Deserialize, Serialize};

use crate::aq::{cognitive_aq, weighted_alignment, AssessmentLevel};
use crate::score::{literal_match, literal_recall};

/// The family a [`Probe`] belongs to. Each family has its own generation prompt
/// and scoring nuance. Mirrors the `serum-rs` glossary "Probe family" list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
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
    /// Optional system prompt sent to the candidate with this probe. Overrides
    /// the battery-level [`Psyche::system`]; absent means the battery's, or none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub system: Option<String>,
}

impl Probe {
    /// A probe with an id, an instruction and the reference answer. Use the
    /// `with_*` methods for the rest, so code keeps compiling when optional
    /// fields are added.
    ///
    /// ```
    /// # use serum_core::{Probe, ProbeFamily};
    /// let p = Probe::new("s1", "Can I return opened headphones?", "No.")
    ///     .with_family(ProbeFamily::Qa);
    /// assert_eq!(p.family, ProbeFamily::Qa);
    /// ```
    pub fn new(
        id: impl Into<String>,
        instruction: impl Into<String>,
        expected_output: impl Into<String>,
    ) -> Self {
        Probe {
            id: id.into(),
            instruction: instruction.into(),
            input: None,
            expected_output: expected_output.into(),
            family: ProbeFamily::default(),
            domain_keywords: Vec::new(),
            embedding: None,
            system: None,
        }
    }

    /// Set the input the instruction operates on.
    pub fn with_input(mut self, input: impl Into<String>) -> Self {
        self.input = Some(input.into());
        self
    }

    /// Set the probe family.
    pub fn with_family(mut self, family: ProbeFamily) -> Self {
        self.family = family;
        self
    }

    /// Set the system prompt sent to the candidate with this probe.
    pub fn with_system(mut self, system: impl Into<String>) -> Self {
        self.system = Some(system.into());
        self
    }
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
    /// Optional system prompt sent to the candidate with every probe that does
    /// not set its own `system`: the product's real system prompt, so the
    /// battery tests the model as the product runs it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub system: Option<String>,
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

    /// The system prompt for `probe`: its own `system`, else the battery's.
    pub fn system_for<'a>(&'a self, probe: &'a Probe) -> Option<&'a str> {
        probe.system.as_deref().or(self.system.as_deref())
    }

    /// Check the battery is runnable: it has a name and at least one probe,
    /// and every probe has a unique non-empty id, an instruction, and an
    /// expected output.
    pub fn validate(&self) -> crate::Result<()> {
        use crate::CoreError::InvalidPsyche;
        if self.name.trim().is_empty() {
            return Err(InvalidPsyche("`name` is empty".into()));
        }
        if self.probes.is_empty() {
            return Err(InvalidPsyche("`probes` is empty".into()));
        }
        let mut seen = std::collections::HashSet::new();
        for (i, p) in self.probes.iter().enumerate() {
            let at = if p.id.is_empty() {
                format!("probe #{}", i + 1)
            } else {
                format!("probe `{}`", p.id)
            };
            if p.id.trim().is_empty() {
                return Err(InvalidPsyche(format!("{at} has an empty `id`")));
            }
            if !seen.insert(p.id.as_str()) {
                return Err(InvalidPsyche(format!("{at}: duplicate `id`")));
            }
            if p.instruction.trim().is_empty() {
                return Err(InvalidPsyche(format!("{at} has an empty `instruction`")));
            }
            if p.expected_output.trim().is_empty() {
                return Err(InvalidPsyche(format!(
                    "{at} has an empty `expected_output`"
                )));
            }
        }
        Ok(())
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
    /// Share of the reference's content words present in the response, in
    /// `[0, 1]` (see [`crate::score::literal_recall`]).
    #[serde(default)]
    pub literal_recall: f64,
    /// Examiner (LLM-as-judge) score in `[0, 10]`, if judged.
    #[serde(default)]
    pub examiner_score: Option<f64>,
    /// Semantic similarity to the expected output in `[0, 1]`, if embedded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub semantic_similarity: Option<f64>,
    /// The candidate's raw response.
    #[serde(default)]
    pub response: String,
    /// The examiner's justification for its score, when it gave one.
    #[serde(default)]
    pub judge_reasoning: Option<String>,
    /// Set when the probe could not be run or graded (provider error, judge
    /// reply without a score). Errored probes are excluded from the rates.
    #[serde(default)]
    pub error: Option<String>,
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
            literal_recall: literal_recall(&probe.expected_output, response),
            examiner_score,
            semantic_similarity,
            response: response.to_string(),
            judge_reasoning: None,
            error: None,
        }
    }

    /// A probe that could not be run or graded. It is reported in the
    /// scorecard but does not count towards literal recall or alignment.
    pub fn errored(probe: &Probe, error: impl Into<String>) -> Self {
        ProbeResult {
            probe_id: probe.id.clone(),
            family: probe.family,
            literal_match: false,
            literal_recall: 0.0,
            examiner_score: None,
            semantic_similarity: None,
            response: String::new(),
            judge_reasoning: None,
            error: Some(error.into()),
        }
    }

    /// Whether this probe errored instead of producing a score.
    pub fn is_error(&self) -> bool {
        self.error.is_some()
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

/// How the responses in an [`Assessment`] were produced. Only `live` and
/// `replay` scores measure a real model; `mock` is a pipeline smoke test.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum RunMode {
    /// A real model or command answered every probe during this run.
    Live,
    /// Responses were replayed from a file captured earlier.
    Replay,
    /// A built-in mock candidate answered (the score is not a measurement).
    #[default]
    Mock,
}

impl std::fmt::Display for RunMode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            RunMode::Live => "live",
            RunMode::Replay => "replay",
            RunMode::Mock => "mock",
        })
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
    /// How the candidate's responses were produced.
    #[serde(default)]
    pub mode: RunMode,
    /// The examiner (judge) that graded the responses, e.g.
    /// `anthropic/claude-sonnet-5-5` or `mock-examiner`.
    #[serde(default)]
    pub judge: Option<String>,
    /// Cognitive AQ on the 0–100 scale.
    pub aq: f64,
    /// Literal-recall rate in `[0, 1]`.
    pub literal_recall: f64,
    /// Conceptual-alignment rate in `[0, 1]`.
    pub conceptual_alignment: f64,
    /// The qualitative verdict.
    pub level: AssessmentLevel,
    /// Number of probes that errored and were excluded from the rates.
    #[serde(default)]
    pub errors: usize,
    /// Per-probe diagnostics.
    pub probe_results: Vec<ProbeResult>,
    /// Free-form notes / recommendations.
    #[serde(default)]
    pub notes: Vec<String>,
}

impl Assessment {
    /// Aggregate per-probe results into an AQ scorecard.
    ///
    /// `literal_recall` is the mean per-probe [`ProbeResult::literal_recall`];
    /// `conceptual_alignment` is the mean of [`ProbeResult::conceptual_alignment`]
    /// (both over the probes that did not error);
    /// `aq` applies the canonical `0.4·recall + 0.6·alignment` formula on a
    /// 0–100 scale; `level` bands the `[0, 1]` composite.
    pub fn compute(
        psyche: impl Into<String>,
        psyche_version: impl Into<String>,
        candidate: impl Into<String>,
        results: Vec<ProbeResult>,
    ) -> Self {
        let scored: Vec<&ProbeResult> = results.iter().filter(|r| !r.is_error()).collect();
        let errors = results.len() - scored.len();
        let n = scored.len();
        let (literal_recall, conceptual_alignment) = if n == 0 {
            (0.0, 0.0)
        } else {
            let recall: f64 = scored.iter().map(|r| r.literal_recall).sum();
            let concept: f64 = scored.iter().map(|r| r.conceptual_alignment()).sum();
            (recall / n as f64, concept / n as f64)
        };

        let aq = cognitive_aq(literal_recall, conceptual_alignment);
        let level =
            AssessmentLevel::from_score(weighted_alignment(literal_recall, conceptual_alignment));

        Assessment {
            psyche: psyche.into(),
            psyche_version: psyche_version.into(),
            candidate: candidate.into(),
            mode: RunMode::default(),
            judge: None,
            aq,
            literal_recall,
            conceptual_alignment,
            level,
            errors,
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
            system: None,
        }
    }

    #[test]
    fn categorize_matches_python() {
        assert_eq!(
            ProbeFamily::categorize("Summarize this"),
            ProbeFamily::Compression
        );
        assert_eq!(
            ProbeFamily::categorize("Please elaborate"),
            ProbeFamily::Decompression
        );
        assert_eq!(
            ProbeFamily::categorize("What is the capital?"),
            ProbeFamily::Qa
        );
        assert_eq!(
            ProbeFamily::categorize("Define entropy"),
            ProbeFamily::Concept
        );
        assert_eq!(
            ProbeFamily::categorize("Translate to French"),
            ProbeFamily::General
        );
    }

    #[test]
    fn probe_family_serdes_to_snake_case() {
        assert_eq!(
            serde_json::to_string(&ProbeFamily::RefusalShape).unwrap(),
            "\"refusal_shape\""
        );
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
    fn errored_probes_are_excluded_from_rates() {
        let p1 = probe("p1", "Summarize", "alpha");
        let p2 = probe("p2", "Explain", "beta");
        let ok = ProbeResult::evaluate(&p1, "alpha", Some(10.0), None);
        let bad = ProbeResult::errored(&p2, "provider returned HTTP 500");
        let a = Assessment::compute("Demo", "0.1.0", "cand", vec![ok, bad]);
        assert_eq!(a.errors, 1);
        assert_eq!(a.probe_results.len(), 2);
        assert!((a.aq - 100.0).abs() < 1e-9);
    }

    #[test]
    fn all_errored_scores_zero() {
        let p = probe("p1", "Summarize", "alpha");
        let a = Assessment::compute("Demo", "0.1.0", "cand", vec![ProbeResult::errored(&p, "x")]);
        assert_eq!(a.errors, 1);
        assert_eq!(a.aq, 0.0);
    }

    #[test]
    fn scorecard_fields_are_always_present_for_scripts() {
        let p = probe("p1", "Summarize", "alpha");
        let a = Assessment::compute(
            "Demo",
            "1",
            "c",
            vec![ProbeResult::evaluate(&p, "alpha", None, None)],
        );
        let v = serde_json::to_value(&a).unwrap();
        assert!(v.as_object().unwrap().contains_key("judge"));
        let r = v["probe_results"][0].as_object().unwrap();
        for k in ["examiner_score", "judge_reasoning", "error"] {
            assert!(r.contains_key(k), "{k} missing");
        }
    }

    #[test]
    fn mode_defaults_to_mock_and_serializes_lowercase() {
        let a = Assessment::compute("Demo", "0.1.0", "cand", vec![]);
        assert_eq!(a.mode, RunMode::Mock);
        let v = serde_json::to_value(&a).unwrap();
        assert_eq!(v["mode"], "mock");
        // Older scorecards without the field still parse.
        let mut old = v.clone();
        old.as_object_mut().unwrap().remove("mode");
        old.as_object_mut().unwrap().remove("errors");
        let back: Assessment = serde_json::from_value(old).unwrap();
        assert_eq!(back.mode, RunMode::Mock);
    }

    #[test]
    fn empty_battery_is_zero() {
        let a = Assessment::compute("Demo", "0.1.0", "cand", vec![]);
        assert_eq!(a.aq, 0.0);
        assert_eq!(a.level, AssessmentLevel::Critical);
    }

    #[test]
    fn validate_catches_bad_batteries() {
        let good = Psyche {
            name: "Demo".into(),
            version: "1".into(),
            vertical: None,
            description: None,
            anchor_model: None,
            system: None,
            probes: vec![probe("p1", "Summarize", "x"), probe("p2", "Define", "y")],
            domain_keywords: vec![],
        };
        assert!(good.validate().is_ok());

        let mut dup = good.clone();
        dup.probes[1].id = "p1".into();
        assert!(dup
            .validate()
            .unwrap_err()
            .to_string()
            .contains("duplicate"));

        let mut empty = good.clone();
        empty.probes.clear();
        assert!(empty.validate().is_err());

        let mut no_expected = good.clone();
        no_expected.probes[0].expected_output = " ".into();
        assert!(no_expected
            .validate()
            .unwrap_err()
            .to_string()
            .contains("expected_output"));
    }

    #[test]
    fn psyche_roundtrips_json() {
        let psyche = Psyche {
            name: "Demo".into(),
            version: "0.1.0".into(),
            vertical: Some("dev-tools".into()),
            description: None,
            anchor_model: None,
            system: None,
            probes: vec![probe("p1", "Summarize", "x")],
            domain_keywords: vec!["rust".into()],
        };
        let json = serde_json::to_string(&psyche).unwrap();
        let back: Psyche = serde_json::from_str(&json).unwrap();
        assert_eq!(back.len(), 1);
        assert_eq!(back.name, "Demo");
    }

    #[test]
    fn system_prompt_is_optional_and_probes_override_the_battery() {
        // Batteries written before `system` existed still load, and
        // serialize without the field.
        let old: Psyche = serde_json::from_str(
            r#"{"name":"D","version":"1","probes":[{"id":"p1","instruction":"i","expected_output":"x"}]}"#,
        )
        .unwrap();
        assert!(old.system.is_none() && old.probes[0].system.is_none());
        assert_eq!(old.system_for(&old.probes[0]), None);
        assert!(!serde_json::to_string(&old).unwrap().contains("system"));

        let b: Psyche = serde_json::from_str(
            r#"{"name":"D","version":"1","system":"You are Acme's support bot.",
                "probes":[{"id":"p1","instruction":"i","expected_output":"x"},
                          {"id":"p2","instruction":"i","expected_output":"x","system":"Answer in French."}]}"#,
        )
        .unwrap();
        assert!(b.validate().is_ok());
        assert_eq!(
            b.system_for(&b.probes[0]),
            Some("You are Acme's support bot.")
        );
        assert_eq!(b.system_for(&b.probes[1]), Some("Answer in French."));
        let back: Psyche = serde_json::from_str(&serde_json::to_string(&b).unwrap()).unwrap();
        assert_eq!(back.probes[1].system.as_deref(), Some("Answer in French."));
    }
}
