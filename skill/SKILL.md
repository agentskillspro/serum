---
name: serum
description: Test how an LLM or the user's own agent/app behaves in a domain (legal, finance, medical, customer support, code review, data extraction, or a custom battery), pick the better model, gate CI on behavior regressions, and verify signed scorecards, using the serum CLI. Use when the user asks which model to use for a task or domain, wants to evaluate or benchmark an LLM or agent, add an LLM behavior/regression check to CI, write evaluation probes, or check a serum scorecard.
---

# serum

serum is a CLI that runs a battery of behavioral probes against a model or a shell command, has an
LLM judge grade each answer against a reference, and reports an AQ score (0–100). Run it with Bash.
If `serum` isn't installed, install it with `brew install agentskillspro/tap/serum` or
`cargo install --locked --git https://github.com/agentskillspro/serum serum-cli` (the npm and crates.io packages are not
published yet).

Start with `serum guide`: it is the complete reference (JSON shapes, exit codes, CI, MCP). The
essentials:

1. **Always use `--json`** and check the exit code: 0 ok, 1 error, 2 a `--min-aq` gate failed.
2. **See what can run:** `serum doctor --json` (providers with keys, local Ollama models).
3. **Validate before spending:** add `--dry-run --json` to any `assess`/`compare` command. It checks
   every model string and battery and shows which host receives what, without calling anything.
   Live runs use the user's API keys; ask before large paid runs.
4. **Pick a model:** `serum compare <battery> -m <provider/model> -m <provider/model> --judge <provider/model> --json`.
   Built-in batteries: `serum batteries list --json`. Use a judge from a different model family.
5. **Test the user's app:** `serum assess <battery> --cmd "<command that reads a question on stdin and prints the answer>" --json`.
6. **Custom battery:** `serum init file.json --vertical <slug>`, edit the probes, then
   `serum batteries show file.json --json` to validate.
7. **CI gate:** `serum assess <battery> --cmd "<app>" --judge <model> --min-aq <N> --format junit --out serum.xml`.
   In GitHub Actions, install with `uses: agentskillspro/serum@main` (see `serum guide`).
8. **Verify a signed scorecard:** `serum verify <file> --pubkey <key> --json` → `valid`, `signer_matches`, `aq`, `candidate`.

A scorecard's `mode` must be `live` or `replay` to count as a measurement; `mock` is a demo.
`judge: "mock-examiner"` means word-overlap grading, not a meaning-aware judge.

Always show the user the command you ran and the key numbers (AQ, verdict, errors).
