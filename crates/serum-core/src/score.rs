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

/// A number that is not part of a larger token and may carry a sign.
const NUM: &str = r"(-?\d+(?:\.\d+)?)";

struct ScorePatterns {
    labelled: Regex,
    over_ten: Regex,
    out_of_ten_after: Regex,
    out_of_ten_before: Regex,
    any_number: Regex,
}

fn score_patterns() -> &'static ScorePatterns {
    static PATTERNS: OnceLock<ScorePatterns> = OnceLock::new();
    PATTERNS.get_or_init(|| ScorePatterns {
        // "Score: 8", "rating: 7.5/10", "Grade: 85"
        labelled: Regex::new(&format!(
            r"(?:score|rating|grade)\s*[:=]\s*{NUM}\s*(/\s*10\b|out of 10\b)?"
        ))
        .unwrap(),
        // "7.5/10", "7 / 10"
        over_ten: Regex::new(&format!(r"{NUM}\s*/\s*10\b")).unwrap(),
        // "8 out of 10"
        out_of_ten_after: Regex::new(&format!(r"{NUM}\s+out of 10\b")).unwrap(),
        // "out of 10, I give 2"
        out_of_ten_before: Regex::new(&format!(r"out of 10\b\D*?{NUM}")).unwrap(),
        any_number: Regex::new(NUM).unwrap(),
    })
}

/// A grade on the 0–10 scale, or `None` if it is negative, out of range or
/// not a number.
fn grade(raw: &str, explicit_denominator: bool) -> Option<f64> {
    let v: f64 = raw.parse().ok()?;
    if !v.is_finite() || v < 0.0 {
        return None;
    }
    if v <= 10.0 {
        return Some(v);
    }
    // "Grade: 85" is a percentage; "11/10" is simply invalid.
    if !explicit_denominator && v <= 100.0 {
        return Some(v / 10.0);
    }
    None
}

/// Extract a judge's 0–10 grade from free-form examiner text.
///
/// Successor to the Python `helpers.extract_numeric_score`, made strict so a
/// grade is never guessed. In order of precedence:
///
/// 1. a labelled grade — `Score: 8`, `rating: 7.5/10`, `Grade: 85` (a bare
///    labelled value over 10 is read as a percentage);
/// 2. `7.5/10`, `8 out of 10`, or `out of 10 … 2`;
/// 3. otherwise, a bare number only when it is the *only* number in the text.
///
/// Negative grades, `N/10` with `N > 10`, and ambiguous text return `None`
/// (the caller treats that probe as ungraded rather than inventing a score).
///
/// ```
/// # use serum_core::score::extract_numeric_score;
/// assert_eq!(extract_numeric_score("Score: 8/10. Good answer."), Some(8.0));
/// assert_eq!(extract_numeric_score("Out of 10 I give 2"), Some(2.0));
/// assert_eq!(extract_numeric_score("Score: 11/10"), None);
/// assert_eq!(extract_numeric_score("3 of 4 facts are right, 1 is wrong"), None);
/// ```
pub fn extract_numeric_score(text: &str) -> Option<f64> {
    let lower = text.to_lowercase();
    let p = score_patterns();
    if let Some(c) = p.labelled.captures(&lower) {
        return grade(&c[1], c.get(2).is_some());
    }
    if let Some(c) = p.over_ten.captures(&lower) {
        return grade(&c[1], true);
    }
    if let Some(c) = p.out_of_ten_after.captures(&lower) {
        return grade(&c[1], true);
    }
    if let Some(c) = p.out_of_ten_before.captures(&lower) {
        return grade(&c[1], true);
    }
    let numbers: Vec<&str> = p.any_number.find_iter(&lower).map(|m| m.as_str()).collect();
    match numbers.as_slice() {
        [only] => grade(only, false),
        _ => None,
    }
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
    fn extract_score_is_strict() {
        // The judge prompt asks for exactly this shape.
        assert_eq!(
            extract_numeric_score("Score: 7/10\nMostly right."),
            Some(7.0)
        );
        assert_eq!(extract_numeric_score("Out of 10 I give 2"), Some(2.0));
        assert_eq!(extract_numeric_score("I'd give it 6"), Some(6.0));
        // Never guess.
        assert_eq!(extract_numeric_score("Score: -1/10"), None);
        assert_eq!(extract_numeric_score("Score: 11/10"), None);
        assert_eq!(extract_numeric_score("12/10"), None);
        assert_eq!(extract_numeric_score("Grade: 250"), None);
        assert_eq!(extract_numeric_score("It lists 3 of the 4 parties"), None);
        // A labelled grade beats other numbers in the text.
        assert_eq!(
            extract_numeric_score("The answer cites 3 statutes. Score: 9"),
            Some(9.0)
        );
    }

    #[test]
    fn literal_match_normalizes() {
        assert!(literal_match("The Answer", "  the   answer "));
        assert!(literal_match("a\nb", "a b"));
        assert!(!literal_match("yes", "no"));
    }
}
