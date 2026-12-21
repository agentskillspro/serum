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
/// exported as `SERUM_PROBE_ID` / `SERUM_PROBE_FAMILY`, and its system prompt
/// (empty when it has none) as `SERUM_PROBE_SYSTEM`. A non-zero exit or a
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

/// Most of a command's stdout serum keeps as the answer; the rest is drained
/// and discarded so a chatty program can neither block nor exhaust memory.
const MAX_ANSWER_BYTES: usize = 1 << 20;
/// How much stderr is kept for error messages.
const MAX_STDERR_BYTES: usize = 64 << 10;

/// Read a pipe to EOF, keeping at most `limit` bytes.
async fn read_bounded<R: tokio::io::AsyncRead + Unpin>(pipe: Option<R>, limit: usize) -> Vec<u8> {
    use tokio::io::AsyncReadExt;
    let Some(mut pipe) = pipe else {
        return Vec::new();
    };
    let mut kept = Vec::new();
    let mut chunk = [0u8; 8192];
    loop {
        match pipe.read(&mut chunk).await {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                let room = limit.saturating_sub(kept.len());
                kept.extend_from_slice(&chunk[..n.min(room)]);
            }
        }
    }
    kept
}

/// Kill the command and everything it started.
fn kill_tree(pid: Option<u32>) {
    let Some(pid) = pid else {
        return;
    };
    #[cfg(unix)]
    {
        // The child leads its own process group (see `process_group(0)`).
        if let Ok(pgid) = i32::try_from(pid) {
            // SAFETY: plain syscall on a pid we spawned; no memory involved.
            unsafe {
                libc::kill(-pgid, libc::SIGKILL);
            }
        }
    }
    #[cfg(windows)]
    {
        let _ = std::process::Command::new("taskkill")
            .args(["/T", "/F", "/PID", &pid.to_string()])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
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

        let mut command = self.shell();
        command
            .env("SERUM_PROBE_ID", &probe.id)
            .env("SERUM_PROBE_FAMILY", family)
            .env("SERUM_PROBE_SYSTEM", probe.system.as_deref().unwrap_or(""))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        #[cfg(unix)]
        command.process_group(0);
        let mut child = command
            .spawn()
            .map_err(|e| fail(format!("could not start `{}`: {e}", self.command)))?;
        let pid = child.id();
        let stdin = child.stdin.take();
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();
        let prompt = Self::render(probe);

        // One deadline for everything: feeding stdin, draining both outputs
        // (concurrently, so a program that writes before it reads can't
        // deadlock) and waiting for exit.
        let run = async {
            let feed = async move {
                if let Some(mut stdin) = stdin {
                    // A command that ignores stdin may close it early; fine.
                    let _ = stdin.write_all(prompt.as_bytes()).await;
                    let _ = stdin.shutdown().await;
                }
            };
            let (_, out, err) = tokio::join!(
                feed,
                read_bounded(stdout, MAX_ANSWER_BYTES),
                read_bounded(stderr, MAX_STDERR_BYTES)
            );
            let status = child.wait().await;
            (status, out, err)
        };
        let (status, out, err) = match tokio::time::timeout(self.timeout, run).await {
            Ok(done) => done,
            Err(_) => {
                // The leader is not reaped yet, so its pid (= the group id)
                // cannot have been reused: signalling the group is safe.
                kill_tree(pid);
                let _ = child.kill().await;
                return Err(fail(format!("timed out after {}s", self.timeout.as_secs())));
            }
        };
        let status = status.map_err(|e| fail(format!("command failed: {e}")))?;

        if !status.success() {
            let stderr = String::from_utf8_lossy(&err);
            let tail: String = stderr
                .trim()
                .chars()
                .rev()
                .take(300)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect();
            return Err(fail(format!("command exited with {status}: {tail}")));
        }
        Ok(String::from_utf8_lossy(&out).trim().to_string())
    }

    fn id(&self) -> &str {
        &self.command
    }
}
