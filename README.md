# Mnemozyne

Voice quiz in Polish: the browser reads 10, 20 or 30 questions aloud (or as many as you choose), you get
3 seconds to answer out loud.
The recording is transcribed locally by Whisper (embedded in the server via whisper.cpp) and a local
LLM (via Ollama) judges whether the answer is correct. Questions are read by Piper, a local neural
text-to-speech engine. Wrong answers are listed at the end.

Everything runs on your machine — no audio or text leaves it.

A desktop app for macOS (Apple Silicon) and Linux that needs nothing else installed is being built in
[#76](https://github.com/katlasik/mnemozyne/issues/76) ([ADR 0024](docs/adr/0024-standalone-desktop-build.md)). It will
need about 4–7 GB of RAM and download 3.5–5.5 GB of models on first start.

## Layout

- `backend/`: the Rust server (axum, sqlx, Whisper), with its `migrations/`
- `frontend/`: the React app
- `models/`, `docker-compose.yml`: shared runtime files at the root
- `Dockerfile`, `piper/Dockerfile`: the `linux/arm64` images for AWS: the `app`, `whisper` and `judge` targets, and Piper
  (`docker build --platform linux/arm64 --target judge .`)
- `docs/architecture.md`: how the app is put together and how it runs on AWS
- `docs/adr/`: architecture decision records

The root `Cargo.toml` is a workspace. Run `cargo` and `bacon` from the repo root, because the server finds
`models/` and `frontend/dist` relative to the directory it's started in.

## Architecture decisions

The overall picture is in [`docs/architecture.md`](docs/architecture.md). Decisions about how Mnemozyne is built
and deployed are recorded as ADRs in [`docs/adr/`](docs/adr/README.md), one numbered file each: context, options,
decision and consequences. Discussion happens in GitHub issues and each record links to its issue. A **Proposed**
record lists the options for an open question; it becomes **Accepted** once the question is answered. A changed
decision gets a new record that supersedes the old one. New records start from
[`docs/adr/template.md`](docs/adr/template.md).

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
ollama pull SpeakLeash/bielik-4.5b-v3.0-instruct:Q8_0   # ~5 GB
curl -L --create-dirs -o models/ggml-small-q5_1.bin \
  https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-small-q5_1.bin
docker compose build piper  # Piper text-to-speech with the Polish voice baked in
```

Postgres and Piper run in Docker (`docker-compose.yml`). Ollama and the server run natively, because Docker on
macOS can't use the GPU: Whisper and the judge model on the CPU are too slow to play.

## Run

```sh
docker compose up -d --wait  # Postgres + Piper
ollama serve                 # if not already running
(cd frontend && npm install && npm run build)   # once, and after frontend changes
cargo run --release
```

The server serves the built frontend from `frontend/dist` (override with `STATIC_DIR`; empty = only the API, as on AWS).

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

`bacon` rebuilds and restarts the server when `backend/src/`, `backend/Cargo.toml` or `backend/prompts/` change
(config in `bacon.toml`; press `t` for the test job).

For the frontend, run the Vite dev server alongside it and open http://localhost:5173 instead. It
hot-reloads on every edit and forwards `/api` to the Rust server on :3000:

```sh
cd frontend && npm run dev
```

Under the game, every player has a **Coś poszło nie tak** ("something went wrong") button. It pauses the game
and takes a note about the last answer. The server saves the note with the question, the transcript, the verdict
and the recording in the `question_reports` table (`POST /api/reports`,
[ADR 0016](docs/adr/0016-question-reports-in-postgres.md)).

With `?debug` in the address (`http://localhost:5173/?debug`) the same bar also has **Debug**, which shows what
Whisper heard, the length and level of the last recording, and a button to play it back.

## Frontend

`frontend/` is a React + TypeScript app built with Vite, with react-router (`/` game, `/questions`
questions page) and i18next for translations. Open `/?debug` for the debug tools under the game.

- `src/game/engine.ts`: the game loop (pause/resume, recording, judging), independent of React
- `src/game/speech.ts`, `src/game/mic.ts`: Piper/browser speech and microphone capture
- `src/questions/`: the questions page and its tag screen (editing needs a login)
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
| `DATABASE_URL`   | `postgres://mnemozyne:mnemozyne@localhost:5432/mnemozyne` (matches `docker-compose.yml`) |
| `WHISPER_MODEL`  | `models/ggml-small-q5_1.bin`             |
| `WHISPER_BEAM`   | `5` (beam search width; `1` = greedy, faster; a value that is not a number is an error) |
| `OLLAMA_MODEL`   | `SpeakLeash/bielik-4.5b-v3.0-instruct:Q8_0` |
| `OLLAMA_URL`     | `http://localhost:11434`                 |
| `OLLAMA_NUM_THREAD` | unset (Ollama picks); the CPU threads Ollama computes with, sent as `num_thread`. The judge worker on AWS gets its task's vCPU count |
| `LLM_API_URL`    | unset or empty; set it to use a hosted OpenAI-compatible API instead of Ollama, e.g. `https://api.groq.com/openai/v1` |
| `LLM_API_KEY`    | unset (required with `LLM_API_URL`)      |
| `LLM_API_MODEL`  | unset (required with `LLM_API_URL`); the model must support strict JSON-schema replies, e.g. `qwen/qwen3.8-27b` on Groq |
| `LLM_API_REASONING_EFFORT` | unset or empty; sent as `reasoning_effort` so thinking models skip reasoning (`none` for Qwen models on Groq) |
| `PIPER_URL`      | `http://127.0.0.1:5005`                  |
| `PIPER_VOICE`    | `pl_PL-mc_speech-medium` (any Polish Piper voice downloaded to `models/`) |
| `PIPER_PYTHON`   | `~/.local/share/uv/tools/piper-tts/bin/python` (`""` = never start Piper); `$HOME` is only used for this default |
| `BIND`           | `127.0.0.1:3000`                         |
| `STATIC_DIR`     | `frontend/dist` (built frontend); empty = serve only the API, every other path is a 404 (AWS, where CloudFront serves the frontend) |
| `JWT_SECRET`     | random at each start (logins then end on restart; set it to keep players logged in) |
| `COGNITO_USER_POOL_ID`, `COGNITO_CLIENT_ID` | unset = accounts are kept in memory and end when the server stops, and the confirmation and reset codes are logged instead of mailed; set both (AWS builds only) to keep accounts in that Cognito user pool, whose app client has no secret (ADR 0035) |
| `COGNITO_GOOGLE` | `false`; `true` shows "Zaloguj przez Google" and runs that login through the user pool's Google provider (needs `COGNITO_USER_POOL_ID` and `COGNITO_DOMAIN`, README "Login with Google") |
| `COGNITO_DOMAIN` | unset (required with `COGNITO_GOOGLE`); the user pool's domain, `https://<prefix>.auth.<region>.amazoncognito.com` |
| `PUBLIC_URL`     | `http://localhost:5173` (the dev frontend); where players open the app. Cognito sends the Google login back to `<PUBLIC_URL>/api/auth/google/callback` |
| `COOKIE_SECURE`  | `false`; set it to `true` behind HTTPS so the login cookie is never sent over plain HTTP |
| `WORKER`         | unset or empty = the game server; `whisper` or `judge` = a worker that answers the jobs on `WHISPER_JOBS_URL` or `JUDGE_JOBS_URL` (AWS, ADR 0004). On SIGTERM a worker finishes the jobs in hand and takes no more |
| `WHISPER_JOBS_URL` | unset; on the server, the SQS queue that sends transcriptions to Whisper workers instead of running Whisper in the process |
| `JUDGE_JOBS_URL` | unset; on the server, the SQS queue that sends judging to judge workers instead of calling the LLM; the spoken text prepared before the game goes there too (ADR 0038) |
| `DEPLOY_ENV`     | unset (required on the server with either job queue, and on workers); the environment, e.g. `test`. The server creates its own reply queue `mnemozyne-<env>-replies-<task id>` and deletes it on stop; workers reply only to queues with that prefix |
| `TEXT_CACHE_TABLE` | unset = LLM text (spoken forms, explanations) is cached in memory until the server stops; on AWS, the DynamoDB table that keeps it (string partition key `key`, ADR 0008) |
| `LOG_FORMAT`     | `text` (readable lines); `json` = one JSON object per line, for CloudWatch Logs Insights (test's ECS tasks, ADR 0027). Lines about an `/api/answer`, `/api/judge` or `/api/tts` request carry its request id (`span.req` in JSON), which its jobs take to the workers |
| `ECS_CONTAINER_METADATA_URI_V4` | set by ECS; the server reads its task id there to name its reply queue (a random id outside ECS) |

The queue settings and `TEXT_CACHE_TABLE` need a backend built with `--features aws`; other builds refuse them at
startup. On the server, `OLLAMA_MODEL` names the judge workers' model too: it is part of the cache key.

All variables are read once at startup by `backend/src/config.rs`; a bad value stops the server with one error
listing every bad variable.

Answers are judged only by the LLM. If Ollama is unreachable, the answer endpoints return `503` and
the game shows that the answer could not be judged. The answer isn't scored, so make sure `ollama serve` is running.

When a question offers options ("A czy B?"), players may answer by position — "pierwsza", "ta druga opcja", "ostatnia".

You don't have to wait out the 3 seconds: once you've spoken, ~0.7 s of silence ends the answer
early (thresholds at the top of `frontend/src/game/mic.ts`).

Press **Space** (or the Pauza button) to pause. A question interrupted while being read or recorded
starts over on resume.

Each spoken answer is logged by the server as `[ok|wrong] question | heard: "…" | expected: …`, which
is the quickest way to tell transcription errors from judging errors.

The default `small` model relies on the prompt with the question and the expected answer to spell names right
(ADR 0028). For better Polish recognition at about 5× the time per answer, use `large-v3-turbo`:

```sh
curl -L -o models/ggml-large-v3-turbo-q5_0.bin \
  https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-large-v3-turbo-q5_0.bin
WHISPER_MODEL=models/ggml-large-v3-turbo-q5_0.bin cargo run --release
```

## AWS setup (once, before the first deploy)

How the test environment runs on AWS: [`docs/architecture.md`](docs/architecture.md); infrastructure changes:
[ADR 0012](docs/adr/0012-infrastructure-through-github-actions.md). Steps 1 to 4 prepare what the workflows need
before anything is applied; step 5 is the first deploy and step 6 the first questions. Terraform never runs from a
laptop and no AWS keys are stored in GitHub; the workflows sign in with OIDC.

The names below (variables, roles, bucket) are the ones the workflows and Terraform use. Change one only together
with the code.

### 1. AWS account

Use an account of its own (free plan is fine), region `eu-north-1`. You need admin rights in it for step 2.
The free plan may refuse some services or sizes (for example Fargate with 4 vCPU); if the first `terraform plan` or
`apply` hits that, upgrade to the paid plan (credits carry over).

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

- **`terraform-plan`** is used by pull request runs and the weekly drift check, so it is read-only (`ReadOnlyAccess`)
  and cannot read SSM or Secrets Manager secrets. It trusts only this repository's `pull_request` tokens and runs on
  `main` (fork PRs get no AWS access). If you ran the script before the drift check existed, run it again once so the
  role also trusts `main` ([ADR 0015](docs/adr/0015-drift-check-with-the-plan-role.md)). It
  may read the state bucket but write only `*.tflock` lock files, never the state itself. An explicit deny keeps PR
  code from reading SecureString values even though `ReadOnlyAccess` would otherwise allow it. It may decrypt only
  through Lambda, to read Lambda environment variables: without them its plans would want to add the variables on
  every run and differ from the apply's plan. If you ran the script before this exception existed, run it again once.
  **Limit:** it can read
  the Terraform state, so keep secrets out of the state. The deny on SSM has one exception, test's
  `/mnemozyne-test/distribution-id` (not a secret), so plans can refresh it; if you ran the script before it existed,
  run it again once. Further non-secret parameters get the same exception in a reviewed change.
- **`terraform-apply`** creates and changes everything, so it trusts only runs on `main`. It has
  `AdministratorAccess`, broad on purpose for the first apply: Terraform has to create IAM roles, a VPC, ECS,
  API Gateway, CloudFront and more. It is safe only because of that trust policy; narrowing it can come later as a
  reviewed change in `infra/`.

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
gh variable set AWS_ROLE_TERRAFORM_PLAN   --body "arn:aws:iam::${AWS_ACCOUNT_ID}:role/terraform-plan"
gh variable set AWS_ROLE_TERRAFORM_APPLY  --body "arn:aws:iam::${AWS_ACCOUNT_ID}:role/terraform-apply"
```

The braces around `AWS_ACCOUNT_ID` matter in zsh, which would otherwise read `:r` as a modifier and drop it.

Then, in the repository settings on GitHub (or with `gh api`), set up **branch protection on `main`**: require a
pull request and a code owner review. This needs `.github/CODEOWNERS` (assigning `infra/`, `.github/workflows/`,
`docs/adr/` and itself to the maintainer). Admin bypass stays on, because GitHub doesn't let you approve your own PR.

The bot needs nothing AWS-related; it keeps using the token described under [Claude on GitHub](#claude-on-github).

### 4. No secrets to set

Test is public, so there is no password to set up ([ADR 0011](docs/adr/0011-entry-point-and-frontend.md)), and the
server's settings (the variables in [Configuration](#configuration-env-vars)) need no secrets on AWS: the judge is a
local model in Ollama, so there is no `LLM_API_KEY`, and queues, DynamoDB and S3 use task roles. The one secret, the
database password, is created and kept by RDS in Secrets Manager; nobody sets it by hand. Login with Google, if you
want it, adds the Google client secret, which you put in Secrets Manager yourself (step 8).

### 5. First deploy

After that, every merge to `main` reaches test by itself: the `Terraform` workflow applies `infra/shared`, then
`infra/envs/test`; `Build images` pushes the four images tagged with the commit's sha; and `Deploy test` waits for both,
points the services at those images and uploads the frontend. The first time, two of the variables they need only
exist after an apply, so it takes these steps once:

1. **Merge to `main`.** The Terraform apply creates ECR, the roles `github-build` and `github-test`, and test. Its
   services point at a tag that is never pushed, so no task runs yet. `Build images` and `Deploy test` skip themselves.
2. **Give the build and the deploy their roles**, made by `infra/shared` (its outputs `github_build_role_arn` and
   `github_test_role_arn`):

   ```sh
   gh variable set AWS_ROLE_GITHUB_BUILD     --body "arn:aws:iam::${AWS_ACCOUNT_ID}:role/github-build"
   gh variable set AWS_ROLE_GITHUB_TEST      --body "arn:aws:iam::${AWS_ACCOUNT_ID}:role/github-test"
   ```

3. **Build and deploy:** `gh workflow run build.yml --ref main`. When it succeeds, `Deploy test` starts on its own
   and runs the app and the workers on the new images. The first build takes a while: the `judge` image bakes in
   Bielik 4.5B.

**When a Terraform apply on `main` fails,** `Deploy test` refuses that commit. A temporary error (throttling, a
timeout, no capacity) passes with "Re-run failed jobs" on the `Terraform` run, then `gh workflow run deploy.yml --ref
main`. If another apply changed the state after the PR was planned, a re-run can't pass; apply the current plan without
review instead, which also starts the deploy ([ADR 0033](docs/adr/0033-manual-terraform-apply-without-reviewed-plan.md)):

```sh
gh workflow run terraform.yml --ref main
```

**Test's URL** is the `url` output of `infra/envs/test`, `https://<id>.cloudfront.net`. It is printed at the end of the
Terraform apply's log, or run:

```sh
aws cloudfront get-distribution \
  --id "$(aws ssm get-parameter --name /mnemozyne-test/distribution-id --query Parameter.Value --output text)" \
  --query 'Distribution.DomainName' --output text
```

The first game after a while takes longer: Whisper and the judge scale from zero and the judge loads its model before
it takes a job. They go back to zero when idle.

### 6. First questions

Test starts with no questions, as locally ([Questions](#questions)). Open test's URL, register (Cognito mails the
confirmation code) and add them on `/questions`. They are kept in RDS, so
deploys don't lose them. Logins end with every deploy and every Fargate Spot replacement, because test has no fixed
`JWT_SECRET` ([ADR 0018](docs/adr/0018-accounts-on-test.md)): just log in again.

### 7. Smoke test

`.github/workflows/smoke.yml` runs [`scripts/smoke.sh`](scripts/smoke.sh) against test after every deploy and on
demand ([ADR 0029](docs/adr/0029-smoke-test-in-github-actions.md),
[0045](docs/adr/0045-smoke-test-only-after-deploys-and-on-demand.md)): never on a schedule, since every run starts the
judge. It checks the status, a round of questions, a text verdict, speech and a spoken answer, each within a time
limit, and keeps one issue labelled `smoke` open while it fails. It skips itself until test's URL is set (the URL from
step 5):

```sh
gh variable set TEST_URL --body "https://<distribution domain>"
```

Against a local server: `scripts/smoke.sh http://localhost:3000`. It needs questions in the database; the judge's
verdict isn't checked, only that it comes back in time.

### 8. Login with Google (optional)

Accounts live in a Cognito user pool ([ADR 0035](docs/adr/0035-accounts-in-cognito.md)). E-mail and password work
right after the first deploy. To also allow login with Google, do these steps once. `<test-url>` is the `url` output of
`infra/envs/test`, and `<cognito-domain>` is the `COGNITO_DOMAIN` of the app task (ECS console, or
`aws cognito-idp describe-user-pool --user-pool-id <id>` → `Domain`, as `https://<domain>.auth.eu-north-1.amazoncognito.com`).

1. **Google Cloud Console** → create or pick a project.
2. APIs & Services → **OAuth consent screen**: User type External, app name "Mnemozyne", your support e-mail, scopes
   `openid`, `email` and `profile`. While the app is in "Testing", only the test users you add can log in; publish it
   to let anyone in (these basic scopes need no Google review).
3. APIs & Services → Credentials → Create credentials → **OAuth client ID**, type **Web application**:
   - Authorized JavaScript origins: `<cognito-domain>`
   - Authorized redirect URIs: `<cognito-domain>/oauth2/idpresponse`

   Google sends the login to Cognito, and Cognito sends it on to `<test-url>/api/auth/google/callback`, which
   Terraform already allows.
4. Put the client ID and secret in Secrets Manager (never in an issue or a PR):

   ```sh
   aws secretsmanager create-secret --region eu-north-1 --name mnemozyne/test/google \
     --secret-string "$(jq -n --arg id "…" --arg secret "…" '{client_id: $id, client_secret: $secret}')"
   ```
5. Run `scripts/cognito-google.sh` with admin credentials. It creates the pool's Google provider from that secret
   (run it again after changing the secret). The provider stays outside Terraform so the secret never reaches the
   Terraform state.
6. Set `google_login = true` in `infra/envs/test/accounts.tf` and merge. The app task then gets `COGNITO_GOOGLE=true`,
   and the login page shows "Zaloguj przez Google".

A Google login whose e-mail already has a password account is refused, because Cognito keeps the two accounts
apart; that player logs in with the password.

## Claude on GitHub

`.github/workflows/` runs Claude on issues and PRs: `mnemozyne-bot.yml` (it answers new issues from the maintainer and comments
that mention the bot), `mnemozyne-bot-pr-upkeep.yml` (keeps the bot's PRs up to date and merges them once
approved, moving its PRs stacked on a merged branch onto `main`), `mnemozyne-bot-cleanup.yml` (removes the bot's state labels from closed issues and PRs) and `ci.yml` (checks, plus a review of every PR by a separate Claude instance).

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

To let the bot read test's logs, ECS services, queues and alarms while it debugs
([ADR 0021](docs/adr/0021-bot-reads-test-logs.md)), once the Terraform apply has made the `github-bot-read` role
(output `github_bot_read_role_arn` of `infra/shared`), create the environment its runs on `main` use, limited to
`main`, and set the role's variable:

```sh
gh api -X PUT 'repos/{owner}/{repo}/environments/bot-aws-read' \
  -F 'deployment_branch_policy[protected_branches]=false' -F 'deployment_branch_policy[custom_branch_policies]=true'
gh api -X POST 'repos/{owner}/{repo}/environments/bot-aws-read/deployment-branch-policies' -f name=main -f type=branch
gh variable set AWS_ROLE_GITHUB_BOT_READ --body "arn:aws:iam::${AWS_ACCOUNT_ID}:role/github-bot-read"
```

Without the variable the bot runs as before, with no AWS access.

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

The app starts with no questions: log in and add them on the questions page at `/questions`, locally and on AWS
([ADR 0010](docs/adr/0010-test-database-on-rds.md)). Any account may do that; locally, accounts live in memory, and
the confirmation code is in the server's log ([ADR 0035](docs/adr/0035-accounts-in-cognito.md)). Each question has a text, a reference answer
and optional tags (opaque strings, trimmed, at most 40 characters, no commas). Its id is a 64-bit FNV-1a
hash of the text (hex), set when the question is added and kept when the text is edited later. Each game picks up
to 40 at random (or the requested number, optionally only from some tags).
The `answer` is the reference answer given to the judge — players may phrase it differently.

## API

- `GET /api/questions?count=N&tags=a,b` — shuffled round (without answers); `count` 1–100, default 40
  (out of range → `400`); with `tags`, only questions carrying any of them. With `mistakes=true` (needs a login,
  `401` without), 75% of the round comes from the questions the player last answered wrong (ADR 0048).
  Picking a round also starts preparing its spoken texts in the background (ADR 0022)
- `GET /api/questions/mistakes?tags=a,b` — `{ "count" }`: how many questions (with any of the tags) the logged-in
  player last answered wrong; `401` without a login
- `GET /api/questions/ready?ids=a,b` — `{ "ready", "percent" }`: how many of the questions, from the first, have
  their spoken texts prepared, and how far all of them are (up to 100 ids, more → `400`). The game
  starts once its first one is (ADR 0025)
- `GET /api/tags` — `[{ "tag", "count" }]`, the tags in use, sorted
- `GET /api/status` — `{ "llm", "speech" }`: whether the LLM has loaded its model (it answered the warm-up
  question, retried every 5 s) and whether Piper answers. The start screen keeps the game buttons disabled until
  both are true
- `/api/admin/questions` — question list (`?q=&tag=&page=&per_page=`), create, update, delete;
  a question carries `tags: string[]` (sorted), which create and update replace (`400` on an invalid tag).
  Every change and the LLM tools under `/api/admin/` need a login (`401` otherwise); reading does not
- `GET /api/admin/questions/export` — every question matching the list's filters (`?q=&tag=`), in its
  order, as a `questions.jsonl` download that loads back with the same ids
- `POST /api/admin/questions/import` — body: a `questions.jsonl` file, one `{ "id"?, "question", "answer", "tags"? }`
  per line (other fields are ignored). A line with the id of an existing question overwrites it, a line whose text
  another question already has is skipped, any other line adds a question; returns `{ "added", "updated",
  "skipped" }`. If any line is bad, nothing is imported: `400` with `bad_lines` and the first 20 `lines`
  (`{ "line", "error" }`). Needs a login. The questions page imports through its "Importuj" button.
  A question may put a word's pronunciation right after it, between slashes:
  `"Opera Carmen /Karmen/ została skomponowana przez jakiego kompozytora?"`. Speech says the hint in place of the
  word, exactly as written, and players see the question without it (ADR 0046, 0056). So write the hint in Polish
  letters and in the word's own form (`w Worcesterze /Łusterze/`); an IPA hint (`Carmen /ˈkarmɛ̃n/`) is accepted, but
  nothing turns it into Polish letters, so it is often misread
- `POST /api/admin/questions/prepare` — `202`: prepares, in the background and behind every other text, the spoken
  texts of every question that aren't in the text cache yet (ADR 0039). Saving a question queues its own texts, an
  import and an app start with a new model or prompts run this by themselves. Needs a login
- `POST /api/answer/{id}` — body: mono f32 little-endian PCM at 16 kHz; returns transcript + verdict
- `POST /api/judge` — `{ "id", "answer" }` text answer, useful for testing the judge
- `POST /api/explanations` — `{ "game"?, "answers": [{ "question_id", "transcript" }] }`, the wrong answers of a
  finished game; returns `[{ "explanation", "article" } | null]` in the same order, `null` for one not ready yet. It
  never waits for the LLM: what isn't in the text cache is queued as a background job, so ask again for the rest.
  With `game` and a login, each explanation found is saved to that game (ADR 0049). `400` for more than 100 answers,
  `413` for a transcript over 500 characters
- `POST /api/choose` — `{ "audio", "chooser", "players": [{ "number", "name", "out" }] }`, what a multiplayer chooser
  said (mono f32 at 16 kHz, as for `/api/answer`) and every player of the game; returns `{ "transcript", "player" }`,
  the number of the player the LLM heard named (out or not), or `null` when unclear (ADR 0054). `400` for players no
  game has or a chooser who is out, `413` for a recording over 15 seconds, `503` when Whisper or the LLM fail
- `POST /api/tts` — `{ "text" }`, returns WAV from Piper (`503` if Piper isn't running). It says the text's spoken
  form from the text cache, or the text as written when it isn't prepared yet (ADR 0022)
- `POST /api/speech/prepare` — `{ "texts": [...] }`, queues the spoken forms of the texts not in the text cache yet,
  so their first `/api/tts` says them right; the start screen sends the game's fixed lines (ADR 0052). Returns `202`
  at once; each client may queue 32 new texts in 10 minutes. `400` for more than 16 texts or a blank one, `413` for
  one over 1000 characters
- `POST /api/reports` — `{ "question_id", "transcript"?, "correct", "explanation"?, "note", "audio" }` saves a
  logged-in player's report about their last answer to the database (`401` without a login, `400` for a blank note,
  `413` for a note over 1000 characters, a transcript or explanation over 2000, or a recording over 15 seconds)
