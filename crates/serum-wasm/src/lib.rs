//! WebAssembly bindings for `serum-core`.
//!
//! Thin `wasm_bindgen` wrappers over the pure (no-I/O) scoring surface of
//! `serum-core`, so a browser can compute an Alignment Quotient, measure
//! semantic consistency, and extract examiner scores with zero backend calls.
//! Powers the Serum scorecard playground.
//!
//! Only the fs/network-free surface is exposed — the engine orchestration
//! (which drives candidates and examiners) is intentionally omitted.

use serum_core::{
    cognitive_aq, cosine_similarity, extract_numeric_score, semantic_consistency, weighted_alignment,
    AssessmentLevel, ConsistencyLevel,
};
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
    let level = AssessmentLevel::from_score(weighted_alignment(literal_recall, conceptual_alignment));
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
