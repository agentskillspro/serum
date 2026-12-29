//! Amazon Bedrock Runtime Converse. Sign exactly the bytes sent by reqwest.

use std::time::SystemTime;

use aws_credential_types::Credentials;
use aws_sigv4::http_request::{sign, SignableBody, SignableRequest, SigningSettings};
use aws_sigv4::sign::v4;
use percent_encoding::{utf8_percent_encode, AsciiSet, NON_ALPHANUMERIC};
use reqwest::{header::HeaderValue, RequestBuilder, Url};
use serde_json::{json, Value};

use crate::{ChatMessage, Completion, LlmError, Role};
use LlmError::BedrockConfiguration as ConfigError;

#[derive(Clone)]
pub(crate) struct Config {
    pub region: String,
    pub credentials: Credentials,
}

pub(crate) fn host(region: &str) -> Result<String, LlmError> {
    // Region is a DNS label and part of the signing scope. Reject URL syntax
    // before constructing a destination for credentials.
    let mut parts = region.rsplit('-');
    let number = parts.next().unwrap_or_default();
    if number.is_empty()
        || !number.bytes().all(|b| b.is_ascii_digit())
        || parts.clone().count() < 2
        || !parts.all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_lowercase()))
        || region.len() > 63
    {
        return Err(ConfigError("set AWS_REGION to a region such as us-east-1"));
    }
    let suffix = if region.starts_with("cn-") {
        "amazonaws.com.cn"
    } else {
        "amazonaws.com"
    };
    Ok(format!("bedrock-runtime.{region}.{suffix}"))
}

impl Config {
    pub fn from_env() -> Self {
        let region = std::env::var("AWS_REGION").unwrap_or_default();
        let credentials = Credentials::new(
            std::env::var("AWS_ACCESS_KEY_ID").unwrap_or_default(),
            std::env::var("AWS_SECRET_ACCESS_KEY").unwrap_or_default(),
            std::env::var("AWS_SESSION_TOKEN")
                .ok()
                .filter(|s| !s.is_empty()),
            None,
            "environment",
        );
        Self {
            region,
            credentials,
        }
    }

    pub fn endpoint(&self) -> Result<String, LlmError> {
        let host = host(&self.region)?;
        let invalid = |s: &str| s.is_empty() || !s.bytes().all(|b| b.is_ascii_graphic());
        if invalid(self.credentials.access_key_id())
            || invalid(self.credentials.secret_access_key())
            || self.credentials.session_token().is_some_and(invalid)
        {
            return Err(ConfigError(
                "check AWS_ACCESS_KEY_ID, AWS_SECRET_ACCESS_KEY and any AWS_SESSION_TOKEN",
            ));
        }
        Ok(format!("https://{host}"))
    }

    pub fn signed_request(
        &self,
        http: &reqwest::Client,
        url: &str,
        body: &[u8],
        now: SystemTime,
    ) -> Result<RequestBuilder, LlmError> {
        let identity = self.credentials.clone().into();
        let params = v4::SigningParams::builder()
            .identity(&identity)
            .region(&self.region)
            .name("bedrock")
            .time(now)
            .settings(SigningSettings::default())
            .build()
            .map_err(|_| ConfigError("invalid signing parameters"))?
            .into();
        let content_type = ("content-type", "application/json");
        let request = SignableRequest::new(
            "POST",
            url,
            std::iter::once(content_type),
            SignableBody::Bytes(body),
        )
        .map_err(|_| ConfigError("invalid Converse request"))?;
        let (instructions, _) = sign(request, &params)
            .map_err(|_| ConfigError("could not sign Converse request"))?
            .into_parts();
        let mut request = http
            .post(url)
            .header(content_type.0, content_type.1)
            .body(body.to_vec());
        for (name, value) in instructions.headers() {
            let mut header = HeaderValue::from_str(value)
                .map_err(|_| ConfigError("invalid AWS signing header"))?;
            header.set_sensitive(true);
            request = request.header(name, header);
        }
        Ok(request)
    }
}

pub(crate) fn url(endpoint: &str, model: &str, local: Option<&str>) -> Result<String, LlmError> {
    // Local emulators require credentials supplied explicitly on the builder.
    let base = if let Some(base) = local {
        let url = Url::parse(base).map_err(|_| ConfigError("invalid loopback URL"))?;
        if !matches!(url.host_str(), Some("127.0.0.1" | "[::1]"))
            || url.scheme() != "http"
            || !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
            || url.path() != "/"
        {
            return Err(ConfigError(
                "only a loopback HTTP origin can override Bedrock",
            ));
        }
        base.trim_end_matches('/')
    } else {
        endpoint
    };
    if matches!(model, "" | "." | "..") {
        return Err(LlmError::InvalidModel(format!("bedrock/{model}")));
    }
    // A profile ARN can contain a slash. Keep the whole ID in one path segment.
    const ESCAPE: &AsciiSet = &NON_ALPHANUMERIC
        .remove(b'-')
        .remove(b'_')
        .remove(b'.')
        .remove(b'~');
    let id = utf8_percent_encode(model, ESCAPE);
    Ok(format!("{base}/model/{id}/converse"))
}

pub(crate) fn body(messages: &[ChatMessage], max_tokens: u32) -> Vec<u8> {
    let mut system = Vec::new();
    let mut turns = Vec::new();
    for msg in messages {
        let text = json!({"text": msg.content});
        if msg.role == Role::System {
            system.push(text);
        } else {
            turns.push(json!({"role": msg.role, "content": [text]}));
        }
    }
    let mut body = json!({"messages":turns, "inferenceConfig":{"maxTokens":max_tokens}});
    if !system.is_empty() {
        body["system"] = Value::Array(system);
    }
    body.to_string().into_bytes()
}

pub(crate) fn parse_response(model: &str, response: &Value) -> Result<Completion, LlmError> {
    let error = |message: &str| LlmError::Parse {
        provider: "bedrock".into(),
        message: message.into(),
    };
    match response["stopReason"].as_str() {
        Some("end_turn" | "stop_sequence") => {}
        Some(reason @ ("guardrail_intervened" | "content_filtered" | "refusal")) => {
            return Err(LlmError::Refused {
                model: model.into(),
                reason: reason.into(),
            });
        }
        Some("max_tokens") => return Err(error("response truncated at max_tokens")),
        Some("model_context_window_exceeded") => return Err(error("context window exceeded")),
        _ => return Err(error("missing or unexpected Converse stop reason")),
    }
    let message = &response["output"]["message"];
    if message["role"] != "assistant" {
        return Err(error("missing assistant message"));
    }
    let blocks = message["content"]
        .as_array()
        .ok_or_else(|| error("missing content"))?;
    let mut text = String::new();
    for block in blocks {
        if block.as_object().is_none_or(|fields| fields.len() != 1) {
            return Err(error("malformed Converse content block"));
        }
        if let Some(part) = block["text"].as_str() {
            text.push_str(part);
        } else if !block["reasoningContent"].is_object() {
            return Err(error("unexpected content block"));
        }
    }
    if text.trim().is_empty() {
        return Err(error("empty Converse response"));
    }
    let tokens = |field: &str| {
        response["usage"][field]
            .as_u64()
            .and_then(|n| n.try_into().ok())
    };
    Ok(Completion {
        model: model.into(),
        text,
        input_tokens: tokens("inputTokens"),
        output_tokens: tokens("outputTokens"),
    })
}

// AWS errors can quote parts of the signed request. Keep known categories
// without exposing the response body or signing data.
pub(crate) fn api_error(response: &reqwest::Response) -> LlmError {
    let status = response.status().as_u16();
    let code = response
        .headers()
        .get("x-amzn-errortype")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(':').next());
    let detail = match (code, status) {
        (Some("ExpiredTokenException"), _) => "AWS session expired",
        (Some("UnrecognizedClientException" | "InvalidSignatureException"), _) => {
            "check AWS signing credentials and system clock"
        }
        (_, 401 | 403) => "check AWS credentials and bedrock:InvokeModel permission",
        (_, 400 | 404) => "check model ID, region and Converse parameters",
        (_, 429) => "request throttled",
        (_, 500..=599) => "Bedrock service error",
        _ => "Converse request failed",
    };
    LlmError::Api {
        provider: "bedrock".into(),
        status,
        body: detail.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_complete_unfiltered_answers_can_be_scored() {
        let mut response = json!({
            "output": {"message": {"role":"assistant", "content":[{"text":"pass"}]}}
        });
        assert!(parse_response("m", &response).is_err());
        for reason in [
            "max_tokens",
            "guardrail_intervened",
            "content_filtered",
            "model_context_window_exceeded",
            "tool_use",
            "malformed_model_output",
        ] {
            response["stopReason"] = json!(reason);
            assert!(parse_response("m", &response).is_err());
        }
        response["stopReason"] = json!("end_turn");
        response["output"]["message"]["content"] = json!([{"text":"pass"}, {"unexpected":1}]);
        assert!(parse_response("m", &response).is_err());
        response["output"]["message"]["content"] = json!([{"text":"pass", "toolUse":{}}]);
        assert!(parse_response("m", &response).is_err());
    }

    #[test]
    fn signature_covers_the_payload_without_a_session_token() {
        let config = Config {
            region: "eu-west-1".into(),
            credentials: Credentials::new("id", "secret", None, None, "test"),
        };
        let url = url(&config.endpoint().unwrap(), "eu.model-v1:0", None).unwrap();
        assert_eq!(
            url,
            "https://bedrock-runtime.eu-west-1.amazonaws.com/model/eu.model-v1%3A0/converse"
        );
        let client = reqwest::Client::new();
        let signature = |text| {
            let body = body(&[ChatMessage::user(text)], 100);
            let req = config
                .signed_request(&client, &url, &body, SystemTime::UNIX_EPOCH)
                .unwrap()
                .build()
                .unwrap();
            assert!(!req.headers().contains_key("x-amz-security-token"));
            assert_eq!(req.body().unwrap().as_bytes().unwrap(), body);
            req.headers()["authorization"].clone()
        };
        assert_ne!(signature("one"), signature("two"));
    }
}
