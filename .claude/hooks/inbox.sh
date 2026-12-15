#!/usr/bin/env bash
# UserPromptSubmit: shows Claude the open reports sent from the game's dev bar ("Something went wrong"),
# which the server saves as inbox/*.json (+ .wav). Handled reports are moved to inbox/done/ and drop out.
set -euo pipefail

inbox="$CLAUDE_PROJECT_DIR/inbox"
shopt -s nullglob
reports=("$inbox"/*.json)
[ ${#reports[@]} -eq 0 ] && exit 0

echo "Open reports in inbox/ from the game's dev bar. Look into each one before answering the prompt;"
echo "when one is handled, move its .json and .wav to inbox/done/."
for report in "${reports[@]}"; do
  echo "--- ${report#"$CLAUDE_PROJECT_DIR"/}"
  cat "$report"
done
