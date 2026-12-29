//! The provider-neutral chat types: [`Role`], [`ChatMessage`], [`Completion`].

use serde::{Deserialize, Serialize};

/// The author of a chat message.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    /// A system / developer instruction. Anthropic, Gemini and Bedrock put these in
    /// a dedicated top-level field; OpenAI-compatible transports keep them as a
    /// `system`-role message.
    System,
    /// A message from the end user.
    User,
    /// A prior message from the assistant (for multi-turn context).
    Assistant,
}

/// One turn in a chat conversation.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatMessage {
    /// Who authored the message.
    pub role: Role,
    /// The message text.
    pub content: String,
}

impl ChatMessage {
    /// A `system`-role message.
    pub fn system(content: impl Into<String>) -> Self {
        ChatMessage {
            role: Role::System,
            content: content.into(),
        }
    }

    /// A `user`-role message.
    pub fn user(content: impl Into<String>) -> Self {
        ChatMessage {
            role: Role::User,
            content: content.into(),
        }
    }

    /// An `assistant`-role message.
    pub fn assistant(content: impl Into<String>) -> Self {
        ChatMessage {
            role: Role::Assistant,
            content: content.into(),
        }
    }
}

/// A completed chat-completion response, normalized across providers.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Completion {
    /// The concatenated text of the model's reply.
    pub text: String,
    /// The upstream model id that produced the reply (as reported by the
    /// provider when available, else the requested id).
    pub model: String,
    /// Prompt/input token count, when the provider reports it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input_tokens: Option<u32>,
    /// Completion/output token count, when the provider reports it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_tokens: Option<u32>,
}
