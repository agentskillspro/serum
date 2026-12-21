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
//! let engine = Engine::new(MockExaminer::new()).with_concurrency(4);
//! let scorecard = engine.assess(&psyche, &MockCandidate::perfect(), "cand").await?;
//! assert!((scorecard.aq - 100.0).abs() < 1e-9);
//! ```
//!
//! Probes run with bounded concurrency. A probe whose candidate or judge call
//! fails is recorded as errored and excluded from the rates (unless
//! [`Engine::fail_fast`] is set), so one flaky request never throws away a run.
//!
//! See the crate tests for a full runnable example.

use std::collections::HashMap;
use std::sync::Arc;

use async_trait::async_trait;
use futures::stream::{self, StreamExt};
use serum_core::{Assessment, AssessmentLevel, Probe, ProbeResult, Psyche, RunMode};
use serum_examiner::{Examiner, ExaminerError, JudgeRequest};
use thiserror::Error;

/// Errors raised while running an assessment.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum EngineError {
    /// A candidate failed to produce a response for a probe.
    #[error("candidate failed on probe {probe_id}: {message}")]
    Candidate {
        /// The probe that failed.
        probe_id: String,
        /// The failure detail.
        message: String,
    },

    /// A model candidate's provider call failed; `source` keeps the typed
    /// [`serum_llm::LlmError`] (missing key, rate limit, timeout, …).
    #[error("candidate failed on probe {probe_id}: {source}")]
    Provider {
        /// The probe that failed.
        probe_id: String,
        /// The provider error.
        #[source]
        source: serum_llm::LlmError,
    },

    /// The examiner failed to grade a response.
    #[error(transparent)]
    Examiner(#[from] ExaminerError),
}

/// A model / agent under assessment: given a probe, produce a response.
///
/// This crate ships [`LlmCandidate`] (a real model via [`serum_llm`]) and
/// [`MockCandidate`] (offline / replay). Anything else — a CLI agent, an HTTP
/// app — is a small adapter implementing this trait.
#[async_trait]
pub trait Candidate: Send + Sync {
    /// Produce the candidate's response to a single probe.
    async fn respond(&self, probe: &Probe) -> Result<String, EngineError>;

    /// A short identifier for provenance (defaults to `"candidate"`).
    fn id(&self) -> &str {
        "candidate"
    }

    /// How this candidate produces responses (defaults to [`RunMode::Live`]).
    fn mode(&self) -> RunMode {
        RunMode::Live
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
    replay: bool,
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
    /// Reports [`RunMode::Replay`]: the responses are real, captured earlier.
    pub fn from_map(responses: HashMap<String, String>) -> Self {
        MockCandidate {
            responses,
            label: "mock-map".into(),
            replay: true,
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

    fn mode(&self) -> RunMode {
        if self.replay && !self.echo_expected {
            RunMode::Replay
        } else {
            RunMode::Mock
        }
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
    /// The default candidate model.
    pub const DEFAULT_MODEL: &'static str = serum_llm::DEFAULT_ANTHROPIC_SPEC;

    /// Build a candidate over an explicit client and litellm `provider/model` string.
    pub fn new(client: serum_llm::LlmClient, model: impl Into<String>) -> Self {
        LlmCandidate {
            client,
            model: model.into(),
        }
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

    /// The chat for one probe: its system prompt (when set) as a system
    /// message, then the rendered instruction as the user turn.
    fn messages(probe: &Probe) -> Vec<serum_llm::ChatMessage> {
        let mut messages = Vec::with_capacity(2);
        if let Some(system) = probe.system.as_deref().filter(|s| !s.trim().is_empty()) {
            messages.push(serum_llm::ChatMessage::system(system));
        }
        messages.push(serum_llm::ChatMessage::user(LlmCandidate::render(probe)));
        messages
    }
}

#[async_trait]
impl Candidate for LlmCandidate {
    async fn respond(&self, probe: &Probe) -> Result<String, EngineError> {
        let messages = LlmCandidate::messages(probe);
        let completion = self
            .client
            .complete(&self.model, &messages)
            .await
            .map_err(|source| EngineError::Provider {
                probe_id: probe.id.clone(),
                source,
            })?;
        Ok(completion.text)
    }

    fn id(&self) -> &str {
        &self.model
    }
}

/// Progress callback: `(completed, total)` after each probe finishes.
pub type Progress = Arc<dyn Fn(usize, usize) + Send + Sync>;

/// The assessment engine. Wraps an [`Examiner`] and runs batteries against candidates.
pub struct Engine<E: Examiner> {
    examiner: E,
    concurrency: usize,
    fail_fast: bool,
    progress: Option<Progress>,
}

impl<E: Examiner> Engine<E> {
    /// Build an engine over the given examiner (sequential, error-tolerant).
    pub fn new(examiner: E) -> Self {
        Engine {
            examiner,
            concurrency: 1,
            fail_fast: false,
            progress: None,
        }
    }

    /// Run up to `n` probes at once (minimum 1). Results keep battery order.
    pub fn with_concurrency(mut self, n: usize) -> Self {
        self.concurrency = n.max(1);
        self
    }

    /// Abort the whole assessment on the first probe error instead of
    /// recording the probe as errored and carrying on.
    pub fn fail_fast(mut self, yes: bool) -> Self {
        self.fail_fast = yes;
        self
    }

    /// Report progress after each probe completes.
    pub fn on_progress(mut self, progress: Progress) -> Self {
        self.progress = Some(progress);
        self
    }

    /// Run one probe: candidate response, then examiner grade.
    async fn run_probe(
        &self,
        probe: &Probe,
        candidate: &dyn Candidate,
    ) -> Result<ProbeResult, EngineError> {
        let response = candidate.respond(probe).await?;
        let mut req = JudgeRequest::new(&probe.instruction, &probe.expected_output, &response);
        if let Some(input) = &probe.input {
            req.rubric = Some(format!("input: {input}"));
        }
        let judgment = self.examiner.judge(&req).await?;
        let mut result = ProbeResult::evaluate(probe, &response, Some(judgment.score), None);
        result.judge_reasoning = Some(judgment.reasoning);
        Ok(result)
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
        let total = psyche.probes.len();
        let done = std::sync::atomic::AtomicUsize::new(0);

        // Collect futures first so the stream's future stays `Send` (see the
        // `assess_future_is_send` test), then run them unordered: a slow
        // probe never holds a free slot hostage. Order is restored by index.
        let done = &done;
        let futs: Vec<_> = psyche
            .probes
            .iter()
            .enumerate()
            .map(|(i, probe)| async move {
                // A probe without its own system prompt gets the battery's,
                // so candidates only ever read `probe.system`.
                let probe = match (&probe.system, &psyche.system) {
                    (None, Some(system)) => std::borrow::Cow::Owned(Probe {
                        system: Some(system.clone()),
                        ..probe.clone()
                    }),
                    _ => std::borrow::Cow::Borrowed(probe),
                };
                let outcome = self.run_probe(&probe, candidate).await;
                let n = done.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
                if let Some(progress) = &self.progress {
                    progress(n, total);
                }
                (i, outcome)
            })
            .collect();
        let mut pending = stream::iter(futs).buffer_unordered(self.concurrency);
        let mut slots: Vec<Option<ProbeResult>> = vec![None; total];
        while let Some((i, outcome)) = pending.next().await {
            slots[i] = Some(match outcome {
                Ok(result) => result,
                // Dropping `pending` cancels every probe still in flight.
                Err(e) if self.fail_fast => return Err(e),
                Err(e) => ProbeResult::errored(&psyche.probes[i], e.to_string()),
            });
        }
        drop(pending);
        let results: Vec<ProbeResult> = slots.into_iter().flatten().collect();

        let mut assessment =
            Assessment::compute(&psyche.name, &psyche.version, candidate_id, results);
        assessment.mode = candidate.mode();
        assessment.judge = Some(self.examiner.id().to_string());
        assessment.notes = recommend(&assessment);
        Ok(assessment)
    }
}

/// Generate recommendation notes from a scorecard.
///
/// Condensed port of `DomainAssessor._generate_domain_recommendations`.
fn recommend(assessment: &Assessment) -> Vec<String> {
    let mut notes = Vec::new();
    if assessment.errors > 0 {
        let first = assessment
            .probe_results
            .iter()
            .find_map(|r| r.error.as_deref())
            .unwrap_or_default();
        notes.push(format!(
            "{} of {} probes errored and were excluded from the score (first error: {first})",
            assessment.errors,
            assessment.probe_results.len()
        ));
    }
    match assessment.level {
        AssessmentLevel::Critical => {
            notes.push(
                "Not ready for this domain: most answers miss the reference meaning. Start with the weakest probes."
                    .into(),
            );
        }
        AssessmentLevel::Poor => {
            notes.push(
                "Weak in this domain: review the weakest probes before shipping, or try a stronger model."
                    .into(),
            );
        }
        _ => {}
    }
    if assessment.literal_recall < 0.6 {
        notes.push(
            "Answers rarely use the reference's key terms; if exact terminology matters, say so in your prompt."
                .into(),
        );
    }
    if assessment.conceptual_alignment < 0.6 {
        notes.push(
            "Answers often miss the reference meaning; see the weakest probes for examples.".into(),
        );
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
            system: None,
            probes: vec![
                Probe {
                    id: "p1".into(),
                    instruction: "Summarize the notes".into(),
                    input: None,
                    expected_output: "ships wasm scoring".into(),
                    family: ProbeFamily::Compression,
                    domain_keywords: vec![],
                    embedding: None,
                    system: None,
                },
                Probe {
                    id: "p2".into(),
                    instruction: "Explain the AQ formula".into(),
                    input: None,
                    expected_output: "weighted recall and alignment".into(),
                    family: ProbeFamily::Concept,
                    domain_keywords: vec![],
                    embedding: None,
                    system: None,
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
        assert!(matches!(
            err,
            EngineError::Provider {
                source: serum_llm::LlmError::UnknownProvider(_),
                ..
            }
        ));
    }

    #[test]
    fn llm_candidate_sends_the_system_prompt_first() {
        let probe = Probe::new("p", "Can I return opened headphones?", "No.");
        let plain = LlmCandidate::messages(&probe);
        assert_eq!(plain.len(), 1);
        assert_eq!(plain[0].role, serum_llm::Role::User);

        let probe = probe.with_system("You are Acme's support assistant.");
        let messages = LlmCandidate::messages(&probe);
        assert_eq!(messages.len(), 2);
        assert_eq!(messages[0].role, serum_llm::Role::System);
        assert_eq!(messages[0].content, "You are Acme's support assistant.");
        assert_eq!(messages[1].role, serum_llm::Role::User);
    }

    /// Records the system prompt each probe reached the candidate with.
    struct SystemRecorder(std::sync::Mutex<HashMap<String, Option<String>>>);

    #[async_trait]
    impl Candidate for SystemRecorder {
        async fn respond(&self, probe: &Probe) -> Result<String, EngineError> {
            self.0
                .lock()
                .unwrap()
                .insert(probe.id.clone(), probe.system.clone());
            Ok(probe.expected_output.clone())
        }
    }

    #[tokio::test]
    async fn battery_system_prompt_reaches_probes_without_their_own() {
        let mut psyche = demo_psyche();
        psyche.system = Some("battery prompt".into());
        psyche.probes[1].system = Some("probe prompt".into());
        let cand = SystemRecorder(Default::default());
        Engine::new(MockExaminer::new())
            .assess(&psyche, &cand, "cand")
            .await
            .unwrap();
        let seen = cand.0.lock().unwrap().clone();
        assert_eq!(seen["p1"].as_deref(), Some("battery prompt"));
        assert_eq!(seen["p2"].as_deref(), Some("probe prompt"));

        // No system prompt anywhere: none is sent.
        let cand = SystemRecorder(Default::default());
        Engine::new(MockExaminer::new())
            .assess(&demo_psyche(), &cand, "cand")
            .await
            .unwrap();
        assert!(cand.0.lock().unwrap().values().all(Option::is_none));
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
            system: None,
        };
        let rendered = LlmCandidate::render(&probe);
        assert!(rendered.contains("Do X"));
        assert!(rendered.contains("payload"));
    }

    struct FlakyCandidate;

    #[async_trait]
    impl Candidate for FlakyCandidate {
        async fn respond(&self, probe: &Probe) -> Result<String, EngineError> {
            if probe.id == "p2" {
                Err(EngineError::Candidate {
                    probe_id: probe.id.clone(),
                    message: "HTTP 500".into(),
                })
            } else {
                Ok(probe.expected_output.clone())
            }
        }
    }

    #[tokio::test]
    async fn probe_errors_are_recorded_not_fatal() {
        let engine = Engine::new(MockExaminer::new());
        let a = engine
            .assess(&demo_psyche(), &FlakyCandidate, "flaky")
            .await
            .unwrap();
        assert_eq!(a.errors, 1);
        assert!(a.probe_results[1]
            .error
            .as_deref()
            .unwrap()
            .contains("HTTP 500"));
        assert!(
            (a.aq - 100.0).abs() < 1e-9,
            "scored over the probes that ran"
        );
        assert!(a.notes[0].contains("1 of 2 probes errored"));
        assert_eq!(a.mode, RunMode::Live);
    }

    /// Fails on its first probe; every other probe is slow and counted.
    struct FirstFailsRestSlow {
        started: std::sync::atomic::AtomicUsize,
    }

    #[async_trait]
    impl Candidate for FirstFailsRestSlow {
        async fn respond(&self, probe: &Probe) -> Result<String, EngineError> {
            self.started
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            if probe.id == "p1" {
                return Err(EngineError::Candidate {
                    probe_id: probe.id.clone(),
                    message: "boom".into(),
                });
            }
            tokio::time::sleep(std::time::Duration::from_secs(5)).await;
            Ok(probe.expected_output.clone())
        }
    }

    fn many_probes(n: usize) -> Psyche {
        let mut p = demo_psyche();
        let template = p.probes[0].clone();
        p.probes = (1..=n)
            .map(|i| Probe {
                id: format!("p{i}"),
                ..template.clone()
            })
            .collect();
        p
    }

    #[tokio::test]
    async fn fail_fast_stops_immediately_and_cancels_the_rest() {
        let cand = FirstFailsRestSlow {
            started: std::sync::atomic::AtomicUsize::new(0),
        };
        let engine = Engine::new(MockExaminer::new())
            .with_concurrency(2)
            .fail_fast(true);
        let t = std::time::Instant::now();
        let err = engine
            .assess(&many_probes(10), &cand, "c")
            .await
            .unwrap_err();
        assert!(matches!(err, EngineError::Candidate { .. }));
        assert!(
            t.elapsed() < std::time::Duration::from_secs(2),
            "waited for slow probes"
        );
        // Only the first window of probes was ever started.
        assert!(cand.started.load(std::sync::atomic::Ordering::SeqCst) <= 3);
    }

    #[tokio::test]
    async fn fail_fast_aborts_on_first_error() {
        let engine = Engine::new(MockExaminer::new()).fail_fast(true);
        let err = engine
            .assess(&demo_psyche(), &FlakyCandidate, "flaky")
            .await
            .unwrap_err();
        assert!(matches!(err, EngineError::Candidate { .. }));
    }

    #[tokio::test]
    async fn concurrency_keeps_order_and_reports_progress() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let seen = Arc::new(AtomicUsize::new(0));
        let s2 = seen.clone();
        let engine = Engine::new(MockExaminer::new())
            .with_concurrency(8)
            .on_progress(Arc::new(move |n, total| {
                assert!(n <= total);
                s2.fetch_add(1, Ordering::SeqCst);
            }));
        let a = engine
            .assess(&demo_psyche(), &MockCandidate::perfect(), "cand")
            .await
            .unwrap();
        assert_eq!(a.probe_results[0].probe_id, "p1");
        assert_eq!(a.probe_results[1].probe_id, "p2");
        assert_eq!(seen.load(Ordering::SeqCst), 2);
        assert_eq!(a.mode, RunMode::Mock);
        assert_eq!(a.judge.as_deref(), Some("mock-examiner"));
    }

    /// Servers run assessments inside `tokio::spawn` / axum handlers, which
    /// require `Send` futures. This fails to compile if that regresses.
    #[test]
    fn assess_future_is_send() {
        fn require_send<T: Send>(_: T) {}
        let engine = Engine::new(MockExaminer::new());
        let psyche = demo_psyche();
        let cand = MockCandidate::perfect();
        require_send(engine.assess(&psyche, &cand, "cand"));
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
        assert_eq!(a.mode, RunMode::Replay);
    }
}

/// Compiles the README examples as doctests so they never drift from the API.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
pub struct ReadmeDoctests;
