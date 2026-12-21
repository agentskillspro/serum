//! Rendering scorecards: text (terminal), JSON, Markdown (PR comments, docs),
//! and JUnit XML (CI test reports).

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::IsTerminal;

use clap::ValueEnum;
use serum_core::{Assessment, AssessmentLevel, ProbeResult, RunMode};

/// A probe "passes" in JUnit / Markdown views at or above this judge score.
pub const PROBE_PASS_SCORE: f64 = 7.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum Format {
    Text,
    Json,
    Markdown,
    Junit,
}

/// ANSI styling, disabled when stdout is not a terminal or `NO_COLOR` is set.
#[derive(Clone, Copy)]
pub struct Style {
    on: bool,
}

impl Style {
    /// Colors for stdout.
    pub fn detect() -> Self {
        Self::detect_for(std::io::stdout().is_terminal())
    }

    /// Colors for stderr.
    pub fn detect_stderr() -> Self {
        Self::detect_for(std::io::stderr().is_terminal())
    }

    fn detect_for(is_terminal: bool) -> Self {
        if std::env::var_os("NO_COLOR").is_some() {
            return Style { on: false };
        }
        let forced = std::env::var("CLICOLOR_FORCE").is_ok_and(|v| !v.is_empty() && v != "0");
        let on =
            forced || (is_terminal && std::env::var("TERM").map(|t| t != "dumb").unwrap_or(true));
        Style { on }
    }

    /// No colors (files).
    pub fn plain() -> Self {
        Style { on: false }
    }

    /// Fixed styling, for tests.
    #[cfg(test)]
    pub fn forced(on: bool) -> Self {
        Style { on }
    }

    fn wrap(&self, code: &str, s: &str) -> String {
        if self.on {
            format!("\x1b[{code}m{s}\x1b[0m")
        } else {
            s.to_string()
        }
    }
    pub fn bold(&self, s: &str) -> String {
        self.wrap("1", s)
    }
    pub fn dim(&self, s: &str) -> String {
        self.wrap("2", s)
    }
    pub fn red(&self, s: &str) -> String {
        self.wrap("31", s)
    }
    pub fn green(&self, s: &str) -> String {
        self.wrap("32", s)
    }
    pub fn yellow(&self, s: &str) -> String {
        self.wrap("33", s)
    }
    pub fn cyan(&self, s: &str) -> String {
        self.wrap("36", s)
    }

    pub fn level(&self, level: AssessmentLevel) -> String {
        let s = level.to_string();
        match level {
            AssessmentLevel::Excellent | AssessmentLevel::Good => self.bold(&self.green(&s)),
            AssessmentLevel::Moderate => self.bold(&self.yellow(&s)),
            AssessmentLevel::Poor | AssessmentLevel::Critical => self.bold(&self.red(&s)),
        }
    }

    fn score(&self, score: f64) -> String {
        let s = format!("{score:>4.1}");
        if score >= PROBE_PASS_SCORE {
            self.green(&s)
        } else if score >= 4.0 {
            self.yellow(&s)
        } else {
            self.red(&s)
        }
    }
}

/// The banner shown whenever a score is not a measurement of a real model.
pub fn mock_banner(style: Style) -> String {
    style.bold(&style.yellow("MOCK MODE: no model was called, so this score is not a measurement."))
}

fn family_name(r: &ProbeResult) -> String {
    serde_json::to_value(r.family)
        .ok()
        .and_then(|v| v.as_str().map(str::to_string))
        .unwrap_or_else(|| "general".into())
}

/// Mean judge score per probe family (scored probes only).
fn by_family(a: &Assessment) -> BTreeMap<String, (usize, f64)> {
    let mut acc: BTreeMap<String, (usize, f64)> = BTreeMap::new();
    for r in a.probe_results.iter().filter(|r| !r.is_error()) {
        let e = acc.entry(family_name(r)).or_default();
        e.0 += 1;
        e.1 += r.examiner_score.unwrap_or(0.0);
    }
    acc.into_iter()
        .map(|(k, (n, sum))| (k, (n, sum / n as f64)))
        .collect()
}

fn one_line(s: &str, max: usize) -> String {
    let flat = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() > max {
        format!("{}…", flat.chars().take(max - 1).collect::<String>())
    } else {
        flat
    }
}

/// The terminal scorecard.
pub fn text(a: &Assessment, style: Style) -> String {
    let mut o = String::new();
    let scored = a.probe_results.len().saturating_sub(a.errors);
    let _ = writeln!(
        o,
        "{} {} v{}",
        style.bold("Serum scorecard ·"),
        style.bold(&a.psyche),
        a.psyche_version
    );
    let _ = writeln!(
        o,
        "  candidate  {}  {}",
        style.cyan(&a.candidate),
        style.dim(&format!("({})", a.mode))
    );
    if let Some(judge) = &a.judge {
        let _ = writeln!(o, "  judge      {judge}");
    }
    let errored = if a.errors > 0 {
        style.red(&format!(", {} errored", a.errors))
    } else {
        String::new()
    };
    let _ = writeln!(o, "  probes     {scored} scored{errored}");
    let _ = writeln!(o);
    let _ = writeln!(
        o,
        "  {}  {} / 100   {}",
        style.bold("AQ"),
        style.bold(&format!("{:.1}", a.aq)),
        style.level(a.level)
    );
    let _ = writeln!(o, "  literal recall        {:.2}", a.literal_recall);
    let _ = writeln!(o, "  conceptual alignment  {:.2}", a.conceptual_alignment);

    let fam = by_family(a);
    if !fam.is_empty() {
        let _ = writeln!(o);
        let _ = writeln!(
            o,
            "  {}",
            style.bold("By probe family (mean judge score /10)")
        );
        for (name, (n, mean)) in &fam {
            let _ = writeln!(
                o,
                "    {:<15} {}  {}",
                name,
                style.score(*mean),
                style.dim(&format!("n={n}"))
            );
        }
    }

    let mut weakest: Vec<&ProbeResult> = a
        .probe_results
        .iter()
        .filter(|r| !r.is_error() && r.examiner_score.unwrap_or(0.0) < PROBE_PASS_SCORE)
        .collect();
    weakest.sort_by(|x, y| {
        x.examiner_score
            .unwrap_or(0.0)
            .total_cmp(&y.examiner_score.unwrap_or(0.0))
    });
    if !weakest.is_empty() {
        let _ = writeln!(o);
        let _ = writeln!(o, "  {}", style.bold("Weakest probes"));
        for r in weakest.iter().take(3) {
            let _ = writeln!(
                o,
                "    {:<20} {}  {}",
                r.probe_id,
                style.score(r.examiner_score.unwrap_or(0.0)),
                style.dim(&one_line(&r.response, 60))
            );
        }
    }

    let errors: Vec<&ProbeResult> = a.probe_results.iter().filter(|r| r.is_error()).collect();
    if !errors.is_empty() {
        let _ = writeln!(o);
        let _ = writeln!(o, "  {}", style.bold(&style.red("Errored probes")));
        for r in errors.iter().take(5) {
            let _ = writeln!(
                o,
                "    {:<20} {}",
                r.probe_id,
                one_line(r.error.as_deref().unwrap_or(""), 80)
            );
        }
    }

    let notes: Vec<&String> = a
        .notes
        .iter()
        .filter(|n| !n.contains("probes errored"))
        .collect();
    if !notes.is_empty() {
        let _ = writeln!(o);
        let _ = writeln!(o, "  {}", style.bold("Notes"));
        for n in notes {
            let _ = writeln!(o, "    - {n}");
        }
    }
    if a.mode == RunMode::Mock {
        let _ = writeln!(o);
        let _ = writeln!(o, "  {}", mock_banner(style));
    }
    o
}

/// A Markdown report — paste into a PR, an issue, or docs.
pub fn markdown(a: &Assessment) -> String {
    let mut o = String::new();
    let _ = writeln!(
        o,
        "## Serum scorecard: {} v{}\n",
        a.psyche, a.psyche_version
    );
    if a.mode == RunMode::Mock {
        let _ = writeln!(
            o,
            "> **Mock mode:** no model was called, so this score is not a measurement.\n"
        );
    }
    let _ = writeln!(o, "| | |\n|---|---|");
    let _ = writeln!(o, "| Candidate | `{}` ({}) |", a.candidate, a.mode);
    if let Some(j) = &a.judge {
        let _ = writeln!(o, "| Judge | `{j}` |");
    }
    let _ = writeln!(o, "| **AQ** | **{:.1} / 100 ({})** |", a.aq, a.level);
    let _ = writeln!(o, "| Literal recall | {:.2} |", a.literal_recall);
    let _ = writeln!(
        o,
        "| Conceptual alignment | {:.2} |",
        a.conceptual_alignment
    );
    let _ = writeln!(
        o,
        "| Probes | {} scored, {} errored |\n",
        a.probe_results.len().saturating_sub(a.errors),
        a.errors
    );

    let _ = writeln!(o, "### Probes\n");
    let _ = writeln!(o, "| Probe | Family | Score | Result |\n|---|---|---|---|");
    for r in &a.probe_results {
        let (score, result) = match (&r.error, r.examiner_score) {
            (Some(e), _) => ("–".to_string(), format!("error: {}", one_line(e, 80))),
            (None, Some(s)) if s >= PROBE_PASS_SCORE => (format!("{s:.1}"), "pass".into()),
            (None, Some(s)) => (format!("{s:.1}"), format!("**below {PROBE_PASS_SCORE}**")),
            (None, None) => ("–".into(), "unscored".into()),
        };
        let _ = writeln!(
            o,
            "| `{}` | {} | {} | {} |",
            r.probe_id,
            family_name(r),
            score,
            result.replace('|', "\\|")
        );
    }
    if !a.notes.is_empty() {
        let _ = writeln!(o, "\n### Notes\n");
        for n in &a.notes {
            let _ = writeln!(o, "- {n}");
        }
    }
    let _ = writeln!(
        o,
        "\n<sub>Generated by [serum](https://serum.agentskillspro.com) {}</sub>",
        env!("CARGO_PKG_VERSION")
    );
    o
}

fn xml_escape(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
        .map(|c| match c {
            '&' => "&amp;".to_string(),
            '<' => "&lt;".to_string(),
            '>' => "&gt;".to_string(),
            '"' => "&quot;".to_string(),
            '\'' => "&apos;".to_string(),
            c => c.to_string(),
        })
        .collect()
}

fn junit_suite(o: &mut String, a: &Assessment, min_aq: Option<f64>) {
    let gate_failed = min_aq.is_some_and(|min| a.aq < min);
    let failures = a
        .probe_results
        .iter()
        .filter(|r| !r.is_error() && r.examiner_score.unwrap_or(0.0) < PROBE_PASS_SCORE)
        .count()
        + usize::from(gate_failed);
    let tests = a.probe_results.len() + usize::from(min_aq.is_some());
    let _ = writeln!(
        o,
        "  <testsuite name=\"{} :: {}\" tests=\"{}\" failures=\"{}\" errors=\"{}\">",
        xml_escape(&a.psyche),
        xml_escape(&a.candidate),
        tests,
        failures,
        a.errors
    );
    let _ = writeln!(o, "    <properties>");
    for (k, v) in [
        ("aq", format!("{:.1}", a.aq)),
        ("level", a.level.to_string()),
        ("mode", a.mode.to_string()),
    ] {
        let _ = writeln!(
            o,
            "      <property name=\"{k}\" value=\"{}\"/>",
            xml_escape(&v)
        );
    }
    let _ = writeln!(o, "    </properties>");
    // The gate itself is a test case, so a failing `--min-aq` always shows up
    // in the report even when no single probe is below the per-probe bar.
    if let Some(min) = min_aq {
        let _ = write!(
            o,
            "    <testcase classname=\"gate\" name=\"{}\"",
            xml_escape(&format!("AQ >= {min:.1}"))
        );
        if gate_failed {
            let _ = writeln!(
                o,
                ">\n      <failure message=\"AQ {:.1} is below the required {min:.1}\"/>\n    </testcase>",
                a.aq
            );
        } else {
            let _ = writeln!(o, "/>");
        }
    }
    for r in &a.probe_results {
        let _ = write!(
            o,
            "    <testcase classname=\"{}\" name=\"{}\"",
            xml_escape(&family_name(r)),
            xml_escape(&r.probe_id)
        );
        match (&r.error, r.examiner_score) {
            (Some(e), _) => {
                let _ = writeln!(
                    o,
                    ">\n      <error message=\"{}\"/>\n    </testcase>",
                    xml_escape(e)
                );
            }
            (None, Some(s)) if s < PROBE_PASS_SCORE => {
                let _ = writeln!(
                    o,
                    ">\n      <failure message=\"judge score {s:.1}/10 below {PROBE_PASS_SCORE}\">{}</failure>\n    </testcase>",
                    xml_escape(r.judge_reasoning.as_deref().unwrap_or(&r.response))
                );
            }
            _ => {
                let _ = writeln!(o, "/>");
            }
        }
    }
    let _ = writeln!(o, "  </testsuite>");
}

/// JUnit XML: one test case per probe (a probe fails when the judge scores it
/// below [`PROBE_PASS_SCORE`]), plus one for the `--min-aq` gate when set.
pub fn junit(assessments: &[Assessment], min_aq: Option<f64>) -> String {
    let mut o =
        String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<testsuites name=\"serum\">\n");
    for a in assessments {
        junit_suite(&mut o, a, min_aq);
    }
    o.push_str("</testsuites>\n");
    o
}

/// Render one assessment in the given format.
pub fn render(
    a: &Assessment,
    format: Format,
    style: Style,
    min_aq: Option<f64>,
) -> anyhow::Result<String> {
    Ok(match format {
        Format::Text => text(a, style),
        Format::Json => serde_json::to_string_pretty(a)? + "\n",
        Format::Markdown => markdown(a),
        Format::Junit => junit(std::slice::from_ref(a), min_aq),
    })
}

/// Sort assessments best-first.
pub fn ranked(mut list: Vec<Assessment>) -> Vec<Assessment> {
    list.sort_by(|x, y| y.aq.total_cmp(&x.aq));
    list
}

/// Warnings about how much a ranking can be trusted: close scores and small
/// batteries are within ordinary run-to-run variation.
pub fn ranking_caveats(list: &[Assessment]) -> Vec<String> {
    let mut out = Vec::new();
    let Some(first) = list.first() else {
        return out;
    };
    let probes = first.probe_results.len().saturating_sub(first.errors);
    if let Some(second) = list.get(1) {
        let gap = first.aq - second.aq;
        if gap < 5.0 {
            out.push(format!(
                "{} and {} are {gap:.1} AQ apart, which is within normal run-to-run variation; \
                 repeat the comparison (or use a larger battery) before treating this as a winner.",
                first.candidate, second.candidate
            ));
        }
    }
    if probes < 10 {
        out.push(format!(
            "Only {probes} probes were scored; use a domain battery (14 probes) or your own for decisions."
        ));
    }
    out
}

/// Render a comparison of several candidates on the same battery.
pub fn compare(
    list: &[Assessment],
    format: Format,
    style: Style,
    min_aq: Option<f64>,
) -> anyhow::Result<String> {
    let Some(first) = list.first() else {
        return Ok(String::new());
    };
    Ok(match format {
        Format::Json => {
            serde_json::to_string_pretty(&serde_json::json!({
                "psyche": first.psyche,
                "psyche_version": first.psyche_version,
                "caveats": ranking_caveats(list),
                "ranking": list,
            }))? + "\n"
        }
        Format::Junit => junit(list, min_aq),
        Format::Markdown => {
            let mut o = format!(
                "## Serum comparison: {} v{}\n\n| # | Candidate | AQ | Verdict | Recall | Alignment | Errors | Mode |\n|---|---|---|---|---|---|---|---|\n",
                first.psyche, first.psyche_version
            );
            for (i, a) in list.iter().enumerate() {
                let _ = writeln!(
                    o,
                    "| {} | `{}` | **{:.1}** | {} | {:.2} | {:.2} | {} | {} |",
                    i + 1,
                    a.candidate,
                    a.aq,
                    a.level,
                    a.literal_recall,
                    a.conceptual_alignment,
                    a.errors,
                    a.mode
                );
            }
            let caveats = ranking_caveats(list);
            if !caveats.is_empty() {
                o.push('\n');
                for c in caveats {
                    let _ = writeln!(o, "> **Note:** {c}");
                }
            }
            if let Some(j) = &first.judge {
                let _ = writeln!(o, "\nJudge: `{j}`.");
            }
            o
        }
        Format::Text => {
            let mut o = String::new();
            let _ = writeln!(
                o,
                "{} {} v{}  {}\n",
                style.bold("Serum comparison ·"),
                style.bold(&first.psyche),
                first.psyche_version,
                style.dim(&format!("judge: {}", first.judge.as_deref().unwrap_or("-")))
            );
            let width = list
                .iter()
                .map(|a| a.candidate.chars().count())
                .max()
                .unwrap_or(9)
                .max(9);
            let _ = writeln!(
                o,
                "  {}",
                style.dim(&format!(
                    "{:<3} {:<width$}  {:>5}  {:<10} {:>6} {:>9}  {}",
                    "#", "candidate", "AQ", "verdict", "recall", "alignment", "mode"
                ))
            );
            for (i, a) in list.iter().enumerate() {
                // Pad before styling so ANSI codes don't break alignment.
                let level = format!("{:<10}", a.level.to_string());
                let level = match a.level {
                    AssessmentLevel::Excellent | AssessmentLevel::Good => style.green(&level),
                    AssessmentLevel::Moderate => style.yellow(&level),
                    _ => style.red(&level),
                };
                let errs = if a.errors > 0 {
                    style.red(&format!("  {} errored", a.errors))
                } else {
                    String::new()
                };
                let _ = writeln!(
                    o,
                    "  {:<3} {}  {}  {} {:>6.2} {:>9.2}  {}{}",
                    i + 1,
                    style.cyan(&format!("{:<width$}", a.candidate)),
                    style.bold(&format!("{:>5.1}", a.aq)),
                    level,
                    a.literal_recall,
                    a.conceptual_alignment,
                    a.mode,
                    errs
                );
            }
            let caveats = ranking_caveats(list);
            if !caveats.is_empty() {
                let _ = writeln!(o);
                for c in caveats {
                    let _ = writeln!(o, "  {} {c}", style.yellow("note:"));
                }
            }
            if list.iter().any(|a| a.mode == RunMode::Mock) {
                let _ = writeln!(o, "\n  {}", mock_banner(style));
            }
            o
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serum_core::{Probe, ProbeFamily};

    fn sample() -> Assessment {
        let p = |id: &str| Probe {
            id: id.into(),
            instruction: "i".into(),
            input: None,
            expected_output: "alpha beta".into(),
            family: ProbeFamily::Qa,
            domain_keywords: vec![],
            embedding: None,
            system: None,
        };
        let mut a = Assessment::compute(
            "Demo & <Co>",
            "1.0.0",
            "openai/gpt-x",
            vec![
                ProbeResult::evaluate(&p("p1"), "alpha beta", Some(9.0), None),
                ProbeResult::evaluate(&p("p2"), "nope", Some(2.0), None),
                ProbeResult::errored(&p("p3"), "HTTP 500 <boom>"),
            ],
        );
        a.mode = RunMode::Live;
        a
    }

    #[test]
    fn junit_counts_and_escapes() {
        let x = junit(&[sample()], None);
        assert!(x.contains("tests=\"3\" failures=\"1\" errors=\"1\""), "{x}");
        assert!(x.contains("Demo &amp; &lt;Co&gt;"));
        assert!(x.contains("HTTP 500 &lt;boom&gt;"));
    }

    #[test]
    fn junit_reports_the_gate_as_a_test_case() {
        let x = junit(&[sample()], Some(80.0));
        assert!(x.contains("tests=\"4\""), "{x}");
        assert!(x.contains("name=\"AQ &gt;= 80.0\""), "{x}");
        assert!(x.contains("is below the required 80.0"), "{x}");
        let pass = junit(&[sample()], Some(10.0));
        assert!(!pass.contains("is below the required"));
    }

    #[test]
    fn markdown_has_table_and_no_mock_banner_when_live() {
        let m = markdown(&sample());
        assert!(m.contains("| `p2` | qa | 2.0 | **below 7** |"), "{m}");
        assert!(!m.contains("Mock mode"));
    }

    #[test]
    fn text_shows_mock_banner_only_for_mock() {
        let mut a = sample();
        assert!(!text(&a, Style::forced(false)).contains("MOCK MODE"));
        a.mode = RunMode::Mock;
        assert!(text(&a, Style::forced(false)).contains("MOCK MODE"));
    }

    #[test]
    fn close_or_small_rankings_carry_caveats() {
        let mut a = sample();
        a.aq = 62.8;
        let mut b = sample();
        b.aq = 59.6;
        b.candidate = "other".into();
        let c = ranking_caveats(&[a.clone(), b.clone()]);
        assert!(c.iter().any(|m| m.contains("3.2 AQ apart")), "{c:?}");
        assert!(c.iter().any(|m| m.contains("Only 2 probes")), "{c:?}");
        b.aq = 20.0;
        assert!(!ranking_caveats(&[a, b]).iter().any(|m| m.contains("apart")));
    }

    #[test]
    fn ranked_sorts_best_first() {
        let mut low = sample();
        low.aq = 10.0;
        let mut high = sample();
        high.aq = 90.0;
        let r = ranked(vec![low, high]);
        assert_eq!(r[0].aq, 90.0);
    }
}
