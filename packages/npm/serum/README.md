# @agentskillspro/serum

**Know which LLM to ship for your domain, catch behavior regressions in CI, and test your own agent. Everything runs on your machine; no account needed.**

This package installs the prebuilt `serum` binary for your platform (Linux, macOS, Windows; x64/arm64). It's the same tool as `cargo install serum-cli`.

```bash
npx @agentskillspro/serum doctor          # which providers are ready + the next command
```

```bash
# Rank models on a built-in domain battery (legal, finance, medical, code-review,
# customer-support, data-extraction)
npx @agentskillspro/serum compare legal -m openai/gpt-4o-mini -m anthropic/claude-sonnet-5-5

# Fail CI when behavior regresses
npx @agentskillspro/serum assess customer-support -m openai/gpt-4o-mini --min-aq 80 --format junit --out serum.xml

# Test your own agent or app: each probe goes to stdin, stdout is the answer
npx @agentskillspro/serum assess legal --cmd "node my-agent.js"

# Sign a scorecard so anyone can verify it offline
npx @agentskillspro/serum keygen
npx @agentskillspro/serum assess finance -m openai/gpt-4o-mini --sign --out finance.signed.json
npx @agentskillspro/serum verify finance.signed.json
```

Works with 14 providers through your own credentials (Anthropic, OpenAI, Gemini, Groq, Mistral, DeepSeek, xAI, Perplexity, Fireworks, OpenRouter, Together, Azure OpenAI, Ollama, [Amazon Bedrock](https://github.com/agentskillspro/serum#amazon-bedrock)).

Docs, playground and the full README: **https://serum.agentskillspro.com** · https://github.com/agentskillspro/serum

Set `SERUM_BINARY=/path/to/serum` to use a locally built binary instead of the bundled one.

MIT © AgentSkillsPro
