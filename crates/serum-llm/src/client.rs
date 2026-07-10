//! The [`LlmClient`] — resolves a litellm `provider/model` string to a transport,
//! configuration, and credentials, then performs the async chat completion.

use std::collections::HashMap;

use serde_json::Value;

use crate::error::LlmError;
use crate::message::{ChatMessage, Completion};
use crate::registry::{self, BaseUrl, ProviderSpec, Transport};
use crate::{anthropic, gemini, openai};

/// The default `max_tokens` requested when none is configured.
pub const DEFAULT_MAX_TOKENS: u32 = 1024;

/// A multi-provider async chat-completion client.
///
/// Construct one with [`LlmClient::from_env`] (reads keys/base URLs by litellm
/// convention) or via [`LlmClient::builder`] for explicit configuration, then
/// call [`LlmClient::complete`] with a `provider/model` string.
#[derive(Debug, Clone)]
pub struct LlmClient {
    http: reqwest::Client,
    /// Explicit per-provider API keys (override env).
    keys: HashMap<String, String>,
    /// Explicit per-provider base URLs (override env / defaults).
    base_urls: HashMap<String, String>,
    max_tokens: u32,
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
    /// (e.g. `anthropic/claude-opus-4-8`, `openai/gpt-4o`, `gemini/gemini-2.0-flash`).
    pub async fn complete(
        &self,
        model: &str,
        messages: &[ChatMessage],
    ) -> Result<Completion, LlmError> {
        let (provider, model_id) =
            registry::split_model(model).ok_or_else(|| LlmError::InvalidModel(model.to_string()))?;
        let spec = registry::lookup(provider)
            .ok_or_else(|| LlmError::UnknownProvider(provider.to_string()))?;

        match spec.transport {
            Transport::Anthropic => self.call_anthropic(spec, model_id, messages).await,
            Transport::OpenAiCompat => self.call_openai(spec, model_id, messages).await,
            Transport::Gemini => self.call_gemini(spec, model_id, messages).await,
            Transport::Unsupported => Err(LlmError::Unsupported(
                provider.to_string(),
                "heavier auth (SigV4 / OAuth) is future work — see registry TODOs".into(),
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
        let key = self.resolve_key(spec)?.expect("anthropic key is required");
        let base = self.resolve_base_url(spec)?;
        let body = anthropic::build_body(model_id, messages, self.max_tokens);
        let requested = if model_id.is_empty() { anthropic::DEFAULT_MODEL } else { model_id };

        let resp = self
            .http
            .post(format!("{}/v1/messages", base.trim_end_matches('/')))
            .header("x-api-key", key)
            .header("anthropic-version", anthropic::API_VERSION)
            .json(&body)
            .send()
            .await
            .map_err(|e| transport(spec.name, e))?;

        let v = read_json(spec.name, resp).await?;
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
        let body = openai::build_body(model_id, messages, self.max_tokens);

        let mut req = self
            .http
            .post(format!("{}/chat/completions", base.trim_end_matches('/')))
            .json(&body);
        if let Some(k) = key {
            req = req.header("authorization", format!("Bearer {k}"));
        }

        let resp = req.send().await.map_err(|e| transport(spec.name, e))?;
        let v = read_json(spec.name, resp).await?;
        openai::parse_response(model_id, &v)
    }

    async fn call_gemini(
        &self,
        spec: &ProviderSpec,
        model_id: &str,
        messages: &[ChatMessage],
    ) -> Result<Completion, LlmError> {
        let key = self.resolve_key(spec)?.expect("gemini key is required");
        let base = self.resolve_base_url(spec)?;
        let body = gemini::build_body(messages);
        let url = gemini::build_url(&base, model_id, &key);

        let resp = self
            .http
            .post(url)
            .json(&body)
            .send()
            .await
            .map_err(|e| transport(spec.name, e))?;

        let v = read_json(spec.name, resp).await?;
        gemini::parse_response(model_id, &v)
    }
}

fn transport(provider: &str, e: reqwest::Error) -> LlmError {
    LlmError::Transport { provider: provider.to_string(), message: e.to_string() }
}

/// Check the HTTP status and decode the JSON body, mapping non-success to
/// [`LlmError::Api`] and decode failures to [`LlmError::Parse`].
async fn read_json(provider: &str, resp: reqwest::Response) -> Result<Value, LlmError> {
    let status = resp.status();
    let text = resp
        .text()
        .await
        .map_err(|e| transport(provider, e))?;

    if !status.is_success() {
        let mut body = text;
        body.truncate(2048);
        return Err(LlmError::Api { provider: provider.to_string(), status: status.as_u16(), body });
    }

    serde_json::from_str(&text).map_err(|e| LlmError::Parse {
        provider: provider.to_string(),
        message: format!("invalid JSON: {e}"),
    })
}

/// Builder for [`LlmClient`] with explicit keys / base URLs.
#[derive(Debug, Default, Clone)]
pub struct LlmClientBuilder {
    keys: HashMap<String, String>,
    base_urls: HashMap<String, String>,
    max_tokens: Option<u32>,
}

impl LlmClientBuilder {
    /// Set an explicit API key for a provider (overrides the env var).
    pub fn api_key(mut self, provider: impl Into<String>, key: impl Into<String>) -> Self {
        self.keys.insert(provider.into(), key.into());
        self
    }

    /// Set an explicit base URL for a provider (overrides the default / env).
    pub fn base_url(mut self, provider: impl Into<String>, url: impl Into<String>) -> Self {
        self.base_urls.insert(provider.into(), url.into());
        self
    }

    /// Set the `max_tokens` requested on every completion.
    pub fn max_tokens(mut self, max_tokens: u32) -> Self {
        self.max_tokens = Some(max_tokens);
        self
    }

    /// Finish building the client.
    pub fn build(self) -> LlmClient {
        LlmClient {
            http: reqwest::Client::new(),
            keys: self.keys,
            base_urls: self.base_urls,
            max_tokens: self.max_tokens.unwrap_or(DEFAULT_MAX_TOKENS),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn unknown_provider_errors() {
        let c = LlmClient::builder().build();
        let err = c.complete("bogus/x", &[ChatMessage::user("hi")]).await.unwrap_err();
        assert!(matches!(err, LlmError::UnknownProvider(p) if p == "bogus"));
    }

    #[tokio::test]
    async fn invalid_model_string_errors() {
        let c = LlmClient::builder().build();
        let err = c.complete("/nope", &[ChatMessage::user("hi")]).await.unwrap_err();
        assert!(matches!(err, LlmError::InvalidModel(_)));
    }

    #[tokio::test]
    async fn unsupported_provider_errors() {
        let c = LlmClient::builder().build();
        let err = c.complete("bedrock/claude", &[ChatMessage::user("hi")]).await.unwrap_err();
        assert!(matches!(err, LlmError::Unsupported(p, _) if p == "bedrock"));
    }

    #[tokio::test]
    async fn missing_key_errors_without_network() {
        // No key configured and (assuming CI) no OPENAI_API_KEY → MissingApiKey
        // is raised before any network call. Guard against a real key in env.
        if std::env::var("OPENAI_API_KEY").is_ok() {
            return;
        }
        let c = LlmClient::builder().build();
        let err = c.complete("openai/gpt-4o", &[ChatMessage::user("hi")]).await.unwrap_err();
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
        let c = LlmClient::builder().api_key("openai", "sk-explicit").build();
        let spec = registry::lookup("openai").unwrap();
        assert_eq!(c.resolve_key(spec).unwrap(), Some("sk-explicit".to_string()));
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
