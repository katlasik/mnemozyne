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
- `Dockerfile`: the images for ECS, one target each: `app` (the server with the frontend), `whisper` (Whisper
  worker, model baked in) and `judge` (Ollama and the judge worker, model given as `--build-arg JUDGE_MODEL=…`).
  `docker/judge-entrypoint.sh` starts both processes in the judge container
- `piper/Dockerfile`: the Piper image
- `caddy/`: the password-checking sidecar for test and preview tasks (Caddyfile and image)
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
just setup   # once: cmake, bacon, Ollama model, Whisper model, Piper image, npm install
just dev     # database + Piper + Ollama + live-reloading backend and frontend → http://localhost:5173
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
docker compose build piper  # Piper text-to-speech with the Polish voice baked in
```

Postgres and Piper run in Docker (`docker-compose.yml`). Ollama and the server run natively, because Docker on
macOS can't use the GPU: Whisper and a ~37 GB model on the CPU are too slow to play.

## Run

```sh
docker compose up -d --wait  # Postgres + Piper
ollama serve                 # if not already running
(cd frontend && npm install && npm run build)   # once, and after frontend changes
cargo run --release
```

The server serves the built frontend from `frontend/dist` (override with `STATIC_DIR`).

On startup the server uses the Piper at `PIPER_URL` (the compose service). If none answers there, it tries
to launch one from a local `uv tool install --python 3.12 "piper-tts[http]"` (log in `piper.log`, voice
downloaded to `models/`), see `PIPER_PYTHON`.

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
| `APP_ENV`        | `prod`; `dev` seeds an empty database from `QUESTIONS_FILE` (any other value is an error) |
| `DATABASE_URL`   | `postgres://mnemozyne:mnemozyne@localhost:5432/mnemozyne` (matches `docker-compose.yml`) |
| `QUESTIONS_FILE` | `questions.jsonl`                        |
| `WHISPER_MODEL`  | `models/ggml-large-v3-turbo-q5_0.bin`    |
| `WHISPER_BEAM`   | `5` (beam search width; `1` = greedy, faster; a value that is not a number is an error) |
| `OLLAMA_MODEL`   | `qwen4`                                  |
| `OLLAMA_URL`     | `http://localhost:11434`                 |
| `LLM_API_URL`    | unset or empty; set it to use a hosted OpenAI-compatible API instead of Ollama, e.g. `https://api.groq.com/openai/v1` |
| `LLM_API_KEY`    | unset (required with `LLM_API_URL`)      |
| `LLM_API_MODEL`  | unset (required with `LLM_API_URL`); the model must support strict JSON-schema replies, e.g. `qwen/qwen3.8-27b` on Groq |
| `LLM_API_REASONING_EFFORT` | unset or empty; sent as `reasoning_effort` so thinking models skip reasoning (`none` for Qwen models on Groq) |
| `PIPER_URL`      | `http://127.0.0.1:5005`                  |
| `PIPER_VOICE`    | `pl_PL-mc_speech-medium` (any Polish Piper voice downloaded to `models/`) |
| `PIPER_PYTHON`   | `~/.local/share/uv/tools/piper-tts/bin/python` (`""` = never start Piper); `$HOME` is only used for this default |
| `INBOX_DIR`      | `inbox` (where dev-bar reports are saved) |
| `INBOX_BUCKET` | unset; name of an S3 bucket to save dev-bar reports in instead of `INBOX_DIR` (ECS tasks have no lasting disk) |
| `BIND`           | `127.0.0.1:3000`                         |
| `STATIC_DIR`     | `frontend/dist` (built frontend)         |
| `WHISPER_QUEUE_URL`, `JUDGE_QUEUE_URL`, `REPLIES_QUEUE_URL` | unset; set all three (SQS queue URLs, ADR 0004) to send transcription and judging to workers (`mnemozyne worker whisper` / `mnemozyne worker judge`) instead of running them in-process; setting only some is an error |
| `TEXT_CACHE_TABLE` | unset; name of a DynamoDB table (partition key `key`, a string) that caches the spoken form of lines and the correct-answer sentences (ADR 0015). Unset keeps the cache in memory until the app stops |

All variables are read once at startup by `backend/src/config.rs`; a bad value stops the server with one error
listing every bad variable.

The queue, `TEXT_CACHE_TABLE` and `INBOX_BUCKET` settings use AWS, which is built in through the `aws` Cargo feature
(on by default). `cargo build --no-default-features` leaves the AWS SDK out, and that build refuses those settings.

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

## AWS setup (once, before the first deploy)

Plan: [issue #1](https://github.com/katlasik/mnemozyne/issues/1), decisions in
[ADR 0016](docs/adr/0016-infrastructure-changes-through-github-actions.md),
[0018](docs/adr/0018-releases-by-anyone-with-write-access.md),
[0019](docs/adr/0019-password-for-test-and-previews-prod-waits-for-accounts.md),
[0023](docs/adr/0023-test-runs-all-the-time.md) and
[0024](docs/adr/0024-every-environment-has-its-own-resources.md). This is what to
prepare so the Terraform, build and test workflows find everything they need. Terraform never runs
from a laptop and no AWS keys are stored in GitHub; the workflows sign in with OIDC.

The names below (variables, roles, bucket, SSM paths) are the ones the workflows and Terraform will use. Change
one only together with the code.

### 1. AWS account

Use an account of its own (free plan is fine), region `eu-north-1`. You need admin rights in it for step 2.
The free plan may refuse some services or sizes (Fargate with 4 vCPU, RDS, API Gateway); if the first
`terraform plan` or `apply` hits that, upgrade to the paid plan (credits carry over).

### 2. Bootstrap (once)

Terraform can't create the roles it runs as, so [`scripts/bootstrap-aws.sh`](scripts/bootstrap-aws.sh) makes
these once: the GitHub OIDC provider, the state bucket (versioned, encrypted, private; Terraform's native
S3 locking needs no DynamoDB table) and the roles `terraform-plan` and `terraform-apply`. Run it in AWS CloudShell
in `eu-north-1` (already signed in), or on your machine after [setting up local credentials](#local-aws-credentials):

```sh
git clone https://github.com/katlasik/mnemozyne && ./mnemozyne/scripts/bootstrap-aws.sh
```

`AWS_REGION`, `REPO` and `STATE_BUCKET` can be overridden through the environment. The script skips what already
exists, so running it again is safe, and it prints the values you need for step 3.

- **`terraform-plan`** is used by pull request runs, so it is read-only (`ReadOnlyAccess`) and cannot read SSM or Secrets Manager secrets.
  It trusts only `pull_request` tokens of this repository (fork PRs get no AWS access). It may read the state
  bucket but write only `*.tflock` lock files, never the state itself. An explicit deny keeps PR code from reading
  SecureString values even though `ReadOnlyAccess` would otherwise allow it. **Limit:** it can read the Terraform state, so a secret that Terraform generates (such as an RDS password) would
  be readable by PR code. Before production launches, keep such secrets out of state (for example
  `manage_master_user_password`). (If a plan later needs to read a
  non-secret parameter, loosen the deny for that path in a reviewed change.)
- **`terraform-apply`** creates and changes everything, so it trusts only runs on `main` and in the `production`
  environment. It has `AdministratorAccess`, broad on purpose for the first apply: Terraform has to create IAM
  roles, a VPC, ECS, RDS, API Gateway and more. It is safe only because of that trust policy; narrowing it can
  come later as a reviewed change in `infra/`.

#### Local AWS credentials

Only needed to run the script from your own computer; CloudShell needs none. Prefer short-lived credentials:

1. Install the [AWS CLI v2](https://docs.aws.amazon.com/cli/latest/userguide/getting-started-install.html).
2. Sign in with IAM Identity Center (recommended): `aws configure sso`, then `aws sso login`. With a plain IAM
   user, run `aws configure` and enter its access key instead; give that user admin rights only for the bootstrap
   and delete its key afterwards.
3. Check who you are: `aws sts get-caller-identity` must show the new account.
4. Keep credentials out of the repository and shell history: they live in `~/.aws/`, or in `AWS_PROFILE` if you
   use a named profile (`export AWS_PROFILE=<profile>` before running the script).


### 3. GitHub repository settings

Run these on your own machine with `gh` signed in as the maintainer. Variables are not secrets (account ids and
role ARNs aren't sensitive), so there are no AWS secrets in GitHub at all. The deploy workflows skip themselves
until these exist.

```sh
export AWS_ACCOUNT_ID=<account id>
gh variable set AWS_REGION                --body eu-north-1
gh variable set AWS_ACCOUNT_ID            --body "$AWS_ACCOUNT_ID"
gh variable set TF_STATE_BUCKET           --body mnemozyne-tfstate
gh variable set AWS_ROLE_TERRAFORM_PLAN   --body "arn:aws:iam::$AWS_ACCOUNT_ID:role/terraform-plan"
gh variable set AWS_ROLE_TERRAFORM_APPLY  --body "arn:aws:iam::$AWS_ACCOUNT_ID:role/terraform-apply"
# Created by infra/shared on its first apply; the build and test workflows use them
gh variable set AWS_ROLE_BUILD            --body "arn:aws:iam::$AWS_ACCOUNT_ID:role/github-build"
gh variable set AWS_ROLE_TEST             --body "arn:aws:iam::$AWS_ACCOUNT_ID:role/github-test"
# Ollama model baked into the judge image (ADR 0008); the judge image isn't built until it is set
gh variable set JUDGE_MODEL               --body <model>
```

With these set, every push to main that changes the app builds the images (`Build images` workflow) and deploys them
to test, which runs all the time and prints its URL in the run's summary (ADR 0023). Each deploy starts test with a
fresh database. Test has its own VPC, ECS cluster `mnemozyne-test` and Cloud Map namespace (ADR 0024). The
`Redeploy test` workflow (Actions → Redeploy test → Run workflow) deploys a given commit's images again, or the
newest ones when left empty. Until the first build has deployed, test's app task can't start, since Terraform's task
definition points at an image tag that doesn't exist.

Then, in the repository settings on GitHub (or with `gh api`):

- **Tag ruleset** (Settings → Rules → Rulesets → New tag ruleset): target `v*`, enable *Restrict creations*, *Restrict updates*
  and *Restrict deletions* (ADR 0022); leave repository admins as the only bypass.
- **Branch protection on `main`**: require a pull request and a code owner review. This needs `.github/CODEOWNERS`
  (assigning `infra/`, `.github/workflows/`, `docs/adr/` and itself to the maintainer). Admin bypass stays on, because GitHub doesn't let you approve your own PR.

The bot needs nothing AWS-related; it keeps using the token described under [Claude on GitHub](#claude-on-github).

### 4. Secrets in SSM Parameter Store

Values are never committed. Use SecureString under `/mnemozyne/<env>/` (`test` now, `prod`
only when production launches; previews use their own password under `/mnemozyne/preview/`). The deploy
workflows fail when one is missing, so no test or preview ever runs without the password check.

Run [`scripts/set-basic-auth.sh`](scripts/set-basic-auth.sh) once per environment, in CloudShell or with an admin
profile (the `terraform-plan` role can't read these, by design). It needs only the AWS CLI and `openssl`:

```sh
./mnemozyne/scripts/set-basic-auth.sh test
./mnemozyne/scripts/set-basic-auth.sh preview
```

It generates a random password, stores it as `basic-auth-password` and prints it once so you can share it with
testers. It skips an environment that already has one; add `--rotate` to replace it. A new password takes effect
on the next deploy.

The test and preview app tasks run the [`caddy/`](caddy/) sidecar, which gets `basic-auth-password` as
`BASIC_AUTH_PASSWORD`, hashes it with `caddy hash-password` when it starts (ADR 0025), asks for user `mnemozyne` and
that password, and proxies to the app on `localhost:3000`. It refuses to start without the password.

The server's own settings (the variables in [Configuration](#configuration-env-vars)) need no secrets on AWS
today: the judge is a local model in Ollama, so there is no `LLM_API_KEY`, and queues, DynamoDB and S3 use task
roles. The RDS password (production only) is managed by RDS itself (`manage_master_user_password`), not generated by Terraform.

### 5. Questions for test

`questions.jsonl` isn't in the repository, so the test app task copies it from S3 when it starts and seeds its empty
database from it (ADR 0017). Upload it once after the first `terraform apply` of `envs/test`, and again whenever you
want newer questions; test picks them up on its next deploy (in CloudShell or with an admin profile):

```sh
aws s3 cp questions.jsonl "s3://mnemozyne-test-data-$AWS_ACCOUNT_ID/seed/questions.jsonl"
```

Without it the task stops before the app starts (the `seed` container's log in `/mnemozyne/test` says why).

## Claude on GitHub

`.github/workflows/` runs Claude on issues and PRs: `mnemozyne-bot.yml` (it answers new issues from the maintainer and comments
that mention the bot), `mnemozyne-bot-pr-upkeep.yml` (keeps the bot's PRs up to date and merges them once
approved), `mnemozyne-bot-cleanup.yml` (removes the bot's state labels from closed issues and PRs) and `ci.yml` (checks, plus a review of every PR by a separate Claude instance).

Claude acts as a bot account of its own, which can be assigned and @mentioned (the Claude GitHub App can't be
assigned). Until it is set up, Claude still answers new issues, but mentions start nothing. To set it up once:

1. Sign up a new GitHub account for the bot, e.g. `mnemozyne-bot`, with its own email address (an alias such as
   `you+mnemozyne-bot@example.com` works) and two-factor authentication.
2. From the maintainer account, invite it as a collaborator with write access and accept the invitation as the bot:
   `gh api -X PUT repos/<owner>/mnemozyne/collaborators/mnemozyne-bot -f permission=push`
3. As the bot, create a classic token (Settings → Developer settings → Personal access tokens → Tokens (classic))
   with the `repo` and `workflow` scopes and an expiry you'll remember to renew. A fine-grained token won't do: it
   only reaches repositories its own account or organization owns, and the bot is just a collaborator here. The
   classic token reaches no more than the bot can, which is this repository.
4. Store both in this repository:
   `gh variable set BOT_USER --body mnemozyne-bot` and `gh secret set BOT_TOKEN` (paste the token).

From then on Claude comments, commits and opens PRs as the bot, the bot is assigned while Claude works and the
maintainer whenever Claude needs them, and mentioning `@mnemozyne-bot` in a comment or review starts a run.

The workflows tell the bot's PRs from everyone else's by their author (`BOT_USER`), never by the branch name. Only
PRs opened by the bot are updated, merged once approved or have their conflicts resolved automatically. Without
`BOT_USER`, none are.

## Branch names

Every branch, whether a person, the bot or Claude working locally makes it, is named `<type>/<description>`, with
one of these types:

| Type | For |
|---|---|
| `feature` | new behaviour in the app or infrastructure |
| `fix` | a bug fix |
| `docs` | documentation and ADRs only |
| `ci` | workflows, hooks and other tooling |

For work on an issue, the description starts with the issue number: `<type>/issue-<n>-<slug>`, e.g.
`docs/issue-1-aws-setup`. The bot finds its branch for an issue by that `issue-<n>` part. Don't use a `bot/` prefix.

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
- `POST /api/warm-up` — sent when a game opens; `204` once Whisper and the judge are ready (at once when they run
  in-process), `202` if a queue worker is still starting after 20 s (it may be scaling up from zero; API Gateway
  ends requests after 30 s), so the game asks again; `503` if one can't be reached
