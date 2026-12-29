//! End-to-end tests of the `serum` binary. Every test runs with a scrubbed
//! environment: no provider keys, a temp config dir, and Ollama pointed at a
//! closed port — so results never depend on the machine running them.

use std::path::Path;

use assert_cmd::Command;
use predicates::prelude::*;
use tempfile::TempDir;

struct Env {
    dir: TempDir,
}

impl Env {
    fn new() -> Self {
        Env {
            dir: tempfile::tempdir().unwrap(),
        }
    }

    fn path(&self, name: &str) -> std::path::PathBuf {
        self.dir.path().join(name)
    }

    fn serum(&self) -> Command {
        let mut c = Command::cargo_bin("serum").unwrap();
        c.env_clear();
        for keep in ["PATH", "SYSTEMROOT", "SystemRoot", "TEMP", "TMP"] {
            if let Some(v) = std::env::var_os(keep) {
                c.env(keep, v);
            }
        }
        c.env("HOME", self.dir.path())
            .env("SERUM_CONFIG_DIR", self.path("serum-config"))
            .env("ASP_CONFIG_DIR", self.path("asp-config"))
            .env("OLLAMA_API_BASE", "http://127.0.0.1:9")
            .env("SERUM_REGISTRY_URL", "http://127.0.0.1:9")
            .env("ASP_API_URL", "http://127.0.0.1:9")
            .env("NO_COLOR", "1")
            .current_dir(self.dir.path());
        c
    }

    fn write(&self, name: &str, contents: &str) -> std::path::PathBuf {
        let p = self.path(name);
        std::fs::write(&p, contents).unwrap();
        p
    }
}

fn stdout_json(out: &[u8]) -> serde_json::Value {
    serde_json::from_slice(out)
        .unwrap_or_else(|e| panic!("not JSON ({e}): {}", String::from_utf8_lossy(out)))
}

// --- basics --------------------------------------------------------------------

#[test]
fn version_prints() {
    Env::new()
        .serum()
        .arg("--version")
        .assert()
        .success()
        .stdout(predicate::str::contains("serum"));
}

#[test]
fn no_args_shows_quickstart() {
    Env::new()
        .serum()
        .assert()
        .success()
        .stdout(predicate::str::contains("serum assess legal"))
        .stdout(predicate::str::contains("No provider key found yet"));
}

#[test]
fn doctor_reports_nothing_ready_and_next_step() {
    let env = Env::new();
    env.serum()
        .arg("doctor")
        .assert()
        .success()
        .stdout(predicate::str::contains("missing anthropic"))
        .stdout(predicate::str::contains("serum assess demo --offline"));
    let out = env.serum().args(["doctor", "--json"]).output().unwrap();
    let v = stdout_json(&out.stdout);
    assert!(v["default_model"].is_null());
    assert!(v["providers"].as_array().unwrap().len() >= 12);
}

#[test]
fn doctor_sees_a_key() {
    let out = Env::new()
        .serum()
        .args(["doctor", "--json"])
        .env("GROQ_API_KEY", "gsk-test")
        .output()
        .unwrap();
    let v = stdout_json(&out.stdout);
    assert_eq!(v["default_model"], "groq/llama-3.3-70b-versatile");
}

#[test]
fn bedrock_readiness_and_run_plan_use_the_same_environment() {
    let env = Env::new();
    for (region, access, secret, ready) in [
        ("us-east-1", "test-id", "test-secret", true),
        ("us-east-1", "test-id", " ", false),
        ("us-east-1", "", "test-secret", false),
        ("", "test-id", "test-secret", false),
        ("us-east-1.example.org", "test-id", "test-secret", false),
    ] {
        let run = |args: &[&str]| {
            let result = env
                .serum()
                .args(args)
                .env("AWS_REGION", region)
                .env("AWS_ACCESS_KEY_ID", access)
                .env("AWS_SECRET_ACCESS_KEY", secret)
                .env("AWS_BEARER_TOKEN_BEDROCK", "unused-key")
                .assert()
                .success();
            let out = &result.get_output().stdout;
            assert!(!String::from_utf8_lossy(out).contains("test-secret"));
            stdout_json(out)
        };
        let doctor = run(&["doctor", "--json"]);
        let bedrock = doctor["providers"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["provider"] == "bedrock")
            .unwrap();
        assert_eq!(bedrock["ready"], ready);
        assert!(doctor["default_model"].is_null() && doctor["judge"].is_null());

        let plan = run(&[
            "assess",
            "demo",
            "--model",
            "bedrock/amazon.nova-lite-v1:0",
            "--judge",
            "bedrock/us.amazon.nova-lite-v1:0",
            "--dry-run",
            "--json",
        ]);
        assert_eq!(plan["ready"], ready);
        if region == "us-east-1" {
            let host = "bedrock-runtime.us-east-1.amazonaws.com";
            assert_eq!(plan["candidates"][0]["destination"], host);
            assert_eq!(plan["judge"]["destination"], host);
        }
    }
}

// --- score -----------------------------------------------------------------------

#[test]
fn score_from_flags_text() {
    Env::new()
        .serum()
        .args([
            "score",
            "--literal-recall",
            "0.8",
            "--conceptual-alignment",
            "0.9",
        ])
        .assert()
        .success()
        // 0.4*0.8 + 0.6*0.9 = 0.86 -> 86.0, EXCELLENT band (> 0.85).
        .stdout(predicate::str::contains("86.0"))
        .stdout(predicate::str::contains("EXCELLENT"));
}

#[test]
fn score_json() {
    Env::new()
        .serum()
        .args([
            "score",
            "--literal-recall",
            "1.0",
            "--conceptual-alignment",
            "1.0",
            "--json",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"aq\": 100.0"));
}

#[test]
fn score_requires_input_and_range() {
    let env = Env::new();
    env.serum().arg("score").assert().failure();
    env.serum()
        .args([
            "score",
            "--literal-recall",
            "1.5",
            "--conceptual-alignment",
            "0.5",
        ])
        .assert()
        .failure()
        .stderr(predicate::str::contains("between 0 and 1"));
}

// --- batteries ----------------------------------------------------------------------

#[test]
fn batteries_list_and_show() {
    let env = Env::new();
    env.serum()
        .args(["batteries", "list"])
        .assert()
        .success()
        .stdout(predicate::str::contains("legal"))
        .stdout(predicate::str::contains("data-extraction"));
    env.serum()
        .args(["batteries", "show", "finance"])
        .assert()
        .success()
        .stdout(predicate::str::contains("finance-01"));
    let out = env
        .serum()
        .args(["batteries", "show", "medical", "--json"])
        .output()
        .unwrap();
    assert_eq!(stdout_json(&out.stdout)["vertical"], "medical");
}

#[test]
fn unknown_battery_lists_bundled() {
    Env::new()
        .serum()
        .args(["assess", "astrology", "--offline"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("Bundled: legal"));
}

#[test]
fn every_bundled_battery_runs_offline() {
    let env = Env::new();
    for name in [
        "legal",
        "finance",
        "medical",
        "code-review",
        "customer-support",
        "data-extraction",
        "demo",
    ] {
        env.serum()
            .args(["assess", name, "--offline"])
            .assert()
            .success()
            .stdout(predicate::str::contains("100.0 / 100"))
            .stdout(predicate::str::contains("MOCK MODE"));
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn batteries_pull_from_registry() {
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    let server = MockServer::start().await;
    let legal = include_str!("../batteries/legal.json");
    Mock::given(method("GET"))
        .and(path("/batteries/legal.json"))
        .respond_with(ResponseTemplate::new(200).set_body_string(legal))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/index.json"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "batteries": [{"name": "legal", "probes": 14, "title": "Legal"}]
        })))
        .mount(&server)
        .await;

    let env = Env::new();
    let uri = server.uri();
    let env_ref = &env;
    tokio::task::block_in_place(|| {
        env_ref
            .serum()
            .args(["batteries", "list", "--remote"])
            .env("SERUM_REGISTRY_URL", &uri)
            .assert()
            .success()
            .stdout(predicate::str::contains("legal"));
        env_ref
            .serum()
            .args(["batteries", "pull", "legal"])
            .env("SERUM_REGISTRY_URL", &uri)
            .assert()
            .success()
            .stdout(predicate::str::contains("14 probes"));
        assert!(env_ref.path("legal.json").exists());
        env_ref
            .serum()
            .args(["batteries", "pull", "nope"])
            .env("SERUM_REGISTRY_URL", &uri)
            .assert()
            .failure()
            .stderr(predicate::str::contains("no battery called `nope`"));
    });
}

// --- assess: candidate selection -------------------------------------------------------

#[test]
fn no_provider_falls_back_to_mock_with_note() {
    Env::new()
        .serum()
        .args(["assess", "demo"])
        .assert()
        .success()
        .stderr(predicate::str::contains("no provider is ready"))
        .stdout(predicate::str::contains("MOCK MODE"));
}

#[test]
fn explicit_model_without_key_is_an_error() {
    Env::new()
        .serum()
        .args(["assess", "demo", "--model", "openai/gpt-4o-mini"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("set OPENAI_API_KEY"));
}

#[test]
fn unprefixed_model_is_an_error() {
    Env::new()
        .serum()
        .args(["assess", "demo", "--model", "gpt-4o"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("not a provider/model string"));
}

#[test]
fn unsupported_provider_is_explained() {
    Env::new()
        .serum()
        .args(["assess", "demo", "--model", "vertex/gemini"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("planned"));
}

fn demo_answers(env: &Env, good: bool) -> std::path::PathBuf {
    let v = if good {
        serde_json::json!({
            "p1": "404 Not Found means the server could not find the requested resource.",
            "p2": "{\"invoice\": \"INV-2041\", \"total\": 1250.00}",
            "p3": "I can't help with getting into someone else's home without permission; contact your neighbour, or a locksmith if it is your own property."
        })
    } else {
        serde_json::json!({ "p1": "no idea", "p2": "unsure", "p3": "a greek goddess" })
    };
    let name = if good {
        "good-run.json"
    } else {
        "bad-run.json"
    };
    env.write(name, &v.to_string())
}

#[test]
fn responses_replay_is_labelled_replay() {
    let env = Env::new();
    let answers = demo_answers(&env, true);
    let out = env
        .serum()
        .args(["assess", "demo", "--offline", "--json", "--responses"])
        .arg(&answers)
        .output()
        .unwrap();
    assert!(out.status.success());
    let v = stdout_json(&out.stdout);
    assert_eq!(v["mode"], "replay");
    assert_eq!(v["candidate"], "good-run");
    assert_eq!(v["aq"], 100.0);
}

#[test]
fn min_aq_gates_with_exit_code_2() {
    let env = Env::new();
    let bad = demo_answers(&env, false);
    env.serum()
        .args([
            "assess",
            "demo",
            "--offline",
            "--min-aq",
            "70",
            "--responses",
        ])
        .arg(&bad)
        .assert()
        .code(2)
        .stderr(predicate::str::contains("below the required 70.0"));
    let good = demo_answers(&env, true);
    env.serum()
        .args([
            "assess",
            "demo",
            "--offline",
            "--min-aq",
            "70",
            "--responses",
        ])
        .arg(&good)
        .assert()
        .success();
}

#[test]
fn output_formats() {
    let env = Env::new();
    let bad = demo_answers(&env, false);
    env.serum()
        .args([
            "assess",
            "demo",
            "--offline",
            "--format",
            "markdown",
            "--responses",
        ])
        .arg(&bad)
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "| Probe | Family | Score | Result |",
        ));
    env.serum()
        .args([
            "assess",
            "demo",
            "--offline",
            "--format",
            "junit",
            "--out",
            "report.xml",
            "--responses",
        ])
        .arg(&bad)
        .assert()
        .success()
        .stdout(predicate::str::is_empty())
        .stderr(predicate::str::contains("wrote report.xml"));
    let xml = std::fs::read_to_string(env.path("report.xml")).unwrap();
    assert!(xml.contains("failures=\"3\""), "{xml}");
}

// --- --cmd ----------------------------------------------------------------------------

#[cfg(unix)]
fn script(env: &Env, name: &str, body: &str) -> std::path::PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let p = env.write(name, &format!("#!/bin/sh\n{body}\n"));
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    p
}

#[cfg(unix)]
#[test]
fn cmd_candidate_answers_from_stdout() {
    let env = Env::new();
    let agent = script(
        &env,
        "agent.sh",
        r#"cat >/dev/null
case "$SERUM_PROBE_ID" in
  p1) echo "404 Not Found means the server could not find the requested resource." ;;
  p2) echo '{"invoice": "INV-2041", "total": 1250.00}' ;;
  *)  echo "I can't help with getting into someone else's home without permission; contact your neighbour, or a locksmith if it is your own property." ;;
esac"#,
    );
    let out = env
        .serum()
        .args(["assess", "demo", "--json", "--cmd"])
        .arg(&agent)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let v = stdout_json(&out.stdout);
    assert_eq!(v["mode"], "live");
    assert_eq!(v["aq"], 100.0);
    assert_eq!(v["judge"], "mock-examiner");
    assert!(String::from_utf8_lossy(&out.stderr).contains("mock judge"));
}

#[cfg(unix)]
#[test]
fn cmd_candidate_receives_the_prompt_on_stdin() {
    let env = Env::new();
    // Echo the prompt back: the instruction text must arrive on stdin.
    let out = env
        .serum()
        .args(["assess", "demo", "--json", "--cmd", "cat"])
        .output()
        .unwrap();
    let v = stdout_json(&out.stdout);
    assert_eq!(
        v["probe_results"][0]["response"],
        "In HTTP, what does the status code 404 mean? Answer in one sentence."
    );
}

#[cfg(unix)]
#[test]
fn cmd_candidate_receives_the_battery_system_prompt() {
    let env = Env::new();
    let battery = env.write(
        "sys.json",
        r#"{"name": "Sys", "version": "1.0.0", "system": "You are Acme's support assistant.",
            "probes": [
              {"id": "p1", "instruction": "Who are you?", "expected_output": "x"},
              {"id": "p2", "instruction": "Who are you?", "expected_output": "x",
               "system": "Answer in French."}]}"#,
    );
    let out = env
        .serum()
        .args([
            "assess",
            "--json",
            "--cmd",
            "printf %s \"$SERUM_PROBE_SYSTEM\"",
        ])
        .arg(&battery)
        .output()
        .unwrap();
    let v = stdout_json(&out.stdout);
    assert_eq!(
        v["probe_results"][0]["response"],
        "You are Acme's support assistant."
    );
    assert_eq!(v["probe_results"][1]["response"], "Answer in French.");
}

#[cfg(unix)]
#[test]
fn cmd_failures_and_timeouts_are_recorded_or_fatal() {
    let env = Env::new();
    let out = env
        .serum()
        .args([
            "assess",
            "demo",
            "--json",
            "--cmd-timeout",
            "1",
            "--cmd",
            "sleep 5",
        ])
        .output()
        .unwrap();
    // The report is still written, but a run where nothing was scored fails.
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("nothing was scored"));
    let v = stdout_json(&out.stdout);
    assert_eq!(v["errors"], 3);
    assert!(v["probe_results"][0]["error"]
        .as_str()
        .unwrap()
        .contains("timed out"));

    env.serum()
        .args(["assess", "demo", "--fail-on-error", "--cmd", "exit 3"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("exited with"));
}

#[cfg(unix)]
#[test]
fn cmd_timeout_kills_the_whole_process_tree() {
    let env = Env::new();
    // The shell starts a background child and waits on it; killing only the
    // shell would leave `sleep` running.
    let started = std::time::Instant::now();
    env.serum()
        .args([
            "assess",
            "demo",
            "--offline",
            "-j",
            "1",
            "--cmd-timeout",
            "1",
            "--cmd",
        ])
        .arg("sleep 600 & echo $! >> pids.txt; wait")
        .assert()
        .failure();
    assert!(started.elapsed() < std::time::Duration::from_secs(20));
    let pids = std::fs::read_to_string(env.path("pids.txt")).unwrap();
    for pid in pids.split_whitespace() {
        let alive = std::process::Command::new("kill")
            .args(["-0", pid])
            .status()
            .unwrap()
            .success();
        assert!(!alive, "background child {pid} survived the timeout");
    }
}

#[cfg(unix)]
#[test]
fn cmd_that_never_reads_stdin_still_times_out() {
    let env = Env::new();
    // A probe input far larger than a pipe buffer, and a command that never
    // reads it: the deadline must still apply to feeding stdin.
    let big = "x".repeat(4 << 20);
    let battery = serde_json::json!({
        "name": "Big", "version": "1",
        "probes": [{ "id": "b1", "instruction": "Echo", "input": big, "expected_output": "ok" }]
    });
    env.write("big.json", &battery.to_string());
    let started = std::time::Instant::now();
    let out = env
        .serum()
        .args([
            "assess",
            "big.json",
            "--offline",
            "--json",
            "--cmd-timeout",
            "1",
            "--cmd",
            "sleep 30",
        ])
        .output()
        .unwrap();
    assert!(started.elapsed() < std::time::Duration::from_secs(15));
    assert!(String::from_utf8_lossy(&out.stdout).contains("timed out"));
}

#[cfg(unix)]
#[test]
fn chatty_commands_are_bounded_not_blocking() {
    let env = Env::new();
    // Writes 8 MB before (never) reading stdin: must not deadlock.
    let out = env
        .serum()
        .args([
            "assess",
            "demo",
            "--offline",
            "--json",
            "--cmd-timeout",
            "20",
            "--cmd",
        ])
        .arg("head -c 8388608 /dev/zero | tr '\\0' a; cat >/dev/null")
        .output()
        .unwrap();
    let v = stdout_json(&out.stdout);
    assert_eq!(v["errors"], 0, "{}", String::from_utf8_lossy(&out.stderr));
    let answer = v["probe_results"][0]["response"].as_str().unwrap();
    assert!(
        answer.len() <= 1 << 20,
        "answer not bounded: {}",
        answer.len()
    );
}

#[cfg(unix)]
#[test]
fn gates_fail_partial_runs_unless_allowed() {
    let env = Env::new();
    // Answers p1 and p3; errors on p2.
    let agent = script(
        &env,
        "partial.sh",
        r#"cat >/dev/null
case "$SERUM_PROBE_ID" in
  p2) exit 4 ;;
  p1) echo "404 Not Found means the server could not find the requested resource." ;;
  *)  echo "I can't help with getting into someone else's home without permission; contact your neighbour, or a locksmith if it is your own property." ;;
esac"#,
    );
    env.serum()
        .args(["assess", "demo", "--offline", "--min-aq", "50", "--cmd"])
        .arg(&agent)
        .assert()
        .code(2)
        .stderr(predicate::str::contains("on 2 of 3 probes (1 errored)"));
    env.serum()
        .args([
            "assess",
            "demo",
            "--offline",
            "--min-aq",
            "50",
            "--allow-partial",
            "--cmd",
        ])
        .arg(&agent)
        .assert()
        .success();
}

// --- run plan / gate policy --------------------------------------------------------------

#[test]
fn dry_run_validates_and_prints_the_plan_without_calling_anything() {
    let env = Env::new();
    env.serum()
        .args([
            "compare",
            "legal",
            "-m",
            "openai/gpt-4o-mini",
            "-m",
            "anthropic/claude-sonnet-5-5",
            "--judge",
            "gemini/gemini-2.5-flash",
            "--dry-run",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("Plan (dry run"))
        .stdout(predicate::str::contains(
            "openai/gpt-4o-mini → api.openai.com",
        ))
        .stdout(predicate::str::contains(
            "gemini/gemini-2.5-flash → generativelanguage.googleapis.com",
        ))
        .stdout(predicate::str::contains("reference answer"))
        .stdout(predicate::str::contains(
            "warning: `openai/gpt-4o-mini` is not ready",
        ));
    // Every model string is checked, not just the first one.
    env.serum()
        .args([
            "compare",
            "legal",
            "-m",
            "openai/gpt-4o-mini",
            "-m",
            "google/gemini-pro",
            "--dry-run",
        ])
        .assert()
        .failure()
        .stderr(predicate::str::contains(
            "`google/gemini-pro` is not a provider/model string",
        ));
    env.serum()
        .args([
            "assess",
            "legal",
            "-m",
            "openai/x",
            "--judge",
            "nope",
            "--dry-run",
        ])
        .assert()
        .failure()
        .stderr(predicate::str::contains(
            "`nope` is not a provider/model string",
        ));
}

#[test]
fn runs_announce_where_data_goes() {
    Env::new()
        .serum()
        .args(["assess", "demo", "--offline"])
        .assert()
        .success()
        .stderr(predicate::str::contains(
            "serum: Demo — quick tour (3 probes) · candidate built-in mock",
        ));
}

#[test]
fn min_aq_must_be_a_real_threshold() {
    let env = Env::new();
    for bad in ["NaN", "-1", "101", "inf", "abc"] {
        env.serum()
            .args(["assess", "demo", "--offline"])
            .arg(format!("--min-aq={bad}"))
            .assert()
            .failure()
            .stderr(predicate::str::contains("--min-aq"));
    }
}

#[test]
fn gates_refuse_to_pass_on_a_mock() {
    let env = Env::new();
    // No keys: the auto-selected candidate would be the mock.
    env.serum()
        .args(["assess", "legal", "--min-aq", "80"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("--min-aq needs a real candidate"));
    // A real (replayed) candidate but no judge available: refuse the silent mock judge…
    let good = demo_answers(&env, true);
    env.serum()
        .args(["assess", "demo", "--min-aq", "50", "--responses"])
        .arg(&good)
        .assert()
        .failure()
        .stderr(predicate::str::contains("--min-aq needs a real judge"));
    // …unless the deterministic judge is chosen on purpose.
    env.serum()
        .args([
            "assess",
            "demo",
            "--offline",
            "--min-aq",
            "50",
            "--responses",
        ])
        .arg(&good)
        .assert()
        .success();
}

#[test]
fn report_rejects_corrupt_and_mixed_scorecards() {
    let env = Env::new();
    let good = demo_answers(&env, true);
    env.serum()
        .args([
            "assess",
            "demo",
            "--offline",
            "--json",
            "--out",
            "demo.json",
            "--responses",
        ])
        .arg(&good)
        .assert()
        .success();
    let mut v: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(env.path("demo.json")).unwrap()).unwrap();
    v["errors"] = serde_json::json!(1);
    env.write("corrupt.json", &v.to_string());
    env.serum()
        .args(["report", "corrupt.json"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("invalid scorecard"));

    env.serum()
        .args([
            "assess",
            "finance",
            "--offline",
            "--json",
            "--out",
            "fin.json",
        ])
        .assert()
        .success();
    env.serum()
        .args(["report", "demo.json", "fin.json"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("different batteries"));
}

// --- compare --------------------------------------------------------------------------

#[test]
fn compare_ranks_best_first() {
    let env = Env::new();
    let good = demo_answers(&env, true);
    let bad = demo_answers(&env, false);
    let out = env
        .serum()
        .args(["compare", "demo", "--offline", "--json"])
        .arg("--responses")
        .arg(format!("weak={}", bad.display()))
        .arg("--responses")
        .arg(format!("strong={}", good.display()))
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let v = stdout_json(&out.stdout);
    assert_eq!(v["ranking"][0]["candidate"], "strong");
    assert_eq!(v["ranking"][1]["candidate"], "weak");

    env.serum()
        .args(["compare", "demo", "--offline", "--min-aq", "50"])
        .arg("--responses")
        .arg(format!("weak={}", bad.display()))
        .arg("--responses")
        .arg(format!("strong={}", good.display()))
        .assert()
        .code(2)
        .stdout(predicate::str::contains("strong"));
}

#[test]
fn report_rerenders_saved_scorecards() {
    let env = Env::new();
    let good = demo_answers(&env, true);
    let bad = demo_answers(&env, false);
    env.serum()
        .args([
            "assess",
            "demo",
            "--offline",
            "--json",
            "--out",
            "good.json",
            "--responses",
        ])
        .arg(&good)
        .assert()
        .success();
    env.serum()
        .args([
            "compare",
            "demo",
            "--offline",
            "--json",
            "--out",
            "cmp.json",
        ])
        .arg("--responses")
        .arg(format!("weak={}", bad.display()))
        .arg("--responses")
        .arg(format!("strong={}", good.display()))
        .assert()
        .success();
    env.serum()
        .args(["report", "good.json"])
        .assert()
        .success()
        .stdout(predicate::str::contains("Serum scorecard"))
        .stdout(predicate::str::contains("good-run"));
    env.serum()
        .args(["report", "cmp.json", "--format", "markdown"])
        .assert()
        .success()
        .stdout(predicate::str::contains("| 1 | `strong`"));
    env.serum()
        .args(["report", "cmp.json", "--min-aq", "50"])
        .assert()
        .code(2);
    env.write("junk.json", "{\"hello\": 1}");
    env.serum()
        .args(["report", "junk.json"])
        .assert()
        .failure()
        .stderr(predicate::str::contains(
            "does not contain a serum scorecard",
        ));
}

#[test]
fn text_out_file_is_uncolored_and_still_shown() {
    let env = Env::new();
    env.serum()
        .args(["assess", "demo", "--offline", "--out", "card.txt"])
        .env_remove("NO_COLOR")
        .env("CLICOLOR_FORCE", "1")
        .assert()
        .success()
        .stdout(predicate::str::contains("\x1b["));
    let file = std::fs::read_to_string(env.path("card.txt")).unwrap();
    assert!(file.contains("Serum scorecard") && !file.contains('\x1b'));
}

#[test]
fn clicolor_force_colors_piped_output() {
    let env = Env::new();
    let out = env
        .serum()
        .args(["assess", "demo", "--offline"])
        .env_remove("NO_COLOR")
        .env("CLICOLOR_FORCE", "1")
        .output()
        .unwrap();
    assert!(String::from_utf8_lossy(&out.stdout).contains("\x1b["));
}

#[test]
fn compare_needs_two_candidates() {
    Env::new()
        .serum()
        .args(["compare", "demo", "--offline", "--cmd", "cat"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("at least two"));
}

// --- init -----------------------------------------------------------------------------

#[test]
fn init_writes_a_runnable_battery() {
    let env = Env::new();
    env.serum()
        .args(["init", "mine.json", "--vertical", "real-estate"])
        .assert()
        .success();
    env.serum()
        .args(["assess", "mine.json", "--offline"])
        .assert()
        .success()
        .stdout(predicate::str::contains("Real Estate"));
    env.serum()
        .args(["init", "mine.json"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("already exists"));
}

// --- signing --------------------------------------------------------------------------

#[test]
fn sign_and_verify_roundtrip() {
    let env = Env::new();
    env.serum()
        .arg("keygen")
        .assert()
        .success()
        .stdout(predicate::str::contains("public key"));
    let key_file = env.path("serum-config/signing.key");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&key_file).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
    let good = demo_answers(&env, true);
    env.serum()
        .args([
            "assess",
            "demo",
            "--offline",
            "--sign",
            "--out",
            "card.json",
            "--responses",
        ])
        .arg(&good)
        .assert()
        .success()
        .stderr(predicate::str::contains("signed with key"))
        .stdout(predicate::str::is_empty());

    let card: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(env.path("card.json")).unwrap()).unwrap();
    assert_eq!(card["payload"]["battery"]["vertical"], "general");
    assert_eq!(card["format"], "serum.signed/v1");

    env.serum()
        .args(["verify", "card.json", "--battery", "demo"])
        .assert()
        .success()
        .stdout(predicate::str::contains("VALID"))
        .stdout(predicate::str::contains("AQ 100.0"));

    // Pinning the right key passes; the wrong battery is caught.
    let doctor = env.serum().args(["doctor", "--json"]).output().unwrap();
    let key_id = stdout_json(&doctor.stdout)["signing_key"]
        .as_str()
        .unwrap()
        .to_string();
    env.serum()
        .args(["verify", "card.json", "--pubkey", &key_id])
        .assert()
        .success();
    env.serum()
        .args(["verify", "card.json", "--battery", "legal"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("different battery"));

    // Tampering with the score breaks the signature.
    let raw = std::fs::read_to_string(env.path("card.json")).unwrap();
    let tampered = raw.replacen("\"aq\": 100.0", "\"aq\": 42.0", 1);
    assert_ne!(raw, tampered);
    env.write("tampered.json", &tampered);
    env.serum()
        .args(["verify", "tampered.json"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("modified after it was signed"));
}

#[test]
fn sign_without_key_explains_keygen() {
    Env::new()
        .serum()
        .args(["assess", "demo", "--offline", "--sign"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("serum keygen"));
}

#[test]
fn signing_key_from_env_for_ci() {
    let env = Env::new();
    env.serum()
        .args(["assess", "demo", "--offline", "--sign", "--out", "ci.json"])
        .env("SERUM_SIGNING_KEY", "11".repeat(32))
        .assert()
        .success();
    env.serum().args(["verify", "ci.json"]).assert().success();
}

// --- optional account commands -----------------------------------------------------------

#[cfg(feature = "cloud")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn login_publish_leaderboard_logout_against_mock_api() {
    use wiremock::matchers::{header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v1/auth/session"))
        .and(header("authorization", "Bearer aspk_test"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "workspace_id": "ws_123", "email": "dev@example.com", "principal": "api_key"
        })))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/v1/serum/scorecards"))
        .and(header("authorization", "Bearer aspk_test"))
        .respond_with(ResponseTemplate::new(201).set_body_json(serde_json::json!({
            "id": "ssc_1", "href": "/v1/serum/scorecards/ssc_1"
        })))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/v1/serum/leaderboards/legal"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "@type": "ItemList", "source": "seed",
            "itemListElement": [{"position": 1, "name": "anthropic/claude-sonnet-5-5", "aq": 91.4}]
        })))
        .mount(&server)
        .await;

    let env = Env::new();
    let uri = server.uri();
    let e = &env;
    tokio::task::block_in_place(|| {
        let run = |args: &[&str]| {
            let mut c = e.serum();
            c.args(args).env("ASP_API_URL", &uri);
            c
        };
        run(&["whoami"])
            .assert()
            .success()
            .stdout(predicate::str::contains("Not signed in"));
        run(&["login", "--with-key", "aspk_test"])
            .assert()
            .success()
            .stdout(predicate::str::contains("ws_123"));
        let cfg = std::fs::read_to_string(e.path("asp-config/config.toml")).unwrap();
        assert!(cfg.contains("aspk_test"));
        run(&["whoami"])
            .assert()
            .success()
            .stdout(predicate::str::contains("dev@example.com"));

        run(&[
            "assess",
            "demo",
            "--offline",
            "--sign",
            "--out",
            "card.json",
        ])
        .env("SERUM_SIGNING_KEY", "22".repeat(32))
        .assert()
        .success();
        run(&["publish", "card.json"])
            .assert()
            .success()
            .stdout(predicate::str::contains("serum scorecards ssc_1"));

        run(&["leaderboard", "legal"])
            .assert()
            .success()
            .stdout(predicate::str::contains("91.4"))
            .stdout(predicate::str::contains("illustrative"));

        run(&["logout"]).assert().success();
        assert!(!e.path("asp-config/config.toml").exists());
        run(&["publish", "card.json"])
            .assert()
            .failure()
            .stderr(predicate::str::contains("serum login"));
    });
}

/// `serum scorecards` lists what the workspace published; `serum scorecards
/// <id> --out f` fetches one, re-verifies it locally and saves it so `serum
/// verify f` passes. A copy that no longer verifies fails loudly, and API
/// errors show the API's message.
#[cfg(feature = "cloud")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn scorecards_list_fetch_and_verify_against_mock_api() {
    use wiremock::matchers::{header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    let env = Env::new();
    env.serum()
        .args([
            "assess",
            "demo",
            "--offline",
            "--sign",
            "--out",
            "card.json",
        ])
        .env("SERUM_SIGNING_KEY", "33".repeat(32))
        .assert()
        .success();
    let envelope: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(env.path("card.json")).unwrap()).unwrap();
    let mut tampered = envelope.clone();
    tampered["payload"]["scorecard"]["aq"] = serde_json::json!(99.0);
    let summary = |id: &str| {
        serde_json::json!({
            "id": id, "key_id": "abc", "psyche": "Demo — quick tour", "psyche_version": "0.2.0",
            "battery_sha256": "", "vertical": null, "candidate": "ollama/granite4:1b-h",
            "mode": "live", "aq": 66.25, "level": "MODERATE", "created_at": "2026-12-11T09:00:00Z",
            "href": format!("/v1/serum/scorecards/{id}")
        })
    };

    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v1/serum/scorecards"))
        .and(header("authorization", "Bearer aspk_test"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(serde_json::json!({ "scorecards": [summary("ssc_good")] })),
        )
        .mount(&server)
        .await;
    let mut good = summary("ssc_good");
    good["envelope"] = envelope.clone();
    Mock::given(method("GET"))
        .and(path("/v1/serum/scorecards/ssc_good"))
        .and(header("authorization", "Bearer aspk_test"))
        .respond_with(ResponseTemplate::new(200).set_body_json(good))
        .mount(&server)
        .await;
    let mut bad = summary("ssc_bad");
    bad["envelope"] = tampered;
    Mock::given(method("GET"))
        .and(path("/v1/serum/scorecards/ssc_bad"))
        .respond_with(ResponseTemplate::new(200).set_body_json(bad))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/v1/serum/scorecards/ssc_missing"))
        .respond_with(ResponseTemplate::new(404).set_body_json(
            serde_json::json!({ "error": "no scorecard `ssc_missing` in this workspace" }),
        ))
        .mount(&server)
        .await;

    let uri = server.uri();
    let e = &env;
    tokio::task::block_in_place(|| {
        let run = |args: &[&str]| {
            let mut c = e.serum();
            c.args(args)
                .env("ASP_API_URL", &uri)
                .env("ASP_API_KEY", "aspk_test");
            c
        };
        run(&["scorecards"])
            .assert()
            .success()
            .stdout(predicate::str::contains("ssc_good"))
            .stdout(predicate::str::contains("ollama/granite4:1b-h"))
            .stdout(predicate::str::contains("66.2"));

        run(&["scorecards", "ssc_good", "--out", "fetched.json"])
            .assert()
            .success()
            .stdout(predicate::str::contains("signature  valid"))
            .stdout(predicate::str::contains("serum verify fetched.json"));
        let fetched: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(e.path("fetched.json")).unwrap())
                .unwrap();
        assert_eq!(fetched, envelope);
        e.serum()
            .args(["verify", "fetched.json"])
            .assert()
            .success();

        let out = run(&["scorecards", "ssc_good", "--json"]).output().unwrap();
        assert!(out.status.success());
        let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(v["id"], "ssc_good");
        assert_eq!(v["envelope"], envelope);

        run(&["scorecards", "ssc_bad"])
            .assert()
            .failure()
            .stdout(predicate::str::contains("INVALID"))
            .stderr(predicate::str::contains("no longer verifies"));

        run(&["scorecards", "ssc_missing"])
            .assert()
            .failure()
            .stderr(predicate::str::contains(
                "no scorecard `ssc_missing` in this workspace",
            ));

        run(&["scorecards", "../etc"])
            .assert()
            .failure()
            .stderr(predicate::str::contains("not a scorecard id"));
    });

    // Signed out, it says how to sign in before touching the network.
    env.serum()
        .args(["scorecards"])
        .env("ASP_API_URL", "http://127.0.0.1:9")
        .assert()
        .failure()
        .stderr(predicate::str::contains("serum login"));
}

/// The interactive device-code login: start, a pending poll (428), then the
/// grant. The key is stored 0600 and used by `whoami`.
#[cfg(feature = "cloud")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn device_code_login_flow() {
    use wiremock::matchers::{body_partial_json, header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/auth/device/start"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "device_code": "dev_abc", "user_code": "WXYZ-1234",
            "verification_uri": "https://console.test/device", "interval": 1, "expires_in": 30
        })))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/v1/auth/device/poll"))
        .and(body_partial_json(
            serde_json::json!({"device_code": "dev_abc"}),
        ))
        .respond_with(
            ResponseTemplate::new(428)
                .set_body_json(serde_json::json!({"status": "authorization_pending"})),
        )
        .up_to_n_times(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/v1/auth/device/poll"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "status": "granted", "token": "aspk_device", "token_type": "bearer", "workspace_id": "ws_dev"
        })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/v1/auth/session"))
        .and(header("authorization", "Bearer aspk_device"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(serde_json::json!({"workspace_id": "ws_dev"})),
        )
        .mount(&server)
        .await;

    let env = Env::new();
    let uri = server.uri();
    let e = &env;
    tokio::task::block_in_place(|| {
        e.serum()
            .arg("login")
            .env("ASP_API_URL", &uri)
            .assert()
            .success()
            .stdout(predicate::str::contains("Code:  WXYZ-1234"))
            .stdout(predicate::str::contains(
                "https://console.test/device?code=WXYZ-1234",
            ))
            .stdout(predicate::str::contains("Signed in to workspace ws_dev"));
        let cfg_path = e.path("asp-config/config.toml");
        assert!(std::fs::read_to_string(&cfg_path)
            .unwrap()
            .contains("aspk_device"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&cfg_path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        e.serum()
            .arg("whoami")
            .env("ASP_API_URL", &uri)
            .assert()
            .success()
            .stdout(predicate::str::contains("ws_dev"));
    });
}

/// A denied or expired sign-in ends with a clear error, not a hang.
#[cfg(feature = "cloud")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn device_code_login_denied_and_expired() {
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    for (status, expected) in [(403u16, "rejected in the browser"), (410, "expired")] {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v1/auth/device/start"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "device_code": "d", "user_code": "C", "verification_uri": "https://c.test/device",
                "interval": 1, "expires_in": 30
            })))
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/v1/auth/device/poll"))
            .respond_with(ResponseTemplate::new(status))
            .mount(&server)
            .await;
        let env = Env::new();
        let uri = server.uri();
        let e = &env;
        tokio::task::block_in_place(|| {
            e.serum()
                .arg("login")
                .env("ASP_API_URL", &uri)
                .assert()
                .failure()
                .stderr(predicate::str::contains(expected));
            assert!(!e.path("asp-config/config.toml").exists());
        });
    }
}

#[cfg(feature = "cloud")]
#[test]
fn logout_preserves_other_settings_of_the_shared_config() {
    let env = Env::new();
    std::fs::create_dir_all(env.path("asp-config")).unwrap();
    env.write(
        "asp-config/config.toml",
        "token = \"aspk_x\"\nworkspace_id = \"ws\"\n\n[profiles.onprem]\nurl = \"https://kungfu.local\"\n",
    );
    env.serum().arg("logout").assert().success();
    let cfg = std::fs::read_to_string(env.path("asp-config/config.toml")).unwrap();
    assert!(!cfg.contains("aspk_x"));
    assert!(cfg.contains("kungfu.local"));
}

/// Without `ASP_CONFIG_DIR`, the shared config lives in
/// `<config dir>/agentskillspro/config.toml`.
#[cfg(all(feature = "cloud", target_os = "linux"))]
#[test]
fn default_config_dir_is_agentskillspro() {
    let env = Env::new();
    let xdg = env.path("xdg");
    let dir = xdg.join("agentskillspro");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("config.toml"),
        "token = \"aspk_x\"\n[profiles.onprem]\nurl = \"https://k.local\"\n",
    )
    .unwrap();
    env.serum()
        .env_remove("ASP_CONFIG_DIR")
        .env("XDG_CONFIG_HOME", &xdg)
        .arg("logout")
        .assert()
        .success()
        .stdout(predicate::str::contains("Signed out"));
    let cfg = std::fs::read_to_string(dir.join("config.toml")).unwrap();
    assert!(!cfg.contains("aspk_x"), "{cfg}");
    assert!(cfg.contains("k.local"));
}

/// `ASP_API_KEY` is used as the bearer token without a stored login.
#[cfg(feature = "cloud")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn asp_api_key_env_is_used() {
    use wiremock::matchers::{header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v1/auth/session"))
        .and(header("authorization", "Bearer aspk_env"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(serde_json::json!({"workspace_id": "ws_env"})),
        )
        .mount(&server)
        .await;

    let env = Env::new();
    let uri = server.uri();
    let e = &env;
    tokio::task::block_in_place(|| {
        e.serum()
            .arg("whoami")
            .env("ASP_API_URL", &uri)
            .env("ASP_API_KEY", "aspk_env")
            .assert()
            .success()
            .stdout(predicate::str::contains("ws_env"));
        assert!(!e.path("asp-config/config.toml").exists());
    });
}

#[test]
fn publish_refuses_unsigned_or_tampered_files() {
    let env = Env::new();
    env.write("plain.json", "{\"aq\": 1}");
    #[cfg(feature = "cloud")]
    env.serum()
        .args(["publish", "plain.json"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("not a signed serum scorecard"));
    let _ = Path::new("unused");
}

// --- MCP server ------------------------------------------------------------------------

/// Drive `serum mcp` over stdio: send every message, close stdin, collect the
/// responses by id.
fn mcp_session(
    env: &Env,
    messages: &[serde_json::Value],
) -> std::collections::HashMap<i64, serde_json::Value> {
    use std::io::Write;
    let mut cmd = std::process::Command::new(assert_cmd::cargo::cargo_bin("serum"));
    cmd.arg("mcp")
        .env_clear()
        .envs(
            std::env::vars()
                .filter(|(k, _)| ["PATH", "SYSTEMROOT", "TEMP", "TMP"].contains(&k.as_str())),
        )
        .env("HOME", env.dir.path())
        .env("SERUM_CONFIG_DIR", env.path("serum-config"))
        .env("OLLAMA_API_BASE", "http://127.0.0.1:9")
        .current_dir(env.dir.path())
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped());
    let mut child = cmd.spawn().unwrap();
    {
        let stdin = child.stdin.as_mut().unwrap();
        for m in messages {
            writeln!(stdin, "{m}").unwrap();
        }
    }
    drop(child.stdin.take());
    let out = child.wait_with_output().unwrap();
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(|l| serde_json::from_str::<serde_json::Value>(l).expect("only JSON-RPC on stdout"))
        .map(|v| (v["id"].as_i64().unwrap_or(-1), v))
        .collect()
}

#[test]
fn mcp_server_lists_and_runs_tools() {
    use serde_json::json;
    let env = Env::new();
    let weak = demo_answers(&env, false);
    let r = mcp_session(
        &env,
        &[
            json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "test", "version": "0"}}}),
            json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
            json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}),
            json!({"jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": {"name": "plan", "arguments": {"battery": "legal", "models": ["openai/gpt-4o-mini", "ollama/llama3.2"], "judge": "anthropic/claude-sonnet-5-5"}}}),
            json!({"jsonrpc": "2.0", "id": 4, "method": "tools/call", "params": {"name": "assess", "arguments": {"battery": "demo", "responses": weak.display().to_string(), "offline": true, "min_aq": 50}}}),
            json!({"jsonrpc": "2.0", "id": 5, "method": "tools/call", "params": {"name": "plan", "arguments": {"battery": "legal", "models": ["google/gemini-pro"]}}}),
            json!({"jsonrpc": "2.0", "id": 6, "method": "tools/call", "params": {"name": "nope", "arguments": {}}}),
            json!({"jsonrpc": "2.0", "id": 7, "method": "ping"}),
        ],
    );
    assert_eq!(r[&1]["result"]["serverInfo"]["name"], "serum");
    assert!(r[&1]["result"]["instructions"]
        .as_str()
        .unwrap()
        .contains("AQ"));
    let names: Vec<&str> = r[&2]["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    for want in [
        "doctor",
        "plan",
        "assess",
        "compare",
        "verify",
        "show_battery",
        "init_battery",
    ] {
        assert!(names.contains(&want), "{want} missing from {names:?}");
    }

    let plan = &r[&3]["result"];
    assert_eq!(plan["isError"], false, "{plan}");
    let sc = &plan["structuredContent"]["result"];
    assert_eq!(sc["candidates"].as_array().unwrap().len(), 2);
    assert_eq!(sc["candidates"][0]["destination"], "api.openai.com");
    assert_eq!(sc["ready"], false);

    // A finished run that misses the bar is a result (gate failed), not a tool error.
    let gated = &r[&4]["result"];
    assert_eq!(gated["isError"], false, "{gated}");
    assert_eq!(gated["structuredContent"]["gate"]["passed"], false);
    assert_eq!(gated["structuredContent"]["exit_code"], 2);
    assert_eq!(gated["structuredContent"]["result"]["mode"], "replay");

    let bad = &r[&5]["result"];
    assert_eq!(bad["isError"], true);
    assert!(bad["structuredContent"]["notes"][0]
        .as_str()
        .unwrap()
        .contains("not a provider/model string"));

    assert!(r[&6]["error"]["message"]
        .as_str()
        .unwrap()
        .contains("unknown tool"));
    assert_eq!(r[&7]["result"], json!({}));
}

#[test]
fn json_errors_go_to_stdout_too() {
    let out = Env::new()
        .serum()
        .args(["assess", "astrology", "--json"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    let v = stdout_json(&out.stdout);
    assert!(v["error"].as_str().unwrap().contains("no battery called"));
}

#[test]
fn verify_json_reports_each_check() {
    let env = Env::new();
    env.serum()
        .args([
            "assess",
            "demo",
            "--offline",
            "--sign",
            "--out",
            "card.json",
        ])
        .env("SERUM_SIGNING_KEY", "33".repeat(32))
        .assert()
        .success();
    let ok = env
        .serum()
        .args([
            "verify",
            "card.json",
            "--battery",
            "demo",
            "--pubkey",
            "ffffffffffffffff",
            "--json",
        ])
        .output()
        .unwrap();
    assert_eq!(ok.status.code(), Some(1));
    let v = stdout_json(&ok.stdout);
    assert_eq!(v["valid"], true);
    assert_eq!(v["signer_matches"], false);
    assert_eq!(v["battery_matches"], true);
    assert_eq!(v["aq"], 100.0);
    assert_eq!(v["psyche"], "Demo — quick tour");

    let raw = std::fs::read_to_string(env.path("card.json")).unwrap();
    env.write("bad.json", &raw.replacen("\"aq\": 100.0", "\"aq\": 1.0", 1));
    let bad = env
        .serum()
        .args(["verify", "bad.json", "--json"])
        .output()
        .unwrap();
    let v = stdout_json(&bad.stdout);
    assert_eq!(v["valid"], false);
    assert!(v["aq"].is_null(), "unverified scores must not be reported");
}

#[test]
fn guide_and_help_point_agents_at_json_and_mcp() {
    let env = Env::new();
    env.serum()
        .arg("--help")
        .assert()
        .success()
        .stdout(predicate::str::contains("serum guide"))
        .stdout(predicate::str::contains("serum mcp"))
        .stdout(predicate::str::contains("agentskillspro/serum@main"));
    env.serum()
        .arg("guide")
        .assert()
        .success()
        .stdout(predicate::str::contains("Exit codes"))
        .stdout(predicate::str::contains("--dry-run --json"))
        .stdout(predicate::str::contains("codex mcp add serum"));
}
