//! `--cmd` candidate: test any program — your app, an agent CLI, a script —
//! by piping each probe to it on stdin and reading its answer from stdout.

use std::process::Stdio;
use std::time::Duration;

use async_trait::async_trait;
use serum_core::Probe;
use serum_engine::{Candidate, EngineError};
use tokio::io::AsyncWriteExt;

/// A candidate that runs a shell command once per probe.
///
/// The prompt (instruction, plus `Input:` when the probe has one) is written
/// to stdin; trimmed stdout is the response. The probe id and family are also
/// exported as `SERUM_PROBE_ID` / `SERUM_PROBE_FAMILY`. A non-zero exit or a
/// timeout marks that probe as errored.
pub struct CmdCandidate {
    command: String,
    timeout: Duration,
}

impl CmdCandidate {
    pub fn new(command: impl Into<String>, timeout: Duration) -> Self {
        CmdCandidate {
            command: command.into(),
            timeout,
        }
    }

    pub fn render(probe: &Probe) -> String {
        match &probe.input {
            Some(input) if !input.is_empty() => {
                format!("{}\n\nInput:\n{}", probe.instruction, input)
            }
            _ => probe.instruction.clone(),
        }
    }

    fn shell(&self) -> tokio::process::Command {
        #[cfg(windows)]
        {
            let mut c = tokio::process::Command::new("cmd");
            c.arg("/C").arg(&self.command);
            c
        }
        #[cfg(not(windows))]
        {
            let mut c = tokio::process::Command::new("sh");
            c.arg("-c").arg(&self.command);
            c
        }
    }
}

#[async_trait]
impl Candidate for CmdCandidate {
    async fn respond(&self, probe: &Probe) -> Result<String, EngineError> {
        let fail = |message: String| EngineError::Candidate {
            probe_id: probe.id.clone(),
            message,
        };
        let family = serde_json::to_value(probe.family)
            .ok()
            .and_then(|v| v.as_str().map(str::to_string))
            .unwrap_or_default();

        let mut child = self
            .shell()
            .env("SERUM_PROBE_ID", &probe.id)
            .env("SERUM_PROBE_FAMILY", family)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| fail(format!("could not start `{}`: {e}", self.command)))?;

        if let Some(mut stdin) = child.stdin.take() {
            // A command that ignores stdin may close it early; that's fine.
            let _ = stdin.write_all(Self::render(probe).as_bytes()).await;
            drop(stdin);
        }

        let output = tokio::time::timeout(self.timeout, child.wait_with_output())
            .await
            .map_err(|_| fail(format!("timed out after {}s", self.timeout.as_secs())))?
            .map_err(|e| fail(format!("command failed: {e}")))?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            let tail: String = stderr
                .trim()
                .chars()
                .rev()
                .take(300)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect();
            return Err(fail(format!(
                "command exited with {}: {tail}",
                output.status
            )));
        }
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
    }

    fn id(&self) -> &str {
        &self.command
    }
}
