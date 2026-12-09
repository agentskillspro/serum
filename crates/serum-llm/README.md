# serum-llm

One async client for 13 LLM providers (Anthropic, OpenAI, Gemini, Groq, Mistral, DeepSeek, Together, Perplexity, xAI, OpenRouter, Fireworks, Azure OpenAI, Ollama) using litellm-style `provider/model` strings. Timeouts, retries with backoff on 429/5xx, and keys only ever sent in headers.

Part of [Serum](https://github.com/agentskillspro/serum), the behavioral testing tool for LLMs and agents.
Most people want the CLI: `cargo install serum-cli`, then `serum doctor`.
See the [main README](https://github.com/agentskillspro/serum#readme) and the [docs](https://serum.agentskillspro.com/docs/).

License: MIT
