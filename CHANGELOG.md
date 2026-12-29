# Changelog

All notable changes to this project are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project uses
[Semantic Versioning](https://semver.org/).

## [Unreleased]

### Added
- Assess and grade text with `bedrock/<model-id>` through Amazon Bedrock Converse. `serum doctor`
  checks AWS environment credentials and `--dry-run` shows the regional Runtime host.
  Malformed or incomplete responses cannot supply a score.

## [0.1.0] - Unreleased

First public release.

### Added
- `serum assess` and `serum compare`: score and rank candidates on a battery, graded by an LLM judge.
- Candidates: any of 13 providers (`provider/model`), any program (`--cmd`), or captured answers (`--responses`).
- Six bundled domain batteries (legal, finance, medical, code-review, customer-support, data-extraction) plus `demo`.
- `serum doctor`, a context-aware quickstart, and automatic selection of a ready provider and judge, including a local Ollama.
- `serum init` starter batteries; `serum batteries list|show|pull` with the public battery registry.
- Output formats: text, JSON, Markdown, JUnit; `--out`; `--min-aq` CI gate (exit code 2).
- Signed scorecards: `serum keygen`, `assess --sign`, `serum verify` (Ed25519 over RFC 8785 canonical JSON, bound to the battery's sha256). New crate `serum-sign`.
- Install with Homebrew (`agentskillspro/tap`), Cargo (`cargo install` or `cargo binstall`), npm, PyPI (`serum-cli`, via pipx/uv), Scoop, Docker (`ghcr.io/agentskillspro/serum`), the GitHub Action, or release binaries. Every channel ships the same release binary, except `cargo install`, which compiles from source.
- Optional AgentSkillsPro commands: `login`, `logout`, `whoami`, `publish`, `scorecards` (list or fetch what your workspace published, re-verified locally), `leaderboard` (cargo feature `cloud`, on by default).
- Per-family breakdown and weakest probes in every scorecard; `mode` (`live` / `replay` / `mock`) recorded on every scorecard.
- HTTP timeouts and retries with backoff (429/5xx/timeouts, honouring `Retry-After`) for every provider.
- Bounded probe concurrency (`-j`); failing probes are recorded and excluded instead of aborting the run (`--fail-on-error` to make them fatal).
- In-browser verification of signed scorecards in `serum-wasm`.
- Optional `system` prompt in batteries, at the top level or per probe (a probe's overrides the battery's). Model candidates receive it as a system message and `--cmd` candidates as `SERUM_PROBE_SYSTEM`; it is not sent to the judge. Batteries without it run as before.

### Changed
- Account commands read `ASP_API_URL`, `ASP_API_KEY` and `ASP_CONFIG_DIR`, and store credentials in `<config dir>/agentskillspro/config.toml`.
- Literal recall is now the share of the reference's content words present in an answer (exact match still scores 1.0), so a correct paraphrase no longer caps AQ at 60.
- An explicit `--model` without credentials is now an error instead of silently falling back to a mock.
- Default Anthropic model is `claude-sonnet-5-5`.
- OpenAI and Azure OpenAI requests use `max_completion_tokens`; Azure uses the `api-key` header.

### For AI agents
- `serum guide`: a complete reference for agents and scripts (JSON shapes, exit codes, CI, MCP,
  an AGENTS.md snippet); `serum --help` points to it.
- `serum mcp`: an MCP stdio server exposing doctor, list_batteries, show_battery, plan, assess,
  compare, verify, init_battery and report; each tool runs the CLI with `--json`.
- `--dry-run --json` returns the plan as JSON, with `valid` (the command is correct) reported
  separately from `ready` (keys / local models present here); with `--json`, errors are JSON on
  stdout too.
- Scorecard JSON always includes `judge`, `examiner_score`, `judge_reasoning` and `error` (`null`
  when empty), so scripts can rely on the shape.
- Agent usability is tested with Codex and Claude Code (`scripts/agent-eval`).
- `verify --json` reports `valid`, `signer_matches`, `battery_matches` and the scorecard's headline
  fields separately (score fields only when the signature is valid).
- `compare` adds `caveats` when the top two are within 5 AQ or fewer than 10 probes were scored.
- Ollama models that aren't pulled are reported as not ready, with the installed list.
- The `demo` battery is now three general probes any model can answer (v0.2.0).
- GitHub Action `agentskillspro/serum` and `scripts/install.sh` install serum (release binary with
  checksum, or a source build when no release exists); `skill/SKILL.md` for agent skill loaders.

### Hardening from the pre-release review
- `--dry-run` for `assess` / `compare`: validates the battery and every model string (candidates
  and judge) and prints the plan, including which host receives what, without calling anything.
  Every run also prints that plan to stderr before it starts.
- CI gates are strict: `--min-aq` takes a finite 0–100, refuses the built-in mock candidate and an
  automatically chosen mock judge, and fails runs where probes errored unless `--allow-partial`.
  A run where every probe errored exits 1. JUnit output includes a test case for the gate.
- `serum report` validates saved scorecards and refuses to rank different batteries together.
- When every candidate is a local Ollama model, a local Ollama judge is preferred.
- `--cmd`: one deadline covers writing the prompt, reading output and exit; stdin is fed while
  both outputs are drained (no pipe deadlock); output is bounded; a timeout kills the process tree.
- Engine: unordered bounded concurrency; `--fail-on-error` stops at the first error and cancels
  in-flight probes.
- Judge grades are parsed strictly; negative, out-of-range or ambiguous grades are rejected.
- Provider client: redirects are never followed; body read timeouts are retried; error bodies are
  clipped on UTF-8 boundaries with configured keys redacted; `Debug` never prints keys; Gemini
  honours the output-token limit; Azure is ready only with `AZURE_API_BASE`.
- Library API: provider failures keep their typed `LlmError` (`EngineError::Provider`,
  `ExaminerError::Provider`); error enums, `Transport` and `ProbeFamily` are `#[non_exhaustive]`;
  `Probe::new` / `with_input` / `with_family`.
- npm wrapper forwards SIGINT/SIGTERM/SIGHUP to serum and re-raises signal exits; its build is
  pinned by a committed lockfile. Releases stay drafts until crates.io and npm both succeed, and
  re-running a partial release skips what is already published.

### Security
- Signature verification is strict: weak (small-order) public keys are rejected, pinning a full
  public key compares the key bytes, and integers beyond 2^53 are refused when signing or verifying.
- Secrets (signing key, credentials) are written atomically to a new 0600 file, replacing any
  looser existing file, and never through a symlink.
- `publish` verifies and uploads the same in-memory envelope.
- Gemini API keys are sent in the `x-goog-api-key` header instead of the URL, and transport errors never include request URLs.
