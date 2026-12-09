//! Local signing: `serum keygen`, `assess --sign`, `serum verify`.
//!
//! The key lives in `<config dir>/serum/signing.key` (0600), or comes from the
//! `SERUM_SIGNING_KEY` environment variable (hex seed) — the CI path.

use std::path::PathBuf;

use anyhow::{bail, Context, Result};
use serde_json::{json, Value};
use serum_core::Assessment;
use serum_sign::{SignedEnvelope, SigningKey};

/// `<config dir>/serum`, honouring `SERUM_CONFIG_DIR`.
pub fn config_dir() -> Result<PathBuf> {
    if let Some(dir) = std::env::var_os("SERUM_CONFIG_DIR").filter(|v| !v.is_empty()) {
        return Ok(PathBuf::from(dir));
    }
    Ok(dirs::config_dir()
        .context("cannot find a config directory; set SERUM_CONFIG_DIR")?
        .join("serum"))
}

pub fn key_path() -> Result<PathBuf> {
    Ok(config_dir()?.join("signing.key"))
}

/// Write a secret (credential or signing key) so that only the owner can
/// read it, atomically:
///
/// - the content goes to a new 0600 temp file in the same directory, which is
///   then renamed over the target — an existing file with looser permissions
///   is replaced, never reused, and an interrupted write leaves the old file;
/// - a symlink at the target is refused rather than followed.
///
/// On Windows the file inherits the user profile's ACL (per-user by default).
pub fn write_private(path: &std::path::Path, contents: &str) -> Result<()> {
    use std::io::Write as _;
    let dir = match path.parent() {
        Some(d) if !d.as_os_str().is_empty() => d.to_path_buf(),
        _ => std::path::PathBuf::from("."),
    };
    std::fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
    if let Ok(meta) = std::fs::symlink_metadata(path) {
        if meta.file_type().is_symlink() {
            anyhow::bail!(
                "refusing to write a secret through the symlink {}; replace it with a regular file",
                path.display()
            );
        }
    }
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "secret".into());
    let tmp = dir.join(format!(".{name}.{}.tmp", std::process::id()));
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    let result = (|| -> Result<()> {
        let mut f = options
            .open(&tmp)
            .with_context(|| format!("writing {}", tmp.display()))?;
        f.write_all(contents.as_bytes())?;
        f.sync_all()?;
        std::fs::rename(&tmp, path).with_context(|| format!("writing {}", path.display()))?;
        Ok(())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

/// Load the signing key: `SERUM_SIGNING_KEY`, then the key file.
pub fn load_key() -> Result<SigningKey> {
    if let Ok(hex) = std::env::var("SERUM_SIGNING_KEY") {
        if !hex.trim().is_empty() {
            return SigningKey::from_hex(&hex).context("SERUM_SIGNING_KEY is not a valid key");
        }
    }
    let path = key_path()?;
    if !path.exists() {
        bail!("no signing key yet. Run `serum keygen` once (or set SERUM_SIGNING_KEY in CI).");
    }
    let raw =
        std::fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
    SigningKey::from_hex(&raw).with_context(|| format!("{} is not a valid key", path.display()))
}

/// `serum keygen`.
pub fn keygen(force: bool) -> Result<()> {
    let path = key_path()?;
    if path.exists() && !force {
        let key = load_key()?;
        println!("A signing key already exists at {}", path.display());
        println!("  key id      {}", key.key_id());
        println!("  public key  {}", key.public_key_hex());
        println!("Use --force to replace it (old scorecards stay verifiable).");
        return Ok(());
    }
    let key = SigningKey::generate()?;
    write_private(&path, &(key.to_hex() + "\n"))?;
    println!("Created signing key {}", path.display());
    println!("  key id      {}", key.key_id());
    println!("  public key  {}", key.public_key_hex());
    println!();
    println!(
        "Share the public key so others can pin it: serum verify <file> --pubkey <public key>"
    );
    println!("For CI, store the contents of the key file as the secret SERUM_SIGNING_KEY.");
    Ok(())
}

/// RFC 3339 UTC timestamp for "now", without a date-time dependency.
pub fn now_rfc3339() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let (days, rem) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    // Civil-from-days (Howard Hinnant).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        rem / 3600,
        (rem % 3600) / 60,
        rem % 60
    )
}

/// Wrap a scorecard and its battery fingerprint in a signed envelope.
pub fn sign_assessment(
    a: &Assessment,
    battery: &crate::batteries::Loaded,
) -> Result<SignedEnvelope> {
    let key = load_key()?;
    let payload = json!({
        "scorecard": a,
        "battery": {
            "name": a.psyche,
            "version": a.psyche_version,
            "vertical": battery.psyche.vertical,
            "source": battery.source,
            "sha256": serum_sign::sha256_hex(battery.raw.as_bytes()),
        },
        "serum_version": env!("CARGO_PKG_VERSION"),
        "signed_at": now_rfc3339(),
    });
    Ok(SignedEnvelope::sign(payload, &key)?)
}

/// `serum verify`. Returns the payload and signer key id on success.
pub fn verify(
    file: &std::path::Path,
    pubkey: Option<&str>,
    battery: Option<&str>,
) -> Result<(Value, String)> {
    let raw =
        std::fs::read_to_string(file).with_context(|| format!("reading {}", file.display()))?;
    let env: SignedEnvelope = serde_json::from_str(&raw)
        .with_context(|| format!("{} is not a signed serum scorecard", file.display()))?;
    match pubkey {
        Some(pk) => env.verify_with_key(pk)?,
        None => env.verify()?,
    }
    if let Some(b) = battery {
        let loaded = crate::batteries::load(b)?;
        let want = serum_sign::sha256_hex(loaded.raw.as_bytes());
        let got = env.payload["battery"]["sha256"]
            .as_str()
            .unwrap_or_default();
        if want != got {
            bail!(
                "signature is valid, but the scorecard was produced with a different battery \
                 than `{b}` (sha256 {got} vs {want})"
            );
        }
    }
    Ok((env.payload, env.signature.key_id))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn write_private_tightens_an_existing_loose_file() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile_dir();
        let p = dir.join("config.toml");
        std::fs::write(&p, "old").unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o644)).unwrap();
        write_private(&p, "token = \"x\"").unwrap();
        let mode = std::fs::metadata(&p).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "token = \"x\"");
        let leftovers = std::fs::read_dir(&dir).unwrap().count();
        assert_eq!(leftovers, 1, "temp file left behind");
    }

    #[cfg(unix)]
    #[test]
    fn write_private_refuses_symlinks() {
        let dir = tempfile_dir();
        let target = dir.join("elsewhere.txt");
        std::fs::write(&target, "keep me").unwrap();
        let link = dir.join("signing.key");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        assert!(write_private(&link, "secret").is_err());
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "keep me");
    }

    #[cfg(unix)]
    fn tempfile_dir() -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!(
            "serum-wp-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn timestamp_is_rfc3339_shaped() {
        let t = now_rfc3339();
        assert_eq!(t.len(), 20, "{t}");
        assert!(t.ends_with('Z'));
        assert_eq!(&t[4..5], "-");
        assert_eq!(&t[10..11], "T");
        assert!(t.as_str() > "2024-01-01");
    }
}
