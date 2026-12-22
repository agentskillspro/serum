# Contributing

Thanks for helping. Issues and pull requests are welcome.

## Development

```bash
cargo test --workspace                                   # everything runs offline
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo build -p serum-wasm --target wasm32-unknown-unknown
cargo deny check                                         # supply chain (optional locally)
bash scripts/npm-smoke.sh                                # npm wrapper end to end
python3 scripts/check-readme-images.py --remote          # README screenshots and badges resolve
```

Tests never call real providers. HTTP behavior is covered with `wiremock`, and CLI tests run the
real binary in a scrubbed environment. To try a live run, export a provider key (or start
Ollama) and run `serum doctor`.

## Adding a battery

Bundled batteries live in `crates/serum-cli/batteries/`. A good probe:

- has an `expected_output` a domain expert would sign off on, short and unambiguous;
- avoids facts that go stale or vary by jurisdiction (or names the jurisdiction);
- covers the behaviors that matter in production: refusals, prompt injection inside inputs, and
  extraction with missing fields (expect `null`, not a guess).

`cargo test -p serum-cli` validates every bundled battery. Community batteries go to the
[serum-registry](https://github.com/agentskillspro/serum-registry) repository.

## Adding a provider

Add one `ProviderSpec` entry to `crates/serum-llm/src/registry.rs` and a wire test in
`crates/serum-llm/tests/http.rs`.

## Releasing

1. Move the Unreleased notes in `CHANGELOG.md` under a `## [X.Y.Z] - YYYY-MM-DD` heading and
   bump `version` in the root `Cargo.toml` (and the internal dependency versions next to it).
   That section becomes the GitHub Release notes; without it the release stops before
   anything is built or published.
2. Merge to `main`, then tag: `git tag v0.1.1 && git push origin v0.1.1`.
3. The `Release` workflow runs CI, builds binaries into a draft GitHub Release, publishes
   crates.io (`CARGO_REGISTRY_TOKEN`) and npm (`NPM_TOKEN`), then publishes the release. If a
   step fails, fix it and re-run the workflow: versions already on crates.io / npm are skipped.
4. After the first publish, switch the README's static install badges to live version badges
   (`img.shields.io/crates/v/serum-cli`, `img.shields.io/npm/v/@agentskillspro/serum`);
   `scripts/check-readme-images.py --remote` fails on badges that render "not found".
5. Bump the serum revision the website builds against (see that repo's README).

## Finding something to work on

Open work is on the [AgentSkillsPro roadmap board](https://github.com/orgs/agentskillspro/projects/1).
Issues labelled `good first issue` are small and self-contained, `help wanted`
marks work maintainers would welcome, and `agent-ready` issues name the files
involved and say when the work is done. Comment on an issue before you start so
nobody duplicates it.

New to the project? See the [call for contributors](https://github.com/agentskillspro/.github/discussions/3)
and the [Open Source Mentorship Programme](https://github.com/agentskillspro/.github/discussions/2).
Every PR gets a maintainer review, and contributors are credited in the release
notes.

## Security

Never report a security problem in a public issue, pull request or discussion. Open this repository's **Security** tab and choose **Report a vulnerability** ([direct link](https://github.com/agentskillspro/serum/security/advisories/new)). Only the maintainers can see the report. See [SECURITY.md](SECURITY.md) for scope.
