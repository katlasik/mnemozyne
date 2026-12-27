# Mnemozyne recipes. `just` lists them; `just <recipe>` runs one. Everything runs from the repo root.

set shell := ["bash", "-euo", "pipefail", "-c"]

whisper_model := "models/ggml-small-q5_1.bin"  # the default WHISPER_MODEL in backend/src/config.rs
ollama_model := "SpeakLeash/bielik-4.5b-v3.0-instruct:Q8_0"  # the default OLLAMA_MODEL in backend/src/config.rs

# List recipes
default:
    @just --list --unsorted

# --- everyday ---

# Dev mode: database + Piper + Ollama, then live-reloading backend (:3000) and frontend (:5173). Ctrl-C stops both.
dev: db piper ollama
    #!/usr/bin/env bash
    set -euo pipefail
    [ -d frontend/node_modules ] || npm --prefix frontend install
    trap 'kill 0' EXIT
    bacon --headless &
    npm --prefix frontend run dev &
    echo "→ open http://localhost:5173 (backend restarts on Rust changes, UI hot-reloads)"
    wait

# Run the app like a user: build the UI, start the release server, open http://127.0.0.1:3000
start: db piper ollama build-frontend
    cargo run --release

# --- services ---

# Start the dev Postgres (docker compose) and wait until it's healthy
db:
    docker compose up -d --wait db

# Start Piper text-to-speech (docker compose) and wait until it answers
piper:
    docker compose up -d --wait piper

# Stop the dev containers (data is kept)
db-stop:
    docker compose stop

# Wipe the dev database; the next `just dev` starts with no questions
db-reset:
    docker compose down -v

# Make sure Ollama is serving; starts it in the background if not (log: ollama.log)
ollama:
    #!/usr/bin/env bash
    set -euo pipefail
    if curl -sf http://localhost:11434/api/tags > /dev/null; then exit 0; fi
    echo "starting ollama serve (log in ollama.log)"
    # the server leaves how long the model stays loaded to Ollama; 30 min instead of its default 5
    OLLAMA_KEEP_ALIVE=30m nohup ollama serve > ollama.log 2>&1 &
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
    ollama list | grep -q '^{{ollama_model}}' || ollama pull {{ollama_model}}
    [ -f {{whisper_model}} ] || curl -L --create-dirs -o {{whisper_model}} \
      https://huggingface.co/ggerganov/whisper.cpp/resolve/main/{{file_name(whisper_model)}}
    docker compose build piper
    npm --prefix frontend install
    echo "setup done — now: just dev"
