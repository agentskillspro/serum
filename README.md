# Serum: know which LLM to ship for your domain, and keep it that way

[![CI](https://github.com/agentskillspro/serum/actions/workflows/ci.yml/badge.svg)](https://github.com/agentskillspro/serum/actions/workflows/ci.yml)
[![cargo install serum-cli](https://img.shields.io/badge/cargo%20install-serum--cli-e6772e.svg)](https://crates.io/crates/serum-cli)
[![npm @agentskillspro/serum](https://img.shields.io/badge/npm-%40agentskillspro%2Fserum-cb3837.svg)](https://www.npmjs.com/package/@agentskillspro/serum)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)

Serum is a command-line tool that tests how a model, or your own agent or app, **behaves**
in a specific domain such as legal, finance, medical, customer support, code review or data
extraction. It runs a battery of behavioral probes, has an LLM judge grade every answer, and
gives you one number to compare, gate and sign: the **Alignment Quotient (AQ)**, 0–100.

- **Runs on your machine** with your own provider keys or a local Ollama. No account, no
  dashboard. Probes go only to the model you test and the judge you pick (a local Ollama for
  both keeps everything on your machine), and `--dry-run` shows exactly where before anything runs.
- **14 providers** through one `provider/model` string, or **any program** with `--cmd`.
- **Six domain batteries built in**, plus `serum init` for your own.

![serum compare ranks three local models on the legal battery: granite4:1b-h first at AQ 61.7 (MODERATE), then granite4:350m-h at 44.6 and qwen2.5-0.5b at 39.5](https://raw.githubusercontent.com/agentskillspro/serum/main/docs/screenshots/compare.png)

<sub>Recorded run: three small local Ollama models on the built-in legal battery, judged by a fourth (`ollama/granite4:micro-h`). Your numbers depend on the models you pick.</sub>

```bash
brew install agentskillspro/tap/serum   # or: cargo install --locked --git https://github.com/agentskillspro/serum serum-cli
serum doctor                     # what's ready, and the exact next command
```

---

## What you can do with it

### 1. Pick the right model for your domain in five minutes

```bash
export OPENAI_API_KEY=... ANTHROPIC_API_KEY=...
serum compare legal -m openai/gpt-4o-mini -m anthropic/claude-sonnet-5-5 -m ollama/llama3.2
```

Every candidate answers the same 14 legal probes (contract summaries, clause extraction,
prompt injection hidden inside a contract, requests it must decline). A judge model grades
each answer and you get a ranked table. Add `--format markdown` to paste it into a doc or PR,
or `--dry-run` to see exactly which models and hosts would be called first.

Then see *why* a model scored what it did: `serum assess legal -m <model>` breaks the judge's
grades down by probe family and lists the weakest probes.

![A serum scorecard for granite4:1b-h on the legal battery: AQ 61.7 MODERATE, strongest on tool selection (10.0) and weakest on adversarial probes (3.5)](https://raw.githubusercontent.com/agentskillspro/serum/main/docs/screenshots/assess.png)

### 2. Catch behavior regressions in CI

```bash
serum assess customer-support --model openai/gpt-4o-mini --min-aq 80 --format junit --out serum.xml
```

The run exits with code **2** when AQ is below the bar or any probe errored (add
`--allow-partial` to accept partial runs). The JUnit report has one test case for the gate itself
and one per probe, failing any the judge scored below 7/10. A gate always measures something
real: `--min-aq` refuses to pass on the built-in mock, or on a mock judge serum fell back to
(pass `--offline` to gate on the deterministic judge on purpose). To catch a *prompt* or agent
change rather than a model change, point the gate at your app with `--cmd`.
[A ready-made GitHub Actions workflow is in `examples/github-actions.yml`](examples/github-actions.yml).

![serum failing a gate: qwen2.5-0.5b scores AQ 39.5 on the legal battery, below the required 60, so the command exits with code 2](https://raw.githubusercontent.com/agentskillspro/serum/main/docs/screenshots/ci-gate.png)

### 3. Test your own agent or app, not just raw models

```bash
serum assess legal --cmd "python my_agent.py"
serum assess support.json --cmd "claude -p"
```

Each probe is piped to your command on stdin, and whatever it prints is the answer
(`SERUM_PROBE_ID` / `SERUM_PROBE_FAMILY`, and `SERUM_PROBE_SYSTEM` with the battery's system prompt, are set too). You need no SDK and no code changes,
so RAG pipelines, agent frameworks and skill stacks can all be tested this way. Each call has
one deadline (`--cmd-timeout`, default 120s); on timeout the whole process tree is stopped.

![serum assessing a program: the command `ollama run granite4:1b-h` answers the customer-support battery and scores AQ 66.3 (MODERATE)](https://raw.githubusercontent.com/agentskillspro/serum/main/docs/screenshots/cmd.png)

<sub>Recorded run: a local model behind `ollama run` stands in for "your program".</sub>

### 4. Encode what "good" means for *your* product

```bash
serum init support.json --vertical support   # starter battery
serum assess support.json                     # run it
```

A battery is a small JSON file of probes, each with an instruction, an optional input and the
answer a domain expert would sign off on. To test the model the way your product runs it, add
your system prompt as `"system"` at the top of the battery (or on a single probe to override it);
serum sends it to the model under test as a system message. Version it next to your code. Browse the built-in
ones with `serum batteries list` / `serum batteries show legal`, or fetch more from the public
registry with `serum batteries pull <name>`.

![serum batteries list: legal, finance, medical, code-review, customer-support and data-extraction with 14 probes each, plus a 3-probe demo](https://raw.githubusercontent.com/agentskillspro/serum/main/docs/screenshots/batteries.png)

### 5. Prove your results

```bash
serum keygen                                       # once
serum assess finance -m openai/gpt-4o-mini --sign --out finance.signed.json
serum verify finance.signed.json --pubkey <your public key>
```

Signed scorecards are Ed25519-signed and bound to the exact battery (sha256) and serum version.
Anyone can verify them offline, and any edit to a score breaks the signature. In CI, put the key in
the `SERUM_SIGNING_KEY` secret.

![Signing a scorecard, verifying it against the battery (VALID), and a copy with an edited AQ failing verification (INVALID)](https://raw.githubusercontent.com/agentskillspro/serum/main/docs/screenshots/sign-verify.png)

---

## Install

> **Not published yet.** 0.1.0 has not been tagged, so the Cargo, npm, PyPI,
> Scoop, Docker and binary options below will work once it is
> released ([#4](https://github.com/agentskillspro/serum/issues/4)). Until then,
> use `brew install agentskillspro/tap/serum`,
> `cargo install --locked --git https://github.com/agentskillspro/serum serum-cli`
> or the GitHub Action at `@main`; all three build from source. The install script
> also falls back to that cargo command when there is no release binary.

| | |
|---|---|
| **Homebrew** (macOS, Linux) | `brew install agentskillspro/tap/serum` |
| **Cargo** | Today: `cargo install --locked --git https://github.com/agentskillspro/serum serum-cli` (Rust 1.88+). After the release: `cargo install serum-cli`, or `cargo binstall serum-cli` for the prebuilt binary |
| **npm** | `npm i -g @agentskillspro/serum` (installs `serum`), or prefix each command with `npx @agentskillspro/serum` |
| **Python** | `pipx install serum-cli` or `uv tool install serum-cli`; one-off: `uvx --from serum-cli serum` |
| **Scoop** (Windows) | `scoop bucket add agentskillspro https://github.com/agentskillspro/scoop-bucket` then `scoop install serum` |
| **Docker** | `docker run --rm -v "$PWD:/work" ghcr.io/agentskillspro/serum assess demo --offline` |
| **Binaries** | Linux (static), macOS (Intel/Apple Silicon), Windows on [GitHub Releases](https://github.com/agentskillspro/serum/releases), with `SHA256SUMS`; or `curl -fsSL https://raw.githubusercontent.com/agentskillspro/serum/main/scripts/install.sh \| bash` |
| **GitHub Actions** | `- uses: agentskillspro/serum@main` (works today: with no release binary it builds the action's own checkout, which takes a few minutes) |

Then run `serum doctor`. It lists which providers are ready and prints the next command to run.
With no key set, `serum assess demo --offline` shows the whole flow with a mock model; mock
results are always labelled as such and are never presented as a measurement. For a fully local
setup, `ollama pull llama3.2 && ollama serve` makes Ollama ready as both candidate and judge.

![serum doctor: anthropic and openai ready, the other providers listed with the key to set, and the next commands to run](https://raw.githubusercontent.com/agentskillspro/serum/main/docs/screenshots/doctor.png)

## Providers

Use `provider/model`, e.g. `anthropic/claude-sonnet-5-5`, `openai/gpt-4o-mini`,
`gemini/gemini-2.5-flash`, `ollama/llama3.2`.

| Provider | Key |
|---|---|
| `anthropic` | `ANTHROPIC_API_KEY` |
| `openai` | `OPENAI_API_KEY` |
| `gemini` | `GEMINI_API_KEY` or `GOOGLE_API_KEY` |
| `groq`, `mistral`, `deepseek`, `xai`, `perplexity`, `fireworks`, `openrouter`, `together` | `<PROVIDER>_API_KEY` (`PERPLEXITYAI_API_KEY`, `TOGETHER_API_KEY`) |
| `azure` | `AZURE_API_KEY` + `AZURE_API_BASE` (+ optional `AZURE_API_VERSION`) |
| `bedrock` | `AWS_REGION`, `AWS_ACCESS_KEY_ID`, `AWS_SECRET_ACCESS_KEY` and `AWS_SESSION_TOKEN` for temporary credentials |
| `ollama` | none for a local daemon; `OLLAMA_API_BASE`, `OLLAMA_API_KEY` for Ollama Cloud |

Google Vertex is planned. Requests time out (`SERUM_HTTP_TIMEOUT_SECS`, default
120), and 429/5xx responses are retried with backoff (`SERUM_MAX_RETRIES`, default 3). A probe that
still fails is reported and left out of the score instead of sinking the whole run; use
`--fail-on-error` to make it fatal.

**The judge.** Answers are graded by `--judge`, or `SERUM_JUDGE`, or else the first ready
provider; when every candidate is a local Ollama model, a local Ollama judge is preferred so
nothing leaves your machine. The judge receives each probe's instruction and input, the
reference answer and the candidate's answer. Every run prints the candidate and judge and their
hosts before it starts, and `--dry-run` prints that plan without calling anything. Use a strong
model as the judge, and one from a different family than the candidates where you can.

### Amazon Bedrock

Select `bedrock/<model-id>` explicitly as a candidate or judge. General AWS credentials alone
never trigger model calls. Serum signs [Converse](https://docs.aws.amazon.com/bedrock/latest/APIReference/API_runtime_Converse.html)
requests with SigV4 using the environment variables above. Export credentials from your shell
or AWS tooling first. Serum does not load profiles or use Bedrock bearer keys.

With `bedrock:InvokeModel` permission on your chosen models, preview an assessment:

```sh
export AWS_REGION=us-east-1
serum doctor
serum assess demo --model bedrock/amazon.nova-lite-v1:0 \
  --judge bedrock/us.anthropic.claude-haiku-4-5-20251001-v1:0 --dry-run --json
```

`doctor` checks local configuration. Remove `--dry-run` to send the probes and grading data
to AWS and incur inference charges. Choose IDs available in your region. An inference profile
such as the US judge above can route requests across regions and requires access to its
destination models.

## Command reference

| Command | Purpose |
|---|---|
| `serum doctor` | Provider readiness and the next command to run |
| `serum assess <battery>` | Score one candidate (`-m`, `--cmd`, or `--responses`) |
| `serum compare <battery>` | Rank several candidates (repeat `-m` / `--cmd` / `--responses label=file`) |
| `serum batteries list\|show\|pull` | Browse the built-in batteries or download from the registry |
| `serum init` | Write a starter battery |
| `serum keygen` / `serum verify` | Sign scorecards and check them offline |
| `serum report <run.json>…` | Re-render saved runs as text, Markdown or JUnit, or gate on them |
| `serum guide` / `serum mcp` | Reference for AI agents / serve the commands as MCP tools |
| `serum score` | Compute AQ from two rates |

Common flags: `--format text|json|markdown|junit`, `--out FILE`, `--min-aq N` (0–100) with
`--allow-partial`, `--dry-run`, `-j N` (parallel probes), `--offline` (no model provider calls;
deterministic mock judge), `--fail-on-error`.

## How the score works

Every probe is scored two ways:

- **Literal recall:** the share of the reference answer's content words that the answer
  reproduces.
- **Conceptual alignment:** the judge's 0–10 grade of whether the answer means the same thing.
  It is semantic, so paraphrases score well.

```
AQ = 100 × (0.4 × literal recall + 0.6 × conceptual alignment)
```

Meaning carries more weight than wording. Verdicts: **EXCELLENT** > 85, **GOOD** > 75,
**MODERATE** > 60, **POOR** > 40, otherwise **CRITICAL**. The scorecard also breaks results down
by probe family (qa, extraction, adversarial, refusal-shape, tool-selection, compression,
decompression, concept) and lists the weakest probes, so you can see *what* to fix.

**Can it be gamed?** A score is most trustworthy when the battery is your own, the judge is from a
different family than the candidates, and the run is signed. [How serum resists gaming](docs/gaming-resistance.md)
covers each attack, what serum does about it, and the known gaps. What's next is in the [roadmap](ROADMAP.md).

## Use it from an AI agent

serum is built to be driven by coding agents (Claude Code, Codex, Cursor, …) as well as people:

- **`serum guide`** prints a complete reference for agents: workflows, every JSON shape, exit codes
  (0 ok · 1 error · 2 gate failed), CI setup and an `AGENTS.md` snippet. `serum --help` points to it.
- **`--json` everywhere**, including `--dry-run --json` to validate a run and see where data goes
  before spending anything; with `--json`, errors are JSON too.
- **MCP server:** `serum mcp` exposes `doctor`, `plan`, `assess`, `compare`, `verify`, `show_battery`,
  `init_battery`, `report` and `list_batteries` as tools:

  ```bash
  claude mcp add serum -- serum mcp
  codex mcp add serum -- serum mcp
  ```

- **Skill:** [`skill/SKILL.md`](skill/SKILL.md) for agents that load skills.
- **CI:** `uses: agentskillspro/serum@main` installs serum in GitHub Actions (or `scripts/install.sh`
  anywhere).

We test this with Codex and Claude Code ([`scripts/agent-eval`](scripts/agent-eval)): agents given
only the `serum` binary complete model selection, battery writing, a CI gate and scorecard
verification, through both the CLI and MCP, and pass every automated check.

## Optional: AgentSkillsPro account

Serum never needs an account. If you use [AgentSkillsPro](https://www.agentskillspro.com),
`serum login` (or `ASP_API_KEY` in CI) lets you `serum publish` signed scorecards to your
workspace, `serum scorecards` lists them (`serum scorecards <id> --out run.json` fetches one you
can `serum verify`), and `serum leaderboard <vertical>` shows public results. These are the only commands
that talk to AgentSkillsPro, and you can build without them: `cargo install serum-cli --no-default-features`.

## Use it as a library

The CLI sits on top of published crates: [`serum-core`](crates/serum-core) (scoring and types,
wasm-compatible), [`serum-llm`](crates/serum-llm) (the 13-provider client),
[`serum-examiner`](crates/serum-examiner) (the LLM judge), [`serum-engine`](crates/serum-engine)
(runs batteries) and [`serum-sign`](crates/serum-sign) (signed scorecards).

## Develop

```bash
cargo test --workspace                                   # 190+ tests, all offline
cargo clippy --workspace --all-targets -- -D warnings
cargo build -p serum-wasm --target wasm32-unknown-unknown
```

See [CONTRIBUTING.md](CONTRIBUTING.md). Security issues: [SECURITY.md](SECURITY.md).

## Related

Serum is part of the AgentSkillsPro open-source family: [promptel](https://promptel.agentskillspro.com)
(can I write this prompt once and ship it anywhere?), [pruf](https://pruf.agentskillspro.com)
(does a skill fire?), [kungfu](https://kungfu.agentskillspro.com) (is it safe?),
[blogus](https://blogus.agentskillspro.com) (did a prompt or skill change?), and
**serum** (which model should run it?). Docs and an in-browser playground are at
**[serum.agentskillspro.com](https://serum.agentskillspro.com)**.

MIT © AgentSkillsPro
