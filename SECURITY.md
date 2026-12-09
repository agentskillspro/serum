# Security policy

## Reporting a vulnerability

Please email **security@agentskillspro.com** with a description and, if possible, a reproduction.
Do not open a public issue for security problems. We aim to acknowledge reports within two
business days and to ship a fix or mitigation for confirmed issues within 30 days.

## Scope notes

- **API keys** are read from the environment and sent only to the provider you selected, in
  request headers. They are never written to disk or included in scorecards or error messages.
- **Signing keys** (`serum keygen`) and AgentSkillsPro credentials are written atomically with
  owner-only permissions (0600), replacing any looser existing file and refusing symlinks; the
  key can also come from `SERUM_SIGNING_KEY`. A signed scorecard proves integrity and, when you
  pin the public key with `serum verify --pubkey`, who signed it. It does not prove the run was
  honest: whoever holds the key can sign any result.
- **`--cmd`** runs the command you give it through your shell, once per probe, under one deadline
  (`--cmd-timeout`); on timeout the whole process tree is killed. Only pass commands
  you trust.
- serum makes network requests only to the model providers you use, a local Ollama daemon (for
  `doctor` and auto-selection), the public battery registry (`batteries list --remote` / `pull`),
  and AgentSkillsPro (`login` / `publish` / `leaderboard` / `whoami`). `--offline` disables model
  calls (a `--cmd` program you run can still use the network on its own).
- **What a run sends:** each probe's instruction and input go to the candidate; the judge also
  receives the reference answer and the candidate's answer. `--dry-run` prints the resolved
  candidate and judge and their hosts without calling anything, and every run prints that plan
  to stderr first. When every candidate is a local Ollama model, serum prefers a local judge.
- **Redirects are never followed** for model or AgentSkillsPro requests, so API keys cannot be
  replayed to another host, and provider error bodies are clipped with configured keys redacted.
- **Signatures:** verification is strict (weak keys and non-canonical signatures are rejected),
  and payload integers beyond 2^53 are refused because JSON canonicalization cannot represent
  them exactly.

## Supported versions

Security fixes go into the latest release.
