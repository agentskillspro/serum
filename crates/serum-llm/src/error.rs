//! Error type for the multi-provider LLM client.

use thiserror::Error;

/// Errors raised by [`crate::LlmClient`].
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum LlmError {
    /// The `provider/` prefix of a model string is not in the registry.
    #[error("unknown provider `{0}` (see LlmClient::supported_providers())")]
    UnknownProvider(String),

    /// A model string could not be split into `provider/model`.
    #[error(
        "invalid model string `{0}` — expected `provider/model` (e.g. `anthropic/claude-sonnet-5-5`)"
    )]
    InvalidModel(String),

    /// No API key was found (env var unset and none supplied) for the selected
    /// provider. The payload is the provider name.
    #[error("missing API key for provider `{0}`")]
    MissingApiKey(String),

    /// A base URL is required for this provider (e.g. Azure) but was not
    /// configured via env or the builder. The payload is the provider name.
    #[error("missing base URL for provider `{0}`")]
    MissingBaseUrl(String),

    /// Missing or invalid AWS signing configuration.
    #[error("invalid Bedrock configuration: {0}")]
    BedrockConfiguration(&'static str),

    /// The provider is recognized but not implemented in this build (Google Vertex).
    #[error("provider `{0}` is not supported yet: {1}")]
    Unsupported(String, String),

    /// A transport / network error occurred talking to the provider.
    #[error("transport error talking to `{provider}`: {message}")]
    Transport {
        /// The provider that was being called.
        provider: String,
        /// The underlying error detail.
        message: String,
    },

    /// The provider returned a non-success HTTP status.
    #[error("provider `{provider}` returned HTTP {status}: {body}")]
    Api {
        /// The provider that returned the error.
        provider: String,
        /// The HTTP status code.
        status: u16,
        /// The (truncated) response body.
        body: String,
    },

    /// The provider's response could not be parsed into a [`crate::Completion`].
    #[error("could not parse `{provider}` response: {message}")]
    Parse {
        /// The provider whose response failed to parse.
        provider: String,
        /// What went wrong.
        message: String,
    },

    /// The model declined to answer (e.g. Anthropic `stop_reason == "refusal"`).
    #[error("model `{model}` refused to answer (stop reason: {reason})")]
    Refused {
        /// The upstream model id.
        model: String,
        /// The stop reason / refusal category reported by the provider.
        reason: String,
    },
}
