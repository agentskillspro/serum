//! # serum-llm
//!
//! A multi-provider async chat-completion client for [Serum](https://github.com/agentskillspro/serum).
//! Serum tests models across providers, so it needs to actually call the major
//! LLM providers. This crate does that behind one small surface — [`LlmClient`]
//! and [`LlmClient::complete`] — using **litellm-style `provider/model` strings**
//! to pick the transport.
//!
//! ```no_run
//! use serum_llm::{ChatMessage, LlmClient};
//!
//! # async fn demo() -> Result<(), serum_llm::LlmError> {
//! let client = LlmClient::from_env();
//! let reply = client
//!     .complete("anthropic/claude-sonnet-5-5", &[ChatMessage::user("Say hi.")])
//!     .await?;
//! println!("{}", reply.text);
//! # Ok(())
//! # }
//! ```
//!
//! ## Providers
//!
//! Four transports cover the majors (litellm's provider list):
//!
//! | Provider     | Transport         | Default base URL                                        | API key env(s)                          |
//! |--------------|-------------------|---------------------------------------------------------|-----------------------------------------|
//! | `anthropic`  | Anthropic native  | `https://api.anthropic.com`                             | `ANTHROPIC_API_KEY`                     |
//! | `openai`     | OpenAI-compatible | `https://api.openai.com/v1`                            | `OPENAI_API_KEY`                        |
//! | `groq`       | OpenAI-compatible | `https://api.groq.com/openai/v1`                       | `GROQ_API_KEY`                          |
//! | `mistral`    | OpenAI-compatible | `https://api.mistral.ai/v1`                            | `MISTRAL_API_KEY`                       |
//! | `deepseek`   | OpenAI-compatible | `https://api.deepseek.com/v1`                          | `DEEPSEEK_API_KEY`                      |
//! | `together`   | OpenAI-compatible | `https://api.together.xyz/v1`                          | `TOGETHER_API_KEY` / `TOGETHERAI_API_KEY` |
//! | `perplexity` | OpenAI-compatible | `https://api.perplexity.ai`                            | `PERPLEXITYAI_API_KEY`                  |
//! | `xai`        | OpenAI-compatible | `https://api.x.ai/v1`                                  | `XAI_API_KEY`                           |
//! | `openrouter` | OpenAI-compatible | `https://openrouter.ai/api/v1`                         | `OPENROUTER_API_KEY`                    |
//! | `fireworks`  | OpenAI-compatible | `https://api.fireworks.ai/inference/v1`               | `FIREWORKS_API_KEY`                     |
//! | `azure`      | OpenAI-compatible | `$AZURE_API_BASE`                                      | `AZURE_API_KEY`                         |
//! | `ollama`     | OpenAI-compatible | `${OLLAMA_API_BASE:-http://localhost:11434}/v1` (key optional) | `OLLAMA_API_KEY` (optional; Bearer for Ollama Cloud) |
//! | `gemini`     | Gemini native     | `https://generativelanguage.googleapis.com/v1beta`    | `GEMINI_API_KEY` / `GOOGLE_API_KEY`     |
//! | `bedrock`    | Bedrock Converse  | `https://bedrock-runtime.$AWS_REGION.amazonaws.com`     | `AWS_ACCESS_KEY_ID`, `AWS_SECRET_ACCESS_KEY`, optional `AWS_SESSION_TOKEN` |
//!
//! **Google Vertex** (`vertex`) is recognized but returns [`LlmError::Unsupported`].
//!
//! ## Reliability
//!
//! Every request has a timeout ([`DEFAULT_TIMEOUT`], env
//! `SERUM_HTTP_TIMEOUT_SECS`) and transient failures — HTTP 429, 5xx, timeouts,
//! connection errors — are retried with exponential backoff and jitter
//! ([`DEFAULT_MAX_RETRIES`], env `SERUM_MAX_RETRIES`), honouring `Retry-After`.
//! API keys are only ever sent in headers, and transport errors never include
//! the request URL.
//!
//! A missing key for a selected provider surfaces as [`LlmError::MissingApiKey`]
//! *before* any network call. The registry is a single static table
//! ([`registry`]); adding a provider is one entry.

mod anthropic;
mod bedrock;
mod client;
mod error;
mod gemini;
mod message;
mod openai;
pub mod registry;

pub use client::{
    LlmClient, LlmClientBuilder, DEFAULT_MAX_RETRIES, DEFAULT_MAX_TOKENS, DEFAULT_TIMEOUT,
};
pub use error::LlmError;
pub use message::{ChatMessage, Completion, Role};
pub use registry::{
    credentials_available, provider_is_known, split_model, ProviderSpec, Transport,
};

/// The default Anthropic model id (`claude-sonnet-5-5`) — the recommended judge /
/// candidate model when a caller doesn't specify one.
pub const DEFAULT_ANTHROPIC_MODEL: &str = anthropic::DEFAULT_MODEL;

/// [`DEFAULT_ANTHROPIC_MODEL`] as a litellm `provider/model` string.
pub const DEFAULT_ANTHROPIC_SPEC: &str = "anthropic/claude-sonnet-5-5";

/// Compiles the README examples as doctests so they never drift from the API.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
pub struct ReadmeDoctests;
