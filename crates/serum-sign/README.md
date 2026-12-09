# serum-sign

Signed, offline-verifiable scorecards for [Serum](https://github.com/agentskillspro/serum).

Wraps any JSON payload in an Ed25519 signature over its RFC 8785 canonical form, so a
scorecard can be checked by anyone, anywhere, with no network or account:

```rust
use serum_sign::{SignedEnvelope, SigningKey};

let key = SigningKey::generate()?;
let envelope = SignedEnvelope::sign(serde_json::json!({"aq": 86.0}), &key)?;
envelope.verify()?;                                   // untampered?
envelope.verify_with_key(&key.public_key_hex())?;     // and signed by this key?
# Ok::<(), serum_sign::SignError>(())
```

Most people use this through the CLI: `serum keygen`, `serum assess … --sign`, `serum verify`.
See the [main README](https://github.com/agentskillspro/serum#readme).

License: MIT
