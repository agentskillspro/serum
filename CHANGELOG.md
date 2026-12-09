# Changelog

All notable changes to this project are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project uses
[Semantic Versioning](https://semver.org/).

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
- Optional AgentSkillsPro commands: `login`, `logout`, `whoami`, `publish`, `leaderboard` (cargo feature `cloud`, on by default).
- Per-family breakdown and weakest probes in every scorecard; `mode` (`live` / `replay` / `mock`) recorded on every scorecard.
- HTTP timeouts and retries with backoff (429/5xx/timeouts, honouring `Retry-After`) for every provider.
- Bounded probe concurrency (`-j`); failing probes are recorded and excluded instead of aborting the run (`--fail-on-error` to make them fatal).
- In-browser verification of signed scorecards in `serum-wasm`.

### Changed
- Account commands read `ASP_API_URL`, `ASP_API_KEY` and `ASP_CONFIG_DIR`; the legacy `CSP_*` names are still honoured when the new ones are unset, and both `aspk_` and legacy `cspk_` API keys are accepted.
- Literal recall is now the share of the reference's content words present in an answer (exact match still scores 1.0), so a correct paraphrase no longer caps AQ at 60.
- An explicit `--model` without credentials is now an error instead of silently falling back to a mock.
- Default Anthropic model is `claude-sonnet-5-5`.
- OpenAI and Azure OpenAI requests use `max_completion_tokens`; Azure uses the `api-key` header.

### Security
- Gemini API keys are sent in the `x-goog-api-key` header instead of the URL, and transport errors never include request URLs.
