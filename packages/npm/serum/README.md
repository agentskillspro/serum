# @claudeskillspro/serum

Behavioral LLM testing — per-vertical safety, behavior, and **Alignment Quotient (AQ)** scoring. Offline, no account.

```bash
npx @claudeskillspro/serum assess ./battery.json --model gpt-x
npx @claudeskillspro/serum score --literal-recall 0.8 --conceptual-alignment 0.9
```

This package downloads the prebuilt `serum` binary for your platform (via per-platform
`optionalDependencies`) and runs it. Alternatively install from source: `cargo install serum-cli`.

Docs: https://serum.claudeskillspro.com · Source: https://github.com/claudeskillspro/serum · MIT.
