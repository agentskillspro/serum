//! Optional AgentSkillsPro account commands: `login`, `logout`, `whoami`,
//! `publish`, `scorecards`, `leaderboard`.
//!
//! Nothing here runs unless one of those commands is invoked; every other
//! serum command works without an account. Credentials live in the shared
//! AgentSkillsPro config (`<config dir>/agentskillspro/config.toml`, written
//! 0600). Only the `token` and `workspace_id` keys are touched; anything else
//! in that file is preserved.
//!
//! Environment: `ASP_API_URL`, `ASP_API_KEY` and `ASP_CONFIG_DIR`.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Context, Result};
use serde::Deserialize;
use serde_json::Value;

/// The production API. Overridable with `ASP_API_URL`.
pub const DEFAULT_API_URL: &str = "https://api.agentskillspro.com";

/// Read an environment variable; empty values count as unset.
fn env_var(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.trim().is_empty())
}

pub fn api_url() -> String {
    env_var("ASP_API_URL")
        .unwrap_or_else(|| DEFAULT_API_URL.to_string())
        .trim_end_matches('/')
        .to_string()
}

/// Config directory name under the platform config dir.
const CONFIG_DIR: &str = "agentskillspro";

fn config_path() -> Result<PathBuf> {
    if let Some(dir) = env_var("ASP_CONFIG_DIR") {
        return Ok(PathBuf::from(dir).join("config.toml"));
    }
    let base =
        dirs::config_dir().context("cannot find a config directory to store credentials in")?;
    Ok(base.join(CONFIG_DIR).join("config.toml"))
}

fn load_table() -> Result<toml::Table> {
    let p = config_path()?;
    if !p.exists() {
        return Ok(toml::Table::new());
    }
    let raw = std::fs::read_to_string(&p).with_context(|| format!("reading {}", p.display()))?;
    raw.parse::<toml::Table>()
        .with_context(|| format!("parsing {}", p.display()))
}

fn save_table(t: &toml::Table) -> Result<()> {
    let p = config_path()?;
    let body = toml::to_string_pretty(t).context("serializing config")?;
    crate::signing::write_private(&p, &body)
}

/// The bearer token: `ASP_API_KEY`, then the shared config file.
pub fn token() -> Result<Option<String>> {
    if let Some(k) = env_var("ASP_API_KEY") {
        return Ok(Some(k.trim().to_string()));
    }
    Ok(load_table()?
        .get("token")
        .and_then(|v| v.as_str())
        .map(str::to_string))
}

fn store(token: &str, workspace_id: &str) -> Result<()> {
    let mut t = load_table()?;
    t.insert("token".into(), toml::Value::String(token.into()));
    t.insert(
        "workspace_id".into(),
        toml::Value::String(workspace_id.into()),
    );
    save_table(&t)
}

fn http() -> Result<reqwest::Client> {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(30))
        .user_agent(concat!("serum/", env!("CARGO_PKG_VERSION")))
        // The bearer token must only ever go to the configured API host.
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .context("building HTTP client")
}

async fn decode(resp: reqwest::Response, what: &str) -> Result<Value> {
    let status = resp.status();
    let body = resp.text().await.unwrap_or_default();
    if status.as_u16() == 401 {
        bail!("{what}: not signed in or the key was revoked — run `serum login`");
    }
    if !status.is_success() {
        // The API answers errors as `{"error": "..."}`; show just the message.
        if let Some(msg) = serde_json::from_str::<Value>(&body)
            .ok()
            .and_then(|v| v["error"].as_str().map(str::to_string))
        {
            bail!("{what}: {msg} (HTTP {status})");
        }
        let mut end = body.len().min(300);
        while !body.is_char_boundary(end) {
            end -= 1;
        }
        bail!("{what}: the API returned HTTP {status}: {}", &body[..end]);
    }
    serde_json::from_str(&body).with_context(|| format!("{what}: response is not JSON"))
}

fn require_token() -> Result<String> {
    token()?.ok_or_else(|| anyhow!("not signed in — run `serum login` (or set ASP_API_KEY)"))
}

async fn session(token: &str) -> Result<Value> {
    let resp = http()?
        .get(format!("{}/v1/auth/session", api_url()))
        .bearer_auth(token)
        .send()
        .await
        .context("contacting the AgentSkillsPro API")?;
    decode(resp, "session").await
}

#[derive(Deserialize)]
struct DeviceStart {
    device_code: String,
    user_code: String,
    verification_uri: String,
    interval: u64,
    expires_in: u64,
}

#[derive(Deserialize)]
struct DeviceGrant {
    token: String,
    workspace_id: String,
}

/// `serum login [--with-key KEY]`.
pub async fn login(with_key: Option<String>) -> Result<()> {
    if let Some(key) = with_key {
        let s = session(&key).await.context("that key was not accepted")?;
        let ws = s["workspace_id"].as_str().unwrap_or_default();
        store(&key, ws)?;
        println!("Signed in to workspace {ws}.");
        return Ok(());
    }

    let client = http()?;
    let start: DeviceStart = client
        .post(format!("{}/v1/auth/device/start", api_url()))
        .send()
        .await
        .context("contacting the AgentSkillsPro API")?
        .error_for_status()
        .context("the API refused to start a sign-in")?
        .json()
        .await
        .context("unexpected sign-in response")?;

    println!();
    println!(
        "  Open:  {}?code={}",
        start.verification_uri, start.user_code
    );
    println!("  Code:  {}", start.user_code);
    println!();
    println!("Waiting for approval… (Ctrl-C to cancel)");

    let deadline = Instant::now() + Duration::from_secs(start.expires_in);
    let interval = Duration::from_secs(start.interval.max(1));
    loop {
        if Instant::now() >= deadline {
            bail!("that sign-in expired before it was approved");
        }
        tokio::time::sleep(interval).await;
        let resp = client
            .post(format!("{}/v1/auth/device/poll", api_url()))
            .json(&serde_json::json!({ "device_code": start.device_code }))
            .send()
            .await
            .context("polling sign-in")?;
        match resp.status().as_u16() {
            200 => {
                let grant: DeviceGrant = resp.json().await.context("unexpected grant")?;
                store(&grant.token, &grant.workspace_id)?;
                println!("\nSigned in to workspace {}.", grant.workspace_id);
                return Ok(());
            }
            428 | 429 => continue,
            403 => bail!("sign-in was rejected in the browser"),
            410 => bail!("that sign-in expired — run `serum login` again"),
            s => bail!("unexpected HTTP {s} while waiting for approval"),
        }
    }
}

/// `serum logout`: forget the stored credential locally.
pub fn logout() -> Result<()> {
    let p = config_path()?;
    if !p.exists() {
        println!("Not signed in.");
        return Ok(());
    }
    let mut t = load_table()?;
    t.remove("token");
    t.remove("workspace_id");
    if t.is_empty() {
        std::fs::remove_file(&p).with_context(|| format!("removing {}", p.display()))?;
    } else {
        save_table(&t)?;
    }
    println!("Signed out. The key still exists on the workspace — revoke it in the console if it was lost.");
    Ok(())
}

/// `serum whoami`.
pub async fn whoami(json: bool) -> Result<()> {
    let Some(tok) = token()? else {
        if json {
            println!("{}", serde_json::json!({ "signed_in": false }));
        } else {
            println!("Not signed in. serum works fully without an account; `serum login` adds publishing.");
        }
        return Ok(());
    };
    let s = session(&tok).await?;
    if json {
        println!("{}", serde_json::to_string_pretty(&s)?);
    } else {
        println!("workspace  {}", s["workspace_id"].as_str().unwrap_or("?"));
        if let Some(email) = s["email"].as_str() {
            println!("account    {email}");
        }
        println!("api        {}", api_url());
    }
    Ok(())
}

/// `serum publish <signed scorecard>`.
pub async fn publish(file: &std::path::Path) -> Result<()> {
    // Read once, verify that exact envelope, and upload the same bytes: never
    // upload something different from what was checked.
    let raw =
        std::fs::read_to_string(file).with_context(|| format!("reading {}", file.display()))?;
    let envelope: serum_sign::SignedEnvelope = serde_json::from_str(&raw)
        .with_context(|| format!("{} is not a signed serum scorecard", file.display()))?;
    envelope.verify()?;
    let payload = envelope.payload.clone();
    let key_id = envelope.signature.key_id.clone();
    let tok = require_token()?;
    let resp = http()?
        .post(format!("{}/v1/serum/scorecards", api_url()))
        .bearer_auth(tok)
        .json(&envelope)
        .send()
        .await
        .context("contacting the AgentSkillsPro API")?;
    let v = decode(resp, "publish").await?;
    let card = &payload["scorecard"];
    println!(
        "Published {} · {} · AQ {:.1} (signed by {key_id})",
        card["psyche"].as_str().unwrap_or("?"),
        card["candidate"].as_str().unwrap_or("?"),
        card["aq"].as_f64().unwrap_or(0.0)
    );
    if let Some(id) = v["id"].as_str() {
        println!("id {id} · `serum scorecards {id}` shows it");
    }
    Ok(())
}

/// Shorten `s` to `max` characters for a table cell.
fn clip(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let mut out: String = s.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}

/// `serum scorecards [<id>] [--out FILE] [--json]`: the scorecards your
/// workspace published, or one of them. Fetching one re-verifies its signature
/// locally and, with `--out`, saves the envelope for `serum verify`.
pub async fn scorecards(id: Option<&str>, out: Option<&std::path::Path>, json: bool) -> Result<()> {
    let tok = require_token()?;
    let Some(id) = id else {
        if out.is_some() {
            bail!("--out needs a scorecard id: `serum scorecards <id> --out FILE`");
        }
        let resp = http()?
            .get(format!("{}/v1/serum/scorecards", api_url()))
            .bearer_auth(&tok)
            .send()
            .await
            .context("contacting the AgentSkillsPro API")?;
        let v = decode(resp, "scorecards").await?;
        if json {
            println!("{}", serde_json::to_string_pretty(&v)?);
            return Ok(());
        }
        let items = v["scorecards"].as_array().cloned().unwrap_or_default();
        if items.is_empty() {
            println!("No published scorecards yet. Sign a run (`serum assess <battery> -m <model> --sign --out run.json`), then `serum publish run.json`.");
            return Ok(());
        }
        println!(
            "{:<28} {:<20} {:<28} {:<34} {:>5}  MODE",
            "ID", "PUBLISHED", "BATTERY", "CANDIDATE", "AQ"
        );
        for c in &items {
            println!(
                "{:<28} {:<20} {:<28} {:<34} {:>5}  {}",
                c["id"].as_str().unwrap_or("?"),
                c["created_at"].as_str().unwrap_or("?"),
                clip(c["psyche"].as_str().unwrap_or("?"), 28),
                clip(c["candidate"].as_str().unwrap_or("?"), 34),
                c["aq"]
                    .as_f64()
                    .map(|a| format!("{a:.1}"))
                    .unwrap_or_else(|| "?".into()),
                c["mode"].as_str().unwrap_or("?"),
            );
        }
        return Ok(());
    };

    if id.is_empty()
        || !id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        bail!("`{id}` is not a scorecard id (they look like ssc_…; `serum scorecards` lists them)");
    }
    let resp = http()?
        .get(format!("{}/v1/serum/scorecards/{id}", api_url()))
        .bearer_auth(&tok)
        .send()
        .await
        .context("contacting the AgentSkillsPro API")?;
    let v = decode(resp, "scorecard").await?;
    let envelope: serum_sign::SignedEnvelope = serde_json::from_value(v["envelope"].clone())
        .context("the API returned this scorecard without a signed envelope")?;
    let verified = envelope.verify();
    if let Some(path) = out {
        std::fs::write(path, serde_json::to_string_pretty(&v["envelope"])? + "\n")
            .with_context(|| format!("writing {}", path.display()))?;
    }
    if json {
        println!("{}", serde_json::to_string_pretty(&v)?);
    } else {
        let s = |k: &str| v[k].as_str().unwrap_or("?").to_string();
        println!("id         {}", s("id"));
        println!("battery    {} {}", s("psyche"), s("psyche_version"));
        println!("candidate  {} ({})", s("candidate"), s("mode"));
        println!(
            "AQ         {} {}",
            v["aq"]
                .as_f64()
                .map(|a| format!("{a:.1}"))
                .unwrap_or_else(|| "?".into()),
            s("level")
        );
        println!("published  {}", s("created_at"));
        match &verified {
            Ok(()) => println!("signature  valid (key {})", envelope.signature.key_id),
            Err(e) => println!("signature  INVALID: {e}"),
        }
        if let Some(path) = out {
            println!(
                "\nSaved the signed scorecard to {0}. Check it any time with `serum verify {0}`.",
                path.display()
            );
        }
    }
    verified.context("the stored scorecard no longer verifies")?;
    Ok(())
}

/// `serum leaderboard <vertical>`: public, no sign-in needed.
pub async fn leaderboard(vertical: &str, json: bool) -> Result<()> {
    let mut req = http()?.get(format!("{}/v1/serum/leaderboards/{vertical}", api_url()));
    if let Some(tok) = token()? {
        req = req.bearer_auth(tok);
    }
    let resp = req
        .send()
        .await
        .context("contacting the AgentSkillsPro API")?;
    let v = decode(resp, "leaderboard").await?;
    if json {
        println!("{}", serde_json::to_string_pretty(&v)?);
        return Ok(());
    }
    let items = v["itemListElement"].as_array().cloned().unwrap_or_default();
    if items.is_empty() {
        println!("No leaderboard entries for `{vertical}` yet.");
        return Ok(());
    }
    println!("Leaderboard · {vertical}");
    for it in items {
        let item = &it["item"];
        println!(
            "  {:>2}. {:<40} AQ {}",
            it["position"].as_u64().unwrap_or(0),
            item["name"].as_str().or(it["name"].as_str()).unwrap_or("?"),
            item["aq"]
                .as_f64()
                .or(it["aq"].as_f64())
                .map(|a| format!("{a:.1}"))
                .unwrap_or_else(|| "?".into())
        );
    }
    if v["source"].as_str() == Some("seed") {
        println!("\n(illustrative seed data — not measured results)");
    }
    Ok(())
}
