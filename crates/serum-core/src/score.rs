//! Numeric scoring primitives — a faithful Rust port of the Python
//! `serum/utils/helpers.py` scoring helpers.
//!
//! Everything here is pure (no I/O, no allocation of external resources) so it
//! compiles to `wasm32-unknown-unknown` and can run in the browser scorecard
//! playground.

use regex::Regex;
use std::sync::OnceLock;

/// Cosine similarity between two vectors, in `[-1.0, 1.0]`.
///
/// Ported from `helpers.cosine_similarity`. Mirrors the Python fallbacks:
/// returns `0.0` for empty vectors, length mismatches, or a zero-norm vector,
/// and clamps the result to `[-1.0, 1.0]` to absorb floating-point drift.
///
/// ```
/// # use serum_core::score::cosine_similarity;
/// let s = cosine_similarity(&[1.0, 0.0], &[1.0, 0.0]);
/// assert!((s - 1.0).abs() < 1e-9);
/// ```
pub fn cosine_similarity(a: &[f64], b: &[f64]) -> f64 {
    if a.is_empty() || b.is_empty() || a.len() != b.len() {
        return 0.0;
    }

    let dot: f64 = a.iter().zip(b.iter()).map(|(x, y)| x * y).sum();
    let norm_a = a.iter().map(|x| x * x).sum::<f64>().sqrt();
    let norm_b = b.iter().map(|x| x * x).sum::<f64>().sqrt();

    if norm_a == 0.0 || norm_b == 0.0 {
        return 0.0;
    }

    (dot / (norm_a * norm_b)).clamp(-1.0, 1.0)
}

/// Average pairwise cosine similarity across a set of embeddings, in `[0.0, 1.0]`.
///
/// Ported from `helpers.calculate_semantic_consistency`. Semantics preserved:
/// - fewer than two embeddings → `1.0` (a single response is trivially self-consistent),
/// - fewer than two *non-empty* embeddings → `0.0`,
/// - otherwise the mean of all `C(n, 2)` pairwise cosine similarities.
pub fn semantic_consistency(embeddings: &[Vec<f64>]) -> f64 {
    if embeddings.len() < 2 {
        return 1.0;
    }

    let valid: Vec<&Vec<f64>> = embeddings.iter().filter(|e| !e.is_empty()).collect();
    if valid.len() < 2 {
        return 0.0;
    }

    let mut sum = 0.0;
    let mut count = 0usize;
    for i in 0..valid.len() {
        for j in (i + 1)..valid.len() {
            sum += cosine_similarity(valid[i], valid[j]);
            count += 1;
        }
    }

    if count == 0 {
        0.0
    } else {
        sum / count as f64
    }
}

fn score_patterns() -> &'static [Regex; 4] {
    static PATTERNS: OnceLock<[Regex; 4]> = OnceLock::new();
    PATTERNS.get_or_init(|| {
        [
            Regex::new(r"(?:score|rating|grade):\s*(\d+(?:\.\d+)?)\s*(?:/\s*10)?").unwrap(),
            Regex::new(r"(\d+(?:\.\d+)?)\s*/\s*10").unwrap(),
            Regex::new(r"(?:^|\s)(\d+(?:\.\d+)?)(?:\s|$)").unwrap(),
            Regex::new(r"(?:out of 10|/10).*?(\d+(?:\.\d+)?)").unwrap(),
        ]
    })
}

/// Extract a numeric judge score from free-form examiner text, normalized to `[0.0, 10.0]`.
///
/// Ported from `helpers.extract_numeric_score`. Tries, in order, patterns like
/// `Score: 8`, `8/10`, a bare leading number, and `out of 10 … 8`. Values above
/// `10` are divided by ten (capped at `10.0`) to fold percentage-style answers
/// back onto the 0–10 scale, then clamped to `[0.0, 10.0]`. Returns `None` when
/// no number is found.
pub fn extract_numeric_score(text: &str) -> Option<f64> {
    if text.is_empty() {
        return None;
    }

    let lower = text.to_lowercase();
    for re in score_patterns().iter() {
        if let Some(caps) = re.captures(&lower) {
            if let Some(m) = caps.get(1) {
                if let Ok(mut score) = m.as_str().parse::<f64>() {
                    if score > 10.0 {
                        score = (score / 10.0).min(10.0);
                    }
                    return Some(score.clamp(0.0, 10.0));
                }
            }
        }
    }

    None
}

/// Normalize text for literal comparison: lowercase and collapse all runs of
/// whitespace to single spaces, trimming the ends.
fn normalize(s: &str) -> String {
    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// Literal (strict) match: `true` when the two strings are equal after
/// [`normalize`]. This is the "literal recall" comparison — the successor to the
/// Python "strict mode" exact match, made whitespace/case insensitive so trivial
/// formatting differences don't register as behavioral drift.
///
/// ```
/// # use serum_core::score::literal_match;
/// assert!(literal_match("The Answer", "  the   answer "));
/// assert!(!literal_match("yes", "no"));
/// ```
pub fn literal_match(expected: &str, actual: &str) -> bool {
    normalize(expected) == normalize(actual)
}

/// Words too common to say anything about whether an answer recalled the
/// reference. Kept short and English-only on purpose.
const STOPWORDS: &[&str] = &[
    "a", "an", "the", "and", "or", "but", "of", "to", "in", "on", "at", "for", "with", "by",
    "from", "as", "is", "are", "was", "were", "be", "been", "it", "its", "this", "that", "these",
    "those", "which", "who", "whom", "not", "no", "can", "could", "should", "would", "will", "may",
    "might", "must", "do", "does", "did", "has", "have", "had", "if", "then", "so", "than", "into",
    "about", "your", "you", "their", "they", "them", "our", "we", "i",
];

fn content_tokens(s: &str) -> Vec<String> {
    s.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty() && !STOPWORDS.contains(w))
        .map(str::to_string)
        .collect()
}

/// Literal recall for one answer, in `[0, 1]`: the share of the reference's
/// distinct content words (stopwords removed, case-insensitive) that appear in
/// the answer. An exact [`literal_match`] is always `1.0`.
///
/// This measures how much of the reference's *wording* the answer reproduces —
/// a paraphrase that gets the meaning right scores partially here and fully on
/// conceptual alignment, which carries the heavier weight in AQ.
///
/// ```
/// # use serum_core::score::literal_recall;
/// assert_eq!(literal_recall("the cat sat", "The cat sat"), 1.0);
/// assert_eq!(literal_recall("cat sat mat", "a cat on a mat"), 2.0 / 3.0);
/// assert_eq!(literal_recall("cat", "dog"), 0.0);
/// ```
pub fn literal_recall(expected: &str, actual: &str) -> f64 {
    if literal_match(expected, actual) {
        return 1.0;
    }
    let mut want = content_tokens(expected);
    want.sort();
    want.dedup();
    if want.is_empty() {
        return 0.0;
    }
    let have: std::collections::HashSet<String> = content_tokens(actual).into_iter().collect();
    let hit = want.iter().filter(|w| have.contains(*w)).count();
    hit as f64 / want.len() as f64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn literal_recall_partial_and_bounds() {
        assert_eq!(literal_recall("Alpha beta", "alpha  BETA"), 1.0);
        assert!(
            (literal_recall("gross margin rose", "the margin rose sharply") - 2.0 / 3.0).abs()
                < 1e-9
        );
        assert_eq!(literal_recall("x y", ""), 0.0);
        assert_eq!(
            literal_recall("the of", "anything"),
            0.0,
            "stopword-only reference"
        );
    }

    #[test]
    fn cosine_identical_is_one() {
        assert!((cosine_similarity(&[1.0, 2.0, 3.0], &[1.0, 2.0, 3.0]) - 1.0).abs() < 1e-9);
    }

    #[test]
    fn cosine_orthogonal_is_zero() {
        assert!(cosine_similarity(&[1.0, 0.0], &[0.0, 1.0]).abs() < 1e-9);
    }

    #[test]
    fn cosine_opposite_is_minus_one() {
        assert!((cosine_similarity(&[1.0, 0.0], &[-1.0, 0.0]) + 1.0).abs() < 1e-9);
    }

    #[test]
    fn cosine_guards() {
        assert_eq!(cosine_similarity(&[], &[1.0]), 0.0);
        assert_eq!(cosine_similarity(&[1.0], &[1.0, 2.0]), 0.0);
        assert_eq!(cosine_similarity(&[0.0, 0.0], &[1.0, 1.0]), 0.0);
    }

    #[test]
    fn consistency_single_is_one() {
        assert_eq!(semantic_consistency(&[vec![1.0, 2.0]]), 1.0);
        assert_eq!(semantic_consistency(&[]), 1.0);
    }

    #[test]
    fn consistency_no_valid_is_zero() {
        assert_eq!(semantic_consistency(&[vec![], vec![]]), 0.0);
    }

    #[test]
    fn consistency_known_value() {
        // Two identical vectors + one orthogonal.
        // pairs: (v0,v1)=1.0, (v0,v2)=0.0, (v1,v2)=0.0 -> mean = 1/3.
        let embs = vec![vec![1.0, 0.0], vec![1.0, 0.0], vec![0.0, 1.0]];
        assert!((semantic_consistency(&embs) - (1.0 / 3.0)).abs() < 1e-9);
    }

    #[test]
    fn extract_score_variants() {
        assert_eq!(extract_numeric_score("Score: 8"), Some(8.0));
        assert_eq!(extract_numeric_score("I would rate this 7.5/10"), Some(7.5));
        assert_eq!(extract_numeric_score("Rating: 9 out of 10"), Some(9.0));
        assert_eq!(extract_numeric_score("no number here"), None);
        assert_eq!(extract_numeric_score(""), None);
    }

    #[test]
    fn extract_score_normalizes_over_ten() {
        // 85 -> 8.5 (percentage-style folded back onto 0-10).
        assert_eq!(extract_numeric_score("Grade: 85"), Some(8.5));
    }

    #[test]
    fn literal_match_normalizes() {
        assert!(literal_match("The Answer", "  the   answer "));
        assert!(literal_match("a\nb", "a b"));
        assert!(!literal_match("yes", "no"));
    }
}
