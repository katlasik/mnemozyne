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
- `Dockerfile`, `piper/Dockerfile`: container images for the server and for Piper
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
| `BIND`           | `127.0.0.1:3000`                         |
| `STATIC_DIR`     | `frontend/dist` (built frontend)         |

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

For better Polish recognition at the cost of speed, use the full (non-turbo) model:

```sh
curl -L -o models/ggml-large-v3.bin \
  https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-large-v3.bin
WHISPER_MODEL=models/ggml-large-v3.bin cargo run --release
```

## AWS setup (once, before the first deploy)

Plan: [issue #1](https://github.com/katlasik/mnemozyne/issues/1), decisions in
[ADR 0016](docs/adr/0016-infrastructure-changes-through-github-actions.md),
[0018](docs/adr/0018-releases-by-anyone-with-write-access.md) and
[0019](docs/adr/0019-password-for-test-and-previews-prod-waits-for-accounts.md). Nothing here is deployed yet:
this is what to prepare so the deploy workflows (not written yet) find everything they need. Terraform never runs
from a laptop and no AWS keys are stored in GitHub; the workflows sign in with OIDC.

The names below (variables, roles, bucket, SSM paths) are the ones the workflows and Terraform will use. Change
one only together with the code.

### 1. AWS account

Use an account of its own (free plan is fine), region `eu-central-1`. You need admin rights in it for step 2.
The free plan may refuse some services or sizes (Fargate with 4 vCPU, RDS, API Gateway); if the first
`terraform plan` or `apply` hits that, upgrade to the paid plan (credits carry over).

### 2. Bootstrap by hand (AWS CloudShell, once)

Terraform can't create the roles it runs as, so these four things are made by hand. Open CloudShell in
`eu-central-1` and paste the blocks in order.

```sh
export AWS_REGION=eu-central-1
export REPO=katlasik/mnemozyne
export ACCOUNT_ID=$(aws sts get-caller-identity --query Account --output text)
export STATE_BUCKET=mnemozyne-tfstate-$ACCOUNT_ID
```

**GitHub OIDC provider** (AWS no longer needs a thumbprint for it):

```sh
aws iam create-open-id-connect-provider \
  --url https://token.actions.githubusercontent.com \
  --client-id-list sts.amazonaws.com
```

**State bucket**, versioned, encrypted, private (Terraform's native S3 locking needs no DynamoDB table):

```sh
aws s3api create-bucket --bucket "$STATE_BUCKET" --region "$AWS_REGION" \
  --create-bucket-configuration LocationConstraint="$AWS_REGION"
aws s3api put-bucket-versioning --bucket "$STATE_BUCKET" \
  --versioning-configuration Status=Enabled
aws s3api put-bucket-encryption --bucket "$STATE_BUCKET" \
  --server-side-encryption-configuration \
  '{"Rules":[{"ApplyServerSideEncryptionByDefault":{"SSEAlgorithm":"AES256"}}]}'
aws s3api put-public-access-block --bucket "$STATE_BUCKET" \
  --public-access-block-configuration \
  BlockPublicAcls=true,IgnorePublicAcls=true,BlockPublicPolicy=true,RestrictPublicBuckets=true
```

**Role `terraform-plan`**: used by pull request runs, so it is read-only and cannot read secrets. It trusts only
`pull_request` tokens of this repository (fork PRs get no AWS access).

```sh
cat > plan-trust.json <<EOF
{"Version":"2012-10-17","Statement":[{"Effect":"Allow",
 "Principal":{"Federated":"arn:aws:iam::$ACCOUNT_ID:oidc-provider/token.actions.githubusercontent.com"},
 "Action":"sts:AssumeRoleWithWebIdentity",
 "Condition":{"StringEquals":{
   "token.actions.githubusercontent.com:aud":"sts.amazonaws.com",
   "token.actions.githubusercontent.com:sub":"repo:$REPO:pull_request"}}}]}
EOF
cat > plan-policy.json <<EOF
{"Version":"2012-10-17","Statement":[
 {"Effect":"Allow","Action":"s3:GetObject","Resource":"arn:aws:s3:::$STATE_BUCKET/*"},
 {"Effect":"Allow","Action":["s3:PutObject","s3:DeleteObject"],
  "Resource":"arn:aws:s3:::$STATE_BUCKET/*.tflock"},
 {"Effect":"Allow","Action":"s3:ListBucket","Resource":"arn:aws:s3:::$STATE_BUCKET"},
 {"Effect":"Deny","Action":["ssm:GetParameter","ssm:GetParameters","ssm:GetParametersByPath","kms:Decrypt"],
  "Resource":"*"}]}
EOF
aws iam create-role --role-name terraform-plan \
  --assume-role-policy-document file://plan-trust.json
aws iam attach-role-policy --role-name terraform-plan \
  --policy-arn arn:aws:iam::aws:policy/ReadOnlyAccess
aws iam put-role-policy --role-name terraform-plan \
  --policy-name state-and-no-secrets --policy-document file://plan-policy.json
```

The state bucket statements let a plan read state but write only its `*.tflock` lock file, never the state itself. The deny keeps PR code from reading SecureString
values even though `ReadOnlyAccess` would otherwise allow it. (If a plan later needs to read a non-secret
parameter, loosen the deny for that path in a reviewed change.)

**Role `terraform-apply`**: creates and changes everything, so it trusts only runs on `main` and runs in the
`production` environment.

```sh
cat > apply-trust.json <<EOF
{"Version":"2012-10-17","Statement":[{"Effect":"Allow",
 "Principal":{"Federated":"arn:aws:iam::$ACCOUNT_ID:oidc-provider/token.actions.githubusercontent.com"},
 "Action":"sts:AssumeRoleWithWebIdentity",
 "Condition":{
   "StringEquals":{"token.actions.githubusercontent.com:aud":"sts.amazonaws.com"},
   "StringLike":{"token.actions.githubusercontent.com:sub":[
     "repo:$REPO:ref:refs/heads/main",
     "repo:$REPO:environment:production"]}}}]}
EOF
aws iam create-role --role-name terraform-apply \
  --assume-role-policy-document file://apply-trust.json
aws iam attach-role-policy --role-name terraform-apply \
  --policy-arn arn:aws:iam::aws:policy/AdministratorAccess
```

`AdministratorAccess` is broad on purpose for the first apply: Terraform has to create IAM roles, a VPC, ECS, RDS,
API Gateway and more. It is safe only because of the trust policy above; narrowing it can come later as a
reviewed change in `infra/`.

Print the values you need for step 3 and keep the output:

```sh
echo "AWS_ACCOUNT_ID=$ACCOUNT_ID"
echo "TF_STATE_BUCKET=$STATE_BUCKET"
aws iam get-role --role-name terraform-plan  --query Role.Arn --output text
aws iam get-role --role-name terraform-apply --query Role.Arn --output text
```

### 3. GitHub repository settings

Run these on your own machine with `gh` signed in as the maintainer. Variables are not secrets (account ids and
role ARNs aren't sensitive), so there are no AWS secrets in GitHub at all. The deploy workflows skip themselves
until these exist.

```sh
gh variable set AWS_REGION                --body eu-central-1
gh variable set AWS_ACCOUNT_ID            --body <account id>
gh variable set TF_STATE_BUCKET           --body <state bucket>
gh variable set AWS_ROLE_TERRAFORM_PLAN   --body <terraform-plan role ARN>
gh variable set AWS_ROLE_TERRAFORM_APPLY  --body <terraform-apply role ARN>
```

Then, in the repository settings on GitHub (or with `gh api`):

- **Environment `production`** (Settings → Environments): deployment branches and tags → *Selected branches and
  tags* → add the tag pattern `v*`. No required reviewers ([ADR 0018](docs/adr/0018-releases-by-anyone-with-write-access.md)).
- **Tag ruleset** (Settings → Rules → Rulesets → New tag ruleset): target `v*`, enable *Restrict updates* and
  *Restrict deletions*; leave repository admins as the only bypass.
- **Branch protection on `main`**: require a pull request and a code owner review. This needs `.github/CODEOWNERS`
  (assigning `infra/`, `.github/workflows/` and `docs/adr/` to the maintainer), which comes with the first
  `infra/` change. Admin bypass stays on, because GitHub doesn't let you approve your own PR.

The bot needs nothing AWS-related; it keeps using the token described under [Claude on GitHub](#claude-on-github).

### 4. Secrets in SSM Parameter Store

Values are entered by hand and never committed. Use SecureString under `/mnemozyne/<env>/` (`test` now, `prod`
only when production launches; previews use their own password under `/mnemozyne/preview/`). The deploy
workflows fail when one is missing, so no test or preview ever runs without the password check.

Make a bcrypt hash for Caddy (needs Docker; any machine will do, the password never leaves it):

```sh
docker run --rm caddy:2 caddy hash-password --plaintext '<password>'
```

Then store the password (for testers) and its hash, once per environment:

```sh
aws ssm put-parameter --region eu-central-1 --type SecureString \
  --name /mnemozyne/test/basic-auth-password --value '<password>'
aws ssm put-parameter --region eu-central-1 --type SecureString \
  --name /mnemozyne/test/basic-auth-hash --value '<bcrypt hash>'
```

Repeat with `/mnemozyne/preview/…` and a different password. Run these in CloudShell or with an admin profile: the
`terraform-plan` role can't read them, by design.

The server's own settings (the variables in [Configuration](#configuration-env-vars)) need no secrets on AWS
today: the judge is a local model in Ollama, so there is no `LLM_API_KEY`, and queues, DynamoDB and S3 use task
roles. The RDS password (production only) is generated by Terraform.

### What you don't need

No ECR or Docker Hub credentials (images are pushed through a `build` OIDC role Terraform creates), no SQS,
DynamoDB or S3 keys, no domain or certificate (API Gateway provides the HTTPS URL), no LLM API key.

### Check it

```sh
aws iam get-role --role-name terraform-plan  --query Role.AssumeRolePolicyDocument
aws iam get-role --role-name terraform-apply --query Role.AssumeRolePolicyDocument
gh variable list
aws ssm describe-parameters --region eu-central-1 \
  --parameter-filters Key=Path,Option=Recursive,Values=/mnemozyne
```

## Claude on GitHub

`.github/workflows/` runs Claude on issues and PRs: `mnemozyne-bot.yml` (it answers new issues from the maintainer and comments
that mention the bot), `mnemozyne-bot-pr-upkeep.yml` (keeps Claude's PRs up to date and merges them once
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
