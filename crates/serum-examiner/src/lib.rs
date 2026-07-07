//! # serum-examiner
//!
//! The **Examiner** abstraction — Serum's LLM-as-judge used for conceptual-alignment
//! scoring. An examiner takes a candidate's response to a probe (alongside the
//! anchor's expected output and an optional domain rubric) and returns a numeric
//! [`Judgment`] on a 0–10 scale plus reasoning.
//!
//! The OSS core ships one concrete implementation, [`MockExaminer`], which is
//! fully **deterministic** (lexical overlap → score) so batteries can be run and
//! tested offline with no API keys and no network. Real provider-backed
//! examiners live behind the same [`Examiner`] trait; see [`stub`] for the wiring
//! contract they must satisfy. They are intentionally *not* built here to keep
//! the OSS engine dependency-light (no HTTP client, no provider SDKs).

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
}
