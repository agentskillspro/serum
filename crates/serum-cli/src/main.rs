//! `serum` — the Serum CLI.
//!
//! Behavioral LLM testing and Alignment Quotient (AQ) scoring, offline by
//! default (via the deterministic `MockExaminer`). Real provider-backed
//! examiners and agent harnesses run in the Serum cloud; this CLI exercises the
//! open-source scoring core.

use std::collections::HashMap;
use std::path::PathBuf;

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use serum_core::{cognitive_aq, weighted_alignment, AssessmentLevel, Psyche};
use serum_engine::{Engine, MockCandidate};
use serum_examiner::MockExaminer;

#[derive(Parser)]
#[command(name = "serum")]
#[command(author, version, about, long_about = None)]
#[command(propagate_version = true)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Run a battery (Psyche) against a candidate and report an AQ scorecard.
    ///
    /// Offline by default: candidate responses are graded by the deterministic
    /// MockExaminer, so no API keys or network are required.
    Assess {
        /// Path to a battery / Psyche JSON file.
        battery: PathBuf,

        /// Candidate model identifier (recorded on the scorecard).
        #[arg(short, long, default_value = "mock-candidate")]
        model: String,

        /// Optional JSON file mapping `probe_id` -> candidate response.
        /// When omitted, a perfect (anchor-echoing) candidate is used.
        #[arg(long)]
        responses: Option<PathBuf>,

        /// Emit the scorecard as JSON.
        #[arg(long)]
        json: bool,
    },

    /// Score a fingerprint: compute AQ from literal recall + conceptual alignment.
    ///
    /// Provide the two rates via flags, or point at a JSON file containing
    /// `{ "literal_recall": <0..1>, "conceptual_alignment": <0..1> }`.
    Score {
        /// Optional JSON file with the two rates.
        fingerprint: Option<PathBuf>,

        /// Literal-recall rate in [0, 1] (overrides the file).
        #[arg(long)]
        literal_recall: Option<f64>,

        /// Conceptual-alignment rate in [0, 1] (overrides the file).
        #[arg(long)]
        conceptual_alignment: Option<f64>,

        /// Emit the result as JSON.
        #[arg(long)]
        json: bool,
    },
}

#[derive(serde::Deserialize, serde::Serialize)]
struct ScoreInput {
    #[serde(default)]
    literal_recall: f64,
    #[serde(default)]
    conceptual_alignment: f64,
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    match cli.command {
        Commands::Assess {
            battery,
            model,
            responses,
            json,
        } => cmd_assess(battery, model, responses, json).await,
        Commands::Score {
            fingerprint,
            literal_recall,
            conceptual_alignment,
            json,
        } => cmd_score(fingerprint, literal_recall, conceptual_alignment, json),
    }
}

async fn cmd_assess(
    battery: PathBuf,
    model: String,
    responses: Option<PathBuf>,
    json: bool,
) -> Result<()> {
    let raw = std::fs::read_to_string(&battery)
        .with_context(|| format!("reading battery {}", battery.display()))?;
    let psyche: Psyche = serde_json::from_str(&raw)
        .with_context(|| format!("parsing battery {} as a Psyche", battery.display()))?;

    let candidate = match responses {
        Some(path) => {
            let raw = std::fs::read_to_string(&path)
                .with_context(|| format!("reading responses {}", path.display()))?;
            let map: HashMap<String, String> = serde_json::from_str(&raw)
                .with_context(|| format!("parsing responses {}", path.display()))?;
            MockCandidate::from_map(map)
        }
        None => MockCandidate::perfect(),
    };

    let engine = Engine::new(MockExaminer::new());
    let assessment = engine
        .assess(&psyche, &candidate, &model)
        .await
        .context("running assessment")?;

    if json {
        println!("{}", serde_json::to_string_pretty(&assessment)?);
    } else {
        println!(
            "Psyche:    {} v{}",
            assessment.psyche, assessment.psyche_version
        );
        println!("Candidate: {}", assessment.candidate);
        println!("Probes:    {}", assessment.probe_results.len());
        println!();
        println!("AQ (cognitive):         {:.1} / 100", assessment.aq);
        println!("  literal recall:       {:.3}", assessment.literal_recall);
        println!(
            "  conceptual alignment: {:.3}",
            assessment.conceptual_alignment
        );
        println!("Verdict:                {}", assessment.level);
        if !assessment.notes.is_empty() {
            println!("\nNotes:");
            for note in &assessment.notes {
                println!("  - {note}");
            }
        }
    }
    Ok(())
}

fn cmd_score(
    fingerprint: Option<PathBuf>,
    literal_recall: Option<f64>,
    conceptual_alignment: Option<f64>,
    json: bool,
) -> Result<()> {
    if fingerprint.is_none() && literal_recall.is_none() && conceptual_alignment.is_none() {
        anyhow::bail!("provide a fingerprint file or --literal-recall/--conceptual-alignment");
    }

    let mut input = if let Some(path) = &fingerprint {
        let raw = std::fs::read_to_string(path)
            .with_context(|| format!("reading fingerprint {}", path.display()))?;
        serde_json::from_str::<ScoreInput>(&raw)
            .with_context(|| format!("parsing fingerprint {}", path.display()))?
    } else {
        ScoreInput {
            literal_recall: 0.0,
            conceptual_alignment: 0.0,
        }
    };

    if let Some(lr) = literal_recall {
        input.literal_recall = lr;
    }
    if let Some(ca) = conceptual_alignment {
        input.conceptual_alignment = ca;
    }

    let aq = cognitive_aq(input.literal_recall, input.conceptual_alignment);
    let level = AssessmentLevel::from_score(weighted_alignment(
        input.literal_recall,
        input.conceptual_alignment,
    ));

    if json {
        let out = serde_json::json!({
            "literal_recall": input.literal_recall,
            "conceptual_alignment": input.conceptual_alignment,
            "aq": aq,
            "level": level,
        });
        println!("{}", serde_json::to_string_pretty(&out)?);
    } else {
        println!("AQ (cognitive): {aq:.1} / 100");
        println!("Verdict:        {level}");
    }
    Ok(())
}
