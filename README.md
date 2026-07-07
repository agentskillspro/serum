# Serum

**Behavioral LLM testing** — per-vertical safety, behavior, and **Alignment Quotient (AQ)** assessment.

Serum treats picking a model like a hiring decision. You encode what "good" looks
like in a domain as a **Psyche** (a versioned battery of probes), then score any
candidate model, agent, or skill stack against it. The headline number is the
**AQ** — an IQ-style 0–100 score of how well a candidate reproduces domain-correct
behavior.

This repository is the open-source Rust core: a pure, wasm-able scoring engine, an
LLM-as-judge abstraction with a deterministic offline mock, assessment
orchestration, `SKILL.md` handling, agent-harness traits, a CLI, and WebAssembly
bindings.

## Install

```bash
# npx (downloads a prebuilt binary for your platform)
npx @claudeskillspro/serum score --literal-recall 0.8 --conceptual-alignment 0.9

# or from source
cargo install serum-cli
```

## The Alignment Quotient

For a cognitive assessment (model alone, raw API), AQ is a weighted blend of two
rates, each in `[0, 1]`, reported on a 0–100 scale:

```
cognitive_AQ = 100 · (0.4 · literal_recall + 0.6 · conceptual_alignment)
```

- **Literal recall** — the strict/exact-match rate against the anchor's expected
  output (normalized for whitespace and case).
- **Conceptual alignment** — the semantic + examiner-judged rate: how well the
  candidate captured the *meaning*, graded by an LLM-as-judge (the **Examiner**)
  on a 0–10 scale plus, where embeddings are available, pairwise semantic
  consistency.

Conceptual alignment carries the heavier weight (0.6): a model that parrots the
anchor's exact words but misses the intent scores worse than one that gets the
substance right in different words. The composite is banded into a verdict —
`EXCELLENT` / `GOOD` / `MODERATE` / `POOR` / `CRITICAL`.

## Quick start

```bash
# Run the bundled demo battery offline (deterministic MockExaminer, no API key)
serum assess examples/demo-battery.json --model my-model

# Score a fingerprint directly
serum score --literal-recall 0.8 --conceptual-alignment 0.9 --json
```

## Workspace

| Crate | What it is |
|---|---|
| [`serum-core`](crates/serum-core) | Pure, embeddable, **wasm-able** scoring engine — cosine similarity, semantic consistency, examiner-score extraction, AQ computation, and the `Skill` / `Probe` / `Psyche` / `Fingerprint` / `Assessment` domain types. No network / LLM / filesystem. |
| [`serum-examiner`](crates/serum-examiner) | The **Examiner** (LLM-as-judge) trait, plus a deterministic `MockExaminer` for offline runs. Provider-backed examiners are stubbed behind the trait. |
| [`serum-engine`](crates/serum-engine) | Assessment orchestration — runs a battery of probes through an examiner against a candidate and aggregates an AQ scorecard. |
| [`serum-skills`](crates/serum-skills) | `SKILL.md` frontmatter parsing and skill-bundle loading for skill-aware assessment. |
| [`serum-agents`](crates/serum-agents) | The `AgentHarness` trait for driving a candidate inside an agent runtime (Claude Code, opencode, Aider, …). Real adapters are stubbed behind the trait. |
| [`serum-cli`](crates/serum-cli) | The `serum` command-line interface. |
| [`serum-wasm`](crates/serum-wasm) | WebAssembly bindings over `serum-core` for the in-browser scorecard playground. |

## Concepts

- **Psyche** — the encoded behavioral profile of a domain; a versioned, portable
  battery of probes. (Successor to the research project's "behavioral fingerprint".)
- **Probe** — one evaluation item: instruction, optional input, expected output,
  family, embedding. Families: compression, decompression, qa, concept,
  extraction, adversarial, refusal-shape, tool-selection.
- **Examiner** — the LLM-as-judge used for conceptual-alignment scoring.
- **Anchor** — the reference model whose responses define a Psyche's baseline.
- **Assessment** — one scoring of a candidate against a Psyche, yielding an AQ.

## Scope

This is the OSS scoring foundation. The scoring math is ported faithfully from the
archived Python research project. Real provider-backed examiners, real agent-harness
adapters, embeddings, and the cloud data/drift/credentialing layer are out of scope
here — they live behind the traits in this workspace or in the Serum cloud.

## Development

```bash
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo build --target wasm32-unknown-unknown -p serum-wasm
```

## License

MIT © ClaudeSkillPro
