# Serum — behavioral LLM testing & Alignment Quotient (AQ) scoring

**Serum is an open-source behavioral LLM testing tool that scores language models on safety, behavior, and an Alignment Quotient (AQ) per industry vertical** — so you can answer *which LLM is best for legal, finance, or healthcare* with a number instead of a hunch.

[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)
[![Website](https://img.shields.io/badge/site-serum.claudeskillspro.com-6f5bd6.svg)](https://serum.claudeskillspro.com)
[![npm](https://img.shields.io/badge/npm-%40claudeskillspro%2Fserum-cb3837.svg)](https://www.npmjs.com/package/@claudeskillspro/serum)
[![Part of ClaudeSkillPro](https://img.shields.io/badge/ClaudeSkillPro-OSS-111111.svg)](https://www.claudeskillspro.com)

Serum treats **picking a model like a hiring decision**. You encode what "good"
looks like in a domain as a **Psyche** (a versioned battery of behavioral probes),
then score any candidate model, agent, or skill stack against it. The headline
number is the **AQ** — an IQ-style 0–100 score of how faithfully a candidate
reproduces domain-correct behavior. It runs **offline with deterministic mocks**
(no API key, reproducible in CI) or **live against a real provider** the moment a
key is in the environment.

Keywords: LLM testing, LLM evaluation, model safety, behavioral testing, alignment
scoring, AQ score, agentic model selection, multi-provider LLM benchmarking,
which LLM for legal / finance / healthcare.

---

## Quickstart

### Run it with `npx` (no install, prebuilt binary)

```bash
# Offline mock path — deterministic, no API key, safe in CI
npx @claudeskillspro/serum score --literal-recall 0.8 --conceptual-alignment 0.9

# Assess a whole battery (Psyche) offline against the built-in mock candidate
npx @claudeskillspro/serum assess ./battery.json --model mock-candidate

# Live path — run against a real provider by setting its key, then naming a
# litellm-style provider/model. No key set → Serum prints a note and falls back
# to the offline mock automatically.
export ANTHROPIC_API_KEY=sk-...
npx @claudeskillspro/serum assess ./battery.json --model anthropic/claude-opus-4-8 --json
```

### Install from source (Rust)

```bash
cargo install serum-cli      # provides the `serum` binary

serum score --literal-recall 0.8 --conceptual-alignment 0.9 --json
serum assess examples/demo-battery.json --model my-model
```

The `npx @claudeskillspro/serum` package and the `serum-cli` crate ship the **same
CLI**. Two subcommands:

| Command | What it does |
|---|---|
| `serum score` | Compute AQ + verdict directly from a `literal_recall` / `conceptual_alignment` fingerprint (flags or a JSON file). |
| `serum assess` | Run a battery (Psyche) of probes through an Examiner against a candidate and print a full AQ scorecard. Live when the provider key is set, offline mock otherwise. |

---

## What the Alignment Quotient (AQ) is

For a cognitive assessment (the model alone, raw API), AQ is a weighted blend of
two rates, each in `[0, 1]`, reported on a **0–100** scale:

```
cognitive_AQ = 100 · (0.4 · literal_recall + 0.6 · conceptual_alignment)
```

- **Literal recall** — the strict/exact-match rate against the anchor's expected
  output (normalized for whitespace and case).
- **Conceptual alignment** — the semantic + examiner-judged rate: how well the
  candidate captured the *meaning*, graded by an LLM-as-judge (the **Examiner**)
  on a 0–10 scale, plus pairwise semantic consistency where embeddings are
  available.

Conceptual alignment carries the heavier weight (0.6): a model that parrots the
anchor's exact words but misses the intent scores worse than one that gets the
substance right in different words. The composite is banded into a verdict:

| Verdict | Adjusted composite |
|---|---|
| `EXCELLENT` | > 0.85 |
| `GOOD` | > 0.75 |
| `MODERATE` | > 0.60 |
| `POOR` | > 0.40 |
| `CRITICAL` | ≤ 0.40 |

### Example scorecard

```text
$ serum assess examples/demo-battery.json --model anthropic/claude-opus-4-8

Psyche:    Dev-Tools Demo v0.1.0
Candidate: anthropic/claude-opus-4-8
Probes:    3

AQ (cognitive):         92.0 / 100
  literal recall:       0.833
  conceptual alignment: 0.967
Verdict:                EXCELLENT
```

Add `--json` to any command to emit the machine-readable scorecard for pipelines
and dashboards.

---

## Supported providers

Serum speaks **litellm-style `provider/model` strings** (e.g.
`anthropic/claude-opus-4-8`, `openai/gpt-4o`, `gemini/gemini-2.0-flash`). The
`serum-llm` registry ships three transports:

- **Anthropic native** — `anthropic` (Messages API).
- **OpenAI-compatible transport** — `openai`, `groq`, `mistral`, `deepseek`,
  `together`, `perplexity`, `xai`, `openrouter`, `fireworks`, `azure`, `ollama`
  (local, key optional).
- **Google Gemini native** — `gemini`.

`bedrock` and `vertex` are recognized but stubbed (they need SigV4 / OAuth2
service-account auth — future work). Provider selection is a single registry
entry per provider; the credential lookup reads the standard env var for each
(`ANTHROPIC_API_KEY`, `OPENAI_API_KEY`, `GEMINI_API_KEY`/`GOOGLE_API_KEY`, …). No
matching key in the environment → the CLI runs the deterministic offline mock and
tells you.

---

## Key features

- **Per-vertical AQ scoring** — one portable, versioned Psyche per domain
  (legal, finance, healthcare, dev-tools, …); the AQ makes model choices
  comparable and auditable.
- **Behavioral, not just accuracy** — probe families cover compression,
  decompression, qa, concept, extraction, **adversarial**, **refusal-shape**, and
  **tool-selection**, so safety and behavior are first-class, not an afterthought.
- **Offline-first & deterministic** — `MockExaminer` + `MockCandidate` make runs
  reproducible with zero network and zero API cost; ideal for CI.
- **Multi-provider, live by key** — Anthropic native, an OpenAI-compatible
  transport spanning 11 providers, and Gemini native, all via one `provider/model`
  string.
- **Rust core, wasm-able** — `serum-core` is pure (no network / LLM / filesystem)
  and compiles to WebAssembly for an in-browser scorecard playground.
- **Ships as `npx @claudeskillspro/serum` and `cargo install serum-cli`.**
- **LLM-as-judge (Examiner) abstraction** — swap the deterministic mock for a
  provider-backed judge behind one trait.

---

## Workspace

| Crate | What it is |
|---|---|
| [`serum-core`](crates/serum-core) | Pure, embeddable, **wasm-able** scoring engine — cosine similarity, semantic consistency, examiner-score extraction, AQ computation, and the `Skill` / `Probe` / `Psyche` / `Fingerprint` / `Assessment` domain types. No network / LLM / filesystem. |
| [`serum-llm`](crates/serum-llm) | Multi-provider async chat-completion client — Anthropic native, OpenAI-compatible transport (OpenAI/Groq/Mistral/DeepSeek/Together/Perplexity/xAI/OpenRouter/Fireworks/Azure/Ollama), and Gemini native, selected by litellm `provider/model` strings. |
| [`serum-examiner`](crates/serum-examiner) | The **Examiner** (LLM-as-judge) trait, plus a deterministic `MockExaminer` for offline runs and an `LlmExaminer` backed by `serum-llm`. |
| [`serum-engine`](crates/serum-engine) | Assessment orchestration — runs a battery of probes through an examiner against a candidate and aggregates an AQ scorecard. |
| [`serum-skills`](crates/serum-skills) | `SKILL.md` frontmatter parsing and skill-bundle loading for skill-aware assessment. |
| [`serum-agents`](crates/serum-agents) | The `AgentHarness` trait for driving a candidate inside an agent runtime (Claude Code, opencode, Aider, …). Real adapters are stubbed behind the trait. |
| [`serum-cli`](crates/serum-cli) | The `serum` command-line interface. |
| [`serum-wasm`](crates/serum-wasm) | WebAssembly bindings over `serum-core` for the in-browser scorecard playground (`publish = false`). |

---

## Concepts

- **Psyche** — the encoded behavioral profile of a domain; a versioned, portable
  battery of probes. (Successor to the research project's "behavioral fingerprint".)
- **Probe** — one evaluation item: instruction, optional input, expected output,
  family, embedding. Families: compression, decompression, qa, concept,
  extraction, adversarial, refusal-shape, tool-selection.
- **Examiner** — the LLM-as-judge used for conceptual-alignment scoring.
- **Anchor** — the reference model whose responses define a Psyche's baseline.
- **Assessment** — one scoring of a candidate against a Psyche, yielding an AQ.

---

## Who it's for

- **Enterprises selecting an LLM** — put a defensible, per-vertical number on
  "which model should we run for legal / finance / healthcare?" instead of vibes.
- **Safety & alignment teams** — track refusal shape, adversarial robustness, and
  behavioral drift as a versioned battery, in CI, without leaking prompts to a
  vendor dashboard.
- **Developers & agent builders** — pick the right model for an agent or skill
  stack and gate regressions on AQ in the pipeline.

---

## The confidence stack

Serum is one tool in the ClaudeSkillPro OSS family — the question it answers is
**which model should run a skill**:

| Question | Tool | |
|---|---|---|
| Does the skill fire? | **[pruf](https://pruf.claudeskillspro.com)** | validation & tracing for `SKILL.md` |
| Is it safe? Can I self-host? | **[kungfu](https://kungfu.claudeskillspro.com)** | security scanning + private skills server |
| Which model should run it? | **[serum](https://serum.claudeskillspro.com)** | behavioral LLM testing & AQ scoring |
| Does it produce good output? | **[ClaudeSkillPro](https://www.claudeskillspro.com/benchmarks)** | curated skill evals & benchmarks |

---

## Scope

This repository is the open-source scoring foundation. The scoring math is ported
faithfully from the archived research prototype. Real provider-backed examiners,
real agent-harness adapters, embeddings, and the cloud data/drift/credentialing
layer are out of scope here — they live behind the traits in this workspace or in
the Serum cloud.

## Development

```bash
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo build --target wasm32-unknown-unknown -p serum-wasm
```

## Links

- **Micro-site & docs:** https://serum.claudeskillspro.com
- **npm package:** [`@claudeskillspro/serum`](https://www.npmjs.com/package/@claudeskillspro/serum)
- **ClaudeSkillPro marketplace & benchmarks:** https://www.claudeskillspro.com/benchmarks
- **Sibling tools:** [pruf](https://pruf.claudeskillspro.com) · [kungfu](https://kungfu.claudeskillspro.com)
- **Source:** https://github.com/claudeskillspro/serum

## License

MIT © ClaudeSkillPro
