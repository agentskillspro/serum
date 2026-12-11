#!/usr/bin/env bash
# End-to-end test of the optional account commands against a LOCAL
# AgentSkillsPro API (agentskillspro/api-agentskillspro-com) running in dev mode, so magic
# sign-in links are printed to its log. Exercises the real device-code login,
# whoami, publish (live accepted, mock refused, tampered refused), reading the
# workspace's scorecards back (list, fetch, re-verify), the public leaderboard
# and logout. Never point this at production.
#
#   ASP_API_URL=http://127.0.0.1:47911 API_LOG=/tmp/api.log \
#   LIVE_SCORECARD=path/to/run.signed.json PG_CONTAINER=my-pg bash scripts/api-e2e.sh
set -euo pipefail
API=${ASP_API_URL:-http://127.0.0.1:8080}
API_LOG=${API_LOG:?set API_LOG to the API process log (the dev mailer prints sign-in links there)}
S=${SERUM_BIN:-$(cd "$(dirname "$0")/.." && pwd)/target/release/serum}
W=$(mktemp -d); cd "$W"
export ASP_API_URL=$API ASP_CONFIG_DIR=$W/asp SERUM_CONFIG_DIR=$W/serum NO_COLOR=1
step(){ printf '\n== %s\n' "$*"; }

step "whoami before login"
$S whoami

step "serum login (device flow) — runs in background, waits for approval"
$S login > login.out 2>&1 & LOGIN_PID=$!
for i in $(seq 1 20); do grep -q "Code:" login.out && break; sleep 0.5; done
cat login.out
CODE=$(sed -n 's/.*Code: *//p' login.out | tr -d '[:space:]')

step "sign in as a user via magic link (link is printed by the dev mailer)"
curl -s -X POST $API/v1/auth/magic/request -H 'content-type: application/json' -d '{"email":"e2e@example.com"}'; echo
sleep 1
LINK=$(grep -o 'http://console.local/auth/callback?token=[^ ]*' "$API_LOG" | tail -1)
TOKEN=$(python3 -I -c "import sys,urllib.parse as u; print(u.parse_qs(u.urlparse(sys.argv[1]).query)['token'][0])" "$LINK")
SESSION=$(curl -s -X POST $API/v1/auth/magic/redeem -H 'content-type: application/json' -d "{\"token\":\"$TOKEN\"}" | python3 -I -c "import json,sys; print(json.load(sys.stdin)['token'])")
echo "session: ${SESSION:0:9}…"

step "approve the CLI's device code as that user"
curl -s -X POST $API/v1/auth/device/approve -H "authorization: Bearer $SESSION" -H 'content-type: application/json' -d "{\"user_code\":\"$CODE\"}"; echo
wait $LOGIN_PID; tail -3 login.out
ls -l "$W/asp/config.toml" | awk '{print $1, $NF}'

step "whoami after login"
$S whoami

step "publish a real signed live scorecard (from the --cmd run)"
cp "${LIVE_SCORECARD:?set LIVE_SCORECARD to a signed live/replay scorecard}" live.signed.json
$S publish live.signed.json
ID=$($S publish live.signed.json | sed -n 's/^id \(ssc_[A-Za-z0-9_-]*\).*/\1/p')
[ -n "$ID" ] || { echo "UNEXPECTED: publish printed no id"; exit 1; }
step "publish the same file again (idempotent, same id)"
AGAIN=$($S publish live.signed.json | sed -n 's/^id \(ssc_[A-Za-z0-9_-]*\).*/\1/p')
[ "$AGAIN" = "$ID" ] || { echo "UNEXPECTED: re-publish gave $AGAIN, not $ID"; exit 1; }
echo "same id $ID"

step "publish a mock-mode scorecard -> API must refuse (422)"
$S keygen >/dev/null
$S assess demo --offline --sign --out mock.signed.json 2>/dev/null
$S publish mock.signed.json && { echo "UNEXPECTED: mock accepted"; exit 1; } || echo "(refused as expected)"

step "publish a tampered scorecard -> CLI refuses locally before upload"
sed 's/"aq": [0-9.]*/"aq": 99.0/' live.signed.json > tampered.json
$S publish tampered.json && { echo "UNEXPECTED: tampered accepted"; exit 1; } || echo "(refused as expected)"

step "read the workspace's scorecards back"
$S scorecards
[ "$($S scorecards --json | python3 -I -c 'import json,sys; print(len(json.load(sys.stdin)["scorecards"]))')" = 1 ] \
  || { echo "UNEXPECTED: expected exactly one stored scorecard (mock and tampered refused)"; exit 1; }
$S scorecards "$ID" --out fetched.signed.json
$S verify fetched.signed.json
$S scorecards ssc_not_a_real_id && { echo "UNEXPECTED: unknown id found"; exit 1; } || echo "(unknown id refused as expected)"

step "leaderboard (public; no token)"
ASP_CONFIG_DIR=$W/nobody $S leaderboard customer-support

step "rows stored in Postgres"
[ -n "${PG_CONTAINER:-}" ] && docker exec "$PG_CONTAINER" psql -U asp -d asp -Atc "select id, workspace_id, candidate, mode, round(aq::numeric,1), level, vertical, key_id from serum_scorecards"

step "CI paths: login --with-key into a fresh config, and ASP_API_KEY with no config"
KEY=$(sed -n 's/^token = "\(.*\)"/\1/p' "$W/asp/config.toml")
ASP_CONFIG_DIR=$W/ci $S login --with-key "$KEY"
ASP_CONFIG_DIR=$W/ci $S whoami
ASP_CONFIG_DIR=$W/none ASP_API_KEY="$KEY" $S whoami
ASP_CONFIG_DIR=$W/bad $S login --with-key aspk_not_a_real_key && { echo "UNEXPECTED: bad key accepted"; exit 1; } || echo "(bad key refused as expected)"

step "logout"
$S logout
$S publish live.signed.json && { echo "UNEXPECTED: publish after logout"; exit 1; } || echo "(refused as expected)"
$S scorecards && { echo "UNEXPECTED: scorecards after logout"; exit 1; } || echo "(refused as expected)"
echo; echo "E2E OK"
