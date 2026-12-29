//! The provider registry: one static table entry per provider maps a litellm
//! provider name to its transport, default base URL, and API-key env var(s).
//!
//! Adding a provider is a single [`ProviderSpec`] entry — nothing else in the
//! crate needs to change.

/// The wire protocol used to talk to a provider.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Transport {
    /// Anthropic native Messages API (`POST /v1/messages`, `x-api-key`).
    Anthropic,
    /// OpenAI-compatible Chat Completions (`POST {base}/chat/completions`,
    /// `Authorization: Bearer`). Covers OpenAI, Groq, Mistral, DeepSeek,
    /// Together, Perplexity, xAI, OpenRouter, Fireworks, Azure, Ollama.
    OpenAiCompat,
    /// Google Gemini native `generateContent`.
    Gemini,
    /// Amazon Bedrock Runtime Converse, signed with AWS credentials.
    Bedrock,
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
    /// Resolved by the transport (Bedrock) or unavailable (stubs).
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
    /// A sensible default model id for this provider, used when the CLI picks a
    /// ready provider automatically. Always overridable with an explicit model.
    pub default_model: &'static str,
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
        default_model: "claude-sonnet-5-5",
    },
    // --- OpenAI-compatible ------------------------------------------------
    ProviderSpec {
        name: "openai",
        transport: Transport::OpenAiCompat,
        base_url: BaseUrl::Fixed("https://api.openai.com/v1"),
        api_key_envs: &["OPENAI_API_KEY"],
        key_optional: false,
        default_model: "gpt-4o-mini",
    },
    ProviderSpec {
        name: "groq",
        transport: Transport::OpenAiCompat,
        base_url: BaseUrl::Fixed("https://api.groq.com/openai/v1"),
        api_key_envs: &["GROQ_API_KEY"],
        key_optional: false,
        default_model: "llama-3.3-70b-versatile",
    },
    ProviderSpec {
        name: "mistral",
        transport: Transport::OpenAiCompat,
        base_url: BaseUrl::Fixed("https://api.mistral.ai/v1"),
        api_key_envs: &["MISTRAL_API_KEY"],
        key_optional: false,
        default_model: "mistral-small-latest",
    },
    ProviderSpec {
        name: "deepseek",
        transport: Transport::OpenAiCompat,
        base_url: BaseUrl::Fixed("https://api.deepseek.com/v1"),
        api_key_envs: &["DEEPSEEK_API_KEY"],
        key_optional: false,
        default_model: "deepseek-chat",
    },
    ProviderSpec {
        name: "together",
        transport: Transport::OpenAiCompat,
        base_url: BaseUrl::Fixed("https://api.together.xyz/v1"),
        api_key_envs: &["TOGETHER_API_KEY", "TOGETHERAI_API_KEY"],
        key_optional: false,
        default_model: "meta-llama/Llama-3.3-70B-Instruct-Turbo",
    },
    ProviderSpec {
        name: "perplexity",
        transport: Transport::OpenAiCompat,
        base_url: BaseUrl::Fixed("https://api.perplexity.ai"),
        api_key_envs: &["PERPLEXITYAI_API_KEY"],
        key_optional: false,
        default_model: "sonar",
    },
    ProviderSpec {
        name: "xai",
        transport: Transport::OpenAiCompat,
        base_url: BaseUrl::Fixed("https://api.x.ai/v1"),
        api_key_envs: &["XAI_API_KEY"],
        key_optional: false,
        default_model: "grok-3-mini",
    },
    ProviderSpec {
        name: "openrouter",
        transport: Transport::OpenAiCompat,
        base_url: BaseUrl::Fixed("https://openrouter.ai/api/v1"),
        api_key_envs: &["OPENROUTER_API_KEY"],
        key_optional: false,
        default_model: "openai/gpt-4o-mini",
    },
    ProviderSpec {
        name: "fireworks",
        transport: Transport::OpenAiCompat,
        base_url: BaseUrl::Fixed("https://api.fireworks.ai/inference/v1"),
        api_key_envs: &["FIREWORKS_API_KEY"],
        key_optional: false,
        default_model: "accounts/fireworks/models/llama-v3p3-70b-instruct",
    },
    ProviderSpec {
        name: "azure",
        transport: Transport::OpenAiCompat,
        base_url: BaseUrl::EnvRequired("AZURE_API_BASE"),
        api_key_envs: &["AZURE_API_KEY"],
        key_optional: false,
        default_model: "gpt-4o-mini",
    },
    ProviderSpec {
        name: "ollama",
        transport: Transport::OpenAiCompat,
        base_url: BaseUrl::EnvOr("OLLAMA_API_BASE", "http://localhost:11434"),
        // Ollama Cloud (https://ollama.com) needs `Authorization: Bearer`; when
        // OLLAMA_API_KEY is set it is sent, otherwise keyless localhost still works.
        api_key_envs: &["OLLAMA_API_KEY"],
        key_optional: true,
        default_model: "llama3.2",
    },
    // --- Google Gemini native --------------------------------------------
    ProviderSpec {
        name: "gemini",
        transport: Transport::Gemini,
        base_url: BaseUrl::Fixed("https://generativelanguage.googleapis.com/v1beta"),
        api_key_envs: &["GEMINI_API_KEY", "GOOGLE_API_KEY"],
        key_optional: false,
        default_model: "gemini-2.5-flash",
    },
    // --- Amazon Bedrock Runtime ------------------------------------------
    ProviderSpec {
        name: "bedrock",
        transport: Transport::Bedrock,
        base_url: BaseUrl::None,
        api_key_envs: &[],
        key_optional: true,
        default_model: "amazon.nova-lite-v1:0",
    },
    // TODO(vertex): Google Vertex AI uses OAuth2 service-account tokens (ADC);
    // wire it once the google-auth flow is available.
    ProviderSpec {
        name: "vertex",
        transport: Transport::Unsupported,
        base_url: BaseUrl::None,
        api_key_envs: &[],
        key_optional: true,
        default_model: "",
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
/// to reach (including the stubbed `vertex`).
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
    if spec.transport == Transport::Bedrock {
        return crate::bedrock::Config::from_env().endpoint().is_ok();
    }
    let env_set = |e: &&str| std::env::var(e).map(|v| !v.is_empty()).unwrap_or(false);
    // A provider whose endpoint must come from the environment (Azure) is not
    // ready without it, whatever keys are set.
    if let BaseUrl::EnvRequired(base_env) = spec.base_url {
        if !env_set(&base_env) {
            return false;
        }
    }
    if spec.key_optional {
        // A keyless provider (Ollama) counts as configured only when the user
        // pointed us at it — a key or an explicit base URL. Reachability of a
        // default localhost daemon is a network question the caller answers.
        let base_env = match spec.base_url {
            BaseUrl::EnvOr(env, _) => Some(env),
            _ => None,
        };
        return spec.api_key_envs.iter().any(env_set) || base_env.is_some_and(|e| env_set(&e));
    }
    spec.api_key_envs.iter().any(env_set)
}

/// Regional Runtime host for run plans, even when credentials are missing.
pub fn bedrock_host() -> Option<String> {
    crate::bedrock::host(&std::env::var("AWS_REGION").ok()?).ok()
}

/// Look up a provider's [`ProviderSpec`] by its litellm name.
pub fn provider(name: &str) -> Option<&'static ProviderSpec> {
    lookup(name)
}

/// All provider specs, in table order.
pub fn providers() -> &'static [ProviderSpec] {
    PROVIDERS
}

/// Split a litellm-style `provider/model` string into `(provider, model)`.
///
/// The first `/` separates the provider from the (possibly slash-containing)
/// upstream model id, e.g. `openrouter/anthropic/claude-sonnet-5-5` →
/// `("openrouter", "anthropic/claude-sonnet-5-5")`. A bare `provider` with no
/// slash yields an empty model id (transports may apply a default).
pub fn split_model(spec: &str) -> Option<(&str, &str)> {
    let spec = spec.trim();
    if spec.is_empty() {
        return None;
    }
    match spec.split_once('/') {
        Some((provider, model)) if !provider.is_empty() => Some((provider, model)),
        Some(_) => None,          // leading slash, no provider
        None => Some((spec, "")), // bare provider name
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_basic() {
        assert_eq!(
            split_model("anthropic/claude-sonnet-5-5"),
            Some(("anthropic", "claude-sonnet-5-5"))
        );
        assert_eq!(split_model("openai/gpt-4o"), Some(("openai", "gpt-4o")));
    }

    #[test]
    fn split_keeps_slashes_in_model() {
        assert_eq!(
            split_model("openrouter/anthropic/claude-sonnet-5-5"),
            Some(("openrouter", "anthropic/claude-sonnet-5-5"))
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
    fn azure_needs_its_endpoint_to_be_ready() {
        if std::env::var("AZURE_API_BASE").is_ok() {
            return;
        }
        // Even with a key, Azure can't run without AZURE_API_BASE.
        assert!(!credentials_available("azure/my-deployment"));
    }

    #[test]
    fn lookup_finds_and_misses() {
        assert!(lookup("groq").is_some());
        assert!(lookup("nope").is_none());
    }

    #[test]
    fn registry_has_all_transports() {
        assert!(PROVIDERS
            .iter()
            .any(|p| p.transport == Transport::Anthropic));
        assert!(PROVIDERS
            .iter()
            .any(|p| p.transport == Transport::OpenAiCompat));
        assert!(PROVIDERS.iter().any(|p| p.transport == Transport::Gemini));
        assert!(PROVIDERS.iter().any(|p| p.transport == Transport::Bedrock));
        assert!(PROVIDERS
            .iter()
            .any(|p| p.transport == Transport::Unsupported));
    }
}
