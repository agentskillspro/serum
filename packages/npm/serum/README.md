# @claudeskillspro/serum

**Behavioral LLM testing & Alignment Quotient (AQ) scoring — from the command line, offline, no account.**

Serum scores language models on **safety, behavior, and an Alignment Quotient (AQ)
per industry vertical**, so you can answer *which LLM is best for legal, finance,
or healthcare* with a number. This package downloads the prebuilt `serum` binary
for your platform and runs it — nothing to compile.

## Quickstart

```bash
# Offline mock path — deterministic, no API key, safe in CI
npx @claudeskillspro/serum score --literal-recall 0.8 --conceptual-alignment 0.9

# Assess a whole battery (Psyche) of probes and print an AQ scorecard
npx @claudeskillspro/serum assess ./battery.json --model mock-candidate

# Live path — set a provider key, then name a litellm provider/model.
# No key set → Serum falls back to the offline mock and tells you.
export ANTHROPIC_API_KEY=sk-...
npx @claudeskillspro/serum assess ./battery.json --model anthropic/claude-opus-4-8 --json
```

Two subcommands: `score` (AQ from a `literal_recall` / `conceptual_alignment`
fingerprint) and `assess` (run a battery through an Examiner against a candidate).

## AQ in one line

```
cognitive_AQ = 100 · (0.4 · literal_recall + 0.6 · conceptual_alignment)
```

Reported 0–100 and banded `EXCELLENT` / `GOOD` / `MODERATE` / `POOR` / `CRITICAL`.

## Multi-provider

litellm-style `provider/model` strings: **Anthropic** native; an
**OpenAI-compatible** transport for `openai`, `groq`, `mistral`, `deepseek`,
`together`, `perplexity`, `xai`, `openrouter`, `fireworks`, `azure`, `ollama`; and
**Gemini** native. Runs live when the matching API key is in the environment,
deterministic offline mock otherwise.

## Install from source

```bash
cargo install serum-cli
```

Docs & playground: https://serum.claudeskillspro.com · Source:
https://github.com/claudeskillspro/serum · MIT © ClaudeSkillPro.
