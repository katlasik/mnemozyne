# Mnemozyne

Voice quiz in Polish: the browser reads 40 questions aloud, you get 3 seconds to answer out loud.
The recording is transcribed locally by Whisper (embedded in the server via whisper.cpp) and a local
LLM (via Ollama) judges whether the answer is correct. Questions are read by Piper, a local neural
text-to-speech engine. Wrong answers are listed at the end.

Everything runs on your machine — no audio or text leaves it.

## Layout

- `backend/`: the Rust server (axum, sqlx, Whisper), with its `migrations/`
- `frontend/`: the React app
- `models/`, `questions.jsonl`, `docker-compose.yml`: shared runtime files at the root

The root `Cargo.toml` is a workspace. Run `cargo` and `bacon` from the repo root, because the server finds
`models/`, `questions.jsonl` and `frontend/dist` relative to the directory it's started in.

## Setup (once)

```sh
brew install cmake           # needed to build whisper.cpp
ollama pull qwen2.5:7b
curl -L --create-dirs -o models/ggml-large-v3-turbo-q5_0.bin \
  https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-large-v3-turbo-q5_0.bin
uv tool install --python 3.12 "piper-tts[http]"
~/.local/share/uv/tools/piper-tts/bin/python -m piper.download_voices --data-dir models \
  pl_PL-gosia-medium pl_PL-darkman-medium
```

## Run

```sh
ollama serve                 # if not already running
(cd frontend && npm install && npm run build)   # once, and after frontend changes
cargo run --release
```

The server serves the built frontend from `frontend/dist` (override with `STATIC_DIR`).

On startup the server launches Piper in the background (log in `piper.log`) unless one is already
running at `PIPER_URL`; it stays running across server restarts and is reused. To run it yourself:

```sh
~/.local/share/uv/tools/piper-tts/bin/python -m piper.http_server \
  --data-dir models -m pl_PL-gosia-medium --host 127.0.0.1 --port 5005
```

If Piper isn't running, the game falls back to the browser's built-in voice.
Port 5005 avoids macOS AirPlay, which occupies 5000.

Open http://127.0.0.1:3000 (Chrome, Edge or Safari) and allow microphone access.

### Live reload (development)

```sh
cargo install --locked bacon   # once
bacon                          # instead of `cargo run --release`
```

`bacon` rebuilds and restarts the server when `backend/src/`, `backend/Cargo.toml` or `questions.jsonl` change
(config in `bacon.toml`; press `t` for the test job).

For the frontend, run the Vite dev server alongside it and open http://localhost:5173 instead. It
hot-reloads on every edit and forwards `/api` to the Rust server on :3000:

```sh
cd frontend && npm run dev
```

## Frontend

`frontend/` is a React + TypeScript app built with Vite, with react-router (`/` game, `/admin`
question editor) and i18next for translations.

- `src/game/engine.ts`: the game loop (pause/resume, recording, judging), independent of React
- `src/game/speech.ts`, `src/game/mic.ts`: Piper/browser speech and microphone capture
- `src/admin/`: the question editor
- `src/i18n/`: i18next setup and locales

`npm test` runs the unit tests (Vitest) and `npm run typecheck` runs the type checker.

### Translations

UI text lives in `src/i18n/locales/{pl,en}.json`. The language is detected from the browser,
can be switched in the header, and is remembered in `localStorage`. You can also force it with
`?lang=en`. Keys are type-checked, so a typo or a missing key in `t("…")` fails the build. A test
checks that both locales define the same keys. Polish plurals use i18next's `_one`/`_few`/`_many`
suffixes.

Lines the game *speaks* (`speech.pl.json`) are always Polish. The voice, the questions and the
judge are Polish whatever the UI language.

To add a language, add `locales/<code>.json`, register it in `src/i18n/index.ts` (`LANGUAGES` and
`resources`), and the switcher picks it up.

## Configuration (env vars)

| Variable         | Default                                  |
|------------------|------------------------------------------|
| `QUESTIONS_FILE` | `questions.jsonl`                        |
| `WHISPER_MODEL`  | `models/ggml-large-v3-turbo-q5_0.bin`    |
| `WHISPER_BEAM`   | `5` (beam search width; `1` = greedy, faster) |
| `OLLAMA_MODEL`   | `qwen2.5:7b`                             |
| `OLLAMA_URL`     | `http://localhost:11434`                 |
| `PIPER_URL`      | `http://127.0.0.1:5005`                  |
| `PIPER_VOICE`    | `pl_PL-gosia-medium` (or `pl_PL-darkman-medium`, male) |
| `PIPER_PYTHON`   | `~/.local/share/uv/tools/piper-tts/bin/python` (`""` = never start Piper) |
| `BIND`           | `127.0.0.1:3000`                         |
| `STATIC_DIR`     | `frontend/dist` (built frontend)         |

Answers are judged only by the LLM. If Ollama is unreachable, the answer endpoints return `503` and
the game shows that the answer could not be judged. The answer isn't scored, so make sure `ollama serve` is running.

When a question offers options ("A czy B?"), players may answer by position — "pierwsza", "ta druga opcja", "ostatnia".

You don't have to wait out the 3 seconds: once you've spoken, ~0.7 s of silence ends the answer
early (thresholds at the top of `frontend/src/game/mic.ts`).

Press **Space** (or the Pauza button) to pause. A question interrupted while being read or recorded
starts over on resume.

Each spoken answer is logged by the server as `[ok|wrong] question | heard: "…" | expected: …`, which
is the quickest way to tell transcription errors from judging errors.

For better Polish recognition at the cost of speed, use the full (non-turbo) model:

```sh
curl -L -o models/ggml-large-v3.bin \
  https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-large-v3.bin
WHISPER_MODEL=models/ggml-large-v3.bin cargo run --release
```

## Questions

`questions.jsonl` is JSON Lines — one `{ "id", "source", "question", "answer" }` object per line, so
adding a question means appending a line. The `id` is a 64-bit FNV-1a hash of the question text (hex);
it may be left out when adding a question, and the server then derives it from the text. Once stored,
the id stays the same even if the question's text is edited. Duplicate ids are rejected on startup.
Each game picks up to 40 at random.
The `answer` is the reference answer given to the judge — players may phrase it differently.

## API

- `GET /api/questions` — shuffled round (without answers)
- `POST /api/answer/{id}` — body: mono f32 little-endian PCM at 16 kHz; returns transcript + verdict
- `POST /api/judge` — `{ "id", "answer" }` text answer, useful for testing the judge
- `POST /api/tts` — `{ "text" }`, returns WAV from Piper (`503` if Piper isn't running)
