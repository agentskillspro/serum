//! Wire-level tests for every transport against a local mock server: auth
//! header placement, request shape, retry/backoff on transient failures, and
//! timeouts. No real provider is contacted.

use std::time::Duration;

use serde_json::json;
use serum_llm::{ChatMessage, LlmClient, LlmError};
use wiremock::matchers::{body_partial_json, header, method, path};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

fn client_for(provider: &str, server: &MockServer) -> LlmClient {
    LlmClient::builder()
        .api_key(provider, "test-key-123")
        .base_url(provider, server.uri())
        .retry_base_delay(Duration::from_millis(5))
        .build()
}

fn openai_ok(text: &str) -> serde_json::Value {
    json!({
        "model": "gpt-test",
        "choices": [{"message": {"role": "assistant", "content": text}}],
        "usage": {"prompt_tokens": 3, "completion_tokens": 2}
    })
}

fn bedrock_client(server: &MockServer) -> LlmClient {
    LlmClient::builder()
        .bedrock_credentials(
            "us-east-1",
            "example-id",
            "example-secret",
            Some("example-session".into()),
        )
        .base_url("bedrock", server.uri())
        .max_tokens(87)
        .retry_base_delay(Duration::ZERO)
        .max_retries(1)
        .build()
}

#[tokio::test]
async fn bedrock_honours_retry_after_and_refreshes_the_signature() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(429).insert_header("retry-after", "1"))
        .up_to_n_times(1)
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "output":{"message":{"role":"assistant","content":[
                {"reasoningContent":{"redactedContent":"hidden"}}, {"text":"hel"}, {"text":"lo"}
            ]}},
            "stopReason":"end_turn", "usage":{"inputTokens":4,"outputTokens":2}
        })))
        .expect(1)
        .mount(&server)
        .await;

    let model = "arn:aws:bedrock:us-east-1:123456789012:inference-profile/us.amazon.nova-lite-v1:0";
    let client = bedrock_client(&server);
    assert!(!format!("{client:?}").contains("example-"));
    let result = client
        .complete(
            &format!("bedrock/{model}"),
            &[
                ChatMessage::system("rules"),
                ChatMessage::user("hi"),
                ChatMessage::assistant("hello"),
                ChatMessage::user("again"),
            ],
        )
        .await
        .unwrap();
    assert_eq!(result.text, "hello");
    assert_eq!(result.model, model);
    assert_eq!(
        (result.input_tokens, result.output_tokens),
        (Some(4), Some(2))
    );

    let requests = server.received_requests().await.unwrap();
    assert_eq!(requests.len(), 2);
    for req in &requests {
        assert_eq!(req.url.path(), "/model/arn%3Aaws%3Abedrock%3Aus-east-1%3A123456789012%3Ainference-profile%2Fus.amazon.nova-lite-v1%3A0/converse");
        assert_eq!(req.headers["x-amz-security-token"], "example-session");
        let auth = req.headers["authorization"].to_str().unwrap();
        assert!(auth.starts_with("AWS4-HMAC-SHA256 Credential=example-id/"));
        assert!(auth.contains("/us-east-1/bedrock/aws4_request"));
        assert!(auth.contains("Signature="));
        assert_eq!(
            req.body_json::<serde_json::Value>().unwrap(),
            json!({
                "system":[{"text":"rules"}],
                "messages":[
                    {"role":"user","content":[{"text":"hi"}]},
                    {"role":"assistant","content":[{"text":"hello"}]},
                    {"role":"user","content":[{"text":"again"}]}
                ],
                "inferenceConfig":{"maxTokens":87}
            })
        );
    }
    assert_ne!(
        requests[0].headers["x-amz-date"],
        requests[1].headers["x-amz-date"]
    );
    assert_ne!(
        requests[0].headers["authorization"],
        requests[1].headers["authorization"]
    );
}

#[tokio::test]
async fn bedrock_shares_the_client_timeout_and_retry_budget() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_delay(Duration::from_secs(2)))
        .expect(2)
        .mount(&server)
        .await;
    let client = LlmClient::builder()
        .bedrock_credentials("us-east-1", "id", "secret", None)
        .base_url("bedrock", server.uri())
        .timeout(Duration::from_millis(250))
        .max_retries(1)
        .retry_base_delay(Duration::ZERO)
        .build();
    let err = client
        .complete("bedrock/model", &[ChatMessage::user("hi")])
        .await
        .unwrap_err();
    assert!(matches!(err, LlmError::Transport {message, ..} if message.contains("timed out")));
}

#[tokio::test]
async fn bedrock_errors_do_not_echo_credentials_or_retry_denials() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(
            ResponseTemplate::new(403)
                .insert_header("x-amzn-errortype", "ExpiredTokenException")
                .set_body_string("example-id example-session example-secret"),
        )
        .expect(1)
        .mount(&server)
        .await;
    let error = bedrock_client(&server)
        .complete("bedrock/amazon.nova-lite-v1:0", &[ChatMessage::user("hi")])
        .await
        .unwrap_err();
    assert!(matches!(error, LlmError::Api { status: 403, .. }));
    assert!(error.to_string().contains("expired"));
    assert!(!error.to_string().contains("example-"));
}

#[tokio::test]
async fn bedrock_rejects_untrusted_destinations_before_sending() {
    let server = MockServer::start().await;
    for client in [
        LlmClient::builder()
            .base_url("bedrock", server.uri())
            .build(),
        LlmClient::builder()
            .base_url("bedrock", server.uri())
            .bedrock_credentials("us-east-1.example.org", "id", "secret", None)
            .build(),
        LlmClient::builder()
            .base_url("bedrock", format!("{}?host=elsewhere", server.uri()))
            .bedrock_credentials("us-east-1", "id", "secret", None)
            .build(),
        LlmClient::builder()
            .api_key("bedrock", "unused-bearer")
            .build(),
    ] {
        let result = client
            .complete("bedrock/a", &[ChatMessage::user("hi")])
            .await;
        assert!(matches!(result, Err(LlmError::BedrockConfiguration(_))));
    }
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn anthropic_sends_key_header_and_parses() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/messages"))
        .and(header("x-api-key", "test-key-123"))
        .and(header("anthropic-version", "2023-06-01"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "model": "claude-test",
            "content": [{"type": "text", "text": "hello"}],
            "stop_reason": "end_turn",
            "usage": {"input_tokens": 4, "output_tokens": 1}
        })))
        .expect(1)
        .mount(&server)
        .await;

    let c = client_for("anthropic", &server);
    let out = c
        .complete("anthropic/claude-test", &[ChatMessage::user("hi")])
        .await
        .unwrap();
    assert_eq!(out.text, "hello");
    assert_eq!(out.output_tokens, Some(1));
}

#[tokio::test]
async fn openai_uses_bearer_and_max_completion_tokens() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/chat/completions"))
        .and(header("authorization", "Bearer test-key-123"))
        .and(body_partial_json(
            json!({"model": "gpt-test", "max_completion_tokens": 1024}),
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(openai_ok("42")))
        .expect(1)
        .mount(&server)
        .await;

    let c = client_for("openai", &server);
    let out = c
        .complete("openai/gpt-test", &[ChatMessage::user("q")])
        .await
        .unwrap();
    assert_eq!(out.text, "42");
}

#[tokio::test]
async fn compatible_hosts_keep_max_tokens() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/chat/completions"))
        .and(body_partial_json(json!({"max_tokens": 1024})))
        .respond_with(ResponseTemplate::new(200).set_body_json(openai_ok("ok")))
        .expect(1)
        .mount(&server)
        .await;

    let c = client_for("groq", &server);
    c.complete("groq/llama", &[ChatMessage::user("q")])
        .await
        .unwrap();
}

#[tokio::test]
async fn retries_429_then_succeeds() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/chat/completions"))
        .respond_with(ResponseTemplate::new(429).insert_header("retry-after", "0"))
        .up_to_n_times(2)
        .expect(2)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/chat/completions"))
        .respond_with(ResponseTemplate::new(200).set_body_json(openai_ok("after retry")))
        .expect(1)
        .mount(&server)
        .await;

    let c = client_for("openai", &server);
    let out = c
        .complete("openai/gpt-test", &[ChatMessage::user("q")])
        .await
        .unwrap();
    assert_eq!(out.text, "after retry");
}

#[tokio::test]
async fn gives_up_after_max_retries_on_5xx() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(503).set_body_string("overloaded"))
        .expect(3) // 1 try + 2 retries
        .mount(&server)
        .await;

    let c = LlmClient::builder()
        .api_key("openai", "k")
        .base_url("openai", server.uri())
        .retry_base_delay(Duration::from_millis(1))
        .max_retries(2)
        .build();
    let err = c
        .complete("openai/gpt-test", &[ChatMessage::user("q")])
        .await
        .unwrap_err();
    assert!(
        matches!(err, LlmError::Api { status: 503, .. }),
        "got {err:?}"
    );
}

#[tokio::test]
async fn client_errors_are_not_retried() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(401).set_body_string("bad key"))
        .expect(1)
        .mount(&server)
        .await;

    let c = client_for("openai", &server);
    let err = c
        .complete("openai/gpt-test", &[ChatMessage::user("q")])
        .await
        .unwrap_err();
    assert!(matches!(err, LlmError::Api { status: 401, .. }));
}

#[tokio::test]
async fn slow_provider_times_out() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(openai_ok("late"))
                .set_delay(Duration::from_secs(5)),
        )
        .mount(&server)
        .await;

    let c = LlmClient::builder()
        .api_key("openai", "k")
        .base_url("openai", server.uri())
        .timeout(Duration::from_millis(200))
        .max_retries(0)
        .build();
    let err = c
        .complete("openai/gpt-test", &[ChatMessage::user("q")])
        .await
        .unwrap_err();
    match err {
        LlmError::Transport { message, .. } => assert!(message.contains("timed out"), "{message}"),
        other => panic!("expected transport timeout, got {other:?}"),
    }
}

#[tokio::test]
async fn gemini_key_travels_in_header_not_url() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/models/gemini-test:generateContent"))
        .and(header("x-goog-api-key", "test-key-123"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "candidates": [{"content": {"parts": [{"text": "hi"}]}}]
        })))
        .expect(1)
        .mount(&server)
        .await;

    let c = client_for("gemini", &server);
    let out = c
        .complete("gemini/gemini-test", &[ChatMessage::user("q")])
        .await
        .unwrap();
    assert_eq!(out.text, "hi");

    let reqs: Vec<Request> = server.received_requests().await.unwrap();
    assert!(reqs.iter().all(|r| r.url.query().is_none()));
}

#[tokio::test]
async fn gemini_key_never_appears_in_errors() {
    // Nothing listens on this port: a connection error must not echo the key.
    let c = LlmClient::builder()
        .api_key("gemini", "SUPER-SECRET-KEY")
        .base_url("gemini", "http://127.0.0.1:9")
        .max_retries(0)
        .build();
    let err = c
        .complete("gemini/gemini-test", &[ChatMessage::user("q")])
        .await
        .unwrap_err();
    assert!(!err.to_string().contains("SUPER-SECRET-KEY"), "{err}");
}

#[tokio::test]
async fn azure_uses_api_key_header_and_v1_route() {
    if std::env::var("AZURE_API_VERSION").is_ok() {
        return; // the deployment-route variant is selected by this env var
    }
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/openai/v1/chat/completions"))
        .and(header("api-key", "test-key-123"))
        .respond_with(ResponseTemplate::new(200).set_body_json(openai_ok("azure ok")))
        .expect(1)
        .mount(&server)
        .await;

    let c = client_for("azure", &server);
    let out = c
        .complete("azure/my-deployment", &[ChatMessage::user("q")])
        .await
        .unwrap();
    assert_eq!(out.text, "azure ok");
    let reqs = server.received_requests().await.unwrap();
    assert!(reqs[0].headers.get("authorization").is_none());
}

#[tokio::test]
async fn ollama_without_key_sends_no_auth() {
    if std::env::var("OLLAMA_API_KEY").is_ok() {
        return;
    }
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(ResponseTemplate::new(200).set_body_json(openai_ok("local")))
        .expect(1)
        .mount(&server)
        .await;

    // Ollama's base resolves to `{host}/v1`; point the explicit base at it.
    let c = LlmClient::builder()
        .base_url("ollama", format!("{}/v1", server.uri()))
        .build();
    let out = c
        .complete("ollama/llama3.2", &[ChatMessage::user("q")])
        .await
        .unwrap();
    assert_eq!(out.text, "local");
    let reqs = server.received_requests().await.unwrap();
    assert!(reqs[0].headers.get("authorization").is_none());
}

#[tokio::test]
async fn redirects_are_not_followed_so_keys_stay_put() {
    let elsewhere = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_json(openai_ok("leaked")))
        .expect(0)
        .mount(&elsewhere)
        .await;
    let provider = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/messages"))
        .respond_with(
            ResponseTemplate::new(307)
                .insert_header("location", format!("{}/v1/messages", elsewhere.uri())),
        )
        .mount(&provider)
        .await;

    let c = client_for("anthropic", &provider);
    let err = c
        .complete("anthropic/claude-test", &[ChatMessage::user("hi")])
        .await
        .unwrap_err();
    assert!(matches!(err, LlmError::Api { status: 307, .. }), "{err:?}");
    assert!(elsewhere.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn echoed_keys_are_redacted_from_error_bodies() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(
            ResponseTemplate::new(401)
                .set_body_string("{\"error\":\"invalid key test-key-123 for this project\"}"),
        )
        .mount(&server)
        .await;
    let c = client_for("openai", &server);
    let err = c
        .complete("openai/gpt-test", &[ChatMessage::user("q")])
        .await
        .unwrap_err();
    let text = err.to_string();
    assert!(!text.contains("test-key-123"), "{text}");
    assert!(text.contains("[redacted]"), "{text}");
}

#[tokio::test]
async fn long_multibyte_error_bodies_do_not_panic() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(400).set_body_string("é".repeat(5000)))
        .mount(&server)
        .await;
    let c = client_for("openai", &server);
    let err = c
        .complete("openai/gpt-test", &[ChatMessage::user("q")])
        .await
        .unwrap_err();
    assert!(matches!(err, LlmError::Api { status: 400, .. }));
}

#[tokio::test]
async fn gemini_sends_the_output_token_limit() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/models/gemini-test:generateContent"))
        .and(body_partial_json(
            json!({"generationConfig": {"maxOutputTokens": 77}}),
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "candidates": [{"content": {"parts": [{"text": "ok"}]}}]
        })))
        .expect(1)
        .mount(&server)
        .await;
    let c = LlmClient::builder()
        .api_key("gemini", "k-123456789")
        .base_url("gemini", server.uri())
        .max_tokens(77)
        .build();
    c.complete("gemini/gemini-test", &[ChatMessage::user("q")])
        .await
        .unwrap();
}
