//! # serum-sign
//!
//! Signed, offline-verifiable scorecards for [Serum](https://github.com/agentskillspro/serum).
//!
//! A [`SignedEnvelope`] wraps any JSON payload (Serum puts the scorecard, the
//! battery hash and the tool version in it) with an Ed25519 signature over the
//! payload's **RFC 8785 canonical JSON** form. Anyone holding the envelope can
//! check it with [`SignedEnvelope::verify`] — no network, no account, no Serum
//! service involved. Pin the signer's public key with
//! [`SignedEnvelope::verify_with_key`] to also prove *who* signed it.
//!
//! ```
//! # #[cfg(feature = "keygen")] {
//! use serum_sign::{SignedEnvelope, SigningKey};
//!
//! let key = SigningKey::generate().unwrap();
//! let payload = serde_json::json!({"aq": 86.0, "level": "EXCELLENT"});
//! let envelope = SignedEnvelope::sign(payload, &key).unwrap();
//! assert!(envelope.verify().is_ok());
//! assert!(envelope.verify_with_key(&key.public_key_hex()).is_ok());
//! # }
//! ```
//!
//! The crate is wasm-compatible with `default-features = false` (verification
//! only, no OS randomness needed).

use ed25519_dalek::Signer;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use thiserror::Error;

/// The envelope format identifier written into every signed scorecard.
pub const FORMAT: &str = "serum.signed/v1";

/// The only signature algorithm this format uses.
pub const ALG: &str = "ed25519";

/// Errors raised while signing or verifying.
#[derive(Debug, Error, PartialEq, Eq)]
#[non_exhaustive]
pub enum SignError {
    /// The envelope's `format` is not one this version understands.
    #[error("unsupported envelope format `{0}` (expected `{FORMAT}`)")]
    UnsupportedFormat(String),
    /// The signature algorithm is not Ed25519.
    #[error("unsupported signature algorithm `{0}` (expected `{ALG}`)")]
    UnsupportedAlg(String),
    /// A key or signature was not valid hex of the right length.
    #[error("malformed {0}")]
    Malformed(&'static str),
    /// The payload could not be canonicalized.
    #[error("could not canonicalize payload: {0}")]
    Canonicalize(String),
    /// The `key_id` does not match the embedded public key.
    #[error("key id does not match the embedded public key")]
    KeyIdMismatch,
    /// The embedded public key is a small-order ("weak") key, which cannot
    /// make a signature tamper-evident.
    #[error("the signing key is a weak (small-order) key and cannot be trusted")]
    WeakKey,
    /// The envelope was signed by a different key than the one expected.
    #[error("signed by a different key (expected {expected}, found {found})")]
    WrongSigner {
        /// The key id the caller pinned.
        expected: String,
        /// The key id in the envelope.
        found: String,
    },
    /// The signature does not match the payload — it was altered after signing.
    #[error("signature does not match: the scorecard was modified after it was signed")]
    BadSignature,
    /// Key generation could not read OS randomness.
    #[error("could not generate a key: {0}")]
    Random(String),
}

/// An Ed25519 signing key (the 32-byte seed).
pub struct SigningKey(ed25519_dalek::SigningKey);

impl std::fmt::Debug for SigningKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Never print the secret.
        f.debug_struct("SigningKey")
            .field("key_id", &self.key_id())
            .finish_non_exhaustive()
    }
}

impl SigningKey {
    /// Generate a fresh key from OS randomness.
    #[cfg(feature = "keygen")]
    pub fn generate() -> Result<Self, SignError> {
        let mut seed = [0u8; 32];
        getrandom::fill(&mut seed).map_err(|e| SignError::Random(e.to_string()))?;
        Ok(SigningKey(ed25519_dalek::SigningKey::from_bytes(&seed)))
    }

    /// Load a key from its 64-character hex seed (surrounding whitespace ignored).
    pub fn from_hex(hex: &str) -> Result<Self, SignError> {
        let bytes = decode_hex::<32>(hex.trim()).ok_or(SignError::Malformed("signing key"))?;
        Ok(SigningKey(ed25519_dalek::SigningKey::from_bytes(&bytes)))
    }

    /// The secret seed as hex — what goes in the key file. Handle with care.
    pub fn to_hex(&self) -> String {
        encode_hex(self.0.as_bytes())
    }

    /// The public key as hex — safe to share; verifiers pin this.
    pub fn public_key_hex(&self) -> String {
        encode_hex(self.0.verifying_key().as_bytes())
    }

    /// A short, stable identifier for the public key.
    pub fn key_id(&self) -> String {
        key_id_for(self.0.verifying_key().as_bytes())
    }
}

/// The signature block of a [`SignedEnvelope`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Signature {
    /// Always [`ALG`].
    pub alg: String,
    /// First 16 hex chars of `sha256(public_key)`.
    pub key_id: String,
    /// The signer's Ed25519 public key, hex.
    pub public_key: String,
    /// The Ed25519 signature over the canonical payload, hex.
    pub value: String,
}

/// A JSON payload plus an Ed25519 signature over its canonical form.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SignedEnvelope {
    /// Always [`FORMAT`].
    pub format: String,
    /// The signed content.
    pub payload: Value,
    /// Who signed it, and the signature.
    pub signature: Signature,
}

impl SignedEnvelope {
    /// Sign `payload` with `key`.
    pub fn sign(payload: Value, key: &SigningKey) -> Result<Self, SignError> {
        let message = canonical_bytes(&payload)?;
        let sig = key.0.sign(&message);
        Ok(SignedEnvelope {
            format: FORMAT.to_string(),
            payload,
            signature: Signature {
                alg: ALG.to_string(),
                key_id: key.key_id(),
                public_key: key.public_key_hex(),
                value: encode_hex(&sig.to_bytes()),
            },
        })
    }

    /// Check the envelope is intact: the signature matches the payload under
    /// the embedded public key. This proves the payload was not modified, not
    /// who signed it — use [`SignedEnvelope::verify_with_key`] for that.
    pub fn verify(&self) -> Result<(), SignError> {
        if self.format != FORMAT {
            return Err(SignError::UnsupportedFormat(self.format.clone()));
        }
        if self.signature.alg != ALG {
            return Err(SignError::UnsupportedAlg(self.signature.alg.clone()));
        }
        let pk_bytes = decode_hex::<32>(&self.signature.public_key)
            .ok_or(SignError::Malformed("public key"))?;
        if key_id_for(&pk_bytes) != self.signature.key_id {
            return Err(SignError::KeyIdMismatch);
        }
        let public = ed25519_dalek::VerifyingKey::from_bytes(&pk_bytes)
            .map_err(|_| SignError::Malformed("public key"))?;
        // Small-order ("weak") keys can validate one signature for many
        // messages, which would make a scorecard editable without detection.
        if public.is_weak() {
            return Err(SignError::WeakKey);
        }
        let sig_bytes =
            decode_hex::<64>(&self.signature.value).ok_or(SignError::Malformed("signature"))?;
        let sig = ed25519_dalek::Signature::from_bytes(&sig_bytes);
        let message = canonical_bytes(&self.payload)?;
        public
            .verify_strict(&message, &sig)
            .map_err(|_| SignError::BadSignature)
    }

    /// [`SignedEnvelope::verify`], and also require that the signer is the
    /// holder of `public_key_or_id`.
    ///
    /// Pass the full 64-hex-character public key for a full-strength check:
    /// the key bytes are compared directly. A 16-character key id is also
    /// accepted as a convenience, but it is a 64-bit fingerprint and so a
    /// weaker guarantee.
    pub fn verify_with_key(&self, public_key_or_id: &str) -> Result<(), SignError> {
        self.verify()?;
        let wanted = public_key_or_id.trim().to_ascii_lowercase();
        let matches = match decode_hex::<32>(&wanted) {
            Some(pk) => decode_hex::<32>(&self.signature.public_key) == Some(pk),
            None => wanted == self.signature.key_id,
        };
        if !matches {
            let expected = match decode_hex::<32>(&wanted) {
                Some(pk) => key_id_for(&pk),
                None => wanted,
            };
            return Err(SignError::WrongSigner {
                expected,
                found: self.signature.key_id.clone(),
            });
        }
        Ok(())
    }
}

/// The largest integer JSON numbers can carry exactly (2^53 - 1). RFC 8785
/// serializes numbers as IEEE-754 doubles, so larger integers would be
/// rounded and two different payloads could share one signature.
pub const MAX_SAFE_INTEGER: u64 = (1 << 53) - 1;

/// The RFC 8785 (JCS) canonical serialization of `value` — the exact bytes
/// that are signed. Fails on integers outside ±[`MAX_SAFE_INTEGER`]; carry
/// such identifiers as strings.
pub fn canonical_bytes(value: &Value) -> Result<Vec<u8>, SignError> {
    check_numbers(value)?;
    serde_json_canonicalizer::to_vec(value).map_err(|e| SignError::Canonicalize(e.to_string()))
}

fn check_numbers(value: &Value) -> Result<(), SignError> {
    match value {
        Value::Number(n) => {
            let unsafe_int = n.as_u64().is_some_and(|v| v > MAX_SAFE_INTEGER)
                || n.as_i64()
                    .is_some_and(|v| v.unsigned_abs() > MAX_SAFE_INTEGER);
            if unsafe_int {
                return Err(SignError::Canonicalize(format!(
                    "integer {n} cannot be represented exactly; use a string"
                )));
            }
            Ok(())
        }
        Value::Array(items) => items.iter().try_for_each(check_numbers),
        Value::Object(map) => map.values().try_for_each(check_numbers),
        _ => Ok(()),
    }
}

/// Lower-case hex `sha256` of `bytes` — used for battery fingerprints.
pub fn sha256_hex(bytes: &[u8]) -> String {
    encode_hex(&Sha256::digest(bytes))
}

fn key_id_for(public_key: &[u8]) -> String {
    sha256_hex(public_key)[..16].to_string()
}

fn encode_hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push(DIGITS[(b >> 4) as usize] as char);
        out.push(DIGITS[(b & 0x0f) as usize] as char);
    }
    out
}

fn decode_hex<const N: usize>(s: &str) -> Option<[u8; N]> {
    let s = s.as_bytes();
    if s.len() != N * 2 {
        return None;
    }
    let nibble = |c: u8| match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        b'A'..=b'F' => Some(c - b'A' + 10),
        _ => None,
    };
    let mut out = [0u8; N];
    for (i, byte) in out.iter_mut().enumerate() {
        *byte = (nibble(s[2 * i])? << 4) | nibble(s[2 * i + 1])?;
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn fixed_key() -> SigningKey {
        SigningKey::from_hex(&"07".repeat(32)).unwrap()
    }

    #[test]
    fn sign_then_verify_roundtrips() {
        let key = fixed_key();
        let env = SignedEnvelope::sign(json!({"aq": 86.0, "b": [1, 2]}), &key).unwrap();
        assert_eq!(env.format, FORMAT);
        assert_eq!(env.signature.alg, ALG);
        env.verify().unwrap();
        env.verify_with_key(&key.public_key_hex()).unwrap();
        env.verify_with_key(&key.key_id()).unwrap();
    }

    #[test]
    fn key_order_and_whitespace_do_not_matter() {
        let key = fixed_key();
        let env = SignedEnvelope::sign(json!({"a": 1, "b": {"y": 2, "x": 1}}), &key).unwrap();
        // Re-serialize through a pretty, reordered form and parse back.
        let text = r#"{ "b": { "x": 1, "y": 2 }, "a": 1 }"#;
        let reparsed = SignedEnvelope {
            payload: serde_json::from_str(text).unwrap(),
            ..env
        };
        reparsed.verify().unwrap();
    }

    #[test]
    fn tampering_is_detected() {
        let key = fixed_key();
        let mut env = SignedEnvelope::sign(json!({"aq": 61.5}), &key).unwrap();
        env.payload["aq"] = json!(99.0);
        assert_eq!(env.verify(), Err(SignError::BadSignature));
    }

    #[test]
    fn swapped_public_key_is_detected() {
        let key = fixed_key();
        let other = SigningKey::from_hex(&"09".repeat(32)).unwrap();
        let mut env = SignedEnvelope::sign(json!({"aq": 61.5}), &key).unwrap();
        env.signature.public_key = other.public_key_hex();
        assert_eq!(env.verify(), Err(SignError::KeyIdMismatch));
        env.signature.key_id = other.key_id();
        assert_eq!(env.verify(), Err(SignError::BadSignature));
    }

    #[test]
    fn wrong_signer_is_reported() {
        let key = fixed_key();
        let other = SigningKey::from_hex(&"09".repeat(32)).unwrap();
        let env = SignedEnvelope::sign(json!({}), &key).unwrap();
        assert!(matches!(
            env.verify_with_key(&other.public_key_hex()),
            Err(SignError::WrongSigner { .. })
        ));
    }

    #[test]
    fn unknown_format_and_alg_rejected() {
        let key = fixed_key();
        let env = SignedEnvelope::sign(json!({}), &key).unwrap();
        let mut f = env.clone();
        f.format = "other/v9".into();
        assert!(matches!(f.verify(), Err(SignError::UnsupportedFormat(_))));
        let mut a = env;
        a.signature.alg = "rsa".into();
        assert!(matches!(a.verify(), Err(SignError::UnsupportedAlg(_))));
    }

    #[test]
    fn hex_roundtrip_and_rejects_garbage() {
        let key = fixed_key();
        let back = SigningKey::from_hex(&key.to_hex()).unwrap();
        assert_eq!(back.public_key_hex(), key.public_key_hex());
        assert!(SigningKey::from_hex("zz").is_err());
        assert!(SigningKey::from_hex(&"g".repeat(64)).is_err());
    }

    #[test]
    fn debug_never_prints_the_secret() {
        let key = fixed_key();
        let dbg = format!("{key:?}");
        assert!(!dbg.contains(&key.to_hex()));
    }

    #[test]
    fn sha256_known_vector() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn weak_identity_key_is_rejected() {
        // The identity point (y = 1) is a small-order key: with the signature
        // (R = identity, s = 0) it "verifies" any message under plain verify.
        let mut pk = [0u8; 32];
        pk[0] = 1;
        let mut sig = [0u8; 64];
        sig[0] = 1;
        for aq in [12.0, 99.0] {
            let env = SignedEnvelope {
                format: FORMAT.into(),
                payload: json!({ "aq": aq }),
                signature: Signature {
                    alg: ALG.into(),
                    key_id: key_id_for(&pk),
                    public_key: encode_hex(&pk),
                    value: encode_hex(&sig),
                },
            };
            assert!(
                matches!(env.verify(), Err(SignError::WeakKey)),
                "weak key accepted for aq {aq}"
            );
        }
    }

    #[test]
    fn large_integers_cannot_be_signed_or_verified() {
        let key = fixed_key();
        assert!(SignedEnvelope::sign(json!({ "id": 9_007_199_254_740_993u64 }), &key).is_err());
        assert!(SignedEnvelope::sign(json!({ "id": -9_007_199_254_740_993i64 }), &key).is_err());
        let mut env = SignedEnvelope::sign(json!({ "id": 1 }), &key).unwrap();
        env.payload = json!({ "id": 9_007_199_254_740_993u64 });
        assert!(env.verify().is_err());
        assert!(SignedEnvelope::sign(json!({ "id": MAX_SAFE_INTEGER }), &key).is_ok());
    }

    #[test]
    fn full_key_pinning_compares_key_bytes() {
        let key = fixed_key();
        let env = SignedEnvelope::sign(json!({ "aq": 1.0 }), &key).unwrap();
        env.verify_with_key(&key.public_key_hex().to_uppercase())
            .unwrap();
        let other = SigningKey::from_hex(&"0a".repeat(32)).unwrap();
        assert!(env.verify_with_key(&other.public_key_hex()).is_err());
    }

    #[cfg(feature = "keygen")]
    #[test]
    fn generated_keys_differ() {
        let a = SigningKey::generate().unwrap();
        let b = SigningKey::generate().unwrap();
        assert_ne!(a.public_key_hex(), b.public_key_hex());
    }
}

/// Compiles the README examples as doctests so they never drift from the API.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
pub struct ReadmeDoctests;
