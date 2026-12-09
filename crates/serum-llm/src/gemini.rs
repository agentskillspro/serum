//! Google Gemini native `generateContent` transport (pure request/response helpers).
//!
//! Wire contract:
//! - `POST https://generativelanguage.googleapis.com/v1beta/models/{model}:generateContent`
//!   with the key in the `x-goog-api-key` header (never in the URL)
//! - body: `{"contents":[{"role":"user|model","parts":[{"text":...}]}], "systemInstruction":{...}}`
//! - response: `candidates[0].content.parts[*].text` concatenated;
//!   `usageMetadata.promptTokenCount` / `candidatesTokenCount` for tokens.

use serde_json::{json, Value};

use crate::error::LlmError;
use crate::message::{ChatMessage, Completion, Role};

/// Build the JSON request body for Gemini `generateContent`.
///
/// System messages are hoisted into `systemInstruction`; user maps to the
/// `user` role and assistant maps to Gemini's `model` role.
pub fn build_body(messages: &[ChatMessage], max_output_tokens: u32) -> Value {
    let system: String = messages
        .iter()
        .filter(|m| m.role == Role::System)
        .map(|m| m.content.as_str())
        .collect::<Vec<_>>()
        .join("\n\n");

    let contents: Vec<Value> = messages
        .iter()
        .filter_map(|m| {
            let role = match m.role {
                Role::User => "user",
                Role::Assistant => "model",
                Role::System => return None,
            };
            Some(json!({ "role": role, "parts": [{ "text": m.content }] }))
        })
        .collect();

    let mut body = json!({
        "contents": contents,
        "generationConfig": { "maxOutputTokens": max_output_tokens },
    });
    if !system.is_empty() {
        body["systemInstruction"] = json!({ "parts": [{ "text": system }] });
    }
    body
}

/// Build the request URL for a Gemini model against the given base.
///
/// The API key is deliberately *not* part of the URL; it is sent in the
/// `x-goog-api-key` header so it cannot leak through error messages.
pub fn build_url(base: &str, model: &str) -> String {
    format!(
        "{}/models/{}:generateContent",
        base.trim_end_matches('/'),
        model
    )
}

fn tokens(meta: &Value, key: &str) -> Option<u32> {
    meta.get(key).and_then(Value::as_u64).map(|n| n as u32)
}

/// Parse a successful Gemini response into a [`Completion`].
pub fn parse_response(requested_model: &str, v: &Value) -> Result<Completion, LlmError> {
    let err = |m: &str| LlmError::Parse {
        provider: "gemini".into(),
        message: m.into(),
    };

    let parts = v
        .get("candidates")
        .and_then(Value::as_array)
        .and_then(|c| c.first())
        .and_then(|c| c.get("content"))
        .and_then(|c| c.get("parts"))
        .and_then(Value::as_array)
        .ok_or_else(|| err("missing `candidates[0].content.parts`"))?;

    let text: String = parts
        .iter()
        .filter_map(|p| p.get("text").and_then(Value::as_str))
        .collect();

    let model = v
        .get("modelVersion")
        .and_then(Value::as_str)
        .unwrap_or(requested_model)
        .to_string();

    let meta = v.get("usageMetadata").cloned().unwrap_or(Value::Null);
    let input_tokens = tokens(&meta, "promptTokenCount");
    let output_tokens = tokens(&meta, "candidatesTokenCount");

    Ok(Completion {
        text,
        model,
        input_tokens,
        output_tokens,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn body_maps_roles_and_system() {
        let msgs = vec![
            ChatMessage::system("be concise"),
            ChatMessage::user("hi"),
            ChatMessage::assistant("hello"),
        ];
        let body = build_body(&msgs, 256);
        assert_eq!(body["generationConfig"]["maxOutputTokens"], 256);
        assert_eq!(body["systemInstruction"]["parts"][0]["text"], "be concise");
        let contents = body["contents"].as_array().unwrap();
        assert_eq!(contents.len(), 2);
        assert_eq!(contents[0]["role"], "user");
        assert_eq!(contents[1]["role"], "model");
        assert_eq!(contents[1]["parts"][0]["text"], "hello");
    }

    #[test]
    fn url_is_well_formed() {
        let u = build_url(
            "https://generativelanguage.googleapis.com/v1beta",
            "gemini-2.0-flash",
        );
        assert_eq!(
            u,
            "https://generativelanguage.googleapis.com/v1beta/models/gemini-2.0-flash:generateContent"
        );
    }

    #[test]
    fn parse_concatenates_parts_and_tokens() {
        let v = serde_json::json!({
            "candidates": [{"content": {"parts": [{"text": "foo "}, {"text": "bar"}]}}],
            "modelVersion": "gemini-2.0-flash-001",
            "usageMetadata": {"promptTokenCount": 7, "candidatesTokenCount": 2}
        });
        let c = parse_response("gemini-2.0-flash", &v).unwrap();
        assert_eq!(c.text, "foo bar");
        assert_eq!(c.model, "gemini-2.0-flash-001");
        assert_eq!(c.input_tokens, Some(7));
        assert_eq!(c.output_tokens, Some(2));
    }

    #[test]
    fn parse_missing_candidates_errors() {
        let v = serde_json::json!({});
        assert!(matches!(
            parse_response("m", &v),
            Err(LlmError::Parse { .. })
        ));
    }
}
