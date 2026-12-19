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
- `docs/adr/`: architecture decision records

The root `Cargo.toml` is a workspace. Run `cargo` and `bacon` from the repo root, because the server finds
`models/`, `questions.jsonl` and `frontend/dist` relative to the directory it's started in.

## Architecture decisions

Decisions about how Mnemozyne is built and deployed are recorded as ADRs in [`docs/adr/`](docs/adr/README.md),
one numbered file each: context, options, decision and consequences. Discussion happens in GitHub issues and
each record links to its issue. A **Proposed** record lists the options for an open question; it becomes
**Accepted** once the question is answered. A changed decision gets a new record that supersedes the old one.
New records start from [`docs/adr/template.md`](docs/adr/template.md).

## Quick start (just)

With [`just`](https://github.com/casey/just) (`brew install just`) and Docker running:

```sh
just setup   # once: cmake, bacon, Ollama model, Whisper model, Piper voices, npm install
just dev     # database + Ollama + live-reloading backend and frontend → http://localhost:5173
just start   # or: build the UI and run the release server → http://127.0.0.1:3000
```

`just` alone lists every recipe (`check`, `lint`, `test`, `test-fast`, `db-reset`, …). The sections
below describe the same steps by hand.

## Setup (once)

```sh
brew install cmake           # needed to build whisper.cpp
ollama pull qwen4             # ~37 GB; needs Ollama 0.40.21 or newer
curl -L --create-dirs -o models/ggml-large-v3-turbo-q5_0.bin \
  https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-large-v3-turbo-q5_0.bin
uv tool install --python 3.12 "piper-tts[http]"
~/.local/share/uv/tools/piper-tts/bin/python -m piper.download_voices --data-dir models \
  pl_PL-mc_speech-medium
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
  --data-dir models -m pl_PL-mc_speech-medium --host 127.0.0.1 --port 5005
```

Piper is the only voice: if it isn't running, the game stays silent.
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

The dev server also shows a dev bar under the game:

- **Debug** shows what Whisper heard, the length and level of the last recording, and a button to play it
  back. It also stops the pause from blurring the question.
- **Something went wrong** pauses the game and takes a note about the last answer. The server saves the note
  with the question, the transcript, the verdict and the recording to `inbox/<time>-<question id>.json` + `.wav`
  (`POST /api/reports`). A Claude Code hook (`.claude/hooks/inbox.sh`) shows open reports to Claude with
  every prompt. Handled ones are moved to `inbox/done/`.

## Frontend

`frontend/` is a React + TypeScript app built with Vite, with react-router (`/` game, `/admin`
question editor) and i18next for translations.

- `src/game/engine.ts`: the game loop (pause/resume, recording, judging), independent of React
- `src/game/speech.ts`, `src/game/mic.ts`: Piper/browser speech and microphone capture
- `src/admin/`: the question editor
- `src/i18n/`: i18next setup and locales

`npm test` runs the unit tests (Vitest) and `npm run typecheck` runs the type checker.

### Translations

The app is Polish only. UI text lives in `src/i18n/locales/pl.json`, lines the game *speaks* in
`speech.pl.json`. Keys are type-checked, so a typo or a missing key in `t("…")` fails the build.
Plurals use i18next's `_one`/`_few`/`_many` suffixes.

LLM prompts (judge, explanation, text for speech) live in `backend/prompts/*.txt`; `{name}` slots
are filled in by the server. They are compiled in, so rebuild the backend after editing one.

## Configuration (env vars)

| Variable         | Default                                  |
|------------------|------------------------------------------|
| `QUESTIONS_FILE` | `questions.jsonl`                        |
| `WHISPER_MODEL`  | `models/ggml-large-v3-turbo-q5_0.bin`    |
| `WHISPER_BEAM`   | `5` (beam search width; `1` = greedy, faster) |
| `OLLAMA_MODEL`   | `qwen4`                                  |
| `OLLAMA_URL`     | `http://localhost:11434`                 |
| `LLM_API_URL`    | unset; set it to use a hosted OpenAI-compatible API instead of Ollama, e.g. `https://api.groq.com/openai/v1` |
| `LLM_API_KEY`    | unset (required with `LLM_API_URL`)      |
| `LLM_API_MODEL`  | unset (required with `LLM_API_URL`); the model must support strict JSON-schema replies, e.g. `qwen/qwen3.8-27b` on Groq |
| `LLM_API_REASONING_EFFORT` | unset; sent as `reasoning_effort` so thinking models skip reasoning (`none` for Qwen models on Groq) |
| `PIPER_URL`      | `http://127.0.0.1:5005`                  |
| `PIPER_VOICE`    | `pl_PL-mc_speech-medium` (any Polish Piper voice downloaded to `models/`) |
| `PIPER_PYTHON`   | `~/.local/share/uv/tools/piper-tts/bin/python` (`""` = never start Piper) |
| `INBOX_DIR`      | `inbox` (where dev-bar reports are saved) |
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

## Deploying the test environment (AWS)

The test environment is one EC2 instance (`c7i.xlarge`, about $165/month running 24/7 in eu-central-1) running
`deploy/docker-compose.yml`: Caddy (HTTPS from Let's Encrypt plus a login), the server with Whisper on the CPU,
and Piper. Postgres is on RDS (`db.t4g.micro`, about $17/month more, or paid from free-tier credits). Answers are judged by a hosted LLM (Groq) instead of Ollama, so the players'
answers (as text, not audio) leave the machine. **Groq's free tier (10 requests/minute, 100/day) runs out after a game or
two** — each answer makes a judge call, plus an explanation call when wrong, plus a call per spoken line — after which
answers fail with "cannot judge"; use a paid key for more than a quick check. This draft predates the ECS plan in
[ADR 0003](docs/adr/0003-ecs-fargate-scale-to-zero.md), which judges with a local model instead ([ADR 0008](docs/adr/0008-judge-with-local-model.md)). The hostname is a free `<ip>.sslip.io` name.

- `infra/`: Terraform for the instance, Elastic IP, security group (80/443 only, no SSH), RDS, ECR, an S3
  bucket, SSM parameters and the GitHub deploy role
- `Dockerfile`, `deploy/piper/Dockerfile`: the server and Piper images
- `deploy/`: the compose file, `Caddyfile` and `deploy.sh`, which runs on the instance
- `.github/workflows/deploy.yml`: on every push to `main`, builds the images, pushes them to ECR and runs
  `deploy.sh` on the instance through SSM

### Setting it up (once)

```sh
cd infra
terraform init
terraform apply                      # -var budget_email=you@example.com for a monthly cost alert

# the Groq API key (console.groq.com → API Keys), kept out of Terraform state
aws ssm put-parameter --name /mnemozyne/test/llm_api_key --type SecureString --value '<key>'

# the questions the empty database is seeded from
aws s3 cp ../questions.jsonl "s3://$(terraform output -raw deploy_bucket)/questions.jsonl"

# the variables the deploy workflow reads
terraform output -json github_variables | jq -r 'to_entries[] | "\(.key) \(.value)"' |
  while read -r name value; do gh variable set "$name" --body "$value"; done
```

Then push to `main` (or run the workflow from the Actions tab). The first deploy also downloads the Whisper model.

- Site: `terraform output url`, log in as `terraform output basic_auth_user` with
  `terraform output -raw basic_auth_password`
- Shell on the instance: `aws ssm start-session --target $(terraform output -raw instance_id)`, then
  `cd /opt/mnemozyne && sudo docker compose logs -f app`
- Changing `questions.jsonl` in S3 doesn't touch an existing database: edit questions in `/admin`. To start over,
  empty the `questions` table (it's re-seeded on the next restart) or recreate the RDS instance with
  `terraform apply -replace=aws_db_instance.db`
- Don't run `docker compose down -v` on the instance: it deletes Caddy's certificates, and Let's Encrypt limits
  how often they can be reissued
- Tear down: `terraform destroy` (deletes the database, without a final snapshot, and the images)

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
- `POST /api/reports` — `{ "question_id", "transcript"?, "correct", "explanation"?, "note", "audio" }` saves a
  dev-bar report to the inbox
