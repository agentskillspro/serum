# Security policy

## Reporting a vulnerability

Please email **security@agentskillspro.com** with a description and, if possible, a reproduction.
Do not open a public issue for security problems. We aim to acknowledge reports within two
business days and to ship a fix or mitigation for confirmed issues within 30 days.

## Scope notes

- **API keys** are read from the environment and sent only to the provider you selected, in
  request headers. They are never written to disk or included in scorecards or error messages.
- **Signing keys** (`serum keygen`) are stored with owner-only permissions (0600) in your config
  directory, or read from `SERUM_SIGNING_KEY`. A signed scorecard proves integrity and, when you
  pin the public key with `serum verify --pubkey`, who signed it. It does not prove the run was
  honest: whoever holds the key can sign any result.
- **`--cmd`** runs the command you give it through your shell, once per probe. Only pass commands
  you trust.
- serum makes network requests only to the model providers you use, a local Ollama daemon (for
  `doctor` and auto-selection), the public battery registry (`batteries list --remote` / `pull`),
  and AgentSkillsPro (`login` / `publish` / `leaderboard` / `whoami`). `--offline` disables all of them.

## Supported versions

Security fixes go into the latest release.
