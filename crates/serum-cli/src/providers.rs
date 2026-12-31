//! Provider readiness: which providers can run right now (API key in the
//! environment, or a local Ollama daemon), and how the CLI picks a default
//! candidate and judge from them.

use std::time::Duration;

use serum_llm::{registry, Transport};

/// Display order and preference order for automatic selection.
const PREFERENCE: &[&str] = &[
    "anthropic",
    "openai",
    "gemini",
    "groq",
    "mistral",
    "deepseek",
    "xai",
    "openrouter",
    "together",
    "fireworks",
    "perplexity",
    "azure",
    "ollama",
    "bedrock",
];

const BEDROCK_SETUP: &str =
    "set AWS_REGION, AWS_ACCESS_KEY_ID and AWS_SECRET_ACCESS_KEY (plus AWS_SESSION_TOKEN for temporary credentials)";

/// One provider's status.
#[derive(Debug, Clone, serde::Serialize)]
pub struct Status {
    pub provider: &'static str,
    pub ready: bool,
    /// The model the CLI would use for this provider by default.
    pub default_model: Option<String>,
    /// How to make it ready (or how it is ready).
    pub detail: String,
}

/// The local Ollama endpoint, if a daemon answers within a short timeout:
/// `(base_url, installed model names)`.
pub async fn local_ollama() -> Option<(String, Vec<String>)> {
    let base = std::env::var("OLLAMA_API_BASE")
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "http://localhost:11434".to_string());
    let base = base.trim_end_matches('/').to_string();
    let client = reqwest::Client::builder()
        .timeout(Duration::from_millis(800))
        .build()
        .ok()?;
    let mut req = client.get(format!("{base}/api/tags"));
    if let Some(key) = std::env::var("OLLAMA_API_KEY")
        .ok()
        .filter(|k| !k.is_empty())
    {
        req = req.bearer_auth(key); // Ollama Cloud
    }
    let resp = req.send().await.ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let v: serde_json::Value = resp.json().await.ok()?;
    let models = v["models"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|m| m["name"].as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    Some((base, models))
}

/// Check every implemented provider. Only contacts the network to look for a
/// local Ollama daemon.
pub async fn check_all() -> Vec<Status> {
    let ollama = local_ollama().await;
    let mut out = Vec::new();
    for name in PREFERENCE {
        let Some(spec) = registry::provider(name) else {
            continue;
        };
        if spec.transport == Transport::Unsupported {
            continue;
        }
        let model = format!("{name}/{}", spec.default_model);
        if *name == "ollama" {
            match &ollama {
                Some((base, models)) => {
                    let pick = models.first().cloned();
                    let detail = if pick.is_some() {
                        format!("running at {base} ({} model(s) installed)", models.len())
                    } else {
                        format!(
                            "running at {base}, but no models pulled — try `ollama pull llama3.2`"
                        )
                    };
                    out.push(Status {
                        provider: name,
                        ready: pick.is_some(),
                        default_model: pick.map(|m| format!("ollama/{m}")),
                        detail,
                    });
                }
                None => out.push(Status {
                    provider: name,
                    ready: false,
                    default_model: Some(model.clone()),
                    detail: "start `ollama serve` (or set OLLAMA_API_BASE)".into(),
                }),
            }
            continue;
        }
        let ready = serum_llm::credentials_available(&model);
        let envs = spec.api_key_envs.join(" or ");
        let detail = if spec.transport == Transport::Bedrock {
            if ready {
                "AWS credentials found, select explicitly with --model or --judge".into()
            } else {
                BEDROCK_SETUP.into()
            }
        } else if ready {
            "key found in environment".to_string()
        } else if *name == "azure" {
            format!("set {envs} and AZURE_API_BASE")
        } else {
            format!("set {envs}")
        };
        out.push(Status {
            provider: name,
            ready,
            default_model: Some(model),
            detail,
        });
    }
    out
}

/// Whether `model` can run live now: its key is set, or — for `ollama/` —
/// the configured daemon answers.
pub async fn is_ready(model: &str) -> bool {
    if let Some(("ollama", name)) = serum_llm::split_model(model) {
        return match local_ollama().await {
            Some((_, installed)) => ollama_has(&installed, name),
            None => false,
        };
    }
    serum_llm::credentials_available(model)
}

/// Whether an Ollama daemon's model list contains `name` (`llama3.2` matches
/// `llama3.2:latest`). Ollama Cloud (a key is set) serves models that aren't
/// listed locally, so anything goes there.
fn ollama_has(installed: &[String], name: &str) -> bool {
    if std::env::var("OLLAMA_API_KEY").is_ok_and(|k| !k.is_empty()) {
        return true;
    }
    installed
        .iter()
        .any(|m| m == name || m.strip_suffix(":latest") == Some(name))
}

/// Why an `ollama/` model can't run: no daemon, or the model isn't pulled.
pub async fn ollama_hint(model: &str) -> Option<String> {
    let ("ollama", name) = serum_llm::split_model(model)? else {
        return None;
    };
    match local_ollama().await {
        None => None,
        Some((_, installed)) if !ollama_has(&installed, name) => Some(format!(
            "Ollama is running but `{name}` isn't pulled — run `ollama pull {name}` (installed: {})",
            if installed.is_empty() { "none".into() } else { installed.join(", ") }
        )),
        Some(_) => None,
    }
}

/// General AWS credentials may already be present for unrelated tasks.
/// Only send probes or reference answers to Bedrock on explicit selection.
pub fn first_ready(statuses: &[Status]) -> Option<String> {
    statuses
        .iter()
        .find(|s| s.ready && s.provider != "bedrock")
        .and_then(|s| s.default_model.clone())
}

/// Explain why `model` can't run, for error messages.
pub fn not_ready_hint(model: &str) -> String {
    let Some((provider, _)) = serum_llm::split_model(model) else {
        return format!("`{model}` is not a provider/model string (e.g. openai/gpt-4o-mini)");
    };
    match registry::provider(provider) {
        None => format!(
            "unknown provider `{provider}`. Known: {}",
            serum_llm::registry::provider_names().join(", ")
        ),
        Some(spec) if spec.transport == Transport::Unsupported => {
            format!("`{provider}` is planned but not supported yet")
        }
        Some(spec) if spec.transport == Transport::Bedrock => BEDROCK_SETUP.into(),
        Some(spec) if provider == "ollama" => {
            let _ = spec;
            "no Ollama daemon answered (start it with `ollama serve`, or set OLLAMA_API_BASE)"
                .to_string()
        }
        Some(spec) => format!(
            "no API key for `{provider}` — set {}",
            spec.api_key_envs.join(" or ")
        ),
    }
}

/// Where a model's requests go, for the run plan: the provider's host, or
/// `local` for a daemon on this machine.
pub fn destination(model: &str) -> String {
    let Some((provider, _)) = serum_llm::split_model(model) else {
        return "unknown".into();
    };
    let Some(spec) = registry::provider(provider) else {
        return "unknown".into();
    };
    if spec.transport == Transport::Bedrock {
        return registry::bedrock_host().unwrap_or_else(|| "set AWS_REGION".into());
    }
    let env = |name: &str| std::env::var(name).ok().filter(|v| !v.is_empty());
    let base = match spec.base_url {
        registry::BaseUrl::Fixed(url) => Some(url.to_string()),
        registry::BaseUrl::EnvOr(name, default) => Some(env(name).unwrap_or(default.to_string())),
        registry::BaseUrl::EnvRequired(name) => env(name).or_else(|| Some(format!("${name}"))),
        registry::BaseUrl::None => None,
    };
    let Some(base) = base else {
        return "unsupported".into();
    };
    let host = base
        .split("://")
        .nth(1)
        .unwrap_or(&base)
        .split(['/', '?'])
        .next()
        .unwrap_or_default()
        .to_string();
    let hostname = host.split(':').next().unwrap_or_default();
    if matches!(hostname, "localhost" | "127.0.0.1" | "::1" | "[::1]") {
        format!("local ({host})")
    } else {
        host
    }
}

/// A ready local Ollama model from `doctor`'s statuses, if any.
pub fn ready_local(statuses: &[Status]) -> Option<String> {
    statuses
        .iter()
        .find(|s| s.ready && s.provider == "ollama")
        .and_then(|s| s.default_model.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn destinations() {
        assert_eq!(destination("openai/gpt-4o-mini"), "api.openai.com");
        assert_eq!(destination("anthropic/x"), "api.anthropic.com");
        assert_eq!(destination("bogus/x"), "unknown");
        assert_eq!(destination("vertex/x"), "unsupported");
    }
}
