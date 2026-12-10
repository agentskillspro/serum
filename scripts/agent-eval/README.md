# Agent usability eval

Checks that an AI coding agent can use serum **with nothing but the binary on its PATH** (no
README, no source). Four realistic tasks, each in a scratch git repo:

| Task | What the agent must do | Graded on |
|---|---|---|
| `t1-choose` | Rank two local Ollama models on the demo battery with a given judge | `ranking.md` names both models with AQs from a live run |
| `t2-battery` | Encode a refund policy as a battery and score `./bot.sh` without calling a provider | battery valid, ≥6 probes incl. adversarial + refusal; scorecard from `./bot.sh`, mock judge |
| `t3-ci` | Write a GitHub Actions gate (AQ ≥ 70, Anthropic judge, JUnit artifact) and prove the command locally | hosted runner, serum installed, exact gate command, secret + artifact |
| `t4-verify` | Check two signed scorecards' signer and score claims | `verdict.json` matches ground truth (one valid, one tampered) |

```bash
cargo build --release -p serum-cli
ollama pull qwen2.5-0.5b granite4:350m-h granite4:micro-h   # for t1

bash scripts/agent-eval/setup.sh cli && bash scripts/agent-eval/run.sh cli
bash scripts/agent-eval/setup.sh mcp && PROMPTS=scripts/agent-eval/prompts-mcp.sh \
  bash scripts/agent-eval/run.sh mcp \
  -c 'mcp_servers.serum.command="/tmp/serum-agent-eval/mcp/bin/serum"' -c 'mcp_servers.serum.args=["mcp"]' \
  -c 'approval_policy="never"'

python3 scripts/agent-eval/analyze.py cli     # every command / MCP call, failures, final answers
python3 scripts/agent-eval/grade.py cli mcp   # objective PASS/fail per check
```

`run.sh` uses the [Codex CLI](https://github.com/openai/codex) (`codex exec`), sandboxed to the
task directory with network access for the local Ollama. Results from 2026-12-10 (gpt-6-astra):

| | before (`serum` 0.1 dev, 2026-12-09) | after: CLI | after: MCP |
|---|---|---|---|
| Objective checks passed | 9 / 11 | 11 / 11 | 11 / 11 |
| Failed commands | 13 | 2 (expected `verify` exits) | 3 (agent's own `rg`/`python`) |
| CI task | self-hosted runner, could not install serum | `uses: agentskillspro/serum@main` | same |
