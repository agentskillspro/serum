//! OpenAI-compatible Chat Completions transport (pure request/response helpers).
//!
//! One implementation parameterized by base URL + API key + model covers OpenAI,
//! Groq, Mistral, DeepSeek, Together, Perplexity, xAI, OpenRouter, Fireworks,
//! Azure OpenAI, and Ollama.
//!
//! Wire contract:
//! - `POST {base_url}/chat/completions`, `Authorization: Bearer <key>`
//! - body: `{"model", "messages":[{role,content}], "max_tokens"}` (or
//!   `max_completion_tokens` for OpenAI / Azure OpenAI)
//! - response: `choices[0].message.content` + `usage.prompt_tokens` /
//!   `usage.completion_tokens`.

use serde_json::{json, Value};

use crate::error::LlmError;
use crate::message::{ChatMessage, Completion, Role};

/// Build the JSON request body for an OpenAI-compatible chat completion.
///
/// System/user/assistant messages are all passed through as messages (unlike
/// Anthropic/Gemini, the system role stays inline). `max_completion_tokens`
/// selects the newer OpenAI field name (required by reasoning models) instead
/// of the legacy `max_tokens` most compatible hosts still expect.
pub fn build_body(
    model: &str,
    messages: &[ChatMessage],
    max_tokens: u32,
    max_completion_tokens: bool,
) -> Value {
    let turns: Vec<Value> = messages
        .iter()
        .map(|m| {
            let role = match m.role {
                Role::System => "system",
                Role::User => "user",
                Role::Assistant => "assistant",
            };
            json!({ "role": role, "content": m.content })
        })
        .collect();

    let limit_field = if max_completion_tokens {
        "max_completion_tokens"
    } else {
        "max_tokens"
    };
    let mut body = json!({
        "model": model,
        "messages": turns,
    });
    body[limit_field] = json!(max_tokens);
    body
}

fn tokens(usage: &Value, key: &str) -> Option<u32> {
    usage.get(key).and_then(Value::as_u64).map(|n| n as u32)
}

/// Parse a successful OpenAI-compatible response into a [`Completion`].
pub fn parse_response(requested_model: &str, v: &Value) -> Result<Completion, LlmError> {
    let err = |m: &str| LlmError::Parse {
        provider: "openai-compatible".into(),
        message: m.into(),
    };

    let text = v
        .get("choices")
        .and_then(Value::as_array)
        .and_then(|c| c.first())
        .and_then(|c| c.get("message"))
        .and_then(|m| m.get("content"))
        .and_then(Value::as_str)
        .ok_or_else(|| err("missing `choices[0].message.content`"))?
        .to_string();

    let model = v
        .get("model")
        .and_then(Value::as_str)
        .unwrap_or(requested_model)
        .to_string();

    let usage = v.get("usage").cloned().unwrap_or(Value::Null);
    let input_tokens = tokens(&usage, "prompt_tokens");
    let output_tokens = tokens(&usage, "completion_tokens");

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
    fn body_keeps_system_inline() {
        let msgs = vec![ChatMessage::system("sys"), ChatMessage::user("hi")];
        let body = build_body("gpt-4o", &msgs, 128, false);
        assert_eq!(body["model"], "gpt-4o");
        assert_eq!(body["max_tokens"], 128);
        assert!(body.get("max_completion_tokens").is_none());
        let arr = body["messages"].as_array().unwrap();
        assert_eq!(arr.len(), 2);
        assert_eq!(arr[0]["role"], "system");
        assert_eq!(arr[1]["role"], "user");
    }

    #[test]
    fn body_uses_max_completion_tokens_when_asked() {
        let body = build_body("o3", &[ChatMessage::user("hi")], 64, true);
        assert_eq!(body["max_completion_tokens"], 64);
        assert!(body.get("max_tokens").is_none());
    }

    #[test]
    fn parse_reads_content_and_tokens() {
        let v = serde_json::json!({
            "model": "gpt-4o-2024",
            "choices": [{"message": {"role": "assistant", "content": "42"}}],
            "usage": {"prompt_tokens": 5, "completion_tokens": 1}
        });
        let c = parse_response("gpt-4o", &v).unwrap();
        assert_eq!(c.text, "42");
        assert_eq!(c.model, "gpt-4o-2024");
        assert_eq!(c.input_tokens, Some(5));
        assert_eq!(c.output_tokens, Some(1));
    }

    #[test]
    fn parse_falls_back_to_requested_model() {
        let v = serde_json::json!({
            "choices": [{"message": {"content": "ok"}}]
        });
        let c = parse_response("llama3", &v).unwrap();
        assert_eq!(c.model, "llama3");
        assert_eq!(c.input_tokens, None);
    }

    #[test]
    fn parse_missing_choices_errors() {
        let v = serde_json::json!({"usage": {}});
        assert!(matches!(
            parse_response("m", &v),
            Err(LlmError::Parse { .. })
        ));
    }
}
