//! The [`LlmClient`] — resolves a litellm `provider/model` string to a transport,
//! configuration, and credentials, then performs the async chat completion.

use std::collections::HashMap;
use std::time::Duration;

use serde_json::Value;

use crate::error::LlmError;
use crate::message::{ChatMessage, Completion};
use crate::registry::{self, BaseUrl, ProviderSpec, Transport};
use crate::{anthropic, bedrock, gemini, openai};

/// The default `max_tokens` requested when none is configured.
pub const DEFAULT_MAX_TOKENS: u32 = 1024;

/// Default whole-request timeout. Overridable with `SERUM_HTTP_TIMEOUT_SECS`
/// or [`LlmClientBuilder::timeout`].
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(120);

/// Default number of retries on 429 / 5xx / timeouts. Overridable with
/// `SERUM_MAX_RETRIES` or [`LlmClientBuilder::max_retries`].
pub const DEFAULT_MAX_RETRIES: u32 = 3;

/// A multi-provider async chat-completion client.
///
/// Construct one with [`LlmClient::from_env`] (reads keys/base URLs by litellm
/// convention) or via [`LlmClient::builder`] for explicit configuration, then
/// call [`LlmClient::complete`] with a `provider/model` string.
#[derive(Clone)]
pub struct LlmClient {
    http: reqwest::Client,
    /// Explicit per-provider API keys (override env).
    keys: HashMap<String, String>,
    /// Explicit per-provider base URLs (override env / defaults).
    base_urls: HashMap<String, String>,
    bedrock: Option<bedrock::Config>,
    max_tokens: u32,
    max_retries: u32,
    retry_base_delay: Duration,
}

/// Never print API keys: `Debug` shows which providers have an explicit key,
/// not the keys themselves.
impl std::fmt::Debug for LlmClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut providers: Vec<&String> = self.keys.keys().collect();
        providers.sort();
        f.debug_struct("LlmClient")
            .field("explicit_keys_for", &providers)
            .field("base_urls", &self.base_urls)
            .field("max_tokens", &self.max_tokens)
            .field("max_retries", &self.max_retries)
            .finish_non_exhaustive()
    }
}

impl Default for LlmClient {
    fn default() -> Self {
        LlmClient::builder().build()
    }
}

impl LlmClient {
    /// Start building a client with explicit configuration.
    pub fn builder() -> LlmClientBuilder {
        LlmClientBuilder::default()
    }

    /// Build a client that resolves all credentials and base URLs from the
    /// environment by litellm convention. Missing keys are only an error at
    /// call time, for the specific provider selected.
    pub fn from_env() -> Self {
        LlmClient::builder().build()
    }

    /// The list of provider names this client knows how to reach.
    pub fn supported_providers() -> &'static [&'static str] {
        registry::provider_names()
    }

    /// Run a chat completion. `model` is a litellm-style `provider/model` string
    /// (e.g. `anthropic/claude-sonnet-5-5`, `openai/gpt-4o`, `gemini/gemini-2.0-flash`).
    pub async fn complete(
        &self,
        model: &str,
        messages: &[ChatMessage],
    ) -> Result<Completion, LlmError> {
        let (provider, model_id) = registry::split_model(model)
            .ok_or_else(|| LlmError::InvalidModel(model.to_string()))?;
        let spec = registry::lookup(provider)
            .ok_or_else(|| LlmError::UnknownProvider(provider.to_string()))?;

        match spec.transport {
            Transport::Anthropic => self.call_anthropic(spec, model_id, messages).await,
            Transport::OpenAiCompat => self.call_openai(spec, model_id, messages).await,
            Transport::Gemini => self.call_gemini(spec, model_id, messages).await,
            Transport::Bedrock => self.call_bedrock(model_id, messages).await,
            Transport::Unsupported => Err(LlmError::Unsupported(
                provider.to_string(),
                "OAuth is future work — see registry TODOs".into(),
            )),
        }
    }

    // --- credential + base-url resolution --------------------------------

    fn resolve_key(&self, spec: &ProviderSpec) -> Result<Option<String>, LlmError> {
        if let Some(k) = self.keys.get(spec.name) {
            return Ok(Some(k.clone()));
        }
        for env in spec.api_key_envs {
            if let Ok(v) = std::env::var(env) {
                if !v.is_empty() {
                    return Ok(Some(v));
                }
            }
        }
        if spec.key_optional {
            Ok(None)
        } else {
            Err(LlmError::MissingApiKey(spec.name.to_string()))
        }
    }

    fn resolve_base_url(&self, spec: &ProviderSpec) -> Result<String, LlmError> {
        if let Some(b) = self.base_urls.get(spec.name) {
            return Ok(b.clone());
        }
        match spec.base_url {
            BaseUrl::Fixed(s) => Ok(s.to_string()),
            BaseUrl::EnvOr(env, default) => {
                let host = std::env::var(env).ok().filter(|v| !v.is_empty());
                let host = host.as_deref().unwrap_or(default);
                // Ollama exposes an OpenAI-compatible surface under `/v1`.
                Ok(format!("{}/v1", host.trim_end_matches('/')))
            }
            BaseUrl::EnvRequired(env) => std::env::var(env)
                .ok()
                .filter(|v| !v.is_empty())
                .ok_or_else(|| LlmError::MissingBaseUrl(spec.name.to_string())),
            BaseUrl::None => Err(LlmError::MissingBaseUrl(spec.name.to_string())),
        }
    }

    // --- transport calls -------------------------------------------------

    async fn call_anthropic(
        &self,
        spec: &ProviderSpec,
        model_id: &str,
        messages: &[ChatMessage],
    ) -> Result<Completion, LlmError> {
        let key = self
            .resolve_key(spec)?
            .ok_or_else(|| LlmError::MissingApiKey(spec.name.to_string()))?;
        let base = self.resolve_base_url(spec)?;
        let body = anthropic::build_body(model_id, messages, self.max_tokens);
        let requested = if model_id.is_empty() {
            anthropic::DEFAULT_MODEL
        } else {
            model_id
        };

        let req = self
            .http
            .post(format!("{}/v1/messages", base.trim_end_matches('/')))
            .header("x-api-key", &key)
            .header("anthropic-version", anthropic::API_VERSION)
            .json(&body);

        let v = self.send(spec.name, req, Some(&key)).await?;
        anthropic::parse_response(requested, &v)
    }

    async fn call_openai(
        &self,
        spec: &ProviderSpec,
        model_id: &str,
        messages: &[ChatMessage],
    ) -> Result<Completion, LlmError> {
        let key = self.resolve_key(spec)?;
        let base = self.resolve_base_url(spec)?;
        let azure = spec.name == "azure";
        // OpenAI (and Azure OpenAI) deprecated `max_tokens` in favour of
        // `max_completion_tokens`, which reasoning models require. Other
        // OpenAI-compatible hosts still expect `max_tokens`.
        let completion_tokens_field = matches!(spec.name, "openai" | "azure");
        let body = openai::build_body(model_id, messages, self.max_tokens, completion_tokens_field);

        let url = if azure {
            azure_chat_url(&base, model_id)
        } else {
            format!("{}/chat/completions", base.trim_end_matches('/'))
        };
        let mut req = self.http.post(url).json(&body);
        if let Some(k) = &key {
            req = if azure {
                req.header("api-key", k)
            } else {
                req.header("authorization", format!("Bearer {k}"))
            };
        }

        let v = self.send(spec.name, req, key.as_deref()).await?;
        openai::parse_response(model_id, &v)
    }

    async fn call_gemini(
        &self,
        spec: &ProviderSpec,
        model_id: &str,
        messages: &[ChatMessage],
    ) -> Result<Completion, LlmError> {
        let key = self
            .resolve_key(spec)?
            .ok_or_else(|| LlmError::MissingApiKey(spec.name.to_string()))?;
        let base = self.resolve_base_url(spec)?;
        let body = gemini::build_body(messages, self.max_tokens);
        let url = gemini::build_url(&base, model_id);

        // The key travels in a header, never the URL, so it cannot leak into
        // error messages or proxy logs.
        let req = self
            .http
            .post(url)
            .header("x-goog-api-key", &key)
            .json(&body);

        let v = self.send(spec.name, req, Some(&key)).await?;
        gemini::parse_response(model_id, &v)
    }

    async fn call_bedrock(
        &self,
        model: &str,
        messages: &[ChatMessage],
    ) -> Result<Completion, LlmError> {
        let local = self.base_urls.get("bedrock").map(String::as_str);
        if self.keys.contains_key("bedrock") || (local.is_some() && self.bedrock.is_none()) {
            return Err(LlmError::BedrockConfiguration(
                "use AWS signing credentials, with explicit bedrock_credentials for a local endpoint",
            ));
        }
        let config = self
            .bedrock
            .clone()
            .unwrap_or_else(bedrock::Config::from_env);
        let url = bedrock::url(&config.endpoint()?, model, local)?;
        let body = bedrock::body(messages, self.max_tokens);
        let response = self
            .send_with("bedrock", None, || {
                config.signed_request(&self.http, &url, &body, std::time::SystemTime::now())
            })
            .await?;
        bedrock::parse_response(model, &response)
    }

    /// Send a request, retrying transient failures (429, 5xx, timeouts —
    /// including a body that stalls after the headers — and connection
    /// errors) with exponential backoff and jitter, honouring a server-supplied
    /// `Retry-After`. Returns the decoded JSON body. `secret` is redacted from
    /// any error body.
    async fn send(
        &self,
        provider: &str,
        req: reqwest::RequestBuilder,
        secret: Option<&str>,
    ) -> Result<Value, LlmError> {
        self.send_with(provider, secret, || {
            req.try_clone().ok_or_else(|| LlmError::Transport {
                provider: provider.to_string(),
                message: "request body is not retryable".into(),
            })
        })
        .await
    }

    // Sign time-sensitive requests once per attempt, after any Retry-After delay.
    async fn send_with(
        &self,
        provider: &str,
        secret: Option<&str>,
        request: impl Fn() -> Result<reqwest::RequestBuilder, LlmError>,
    ) -> Result<Value, LlmError> {
        let mut attempt = 0u32;
        loop {
            let this_try = request()?;
            let can_retry = attempt < self.max_retries;
            let resp = match this_try.send().await {
                Ok(resp) => resp,
                Err(e) if (e.is_timeout() || e.is_connect()) && can_retry => {
                    tokio::time::sleep(backoff(self.retry_base_delay, attempt)).await;
                    attempt += 1;
                    continue;
                }
                Err(e) => return Err(transport(provider, e)),
            };
            let status = resp.status();
            if (status.as_u16() == 429 || status.is_server_error()) && can_retry {
                let wait =
                    retry_after(&resp).unwrap_or_else(|| backoff(self.retry_base_delay, attempt));
                tokio::time::sleep(wait).await;
                attempt += 1;
                continue;
            }
            if provider == "bedrock" && !status.is_success() {
                return Err(bedrock::api_error(&resp));
            }
            let text = match resp.text().await {
                Ok(t) => t,
                Err(e) if e.is_timeout() && can_retry => {
                    tokio::time::sleep(backoff(self.retry_base_delay, attempt)).await;
                    attempt += 1;
                    continue;
                }
                Err(e) => return Err(transport(provider, e)),
            };
            return decode(provider, status, &text, secret);
        }
    }
}

/// Azure OpenAI chat URL. With `AZURE_API_VERSION` set, use the classic
/// deployment route (`/openai/deployments/{model}/chat/completions?api-version=`);
/// otherwise the v1 route (`/openai/v1/chat/completions`, model in the body).
/// A base that already contains `/openai` is used as given, with the
/// `api-version` query added when configured.
fn azure_chat_url(base: &str, deployment: &str) -> String {
    let base = base.trim_end_matches('/');
    let version = std::env::var("AZURE_API_VERSION")
        .ok()
        .filter(|v| !v.is_empty());
    if base.contains("/openai") {
        let url = format!("{base}/chat/completions");
        return match version {
            Some(v) if !url.contains("api-version=") => format!("{url}?api-version={v}"),
            _ => url,
        };
    }
    match version {
        Some(v) => {
            format!("{base}/openai/deployments/{deployment}/chat/completions?api-version={v}")
        }
        None => format!("{base}/openai/v1/chat/completions"),
    }
}

/// Exponential backoff with up to 50% jitter: `base * 2^attempt`, capped at 30s.
fn backoff(base: Duration, attempt: u32) -> Duration {
    let exp = base.saturating_mul(1u32 << attempt.min(6));
    let capped = exp.min(Duration::from_secs(30));
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(0);
    let jitter = capped.mul_f64((nanos % 500) as f64 / 1000.0);
    capped + jitter
}

/// Parse a `Retry-After` header given in seconds (capped at 60s).
fn retry_after(resp: &reqwest::Response) -> Option<Duration> {
    resp.headers()
        .get("retry-after")?
        .to_str()
        .ok()?
        .trim()
        .parse::<f64>()
        .ok()
        .filter(|s| s.is_finite() && *s >= 0.0)
        .map(|s| Duration::from_secs_f64(s.min(60.0)))
}

/// Map a reqwest error to [`LlmError::Transport`], stripping the URL so no
/// query-string secret can ever reach a log line.
fn transport(provider: &str, e: reqwest::Error) -> LlmError {
    let kind = if e.is_timeout() {
        "request timed out"
    } else if e.is_connect() {
        "could not connect"
    } else {
        ""
    };
    let detail = e.without_url().to_string();
    let message = if kind.is_empty() {
        detail
    } else {
        format!("{kind}: {detail}")
    };
    LlmError::Transport {
        provider: provider.to_string(),
        message,
    }
}

/// Check the HTTP status and decode the JSON body, mapping non-success to
/// [`LlmError::Api`] (body clipped and `secret` redacted) and decode failures
/// to [`LlmError::Parse`]. Redirects are not followed, so a 3xx is an error
/// too — an API key must never be replayed to another host.
fn decode(
    provider: &str,
    status: reqwest::StatusCode,
    text: &str,
    secret: Option<&str>,
) -> Result<Value, LlmError> {
    if !status.is_success() {
        let mut body = clip(text, 2048);
        if let Some(secret) = secret.filter(|s| s.len() >= 8) {
            body = body.replace(secret, "[redacted]");
        }
        return Err(LlmError::Api {
            provider: provider.to_string(),
            status: status.as_u16(),
            body,
        });
    }
    serde_json::from_str(text).map_err(|e| LlmError::Parse {
        provider: provider.to_string(),
        message: format!("invalid JSON: {e}"),
    })
}

/// The first `max` bytes of `s`, cut on a UTF-8 character boundary.
pub(crate) fn clip(s: &str, max: usize) -> String {
    if s.len() <= max {
        return s.to_string();
    }
    let mut end = max;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…", &s[..end])
}

/// Builder for [`LlmClient`] with explicit keys / base URLs.
#[derive(Default, Clone)]
pub struct LlmClientBuilder {
    keys: HashMap<String, String>,
    base_urls: HashMap<String, String>,
    bedrock: Option<bedrock::Config>,
    max_tokens: Option<u32>,
    timeout: Option<Duration>,
    max_retries: Option<u32>,
    retry_base_delay: Option<Duration>,
}

impl std::fmt::Debug for LlmClientBuilder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut providers: Vec<&String> = self.keys.keys().collect();
        providers.sort();
        f.debug_struct("LlmClientBuilder")
            .field("explicit_keys_for", &providers)
            .field("base_urls", &self.base_urls)
            .finish_non_exhaustive()
    }
}

fn env_u64(name: &str) -> Option<u64> {
    std::env::var(name).ok().and_then(|v| v.trim().parse().ok())
}

impl LlmClientBuilder {
    /// Set an explicit API key for a provider (overrides the env var).
    pub fn api_key(mut self, provider: impl Into<String>, key: impl Into<String>) -> Self {
        self.keys.insert(provider.into(), key.into());
        self
    }

    /// Set an explicit base URL for a provider (overrides the default / env).
    /// For Bedrock, only loopback HTTP origins with explicit credentials are allowed.
    pub fn base_url(mut self, provider: impl Into<String>, url: impl Into<String>) -> Self {
        self.base_urls.insert(provider.into(), url.into());
        self
    }

    /// Set a complete AWS identity and region instead of reading the environment.
    /// Include the session token when using temporary credentials.
    pub fn bedrock_credentials(
        mut self,
        region: impl Into<String>,
        access_key_id: impl Into<String>,
        secret_access_key: impl Into<String>,
        session_token: Option<String>,
    ) -> Self {
        self.bedrock = Some(bedrock::Config {
            region: region.into(),
            credentials: aws_credential_types::Credentials::new(
                access_key_id,
                secret_access_key,
                session_token,
                None,
                "serum",
            ),
        });
        self
    }

    /// Set the `max_tokens` requested on every completion.
    pub fn max_tokens(mut self, max_tokens: u32) -> Self {
        self.max_tokens = Some(max_tokens);
        self
    }

    /// Set the whole-request timeout (default [`DEFAULT_TIMEOUT`]).
    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = Some(timeout);
        self
    }

    /// Set how many times a transient failure is retried (default
    /// [`DEFAULT_MAX_RETRIES`]; `0` disables retries).
    pub fn max_retries(mut self, retries: u32) -> Self {
        self.max_retries = Some(retries);
        self
    }

    /// Set the base delay for exponential backoff (default 500ms).
    pub fn retry_base_delay(mut self, delay: Duration) -> Self {
        self.retry_base_delay = Some(delay);
        self
    }

    /// Finish building the client.
    pub fn build(self) -> LlmClient {
        let timeout = self
            .timeout
            .or_else(|| env_u64("SERUM_HTTP_TIMEOUT_SECS").map(Duration::from_secs))
            .unwrap_or(DEFAULT_TIMEOUT);
        let max_retries = self
            .max_retries
            .or_else(|| env_u64("SERUM_MAX_RETRIES").map(|n| n.min(10) as u32))
            .unwrap_or(DEFAULT_MAX_RETRIES);
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(10).min(timeout))
            .timeout(timeout)
            .user_agent(concat!("serum/", env!("CARGO_PKG_VERSION")))
            // Never follow redirects: provider keys travel in custom headers
            // (x-api-key, api-key, x-goog-api-key) that reqwest would replay
            // to whatever host a redirect points at.
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        LlmClient {
            http,
            keys: self.keys,
            base_urls: self.base_urls,
            bedrock: self.bedrock,
            max_tokens: self.max_tokens.unwrap_or(DEFAULT_MAX_TOKENS),
            max_retries,
            retry_base_delay: self.retry_base_delay.unwrap_or(Duration::from_millis(500)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn unknown_provider_errors() {
        let c = LlmClient::builder().build();
        let err = c
            .complete("bogus/x", &[ChatMessage::user("hi")])
            .await
            .unwrap_err();
        assert!(matches!(err, LlmError::UnknownProvider(p) if p == "bogus"));
    }

    #[tokio::test]
    async fn invalid_model_string_errors() {
        let c = LlmClient::builder().build();
        let err = c
            .complete("/nope", &[ChatMessage::user("hi")])
            .await
            .unwrap_err();
        assert!(matches!(err, LlmError::InvalidModel(_)));
    }

    #[tokio::test]
    async fn unsupported_provider_errors() {
        let c = LlmClient::builder().build();
        let err = c
            .complete("vertex/gemini", &[ChatMessage::user("hi")])
            .await
            .unwrap_err();
        assert!(matches!(err, LlmError::Unsupported(p, _) if p == "vertex"));
    }

    #[tokio::test]
    async fn missing_key_errors_without_network() {
        // No key configured and (assuming CI) no OPENAI_API_KEY → MissingApiKey
        // is raised before any network call. Guard against a real key in env.
        if std::env::var("OPENAI_API_KEY").is_ok() {
            return;
        }
        let c = LlmClient::builder().build();
        let err = c
            .complete("openai/gpt-4o", &[ChatMessage::user("hi")])
            .await
            .unwrap_err();
        assert!(matches!(err, LlmError::MissingApiKey(p) if p == "openai"));
    }

    #[test]
    fn supported_providers_lists_the_majors() {
        let names = LlmClient::supported_providers();
        for expected in ["anthropic", "openai", "groq", "gemini", "ollama", "azure"] {
            assert!(names.contains(&expected), "missing provider {expected}");
        }
    }

    #[test]
    fn builder_key_resolution_prefers_explicit() {
        let c = LlmClient::builder()
            .api_key("openai", "sk-explicit")
            .build();
        let spec = registry::lookup("openai").unwrap();
        assert_eq!(
            c.resolve_key(spec).unwrap(),
            Some("sk-explicit".to_string())
        );
    }

    #[test]
    fn debug_never_prints_keys() {
        let c = LlmClient::builder()
            .api_key("openai", "sk-very-secret-key")
            .build();
        let dbg = format!("{c:?}");
        assert!(!dbg.contains("sk-very-secret-key"), "{dbg}");
        assert!(dbg.contains("openai"));
        let b = LlmClient::builder().api_key("gemini", "AIza-secret-value");
        assert!(!format!("{b:?}").contains("AIza-secret-value"));
    }

    #[test]
    fn clip_respects_utf8_boundaries() {
        let s = "é".repeat(2000); // 4000 bytes, 2 per char
        let c = clip(&s, 2047);
        assert!(c.ends_with('…'));
        assert!(clip("short", 10) == "short");
    }

    #[test]
    fn ollama_base_url_appends_v1() {
        let c = LlmClient::builder().build();
        let spec = registry::lookup("ollama").unwrap();
        // Default host + /v1 (unless OLLAMA_API_BASE is set in the environment).
        let base = c.resolve_base_url(spec).unwrap();
        assert!(base.ends_with("/v1"), "got {base}");
    }

    #[test]
    fn ollama_key_is_optional() {
        let c = LlmClient::builder().build();
        let spec = registry::lookup("ollama").unwrap();
        // Ollama is keyless on localhost, but reads OLLAMA_API_KEY for Ollama
        // Cloud (sent as `Authorization: Bearer`). Missing key is still tolerated.
        let resolved = c.resolve_key(spec).unwrap();
        match std::env::var("OLLAMA_API_KEY") {
            Ok(v) if !v.is_empty() => assert_eq!(resolved, Some(v)),
            _ => assert_eq!(resolved, None),
        }
    }
}
