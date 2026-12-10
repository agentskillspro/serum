#!/usr/bin/env bash
# Run Claude Code (`claude -p`) on every task of a run, in parallel, capturing
# the stream-json event log. Same tasks, prompts and grading as run.sh (Codex).
#
#   bash run-claude.sh <run>            # CLI only
#   MCP=1 bash run-claude.sh <run>      # also give it serum as MCP tools
set -uo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
RUN=$1; shift
BASE="${AGENT_EVAL_DIR:-/tmp/serum-agent-eval}/$RUN"
source "${PROMPTS:-$HERE/prompts.sh}"
args=(--output-format stream-json --verbose --no-session-persistence
      --permission-mode acceptEdits
      --allowedTools "Bash Read Write Edit Glob Grep"
      --disallowedTools "WebFetch WebSearch"
      --strict-mcp-config)
if [ "${MCP:-0}" = 1 ]; then
  args+=(--mcp-config "{\"mcpServers\":{\"serum\":{\"command\":\"$BASE/bin/serum\",\"args\":[\"mcp\"]}}}"
         --allowedTools "mcp__serum")
fi
args+=("$@")
for t in t1-choose t2-battery t3-ci t4-verify; do
  var="P_${t//-/_}"
  (
    cd "$BASE/$t"
    PATH="$BASE/bin:$PATH" timeout 1500 claude -p "${!var}" "${args[@]}" \
      < /dev/null > "$BASE/$t.jsonl" 2> "$BASE/$t.stderr"
    echo "$t exit=$?" >> "$BASE/status.txt"
    # The final answer, for grade.py / analyze.py.
    python3 -c 'import json,sys
for l in open(sys.argv[1]):
    try: e=json.loads(l)
    except Exception: continue
    if e.get("type")=="result": print(e.get("result") or "")' "$BASE/$t.jsonl" > "$BASE/$t.final.md"
  ) &
done
wait
cat "$BASE/status.txt"
