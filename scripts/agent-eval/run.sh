#!/usr/bin/env bash
# Run Codex on every task of a run, in parallel, capturing the JSONL event log.
set -uo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
RUN=$1; shift
BASE="${AGENT_EVAL_DIR:-/tmp/serum-agent-eval}/$RUN"
source "${PROMPTS:-$HERE/prompts.sh}"
EXTRA=("$@")
for t in t1-choose t2-battery t3-ci t4-verify; do
  var="P_${t//-/_}"
  (
    cd "$BASE/$t"
    PATH="$BASE/bin:$PATH" timeout 1500 codex exec --json --skip-git-repo-check --ephemeral \
      -s workspace-write -c sandbox_workspace_write.network_access=true "${EXTRA[@]}" \
      -o "$BASE/$t.final.md" "${!var}" < /dev/null > "$BASE/$t.jsonl" 2> "$BASE/$t.stderr"
    echo "$t exit=$?" >> "$BASE/status.txt"
  ) &
done
wait
cat "$BASE/status.txt"
