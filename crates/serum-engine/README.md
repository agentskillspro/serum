# serum-engine

Runs a battery of probes against a candidate (a model, a program, or replayed answers), grades each answer with an Examiner, and aggregates an AQ scorecard. Bounded concurrency; one failing probe never sinks a run.

Part of [Serum](https://github.com/agentskillspro/serum), the behavioral testing tool for LLMs and agents.
Most people want the CLI: `cargo install serum-cli`, then `serum doctor`.
See the [main README](https://github.com/agentskillspro/serum#readme) and the [docs](https://serum.agentskillspro.com/docs/).

License: MIT
