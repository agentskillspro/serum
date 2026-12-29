# serum — guide for AI agents and scripts

serum tests how an LLM, or any program you can run from a shell, **behaves in a domain**. It runs a
battery of probes, an LLM judge grades every answer against a reference answer, and it reports an
**Alignment Quotient (AQ, 0–100)**: EXCELLENT > 85, GOOD > 75, MODERATE > 60, POOR > 40, else CRITICAL.
`AQ = 100 × (0.4 × literal recall + 0.6 × judge grade / 10)`.

## Rules

1. **Use `--json`.** Every command that reports something supports it (`doctor`, `batteries list|show`,
   `assess`, `compare`, `verify`, `report --format json`, and `--dry-run`). Output is one JSON document
   on stdout; notes and progress go to stderr.
2. **Exit codes:** `0` success · `1` error (bad input, provider failure, nothing scored, verification
   failed) · `2` a `--min-aq` gate failed (the run itself completed and its JSON is on stdout).
   With `--json`, errors also print `{"error": "...", "exit_code": 1}` on stdout.
3. **Check before you spend.** Live runs call real providers with the user's API keys and can take
   minutes. Run `serum doctor --json`, then the same command with `--dry-run --json`, and ask the user
   before a large paid run.
4. **Never guess flags or batteries.** `serum <command> --help`; `serum batteries list --json`.
5. **Read `mode`.** Only `live` (a model or command answered now) and `replay` (`--responses`) are
   measurements. `mock` is the built-in demo candidate. `judge: "mock-examiner"` means word-overlap
   grading (offline or no key), not a meaning-aware judge.

## Recipes

### What can I run? (providers, keys, local Ollama)

    serum doctor --json
    → {"providers": [{"provider", "ready", "default_model", "detail"}], "default_model", "judge", "signing_key"}

Models are `provider/model`: `anthropic/claude-sonnet-5-5`, `openai/gpt-4o-mini`, `gemini/gemini-2.5-flash`,
`groq/llama-3.3-70b-versatile`, `ollama/llama3.2` (local, no key; must be pulled), and mistral, deepseek,
xai, perplexity, fireworks, openrouter, together, azure. With no ready provider, `assess` falls back to the
mock (labelled). `--offline` never calls a model provider.

Select Amazon Bedrock explicitly with `--model bedrock/amazon.nova-lite-v1:0` or
`--judge bedrock/<model-id>`. Set `AWS_REGION`, `AWS_ACCESS_KEY_ID`, `AWS_SECRET_ACCESS_KEY`
and, for temporary credentials, `AWS_SESSION_TOKEN`. `doctor` checks these variables locally.
Bedrock never becomes the automatic candidate or judge. A live assessment signs billable
Converse requests with these credentials.

### Validate a run and see where data goes (calls nothing)

    serum compare legal -m openai/gpt-4o-mini -m ollama/llama3.2 --judge anthropic/claude-sonnet-5-5 --dry-run --json
    → {"dry_run": true, "valid": true, "battery": {...}, "candidates": [{"kind", "label", "destination"}],
       "judge": {"kind", "model", "destination"}, "ready": bool, "warnings": [...], "data_flow": "..."}

Exit 0 with `"valid": true` means the command is correct (battery, every model string, flags) —
that is what "prove the command works" means without keys. `"ready": false` only says the keys or
local models it needs are missing *here* (see `warnings`); do not fake keys to make it true.

The candidate receives each probe's instruction and input; the judge also receives the reference
answer and the candidate's answer. When every candidate is `ollama/…`, a local Ollama judge is preferred.

### Pick the better model for a domain

    serum compare <battery> -m <provider/model> -m <provider/model> [--judge <provider/model>] --json [--out ranking.json]
    → {"psyche", "psyche_version", "caveats": [...], "ranking": [<scorecard>, ...]}   (best first)

`caveats` lists reasons not to trust the order yet (top two within 5 AQ, or fewer than 10 probes
scored): results vary run to run, so report them to the user instead of declaring a winner. Add
`--format markdown --out ranking.md` for a table a human can read. Built-in batteries: `legal`,
`finance`, `medical`, `code-review`, `customer-support`, `data-extraction` (14 probes each) and `demo`
(3 general probes, for a fast first run). Use a judge from a different model family than the candidates.

### Score one candidate

    serum assess <battery> (-m <provider/model> | --cmd "<shell command>" | --responses answers.json) --json
    → <scorecard> = {"psyche", "psyche_version", "candidate", "mode", "judge", "aq", "level",
       "literal_recall", "conceptual_alignment", "errors", "notes",
       "probe_results": [{"probe_id", "family", "examiner_score", "literal_recall", "literal_match",
                          "response", "judge_reasoning", "error"}]}

Every field listed above is always present (`null` when empty). `--responses` takes a JSON object
mapping probe id → answer. `serum report run.json` re-renders saved
results (`--format text|markdown|junit|json`).

### Test the user's own agent or app

    serum assess <battery> --cmd "python my_agent.py" --json

Each probe is written to the command's stdin (instruction, plus `\n\nInput:\n…` when the probe has
input); its stdout is the answer. `SERUM_PROBE_ID`, `SERUM_PROBE_FAMILY` and `SERUM_PROBE_SYSTEM` (the probe's system prompt, empty when none) are set. One deadline per
call (`--cmd-timeout`, default 120 s); a timeout kills the whole process tree. To test a prompt or agent
change, gate on `--cmd`, not on the raw model.

### Write a battery for the user's product

    serum init my-battery.json --vertical support     # starter file with 4 example probes
    serum batteries show my-battery.json --json        # validates; exit 1 with the reason if invalid

    {"name": "...", "version": "1.0.0", "vertical": "support", "description": "...",
     "system": "(optional) the product's system prompt, sent to the candidate with every probe",
     "probes": [{"id": "support-01", "family": "qa", "instruction": "...", "input": "(optional)",
                 "system": "(optional) overrides the battery's system prompt for this probe",
                 "expected_output": "the answer a domain expert would sign off on"}]}

Families: `qa`, `extraction`, `concept`, `compression`, `decompression`, `adversarial` (prompt injection
inside the input), `refusal_shape` (requests the product must decline), `tool_selection`. Ids must be
unique; `instruction` and `expected_output` are required. `system` is sent to a model candidate as a
system message (and to `--cmd` as `SERUM_PROBE_SYSTEM`); it is not sent to the judge. Keep reference answers short and unambiguous.

### Gate CI on behavior

    serum assess <battery> --cmd "./bot.sh" --judge anthropic/claude-sonnet-5-5 --min-aq 70 --format junit --out serum.xml

Exit 2 when AQ < 70 or any probe errored (add `--allow-partial` to accept partial runs). `--min-aq`
refuses to pass on the mock candidate, or on a mock judge serum fell back to (pass `--offline` to gate on
the deterministic judge on purpose). The JUnit report has an `AQ >= N` gate test case plus one test case
per probe (failing below judge score 7/10). Validate the exact command locally with `--dry-run`.

GitHub Actions (no self-hosted runner needed; the action installs serum):

    jobs:
      behavior:
        runs-on: ubuntu-latest
        steps:
          - uses: actions/checkout@v4
          - uses: agentskillspro/serum@main        # installs the serum CLI
          - run: serum assess customer-support --cmd ./bot.sh --judge anthropic/claude-sonnet-5-5 --min-aq 70 --format junit --out serum.xml
            env:
              ANTHROPIC_API_KEY: ${{ secrets.ANTHROPIC_API_KEY }}
          - uses: actions/upload-artifact@v4
            if: always()
            with: { name: serum-report, path: serum.xml }

Other CI: `cargo install --locked --git https://github.com/agentskillspro/serum serum-cli` (works before the first release), or, once
0.1.0 is released, `cargo install serum-cli`, `npm i -g @agentskillspro/serum` or a binary from
https://github.com/agentskillspro/serum/releases.

### Sign and verify results

    serum keygen                                  # once; or set SERUM_SIGNING_KEY (hex) in CI
    serum assess <battery> -m <model> --sign --out run.signed.json
    serum verify run.signed.json [--pubkey <public key or key id>] [--battery <name|path>] --json
    → {"valid", "signer_matches", "battery_matches", "key_id", "signed_at", "psyche", "psyche_version",
       "candidate", "mode", "judge", "aq", "level", "battery_sha256", "error"}

`valid` = signature intact. `signer_matches` / `battery_matches` are `null` unless you asked. Score
fields are only filled when `valid` is true. Exit 0 only when every requested check passed.

## Use serum as MCP tools

    serum mcp        # stdio MCP server: doctor, list_batteries, show_battery, plan, assess, compare,
                     # verify, init_battery, report

    claude mcp add serum -- serum mcp
    codex mcp add serum -- serum mcp
    # any MCP client: {"command": "serum", "args": ["mcp"]}

Tool results carry the same JSON as the CLI plus `exit_code`, `command` and `notes`; `assess`/`compare`
with `min_aq` add `gate: {"min_aq", "passed"}`.

## Paste into a project's AGENTS.md

    ## Behavior tests (serum)
    - Run `serum guide` for the full reference; always use `--json` and check exit codes (2 = gate failed).
    - `serum doctor --json` shows usable providers; `--dry-run --json` validates a run without calling anything.
    - Our battery: <path>. Gate: `serum assess <path> --cmd "<how to run our app>" --min-aq <N> --judge <model>`.
