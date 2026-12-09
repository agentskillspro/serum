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
    after_help = "Start here:  serum doctor\nDocs:        https://serum.agentskillspro.com/docs/"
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
        /// Exit with code 2 if any AQ is below this.
        #[arg(long, value_name = "AQ")]
        min_aq: Option<f64>,
    },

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

    /// Exit with code 2 if any candidate's AQ is below this (0-100). For CI gates.
    #[arg(long, value_name = "AQ")]
    min_aq: Option<f64>,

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
            ExitCode::FAILURE
        }
    }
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
        } => report_cmd(&files, format, out.as_deref(), min_aq),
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

// --- candidate / judge selection ---------------------------------------------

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
    Ok(())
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

async fn live_model(model: &str, offline: bool) -> Result<Chosen> {
    check_model_string(model)?;
    if offline {
        bail!("--offline cannot call `{model}`; drop --offline or use --responses");
    }
    if !providers::is_ready(model).await {
        bail!("can't run `{model}`: {}", providers::not_ready_hint(model));
    }
    Ok(Chosen {
        candidate: Box::new(LlmCandidate::from_env(model)),
        label: model.to_string(),
    })
}

async fn choose_candidate(
    model: Option<String>,
    cmd: Option<String>,
    responses: Option<PathBuf>,
    opts: &RunOpts,
) -> Result<Chosen> {
    if let Some(path) = responses {
        let map = load_responses(&path)?;
        let label = model.unwrap_or_else(|| {
            path.file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| "replay".into())
        });
        return Ok(Chosen {
            candidate: Box::new(MockCandidate::from_map(map)),
            label,
        });
    }
    if let Some(cmd) = cmd {
        return Ok(Chosen {
            label: cmd.clone(),
            candidate: Box::new(candidates::CmdCandidate::new(
                cmd,
                Duration::from_secs(opts.cmd_timeout),
            )),
        });
    }
    if let Some(model) = model {
        return live_model(&model, opts.offline).await;
    }
    if !opts.offline {
        let statuses = providers::check_all().await;
        if let Some(model) = providers::first_ready(&statuses) {
            return live_model(&model, false).await;
        }
    }
    if !opts.offline {
        eprintln!(
            "note: no provider is ready, so a built-in mock answered. Set a key (e.g. \
             OPENAI_API_KEY) or start Ollama to measure a real model — `serum doctor` shows how."
        );
    }
    Ok(Chosen {
        candidate: Box::new(MockCandidate::perfect()),
        label: "mock".into(),
    })
}

/// The judge to grade with: `--judge`, `SERUM_JUDGE`, else the first ready
/// provider; the deterministic mock judge when offline or nothing is ready.
async fn choose_judge(opts: &RunOpts, any_real_candidate: bool) -> Result<Option<String>> {
    if opts.offline {
        if opts.judge.is_some() {
            bail!("--offline and --judge can't be combined (offline grading uses the mock judge)");
        }
        return Ok(None);
    }
    if let Some(j) = opts.judge.clone().or_else(judge_from_env) {
        check_model_string(&j)?;
        if !providers::is_ready(&j).await {
            bail!("can't use judge `{j}`: {}", providers::not_ready_hint(&j));
        }
        return Ok(Some(j));
    }
    if !any_real_candidate {
        return Ok(None);
    }
    let statuses = providers::check_all().await;
    let pick = providers::first_ready(&statuses);
    if pick.is_none() {
        eprintln!(
            "note: no provider key for a judge, so answers are graded by the mock judge \
             (word overlap). Set a key or --judge for meaning-aware grading."
        );
    }
    Ok(pick)
}

/// Self-grading inflates scores; say so when the judge is also a candidate.
fn warn_self_judging(judge: Option<&str>, candidates: &[&str]) {
    if let Some(j) = judge {
        if candidates.contains(&j) {
            eprintln!(
                "note: `{j}` is grading its own answers, which tends to inflate its score. \
                 Pass --judge with a model from another family for a fairer comparison."
            );
        }
    }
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

fn threshold_code(list: &[&Assessment], min_aq: Option<f64>) -> ExitCode {
    let Some(min) = min_aq else {
        return ExitCode::SUCCESS;
    };
    let failing: Vec<&&Assessment> = list.iter().filter(|a| a.aq < min).collect();
    if failing.is_empty() {
        return ExitCode::SUCCESS;
    }
    for a in failing {
        eprintln!(
            "serum: {} scored AQ {:.1}, below the required {min:.1}",
            a.candidate, a.aq
        );
    }
    ExitCode::from(EXIT_BELOW_THRESHOLD)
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
    let chosen = choose_candidate(model, cmd, responses, &opts).await?;
    let real = chosen.candidate.mode() != RunMode::Mock;
    let judge = choose_judge(&opts, real).await?;
    warn_self_judging(judge.as_deref(), &[chosen.label.as_str()]);
    let assessment = run_one(&loaded.psyche, &chosen, judge.as_deref(), &opts).await?;

    if sign {
        let envelope = signing::sign_assessment(&assessment, &loaded)?;
        // The human summary goes to stderr so stdout / --out is the envelope.
        eprint!("{}", report::text(&assessment, Style::detect_stderr()));
        eprintln!("signed with key {}", envelope.signature.key_id);
        let json = serde_json::to_string_pretty(&envelope)? + "\n";
        emit(Format::Json, opts.out.as_deref(), |_| Ok(json.clone()))?;
    } else {
        emit(opts.format(), opts.out.as_deref(), |style| {
            report::render(&assessment, opts.format(), style)
        })?;
    }
    Ok(threshold_code(&[&assessment], opts.min_aq))
}

async fn compare(
    battery: &str,
    models: Vec<String>,
    cmds: Vec<String>,
    responses: Vec<String>,
    opts: RunOpts,
) -> Result<ExitCode> {
    let loaded = batteries::load(battery)?;
    let mut chosen = Vec::new();
    for m in models {
        chosen.push(live_model(&m, opts.offline).await?);
    }
    for c in cmds {
        chosen.push(Chosen {
            label: c.clone(),
            candidate: Box::new(candidates::CmdCandidate::new(
                c,
                Duration::from_secs(opts.cmd_timeout),
            )),
        });
    }
    for spec in responses {
        let (label, path) = spec
            .split_once('=')
            .with_context(|| format!("--responses expects LABEL=FILE, got `{spec}`"))?;
        chosen.push(Chosen {
            label: label.to_string(),
            candidate: Box::new(MockCandidate::from_map(load_responses(Path::new(path))?)),
        });
    }
    if chosen.len() < 2 {
        bail!("compare needs at least two candidates (repeat -m/--model, --cmd, or --responses)");
    }
    let judge = choose_judge(&opts, true).await?;
    let labels: Vec<&str> = chosen.iter().map(|c| c.label.as_str()).collect();
    warn_self_judging(judge.as_deref(), &labels);

    let mut results = Vec::new();
    for c in &chosen {
        results.push(run_one(&loaded.psyche, c, judge.as_deref(), &opts).await?);
    }
    let ranked = report::ranked(results);
    emit(opts.format(), opts.out.as_deref(), |style| {
        report::compare(&ranked, opts.format(), style)
    })?;
    Ok(threshold_code(
        &ranked.iter().collect::<Vec<_>>(),
        opts.min_aq,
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
    if v.get("signature").is_some() && v.get("payload").is_some() {
        let (payload, _) = signing::verify(path, None, None)?;
        return Ok(vec![parse(payload["scorecard"].clone())?]);
    }
    if let Some(list) = v.get("ranking").and_then(|r| r.as_array()) {
        return list.iter().cloned().map(parse).collect();
    }
    Ok(vec![parse(v)?])
}

fn report_cmd(
    files: &[PathBuf],
    format: Format,
    out: Option<&Path>,
    min_aq: Option<f64>,
) -> Result<ExitCode> {
    let mut all = Vec::new();
    for f in files {
        all.extend(read_scorecards(f)?);
    }
    let ranked = report::ranked(all.clone());
    emit(format, out, |style| {
        if all.len() == 1 {
            report::render(&all[0], format, style)
        } else {
            report::compare(&ranked, format, style)
        }
    })?;
    Ok(threshold_code(&all.iter().collect::<Vec<_>>(), min_aq))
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

fn verify(
    file: &Path,
    pubkey: Option<&str>,
    battery: Option<&str>,
    json: bool,
) -> Result<ExitCode> {
    let style = Style::detect();
    let (payload, key_id) = match signing::verify(file, pubkey, battery) {
        Ok(v) => v,
        Err(e) => {
            if json {
                println!(
                    "{}",
                    serde_json::json!({ "valid": false, "error": format!("{e:#}") })
                );
            } else {
                eprintln!("{} {e:#}", style.bold(&style.red("INVALID")));
            }
            return Ok(ExitCode::FAILURE);
        }
    };
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({
                "valid": true, "key_id": key_id, "payload": payload,
            }))?
        );
        return Ok(ExitCode::SUCCESS);
    }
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
