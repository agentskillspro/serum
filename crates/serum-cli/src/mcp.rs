//! `serum mcp`: serve serum's commands to agents over the Model Context
//! Protocol (JSON-RPC 2.0, one message per line on stdin/stdout).
//!
//! Each tool runs this same `serum` binary with `--json`, so a tool behaves
//! exactly like the command it wraps (same validation, gates, files and exit
//! codes) and nothing but protocol messages ever reaches stdout. Calls run
//! concurrently; `notifications/cancelled` kills the call's process.

use std::collections::HashMap;
use std::process::Stdio;
use std::sync::{Arc, Mutex};

use anyhow::Result;
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::mpsc;
use tokio::task::AbortHandle;

const PROTOCOL_VERSION: &str = "2025-06-18";

const INSTRUCTIONS: &str =
    "serum tests how an LLM, or an agent/app run as a shell command, behaves \
in a domain: it runs a battery of probes, an LLM judge grades each answer, and it reports an \
Alignment Quotient (AQ, 0-100; EXCELLENT >85, GOOD >75, MODERATE >60, POOR >40, else CRITICAL). \
Workflow: call `doctor` to see which providers are ready, `list_batteries` for built-in domains \
(legal, finance, medical, code-review, customer-support, data-extraction, demo), `plan` to \
validate a run and see where data goes (calls nothing), then `assess` (one candidate) or \
`compare` (ranking). Models are `provider/model` strings such as `openai/gpt-4o-mini`, \
`anthropic/claude-sonnet-5-5` or `ollama/llama3.2`. Live runs call real providers with the \
user's keys and can take minutes; tools return their results (write files yourself if you need them). Results include `mode`: only `live` and `replay` are \
measurements; `mock` is a pipeline demo.";

/// The tool catalogue: name, description, input schema, read-only hint.
fn tools() -> Vec<Value> {
    let battery = json!({"type": "string", "description": "Built-in battery name (legal, finance, medical, code-review, customer-support, data-extraction, demo) or a path to a battery JSON file."});
    let model = json!({"type": "string", "description": "provider/model, e.g. openai/gpt-4o-mini, anthropic/claude-sonnet-5-5, ollama/llama3.2"});
    let judge = json!({"type": "string", "description": "Judge provider/model. Default: SERUM_JUDGE, else the first ready provider (a local Ollama judge when every candidate is local)."});
    let run_opts = json!({
        "judge": judge,
        "offline": {"type": "boolean", "description": "Never call a model provider: deterministic mock judge; mock candidate unless cmd/responses is given."},
        "min_aq": {"type": "number", "minimum": 0, "maximum": 100, "description": "CI gate: the result reports gate.passed=false when AQ is below this or probes errored."},
        "allow_partial": {"type": "boolean", "description": "With min_aq, accept runs where some probes errored."},
        "concurrency": {"type": "integer", "minimum": 1, "description": "Probes run at once (default 4)."},
        "cmd_timeout": {"type": "integer", "minimum": 1, "description": "Per-probe timeout for command candidates, seconds (default 120)."},
    });
    let with = |base: Value, extra: &Value| {
        let mut b = base;
        for (k, v) in extra.as_object().unwrap() {
            b[k] = v.clone();
        }
        b
    };
    vec![
        json!({
            "name": "doctor",
            "description": "Which model providers are ready (API key set, or a local Ollama with models pulled) and the default model for each. Call this first.",
            "inputSchema": {"type": "object", "properties": {}},
            "annotations": {"readOnlyHint": true, "openWorldHint": false}
        }),
        json!({
            "name": "list_batteries",
            "description": "List the built-in batteries (or, with remote=true, the public registry's).",
            "inputSchema": {"type": "object", "properties": {"remote": {"type": "boolean"}}},
            "annotations": {"readOnlyHint": true}
        }),
        json!({
            "name": "show_battery",
            "description": "The full battery JSON: every probe's id, family, instruction, input and expected (reference) output. Also validates a battery file you wrote.",
            "inputSchema": {"type": "object", "properties": {"battery": battery}, "required": ["battery"]},
            "annotations": {"readOnlyHint": true, "openWorldHint": false}
        }),
        json!({
            "name": "plan",
            "description": "Validate a run without calling anything: checks the battery and every model/judge string, reports readiness warnings and where each part of the data would be sent. Use before assess/compare.",
            "inputSchema": {"type": "object", "properties": with(json!({
                "battery": battery,
                "models": {"type": "array", "items": model, "description": "Model candidates."},
                "cmds": {"type": "array", "items": {"type": "string"}, "description": "Shell commands as candidates (probe on stdin, answer on stdout)."},
                "responses": {"type": "array", "items": {"type": "string"}, "description": "Replayed answers as LABEL=FILE (file maps probe id to answer)."}
            }), &run_opts), "required": ["battery"]},
            "annotations": {"readOnlyHint": true, "openWorldHint": false}
        }),
        json!({
            "name": "assess",
            "description": "Score ONE candidate (a model, a shell command, or replayed answers) on a battery. Returns the scorecard (AQ, verdict, per-probe scores, judge reasoning, errors) and, with min_aq, a gate result. Calls the candidate and judge providers.",
            "inputSchema": {"type": "object", "properties": with(json!({
                "battery": battery,
                "model": model,
                "cmd": {"type": "string", "description": "Shell command to test: each probe is written to its stdin; its stdout is the answer. SERUM_PROBE_ID, SERUM_PROBE_FAMILY and SERUM_PROBE_SYSTEM are set."},
                "responses": {"type": "string", "description": "JSON file mapping probe id to a captured answer (replay)."},
                "sign": {"type": "boolean", "description": "Sign the scorecard with the local key (requires `serum keygen` once); returns the signed envelope."}
            }), &run_opts), "required": ["battery"]},
            // Returns its result instead of writing files (save it yourself if
            // needed). It calls the candidate and judge providers: open world.
            "annotations": {"readOnlyHint": true, "openWorldHint": true}
        }),
        json!({
            "name": "compare",
            "description": "Rank TWO OR MORE candidates on the same battery with the same judge. Returns the ranking (best first) with each scorecard.",
            "inputSchema": {"type": "object", "properties": with(json!({
                "battery": battery,
                "models": {"type": "array", "items": model},
                "cmds": {"type": "array", "items": {"type": "string"}},
                "responses": {"type": "array", "items": {"type": "string"}, "description": "LABEL=FILE entries."}
            }), &run_opts), "required": ["battery"]},
            "annotations": {"readOnlyHint": true, "openWorldHint": true}
        }),
        json!({
            "name": "verify",
            "description": "Check a signed scorecard offline: is the signature intact, who signed it (pubkey = full public key or key id), and optionally that it was produced with a given battery.",
            "inputSchema": {"type": "object", "properties": {
                "file": {"type": "string"},
                "pubkey": {"type": "string", "description": "Expected signer: 64-hex public key or 16-hex key id."},
                "battery": battery
            }, "required": ["file"]},
            "annotations": {"readOnlyHint": true, "openWorldHint": false}
        }),
        json!({
            "name": "init_battery",
            "description": "Write a starter battery JSON (4 example probes) to path, to be edited into real probes for the user's product. Validate it afterwards with show_battery or plan.",
            "inputSchema": {"type": "object", "properties": {
                "path": {"type": "string"},
                "vertical": {"type": "string", "description": "Short slug used for probe ids, e.g. support."},
                "force": {"type": "boolean"}
            }, "required": ["path"]},
            "annotations": {"readOnlyHint": false, "destructiveHint": false, "openWorldHint": false}
        }),
        json!({
            "name": "report",
            "description": "Re-read saved scorecard JSON files (assess/compare output or signed envelopes), validate them and rank them; with min_aq, report whether they pass the gate.",
            "inputSchema": {"type": "object", "properties": {
                "files": {"type": "array", "items": {"type": "string"}, "minItems": 1},
                "min_aq": {"type": "number", "minimum": 0, "maximum": 100},
                "allow_partial": {"type": "boolean"}
            }, "required": ["files"]},
            "annotations": {"readOnlyHint": true, "openWorldHint": false}
        }),
    ]
}

fn s(args: &Value, k: &str) -> Option<String> {
    args.get(k).and_then(Value::as_str).map(str::to_string)
}
fn b(args: &Value, k: &str) -> bool {
    args.get(k).and_then(Value::as_bool).unwrap_or(false)
}
fn list(args: &Value, k: &str) -> Vec<String> {
    args.get(k)
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

fn run_flags(args: &Value, argv: &mut Vec<String>) {
    if let Some(j) = s(args, "judge") {
        argv.extend(["--judge".into(), j]);
    }
    if b(args, "offline") {
        argv.push("--offline".into());
    }
    if let Some(m) = args.get("min_aq").and_then(Value::as_f64) {
        argv.push(format!("--min-aq={m}"));
    }
    if b(args, "allow_partial") {
        argv.push("--allow-partial".into());
    }
    if let Some(n) = args.get("concurrency").and_then(Value::as_u64) {
        argv.extend(["-j".into(), n.to_string()]);
    }
    if let Some(n) = args.get("cmd_timeout").and_then(Value::as_u64) {
        argv.extend(["--cmd-timeout".into(), n.to_string()]);
    }
}

/// Translate a tool call into serum arguments.
fn argv_for(tool: &str, args: &Value) -> std::result::Result<Vec<String>, String> {
    let need = |k: &str| s(args, k).ok_or_else(|| format!("`{k}` is required"));
    let mut a: Vec<String> = Vec::new();
    match tool {
        "doctor" => a.extend(["doctor".into(), "--json".into()]),
        "list_batteries" => {
            a.extend(["batteries".into(), "list".into(), "--json".into()]);
            if b(args, "remote") {
                a.push("--remote".into());
            }
        }
        "show_battery" => a.extend([
            "batteries".into(),
            "show".into(),
            need("battery")?,
            "--json".into(),
        ]),
        "plan" | "compare" => {
            let models = list(args, "models");
            let cmds = list(args, "cmds");
            let responses = list(args, "responses");
            let n = models.len() + cmds.len() + responses.len();
            let sub = if n >= 2 { "compare" } else { "assess" };
            if tool == "compare" && n < 2 {
                return Err(
                    "compare needs at least two candidates (models, cmds and/or responses)".into(),
                );
            }
            a.extend([sub.into(), need("battery")?]);
            if sub == "compare" {
                for m in models {
                    a.extend(["--model".into(), m]);
                }
                for c in cmds {
                    a.extend(["--cmd".into(), c]);
                }
                for r in responses {
                    a.extend(["--responses".into(), r]);
                }
            } else if let Some(m) = models.into_iter().next() {
                a.extend(["--model".into(), m]);
            } else if let Some(c) = cmds.into_iter().next() {
                a.extend(["--cmd".into(), c]);
            } else if let Some(r) = responses.into_iter().next() {
                let path = r.split_once('=').map(|(_, p)| p.to_string()).unwrap_or(r);
                a.extend(["--responses".into(), path]);
            }
            run_flags(args, &mut a);
            if tool == "plan" {
                a.push("--dry-run".into());
            }
            a.push("--json".into());
        }
        "assess" => {
            a.extend(["assess".into(), need("battery")?]);
            let picked = ["model", "cmd", "responses"]
                .iter()
                .filter(|k| s(args, k).is_some())
                .count();
            if picked > 1 {
                return Err("give at most one of model, cmd, responses".into());
            }
            if let Some(m) = s(args, "model") {
                a.extend(["--model".into(), m]);
            }
            if let Some(c) = s(args, "cmd") {
                a.extend(["--cmd".into(), c]);
            }
            if let Some(r) = s(args, "responses") {
                a.extend(["--responses".into(), r]);
            }
            run_flags(args, &mut a);
            if b(args, "sign") {
                a.push("--sign".into());
            }
            a.push("--json".into());
        }
        "verify" => {
            a.extend(["verify".into(), need("file")?, "--json".into()]);
            if let Some(k) = s(args, "pubkey") {
                a.extend(["--pubkey".into(), k]);
            }
            if let Some(bat) = s(args, "battery") {
                a.extend(["--battery".into(), bat]);
            }
        }
        "init_battery" => {
            a.extend(["init".into(), need("path")?]);
            if let Some(v) = s(args, "vertical") {
                a.extend(["--vertical".into(), v]);
            }
            if b(args, "force") {
                a.push("--force".into());
            }
        }
        "report" => {
            let files = list(args, "files");
            if files.is_empty() {
                return Err("`files` needs at least one path".into());
            }
            a.push("report".into());
            a.extend(files);
            a.extend(["--format".into(), "json".into()]);
            if let Some(m) = args.get("min_aq").and_then(Value::as_f64) {
                a.push(format!("--min-aq={m}"));
            }
            if b(args, "allow_partial") {
                a.push("--allow-partial".into());
            }
        }
        other => return Err(format!("unknown tool `{other}`")),
    }
    Ok(a)
}

/// Run one tool: spawn serum, collect its output, shape an MCP result.
async fn call_tool(tool: String, args: Value) -> Value {
    let argv = match argv_for(&tool, &args) {
        Ok(a) => a,
        Err(e) => return tool_result(json!({ "error": e }), true),
    };
    let exe = match std::env::current_exe() {
        Ok(p) => p,
        Err(e) => {
            return tool_result(
                json!({ "error": format!("can't find the serum binary: {e}") }),
                true,
            )
        }
    };
    let out = tokio::process::Command::new(exe)
        .args(&argv)
        .env("NO_COLOR", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .output()
        .await;
    let out = match out {
        Ok(o) => o,
        Err(e) => {
            return tool_result(
                json!({ "error": format!("could not run serum: {e}") }),
                true,
            )
        }
    };
    let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
    let code = out.status.code().unwrap_or(1);
    let notes: Vec<&str> = stderr.lines().filter(|l| !l.trim().is_empty()).collect();
    let parsed: Option<Value> = serde_json::from_str(&stdout).ok();
    let mut body = json!({ "exit_code": code, "command": format!("serum {}", argv.join(" ")) });
    match parsed {
        Some(v) => body["result"] = v,
        None if !stdout.is_empty() => body["output"] = json!(stdout),
        None => {}
    }
    if !notes.is_empty() {
        body["notes"] = json!(notes);
    }
    // Exit 2 is a completed run that failed the --min-aq gate: a result, not
    // a tool error. Exit 1 is an error (bad input, provider failure, ...) —
    // except a verification that ran and said "no", which is an answer.
    if args.get("min_aq").is_some() && (code == 0 || code == 2) {
        body["gate"] = json!({ "min_aq": args["min_aq"], "passed": code == 0 });
    }
    let answered_no = tool == "verify" && body["result"].get("valid").is_some();
    tool_result(body, code != 0 && code != 2 && !answered_no)
}

fn tool_result(body: Value, is_error: bool) -> Value {
    json!({
        "content": [{ "type": "text", "text": serde_json::to_string_pretty(&body).unwrap_or_default() }],
        "structuredContent": body,
        "isError": is_error,
    })
}

fn response(id: Value, result: std::result::Result<Value, (i64, String)>) -> Value {
    match result {
        Ok(r) => json!({ "jsonrpc": "2.0", "id": id, "result": r }),
        Err((code, message)) => {
            json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
        }
    }
}

/// Serve MCP over stdio until stdin closes.
pub async fn serve() -> Result<()> {
    let (tx, mut rx) = mpsc::unbounded_channel::<Value>();
    let writer = tokio::spawn(async move {
        let mut stdout = tokio::io::stdout();
        while let Some(msg) = rx.recv().await {
            let mut line = serde_json::to_string(&msg).unwrap_or_default();
            line.push('\n');
            if stdout.write_all(line.as_bytes()).await.is_err() {
                break;
            }
            let _ = stdout.flush().await;
        }
    });
    let running: Arc<Mutex<HashMap<String, AbortHandle>>> = Arc::default();
    let mut lines = BufReader::new(tokio::io::stdin()).lines();

    while let Ok(Some(line)) = lines.next_line().await {
        if line.trim().is_empty() {
            continue;
        }
        let msg: Value = match serde_json::from_str(&line) {
            Ok(v) => v,
            Err(e) => {
                let _ = tx.send(response(
                    Value::Null,
                    Err((-32700, format!("parse error: {e}"))),
                ));
                continue;
            }
        };
        let method = msg["method"].as_str().unwrap_or_default().to_string();
        let id = msg.get("id").cloned();
        let params = msg.get("params").cloned().unwrap_or(Value::Null);

        match (method.as_str(), id) {
            ("notifications/cancelled", _) => {
                let key = params["requestId"].to_string();
                if let Some(h) = running.lock().unwrap().remove(&key) {
                    h.abort(); // drops the child process (kill_on_drop)
                }
            }
            (_, None) => {} // other notifications need no reply
            ("initialize", Some(id)) => {
                let version = params["protocolVersion"]
                    .as_str()
                    .unwrap_or(PROTOCOL_VERSION)
                    .to_string();
                let _ = tx.send(response(
                    id,
                    Ok(json!({
                        "protocolVersion": version,
                        "capabilities": { "tools": { "listChanged": false } },
                        "serverInfo": { "name": "serum", "version": env!("CARGO_PKG_VERSION") },
                        "instructions": INSTRUCTIONS,
                    })),
                ));
            }
            ("ping", Some(id)) => {
                let _ = tx.send(response(id, Ok(json!({}))));
            }
            ("tools/list", Some(id)) => {
                let _ = tx.send(response(id, Ok(json!({ "tools": tools() }))));
            }
            ("tools/call", Some(id)) => {
                let name = params["name"].as_str().unwrap_or_default().to_string();
                if !tools().iter().any(|t| t["name"] == name) {
                    let _ = tx.send(response(
                        id,
                        Err((-32602, format!("unknown tool `{name}`"))),
                    ));
                    continue;
                }
                let args = params.get("arguments").cloned().unwrap_or(json!({}));
                let tx2 = tx.clone();
                let key = id.to_string();
                let running2 = running.clone();
                let key2 = key.clone();
                let task = tokio::spawn(async move {
                    let result = call_tool(name, args).await;
                    running2.lock().unwrap().remove(&key2);
                    let _ = tx2.send(response(id, Ok(result)));
                });
                running.lock().unwrap().insert(key, task.abort_handle());
            }
            (other, Some(id)) => {
                let _ = tx.send(response(
                    id,
                    Err((-32601, format!("method not found: {other}"))),
                ));
            }
        }
    }
    // stdin closed: let in-flight calls finish and flush their responses.
    drop(tx);
    let _ = writer.await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_tool_has_a_schema_and_valid_name() {
        for t in tools() {
            let name = t["name"].as_str().unwrap();
            assert!(
                name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'),
                "{name}"
            );
            assert_eq!(t["inputSchema"]["type"], "object", "{name}");
        }
    }

    #[test]
    fn plan_with_two_models_uses_compare_dry_run() {
        let a = argv_for(
            "plan",
            &json!({"battery": "legal", "models": ["openai/a", "anthropic/b"], "judge": "gemini/c"}),
        )
        .unwrap();
        assert_eq!(a[0], "compare");
        assert!(a.contains(&"--dry-run".to_string()));
        assert!(a.windows(2).any(|w| w == ["--judge", "gemini/c"]));
    }

    #[test]
    fn assess_rejects_two_candidates_and_compare_needs_two() {
        assert!(argv_for(
            "assess",
            &json!({"battery": "demo", "model": "a/b", "cmd": "x"})
        )
        .is_err());
        assert!(argv_for("compare", &json!({"battery": "demo", "models": ["a/b"]})).is_err());
        let a = argv_for("assess", &json!({"battery": "demo", "min_aq": 70})).unwrap();
        assert!(a.contains(&"--min-aq=70".to_string()));
    }
}
