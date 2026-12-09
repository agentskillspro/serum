//! WebAssembly bindings for `serum-core`.
//!
//! Thin `wasm_bindgen` wrappers over the pure (no-I/O) scoring surface of
//! `serum-core`, so a browser can compute an Alignment Quotient, measure
//! semantic consistency, extract examiner scores, and verify signed
//! scorecards with zero backend calls. Powers the Serum scorecard playground.
//!
//! Only the fs/network-free surface is exposed — the engine orchestration
//! (which drives candidates and examiners) is intentionally omitted.

use serum_core::{
    cognitive_aq, cosine_similarity, extract_numeric_score, literal_recall, semantic_consistency,
    weighted_alignment, AssessmentLevel, ConsistencyLevel,
};
use serum_sign::SignedEnvelope;
use wasm_bindgen::prelude::*;

fn err(e: impl std::fmt::Display) -> JsValue {
    JsValue::from_str(&e.to_string())
}

/// Cognitive AQ on the 0–100 scale from a literal-recall and a
/// conceptual-alignment rate (each in `[0, 1]`).
#[wasm_bindgen]
pub fn aq(literal_recall: f64, conceptual_alignment: f64) -> f64 {
    cognitive_aq(literal_recall, conceptual_alignment)
}

/// Full scorecard for a pair of rates. Returns JSON
/// `{ aq, level, literal_recall, conceptual_alignment }`.
#[wasm_bindgen]
pub fn score(literal_recall: f64, conceptual_alignment: f64) -> Result<String, JsValue> {
    let level =
        AssessmentLevel::from_score(weighted_alignment(literal_recall, conceptual_alignment));
    serde_json::to_string(&serde_json::json!({
        "aq": cognitive_aq(literal_recall, conceptual_alignment),
        "level": level,
        "literal_recall": literal_recall,
        "conceptual_alignment": conceptual_alignment,
    }))
    .map_err(err)
}

/// Cosine similarity of two vectors (JSON arrays of numbers), in `[-1, 1]`.
#[wasm_bindgen]
pub fn cosine(a_json: &str, b_json: &str) -> Result<f64, JsValue> {
    let a: Vec<f64> = serde_json::from_str(a_json).map_err(err)?;
    let b: Vec<f64> = serde_json::from_str(b_json).map_err(err)?;
    Ok(cosine_similarity(&a, &b))
}

/// Average pairwise semantic consistency across a set of embeddings.
/// `embeddings_json` is a JSON array of number arrays.
#[wasm_bindgen]
pub fn consistency(embeddings_json: &str) -> Result<f64, JsValue> {
    let embeddings: Vec<Vec<f64>> = serde_json::from_str(embeddings_json).map_err(err)?;
    Ok(semantic_consistency(&embeddings))
}

/// The consistency band (`VERY_HIGH` … `VERY_LOW`) for a similarity value.
#[wasm_bindgen]
pub fn consistency_level(similarity: f64) -> String {
    ConsistencyLevel::from_similarity(similarity).to_string()
}

/// Extract a numeric examiner score (0–10) from free-form judge text.
/// Returns `-1.0` when no score is found (JS callers should treat `< 0` as none).
#[wasm_bindgen]
pub fn examiner_score(text: &str) -> f64 {
    extract_numeric_score(text).unwrap_or(-1.0)
}

/// Literal recall of one answer against a reference, in `[0, 1]`: the share
/// of the reference's content words the answer reproduces.
#[wasm_bindgen]
pub fn recall(expected: &str, actual: &str) -> f64 {
    literal_recall(expected, actual)
}

/// Verify a signed scorecard (the JSON written by `serum assess --sign`),
/// optionally pinned to a public key or key id (pass `""` to skip pinning).
///
/// Never throws for an invalid signature: returns JSON
/// `{ valid: true, key_id, payload }` or `{ valid: false, error }`.
#[wasm_bindgen]
pub fn verify_scorecard(envelope_json: &str, pubkey: &str) -> String {
    let result = serde_json::from_str::<SignedEnvelope>(envelope_json)
        .map_err(|e| format!("not a signed serum scorecard: {e}"))
        .and_then(|env| {
            let checked = if pubkey.trim().is_empty() {
                env.verify()
            } else {
                env.verify_with_key(pubkey)
            };
            checked.map(|_| env).map_err(|e| e.to_string())
        });
    let v = match result {
        Ok(env) => serde_json::json!({
            "valid": true,
            "key_id": env.signature.key_id,
            "payload": env.payload,
        }),
        Err(error) => serde_json::json!({ "valid": false, "error": error }),
    };
    v.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verify_reports_invalid_without_panicking() {
        let v: serde_json::Value = serde_json::from_str(&verify_scorecard("{}", "")).unwrap();
        assert_eq!(v["valid"], false);
    }

    #[test]
    fn verify_accepts_a_signed_scorecard() {
        let key = serum_sign::SigningKey::from_hex(&"05".repeat(32)).unwrap();
        let env =
            SignedEnvelope::sign(serde_json::json!({"scorecard": {"aq": 77.0}}), &key).unwrap();
        let text = serde_json::to_string(&env).unwrap();
        let ok: serde_json::Value = serde_json::from_str(&verify_scorecard(&text, "")).unwrap();
        assert_eq!(ok["valid"], true);
        assert_eq!(ok["payload"]["scorecard"]["aq"], 77.0);
        let pinned: serde_json::Value =
            serde_json::from_str(&verify_scorecard(&text, &"ff".repeat(32))).unwrap();
        assert_eq!(pinned["valid"], false);
    }

    #[test]
    fn recall_matches_core() {
        assert_eq!(recall("cat sat", "the cat sat"), 1.0);
    }
}
