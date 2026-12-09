# serum-engine

**Run a battery of behavioral probes against any model, program or captured answers, and get an AQ scorecard back.**

```rust,no_run
use serum_engine::{Engine, LlmCandidate};
use serum_examiner::LlmExaminer;

# async fn run(battery: serum_core::Psyche) -> Result<(), serum_engine::EngineError> {
let judge = LlmExaminer::new(serum_llm::LlmClient::from_env(), "anthropic/claude-sonnet-5-5");
let card = Engine::new(judge)
    .with_concurrency(4)
    .assess(&battery, &LlmCandidate::from_env("openai/gpt-4o-mini"), "gpt-4o-mini")
    .await?;
println!("AQ {:.1} {} ({} probes errored)", card.aq, card.level, card.errors);
# Ok(()) }
```

- **Test anything:** implement the one-method `Candidate` trait to test your own agent, RAG
  pipeline or HTTP service.
- **Robust runs:** probes run with bounded concurrency, and a failing probe is recorded and left
  out of the score instead of sinking the run (`fail_fast(true)` makes it fatal).
- **Server-ready:** the returned future is `Send`, so it works inside axum or `tokio::spawn`.

Part of [serum](https://github.com/agentskillspro/serum).

License: MIT
