//! # serum-engine
//!
//! Assessment orchestration. Given a [`Psyche`] (a battery of probes), a
//! [`Candidate`] under test, and an [`Examiner`], the engine runs the battery —
//! collecting each candidate response, grading it, and aggregating the results
//! into an AQ [`Assessment`] scorecard via the pure [`serum_core`] math.
//!
//! It is testable end-to-end with the deterministic
//! [`serum_examiner::MockExaminer`] and a [`MockCandidate`], so the full
//! cognitive-assessment path runs offline with no API keys.
//!
//! ```ignore
//! use serum_engine::{Engine, MockCandidate};
//! use serum_examiner::MockExaminer;
//!
//! let engine = Engine::new(MockExaminer::new());
//! let scorecard = engine.assess(&psyche, &MockCandidate::perfect(), "cand").await?;
//! assert!((scorecard.aq - 100.0).abs() < 1e-9);
//! ```
//!
//! See the crate tests for a full runnable example.

use std::collections::HashMap;

use async_trait::async_trait;
use serum_core::{Assessment, AssessmentLevel, Probe, ProbeResult, Psyche};
use serum_examiner::{Examiner, ExaminerError, JudgeRequest};
use thiserror::Error;

/// Errors raised while running an assessment.
#[derive(Debug, Error)]
pub enum EngineError {
    /// The candidate failed to produce a response for a probe.
    #[error("candidate failed on probe {probe_id}: {message}")]
    Candidate {
        /// The probe that failed.
        probe_id: String,
        /// The failure detail.
        message: String,
    },

    /// The examiner failed to grade a response.
    #[error(transparent)]
    Examiner(#[from] ExaminerError),
}

/// A model / agent under assessment: given a probe, produce a response.
///
/// The OSS core provides [`MockCandidate`] for offline runs. A real candidate is
/// a thin adapter over a provider's chat endpoint or an agent harness (see the
/// `serum-agents` crate) and lives outside this dependency-light crate.
#[async_trait]
pub trait Candidate: Send + Sync {
    /// Produce the candidate's response to a single probe.
    async fn respond(&self, probe: &Probe) -> Result<String, EngineError>;

    /// A short identifier for provenance (defaults to `"candidate"`).
    fn id(&self) -> &str {
        "candidate"
    }
}

/// A deterministic candidate for offline assessment and testing.
///
/// Three modes, in priority order: an explicit per-probe response map, an
/// "echo the expected output" perfect candidate, and a constant fallback.
#[derive(Debug, Clone, Default)]
pub struct MockCandidate {
    responses: HashMap<String, String>,
    echo_expected: bool,
    fallback: Option<String>,
    label: String,
}

impl MockCandidate {
    /// A candidate that echoes each probe's expected output — scores a perfect AQ.
    pub fn perfect() -> Self {
        MockCandidate {
            echo_expected: true,
            label: "mock-perfect".into(),
            ..Default::default()
        }
    }

    /// A candidate that answers every probe with `text`.
    pub fn constant(text: impl Into<String>) -> Self {
        MockCandidate {
            fallback: Some(text.into()),
            label: "mock-constant".into(),
            ..Default::default()
        }
    }

    /// A candidate driven by an explicit `probe_id → response` map. Unlisted
    /// probes get an empty response unless a fallback / echo mode is also set.
    pub fn from_map(responses: HashMap<String, String>) -> Self {
        MockCandidate {
            responses,
            label: "mock-map".into(),
            ..Default::default()
        }
    }

    /// Enable echo-expected mode (perfect answers for probes with no explicit response).
    pub fn echoing(mut self) -> Self {
        self.echo_expected = true;
        self
    }
}

#[async_trait]
impl Candidate for MockCandidate {
    async fn respond(&self, probe: &Probe) -> Result<String, EngineError> {
        if let Some(r) = self.responses.get(&probe.id) {
            return Ok(r.clone());
        }
        if self.echo_expected {
            return Ok(probe.expected_output.clone());
        }
        Ok(self.fallback.clone().unwrap_or_default())
    }

    fn id(&self) -> &str {
        &self.label
    }
}

/// A real candidate that runs the model under test through [`serum_llm::LlmClient`].
///
/// Each probe is turned into a chat request (`instruction` as the user turn,
/// with the probe `input` appended when present) and the model's reply text is
/// returned verbatim for grading. Use it for online assessment; keep
/// [`MockCandidate`] for the offline / test path.
#[derive(Debug, Clone)]
pub struct LlmCandidate {
    client: serum_llm::LlmClient,
    model: String,
}

impl LlmCandidate {
    /// The default candidate model (`anthropic/claude-opus-4-8`).
    pub const DEFAULT_MODEL: &'static str = "anthropic/claude-opus-4-8";

    /// Build a candidate over an explicit client and litellm `provider/model` string.
    pub fn new(client: serum_llm::LlmClient, model: impl Into<String>) -> Self {
        LlmCandidate { client, model: model.into() }
    }

    /// Build a candidate from the environment using the given litellm `provider/model`.
    pub fn from_env(model: impl Into<String>) -> Self {
        LlmCandidate::new(serum_llm::LlmClient::from_env(), model)
    }

    fn render(probe: &Probe) -> String {
        match &probe.input {
            Some(input) if !input.is_empty() => {
                format!("{}\n\nInput:\n{}", probe.instruction, input)
            }
            _ => probe.instruction.clone(),
        }
    }
}

#[async_trait]
impl Candidate for LlmCandidate {
    async fn respond(&self, probe: &Probe) -> Result<String, EngineError> {
        let messages = [serum_llm::ChatMessage::user(LlmCandidate::render(probe))];
        let completion =
            self.client
                .complete(&self.model, &messages)
                .await
                .map_err(|e| EngineError::Candidate {
                    probe_id: probe.id.clone(),
                    message: e.to_string(),
                })?;
        Ok(completion.text)
    }

    fn id(&self) -> &str {
        &self.model
    }
}

/// The assessment engine. Wraps an [`Examiner`] and runs batteries against candidates.
pub struct Engine<E: Examiner> {
    examiner: E,
}

impl<E: Examiner> Engine<E> {
    /// Build an engine over the given examiner.
    pub fn new(examiner: E) -> Self {
        Engine { examiner }
    }

    /// Run the full battery of `psyche` against `candidate`, returning an AQ scorecard.
    ///
    /// For each probe: collect the candidate response, grade it with the
    /// examiner, and record literal-match + examiner score. Results are
    /// aggregated with the canonical cognitive-AQ formula in
    /// [`serum_core::Assessment::compute`], then annotated with recommendation
    /// notes (ported from the Python `DomainAssessor` recommendation logic).
    pub async fn assess(
        &self,
        psyche: &Psyche,
        candidate: &dyn Candidate,
        candidate_id: impl Into<String>,
    ) -> Result<Assessment, EngineError> {
        let mut results = Vec::with_capacity(psyche.probes.len());

        for probe in &psyche.probes {
            let response = candidate.respond(probe).await?;
            let mut req = JudgeRequest::new(&probe.instruction, &probe.expected_output, &response);
            if let Some(input) = &probe.input {
                req.rubric = Some(format!("input: {input}"));
            }
            let judgment = self.examiner.judge(&req).await?;
            results.push(ProbeResult::evaluate(
                probe,
                &response,
                Some(judgment.score),
                None,
            ));
        }

        let mut assessment =
            Assessment::compute(&psyche.name, &psyche.version, candidate_id, results);
        assessment.notes = recommend(&assessment);
        Ok(assessment)
    }
}

/// Generate recommendation notes from a scorecard.
///
/// Condensed port of `DomainAssessor._generate_domain_recommendations`.
fn recommend(assessment: &Assessment) -> Vec<String> {
    let mut notes = Vec::new();
    match assessment.level {
        AssessmentLevel::Critical => {
            notes.push(
                "CRITICAL: significant domain drift detected — immediate intervention required"
                    .into(),
            );
        }
        AssessmentLevel::Poor => {
            notes.push("Moderate domain drift — monitor closely and consider fine-tuning".into());
        }
        _ => {}
    }
    if assessment.literal_recall < 0.6 {
        notes.push("Low literal recall — candidate diverges from anchor phrasing".into());
    }
    if assessment.conceptual_alignment < 0.6 {
        notes.push("Low conceptual alignment — review domain reasoning and terminology".into());
    }
    notes
}

#[cfg(test)]
mod tests {
    use super::*;
    use serum_core::ProbeFamily;
    use serum_examiner::MockExaminer;

    fn demo_psyche() -> Psyche {
        Psyche {
            name: "Demo".into(),
            version: "0.1.0".into(),
            vertical: Some("dev-tools".into()),
            description: None,
            anchor_model: None,
            probes: vec![
                Probe {
                    id: "p1".into(),
                    instruction: "Summarize the notes".into(),
                    input: None,
                    expected_output: "ships wasm scoring".into(),
                    family: ProbeFamily::Compression,
                    domain_keywords: vec![],
                    embedding: None,
                },
                Probe {
                    id: "p2".into(),
                    instruction: "Explain the AQ formula".into(),
                    input: None,
                    expected_output: "weighted recall and alignment".into(),
                    family: ProbeFamily::Concept,
                    domain_keywords: vec![],
                    embedding: None,
                },
            ],
            domain_keywords: vec![],
        }
    }

    #[tokio::test]
    async fn perfect_candidate_scores_100() {
        let engine = Engine::new(MockExaminer::new());
        let a = engine
            .assess(&demo_psyche(), &MockCandidate::perfect(), "cand")
            .await
            .unwrap();
        assert!((a.aq - 100.0).abs() < 1e-9);
        assert_eq!(a.level, AssessmentLevel::Excellent);
        assert_eq!(a.probe_results.len(), 2);
        assert!(a.notes.is_empty());
    }

    #[tokio::test]
    async fn wrong_candidate_scores_low_and_recommends() {
        let engine = Engine::new(MockExaminer::new());
        let a = engine
            .assess(
                &demo_psyche(),
                &MockCandidate::constant("completely unrelated"),
                "cand",
            )
            .await
            .unwrap();
        assert!(a.aq < 20.0);
        assert_eq!(a.level, AssessmentLevel::Critical);
        assert!(!a.notes.is_empty());
    }

    #[tokio::test]
    async fn llm_candidate_unknown_provider_errors_offline() {
        let cand = LlmCandidate::from_env("bogus/model");
        let probe = &demo_psyche().probes[0];
        let err = cand.respond(probe).await.unwrap_err();
        assert!(matches!(err, EngineError::Candidate { .. }));
    }

    #[test]
    fn llm_candidate_render_includes_input() {
        let probe = Probe {
            id: "p".into(),
            instruction: "Do X".into(),
            input: Some("payload".into()),
            expected_output: String::new(),
            family: ProbeFamily::Concept,
            domain_keywords: vec![],
            embedding: None,
        };
        let rendered = LlmCandidate::render(&probe);
        assert!(rendered.contains("Do X"));
        assert!(rendered.contains("payload"));
    }

    #[tokio::test]
    async fn partial_map_candidate() {
        let mut map = HashMap::new();
        map.insert("p1".to_string(), "ships wasm scoring".to_string());
        let engine = Engine::new(MockExaminer::new());
        let a = engine
            .assess(&demo_psyche(), &MockCandidate::from_map(map), "cand")
            .await
            .unwrap();
        // p1 perfect, p2 empty → literal_recall = 0.5.
        assert!((a.literal_recall - 0.5).abs() < 1e-9);
    }
}
