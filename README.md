# Serum: know which LLM to ship for your domain, and keep it that way

[![CI](https://github.com/agentskillspro/serum/actions/workflows/ci.yml/badge.svg)](https://github.com/agentskillspro/serum/actions/workflows/ci.yml)
[![crates.io](https://img.shields.io/crates/v/serum-cli.svg)](https://crates.io/crates/serum-cli)
[![npm](https://img.shields.io/npm/v/@agentskillspro/serum.svg)](https://www.npmjs.com/package/@agentskillspro/serum)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)

Serum is a command-line tool that tests how a model, or your own agent or app, **behaves**
in a specific domain such as legal, finance, medical, customer support, code review or data
extraction. It runs a battery of behavioral probes, has an LLM judge grade every answer, and
gives you one number to compare, gate and sign: the **Alignment Quotient (AQ)**, 0–100.

- **Runs on your machine** with your own provider keys or a local Ollama. No account, no
  dashboard, no data leaving your laptop except to the model you chose.
- **13 providers** through one `provider/model` string, or **any program** with `--cmd`.
- **Six domain batteries built in**, plus `serum init` for your own.

![serum compare ranking three models on the legal battery](https://raw.githubusercontent.com/agentskillspro/serum/main/docs/screenshots/compare.png)

```bash
cargo install serum-cli          # or: npx @agentskillspro/serum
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
each answer and you get a ranked table. Add `--format markdown` to paste it into a doc or PR.

### 2. Catch behavior regressions in CI

```bash
serum assess customer-support --model openai/gpt-4o-mini --min-aq 80 --format junit --out serum.xml
```

The run exits with code **2** when AQ drops below the bar, and the JUnit report shows *which*
probes regressed. That's enough to gate a model upgrade, a prompt change or a provider switch.
[A ready-made GitHub Actions workflow is in `examples/github-actions.yml`](examples/github-actions.yml).

### 3. Test your own agent or app, not just raw models

```bash
serum assess legal --cmd "python my_agent.py"
serum assess support.json --cmd "claude -p"
```

Each probe is piped to your command on stdin, and whatever it prints is the answer
(`SERUM_PROBE_ID` / `SERUM_PROBE_FAMILY` are set too). You need no SDK and no code changes,
so RAG pipelines, agent frameworks and skill stacks can all be tested this way.

### 4. Encode what "good" means for *your* product

```bash
serum init support.json --vertical support   # starter battery
serum assess support.json                     # run it
```

A battery is a small JSON file of probes, each with an instruction, an optional input and the
answer a domain expert would sign off on. Version it next to your code. Browse the built-in
ones with `serum batteries list` / `serum batteries show legal`, or fetch more from the public
registry with `serum batteries pull <name>`.

### 5. Prove your results

```bash
serum keygen                                       # once
serum assess finance -m openai/gpt-4o-mini --sign --out finance.signed.json
serum verify finance.signed.json --pubkey <your public key>
```

Signed scorecards are Ed25519-signed and bound to the exact battery (sha256) and serum version.
Anyone can verify them offline, and any edit to a score breaks the signature. In CI, put the key in
the `SERUM_SIGNING_KEY` secret.

---

## Install

| | |
|---|---|
| **Cargo** | `cargo install serum-cli` (Rust 1.88+) |
| **npm** | `npx @agentskillspro/serum doctor` or `npm i -g @agentskillspro/serum` |
| **Binaries** | Linux (static), macOS (Intel/Apple Silicon), Windows on [GitHub Releases](https://github.com/agentskillspro/serum/releases), with `SHA256SUMS` |

Then run `serum doctor`. It lists which providers are ready and prints the next command to run.
With no key set, `serum assess demo --offline` shows the whole flow with a mock model; mock
results are always labelled as such and are never presented as a measurement.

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
| `ollama` | none for a local daemon; `OLLAMA_API_BASE`, `OLLAMA_API_KEY` for Ollama Cloud |

AWS Bedrock and Google Vertex are planned. Requests time out (`SERUM_HTTP_TIMEOUT_SECS`, default
120), and 429/5xx responses are retried with backoff (`SERUM_MAX_RETRIES`, default 3). A probe that
still fails is reported and left out of the score instead of sinking the whole run; use
`--fail-on-error` to make it fatal.

**The judge.** Answers are graded by `--judge`, or `SERUM_JUDGE`, or else the first ready
provider. Use a strong model as the judge, and one from a different family than the candidates
where you can.

## Command reference

| Command | Purpose |
|---|---|
| `serum doctor` | Provider readiness and the next command to run |
| `serum assess <battery>` | Score one candidate (`-m`, `--cmd`, or `--responses`) |
| `serum compare <battery>` | Rank several candidates (repeat `-m` / `--cmd` / `--responses label=file`) |
| `serum batteries list\|show\|pull` | Browse the built-in batteries or download from the registry |
| `serum init` | Write a starter battery |
| `serum keygen` / `serum verify` | Sign scorecards and check them offline |
| `serum score` | Compute AQ from two rates |

Common flags: `--format text|json|markdown|junit`, `--out FILE`, `--min-aq N`, `-j N` (parallel probes),
`--offline` (never touch the network), `--fail-on-error`.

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

## Optional: AgentSkillsPro account

Serum never needs an account. If you use [AgentSkillsPro](https://www.agentskillspro.com),
`serum login` (or `ASP_API_KEY` in CI) lets you `serum publish` signed scorecards to your
workspace, and `serum leaderboard <vertical>` shows public results. These are the only commands
that talk to AgentSkillsPro, and you can build without them: `cargo install serum-cli --no-default-features`.

## Use it as a library

The CLI sits on top of published crates: [`serum-core`](crates/serum-core) (scoring and types,
wasm-compatible), [`serum-llm`](crates/serum-llm) (the 13-provider client),
[`serum-examiner`](crates/serum-examiner) (the LLM judge), [`serum-engine`](crates/serum-engine)
(runs batteries) and [`serum-sign`](crates/serum-sign) (signed scorecards).

## Develop

```bash
cargo test --workspace                                   # 150+ tests, all offline
cargo clippy --workspace --all-targets -- -D warnings
cargo build -p serum-wasm --target wasm32-unknown-unknown
```

See [CONTRIBUTING.md](CONTRIBUTING.md). Security issues: [SECURITY.md](SECURITY.md).

## Related

Serum is part of the AgentSkillsPro open-source family: [pruf](https://pruf.agentskillspro.com)
(does a skill fire?), [kungfu](https://kungfu.agentskillspro.com) (is it safe?), and
**serum** (which model should run it?). Docs and an in-browser playground are at
**[serum.agentskillspro.com](https://serum.agentskillspro.com)**.

MIT © AgentSkillsPro
