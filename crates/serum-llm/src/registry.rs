//! The provider registry: one static table entry per provider maps a litellm
//! provider name to its transport, default base URL, and API-key env var(s).
//!
//! Adding a provider is a single [`ProviderSpec`] entry — nothing else in the
//! crate needs to change.

/// The wire protocol used to talk to a provider.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Transport {
    /// Anthropic native Messages API (`POST /v1/messages`, `x-api-key`).
    Anthropic,
    /// OpenAI-compatible Chat Completions (`POST {base}/chat/completions`,
    /// `Authorization: Bearer`). Covers OpenAI, Groq, Mistral, DeepSeek,
    /// Together, Perplexity, xAI, OpenRouter, Fireworks, Azure, Ollama.
    OpenAiCompat,
    /// Google Gemini native `generateContent`.
    Gemini,
    /// Recognized but not implemented in this build (heavier auth — future work).
    Unsupported,
}

/// How a provider's base URL is resolved.
#[derive(Debug, Clone, Copy)]
pub enum BaseUrl {
    /// A fixed default base URL.
    Fixed(&'static str),
    /// Read from an env var, falling back to the given default (Ollama).
    EnvOr(&'static str, &'static str),
    /// Must come from an env var; no default (Azure).
    EnvRequired(&'static str),
    /// No base URL applies (Gemini uses a fixed host internally / stubs).
    None,
}

/// A single registry entry describing one provider.
#[derive(Debug, Clone, Copy)]
pub struct ProviderSpec {
    /// The litellm provider name (the `provider/` prefix of a model string).
    pub name: &'static str,
    /// The transport used to reach it.
    pub transport: Transport,
    /// How to resolve its base URL.
    pub base_url: BaseUrl,
    /// API-key env var names, in priority order (aliases accepted). Empty for
    /// providers that need no key.
    pub api_key_envs: &'static [&'static str],
    /// Whether a missing API key is tolerated (Ollama — local, key optional).
    pub key_optional: bool,
}

/// The full provider table. One entry per supported provider.
pub(crate) const PROVIDERS: &[ProviderSpec] = &[
    // --- Anthropic native -------------------------------------------------
    ProviderSpec {
        name: "anthropic",
        transport: Transport::Anthropic,
        base_url: BaseUrl::Fixed("https://api.anthropic.com"),
        api_key_envs: &["ANTHROPIC_API_KEY"],
        key_optional: false,
    },
    // --- OpenAI-compatible ------------------------------------------------
    ProviderSpec {
        name: "openai",
        transport: Transport::OpenAiCompat,
        base_url: BaseUrl::Fixed("https://api.openai.com/v1"),
        api_key_envs: &["OPENAI_API_KEY"],
        key_optional: false,
    },
    ProviderSpec {
        name: "groq",
        transport: Transport::OpenAiCompat,
        base_url: BaseUrl::Fixed("https://api.groq.com/openai/v1"),
        api_key_envs: &["GROQ_API_KEY"],
        key_optional: false,
    },
    ProviderSpec {
        name: "mistral",
        transport: Transport::OpenAiCompat,
        base_url: BaseUrl::Fixed("https://api.mistral.ai/v1"),
        api_key_envs: &["MISTRAL_API_KEY"],
        key_optional: false,
    },
    ProviderSpec {
        name: "deepseek",
        transport: Transport::OpenAiCompat,
        base_url: BaseUrl::Fixed("https://api.deepseek.com/v1"),
        api_key_envs: &["DEEPSEEK_API_KEY"],
        key_optional: false,
    },
    ProviderSpec {
        name: "together",
        transport: Transport::OpenAiCompat,
        base_url: BaseUrl::Fixed("https://api.together.xyz/v1"),
        api_key_envs: &["TOGETHER_API_KEY", "TOGETHERAI_API_KEY"],
        key_optional: false,
    },
    ProviderSpec {
        name: "perplexity",
        transport: Transport::OpenAiCompat,
        base_url: BaseUrl::Fixed("https://api.perplexity.ai"),
        api_key_envs: &["PERPLEXITYAI_API_KEY"],
        key_optional: false,
    },
    ProviderSpec {
        name: "xai",
        transport: Transport::OpenAiCompat,
        base_url: BaseUrl::Fixed("https://api.x.ai/v1"),
        api_key_envs: &["XAI_API_KEY"],
        key_optional: false,
    },
    ProviderSpec {
        name: "openrouter",
        transport: Transport::OpenAiCompat,
        base_url: BaseUrl::Fixed("https://openrouter.ai/api/v1"),
        api_key_envs: &["OPENROUTER_API_KEY"],
        key_optional: false,
    },
    ProviderSpec {
        name: "fireworks",
        transport: Transport::OpenAiCompat,
        base_url: BaseUrl::Fixed("https://api.fireworks.ai/inference/v1"),
        api_key_envs: &["FIREWORKS_API_KEY"],
        key_optional: false,
    },
    ProviderSpec {
        name: "azure",
        transport: Transport::OpenAiCompat,
        base_url: BaseUrl::EnvRequired("AZURE_API_BASE"),
        api_key_envs: &["AZURE_API_KEY"],
        key_optional: false,
    },
    ProviderSpec {
        name: "ollama",
        transport: Transport::OpenAiCompat,
        base_url: BaseUrl::EnvOr("OLLAMA_API_BASE", "http://localhost:11434"),
        // Ollama Cloud (https://ollama.com) needs `Authorization: Bearer`; when
        // OLLAMA_API_KEY is set it is sent, otherwise keyless localhost still works.
        api_key_envs: &["OLLAMA_API_KEY"],
        key_optional: true,
    },
    // --- Google Gemini native --------------------------------------------
    ProviderSpec {
        name: "gemini",
        transport: Transport::Gemini,
        base_url: BaseUrl::Fixed("https://generativelanguage.googleapis.com/v1beta"),
        api_key_envs: &["GEMINI_API_KEY", "GOOGLE_API_KEY"],
        key_optional: false,
    },
    // --- Stubbed (heavier auth — future work) ----------------------------
    // TODO(bedrock): AWS Bedrock uses SigV4 request signing; wire it behind a
    // dedicated transport once the aws-sigv4 dependency is acceptable.
    ProviderSpec {
        name: "bedrock",
        transport: Transport::Unsupported,
        base_url: BaseUrl::None,
        api_key_envs: &[],
        key_optional: true,
    },
    // TODO(vertex): Google Vertex AI uses OAuth2 service-account tokens (ADC);
    // wire it once the google-auth flow is available.
    ProviderSpec {
        name: "vertex",
        transport: Transport::Unsupported,
        base_url: BaseUrl::None,
        api_key_envs: &[],
        key_optional: true,
    },
];

/// Look up a provider spec by its litellm name.
pub(crate) fn lookup(name: &str) -> Option<&'static ProviderSpec> {
    PROVIDERS.iter().find(|p| p.name == name)
}

/// The list of provider names in the registry, in table order.
pub fn provider_names() -> &'static [&'static str] {
    // Built once; the registry is `const` so this is a fixed set.
    use std::sync::OnceLock;
    static NAMES: OnceLock<Vec<&'static str>> = OnceLock::new();
    NAMES.get_or_init(|| PROVIDERS.iter().map(|p| p.name).collect())
}

/// Whether the `provider/` prefix of `model` is a provider this crate knows how
/// to reach (including the stubbed `bedrock`/`vertex`).
pub fn provider_is_known(model: &str) -> bool {
    split_model(model).and_then(|(p, _)| lookup(p)).is_some()
}

/// Whether credentials for `model`'s provider are available **in the
/// environment** (or the provider needs no key). Providers that are recognized
/// but not implemented ([`Transport::Unsupported`]) always return `false`.
///
/// This checks env vars only — it does not see keys supplied via the builder —
/// so it is the right gate for the CLI's "run live vs fall back to mock"
/// decision.
pub fn credentials_available(model: &str) -> bool {
    let Some((provider, _)) = split_model(model) else {
        return false;
    };
    let Some(spec) = lookup(provider) else {
        return false;
    };
    if spec.transport == Transport::Unsupported {
        return false;
    }
    if spec.key_optional {
        return true;
    }
    spec.api_key_envs
        .iter()
        .any(|e| std::env::var(e).map(|v| !v.is_empty()).unwrap_or(false))
}

/// Split a litellm-style `provider/model` string into `(provider, model)`.
///
/// The first `/` separates the provider from the (possibly slash-containing)
/// upstream model id, e.g. `openrouter/anthropic/claude-opus-4-8` →
/// `("openrouter", "anthropic/claude-opus-4-8")`. A bare `provider` with no
/// slash yields an empty model id (transports may apply a default).
pub fn split_model(spec: &str) -> Option<(&str, &str)> {
    let spec = spec.trim();
    if spec.is_empty() {
        return None;
    }
    match spec.split_once('/') {
        Some((provider, model)) if !provider.is_empty() => Some((provider, model)),
        Some(_) => None, // leading slash, no provider
        None => Some((spec, "")), // bare provider name
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_basic() {
        assert_eq!(split_model("anthropic/claude-opus-4-8"), Some(("anthropic", "claude-opus-4-8")));
        assert_eq!(split_model("openai/gpt-4o"), Some(("openai", "gpt-4o")));
    }

    #[test]
    fn split_keeps_slashes_in_model() {
        assert_eq!(
            split_model("openrouter/anthropic/claude-opus-4-8"),
            Some(("openrouter", "anthropic/claude-opus-4-8"))
        );
    }

    #[test]
    fn split_bare_provider() {
        assert_eq!(split_model("anthropic"), Some(("anthropic", "")));
    }

    #[test]
    fn split_rejects_empty_and_leading_slash() {
        assert_eq!(split_model(""), None);
        assert_eq!(split_model("/gpt-4o"), None);
    }

    #[test]
    fn lookup_finds_and_misses() {
        assert!(lookup("groq").is_some());
        assert!(lookup("nope").is_none());
    }

    #[test]
    fn registry_has_all_transports() {
        assert!(PROVIDERS.iter().any(|p| p.transport == Transport::Anthropic));
        assert!(PROVIDERS.iter().any(|p| p.transport == Transport::OpenAiCompat));
        assert!(PROVIDERS.iter().any(|p| p.transport == Transport::Gemini));
        assert!(PROVIDERS.iter().any(|p| p.transport == Transport::Unsupported));
    }
}
