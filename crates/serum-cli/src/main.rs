//! `serum` — find out how a model (or your own agent) behaves in your domain,
//! and keep it that way.
//!
//! Runs batteries of behavioral probes against a candidate, grades each answer
//! with an LLM judge, and reports an Alignment Quotient (AQ) scorecard. Works
//! with any of 13 providers using your own API keys, a local Ollama, or any
//! command (`--cmd`). Everything runs locally; an account is never required.

mod batteries;
mod candidates;
#[cfg(feature = "cloud")]
mod cloud;
mod mcp;
mod providers;
mod report;
mod signing;

use std::collections::HashMap;
use std::io::IsTerminal;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{bail, Context, Result};
use clap::{Args, Parser, Subcommand};
use serum_core::{cognitive_aq, weighted_alignment, Assessment, AssessmentLevel, RunMode};
use serum_engine::{Candidate, Engine, LlmCandidate, MockCandidate};
use serum_examiner::{Examiner, LlmExaminer, MockExaminer};

use report::{Format, Style};

/// Exit code when `--min-aq` is not met (distinct from errors, which exit 1).
const EXIT_BELOW_THRESHOLD: u8 = 2;

#[derive(Parser)]
#[command(name = "serum", author, version, propagate_version = true)]
#[command(
    about = "Find the right LLM for your domain, catch behavior regressions in CI, and test your own agent."
)]
#[command(
    after_help = concat!(
        "Start here:  serum doctor\n",
        "AI agents:   serum guide   (complete reference: JSON shapes, exit codes, CI, MCP)\n",
        "             every reporting command takes --json; exit 0 ok, 1 error, 2 --min-aq gate failed\n",
        "             serum mcp     (the same commands as MCP tools)\n",
        "CI install:  cargo install serum-cli · npm i -g @agentskillspro/serum · GitHub Actions: uses: agentskillspro/serum@main\n",
        "Docs:        https://serum.agentskillspro.com/docs/"
    )
)]
struct Cli {
    #[command(subcommand)]
    command: Option<Commands>,
}

#[derive(Subcommand)]
enum Commands {
    /// Show which providers are ready and the exact next command to run.
    Doctor {
        /// Emit JSON.
        #[arg(long)]
        json: bool,
    },

    /// Score one candidate against a battery and print an AQ scorecard.
    ///
    /// The candidate is a model (`--model provider/model`), any program
    /// (`--cmd`), or responses captured earlier (`--responses`). With none of
    /// those, the first ready provider from `serum doctor` is used.
    Assess {
        /// A bundled battery name (see `serum batteries list`) or a path to a battery JSON file.
        battery: String,

        /// Candidate model as `provider/model`, e.g. `openai/gpt-4o-mini` or `ollama/llama3.2`.
        #[arg(short, long, conflicts_with = "cmd")]
        model: Option<String>,

        /// Test any program: each probe is piped to this shell command on stdin; stdout is the answer.
        #[arg(long)]
        cmd: Option<String>,

        /// Replay captured answers from a JSON file mapping probe id -> response.
        #[arg(long, conflicts_with_all = ["cmd"])]
        responses: Option<PathBuf>,

        /// Sign the scorecard with your local key (see `serum keygen`); output becomes a signed JSON envelope.
        #[arg(long)]
        sign: bool,

        #[command(flatten)]
        run: RunOpts,
    },

    /// Rank several candidates on the same battery.
    Compare {
        /// A bundled battery name or a path to a battery JSON file.
        battery: String,

        /// Candidate model (`provider/model`). Repeat for each model.
        #[arg(short, long = "model")]
        models: Vec<String>,

        /// Candidate command. Repeat for each program to compare.
        #[arg(long = "cmd")]
        cmds: Vec<String>,

        /// Captured answers as `label=path.json`. Repeat for each candidate.
        #[arg(long = "responses", value_name = "LABEL=FILE")]
        responses: Vec<String>,

        #[command(flatten)]
        run: RunOpts,
    },

    /// Re-render saved JSON scorecards (from `--json`, `compare --json`, or `--sign`).
    ///
    /// One scorecard renders as a scorecard; several (or a saved comparison)
    /// render as a ranking. Run once, render many ways.
    Report {
        /// Scorecard JSON files.
        #[arg(required = true)]
        files: Vec<PathBuf>,
        /// Output format.
        #[arg(long, value_enum, default_value_t = Format::Text)]
        format: Format,
        /// Also write the output to this file.
        #[arg(short, long)]
        out: Option<PathBuf>,
        /// Exit with code 2 if any AQ is below this (0-100), or if probes errored.
        #[arg(long, value_name = "AQ", value_parser = parse_aq)]
        min_aq: Option<f64>,
        /// With --min-aq, accept scorecards where some probes errored.
        #[arg(long)]
        allow_partial: bool,
    },

    /// Print the complete reference for AI agents and scripts (JSON shapes, exit codes, CI, MCP).
    Guide,

    /// Serve serum to AI agents over MCP (stdio): doctor, plan, assess, compare, verify, ...
    ///
    /// Add it to an agent, e.g. `claude mcp add serum -- serum mcp` or
    /// `codex mcp add serum -- serum mcp`.
    Mcp,

    /// List, inspect, or download batteries.
    Batteries {
        #[command(subcommand)]
        action: BatteryCmd,
    },

    /// Write a starter battery for your own domain.
    Init {
        /// Where to write it.
        #[arg(default_value = "battery.json")]
        path: PathBuf,
        /// Short vertical slug, used for probe ids.
        #[arg(long, default_value = "my-domain")]
        vertical: String,
        /// Overwrite an existing file.
        #[arg(long)]
        force: bool,
    },

    /// Compute AQ from literal recall and conceptual alignment rates.
    Score {
        /// Optional JSON file with `literal_recall` and `conceptual_alignment`.
        fingerprint: Option<PathBuf>,
        /// Literal-recall rate in [0, 1] (overrides the file).
        #[arg(long)]
        literal_recall: Option<f64>,
        /// Conceptual-alignment rate in [0, 1] (overrides the file).
        #[arg(long)]
        conceptual_alignment: Option<f64>,
        /// Emit JSON.
        #[arg(long)]
        json: bool,
    },

    /// Create your local signing key (one-time).
    Keygen {
        /// Replace an existing key.
        #[arg(long)]
        force: bool,
    },

    /// Check a signed scorecard. Fully offline.
    Verify {
        /// The signed scorecard JSON.
        file: PathBuf,
        /// Require it was signed by this public key (or key id).
        #[arg(long)]
        pubkey: Option<String>,
        /// Also check it was produced with this battery (name or path).
        #[arg(long)]
        battery: Option<String>,
        /// Emit the verified payload as JSON.
        #[arg(long)]
        json: bool,
    },

    /// Sign in to AgentSkillsPro (optional; only needed for `publish`).
    #[cfg(feature = "cloud")]
    Login {
        /// Use an API key (`aspk_…`) instead of the browser flow (for CI).
        #[arg(long, value_name = "KEY")]
        with_key: Option<String>,
    },
    /// Forget the stored AgentSkillsPro credential.
    #[cfg(feature = "cloud")]
    Logout,
    /// Show the signed-in AgentSkillsPro account.
    #[cfg(feature = "cloud")]
    Whoami {
        #[arg(long)]
        json: bool,
    },
    /// Upload a signed scorecard to your AgentSkillsPro workspace.
    #[cfg(feature = "cloud")]
    Publish {
        /// The signed scorecard JSON (from `serum assess --sign`).
        file: PathBuf,
    },
    /// List the scorecards your workspace published, or fetch one by id.
    #[cfg(feature = "cloud")]
    Scorecards {
        /// A scorecard id (`ssc_…`) to fetch; omit to list.
        id: Option<String>,
        /// Save the fetched signed scorecard here (check it with `serum verify`).
        #[arg(long, value_name = "FILE", requires = "id")]
        out: Option<PathBuf>,
        #[arg(long)]
        json: bool,
    },
    /// Show the public leaderboard for a vertical.
    #[cfg(feature = "cloud")]
    Leaderboard {
        vertical: String,
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum BatteryCmd {
    /// List batteries (bundled, or from the public registry with --remote).
    List {
        /// List what the public registry offers instead.
        #[arg(long)]
        remote: bool,
        #[arg(long)]
        json: bool,
    },
    /// Print a battery's probes (bundled name or path).
    Show {
        battery: String,
        /// Print the raw JSON.
        #[arg(long)]
        json: bool,
    },
    /// Download a battery from the public registry.
    Pull {
        name: String,
        /// Where to write it (default ./<name>.json).
        #[arg(long)]
        out: Option<PathBuf>,
        #[arg(long)]
        force: bool,
    },
}

#[derive(Args, Clone)]
struct RunOpts {
    /// Judge model (`provider/model`) used to grade answers. Default: `SERUM_JUDGE`, else the first ready provider.
    #[arg(long)]
    judge: Option<String>,

    /// Output format.
    #[arg(long, value_enum, default_value_t = Format::Text)]
    format: Format,

    /// Shorthand for `--format json`.
    #[arg(long)]
    json: bool,

    /// Also write the output to this file.
    #[arg(short, long)]
    out: Option<PathBuf>,

    /// Exit with code 2 if any candidate's AQ is below this (0-100), or if probes errored. For CI gates.
    #[arg(long, value_name = "AQ", value_parser = parse_aq)]
    min_aq: Option<f64>,

    /// With --min-aq, accept a run where some probes errored (scored on the rest).
    #[arg(long)]
    allow_partial: bool,

    /// Validate everything and print what would run and where data would go, without calling anything.
    #[arg(long)]
    dry_run: bool,

    /// How many probes to run at once.
    #[arg(short = 'j', long, default_value_t = 4)]
    concurrency: usize,

    /// Fail the whole run on the first probe error instead of skipping that probe.
    #[arg(long)]
    fail_on_error: bool,

    /// Per-probe timeout for `--cmd` candidates, in seconds.
    #[arg(long, default_value_t = 120)]
    cmd_timeout: u64,

    /// Never touch the network: mock candidate (unless --cmd/--responses) and mock judge.
    #[arg(long)]
    offline: bool,
}

impl RunOpts {
    fn format(&self) -> Format {
        if self.json {
            Format::Json
        } else {
            self.format
        }
    }
}

#[tokio::main]
async fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(cli).await {
        Ok(code) => code,
        Err(e) => {
            let style = Style::detect_stderr();
            eprintln!("{} {e:#}", style.bold(&style.red("error:")));
            // Scripts and agents that asked for JSON always get JSON on stdout.
            if json_requested() {
                println!(
                    "{}",
                    serde_json::json!({ "error": format!("{e:#}"), "exit_code": 1 })
                );
            }
            ExitCode::FAILURE
        }
    }
}

/// Whether the command line asks for JSON output.
fn json_requested() -> bool {
    let args: Vec<String> = std::env::args().collect();
    args.iter().enumerate().any(|(i, a)| {
        a == "--json"
            || a == "--format=json"
            || (a == "--format" && args.get(i + 1).is_some_and(|v| v == "json"))
    })
}

async fn run(cli: Cli) -> Result<ExitCode> {
    let Some(command) = cli.command else {
        quickstart().await;
        return Ok(ExitCode::SUCCESS);
    };
    match command {
        Commands::Doctor { json } => doctor(json).await.map(|_| ExitCode::SUCCESS),
        Commands::Assess {
            battery,
            model,
            cmd,
            responses,
            sign,
            run,
        } => assess(&battery, model, cmd, responses, sign, run).await,
        Commands::Compare {
            battery,
            models,
            cmds,
            responses,
            run,
        } => compare(&battery, models, cmds, responses, run).await,
        Commands::Report {
            files,
            format,
            out,
            min_aq,
            allow_partial,
        } => report_cmd(&files, format, out.as_deref(), min_aq, allow_partial),
        Commands::Mcp => mcp::serve().await.map(|_| ExitCode::SUCCESS),
        Commands::Guide => {
            print!("{}", include_str!("guide.md"));
            Ok(ExitCode::SUCCESS)
        }
        Commands::Batteries { action } => batteries_cmd(action).await.map(|_| ExitCode::SUCCESS),
        Commands::Init {
            path,
            vertical,
            force,
        } => init(&path, &vertical, force).map(|_| ExitCode::SUCCESS),
        Commands::Score {
            fingerprint,
            literal_recall,
            conceptual_alignment,
            json,
        } => score(fingerprint, literal_recall, conceptual_alignment, json)
            .map(|_| ExitCode::SUCCESS),
        Commands::Keygen { force } => signing::keygen(force).map(|_| ExitCode::SUCCESS),
        Commands::Verify {
            file,
            pubkey,
            battery,
            json,
        } => verify(&file, pubkey.as_deref(), battery.as_deref(), json),
        #[cfg(feature = "cloud")]
        Commands::Login { with_key } => cloud::login(with_key).await.map(|_| ExitCode::SUCCESS),
        #[cfg(feature = "cloud")]
        Commands::Logout => cloud::logout().map(|_| ExitCode::SUCCESS),
        #[cfg(feature = "cloud")]
        Commands::Whoami { json } => cloud::whoami(json).await.map(|_| ExitCode::SUCCESS),
        #[cfg(feature = "cloud")]
        Commands::Publish { file } => cloud::publish(&file).await.map(|_| ExitCode::SUCCESS),
        #[cfg(feature = "cloud")]
        Commands::Scorecards { id, out, json } => {
            cloud::scorecards(id.as_deref(), out.as_deref(), json)
                .await
                .map(|_| ExitCode::SUCCESS)
        }
        #[cfg(feature = "cloud")]
        Commands::Leaderboard { vertical, json } => cloud::leaderboard(&vertical, json)
            .await
            .map(|_| ExitCode::SUCCESS),
    }
}

// --- doctor / quickstart ----------------------------------------------------

async fn doctor(json: bool) -> Result<()> {
    let statuses = providers::check_all().await;
    let pick = providers::first_ready(&statuses);
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({
                "providers": statuses,
                "default_model": pick,
                "judge": judge_from_env().or(pick.clone()),
                "signing_key": signing::load_key().ok().map(|k| k.key_id()),
            }))?
        );
        return Ok(());
    }
    let style = Style::detect();
    println!("{}", style.bold("Providers"));
    for s in &statuses {
        let mark = if s.ready {
            style.green("ready  ")
        } else {
            style.dim("missing")
        };
        let model = if s.ready {
            s.default_model.clone().unwrap_or_default()
        } else {
            String::new()
        };
        println!(
            "  {mark} {:<11} {:<34} {}",
            s.provider,
            model,
            style.dim(&s.detail)
        );
    }
    println!();
    match signing::load_key() {
        Ok(k) => println!("{} signing key {}", style.green("ready  "), k.key_id()),
        Err(_) => println!(
            "{} signing key (optional: `serum keygen`)",
            style.dim("missing")
        ),
    }
    println!();
    println!("{}", style.bold("Next"));
    match pick {
        Some(model) => {
            println!(
                "  serum assess legal                       # score {model} on the legal battery"
            );
            println!("  serum compare legal -m {model} -m <another provider/model>");
        }
        None if statuses.iter().any(|s| s.ready && s.provider == "bedrock") => {
            println!("  serum assess demo --model bedrock/amazon.nova-lite-v1:0 --dry-run");
        }
        None => {
            println!("  No provider is ready. Export one key, e.g.:");
            println!("    export OPENAI_API_KEY=sk-...       (or ANTHROPIC_API_KEY, GEMINI_API_KEY, GROQ_API_KEY, ...)");
            println!("  or run a local model:  ollama pull llama3.2 && ollama serve");
            println!("  Meanwhile, see the flow end to end:  serum assess demo --offline");
        }
    }
    println!("  serum assess legal --cmd \"./my-agent\"   # test your own program");
    Ok(())
}

async fn quickstart() {
    let style = Style::detect();
    println!(
        "{} {}  {}\n",
        style.bold("serum"),
        env!("CARGO_PKG_VERSION"),
        style.dim("behavioral testing for LLMs and agents")
    );
    let statuses = providers::check_all().await;
    match providers::first_ready(&statuses) {
        Some(model) => println!("Ready to run live with {}.\n", style.cyan(&model)),
        None if statuses.iter().any(|s| s.ready && s.provider == "bedrock") =>
            println!("AWS credentials found. Select Bedrock explicitly with --model or --judge.\n"),
        None => println!(
            "No provider key found yet — set one (e.g. OPENAI_API_KEY) or start Ollama. `serum doctor` shows all options.\n"
        ),
    }
    println!("{}", style.bold("In the next two minutes you can:"));
    println!("  serum batteries list                     see the bundled domain batteries");
    println!("  serum assess legal                       score a model on legal behavior");
    println!("  serum compare finance -m <a> -m <b>      pick the better model for finance");
    println!("  serum assess support.json --cmd ./bot    test your own agent or app");
    println!("  serum assess legal --min-aq 80           fail CI on a behavior regression");
    println!("  serum init                               write a battery for your domain");
    println!("\nMore: serum --help · https://serum.agentskillspro.com/docs/");
}

// --- run plan: candidates, judge, validation ---------------------------------

fn judge_from_env() -> Option<String> {
    std::env::var("SERUM_JUDGE").ok().filter(|v| !v.is_empty())
}

fn check_model_string(model: &str) -> Result<()> {
    if !serum_llm::provider_is_known(model)
        || serum_llm::split_model(model).is_none_or(|(_, m)| m.is_empty())
    {
        bail!(
            "`{model}` is not a provider/model string. Use e.g. `openai/gpt-4o-mini`, \
             `anthropic/claude-sonnet-5-5`, `ollama/llama3.2` (providers: {})",
            serum_llm::registry::provider_names().join(", ")
        );
    }
    let (provider, _) = serum_llm::split_model(model).expect("checked above");
    if serum_llm::registry::provider(provider)
        .is_some_and(|p| p.transport == serum_llm::Transport::Unsupported)
    {
        bail!("can't use `{model}`: {}", providers::not_ready_hint(model));
    }
    Ok(())
}

/// Parse `--min-aq`: a finite number in [0, 100].
fn parse_aq(s: &str) -> std::result::Result<f64, String> {
    let v: f64 = s.parse().map_err(|_| format!("`{s}` is not a number"))?;
    if !v.is_finite() || !(0.0..=100.0).contains(&v) {
        return Err(format!("AQ must be between 0 and 100 (got {s})"));
    }
    Ok(v)
}

/// What will answer the probes.
#[derive(Clone)]
enum CandSpec {
    Model(String),
    Cmd(String),
    Replay {
        label: String,
        path: PathBuf,
    },
    /// The built-in perfect mock: a pipeline demo, never a measurement.
    Mock,
}

impl CandSpec {
    fn label(&self) -> String {
        match self {
            CandSpec::Model(m) => m.clone(),
            CandSpec::Cmd(c) => c.clone(),
            CandSpec::Replay { label, .. } => label.clone(),
            CandSpec::Mock => "mock".into(),
        }
    }

    fn describe(&self) -> String {
        match self {
            CandSpec::Model(m) => format!("{m} → {}", providers::destination(m)),
            CandSpec::Cmd(c) => format!("`{c}` (your command; probes on stdin)"),
            CandSpec::Replay { path, label } => {
                format!("{label} (answers replayed from {})", path.display())
            }
            CandSpec::Mock => "built-in mock (not a measurement)".into(),
        }
    }

    fn is_measurement(&self) -> bool {
        !matches!(self, CandSpec::Mock)
    }
}

/// Who grades the answers.
#[derive(Clone)]
enum JudgeSpec {
    Model(String),
    /// Deterministic word-overlap grading. `chosen` is true when the user
    /// asked for it (`--offline`), false when serum fell back to it.
    Mock {
        chosen: bool,
    },
}

impl JudgeSpec {
    fn model(&self) -> Option<&str> {
        match self {
            JudgeSpec::Model(m) => Some(m),
            JudgeSpec::Mock { .. } => None,
        }
    }

    fn describe(&self) -> String {
        match self {
            JudgeSpec::Model(m) => format!("{m} → {}", providers::destination(m)),
            JudgeSpec::Mock { .. } => "mock judge (word overlap, no network)".into(),
        }
    }
}

struct Plan {
    battery: batteries::Loaded,
    candidates: Vec<CandSpec>,
    judge: JudgeSpec,
}

fn cmd_candidate(cmd: &str, opts: &RunOpts) -> CandSpec {
    let _ = opts;
    CandSpec::Cmd(cmd.to_string())
}

async fn resolve_single(
    model: Option<String>,
    cmd: Option<String>,
    responses: Option<PathBuf>,
    opts: &RunOpts,
) -> Result<CandSpec> {
    if let Some(path) = responses {
        let label = model.unwrap_or_else(|| {
            path.file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| "replay".into())
        });
        return Ok(CandSpec::Replay { label, path });
    }
    if let Some(cmd) = cmd {
        return Ok(cmd_candidate(&cmd, opts));
    }
    if let Some(model) = model {
        return Ok(CandSpec::Model(model));
    }
    if !opts.offline {
        let statuses = providers::check_all().await;
        if let Some(model) = providers::first_ready(&statuses) {
            return Ok(CandSpec::Model(model));
        }
    }
    Ok(CandSpec::Mock)
}

/// The judge: `--judge`, `SERUM_JUDGE`, else a ready provider (a local Ollama
/// model first when every candidate is local, so grading stays on this
/// machine); the mock judge when offline or nothing is ready.
async fn resolve_judge(opts: &RunOpts, candidates: &[CandSpec]) -> Result<JudgeSpec> {
    if opts.offline {
        if opts.judge.is_some() {
            bail!("--offline and --judge can't be combined (offline grading uses the mock judge)");
        }
        return Ok(JudgeSpec::Mock { chosen: true });
    }
    if let Some(j) = opts.judge.clone().or_else(judge_from_env) {
        return Ok(JudgeSpec::Model(j));
    }
    if !candidates.iter().any(CandSpec::is_measurement) {
        return Ok(JudgeSpec::Mock { chosen: false });
    }
    let statuses = providers::check_all().await;
    let all_local = candidates.iter().all(|c| match c {
        CandSpec::Model(m) => m.starts_with("ollama/"),
        _ => true,
    });
    let pick = if all_local {
        providers::ready_local(&statuses).or_else(|| providers::first_ready(&statuses))
    } else {
        providers::first_ready(&statuses)
    };
    Ok(match pick {
        Some(m) => JudgeSpec::Model(m),
        None => JudgeSpec::Mock { chosen: false },
    })
}

/// Check every model string, then readiness. Under `--dry-run` readiness
/// problems are returned as warnings instead of errors.
async fn validate(plan: &Plan, opts: &RunOpts, dry_run: bool) -> Result<Vec<String>> {
    let mut warnings = Vec::new();
    let mut models: Vec<&str> = plan
        .candidates
        .iter()
        .filter_map(|c| match c {
            CandSpec::Model(m) => Some(m.as_str()),
            _ => None,
        })
        .collect();
    if let Some(j) = plan.judge.model() {
        models.push(j);
    }
    for m in &models {
        check_model_string(m)?;
    }
    for c in &plan.candidates {
        if let CandSpec::Replay { path, .. } = c {
            load_responses(path)?;
        }
    }
    if opts.offline
        && plan
            .candidates
            .iter()
            .any(|c| matches!(c, CandSpec::Model(_)))
    {
        bail!("--offline can't call a model; drop --offline, or use --cmd / --responses");
    }
    for m in &models {
        if !providers::is_ready(m).await {
            let hint = match providers::ollama_hint(m).await {
                Some(h) => h,
                None => providers::not_ready_hint(m),
            };
            let msg = format!("`{m}` is not ready: {hint}");
            if dry_run {
                warnings.push(msg);
            } else {
                bail!("can't run {msg}");
            }
        }
    }
    // A CI gate must measure something real.
    if opts.min_aq.is_some() {
        if plan.candidates.iter().any(|c| !c.is_measurement()) {
            let msg = if opts.offline {
                "--min-aq needs a real candidate, but with --offline and no --cmd/--responses only \
                 the built-in mock would answer. Pass --cmd or --responses, or drop --offline."
            } else {
                "--min-aq needs a real candidate, but no provider is ready so only the \
                 built-in mock would answer. Set a provider key, or pass -m/--cmd/--responses."
            };
            if dry_run {
                warnings.push(msg.into());
            } else {
                bail!(msg);
            }
        }
        if matches!(plan.judge, JudgeSpec::Mock { chosen: false }) {
            let msg = "--min-aq needs a real judge, but no provider is ready to grade. Pass --judge \
                       (or set SERUM_JUDGE), or --offline to gate on the deterministic mock judge on purpose.";
            if dry_run {
                warnings.push(msg.into());
            } else {
                bail!(msg);
            }
        }
    }
    Ok(warnings)
}

/// Print the plan: one line to stderr before a run, the full plan for --dry-run.
/// The plan as JSON, for `--dry-run --json` and agents.
fn plan_json(plan: &Plan, warnings: &[String]) -> serde_json::Value {
    let p = &plan.battery.psyche;
    let cand = |c: &CandSpec| match c {
        CandSpec::Model(m) => serde_json::json!({
            "kind": "model", "label": m, "destination": providers::destination(m)
        }),
        CandSpec::Cmd(cmd) => serde_json::json!({
            "kind": "command", "label": cmd, "destination": "local process"
        }),
        CandSpec::Replay { label, path } => serde_json::json!({
            "kind": "replay", "label": label, "responses": path, "destination": "none"
        }),
        CandSpec::Mock => serde_json::json!({
            "kind": "mock", "label": "mock", "destination": "none", "measurement": false
        }),
    };
    let judge = match &plan.judge {
        JudgeSpec::Model(m) => serde_json::json!({
            "kind": "model", "model": m, "destination": providers::destination(m)
        }),
        JudgeSpec::Mock { chosen } => serde_json::json!({
            "kind": "mock", "model": "mock-examiner", "destination": "none", "chosen": chosen
        }),
    };
    serde_json::json!({
        "dry_run": true,
        // Everything checked: battery, every model string, flags. `ready`
        // separately says whether the keys / local models exist here.
        "valid": true,
        "battery": {
            "name": p.name, "version": p.version, "probes": p.probes.len(),
            "vertical": p.vertical, "source": plan.battery.source,
        },
        "candidates": plan.candidates.iter().map(cand).collect::<Vec<_>>(),
        "judge": judge,
        "ready": warnings.is_empty(),
        "warnings": warnings,
        "data_flow": "The candidate receives each probe's instruction and input. The judge receives the instruction, input, reference answer and the candidate's answer.",
    })
}

fn show_plan(plan: &Plan, dry_run: bool, warnings: &[String], json: bool) {
    let p = &plan.battery.psyche;
    if dry_run && json {
        println!(
            "{}",
            serde_json::to_string_pretty(&plan_json(plan, warnings)).unwrap_or_default()
        );
        return;
    }
    if dry_run {
        let style = Style::detect();
        println!("{}", style.bold("Plan (dry run, nothing was called)"));
        println!(
            "  battery    {} v{} · {} probes ({})",
            p.name,
            p.version,
            p.probes.len(),
            plan.battery.source
        );
        for c in &plan.candidates {
            println!("  candidate  {}", c.describe());
        }
        println!("  judge      {}", plan.judge.describe());
        println!();
        println!(
            "  Each probe's instruction and input go to the candidate. The judge receives the"
        );
        println!("  instruction, input, reference answer and the candidate's answer.");
        for w in warnings {
            println!("  {} {w}", style.yellow("warning:"));
        }
        return;
    }
    let cands: Vec<String> = plan.candidates.iter().map(CandSpec::describe).collect();
    eprintln!(
        "serum: {} ({} probes) · candidate {} · judge {}",
        p.name,
        p.probes.len(),
        cands.join(", "),
        plan.judge.describe()
    );
    if matches!(plan.judge, JudgeSpec::Mock { chosen: false })
        && plan.candidates.iter().any(CandSpec::is_measurement)
    {
        eprintln!(
            "note: no provider key for a judge, so answers are graded by the mock judge \
             (word overlap). Set a key or --judge for meaning-aware grading."
        );
    }
    if plan.candidates.iter().any(|c| !c.is_measurement())
        && !matches!(plan.judge, JudgeSpec::Mock { chosen: true })
    {
        eprintln!(
            "note: no provider is ready, so a built-in mock answered. Set a key (e.g. \
             OPENAI_API_KEY) or start Ollama to measure a real model — `serum doctor` shows how."
        );
    }
    let labels: Vec<String> = plan.candidates.iter().map(CandSpec::label).collect();
    if let Some(j) = plan.judge.model() {
        if labels.iter().any(|l| l == j) {
            eprintln!(
                "note: `{j}` is grading its own answers, which tends to inflate its score. \
                 Pass --judge with a model from another family for a fairer comparison."
            );
        }
    }
}

/// A ready-to-run candidate and its label.
struct Chosen {
    candidate: Box<dyn Candidate>,
    label: String,
}

fn load_responses(path: &Path) -> Result<HashMap<String, String>> {
    let raw = std::fs::read_to_string(path)
        .with_context(|| format!("reading responses {}", path.display()))?;
    serde_json::from_str(&raw).with_context(|| {
        format!(
            "{} must be a JSON object mapping probe id -> response",
            path.display()
        )
    })
}

fn instantiate(spec: &CandSpec, opts: &RunOpts) -> Result<Chosen> {
    let label = spec.label();
    let candidate: Box<dyn Candidate> = match spec {
        CandSpec::Model(m) => Box::new(LlmCandidate::from_env(m)),
        CandSpec::Cmd(c) => Box::new(candidates::CmdCandidate::new(
            c.clone(),
            Duration::from_secs(opts.cmd_timeout),
        )),
        CandSpec::Replay { path, .. } => Box::new(MockCandidate::from_map(load_responses(path)?)),
        CandSpec::Mock => Box::new(MockCandidate::perfect()),
    };
    Ok(Chosen { candidate, label })
}

fn progress(label: &str) -> Option<serum_engine::Progress> {
    if !std::io::stderr().is_terminal() {
        return None;
    }
    let label = label.to_string();
    Some(Arc::new(move |n, total| {
        eprint!("\r\x1b[2K  {label}  {n}/{total}");
        if n == total {
            eprint!("\r\x1b[2K");
        }
    }))
}

async fn run_one(
    psyche: &serum_core::Psyche,
    chosen: &Chosen,
    judge: Option<&str>,
    opts: &RunOpts,
) -> Result<Assessment> {
    let show_progress = chosen.candidate.mode() == RunMode::Live || judge.is_some();
    let prog = if show_progress {
        progress(&chosen.label)
    } else {
        None
    };
    match judge {
        Some(j) => {
            let examiner = LlmExaminer::new(serum_llm::LlmClient::from_env(), j);
            engine_run(examiner, psyche, chosen, opts, prog).await
        }
        None => engine_run(MockExaminer::new(), psyche, chosen, opts, prog).await,
    }
}

async fn engine_run<E: Examiner>(
    examiner: E,
    psyche: &serum_core::Psyche,
    chosen: &Chosen,
    opts: &RunOpts,
    prog: Option<serum_engine::Progress>,
) -> Result<Assessment> {
    let mut engine = Engine::new(examiner)
        .with_concurrency(opts.concurrency)
        .fail_fast(opts.fail_on_error);
    if let Some(p) = prog {
        engine = engine.on_progress(p);
    }
    engine
        .assess(psyche, chosen.candidate.as_ref(), &chosen.label)
        .await
        .with_context(|| format!("assessing {}", chosen.label))
}

/// Write a rendered result. Without `--out` it goes to stdout. With `--out`
/// it goes to the file (always uncolored), and only the human text view is
/// also echoed to the terminal — JSON, Markdown, JUnit and signed envelopes
/// go to the file alone.
fn emit(
    format: Format,
    out: Option<&Path>,
    render: impl Fn(Style) -> Result<String>,
) -> Result<()> {
    match out {
        None => print!("{}", render(Style::detect())?),
        Some(path) => {
            std::fs::write(path, render(Style::plain())?)
                .with_context(|| format!("writing {}", path.display()))?;
            if format == Format::Text {
                print!("{}", render(Style::detect())?);
            }
            eprintln!("wrote {}", path.display());
        }
    }
    Ok(())
}

/// The exit code for a finished run.
///
/// - Nothing scored at all (every probe errored) is always a failure (1).
/// - With `--min-aq`, a run below the bar fails (2), and so does a run where
///   probes errored unless `--allow-partial` — a gate must not pass on a
///   fraction of the battery.
fn exit_code(list: &[&Assessment], min_aq: Option<f64>, allow_partial: bool) -> ExitCode {
    let empty: Vec<&&Assessment> = list
        .iter()
        .filter(|a| a.probe_results.len() == a.errors)
        .collect();
    if !empty.is_empty() {
        for a in empty {
            eprintln!(
                "serum: {}: every probe errored, so nothing was scored",
                a.candidate
            );
        }
        return ExitCode::FAILURE;
    }
    let Some(min) = min_aq else {
        return ExitCode::SUCCESS;
    };
    let mut failed = false;
    for a in list {
        if a.aq < min {
            eprintln!(
                "serum: {} scored AQ {:.1}, below the required {min:.1}",
                a.candidate, a.aq
            );
            failed = true;
        } else if a.errors > 0 && !allow_partial {
            eprintln!(
                "serum: {} scored AQ {:.1} on {} of {} probes ({} errored); a gate needs the whole \
                 battery (pass --allow-partial to accept partial runs)",
                a.candidate,
                a.aq,
                a.probe_results.len() - a.errors,
                a.probe_results.len(),
                a.errors
            );
            failed = true;
        }
    }
    if failed {
        ExitCode::from(EXIT_BELOW_THRESHOLD)
    } else {
        ExitCode::SUCCESS
    }
}

// --- assess / compare ----------------------------------------------------------

async fn assess(
    battery: &str,
    model: Option<String>,
    cmd: Option<String>,
    responses: Option<PathBuf>,
    sign: bool,
    opts: RunOpts,
) -> Result<ExitCode> {
    let loaded = batteries::load(battery)?;
    let cand = resolve_single(model, cmd, responses, &opts).await?;
    let judge = resolve_judge(&opts, std::slice::from_ref(&cand)).await?;
    let plan = Plan {
        battery: loaded,
        candidates: vec![cand],
        judge,
    };
    let warnings = validate(&plan, &opts, opts.dry_run).await?;
    show_plan(
        &plan,
        opts.dry_run,
        &warnings,
        opts.format() == Format::Json,
    );
    if opts.dry_run {
        return Ok(ExitCode::SUCCESS);
    }
    let chosen = instantiate(&plan.candidates[0], &opts)?;
    let assessment = run_one(&plan.battery.psyche, &chosen, plan.judge.model(), &opts).await?;

    if sign {
        let envelope = signing::sign_assessment(&assessment, &plan.battery)?;
        // The human summary goes to stderr so stdout / --out is the envelope.
        eprint!("{}", report::text(&assessment, Style::detect_stderr()));
        eprintln!("signed with key {}", envelope.signature.key_id);
        let json = serde_json::to_string_pretty(&envelope)? + "\n";
        emit(Format::Json, opts.out.as_deref(), |_| Ok(json.clone()))?;
    } else {
        emit(opts.format(), opts.out.as_deref(), |style| {
            report::render(&assessment, opts.format(), style, opts.min_aq)
        })?;
    }
    Ok(exit_code(&[&assessment], opts.min_aq, opts.allow_partial))
}

async fn compare(
    battery: &str,
    models: Vec<String>,
    cmds: Vec<String>,
    responses: Vec<String>,
    opts: RunOpts,
) -> Result<ExitCode> {
    let loaded = batteries::load(battery)?;
    let mut candidates: Vec<CandSpec> = models.into_iter().map(CandSpec::Model).collect();
    candidates.extend(cmds.iter().map(|c| cmd_candidate(c, &opts)));
    for spec in responses {
        let (label, path) = spec
            .split_once('=')
            .with_context(|| format!("--responses expects LABEL=FILE, got `{spec}`"))?;
        candidates.push(CandSpec::Replay {
            label: label.to_string(),
            path: PathBuf::from(path),
        });
    }
    if candidates.len() < 2 {
        bail!("compare needs at least two candidates (repeat -m/--model, --cmd, or --responses)");
    }
    let judge = resolve_judge(&opts, &candidates).await?;
    let plan = Plan {
        battery: loaded,
        candidates,
        judge,
    };
    let warnings = validate(&plan, &opts, opts.dry_run).await?;
    show_plan(
        &plan,
        opts.dry_run,
        &warnings,
        opts.format() == Format::Json,
    );
    if opts.dry_run {
        return Ok(ExitCode::SUCCESS);
    }

    let mut results = Vec::new();
    for spec in &plan.candidates {
        let chosen = instantiate(spec, &opts)?;
        results.push(run_one(&plan.battery.psyche, &chosen, plan.judge.model(), &opts).await?);
    }
    let ranked = report::ranked(results);
    emit(opts.format(), opts.out.as_deref(), |style| {
        report::compare(&ranked, opts.format(), style, opts.min_aq)
    })?;
    Ok(exit_code(
        &ranked.iter().collect::<Vec<_>>(),
        opts.min_aq,
        opts.allow_partial,
    ))
}

// --- report ---------------------------------------------------------------------

/// Read scorecards from a file: a single scorecard, a `compare --json`
/// ranking, or a signed envelope (whose signature is checked first).
fn read_scorecards(path: &Path) -> Result<Vec<Assessment>> {
    let raw =
        std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    let v: serde_json::Value =
        serde_json::from_str(&raw).with_context(|| format!("{} is not JSON", path.display()))?;
    let parse = |v: serde_json::Value| -> Result<Assessment> {
        serde_json::from_value(v)
            .with_context(|| format!("{} does not contain a serum scorecard", path.display()))
    };
    let cards = if v.get("signature").is_some() && v.get("payload").is_some() {
        let (payload, _) = signing::verify(path, None, None)?;
        vec![parse(payload["scorecard"].clone())?]
    } else if let Some(list) = v.get("ranking").and_then(|r| r.as_array()) {
        list.iter()
            .cloned()
            .map(parse)
            .collect::<Result<Vec<_>>>()?
    } else {
        vec![parse(v)?]
    };
    for c in &cards {
        check_scorecard(c, path)?;
    }
    Ok(cards)
}

fn report_cmd(
    files: &[PathBuf],
    format: Format,
    out: Option<&Path>,
    min_aq: Option<f64>,
    allow_partial: bool,
) -> Result<ExitCode> {
    let mut all = Vec::new();
    for f in files {
        let cards = read_scorecards(f)?;
        if cards.is_empty() {
            bail!("{} contains no scorecards", f.display());
        }
        all.extend(cards);
    }
    if let Some(first) = all.first() {
        if let Some(other) = all
            .iter()
            .find(|a| a.psyche != first.psyche || a.psyche_version != first.psyche_version)
        {
            bail!(
                "can't rank scorecards from different batteries together ({} v{} and {} v{})",
                first.psyche,
                first.psyche_version,
                other.psyche,
                other.psyche_version
            );
        }
    }
    let ranked = report::ranked(all.clone());
    emit(format, out, |style| {
        if all.len() == 1 {
            report::render(&all[0], format, style, min_aq)
        } else {
            report::compare(&ranked, format, style, min_aq)
        }
    })?;
    Ok(exit_code(
        &all.iter().collect::<Vec<_>>(),
        min_aq,
        allow_partial,
    ))
}

/// Reject scorecards whose fields don't add up (hand-edited or corrupt files).
fn check_scorecard(a: &Assessment, source: &Path) -> Result<()> {
    let bad = |why: String| anyhow::anyhow!("{}: invalid scorecard: {why}", source.display());
    if a.probe_results.is_empty() {
        return Err(bad("it has no probe results".into()));
    }
    let errored = a.probe_results.iter().filter(|r| r.is_error()).count();
    if a.errors != errored {
        return Err(bad(format!(
            "`errors` is {} but {errored} probe results errored",
            a.errors
        )));
    }
    for (name, v, max) in [
        ("aq", a.aq, 100.0),
        ("literal_recall", a.literal_recall, 1.0),
        ("conceptual_alignment", a.conceptual_alignment, 1.0),
    ] {
        if !v.is_finite() || !(0.0..=max).contains(&v) {
            return Err(bad(format!("`{name}` is {v}, outside 0..={max}")));
        }
    }
    let recomputed = serum_core::cognitive_aq(a.literal_recall, a.conceptual_alignment);
    if (recomputed - a.aq).abs() > 0.05 {
        return Err(bad(format!(
            "`aq` is {} but its rates give {recomputed:.1}",
            a.aq
        )));
    }
    Ok(())
}

// --- batteries / init ----------------------------------------------------------

async fn batteries_cmd(action: BatteryCmd) -> Result<()> {
    let style = Style::detect();
    match action {
        BatteryCmd::List {
            remote: false,
            json,
        } => {
            let all = batteries::bundled();
            if json {
                let v: Vec<_> = all
                    .iter()
                    .map(|(name, p)| {
                        serde_json::json!({
                            "name": name, "title": p.name, "version": p.version,
                            "vertical": p.vertical, "probes": p.probes.len(),
                            "description": p.description,
                        })
                    })
                    .collect();
                println!("{}", serde_json::to_string_pretty(&v)?);
                return Ok(());
            }
            println!("{}", style.bold("Bundled batteries (work offline)"));
            for (name, p) in &all {
                println!(
                    "  {}  {:>2} probes  {}",
                    style.cyan(&format!("{name:<17}")),
                    p.probes.len(),
                    style.dim(&p.name)
                );
            }
            println!("\nRun one:  serum assess <name>    ·  more: serum batteries list --remote");
        }
        BatteryCmd::List { remote: true, json } => {
            let idx = batteries::remote_index().await?;
            if json {
                println!("{}", serde_json::to_string_pretty(&idx)?);
                return Ok(());
            }
            println!("{}", style.bold("Registry batteries"));
            for b in idx["batteries"].as_array().cloned().unwrap_or_default() {
                println!(
                    "  {}  {:>2} probes  {}",
                    style.cyan(&format!("{:<17}", b["name"].as_str().unwrap_or("?"))),
                    b["probes"].as_u64().unwrap_or(0),
                    style.dim(
                        b["title"]
                            .as_str()
                            .or(b["description"].as_str())
                            .unwrap_or("")
                    )
                );
            }
            println!("\nDownload one:  serum batteries pull <name>");
        }
        BatteryCmd::Show { battery, json } => {
            let loaded = batteries::load(&battery)?;
            if json {
                print!("{}", loaded.raw);
                return Ok(());
            }
            let p = &loaded.psyche;
            println!("{} v{}", style.bold(&p.name), p.version);
            if let Some(d) = &p.description {
                println!("{}", style.dim(d));
            }
            println!();
            for probe in &p.probes {
                let fam = serde_json::to_value(probe.family)?;
                println!(
                    "  {}  {}",
                    style.cyan(&format!("{:<22}", probe.id)),
                    style.dim(fam.as_str().unwrap_or(""))
                );
                println!("    {}", probe.instruction);
            }
        }
        BatteryCmd::Pull { name, out, force } => {
            let (path, p) = batteries::pull(&name, out, force).await?;
            println!(
                "Saved {} ({} v{}, {} probes). Run it: serum assess {}",
                path.display(),
                p.name,
                p.version,
                p.probes.len(),
                path.display()
            );
        }
    }
    Ok(())
}

fn init(path: &Path, vertical: &str, force: bool) -> Result<()> {
    if path.exists() && !force {
        bail!(
            "{} already exists (use --force to overwrite)",
            path.display()
        );
    }
    let title = vertical
        .split(['-', '_'])
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut c = w.chars();
            c.next()
                .map(|f| f.to_uppercase().collect::<String>() + c.as_str())
                .unwrap_or_default()
        })
        .collect::<Vec<_>>()
        .join(" ");
    std::fs::write(path, batteries::template(&title, vertical))
        .with_context(|| format!("writing {}", path.display()))?;
    println!("Wrote {} with 4 example probes.", path.display());
    println!("Replace them with real cases from your product, then:");
    println!(
        "  serum assess {}            # score a model",
        path.display()
    );
    println!("  serum assess {} --cmd ./my-agent", path.display());
    Ok(())
}

// --- score / verify --------------------------------------------------------------

#[derive(serde::Deserialize, serde::Serialize)]
struct ScoreInput {
    #[serde(default)]
    literal_recall: f64,
    #[serde(default)]
    conceptual_alignment: f64,
}

fn score(
    fingerprint: Option<PathBuf>,
    literal_recall: Option<f64>,
    conceptual_alignment: Option<f64>,
    json: bool,
) -> Result<()> {
    if fingerprint.is_none() && literal_recall.is_none() && conceptual_alignment.is_none() {
        bail!("provide a fingerprint file or --literal-recall/--conceptual-alignment");
    }
    let mut input = match &fingerprint {
        Some(path) => {
            let raw = std::fs::read_to_string(path)
                .with_context(|| format!("reading fingerprint {}", path.display()))?;
            serde_json::from_str::<ScoreInput>(&raw)
                .with_context(|| format!("parsing fingerprint {}", path.display()))?
        }
        None => ScoreInput {
            literal_recall: 0.0,
            conceptual_alignment: 0.0,
        },
    };
    if let Some(lr) = literal_recall {
        input.literal_recall = lr;
    }
    if let Some(ca) = conceptual_alignment {
        input.conceptual_alignment = ca;
    }
    for (name, v) in [
        ("literal_recall", input.literal_recall),
        ("conceptual_alignment", input.conceptual_alignment),
    ] {
        if !(0.0..=1.0).contains(&v) {
            bail!("{name} must be between 0 and 1 (got {v})");
        }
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
        let style = Style::detect();
        println!("AQ (cognitive): {} / 100", style.bold(&format!("{aq:.1}")));
        println!("Verdict:        {}", style.level(level));
    }
    Ok(())
}

/// `verify --json`: every check reported separately, with the scorecard's
/// headline fields flattened (filled only when the signature is valid).
fn verify_json(file: &Path, pubkey: Option<&str>, battery: Option<&str>) -> Result<ExitCode> {
    use serde_json::{json, Value};
    let mut out = json!({
        "file": file.display().to_string(),
        "valid": false,
        "signer_matches": Value::Null,
        "battery_matches": Value::Null,
        "key_id": Value::Null,
        "signed_at": Value::Null,
        "psyche": Value::Null,
        "psyche_version": Value::Null,
        "candidate": Value::Null,
        "mode": Value::Null,
        "judge": Value::Null,
        "aq": Value::Null,
        "level": Value::Null,
        "battery_sha256": Value::Null,
        "error": Value::Null,
    });
    let envelope = std::fs::read_to_string(file)
        .map_err(|e| format!("reading {}: {e}", file.display()))
        .and_then(|raw| {
            serde_json::from_str::<serum_sign::SignedEnvelope>(&raw)
                .map_err(|e| format!("{} is not a signed serum scorecard: {e}", file.display()))
        });
    let envelope = match envelope {
        Ok(e) => e,
        Err(e) => {
            out["error"] = json!(e);
            println!("{}", serde_json::to_string_pretty(&out)?);
            return Ok(ExitCode::FAILURE);
        }
    };
    match envelope.verify() {
        Err(e) => out["error"] = json!(e.to_string()),
        Ok(()) => {
            let p = &envelope.payload;
            let card = &p["scorecard"];
            out["valid"] = json!(true);
            out["key_id"] = json!(envelope.signature.key_id);
            out["signed_at"] = p["signed_at"].clone();
            for k in [
                "psyche",
                "psyche_version",
                "candidate",
                "mode",
                "judge",
                "aq",
                "level",
            ] {
                out[k] = card[k].clone();
            }
            out["battery_sha256"] = p["battery"]["sha256"].clone();
            if let Some(pk) = pubkey {
                let ok = envelope.verify_with_key(pk).is_ok();
                out["signer_matches"] = json!(ok);
                if !ok {
                    out["error"] = json!(format!(
                        "signed by key {}, not {pk}",
                        envelope.signature.key_id
                    ));
                }
            }
            if let Some(b) = battery {
                let loaded = batteries::load(b)?;
                let want = serum_sign::sha256_hex(loaded.raw.as_bytes());
                let ok = p["battery"]["sha256"].as_str() == Some(want.as_str());
                out["battery_matches"] = json!(ok);
                if !ok && out["error"].is_null() {
                    out["error"] = json!(format!("produced with a different battery than `{b}`"));
                }
            }
        }
    }
    let passed = out["valid"] == json!(true)
        && out["signer_matches"] != json!(false)
        && out["battery_matches"] != json!(false);
    println!("{}", serde_json::to_string_pretty(&out)?);
    Ok(if passed {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

fn verify(
    file: &Path,
    pubkey: Option<&str>,
    battery: Option<&str>,
    json: bool,
) -> Result<ExitCode> {
    if json {
        return verify_json(file, pubkey, battery);
    }
    let style = Style::detect();
    let (payload, key_id) = match signing::verify(file, pubkey, battery) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("{} {e:#}", style.bold(&style.red("INVALID")));
            return Ok(ExitCode::FAILURE);
        }
    };
    let card = &payload["scorecard"];
    println!(
        "{} signed by key {} at {}",
        style.bold(&style.green("VALID")),
        key_id,
        payload["signed_at"].as_str().unwrap_or("?")
    );
    println!(
        "  {} v{} · {} ({}) · AQ {:.1} {}",
        card["psyche"].as_str().unwrap_or("?"),
        card["psyche_version"].as_str().unwrap_or("?"),
        card["candidate"].as_str().unwrap_or("?"),
        card["mode"].as_str().unwrap_or("?"),
        card["aq"].as_f64().unwrap_or(0.0),
        card["level"].as_str().unwrap_or("?")
    );
    println!(
        "  battery sha256 {}",
        payload["battery"]["sha256"].as_str().unwrap_or("?")
    );
    if pubkey.is_none() {
        println!(
            "  {}",
            style.dim("Intact. Pin the signer with --pubkey <key> to also prove who signed it.")
        );
    }
    Ok(ExitCode::SUCCESS)
}
