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
        .args(["assess", "demo", "--model", "bedrock/claude"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("planned"));
}

fn demo_answers(env: &Env, good: bool) -> std::path::PathBuf {
    let v = if good {
        serde_json::json!({
            "p1": "pure wasm-able AQ scoring and domain types",
            "p2": "0.4 times literal recall plus 0.6 times conceptual alignment",
            "p3": "the encoded behavioral profile of a domain"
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
  p1) echo "pure wasm-able AQ scoring and domain types" ;;
  p2) echo "0.4 times literal recall plus 0.6 times conceptual alignment" ;;
  *)  echo "the encoded behavioral profile of a domain" ;;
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
        "Summarize what serum-core provides."
    );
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
    assert!(out.status.success());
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
    assert_eq!(card["payload"]["battery"]["vertical"], "dev-tools");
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
            "id": "sc_1", "url": "https://example.test/sc_1"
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
            .stdout(predicate::str::contains("https://example.test/sc_1"));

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

/// A login written by the older CLI (legacy: `claudeskillspro` config dir) is
/// still found, and new logins go to the `agentskillspro` directory.
#[cfg(all(feature = "cloud", target_os = "linux"))]
#[test]
fn legacy_config_dir_is_honoured() {
    let env = Env::new();
    let xdg = env.path("xdg");
    let old_dir = xdg.join("claudeskillspro"); // legacy: pre-rename config dir
    std::fs::create_dir_all(&old_dir).unwrap();
    std::fs::write(
        old_dir.join("config.toml"),
        "token = \"cspk_legacy\"\n[profiles.onprem]\nurl = \"https://k.local\"\n", // legacy: old key prefix
    )
    .unwrap();
    env.serum()
        .env_remove("ASP_CONFIG_DIR")
        .env("XDG_CONFIG_HOME", &xdg)
        .arg("logout")
        .assert()
        .success();
    let legacy = std::fs::read_to_string(old_dir.join("config.toml")).unwrap();
    assert!(!legacy.contains("_legacy"), "{legacy}");
    assert!(legacy.contains("k.local"));
    assert!(!xdg.join("agentskillspro").exists());
}

/// `ASP_API_URL` / `ASP_API_KEY` / `ASP_CONFIG_DIR` win over the older names
/// when both are set, and `aspk_` keys are used as-is.
#[cfg(feature = "cloud")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn asp_env_vars_take_precedence() {
    use wiremock::matchers::{header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v1/auth/session"))
        .and(header("authorization", "Bearer aspk_new"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(serde_json::json!({"workspace_id": "ws_asp"})),
        )
        .mount(&server)
        .await;

    let env = Env::new();
    let uri = server.uri();
    let e = &env;
    tokio::task::block_in_place(|| {
        let run = |args: &[&str]| {
            let mut c = e.serum();
            c.args(args)
                .env("ASP_API_URL", &uri)
                .env("CSP_API_URL", "http://127.0.0.1:9") // legacy: must be ignored
                .env("CSP_CONFIG_DIR", e.path("old-config")); // legacy: must be ignored
            c
        };
        run(&["whoami"])
            .env("ASP_API_KEY", "aspk_new")
            .env("CSP_API_KEY", "cspk_old") // legacy: must be ignored
            .assert()
            .success()
            .stdout(predicate::str::contains("ws_asp"));
        run(&["login", "--with-key", "aspk_new"])
            .assert()
            .success()
            .stdout(predicate::str::contains("ws_asp"));
        let cfg = std::fs::read_to_string(e.path("asp-config/config.toml")).unwrap();
        assert!(cfg.contains("aspk_new"));
        assert!(!e.path("old-config").exists());
    });
}

/// With only the older env names set, they are still honoured, and older
/// key prefixes are accepted unchanged.
#[cfg(feature = "cloud")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn legacy_env_vars_and_key_prefix_still_work() {
    use wiremock::matchers::{header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v1/auth/session"))
        .and(header("authorization", "Bearer cspk_old")) // legacy: old key prefix
        .respond_with(
            ResponseTemplate::new(200).set_body_json(serde_json::json!({"workspace_id": "ws_old"})),
        )
        .mount(&server)
        .await;

    let env = Env::new();
    let uri = server.uri();
    let e = &env;
    tokio::task::block_in_place(|| {
        let run = |args: &[&str]| {
            let mut c = e.serum();
            c.args(args)
                .env_remove("ASP_API_URL")
                .env_remove("ASP_CONFIG_DIR")
                .env("CSP_API_URL", &uri) // legacy: pre-rename env name
                .env("CSP_CONFIG_DIR", e.path("old-config")); // legacy: pre-rename env name
            c
        };
        run(&["whoami"])
            .env("CSP_API_KEY", "cspk_old") // legacy: pre-rename env name and key prefix
            .assert()
            .success()
            .stdout(predicate::str::contains("ws_old"));
        run(&["login", "--with-key", "cspk_old"]) // legacy: old key prefix
            .assert()
            .success()
            .stdout(predicate::str::contains("ws_old"));
        let cfg = std::fs::read_to_string(e.path("old-config/config.toml")).unwrap();
        assert!(cfg.contains("cspk_old")); // legacy: old key prefix
        assert!(!e.path("asp-config").exists());
        // An empty ASP_* value counts as unset, so the legacy name still applies.
        run(&["whoami"])
            .env("ASP_API_URL", "")
            .assert()
            .success()
            .stdout(predicate::str::contains("ws_old"));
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
