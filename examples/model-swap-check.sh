#!/bin/sh
# Before swapping models, check the new one is at least as good on your battery.
#
#   ./examples/model-swap-check.sh support.json openai/gpt-4o-mini openai/gpt-4.1-mini
set -eu
battery=$1 current=$2 candidate=$3

serum compare "$battery" -m "$current" -m "$candidate" --format markdown --out swap.md
current_aq=$(serum assess "$battery" -m "$current" --json | sed -n 's/^  "aq": \([0-9.]*\),*/\1/p')
serum assess "$battery" -m "$candidate" --min-aq "$current_aq" >/dev/null \
  && echo "OK: $candidate scores at least $current_aq" \
  || { echo "REGRESSION: $candidate scores below $current ($current_aq)"; exit 2; }
