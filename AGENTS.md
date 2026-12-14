# AGENTS.md

Guidance for coding agents (and people) working in this repository. See also
[CONTRIBUTING.md](CONTRIBUTING.md). For *using* serum from an agent, run
`serum guide` instead; this file is about changing serum's code.

## What this is

serum ranks LLMs (or any program, via `--cmd`) on domain behaviour batteries,
gates CI on the AQ score, and produces Ed25519-signed scorecards. It is a Rust
workspace (Rust 1.88+) with an npm wrapper, a GitHub Action and a WASM build
for the browser playground.

## Commands (what CI runs)

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo clippy -p serum-cli --no-default-features --locked -- -D warnings   # build without the cloud feature
cargo test --workspace --locked                                          # offline; never calls real providers
cargo build -p serum-wasm --target wasm32-unknown-unknown --release --locked
cargo deny check                                                         # supply chain
bash scripts/npm-smoke.sh                                                # npm wrapper
python3 scripts/check-readme-images.py --remote                          # README images and badges
```

## Layout

- `crates/serum-cli`: the `serum` binary (`src/main.rs`), MCP server
  (`mcp.rs`), reports (`report.rs`), `--cmd` candidates (`candidates.rs`),
  AgentSkillsPro commands (`cloud.rs`, cargo feature `cloud`), bundled
  batteries in `batteries/*.json`, and `src/guide.md` (`serum guide`).
- `crates/serum-core`: probes, batteries, scoring and AQ (wasm-compatible).
- `crates/serum-llm`: the provider client; providers are `ProviderSpec`
  entries in `src/registry.rs`, wire tests in `tests/http.rs`.
- `crates/serum-examiner` (LLM judge), `crates/serum-engine` (runs batteries),
  `crates/serum-sign` (signed scorecards), `crates/serum-wasm` (playground).
- `crates/serum-agents`, `crates/serum-skills`: unpublished groundwork for the
  "Later" roadmap items (agent-harness adapters, skill-aware assessment).
- `scripts/`: install, packaging, release helpers, and `agent-eval/`
  (maintainer evaluation with real agents; not part of CI).

## Conventions

- Exit codes: 0 ok, 1 error, 2 gate failed (`--min-aq`). `--json` output, and
  errors under `--json`, are a contract documented in `serum guide`; keep them
  in step.
- Tests must not call real providers: use `wiremock` or the mock/replay modes.
- A new provider is one `ProviderSpec` plus a wire test (CONTRIBUTING.md).
- Bundled batteries are validated by `cargo test -p serum-cli`; community
  batteries belong in `agentskillspro/serum-registry`.
- Add a line to `CHANGELOG.md` for user-visible changes.

## Do not touch

- The signed scorecard format and canonicalisation in `crates/serum-sign`
  without an issue that agrees it: old scorecards must keep verifying.
- Versions and `.github/workflows/release.yml`, unless the issue is about
  releasing. `docs/screenshots/` images are recorded, not hand-edited.
- Report security problems privately: see [SECURITY.md](SECURITY.md).

## Picking work

Issues labelled [`agent-ready`](https://github.com/agentskillspro/serum/issues?q=is%3Aissue+is%3Aopen+label%3Aagent-ready)
name the files involved and say when the work is done. The roadmap is the
[AgentSkillsPro board](https://github.com/orgs/agentskillspro/projects/1)
and [ROADMAP.md](ROADMAP.md). Comment on an issue before starting, and link it
from your PR.
