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

1. Update `CHANGELOG.md` and bump `version` in the root `Cargo.toml` (and the internal
   dependency versions next to it).
2. Merge to `main`, then tag: `git tag v0.1.1 && git push origin v0.1.1`.
3. The `Release` workflow runs CI, builds binaries into a draft GitHub Release, publishes
   crates.io (`CARGO_REGISTRY_TOKEN`) and npm (`NPM_TOKEN`), then publishes the release. If a
   step fails, fix it and re-run the workflow: versions already on crates.io / npm are skipped.
4. After the first publish, switch the README's static install badges to live version badges
   (`img.shields.io/crates/v/serum-cli`, `img.shields.io/npm/v/@agentskillspro/serum`);
   `scripts/check-readme-images.py --remote` fails on badges that render "not found".
5. Bump the serum revision the website builds against (see that repo's README).
