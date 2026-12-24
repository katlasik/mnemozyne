# 0024. Standalone desktop build: a Tauri app with everything in one process

- Status: Accepted
- Date: 2026-12-24
- Discussion: https://github.com/katlasik/mnemozyne/issues/76

## Context

Mnemozyne should also ship as a program people download and run on their own computer, with nothing else to install:
no Docker, no separately installed Postgres, Ollama or Python. [0005](0005-external-services-behind-traits.md) planned
for this and left the database and speech output to a later record.

Besides its own binary, the server needs today:

| Dependency | Today |
|---|---|
| Database | Postgres (`docker compose`, RDS) through sqlx; about 1650 lines of Postgres SQL in `db.rs` |
| LLM (judge, speech texts) | Ollama over HTTP with Bielik 4.5B, or a hosted API |
| Speech to text | whisper-rs in the process; the model file is downloaded by hand |
| Text to speech | Piper, a Python HTTP server |
| Frontend | read from `STATIC_DIR` on disk |
| Accounts | email and password; editing on `/questions` needs a login |

`JobQueue` and `TextCache` already have in-memory versions, AWS sits behind the `aws` feature, and `Judge` and
`SpeechToText` are traits, so one process without AWS already works.

The LLM does more than judge: preparing a question's spoken texts ([0022](0022-speech-text-prepared-before-the-game.md))
sends a prompt of about 5.2k tokens, and a game waits for its first questions
([0023](0023-game-starts-when-its-first-questions-are-prepared.md)). On a laptop CPU the model size therefore decides
how long a game takes to start, not only how well answers are judged.

## Decision

We will build a desktop app next to the server build, from the same code:

- **A real window: Tauri v2.** The axum server runs inside the app process on `127.0.0.1` with a random port, and the
  webview loads it. The frontend is unchanged: it calls `/api/...` with relative paths. Closing the window stops the
  server.
- **Platforms: macOS arm64 and Linux x86_64**, no Windows. macOS ships as a `.app` in a `.dmg`, unsigned for now (the
  first launch needs right-click → Open). Linux ships as an AppImage, one file.
- **A `desktop` Cargo feature**, so the server and AWS builds don't change. Settings get defaults instead of
  environment variables: data in the OS data directory (`~/Library/Application Support/Mnemozyne`,
  `~/.local/share/mnemozyne`). The frontend is embedded in the binary; `STATIC_DIR` still works for development.
- **Embedded Postgres** (`postgresql_embedded` with `bundled`): the Postgres binaries are compiled into the app and
  unpacked into the data directory on first start. `db.rs` and the migrations stay as they are; SQLite would mean
  porting every query and keeping both versions working. Postgres is shut down cleanly when the window closes, and a
  stale `postmaster.pid` left by a killed process is cleaned up on the next start.
- **The LLM in the process**: a `Judge` on llama.cpp (`llama-cpp-2`, Metal on macOS, CPU on Linux), with JSON-schema
  replies through a grammar. Ollama and the hosted API stay as options. Whether Bielik ships as Q4_K_M (~2.9 GB) or
  Q8 (~5 GB) is decided by measuring how long a game takes to start on a laptop CPU; the numbers go in the issue.
- **Models are downloaded on first start**: the Whisper model and the Bielik GGUF from Hugging Face, checked against
  pinned SHA-256s and kept in the data directory. The window shows the progress. `/api/status` reports "ready" once
  the models are downloaded and loaded.
- **Piper in the process**, behind a new `TextToSpeech` trait: the ONNX voice runs through onnxruntime with espeak-ng
  phonemes. HTTP Piper stays the server's implementation.
- **One local player, no accounts**: no login screen; a local user is created on first start and has admin rights, so
  `/questions` works.
- **No questions at first**: the app starts empty, as the server does; questions are imported on `/questions`.
- **Releases**: a workflow builds the app with `tauri-action` for both platforms on a `v*` tag and attaches it to a
  GitHub Release.
- **A spike comes first**: a Tauri window with the microphone working (`getUserMedia` and an `AudioWorklet`, see
  `frontend/src/game/mic.ts`), and Piper and llama.cpp built on CI for both platforms. WebKitGTK turns media streams
  off by default and needs permission requests handled; if the microphone can't be made to work there, the Linux app
  opens the system browser instead of a window, and that change gets its own record.

## Consequences

- One codebase for the server, AWS and the desktop; the game code still sees only traits.
- The app needs roughly 4–7 GB of RAM (Whisper, Bielik and Postgres in one process) and downloads 3.5–5.5 GB on first
  start. The README lists this.
- The binary grows by the embedded Postgres (about 30–100 MB) and the C/C++ of llama.cpp, onnxruntime and espeak-ng,
  which makes cross-platform builds harder; the spike checks this before the rest is built.
- Unsigned macOS builds make Gatekeeper warn on first launch; signing needs an Apple Developer account.
- Windows and Intel Macs are not supported.
- The desktop build has no accounts, so the account code is skipped there and must not be required by the game code.
