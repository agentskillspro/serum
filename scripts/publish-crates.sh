#!/usr/bin/env bash
# Publish every crate at the workspace version, in dependency order. Safe to
# re-run after a partial failure: crates already on crates.io at this version
# are skipped.
set -euo pipefail
cd "$(dirname "$0")/.."
version=$(grep -m1 '^version = ' Cargo.toml | cut -d'"' -f2)
# Dependency order. A check below fails the release if a publishable crate is
# missing from this list.
crates=(serum-core serum-llm serum-sign serum-examiner serum-engine serum-cli)

publishable=$(cargo metadata --format-version 1 --no-deps \
  | python3 -c 'import json,sys; print("\n".join(sorted(p["name"] for p in json.load(sys.stdin)["packages"] if p.get("publish") != [])))')
listed=$(printf '%s\n' "${crates[@]}" | sort)
if [ "$publishable" != "$listed" ]; then
  echo "publish list is out of date. publishable crates:"; echo "$publishable"; exit 1
fi

for crate in "${crates[@]}"; do
  code=$(curl -s -o /dev/null -w '%{http_code}' -A "serum-release (github.com/agentskillspro/serum)" \
    "https://crates.io/api/v1/crates/$crate/$version")
  if [ "$code" = "200" ]; then
    echo "$crate $version is already on crates.io, skipping"
    continue
  fi
  echo "publishing $crate $version"
  cargo publish -p "$crate" --locked
done
