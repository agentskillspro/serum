# serum-sign

**Share an evaluation result that anyone can verify offline, where editing a single number breaks the signature.**

```rust
use serum_sign::{SignedEnvelope, SigningKey};

let key = SigningKey::generate()?;
let envelope = SignedEnvelope::sign(serde_json::json!({"aq": 86.0, "candidate": "gpt-4o-mini"}), &key)?;

envelope.verify()?;                               // untampered?
envelope.verify_with_key(&key.public_key_hex())?; // and signed by this key?
# Ok::<(), serum_sign::SignError>(())
```

Ed25519 over the RFC 8785 canonical JSON form, so key order and whitespace don't matter.
With `default-features = false` it compiles to wasm for in-browser verification. Most people
use it through the CLI: `serum keygen`, `serum assess … --sign`, `serum verify`. Part of
[serum](https://github.com/agentskillspro/serum).

License: MIT
