# Mnemozyne recipes. `just` lists them; `just <recipe>` runs one. Everything runs from the repo root.

set shell := ["bash", "-euo", "pipefail", "-c"]

whisper_model := "models/ggml-large-v3-turbo-q5_0.bin"
piper_python := env("HOME") / ".local/share/uv/tools/piper-tts/bin/python"

# List recipes
default:
    @just --list --unsorted

# --- everyday ---

# Dev mode: database + Ollama, then live-reloading backend (:3000) and frontend (:5173). Ctrl-C stops both.
dev: db ollama
    #!/usr/bin/env bash
    set -euo pipefail
    [ -d frontend/node_modules ] || npm --prefix frontend install
    trap 'kill 0' EXIT
    bacon --headless &
    npm --prefix frontend run dev &
    echo "→ open http://localhost:5173 (backend restarts on Rust changes, UI hot-reloads)"
    wait

# Run the app like a user: build the UI, start the release server, open http://127.0.0.1:3000
start: db ollama build-frontend
    cargo run --release

# --- services ---

# Start the dev Postgres (docker compose) and wait until it's healthy
db:
    docker compose up -d --wait

# Stop the dev Postgres (data is kept)
db-stop:
    docker compose stop

# Wipe the dev database; the next `just dev` re-seeds it from questions.jsonl
db-reset:
    docker compose down -v

# Make sure Ollama is serving; starts it in the background if not (log: ollama.log)
ollama:
    #!/usr/bin/env bash
    set -euo pipefail
    if curl -sf http://localhost:11434/api/tags > /dev/null; then exit 0; fi
    echo "starting ollama serve (log in ollama.log)"
    nohup ollama serve > ollama.log 2>&1 &
    for _ in $(seq 1 20); do
      curl -sf http://localhost:11434/api/tags > /dev/null && exit 0
      sleep 0.5
    done
    echo "ollama did not come up — see ollama.log" >&2
    exit 1

# --- checks ---

# Everything a change must pass: lint + typecheck + all tests (needs the database)
check: db lint test

# Clippy (warnings are errors) and the TypeScript type check
lint:
    cargo clippy --all-targets -- -D warnings
    npm --prefix frontend run typecheck

# All tests: backend (with database) and frontend
test: db
    cargo test
    npm --prefix frontend test

# Tests that need no database or Docker
test-fast:
    cargo test -- --skip db::
    npm --prefix frontend test

# --- build ---

# Build the UI into frontend/dist (served by the Rust server)
build-frontend:
    [ -d frontend/node_modules ] || npm --prefix frontend install
    npm --prefix frontend run build

# --- one-time setup ---

# Install tools and download the models (skips what's already there)
setup: ollama
    #!/usr/bin/env bash
    set -euo pipefail
    command -v cmake > /dev/null || brew install cmake
    command -v bacon > /dev/null || cargo install --locked bacon
    ollama list | grep -q '^qwen4' || ollama pull qwen4
    [ -f {{whisper_model}} ] || curl -L --create-dirs -o {{whisper_model}} \
      https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-large-v3-turbo-q5_0.bin
    [ -x {{piper_python}} ] || uv tool install --python 3.12 "piper-tts[http]"
    [ -f models/pl_PL-mc_speech-medium.onnx ] || {{piper_python}} -m piper.download_voices --data-dir models \
      pl_PL-mc_speech-medium
    npm --prefix frontend install
    echo "setup done — now: just dev"
