# serum-llm

**Call 13 LLM providers through one `provider/model` string, with timeouts and retries already handled.**

Swap `openai/gpt-4o-mini` for `anthropic/claude-sonnet-5-5`, `gemini/gemini-2.5-flash` or a local
`ollama/llama3.2` without touching your code. Keys come from the usual environment variables
(`OPENAI_API_KEY`, `ANTHROPIC_API_KEY`, `GEMINI_API_KEY`, …).

```rust,no_run
use serum_llm::{ChatMessage, LlmClient};

# async fn run() -> Result<(), serum_llm::LlmError> {
let client = LlmClient::from_env();
let reply = client
    .complete("openai/gpt-4o-mini", &[ChatMessage::user("Summarize RFC 8785 in one line.")])
    .await?;
println!("{} ({:?} output tokens)", reply.text, reply.output_tokens);
# Ok(()) }
```

What you get for free:

- **Reliability:** request timeouts (`SERUM_HTTP_TIMEOUT_SECS`, default 120) and retries with
  backoff on 429/5xx/timeouts that honour `Retry-After` (`SERUM_MAX_RETRIES`, default 3).
- **Safety:** keys are only sent in headers and never appear in error messages.
- **Providers:** `anthropic`, `openai`, `gemini`, `groq`, `mistral`, `deepseek`, `xai`, `perplexity`,
  `fireworks`, `openrouter`, `together`, `azure`, `ollama`. AWS Bedrock and Google Vertex are planned.

Part of [serum](https://github.com/agentskillspro/serum), the CLI that tells you which LLM to ship for your domain.

License: MIT
