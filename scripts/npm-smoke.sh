#!/usr/bin/env bash
# Build the CLI, package it the way a release does (for this platform only),
# install the npm wrapper from the packed tarballs into a scratch project, and
# run it. Proves `npx @agentskillspro/serum` resolves and runs the binary.
set -euo pipefail
root="$(cd "$(dirname "$0")/.." && pwd)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

cargo build --release --locked -p serum-cli --manifest-path "$root/Cargo.toml"

case "$(uname -s)-$(uname -m)" in
  Linux-x86_64) build=linux-x86_64 ;;
  Linux-aarch64) build=linux-arm64 ;;
  Darwin-x86_64) build=darwin-x86_64 ;;
  Darwin-arm64) build=darwin-arm64 ;;
  *) echo "unsupported platform for smoke test"; exit 0 ;;
esac

mkdir -p "$work/dist"
tar -czf "$work/dist/serum-$build.tar.gz" -C "$root/target/release" serum
SERUM_ALLOW_PARTIAL=1 node "$root/scripts/npm-assemble.mjs" 0.0.0-smoke "$work/dist" "$work/npm"

mkdir -p "$work/app" && cd "$work/app"
npm init -y >/dev/null
platform_tgz=$(cd "$work/npm" && for d in serum-*; do (cd "$d" && npm pack --silent --pack-destination "$work"); done)
wrapper_tgz=$(cd "$work/npm/serum" && npm pack --silent --pack-destination "$work")
npm install --no-audit --no-fund "$work"/agentskillspro-serum-*-*.tgz "$work/$wrapper_tgz" >/dev/null

npx serum --version
npx serum assess demo --offline | grep -q "MOCK MODE"
npx serum batteries list | grep -q legal
echo "npm wrapper smoke test passed"
