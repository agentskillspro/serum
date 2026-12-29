# Roadmap

What serum does next, in rough order. Each item says what you'll be able to do. There are no dates;
follow the [issues](https://github.com/agentskillspro/serum/issues) for progress, and open one if
something here matters to you.

## Shipped in 0.1

- **Pick a model for your domain.** `serum compare` on six bundled batteries or your own.
- **Gate CI on behavior.** `--min-aq` (exit 2) and JUnit output.
- **Test your own agent or app.** `--cmd`.
- **Prove results.** Ed25519-signed scorecards, verifiable offline and in the browser.
- **Run it anywhere.** 13 providers or a local Ollama, all from one CLI with no account.

## Next

1. **Objective verifiers per probe.** Score a probe by exact answer, JSON field match, regex,
   or a command's exit code instead of (or alongside) the LLM judge. For extraction, code and
   classification you'll get ground-truth scores with no judge bias. See
   [gaming resistance](docs/gaming-resistance.md).
2. **Repeated runs and stability.** `--runs N` reports the AQ spread across runs, so you know
   whether a 2-point difference between models is real.
3. **Agentic tasks.** Multi-step tasks that run through `--cmd` in a scratch workspace and are
   checked by a verifier at the end ("extract every indemnification clause to JSON; diff against
   gold"). This tests agents the way users meet them.
4. **Item calibration.** Measure each probe's difficulty and how well it separates models, flag
   probes that don't discriminate, and suggest replacements.
5. **More providers.** Google Vertex. [Amazon Bedrock](README.md#amazon-bedrock) is available on the development branch.
6. **Pre-registered runs.** Commit to a battery, judge and model list before running, so a signed
   result also proves which runs were planned (closing the selective-reporting gap).

## Later

- Agent-harness adapters beyond `--cmd` (capture tool calls and traces, not just the final answer).
- Battery authoring help: draft probes from your own documents, then review them by hand.
- Skill-aware assessment: measure how much a skill bundle actually improves a model on your battery.

Have a use case this doesn't cover? [Open an issue](https://github.com/agentskillspro/serum/issues/new).
