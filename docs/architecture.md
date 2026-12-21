# Architecture

How Mnemozyne is put together and how it runs on AWS. The reasons behind each choice are in the
[ADRs](adr/README.md); this page links to them instead of repeating them. Discussion: [issue #1](https://github.com/katlasik/mnemozyne/issues/1).

**Status (2026-12-21):** `main` still has the single-process server (Whisper in the app, Ollama and Piper next
to it). The AWS parts below come with [#30](https://github.com/katlasik/mnemozyne/pull/30) (`infra/shared`) and
[#27](https://github.com/katlasik/mnemozyne/pull/27) (queues, workers, `envs/test`, build and test workflows).
Not built yet: test running all the time ([0023](adr/0023-test-runs-all-the-time.md)), separate resources for
every environment ([0024](adr/0024-every-environment-has-its-own-resources.md)), public test and previews without
Caddy ([0025](adr/0025-test-and-previews-are-public.md)) and the frontend on CloudFront
([0026](adr/0026-frontend-through-cloudfront.md)). Previews, the release workflow and production don't exist yet.

## What the app does

A voice quiz in Polish. The browser reads 40 questions aloud and gives the player 3 seconds to answer out loud.
The server transcribes the answer, a language model judges it, and wrong answers are listed at the end with the
correct-answer sentence.

Four engines do the work:

| Engine | Job | Where it runs |
|---|---|---|
| **Piper** | Text to speech: reads questions and explanations | HTTP service ([`piper/`](../piper/Dockerfile)) |
| **Whisper** (whisper.cpp) | Speech to text: the player's answer | In the server, or a worker behind a queue |
| **LLM** (Ollama) | Judges answers, rewrites lines for speech, writes the correct-answer sentence | Ollama, or a worker behind a queue |
| **Postgres** | Questions and their edits in `/admin` | Container, or RDS in production |

The app itself never parses or rewrites natural-language text; every such step is an LLM call
([0002](adr/0002-llm-does-all-text-processing.md)).

## One codebase, several deployments

Game code reaches the engines only through traits, and configuration picks the implementations
([0006](adr/0006-external-services-behind-traits.md)):

| Trait | Self-hosted / local | AWS |
|---|---|---|
| `SpeechToText` | Whisper in the process | `QueuedWhisper`: job on SQS, a Whisper worker answers |
| `Judge` | `HttpLlm` (Ollama or an OpenAI-compatible API) | `QueuedJudge`: job on SQS, a judge worker answers |
| `JobQueue` | in memory (tests) | `SqsQueue` |
| `TextCache` | in memory | DynamoDB ([0015](adr/0015-cached-llm-text-in-dynamodb.md)) |
| `Inbox` (dev-bar reports) | a local folder | none: the dev bar exists only in local development |

The AWS implementations sit behind the `aws` Cargo feature. The workers are the same `mnemozyne` binary
(`mnemozyne worker whisper|judge`) calling the same in-process implementations, so AWS runs the code that runs
locally.

```mermaid
flowchart LR
  subgraph local["Local / self-hosted"]
    B1[Browser] --> S1["mnemozyne<br/>(Whisper inside)"]
    S1 --> O1[Ollama]
    S1 --> P1[Piper]
    S1 --> D1[(Postgres)]
  end
```

Locally, Postgres and Piper run in `docker-compose.yml`; Ollama and the server run natively so they can use the
GPU (README, "Setup").

## On AWS

Everything is in `eu-north-1` ([0021](adr/0021-region-is-eu-north-1.md)) on ECS Fargate (ARM, Graviton). Only the
app task runs all the time; Whisper and the judge scale between 0 and N tasks on their queues
([0003](adr/0003-ecs-fargate-scale-to-zero.md), [0004](adr/0004-whisper-and-judge-requests-over-sqs.md)).

Every environment (test, production, each PR preview) is a full copy of the diagram below: its own ECS cluster,
Cloud Map namespace, API, queues, workers and storage. Test and production each have their own VPC; all previews
share one. Only the ECR repositories and the GitHub roles are shared across environments
([0024](adr/0024-every-environment-has-its-own-resources.md)).

```mermaid
flowchart LR
  B[Browser] -- HTTPS --> CF["CloudFront<br/>test, production"]
  CF -- "static files" --> FS[(S3<br/>frontend)]
  CF -- "/api/*" --> G["API Gateway<br/>HTTP API"]
  B -. "previews: directly" .-> G
  G -- VPC link + Cloud Map --> A

  subgraph app["App task (1, always on)"]
    A["app :3000"] --> P["piper :5005"]
    A --> DB[("postgres<br/>sidecar, test/previews")]
  end

  A -- jobs --> QW[[whisper-jobs]]
  A -- jobs --> QJ[[judge-jobs]]
  QW --> W["Whisper worker<br/>0..N tasks"]
  QJ --> J["judge worker<br/>Ollama + model, 0..N"]
  W -- reply --> R[[replies]]
  J -- reply --> R
  R --> A

  A --> T[(DynamoDB<br/>text cache)]
  A --> S3[(S3<br/>seed questions)]
```

### Entry point

In test and production the browser talks to **CloudFront** ([0026](adr/0026-frontend-through-cloudfront.md)):

- Static files come from the environment's private S3 bucket. Hashed files under `/assets/` are cached for a year;
  `index.html` is revalidated on every load. A CloudFront Function sends client-side routes such as `/admin` to
  `/index.html`.
- `/api/*` goes, uncached, to the environment's API Gateway. The browser sees one origin, so there is no CORS.

Behind it: API Gateway HTTP API → VPC link → Cloud Map → app task ([0011](adr/0011-https-entry-point.md)). No load
balancer, so nothing costs money while idle. Requests must finish within 30 s, which is why the warm-up endpoint
answers "starting" and the browser asks again instead of waiting for a cold worker.

Previews have no CloudFront: the browser uses the API Gateway URL, and the app serves the frontend as well, as it
does in self-hosted builds.

There is no password anywhere: test and previews are public, and production isn't launched until the app has
accounts ([0025](adr/0025-test-and-previews-are-public.md), [0019](adr/0019-password-for-test-and-previews-prod-waits-for-accounts.md)).
The API's throttling (20 requests/s, bursts of 40) and the maximum number of worker tasks limit what the public can
cost.

### The app task

One task with these containers, sharing `localhost`:

| Container | Image | Job |
|---|---|---|
| `seed` | AWS CLI | Copies `questions.jsonl` from S3, then exits; the app waits for it |
| `db` | Postgres | Throwaway database, seeded from `questions.jsonl` on start ([0017](adr/0017-test-database-is-throwaway.md)); production uses RDS instead ([0010](adr/0010-production-database.md)) |
| `piper` | `mnemozyne/piper` | Text to speech with the Polish voice baked in |
| `app` | `mnemozyne/app` | The server; also serves the built frontend in previews |

### Workers and queues

Whisper and the judge need most of the CPU, so they run only when there's work
([0004](adr/0004-whisper-and-judge-requests-over-sqs.md)):

- The app puts a job on its environment's `whisper-jobs` or `judge-jobs` and waits for the reply with the same job id on `replies`.
  Audio travels inline in the message, as 16-bit PCM in base64 ([0005](adr/0005-audio-inline-in-messages.md)).
- CloudWatch alarms scale a worker service from 0 when jobs wait and back to 0 after 15 minutes without jobs. No
  app code starts or stops tasks.
- When a game opens, the app sends a warm-up job, so the cold start overlaps the first question.
- Failed jobs go to a dead-letter queue after 3 tries.
- Models are baked into the images, so a cold start is only an image pull: Whisper `large-v3-turbo` (q5) on
  4 vCPU / 8 GB ([0012](adr/0012-whisper-model-and-size.md)), and an Ollama model in the judge image
  ([0008](adr/0008-judge-with-local-model.md)); the judge model is still to be chosen.

### Data

| Store | What | Lifetime |
|---|---|---|
| Postgres sidecar (test, previews) | Questions, `/admin` edits | Until the task stops or is redeployed |
| RDS (production) | Same | Lasting, snapshot before each release |
| DynamoDB, per environment | LLM text that doesn't depend on the player (spoken form of a line, correct-answer sentence), keyed by a hash of model and prompt | Lasting |
| S3, per environment | `seed/questions.jsonl` | Lasting |
| S3 frontend bucket (test, production) | The built frontend, served by CloudFront | Replaced on deploy; old assets kept for a while |

### Images

Built on every push to `main` by `Build images`, for `linux/arm64`, and pushed to ECR as `mnemozyne/<image>`
tagged with the commit sha (`pr-<n>-<sha>` for previews). Tags are immutable.

| Image | Built from | Runs as |
|---|---|---|
| `app` | [`Dockerfile`](../Dockerfile), target `app` | The app task |
| `whisper` | `Dockerfile`, target `whisper` | Whisper worker, model baked in |
| `judge` | `Dockerfile`, target `judge` | Ollama + judge worker, model baked in (built once `JUDGE_MODEL` is set) |
| `piper` | [`piper/`](../piper/Dockerfile) | Sidecar in the app task |

The frontend is also built on its own, once per commit, for test and production. The merge to `main` uploads it to
test's S3 bucket and the release workflow to production's, `index.html` last, and each invalidates `/index.html` in
its CloudFront distribution ([0026](adr/0026-frontend-through-cloudfront.md)).

### Network

A VPC for test, one for production and one shared by all previews, each with two public subnets (`eu-north-1a`,
`eu-north-1b`). Tasks get public IPs so they reach AWS services without a NAT gateway; security groups allow
inbound traffic only from the environment's VPC link, and workers allow none. S3 and DynamoDB traffic goes through
free gateway endpoints. Previews in the shared VPC are kept apart by their security groups. The number of previews
at a time is limited by the VPC link quota (10 per region by default).

## Infrastructure as code

Terraform in [`infra/`](../infra/), applied only by GitHub Actions with OIDC; nobody runs it from a laptop
([0016](adr/0016-infrastructure-changes-through-github-actions.md), [0020](adr/0020-terraform-actions-from-dflook.md)).

| Root | Holds | Applied |
|---|---|---|
| `infra/shared` | ECR repositories, `github-build` and `github-test` roles | On merge to `main` |
| `infra/envs/test` | `modules/app_env` with `name = "test"`: VPC, cluster, namespace, API, CloudFront and its bucket, queues, workers, app service, DynamoDB, S3 | On merge to `main` |
| `infra/envs/prod` | The same module for production, plus RDS | By the release workflow ([0018](adr/0018-releases-by-anyone-with-write-access.md)) |
| `infra/envs/preview` | The VPC shared by all previews | On merge to `main` |
| Preview `pr-<n>` | `modules/app_env` in the preview VPC, with its own state per PR | Created and destroyed by the preview workflow, from `main`'s code only |

Environment roots find the ECR repositories by name, not by reading `shared`'s state. A pull request that touches `infra/` gets a plan comment per root.

The `terraform-plan` and `terraform-apply` roles, the OIDC provider and the state bucket are created once by
[`scripts/bootstrap-aws.sh`](../scripts/bootstrap-aws.sh) (README, "AWS setup").

## Environments and release cycle

```mermaid
flowchart LR
  PR["Pull request"] -- "/preview comment" --> PV["Preview<br/>pr-N-sha, 30 min"]
  PR -- merge --> M["main"]
  M -- "build images + frontend,<br/>deploy, upload frontend" --> T["Test<br/>always on"]
  M -- "v* tag (admins):<br/>deploy, upload frontend" --> PROD["Production"]
```

| Environment | Started by | Runs | Data |
|---|---|---|---|
| **Preview** | `/preview` comment on a PR, from someone with write access | Public. An environment of its own (`pr-<n>`) in the shared preview VPC, with `pr-<n>-<sha>` images, the app on Fargate Spot and serving the frontend, no CloudFront; removed 30 min after ready or when the PR closes ([0013](adr/0013-environments-and-timers.md), [0024](adr/0024-every-environment-has-its-own-resources.md)) | Throwaway |
| **Test** | Every merge to `main` that builds images | Public. App at 1 task all the time; workers scale to 0; frontend on CloudFront ([0023](adr/0023-test-runs-all-the-time.md), [0025](adr/0025-test-and-previews-are-public.md)) | Throwaway, reset on each deploy |
| **Production** | A `v*` tag, which only admins can create ([0022](adr/0022-release-tags-created-by-admins-only.md)) | RDS snapshot → `terraform apply` for `envs/prod` → deploy services → upload frontend to S3 and invalidate CloudFront → smoke check ([0018](adr/0018-releases-by-anyone-with-write-access.md), [0026](adr/0026-frontend-through-cloudfront.md)) | RDS |

GitHub signs in to AWS with a role per job: `terraform-plan` on pull requests, `terraform-apply` on `main` and in
the `production` environment, `github-build` to push images and `github-test` to deploy test. Each trusts only runs
on `main` (or its environment); fork PRs get no AWS access.

## Open questions

- **More than one app task per environment**: the tasks would share the `replies` queue, and each deletes every
  reply it reads, also replies meant for the other task. Needs a reply queue per task (or another reply channel)
  before the app can scale out.
- **Judge model**: not chosen yet ([0008](adr/0008-judge-with-local-model.md)); the judge image isn't built until it is.
- **Accounts**: production waits for them, and they need their own ADR ([0019](adr/0019-password-for-test-and-previews-prod-waits-for-accounts.md)).
  Until then `/admin` is open in test and previews ([0025](adr/0025-test-and-previews-are-public.md)).
- **Custom domain**: needs an ACM certificate in `us-east-1` for CloudFront; check that the account's region lock
  allows it ([0026](adr/0026-frontend-through-cloudfront.md), [0021](adr/0021-region-is-eu-north-1.md)).
- **Whisper worker size**: measure answer times after launch and drop to 2 vCPU if fast enough ([0012](adr/0012-whisper-model-and-size.md)).
- **Costs**: the estimates in the ADRs are for `eu-central-1` and must be rechecked for `eu-north-1` ([0021](adr/0021-region-is-eu-north-1.md)).
