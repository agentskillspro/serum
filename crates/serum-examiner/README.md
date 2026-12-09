# serum-examiner

**Grade an LLM's answer against a reference with any model as the judge, or a deterministic mock for tests.**

```rust,no_run
use serum_examiner::{Examiner, JudgeRequest, LlmExaminer};

# async fn run() -> Result<(), serum_examiner::ExaminerError> {
let judge = LlmExaminer::new(serum_llm::LlmClient::from_env(), "anthropic/claude-sonnet-5-5");
let verdict = judge
    .judge(&JudgeRequest::new(
        "Can I return opened headphones?",
        "No, opened headphones cannot be returned.",
        "Sorry, once opened they can't be returned.",
    ))
    .await?;
println!("{}/10 — {}", verdict.score, verdict.reasoning);
# Ok(()) }
```

Use `MockExaminer` (word overlap, no network) for fast, deterministic unit tests. The judge works
with every [`serum-llm`](https://crates.io/crates/serum-llm) provider. Part of
[serum](https://github.com/agentskillspro/serum).

License: MIT
