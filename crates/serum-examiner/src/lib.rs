//! # serum-examiner
//!
//! The **Examiner** abstraction — Serum's LLM-as-judge used for conceptual-alignment
//! scoring. An examiner takes a candidate's response to a probe (alongside the
//! anchor's expected output and an optional domain rubric) and returns a numeric
//! [`Judgment`] on a 0–10 scale plus reasoning.
//!
//! The OSS core ships two implementations behind the same [`Examiner`] trait:
//! [`MockExaminer`], which is fully **deterministic** (lexical overlap → score)
//! so batteries can be run and tested offline with no API keys and no network;
//! and [`LlmExaminer`], a real provider-backed LLM-as-judge built on
//! [`serum_llm::LlmClient`] that calls the judge model (default
//! `anthropic/claude-opus-4-8`) and recovers a 0–10 score with
//! [`serum_core::extract_numeric_score`]. [`stub`] documents the older wiring
//! contract and remains as a descriptor.

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// A request for the examiner to grade one candidate response.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JudgeRequest {
    /// The instruction the candidate was asked to follow.
    pub instruction: String,
    /// The anchor / reference expected output.
    pub expected: String,
    /// The candidate's actual response.
    pub actual: String,
    /// Optional domain-aware rubric to steer the grading.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rubric: Option<String>,
}

impl JudgeRequest {
    /// Build a request with no rubric.
    pub fn new(
        instruction: impl Into<String>,
        expected: impl Into<String>,
        actual: impl Into<String>,
    ) -> Self {
        JudgeRequest {
            instruction: instruction.into(),
            expected: expected.into(),
            actual: actual.into(),
            rubric: None,
        }
    }
}

/// The examiner's grade for one response.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Judgment {
    /// Score in `[0, 10]`.
    pub score: f64,
    /// Short natural-language justification.
    pub reasoning: String,
}

/// Errors an examiner may raise.
#[derive(Debug, Error)]
pub enum ExaminerError {
    /// The backing provider is not available in this build / configuration.
    #[error("examiner provider unavailable: {0}")]
    Unavailable(String),

    /// The provider returned a response the examiner could not parse.
    #[error("could not parse examiner response: {0}")]
    Parse(String),

    /// Transport / provider error (used by real, network-backed examiners).
    #[error("examiner transport error: {0}")]
    Transport(String),
}

/// The LLM-as-judge abstraction. Implementations grade a candidate response and
/// return a 0–10 [`Judgment`].
#[async_trait]
pub trait Examiner: Send + Sync {
    /// Grade one candidate response.
    async fn judge(&self, request: &JudgeRequest) -> Result<Judgment, ExaminerError>;

    /// A short identifier for the examiner (for attestation / provenance).
    fn id(&self) -> &str {
        "examiner"
    }
}

/// A deterministic examiner that scores by lexical (Jaccard word) overlap
/// between the expected and actual text, mapped onto `[0, 10]`.
///
/// It performs no I/O, so it is ideal for unit tests, CI, and the offline
/// default path of the CLI. Identical text scores `10.0`; disjoint text scores
/// `0.0`. A `floor` can be supplied to model a lenient grader.
#[derive(Debug, Clone)]
pub struct MockExaminer {
    floor: f64,
}

impl Default for MockExaminer {
    fn default() -> Self {
        MockExaminer { floor: 0.0 }
    }
}

impl MockExaminer {
    /// A strict deterministic examiner (floor `0.0`).
    pub fn new() -> Self {
        Self::default()
    }

    /// A deterministic examiner that never scores below `floor` (clamped to `[0, 10]`).
    pub fn with_floor(floor: f64) -> Self {
        MockExaminer {
            floor: floor.clamp(0.0, 10.0),
        }
    }

    fn overlap(expected: &str, actual: &str) -> f64 {
        let tokenize = |s: &str| -> std::collections::BTreeSet<String> {
            s.to_lowercase()
                .split(|c: char| !c.is_alphanumeric())
                .filter(|w| !w.is_empty())
                .map(|w| w.to_string())
                .collect()
        };
        let e = tokenize(expected);
        let a = tokenize(actual);
        if e.is_empty() && a.is_empty() {
            return 1.0;
        }
        let inter = e.intersection(&a).count();
        let union = e.union(&a).count();
        if union == 0 {
            0.0
        } else {
            inter as f64 / union as f64
        }
    }
}

#[async_trait]
impl Examiner for MockExaminer {
    async fn judge(&self, request: &JudgeRequest) -> Result<Judgment, ExaminerError> {
        let sim = Self::overlap(&request.expected, &request.actual);
        let score = (sim * 10.0).max(self.floor).clamp(0.0, 10.0);
        Ok(Judgment {
            score,
            reasoning: format!(
                "deterministic lexical overlap {:.2} → {:.1}/10",
                sim, score
            ),
        })
    }

    fn id(&self) -> &str {
        "mock-examiner"
    }
}

/// Map an [`serum_llm::LlmError`] onto an [`ExaminerError`].
fn map_llm_error(e: serum_llm::LlmError) -> ExaminerError {
    use serum_llm::LlmError as L;
    match e {
        L::UnknownProvider(_)
        | L::InvalidModel(_)
        | L::MissingApiKey(_)
        | L::MissingBaseUrl(_)
        | L::Unsupported(_, _) => ExaminerError::Unavailable(e.to_string()),
        L::Parse { .. } | L::Refused { .. } => ExaminerError::Parse(e.to_string()),
        L::Transport { .. } | L::Api { .. } => ExaminerError::Transport(e.to_string()),
    }
}

/// A real, provider-backed examiner (LLM-as-judge) built on [`serum_llm::LlmClient`].
///
/// It renders the [`JudgeRequest`] into a scoring prompt, asks the judge model
/// for a 0–10 rating, and recovers the numeric score with
/// [`serum_core::extract_numeric_score`]. The default judge model is
/// [`serum_llm::DEFAULT_ANTHROPIC_MODEL`] (`anthropic/claude-opus-4-8`).
///
/// This is the online counterpart to [`MockExaminer`]; the CLI selects it only
/// when the relevant provider API key is present in the environment.
#[derive(Debug, Clone)]
pub struct LlmExaminer {
    client: serum_llm::LlmClient,
    model: String,
}

impl LlmExaminer {
    /// The default judge model (`anthropic/claude-opus-4-8`).
    pub const DEFAULT_MODEL: &'static str = "anthropic/claude-opus-4-8";

    /// Build an examiner over an explicit client and litellm `provider/model`.
    pub fn new(client: serum_llm::LlmClient, model: impl Into<String>) -> Self {
        LlmExaminer { client, model: model.into() }
    }

    /// Build an examiner from the environment using the default judge model.
    pub fn from_env() -> Self {
        LlmExaminer::new(serum_llm::LlmClient::from_env(), Self::DEFAULT_MODEL)
    }

    /// The system prompt steering the judge toward a numeric verdict.
    fn system_prompt() -> &'static str {
        "You are a strict grading judge for behavioral LLM testing. Compare a \
         candidate response against a reference answer for the same instruction \
         and rate how well the candidate matches the reference's meaning and \
         intent on a 0 to 10 scale (10 = fully equivalent, 0 = unrelated or \
         wrong). Reply with a single line `Score: N/10` followed by one short \
         sentence of justification."
    }

    fn render(request: &JudgeRequest) -> String {
        let mut prompt = format!(
            "Instruction:\n{}\n\nReference answer:\n{}\n\nCandidate response:\n{}\n",
            request.instruction, request.expected, request.actual
        );
        if let Some(rubric) = &request.rubric {
            prompt.push_str(&format!("\nAdditional rubric / context:\n{rubric}\n"));
        }
        prompt.push_str("\nGrade the candidate now.");
        prompt
    }
}

#[async_trait]
impl Examiner for LlmExaminer {
    async fn judge(&self, request: &JudgeRequest) -> Result<Judgment, ExaminerError> {
        let messages = [
            serum_llm::ChatMessage::system(Self::system_prompt()),
            serum_llm::ChatMessage::user(Self::render(request)),
        ];
        let completion = self
            .client
            .complete(&self.model, &messages)
            .await
            .map_err(map_llm_error)?;

        let score = serum_core::extract_numeric_score(&completion.text).ok_or_else(|| {
            ExaminerError::Parse(format!(
                "judge did not return a numeric score; got: {}",
                completion.text
            ))
        })?;

        Ok(Judgment { score, reasoning: completion.text })
    }

    fn id(&self) -> &str {
        "llm-examiner"
    }
}

/// Wiring contract for real, provider-backed examiners (future work).
///
/// A production examiner (OpenAI, Anthropic, a local Ollama endpoint, …) is a
/// struct that:
///
/// 1. holds provider config (base URL, model id, API key sourced from the
///    environment) and a versioned judge prompt template,
/// 2. renders the [`JudgeRequest`] into that template,
/// 3. calls the provider's chat/completions endpoint (behind an HTTP client that
///    is *not* a dependency of this OSS crate — it lives in the cloud
///    `serum-worker`), and
/// 4. parses the returned text with [`serum_core::extract_numeric_score`] to
///    recover a 0–10 score, wrapping failures in [`ExaminerError::Parse`].
///
/// The type below documents that shape and deliberately returns
/// [`ExaminerError::Unavailable`] — the OSS build carries no HTTP stack.
pub mod stub {
    use super::*;

    /// Placeholder for a network-backed examiner. Always returns
    /// [`ExaminerError::Unavailable`] in the OSS build.
    #[derive(Debug, Clone)]
    pub struct HttpExaminer {
        /// Provider identifier, e.g. `"anthropic"` or `"openai"`.
        pub provider: String,
        /// Judge model id.
        pub model: String,
    }

    impl HttpExaminer {
        /// Construct a stub examiner descriptor.
        pub fn new(provider: impl Into<String>, model: impl Into<String>) -> Self {
            HttpExaminer {
                provider: provider.into(),
                model: model.into(),
            }
        }
    }

    #[async_trait]
    impl Examiner for HttpExaminer {
        async fn judge(&self, _request: &JudgeRequest) -> Result<Judgment, ExaminerError> {
            Err(ExaminerError::Unavailable(format!(
                "provider-backed examiner ({}/{}) is not built in the OSS core; \
                 use MockExaminer offline or the cloud serum-worker",
                self.provider, self.model
            )))
        }

        fn id(&self) -> &str {
            "http-examiner-stub"
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn mock_identical_is_ten() {
        let ex = MockExaminer::new();
        let j = ex
            .judge(&JudgeRequest::new("i", "the quick brown fox", "the quick brown fox"))
            .await
            .unwrap();
        assert!((j.score - 10.0).abs() < 1e-9);
    }

    #[tokio::test]
    async fn mock_disjoint_is_zero() {
        let ex = MockExaminer::new();
        let j = ex
            .judge(&JudgeRequest::new("i", "alpha beta", "gamma delta"))
            .await
            .unwrap();
        assert_eq!(j.score, 0.0);
    }

    #[tokio::test]
    async fn mock_is_deterministic() {
        let ex = MockExaminer::new();
        let req = JudgeRequest::new("i", "one two three four", "one two three five");
        let a = ex.judge(&req).await.unwrap().score;
        let b = ex.judge(&req).await.unwrap().score;
        assert_eq!(a, b);
        // 3 shared of 5 union = 0.6 → 6.0.
        assert!((a - 6.0).abs() < 1e-9);
    }

    #[tokio::test]
    async fn floor_is_respected() {
        let ex = MockExaminer::with_floor(4.0);
        let j = ex
            .judge(&JudgeRequest::new("i", "alpha", "zzz"))
            .await
            .unwrap();
        assert_eq!(j.score, 4.0);
    }

    #[tokio::test]
    async fn stub_is_unavailable() {
        let ex = stub::HttpExaminer::new("anthropic", "claude-x");
        let err = ex.judge(&JudgeRequest::new("i", "e", "a")).await.unwrap_err();
        assert!(matches!(err, ExaminerError::Unavailable(_)));
    }

    #[test]
    fn llm_examiner_default_model() {
        assert_eq!(LlmExaminer::DEFAULT_MODEL, "anthropic/claude-opus-4-8");
    }

    #[tokio::test]
    async fn llm_examiner_unknown_provider_is_unavailable() {
        // Offline: an unknown provider fails at the registry before any network.
        let client = serum_llm::LlmClient::from_env();
        let ex = LlmExaminer::new(client, "bogus/model");
        let err = ex.judge(&JudgeRequest::new("i", "e", "a")).await.unwrap_err();
        assert!(matches!(err, ExaminerError::Unavailable(_)));
    }

    #[test]
    fn llm_examiner_prompt_includes_all_fields() {
        let mut req = JudgeRequest::new("Summarize", "the reference", "the candidate");
        req.rubric = Some("input: notes".into());
        let rendered = LlmExaminer::render(&req);
        assert!(rendered.contains("Summarize"));
        assert!(rendered.contains("the reference"));
        assert!(rendered.contains("the candidate"));
        assert!(rendered.contains("input: notes"));
    }
}
