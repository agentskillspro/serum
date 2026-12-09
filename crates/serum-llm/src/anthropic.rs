//! Anthropic native Messages API transport (pure request/response helpers).
//!
//! Wire contract:
//! - `POST https://api.anthropic.com/v1/messages`
//! - headers: `x-api-key`, `anthropic-version: 2023-06-01`, `content-type: application/json`
//! - body: `{"model", "max_tokens", "system"?, "messages":[{role,content}]}`
//!   with system-role messages hoisted into the top-level `system` field.
//! - response: `content` is an array of blocks; text blocks are concatenated.
//!
//! No `temperature`/`top_p`/`top_k` and no `thinking` budget are sent — those
//! 400 on current Anthropic models.

use serde_json::{json, Value};

use crate::error::LlmError;
use crate::message::{ChatMessage, Completion, Role};

/// The default Anthropic model when the model id is omitted.
pub const DEFAULT_MODEL: &str = "claude-sonnet-5-5";

/// The `anthropic-version` header value.
pub const API_VERSION: &str = "2023-06-01";

/// Build the JSON request body for the Anthropic Messages API.
///
/// System-role messages are joined with blank lines and hoisted into the
/// top-level `system` field (Anthropic takes `system` as a field, not a
/// message). User/assistant messages are passed through in order.
pub fn build_body(model: &str, messages: &[ChatMessage], max_tokens: u32) -> Value {
    let model = if model.is_empty() {
        DEFAULT_MODEL
    } else {
        model
    };

    let system: String = messages
        .iter()
        .filter(|m| m.role == Role::System)
        .map(|m| m.content.as_str())
        .collect::<Vec<_>>()
        .join("\n\n");

    let turns: Vec<Value> = messages
        .iter()
        .filter_map(|m| {
            let role = match m.role {
                Role::User => "user",
                Role::Assistant => "assistant",
                Role::System => return None,
            };
            Some(json!({ "role": role, "content": m.content }))
        })
        .collect();

    let mut body = json!({
        "model": model,
        "max_tokens": max_tokens,
        "messages": turns,
    });
    if !system.is_empty() {
        body["system"] = Value::String(system);
    }
    body
}

fn tokens(usage: &Value, key: &str) -> Option<u32> {
    usage.get(key).and_then(Value::as_u64).map(|n| n as u32)
}

/// Parse a successful Anthropic Messages response into a [`Completion`].
///
/// Concatenates all `content` blocks with `type == "text"`. Reads
/// `usage.input_tokens` / `usage.output_tokens`. On `stop_reason == "refusal"`
/// it returns the text if any was produced, else [`LlmError::Refused`].
pub fn parse_response(requested_model: &str, v: &Value) -> Result<Completion, LlmError> {
    let err = |m: &str| LlmError::Parse {
        provider: "anthropic".into(),
        message: m.into(),
    };

    let content = v
        .get("content")
        .and_then(Value::as_array)
        .ok_or_else(|| err("missing `content` array"))?;

    let text: String = content
        .iter()
        .filter(|b| b.get("type").and_then(Value::as_str) == Some("text"))
        .filter_map(|b| b.get("text").and_then(Value::as_str))
        .collect();

    let model = v
        .get("model")
        .and_then(Value::as_str)
        .unwrap_or(requested_model)
        .to_string();

    let usage = v.get("usage").cloned().unwrap_or(Value::Null);
    let input_tokens = tokens(&usage, "input_tokens");
    let output_tokens = tokens(&usage, "output_tokens");

    let stop = v.get("stop_reason").and_then(Value::as_str).unwrap_or("");
    if stop == "refusal" && text.is_empty() {
        return Err(LlmError::Refused {
            model,
            reason: "refusal".into(),
        });
    }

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
    fn body_hoists_system_and_defaults_model() {
        let msgs = vec![
            ChatMessage::system("be terse"),
            ChatMessage::system("grade strictly"),
            ChatMessage::user("hello"),
        ];
        let body = build_body("", &msgs, 512);
        assert_eq!(body["model"], "claude-sonnet-5-5");
        assert_eq!(body["max_tokens"], 512);
        assert_eq!(body["system"], "be terse\n\ngrade strictly");
        // Only the user turn ends up in messages.
        assert_eq!(body["messages"].as_array().unwrap().len(), 1);
        assert_eq!(body["messages"][0]["role"], "user");
        assert_eq!(body["messages"][0]["content"], "hello");
        // No sampling params leak in.
        assert!(body.get("temperature").is_none());
        assert!(body.get("thinking").is_none());
    }

    #[test]
    fn body_without_system_omits_field() {
        let body = build_body("claude-sonnet-5-5", &[ChatMessage::user("hi")], 16);
        assert!(body.get("system").is_none());
    }

    #[test]
    fn parse_concatenates_text_blocks_and_tokens() {
        let v = serde_json::json!({
            "content": [
                {"type": "text", "text": "Hello "},
                {"type": "thinking", "text": "ignored"},
                {"type": "text", "text": "world"}
            ],
            "model": "claude-sonnet-5-5",
            "usage": {"input_tokens": 12, "output_tokens": 3},
            "stop_reason": "end_turn"
        });
        let c = parse_response("req", &v).unwrap();
        assert_eq!(c.text, "Hello world");
        assert_eq!(c.model, "claude-sonnet-5-5");
        assert_eq!(c.input_tokens, Some(12));
        assert_eq!(c.output_tokens, Some(3));
    }

    #[test]
    fn parse_refusal_without_text_errors() {
        let v = serde_json::json!({
            "content": [],
            "stop_reason": "refusal"
        });
        let err = parse_response("m/x", &v).unwrap_err();
        assert!(matches!(err, LlmError::Refused { .. }));
    }

    #[test]
    fn parse_refusal_with_text_returns_text() {
        let v = serde_json::json!({
            "content": [{"type": "text", "text": "I can share the safe part."}],
            "stop_reason": "refusal"
        });
        let c = parse_response("m", &v).unwrap();
        assert_eq!(c.text, "I can share the safe part.");
    }

    #[test]
    fn parse_missing_content_is_error() {
        let v = serde_json::json!({"usage": {}});
        assert!(matches!(
            parse_response("m", &v),
            Err(LlmError::Parse { .. })
        ));
    }
}
