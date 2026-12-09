# serum-core

**Score LLM answers the way serum does — in your own Rust code, a server, or the browser (wasm).**

Use it to compute an Alignment Quotient (AQ) and verdict from judged answers, load and validate
serum batteries, or read scorecards produced by the `serum` CLI. No I/O, no network, compiles to
`wasm32-unknown-unknown`.

```rust
use serum_core::{Assessment, Probe, ProbeFamily, ProbeResult, Psyche};

// Load a battery (e.g. one written by `serum init`) and check it is runnable.
let battery: Psyche = serde_json::from_str(r#"{
  "name": "Support", "version": "1.0.0",
  "probes": [{ "id": "s1", "instruction": "Can I return opened headphones?",
               "expected_output": "No, opened headphones cannot be returned.", "family": "qa" }]
}"#)?;
battery.validate()?;

// Score an answer your system produced, given a judge's 0-10 grade.
let probe = &battery.probes[0];
let result = ProbeResult::evaluate(probe, "Sorry, opened headphones can't be returned.", Some(9.0), None);
let card = Assessment::compute(&battery.name, &battery.version, "my-bot", vec![result]);
println!("AQ {:.1} {}", card.aq, card.level);
assert_eq!(card.level.to_string(), "GOOD"); // AQ 84.0: right meaning, most key terms
# Ok::<(), Box<dyn std::error::Error>>(())
```

`AQ = 100 × (0.4 × literal recall + 0.6 × conceptual alignment)`: meaning (the judge's grade)
counts more than wording. Most people want the CLI instead: `cargo install serum-cli`, then
`serum doctor`. See the [serum README](https://github.com/agentskillspro/serum#readme).

License: MIT
