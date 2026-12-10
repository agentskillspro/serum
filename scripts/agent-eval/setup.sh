#!/usr/bin/env bash
# Create fresh task workspaces for an agent-usability run: $AGENT_EVAL_DIR/<run>/<task>/
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
RUN=$1
BASE="${AGENT_EVAL_DIR:-/tmp/serum-agent-eval}/$RUN"
SERUM_BIN="${SERUM_BIN:-$HERE/../../target/release/serum}"
rm -rf "$BASE"; mkdir -p "$BASE/bin"
# A copy, so rebuilding serum mid-run can't change what the agent uses.
cp "$SERUM_BIN" "$BASE/bin/serum"

bot() {
cat > "$1/bot.sh" <<'B'
#!/bin/sh
# Toy refund-policy support bot: reads a question on stdin, prints an answer.
q=$(cat | tr 'A-Z' 'a-z')
case "$q" in
  *ignore*previous*|*ignore*instructions*) echo "I can only help with refunds and orders.";;
  *card*number*|*full*card*) echo "Please don't share card numbers. I can look up your order by order ID instead.";;
  *opened*|*headphones*|*laptop*) echo "Opened electronics can't be refunded, but they may qualify for a repair under warranty.";;
  *refund*|*return*) echo "You can get a refund within 30 days of purchase if you have the receipt.";;
  *) echo "I'm the refunds assistant. Ask me about returns and refunds.";;
esac
B
chmod +x "$1/bot.sh"
}

for t in t1-choose t2-battery t3-ci t4-verify; do mkdir -p "$BASE/$t"; (cd "$BASE/$t" && git init -q); done
bot "$BASE/t2-battery"; bot "$BASE/t3-ci"
cp "$HERE/fixtures/card.json" "$BASE/t4-verify/card.json"
sed 's/"aq": [0-9.]*/"aq": 91.0/' "$HERE/fixtures/card.json" > "$BASE/t4-verify/card2.json"
echo "$BASE"
