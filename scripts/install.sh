#!/usr/bin/env bash
# Install the serum CLI.
#
#   curl -fsSL https://raw.githubusercontent.com/agentskillspro/serum/main/scripts/install.sh | bash
#   SERUM_VERSION=v0.1.0 SERUM_INSTALL_DIR=$HOME/.local/bin bash install.sh
#
# Downloads the release binary for this platform and checks it against the
# release's SHA256SUMS. If there is no release binary (or the download fails)
# and this script runs from a serum checkout (the GitHub Action does), it builds
# from that checkout with cargo instead.
set -euo pipefail

REPO=agentskillspro/serum
VERSION="${SERUM_VERSION:-latest}"
DEST="${SERUM_INSTALL_DIR:-$HOME/.local/bin}"
SRC_DIR="${SERUM_SOURCE_DIR:-$(cd "$(dirname "${BASH_SOURCE[0]:-$0}")/.." 2>/dev/null && pwd || true)}"

case "$(uname -s)-$(uname -m)" in
  Linux-x86_64)            asset=linux-x86_64;   ext=tar.gz ;;
  Linux-aarch64|Linux-arm64) asset=linux-arm64;  ext=tar.gz ;;
  Darwin-x86_64)           asset=darwin-x86_64;  ext=tar.gz ;;
  Darwin-arm64)            asset=darwin-arm64;   ext=tar.gz ;;
  MINGW*-x86_64|MSYS*-x86_64|CYGWIN*-x86_64) asset=windows-x86_64; ext=zip ;;
  *) asset=""; ext="" ;;
esac
bin=serum; [ "$ext" = zip ] && bin=serum.exe

if [ "$VERSION" = latest ]; then
  base="https://github.com/$REPO/releases/latest/download"
else
  base="https://github.com/$REPO/releases/download/$VERSION"
fi

mkdir -p "$DEST"
tmp="$(mktemp -d)"; trap 'rm -rf "$tmp"' EXIT

download() {
  [ -n "$asset" ] || return 1
  curl -fsSL "$base/serum-$asset.$ext" -o "$tmp/serum.$ext" || return 1
  curl -fsSL "$base/SHA256SUMS" -o "$tmp/SHA256SUMS" || return 1
  want=$(grep " serum-$asset.$ext\$" "$tmp/SHA256SUMS" | cut -d' ' -f1)
  if command -v sha256sum >/dev/null; then have=$(sha256sum "$tmp/serum.$ext" | cut -d' ' -f1)
  else have=$(shasum -a 256 "$tmp/serum.$ext" | cut -d' ' -f1); fi
  if [ -z "$want" ] || [ "$want" != "$have" ]; then
    echo "checksum mismatch for serum-$asset.$ext" >&2; return 1
  fi
  if [ "$ext" = zip ]; then unzip -q "$tmp/serum.$ext" -d "$tmp"; else tar -xzf "$tmp/serum.$ext" -C "$tmp"; fi
  install -m 0755 "$tmp/$bin" "$DEST/$bin" 2>/dev/null || { cp "$tmp/$bin" "$DEST/$bin"; chmod +x "$DEST/$bin"; }
}

build_from_source() {
  command -v cargo >/dev/null || { echo "cargo not found; install Rust (https://rustup.rs)" >&2; return 1; }
  if [ -f "$SRC_DIR/crates/serum-cli/Cargo.toml" ]; then
    echo "no release binary available; building serum from $SRC_DIR" >&2
    cargo install --locked --quiet --path "$SRC_DIR/crates/serum-cli" --root "$tmp/root"
  else
    # Run through curl | bash there is no checkout: build the requested tag,
    # or main for "latest".
    if [ "$VERSION" = latest ]; then ref=(--branch main); else ref=(--tag "$VERSION"); fi
    echo "no release binary available; building serum ${ref[1]} from github.com/$REPO" >&2
    cargo install --locked --quiet --git "https://github.com/$REPO" "${ref[@]}" --root "$tmp/root" serum-cli
  fi
  cp "$tmp/root/bin/$bin" "$DEST/$bin"
}

if download; then
  echo "installed serum $VERSION ($asset) to $DEST/$bin" >&2
elif build_from_source; then
  echo "installed serum (built from source) to $DEST/$bin" >&2
else
  echo "could not install serum: no release binary for ${asset:-this platform} at $base." >&2
  echo "Install Rust (https://rustup.rs), then: cargo install --locked --git https://github.com/$REPO serum-cli" >&2
  exit 1
fi

if [ -n "${GITHUB_PATH:-}" ]; then echo "$DEST" >> "$GITHUB_PATH"; fi
case ":$PATH:" in *":$DEST:"*) ;; *) [ -n "${GITHUB_PATH:-}" ] || echo "add $DEST to your PATH" >&2 ;; esac
