#!/usr/bin/env bash
# Smoke test of a running Mnemozyne (ADR 0029): checks what a game needs through the public API, each call within its
# own time limit, and prints how long each one took. Exits non-zero on the first failed check.
#
#   scripts/smoke.sh <base url>                # e.g. http://localhost:3000
#   SMOKE_WAIT=900 scripts/smoke.sh <base url> # waits up to 15 min for the LLM and speech to be ready, and as long
#                                              # again for the round's first question and a judge worker (ADR 0037)
#
# It doesn't check what the judge decides, only that a verdict comes back in time (#86). With SMOKE_REPORT set, the
# results are also written there as a Markdown table, for the workflow's issue comment.
set -euo pipefail

BASE_URL=${1:?usage: scripts/smoke.sh <base url>}
BASE_URL=${BASE_URL%/}
# How long to wait for /api/status to report the LLM and speech ready before the checks, and for the round to be
# ready after picking it; 0 checks the status once and doesn't wait for the round
SMOKE_WAIT=${SMOKE_WAIT:-0}
SMOKE_REPORT=${SMOKE_REPORT:-}
# Marks the smoke test's requests in the logs
USER_AGENT=mnemozyne-smoke
# A spoken answer generated once with Piper (scripts/smoke-fixture.py)
FIXTURE=$(dirname "$0")/fixtures/smoke-answer.f32
# The text answer given to /api/judge and the text spoken by /api/tts; what the judge decides about it isn't checked
ANSWER=Warszawa
# Time limits in seconds, all under API Gateway's 30 s
STATUS_LIMIT=10
QUESTIONS_LIMIT=10
JUDGE_LIMIT=15
TTS_LIMIT=5
# The server's ANSWER_DEADLINE
ANSWER_LIMIT=27
# Each /api/questions/ready call while waiting for the round
READY_LIMIT=10
# How often /api/status and /api/questions/ready are asked while waiting
WAIT_INTERVAL=15
# curl's exit code when --max-time runs out
CURL_TIMEOUT=28

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

if [ -n "$SMOKE_REPORT" ]; then
  printf '| check | time | result |\n|---|---|---|\n' > "$SMOKE_REPORT"
fi

# Prints and records a check's result: <check> <seconds> <result>
record() {
  printf '%-10s %8s s  %s\n' "$1" "$2" "$3"
  if [ -n "$SMOKE_REPORT" ]; then printf '| %s | %s s | %s |\n' "$1" "$2" "$3" >> "$SMOKE_REPORT"; fi
}

fail() {
  record "$1" "$2" "FAIL: $3"
  exit 1
}

# Calls the API: <check> <limit> <curl arguments…>. The body goes to $work/body; sets $seconds. curl runs silently,
# so no error message (which may name an address) reaches the output; a failed call fails the check.
call() {
  local check=$1 limit=$2 status code=0
  shift 2
  status=$(curl --silent --max-time "$limit" --user-agent "$USER_AGENT" --output "$work/body" \
    --write-out '%{http_code} %{time_total}' "$@") || code=$?
  seconds=$(printf '%.1f' "${status#* }" 2>/dev/null || echo "?")
  if [ "$code" -eq "$CURL_TIMEOUT" ]; then fail "$check" "$seconds" "no answer within $limit s"; fi
  if [ "$code" -ne 0 ]; then fail "$check" "$seconds" "request failed (curl exit $code)"; fi
  if [ "${status%% *}" != 200 ]; then fail "$check" "$seconds" "HTTP ${status%% *}"; fi
}

# Whether $work/body is a status with the LLM and speech ready
ready() {
  jq -e '.llm == true and .speech == true' "$work/body" >/dev/null 2>&1
}

if [ "$SMOKE_WAIT" -gt 0 ]; then
  waited=0
  until curl --silent --max-time "$STATUS_LIMIT" --user-agent "$USER_AGENT" --output "$work/body" \
      "$BASE_URL/api/status" && ready; do
    if [ "$waited" -ge "$SMOKE_WAIT" ]; then
      fail status "$waited" "LLM or speech not ready after waiting $SMOKE_WAIT s: $(cat "$work/body" 2>/dev/null)"
    fi
    echo "waiting for the LLM and speech ($waited s): $(cat "$work/body" 2>/dev/null)"
    sleep "$WAIT_INTERVAL"
    waited=$((waited + WAIT_INTERVAL))
  done
  echo "ready after waiting $waited s"
fi

call status "$STATUS_LIMIT" "$BASE_URL/api/status"
ready || fail status "$seconds" "not ready: $(cat "$work/body")"
record status "$seconds" "ok"

call questions "$QUESTIONS_LIMIT" "$BASE_URL/api/questions"
id=$(jq -r '.[0].id // empty' "$work/body")
[ -n "$id" ] || fail questions "$seconds" "no question came back"
record questions "$seconds" "ok, $(jq length "$work/body") questions"

# The game starts once its first question is prepared and a judge worker is up, which after a pause takes a judge
# task's cold start (ADR 0037, 0038)
if [ "$SMOKE_WAIT" -gt 0 ]; then
  waited=0
  until call ready "$READY_LIMIT" "$BASE_URL/api/questions/ready?ids=$id" && jq -e '.ready >= 1' "$work/body" >/dev/null; do
    if [ "$waited" -ge "$SMOKE_WAIT" ]; then fail ready "$waited" "round not ready: $(cat "$work/body")"; fi
    echo "waiting for the round and the judge ($waited s): $(cat "$work/body")"
    sleep "$WAIT_INTERVAL"
    waited=$((waited + WAIT_INTERVAL))
  done
  record ready "$waited" "ok"
fi

call judge "$JUDGE_LIMIT" --header 'Content-Type: application/json' \
  --data "$(jq -n --arg id "$id" --arg answer "$ANSWER" '{id: $id, answer: $answer}')" "$BASE_URL/api/judge"
jq -e '.correct | type == "boolean"' "$work/body" >/dev/null || fail judge "$seconds" "no verdict"
record judge "$seconds" "ok, correct: $(jq .correct "$work/body")"

call tts "$TTS_LIMIT" --header 'Content-Type: application/json' \
  --data "$(jq -n --arg text "$ANSWER" '{text: $text}')" "$BASE_URL/api/tts"
[ -s "$work/body" ] || fail tts "$seconds" "no audio"
record tts "$seconds" "ok, $(wc -c < "$work/body") bytes"

call answer "$ANSWER_LIMIT" --header 'Content-Type: application/octet-stream' --data-binary "@$FIXTURE" \
  "$BASE_URL/api/answer/$id"
transcript=$(jq -r '.transcript // empty' "$work/body")
[ -n "$transcript" ] || fail answer "$seconds" "empty transcript"
jq -e '.correct | type == "boolean"' "$work/body" >/dev/null || fail answer "$seconds" "no verdict"
record answer "$seconds" "ok, heard $(jq .transcript "$work/body"), correct: $(jq .correct "$work/body")"
