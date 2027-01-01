# Architecture

How Mnemozyne is put together and how it runs on AWS. The reasons behind each choice are in the
[ADRs](adr/README.md); this page links to them instead of repeating them.

**Status (2026-12-21):** nothing is deployed yet. `main` has the app running on one machine and the Terraform
skeleton; the AWS parts below are built in [#35](https://github.com/katlasik/mnemozyne/issues/35). Test is the only
environment ([0009](adr/0009-test-environment.md)).

## What the app does

A voice quiz in Polish. The browser reads the questions of a game aloud (10, 20 or 30, or a custom count and tags) and gives the player 3
seconds to answer out loud. The
server transcribes the answer, a language model judges it, and wrong answers are listed at the end with the
correct-answer sentence.
A logged-in player can choose a practice round: 75% of its questions come from those they last answered wrong, the
rest are random ([0048](adr/0048-practice-round-from-the-players-mistakes.md)).
Several players at one computer can play a buzzer game: the first to press their key after the question is read
answers, each player has 3 chances, and once a player has 3 right answers a right answer lets them choose who answers
next; nothing of it is saved ([0051](adr/0051-multiplayer-buzzer-game-on-one-computer.md)). The buzzer keys don't
touch: `A` `D` `G` `J` `L`, then `1` `3` `5` `7` `9` ([0053](adr/0053-buzzer-keys-that-dont-touch.md)). The chooser
says who answers next (a name, a number, "siebie", "przeciwnik"); `/api/choose` transcribes it and the language model
tells which player it names. The host says how to choose only after 10 s without a choice
([0054](adr/0054-buzzers-until-three-right-and-the-choice-spoken.md)), except when choosing starts after a question
won on the buzzers: then the rule is explained right away, and so is the way back to the buzzers after a chosen
player's wrong answer ([0055](adr/0055-each-switch-explained.md)). Whisper's hint holds the names, the players'
numbers and the fixed words of a choice, the screen shows what was heard, and the recording starts only after the
game's own sound has ended ([0057](adr/0057-spoken-choices-heard-reliably.md)). Before the first question the host reads the rules aloud in
the same rules popup as the single-player game, prepared from the setup screen
([0058](adr/0058-multiplayer-rules-read-at-the-start.md)).

| Part | Job |
|---|---|
| **Frontend** (React) | The game, the `/questions` page and the `/ranking` of the easiest and hardest questions by all players' answers ([0047](adr/0047-question-ranking-by-all-players-answers.md)); plays speech, records answers |
| **Server** | The API: questions, speech, answers; sends work to the engines below |
| **Piper** | Text to speech, with a Polish voice |
| **Whisper** | Speech to text for the player's answer, with the `small` model ([0006](adr/0006-whisper-on-the-server.md), [0028](adr/0028-whisper-small-model.md)) |
| **LLM** (Ollama) | Judges answers, rewrites lines for speech, writes the correct-answer sentence ([0002](adr/0002-llm-does-all-text-processing.md), [0007](adr/0007-judge-with-local-model.md)) |
| **Postgres** | The questions, added and edited on `/questions`; players (name, e-mail) and their games; players' reports about questions ([0016](adr/0016-question-reports-in-postgres.md)) |
| **Accounts** | Sign-up, passwords, e-mail confirmation, password reset and login with Google: Amazon Cognito on AWS, in memory on one machine ([0035](adr/0035-accounts-in-cognito.md)) |

The same code runs on one machine and on AWS; configuration chooses whether Whisper and the LLM run in or next to the
server, or behind queues ([0005](adr/0005-external-services-behind-traits.md)).

## On one machine (development)

```mermaid
flowchart LR
  B[Browser] --> S["Server<br/>(Whisper inside)<br/>serves the frontend"]
  S --> O[Ollama]
  S --> P[Piper]
  S --> D[(Postgres)]
```

Postgres and Piper run in `docker-compose.yml`; Ollama and the server run natively so they can use the GPU. The
server serves the built frontend, or the Vite dev server runs next to it with hot reload (README).

## As a desktop app (planned)

```mermaid
flowchart LR
  W["Window (Tauri webview)"] --> S["Server in the app process<br/>Whisper, llama.cpp, Piper inside<br/>serves the embedded frontend"]
  S --> D[("Embedded Postgres<br/>in the data directory")]
```

Being built in [#76](https://github.com/katlasik/mnemozyne/issues/76): one download for macOS arm64 or Linux x86_64,
nothing else to install. A Tauri window loads the server, which runs in the same process on `127.0.0.1`. The LLM runs
on llama.cpp and Piper on onnxruntime inside it, Postgres is embedded, the models are downloaded on first start, and
one local player plays without an account ([0024](adr/0024-standalone-desktop-build.md)).

## On AWS: the test environment

Everything is in `eu-north-1` on ECS Fargate (ARM) ([0003](adr/0003-ecs-fargate-in-eu-north-1.md)), on Fargate Spot
([0014](adr/0014-fargate-spot.md)). The app task, Piper and one Whisper task run all the time
([0020](adr/0020-workers-always-on.md)). The judge runs only while jobs come. Everything fits in the account's Fargate
Spot quota of 30 vCPU: 26 while a game runs, so Whisper and the judge run one task each at most, and their deploys
stop the old task before they start the new one ([0038](adr/0038-judge-on-an-on-demand-16-vcpu-fargate-task.md)).

```mermaid
flowchart LR
  B[Browser] -- HTTPS --> CF[CloudFront]
  CF -- "static files" --> FS[(S3<br/>frontend)]
  CF -- "/api/*" --> G["API Gateway<br/>HTTP API"]
  G -- "VPC link + Cloud Map" --> A

  A["app task<br/>1, always on"] -- "HTTP, Cloud Map" --> P["piper<br/>1, always on"]
  A -- "SQL, TLS" --> DB[(RDS<br/>PostgreSQL)]

  A -- jobs --> QW[[whisper-jobs]]
  A -- jobs --> QJ[[judge-jobs]]
  QW --> W["Whisper worker<br/>1"]
  QJ --> J["judge worker<br/>Ollama + Bielik, 0..1"]
  W --> R[["reply queue<br/>(one per app task)"]]
  J --> R
  R --> A
  L["cleanup Lambda<br/>every 15 min"] -. "deletes queues of<br/>tasks that are gone" .-> R

  A --> T[(DynamoDB<br/>text cache)]
```

### Components

| Component | What it does | ADR |
|---|---|---|
| **CloudFront** | The public HTTPS entry point. Serves the frontend from S3; passes `/api/*` to API Gateway, uncached | [0011](adr/0011-entry-point-and-frontend.md) |
| **S3 frontend bucket** | The built frontend; private, read only by CloudFront | [0011](adr/0011-entry-point-and-frontend.md) |
| **API Gateway (HTTP API)** | Throttles requests (20/s, bursts of 40) and forwards them through a **VPC link** to the address **Cloud Map** holds for the app task | [0011](adr/0011-entry-point-and-frontend.md) |
| **App task** | One Fargate Spot task, always on: the API, reached by Cloud Map | [0009](adr/0009-test-environment.md) |
| **Piper** | ECS service, one Fargate Spot task of 1 vCPU / 2 GB, always on: text to speech, reached by the app over HTTP at the address Cloud Map holds for it (`PIPER_URL`); only the app task may connect | [0031](adr/0031-piper-in-its-own-service.md) |
| **RDS PostgreSQL** | The questions, accounts, games and reports; `db.t4g.micro`, not public, reachable only from the app task; password managed by RDS in Secrets Manager and rotated every 7 days; 1 day of backups, the free plan's limit | [0010](adr/0010-test-database-on-rds.md), [0019](adr/0019-one-day-of-rds-backups.md), [0034](adr/0034-app-restarts-after-database-password-rotation.md) |
| **Restart Lambda** | A short Python function. When the database password has rotated (EventBridge rule on `RotationSucceeded`), forces a new deployment of the app service, since the running task still holds the old password | [0034](adr/0034-app-restarts-after-database-password-rotation.md) |
| **SQS job queues** | `whisper-jobs` and `judge-jobs` carry work to the workers; a dead-letter queue holds jobs that failed 3 times | [0004](adr/0004-whisper-and-judge-requests-over-sqs.md) |
| **SQS reply queues** | One per app task, created by the task when it starts and deleted on a clean shutdown; every job names the queue its reply goes to | [0004](adr/0004-whisper-and-judge-requests-over-sqs.md) |
| **Cleanup Lambda** | A short Python function. Every 15 minutes (EventBridge Scheduler), deletes reply queues whose task is gone (killed tasks can't delete their own) | [0004](adr/0004-whisper-and-judge-requests-over-sqs.md) |
| **Whisper worker** | ECS service, one Fargate Spot task of 8 vCPU / 16 GB, always running (one at most, within the Spot vCPU quota), Whisper `small` in the image on a thread per vCPU | [0006](adr/0006-whisper-on-the-server.md), [0020](adr/0020-workers-always-on.md), [0028](adr/0028-whisper-small-model.md), [0032](adr/0032-whisper-worker-on-8-vcpu.md) |
| **Judge worker** | ECS service, 0..1 Fargate Spot tasks of 16 vCPU / 32 GB, Ollama on a thread per vCPU (set by `OLLAMA_NUM_THREAD`: on its own it counts the host's CPUs); a waiting job (the game's warm-up) starts it through the alarm and it stops after 15 minutes without a judge job. Ollama, Bielik 4.5B (the local default) and the worker in one container, model in the image; 2 jobs at once plus one background job, and 4 llama.cpp slots; the judge prompt is read again after any other job that isn't a background job, and after the summary's explanations, so it keeps its own; it logs its CPU and the ggml CPU backend it loads at start, since the warm-up took ~1 or ~3 minutes depending on the Graviton host Fargate picks; as an experiment, the image keeps only ggml's NEON backends, so Graviton 3 and 4 run the same one as Graviton 2. Verdicts, correct-answer sentences, the questions page's suggestions, the spoken texts prepared before the game and the summary's explanations of wrong answers | [0007](adr/0007-judge-with-local-model.md), [0017](adr/0017-judge-model-bielik-in-the-image.md), [0026](adr/0026-judge-worker-answers-two-jobs-at-once.md), [0037](adr/0037-game-waits-for-the-judge.md), [0038](adr/0038-judge-on-an-on-demand-16-vcpu-fargate-task.md), [0041](adr/0041-judge-worker-runs-one-background-job-at-a-time.md), [0043](adr/0043-judge-keeps-three-slots-slow-prefill-came-with-the-host.md), [0044](adr/0044-judge-runs-ggml-neon-backend-on-every-graviton.md), [0049](adr/0049-llm-explains-wrong-answers-after-the-game.md) |
| **CloudWatch alarms** | Add a worker task when jobs wait, back to the worker's minimum (1, the judge 0) after 15 minutes without jobs | [0004](adr/0004-whisper-and-judge-requests-over-sqs.md), [0020](adr/0020-workers-always-on.md), [0038](adr/0038-judge-on-an-on-demand-16-vcpu-fargate-task.md) |
| **CloudWatch logs and dashboard** | A log group each for the app task, Piper, Whisper and the judge; JSON lines with a request id that follows an answer through the app and both workers, and stage times as metrics (embedded metric format) on a dashboard | [0027](adr/0027-structured-logging-and-request-tracing.md) |
| **Cognito user pool** | The accounts: e-mail and password, or Google. Mails the confirmation and reset codes (in Polish) and runs the Google login; the app calls its API and keeps its own login cookie | [0035](adr/0035-accounts-in-cognito.md) |
| **DynamoDB** | Cache of LLM text that doesn't depend on the player; survives deploys | [0008](adr/0008-cached-llm-text-in-dynamodb.md) |
| **ECR** | The images, tagged with the commit sha; shared root `infra/shared` | [0003](adr/0003-ecs-fargate-in-eu-north-1.md) |

### What happens in a game

1. **Loading the page**: CloudFront serves `index.html` and the hashed assets from S3 (assets from its cache after the
   first visit). The start screen picks the next round right away, so its spoken texts are prepared while the
   player chooses a game. It also sends the game's fixed lines (the rules of each quick game, "could not judge") to
   `/api/speech/prepare`, which queues the spoken form of those not in the cache yet; each client may queue 32 new
   ones in 10 minutes ([0052](adr/0052-rules-read-aloud-fixed-lines-prepared-from-the-start-screen.md)).
2. **Opening a game**: the app sends a warm-up job to both queues, so cold workers start while the player reads the
   first question. The browser asks again until the app says the workers are ready; API Gateway ends requests after
   30 s, so nothing waits longer than that. Picking the round also queues its spoken texts: a background task in the
   app has the judge worker write them one at a time, never while a verdict waits, and stores them in the DynamoDB
   cache ([0022](adr/0022-speech-text-prepared-before-the-game.md), [0038](adr/0038-judge-on-an-on-demand-16-vcpu-fargate-task.md)).
   It prepares them question by question, the
   newest round first ([0023](adr/0023-game-starts-when-its-first-questions-are-prepared.md)), and the game starts
   once its first question is prepared ([0025](adr/0025-game-starts-when-its-first-question-is-prepared.md))
   and a judge worker has answered its warm-up, which after a pause means waiting for the judge's task to start
   ([0037](adr/0037-game-waits-for-the-judge.md), [0038](adr/0038-judge-on-an-on-demand-16-vcpu-fargate-task.md)).
   Usually they are in the cache already: saving a question on the questions page queues its texts, and a backfill
   behind everything else prepares every question's texts missing from the cache, once when the app starts with a new
   model or prompts (a question the LLM can't prepare doesn't make the next start backfill again), after an import,
   and on `POST /api/admin/questions/prepare` ([0039](adr/0039-texts-prepared-when-a-question-is-saved.md),
   [0040](adr/0040-backfill-marker-written-when-every-question-was-tried.md)).
3. **The rules**: the host reads them aloud while their card is shown, and the card closes when the reading ends,
   or after 5 s when it can't be played; "Zaczynamy" cuts it short. The first questions are synthesized meanwhile
   ([0052](adr/0052-rules-read-aloud-fixed-lines-prepared-from-the-start-screen.md)).
4. **Reading a question**: the app gets the line's spoken form from the DynamoDB cache and has the Piper service turn it into
   audio. A question may carry pronunciation hints (`Carmen /Karmen/`): the app puts each hint in place of its word
   before the speech rewrite and again before Piper, and the screen shows the question without them
   ([0046](adr/0046-pronunciation-hints-in-the-question-text.md),
   [0056](adr/0056-hints-substituted-by-the-backend-before-speech.md)). It never
   waits for an LLM worker: a line that isn't prepared yet is spoken as written, and its spoken form is queued for the
   next time.
5. **Answering**: the browser sends the recording. The app puts it on `whisper-jobs` (inline,
   [0004](adr/0004-whisper-and-judge-requests-over-sqs.md)), then the transcript on `judge-jobs`, and waits for each
   reply on its own reply queue. For a wrong answer it also gets the correct-answer sentence (cached like the spoken lines).
   Both have to arrive within 27 s of the request, before API Gateway's 30 s. Without a verdict the app answers 503.
   Without the sentence, the player gets the verdict and the correct answer alone.
   The judge worker answers 2 jobs at once, so a verdict never waits behind another job in progress
   ([0026](adr/0026-judge-worker-answers-two-jobs-at-once.md)). The jobs the app prepares in the background run one
   at a time next to those 2, so they never take the llama.cpp slot holding the judge prompt
   ([0041](adr/0041-judge-worker-runs-one-background-job-at-a-time.md)). After a correct-answer sentence or a
   questions page suggestion the worker reads the judge prompt again, so it keeps its slot among the 4
   ([0043](adr/0043-judge-keeps-three-slots-slow-prefill-came-with-the-host.md),
   [0049](adr/0049-llm-explains-wrong-answers-after-the-game.md)).
6. **The summary**: when the game ends, the browser sends the wrong answers (question and transcript) to
   `/api/explanations`, which never waits for the LLM. It returns the explanations already in the DynamoDB cache and
   queues the others as background jobs, behind the texts already waiting and ahead of a backfill. Each one says why
   the answer is wrong and names a Polish Wikipedia article. The summary shows the correct-answer sentence at once,
   asks again every 5 s for up to 5 minutes, and replaces each sentence when its explanation arrives. The article
   is linked as a search on pl.wikipedia.org, never as a URL the model wrote. For a logged-in player, each
   explanation found is also saved to the answer in `game_answers`, so the history shows it
   ([0049](adr/0049-llm-explains-wrong-answers-after-the-game.md)). The endpoint needs no login, so each client (the
   IP address CloudFront saw) may queue at most 40 new explanations in 10 minutes; past that it gets only the cached
   ones ([0050](adr/0050-explain-jobs-limited-per-client.md)).

### Logs and metrics (being built, #85)

The app and the workers log through `tracing`, one JSON object per line on test (`LOG_FORMAT=json`) and readable text
elsewhere. Each `/api/answer`, `/api/judge`, `/api/choose` and `/api/tts` request gets an id that the app logs on every
line about it and sends along in its SQS jobs, so the workers log it too. Every answer ends with one summary line
(question, stage times, result, also on a missed deadline or an error), every spoken choice with one too (stage times,
result, the chosen player; [0057](adr/0057-spoken-choices-heard-reliably.md)), and every worker job with one line (kind, slot,
queue wait, run time, Ollama's token counts). Transcripts stay out of the logs. The same lines carry CloudWatch's
embedded metric format, so a dashboard shows verdict and transcription times, queue waits, deadline misses and errors
without extra calls from the app ([0027](adr/0027-structured-logging-and-request-tracing.md)).

### Network

The test VPC has two public subnets (`eu-north-1a`, `eu-north-1b`). Tasks get public IPs so they reach ECR, SQS and
the other AWS services without a NAT gateway. Security groups let in only the VPC link, on the app's port; workers
accept no inbound traffic. The database is not publicly accessible and accepts connections only from the app task.
S3 and DynamoDB traffic goes through free gateway endpoints ([0009](adr/0009-test-environment.md)).

### Access

Test is public, with no password. The API's throttling and the maximum number of worker tasks (2 per worker by
default) cap what it can cost. Anyone can play and browse the questions on `/questions`; adding, editing or deleting
them needs a login, and anyone can register with an e-mail address (confirmed with a code mailed by Cognito) or log
in with Google ([0035](adr/0035-accounts-in-cognito.md)). The app task has no `JWT_SECRET`, so logins end on every deploy and Spot
replacement, and it sets `COOKIE_SECURE=true` ([0018](adr/0018-accounts-on-test.md)).

### Questions

The app starts with no questions; they are added by hand on `/questions` (logged in with any account) and kept in RDS, so they survive deploys
([0010](adr/0010-test-database-on-rds.md)).

## Build and deploy

Frontend and backend are built separately ([0011](adr/0011-entry-point-and-frontend.md)).

| Output | Built from | Goes to |
|---|---|---|
| `app` image | `Dockerfile`, backend only | The app container |
| `whisper` image | `Dockerfile`, with the Whisper model | The Whisper worker |
| `judge` image | `Dockerfile`, Ollama, Bielik 4.5B and the worker ([0017](adr/0017-judge-model-bielik-in-the-image.md)) | The judge worker |
| `piper` image | `piper/` | The Piper container |
| Frontend | `frontend/`, `npm run build` | The S3 frontend bucket |

Images are built for `linux/arm64` and tagged with the commit sha. `.github/workflows/build.yml` builds each on
GitHub's ARM runners and pushes them to ECR on every merge to `main`, and on demand.

```mermaid
flowchart LR
  M[merge to main] --> TF["terraform apply<br/>shared, envs/test"]
  M --> BI[build images] --> DS[deploy test services]
  M --> BF[build frontend] --> UF["upload to S3<br/>(index.html last),<br/>invalidate /index.html"]
```

Every merge to `main` deploys test ([0009](adr/0009-test-environment.md)). The app applies database migrations when
it starts; the questions in RDS are kept. A service whose images have the same digests as the ones it runs keeps
running: images are built with fixed file times, so a commit that doesn't change the backend doesn't restart the
judge worker, which reads its prompts for several minutes after a start.

After every deploy and on demand, never on a schedule (every run starts the judge), `smoke.yml` runs
`scripts/smoke.sh` against test: status, questions, a text verdict, speech and a spoken answer, each within a time
limit. A failure doesn't fail the deploy; it keeps one issue labelled `smoke` open until the next green run
([0029](adr/0029-smoke-test-in-github-actions.md), [0045](adr/0045-smoke-test-only-after-deploys-and-on-demand.md)).

## Infrastructure as code

Terraform in `infra/`, applied only by GitHub Actions with OIDC ([0012](adr/0012-infrastructure-through-github-actions.md)):

| Root | Holds |
|---|---|
| `infra/shared` | ECR repositories; the `github-build`, `github-test` and `github-bot-read` roles |
| `infra/envs/test` | Everything else in the diagram above |

Pull requests that touch `infra/` get a plan comment per root; a merge to `main` applies them if the plan is still the
reviewed one. An apply that fails because another apply changed the state meanwhile is redone by running `Terraform` by
hand on `main`: it applies the current plan without review and then starts `Deploy test`
([0033](adr/0033-manual-terraform-apply-without-reviewed-plan.md)). Every Monday (and on
demand) `drift-check.yml` plans both roots as `terraform-plan` and keeps one issue labelled `drift` open while AWS
differs from the code, listing the resources that differ ([0015](adr/0015-drift-check-with-the-plan-role.md)). The
state bucket, the OIDC provider and the `terraform-plan` and `terraform-apply` roles are made once by
`scripts/bootstrap-aws.sh` (README, "AWS setup").

The bot's runs on `main` sign in as `github-bot-read` through the GitHub environment `bot-aws-read`, so it can read
test's logs, ECS services, queues and alarms while debugging, and change nothing
([0021](adr/0021-bot-reads-test-logs.md)).

## Open questions

- **Desktop model size**: Bielik Q4_K_M or Q8, after measuring how long a game takes to start on a laptop CPU
  ([0024](adr/0024-standalone-desktop-build.md)).
- **Judge on 16 vCPU**: measure verdict times and cold starts of the on-demand Fargate judge ([0038](adr/0038-judge-on-an-on-demand-16-vcpu-fargate-task.md)).
- **Logins across restarts**: a persistent `JWT_SECRET` in Secrets Manager, and who may edit questions
  ([0018](adr/0018-accounts-on-test.md)).
- **More than one app task**: possible since each task has its own reply queue
  ([0004](adr/0004-whisper-and-judge-requests-over-sqs.md)); test runs one, and scaling the app is a separate choice.
- **Whisper worker size**: 8 vCPU since [0032](adr/0032-whisper-worker-on-8-vcpu.md); compare the `transcribe` times
  with the ~8.5 s on 4 vCPU and go back if they aren't clearly better.
- **Costs**: the estimates in the ADRs are not checked for `eu-north-1`.
- **Custom domain**: needs an ACM certificate in `us-east-1`; check that the account's region lock allows it
  ([0011](adr/0011-entry-point-and-frontend.md)).
