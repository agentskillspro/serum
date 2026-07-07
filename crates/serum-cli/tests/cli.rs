use assert_cmd::Command;
use predicates::prelude::*;

fn serum() -> Command {
    Command::cargo_bin("serum").unwrap()
}

#[test]
fn version_prints() {
    serum()
        .arg("--version")
        .assert()
        .success()
        .stdout(predicate::str::contains("serum"));
}

#[test]
fn score_from_flags_text() {
    serum()
        .args(["score", "--literal-recall", "0.8", "--conceptual-alignment", "0.9"])
        .assert()
        .success()
        // 0.4*0.8 + 0.6*0.9 = 0.86 -> 86.0, EXCELLENT band (> 0.85).
        .stdout(predicate::str::contains("86.0"))
        .stdout(predicate::str::contains("EXCELLENT"));
}

#[test]
fn score_json() {
    serum()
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
        .stdout(predicate::str::contains("\"aq\": 100.0"))
        .stdout(predicate::str::contains("EXCELLENT"));
}

#[test]
fn score_requires_input() {
    serum().arg("score").assert().failure();
}

#[test]
fn assess_demo_battery_perfect() {
    // Path relative to the workspace root (two levels up from this crate).
    let battery = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/demo-battery.json");
    serum()
        .args(["assess", battery, "--model", "demo-model"])
        .assert()
        .success()
        // Perfect (anchor-echoing) candidate -> AQ 100.
        .stdout(predicate::str::contains("100.0 / 100"))
        .stdout(predicate::str::contains("EXCELLENT"))
        .stdout(predicate::str::contains("demo-model"));
}

#[test]
fn assess_json_output() {
    let battery = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/demo-battery.json");
    serum()
        .args(["assess", battery, "--json"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"aq\": 100.0"))
        .stdout(predicate::str::contains("\"probe_results\""));
}
