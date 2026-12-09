//! # serum-agents
//!
//! Agent-harness adapters for **vocational** assessment — running a candidate
//! model *inside* an agent runtime (Claude Code, opencode, Aider, Cline, Cursor,
//! …) rather than against the raw API.
//!
//! This crate defines the [`AgentHarness`] trait every adapter implements. The
//! OSS core ships a deterministic [`MockHarness`] for tests plus a
//! [`StubHarness`] that stands in for each real adapter and returns
//! [`HarnessError::Unavailable`] — the actual process-driving adapters (which
//! spawn external CLIs and capture OTel traces) are future work and live outside
//! this dependency-light crate.

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serum_core::Skill;
use thiserror::Error;

/// A task handed to a harness: a prompt, optional attached skills, and an
/// optional working directory the agent may read/write.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct HarnessTask {
    /// The instruction / prompt for the agent.
    pub prompt: String,
    /// Skills materialized into the agent's context (for augmented assessment).
    #[serde(default)]
    pub skills: Vec<Skill>,
    /// Optional working directory.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workdir: Option<String>,
}

impl HarnessTask {
    /// A bare task with just a prompt.
    pub fn new(prompt: impl Into<String>) -> Self {
        HarnessTask {
            prompt: prompt.into(),
            ..Default::default()
        }
    }
}

/// The result of running a task through a harness.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HarnessOutput {
    /// The agent's final textual output.
    pub output: String,
    /// Whether the run completed successfully.
    pub success: bool,
    /// A coarse event trace (skill-load events, tool calls, …). In the OSS mock
    /// this is a placeholder; real adapters populate it from an OTel trace.
    #[serde(default)]
    pub events: Vec<String>,
}

/// Errors raised by a harness adapter.
#[derive(Debug, Error)]
pub enum HarnessError {
    /// The adapter is not built in the OSS core.
    #[error("harness adapter `{0}` is not built in the OSS core (vocational assessment runs in the cloud serum-worker)")]
    Unavailable(String),

    /// The named harness kind is not recognized.
    #[error("unknown harness `{0}`")]
    Unknown(String),

    /// The adapter failed while driving the underlying agent.
    #[error("harness `{kind}` failed: {message}")]
    Run {
        /// The harness kind.
        kind: String,
        /// The failure detail.
        message: String,
    },
}

/// The set of agent runtimes Serum knows how to drive.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum HarnessKind {
    /// Anthropic's Claude Code CLI.
    ClaudeCode,
    /// The opencode multi-model runtime.
    Opencode,
    /// Aider, the git-focused coding agent.
    Aider,
    /// Cline.
    Cline,
    /// Cursor.
    Cursor,
    /// A deterministic replay harness (recorded transcripts).
    Replay,
}

impl std::fmt::Display for HarnessKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let s = match self {
            HarnessKind::ClaudeCode => "claude-code",
            HarnessKind::Opencode => "opencode",
            HarnessKind::Aider => "aider",
            HarnessKind::Cline => "cline",
            HarnessKind::Cursor => "cursor",
            HarnessKind::Replay => "replay",
        };
        f.write_str(s)
    }
}

impl std::str::FromStr for HarnessKind {
    type Err = HarnessError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.to_lowercase().as_str() {
            "claude" | "claude-code" | "claudecode" => Ok(HarnessKind::ClaudeCode),
            "opencode" => Ok(HarnessKind::Opencode),
            "aider" => Ok(HarnessKind::Aider),
            "cline" => Ok(HarnessKind::Cline),
            "cursor" => Ok(HarnessKind::Cursor),
            "replay" => Ok(HarnessKind::Replay),
            other => Err(HarnessError::Unknown(other.to_string())),
        }
    }
}

/// The harness abstraction: drive an agent runtime to complete a task.
#[async_trait]
pub trait AgentHarness: Send + Sync {
    /// Run the task and return the agent's output.
    async fn run(&self, task: &HarnessTask) -> Result<HarnessOutput, HarnessError>;

    /// The harness kind this adapter drives.
    fn kind(&self) -> HarnessKind;
}

/// A stand-in adapter for a real harness. Every method returns
/// [`HarnessError::Unavailable`]; used so the CLI can enumerate supported
/// harnesses before their adapters are built.
#[derive(Debug, Clone)]
pub struct StubHarness {
    kind: HarnessKind,
}

impl StubHarness {
    /// Build a stub for the given harness kind.
    pub fn new(kind: HarnessKind) -> Self {
        StubHarness { kind }
    }
}

#[async_trait]
impl AgentHarness for StubHarness {
    async fn run(&self, _task: &HarnessTask) -> Result<HarnessOutput, HarnessError> {
        Err(HarnessError::Unavailable(self.kind.to_string()))
    }

    fn kind(&self) -> HarnessKind {
        self.kind
    }
}

/// A deterministic harness for tests: echoes the prompt (prefixed with any
/// attached skill names) and emits a skill-load event per attached skill.
#[derive(Debug, Clone, Default)]
pub struct MockHarness;

#[async_trait]
impl AgentHarness for MockHarness {
    async fn run(&self, task: &HarnessTask) -> Result<HarnessOutput, HarnessError> {
        let events = task
            .skills
            .iter()
            .map(|s| format!("skill_load: {}", s.name))
            .collect();
        Ok(HarnessOutput {
            output: task.prompt.clone(),
            success: true,
            events,
        })
    }

    fn kind(&self) -> HarnessKind {
        HarnessKind::Replay
    }
}

/// Construct the adapter for a harness kind. Real kinds return a [`StubHarness`]
/// in the OSS build; [`HarnessKind::Replay`] returns the deterministic
/// [`MockHarness`].
pub fn create_harness(kind: HarnessKind) -> Box<dyn AgentHarness> {
    match kind {
        HarnessKind::Replay => Box::new(MockHarness),
        other => Box::new(StubHarness::new(other)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kind_roundtrips() {
        assert_eq!(
            "claude".parse::<HarnessKind>().unwrap(),
            HarnessKind::ClaudeCode
        );
        assert_eq!(HarnessKind::Opencode.to_string(), "opencode");
        assert!("nope".parse::<HarnessKind>().is_err());
    }

    #[tokio::test]
    async fn mock_echoes_and_traces_skills() {
        let h = MockHarness;
        let mut task = HarnessTask::new("do the thing");
        task.skills.push(Skill {
            name: "review".into(),
            description: "d".into(),
            body: String::new(),
            path: None,
        });
        let out = h.run(&task).await.unwrap();
        assert_eq!(out.output, "do the thing");
        assert!(out.success);
        assert_eq!(out.events, vec!["skill_load: review".to_string()]);
    }

    #[tokio::test]
    async fn stub_is_unavailable() {
        let h = create_harness(HarnessKind::ClaudeCode);
        let err = h.run(&HarnessTask::new("x")).await.unwrap_err();
        assert!(matches!(err, HarnessError::Unavailable(_)));
    }
}
