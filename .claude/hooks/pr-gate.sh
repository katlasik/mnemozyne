#!/usr/bin/env bash
# PreToolUse hook on Bash: checks before Claude's work leaves the machine. Exit 2 blocks the command and shows
# Claude why, so it fixes the problem and runs the command again.
#
#   git push      the unit tests (no database) of the side that changed since the last push:
#                 backend/ -> cargo test -- --skip db::    frontend/ -> npm test
#   gh pr ready   first a scout-rule cleanup pass over the whole PR (asked once per branch), then everything CI
#                 runs: clippy, all backend tests (needs Postgres), frontend type check, tests and build

set -u
root="${CLAUDE_PROJECT_DIR:-$(cd "$(dirname "$0")/../.." && pwd)}"
command=$(jq -r '.tool_input.command // empty')

pushes=false
readies=false
[[ "$command" =~ (^|[^[:alnum:]_-])git[[:space:]]+push([[:space:]]|$) ]] && pushes=true
[[ "$command" =~ (^|[^[:alnum:]_-])gh[[:space:]]+pr[[:space:]]+ready([[:space:]]|$) ]] && readies=true
$pushes || $readies || exit 0

cd "$root" || exit 0

failures=""
run() {
  local name="$1"
  shift
  local out
  if ! out="$("$@" 2>&1)"; then
    failures+="== $name failed ==
$(printf '%s\n' "$out" | tail -n 60)

"
  fi
}

frontend_deps() {
  [ -d frontend/node_modules ] || run "npm ci" npm --prefix frontend ci --silent
}

block() {
  printf '%s\n' "$@" >&2
  exit 2
}

if $readies; then
  branch=$(git rev-parse --abbrev-ref HEAD)
  marker="$(git rev-parse --git-dir)/claude-scout-pass-${branch//\//-}"
  if [ ! -f "$marker" ]; then
    touch "$marker"
    block "Before this PR is marked ready, do a scout-rule cleanup pass over the whole PR (AGENTS.md, \"Scout rule\")." \
      "Read \`git diff origin/main...HEAD\` and remove everything the PR made unnecessary: unused imports, functions," \
      "types, CSS classes, locale keys, props, files, config, dependencies and README or doc sections that no longer apply;" \
      "stale comments, and comments the change made wrong; leftover debug output and TODOs it resolved; magic numbers" \
      "or repeated literals it touched. Stay within code the PR changes: cleanup elsewhere belongs in a separate PR." \
      "Commit and push the cleanup if there is any, then run \`gh pr ready\` again: it will then run all the checks."
  fi

  if ! (exec 3<>/dev/tcp/127.0.0.1/5432) 2>/dev/null; then
    block "Postgres isn't running on localhost:5432, so the backend's db:: tests can't run and the PR can't be marked" \
      "ready. Start it (\`docker compose up -d --wait\`; if Docker itself is off, ask the maintainer) and run \`gh pr ready\` again."
  fi
  run "cargo clippy" cargo clippy --quiet --all-targets -- -D warnings
  run "cargo clippy --features aws" cargo clippy --quiet --all-targets --features aws -- -D warnings
  run "cargo test" cargo test --quiet
  frontend_deps
  run "frontend typecheck" npm --prefix frontend run --silent typecheck
  run "frontend tests" npm --prefix frontend test --silent
  run "frontend build" npm --prefix frontend run --silent build
  [ -z "$failures" ] && exit 0
  block "Not marking the PR ready: the checks failed. Fix these, commit, push, then run \`gh pr ready\` again." "" "$failures"
fi

# git push: only what changed since the branch's last push (or, for a new branch, since it left main)
base=$(git rev-parse --verify --quiet '@{upstream}' || git merge-base origin/main HEAD 2>/dev/null || true)
# with nothing to compare against, both sides count as changed
changed=$(if [ -n "$base" ]; then git diff --name-only "$base" HEAD; else printf 'backend/\nfrontend/\n'; fi)
if grep -qE '^(backend/|Cargo\.(toml|lock)$)' <<< "$changed"; then
  run "cargo test (unit tests, no database)" cargo test --quiet -- --skip db::
fi
if grep -q '^frontend/' <<< "$changed"; then
  frontend_deps
  run "frontend tests" npm --prefix frontend test --silent
fi
[ -z "$failures" ] && exit 0
block "Not pushing: the unit tests failed. Fix them and commit, then push again." "" "$failures"
