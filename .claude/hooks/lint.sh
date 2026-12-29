#!/usr/bin/env bash
# Stop hook: lints whatever changed since the last clean run and, on failure, blocks Claude from
# finishing (exit 2) so it fixes the problems first. Runs only checks, never a formatter — the code
# is hand-formatted (see the backend and frontend skills).
#
#   backend/  -> cargo clippy --all-targets -- -D warnings
#   frontend/ -> npm run typecheck
#
# A stamp file records the last clean run; with no stamp, everything is checked. A check whose tool
# isn't installed (e.g. on a machine that doesn't build) is skipped, and the stamp then stays as it is
# so the skipped changes are still checked where the tool exists.

set -u
root="${CLAUDE_PROJECT_DIR:-$(cd "$(dirname "$0")/../.." && pwd)}"
stamp="$root/.claude/.lint-stamp"
input="$(cat)"

changed() {
  [ ! -f "$stamp" ] && return 0
  [ -n "$(find "$@" -newer "$stamp" -type f -not -path '*/node_modules/*' -not -path '*/dist/*' -print -quit 2>/dev/null)" ]
}

failures=""
skipped=""
run() {
  local name="$1"
  shift
  if ! command -v "$1" >/dev/null 2>&1; then
    skipped+="$name ($1 not installed); "
    return
  fi
  local out
  if ! out="$("$@" 2>&1)"; then
    failures+="== $name failed ==
$(printf '%s\n' "$out" | tail -n 60)

"
  fi
}

if changed "$root/backend/src" "$root/backend/Cargo.toml" "$root/backend/migrations"; then
  run "cargo clippy" cargo clippy --quiet --manifest-path "$root/backend/Cargo.toml" --all-targets -- -D warnings
fi

if changed "$root/frontend/src" "$root/frontend/public" "$root/frontend/index.html" "$root/frontend/vite.config.ts" "$root/frontend/tsconfig.json" "$root/frontend/package.json"; then
  run "frontend typecheck" npm --prefix "$root/frontend" run --silent typecheck
fi

if [ -z "$failures" ]; then
  [ -z "$skipped" ] && touch "$stamp"
  exit 0
fi

# Second stop in a row with the same failures: tell the user instead of looping forever.
if printf '%s' "$input" | grep -q '"stop_hook_active": *true'; then
  echo "Linters still failing after a fix attempt — see the output above." >&2
  printf '%s' "$failures" >&2
  exit 1
fi

{
  echo "Linters failed. Fix these before finishing (scout rule: leave touched code cleaner, see AGENTS.md):"
  echo
  printf '%s' "$failures"
} >&2
exit 2
