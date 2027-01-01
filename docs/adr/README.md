# Architecture decision records

Numbered records of how Mnemozyne is built and why ([0001](0001-record-architecture-decisions.md)). The system as a
whole is described in [`docs/architecture.md`](../architecture.md). Discussion happens in GitHub issues; each record
links to its issue. **Proposed** records list the options for an open question and become **Accepted** once it is
answered. New records start from [template.md](template.md).

The records were compressed and renumbered once, on 2026-12-21, before anything was deployed; the earlier set is in
the git history.

| # | Decision | Status |
|---|---|---|
| [0001](0001-record-architecture-decisions.md) | Record architecture decisions | Accepted |
| [0002](0002-llm-does-all-text-processing.md) | The LLM does all natural-language text processing | Accepted (amended by [0046](0046-pronunciation-hints-in-the-question-text.md), [0056](0056-hints-substituted-by-the-backend-before-speech.md)) |
| [0003](0003-ecs-fargate-in-eu-north-1.md) | Run on ECS Fargate (ARM) in eu-north-1, with Whisper and the judge scaling to zero | Accepted |
| [0004](0004-whisper-and-judge-requests-over-sqs.md) | Send Whisper and judge requests over SQS, with the audio inline and a reply queue per app task | Accepted (amended by [0020](0020-workers-always-on.md)) |
| [0005](0005-external-services-behind-traits.md) | Reach speech-to-text, the LLM and the AWS services through traits | Accepted (amended by [0016](0016-question-reports-in-postgres.md), [0024](0024-standalone-desktop-build.md), [0035](0035-accounts-in-cognito.md)) |
| [0006](0006-whisper-on-the-server.md) | Run Whisper on the server: large-v3-turbo on a 4 vCPU worker | Accepted (amended by [0028](0028-whisper-small-model.md)) |
| [0007](0007-judge-with-local-model.md) | Judge answers with a small local model in Ollama | Accepted (amended by [0017](0017-judge-model-bielik-in-the-image.md)) |
| [0008](0008-cached-llm-text-in-dynamodb.md) | Cache LLM-generated text in DynamoDB | Accepted |
| [0009](0009-test-environment.md) | One environment, test: always on, deployed on every merge | Accepted (amended by [0014](0014-fargate-spot.md), [0017](0017-judge-model-bielik-in-the-image.md), [0031](0031-piper-in-its-own-service.md)) |
| [0010](0010-test-database-on-rds.md) | Test's database is RDS PostgreSQL; the app starts with no questions | Accepted (amended by [0019](0019-one-day-of-rds-backups.md)) |
| [0011](0011-entry-point-and-frontend.md) | Entry point: CloudFront for the frontend, API Gateway for the API; no password | Accepted (amended by [0018](0018-accounts-on-test.md)) |
| [0012](0012-infrastructure-through-github-actions.md) | Change infrastructure only through GitHub Actions, with code-owner review | Accepted (amended by [0015](0015-drift-check-with-the-plan-role.md), [0021](0021-bot-reads-test-logs.md), [0033](0033-manual-terraform-apply-without-reviewed-plan.md)) |
| [0013](0013-judge-model-qwen4-from-s3.md) | Judge with qwen4, kept in S3 instead of the image | Superseded by [0017](0017-judge-model-bielik-in-the-image.md) |
| [0014](0014-fargate-spot.md) | Run the app and the workers on Fargate Spot | Accepted (amended by [0038](0038-judge-on-an-on-demand-16-vcpu-fargate-task.md)) |
| [0015](0015-drift-check-with-the-plan-role.md) | The weekly drift check runs as terraform-plan, which also trusts main | Accepted |
| [0016](0016-question-reports-in-postgres.md) | Keep players' reports about questions in Postgres | Accepted |
| [0017](0017-judge-model-bielik-in-the-image.md) | Judge with Bielik 4.5B, baked into the judge image | Accepted (amended by [0044](0044-judge-runs-ggml-neon-backend-on-every-graviton.md)) |
| [0018](0018-accounts-on-test.md) | Accounts on test: open registration, secure cookie, logins end on restart | Accepted (amended by [0035](0035-accounts-in-cognito.md)) |
| [0019](0019-one-day-of-rds-backups.md) | Test's database keeps 1 day of backups, the free plan's limit | Accepted |
| [0020](0020-workers-always-on.md) | Keep one Whisper and one judge task running all the time | Accepted (amended by [0030](0030-separate-worker-for-speech-preparation.md), [0038](0038-judge-on-an-on-demand-16-vcpu-fargate-task.md)) |
| [0021](0021-bot-reads-test-logs.md) | The bot reads test's logs through a read-only OIDC role | Accepted |
| [0022](0022-speech-text-prepared-before-the-game.md) | Spoken text is prepared before the game, and speech never waits for the LLM | Accepted (amended by [0030](0030-separate-worker-for-speech-preparation.md), [0039](0039-texts-prepared-when-a-question-is-saved.md), [0052](0052-rules-read-aloud-fixed-lines-prepared-from-the-start-screen.md)) |
| [0023](0023-game-starts-when-its-first-questions-are-prepared.md) | A game starts when its first questions are prepared | Accepted |
| [0024](0024-standalone-desktop-build.md) | Standalone desktop build: a Tauri app with everything in one process | Accepted |
| [0025](0025-game-starts-when-its-first-question-is-prepared.md) | A game starts when its first question is prepared | Accepted |
| [0026](0026-judge-worker-answers-two-jobs-at-once.md) | The judge worker answers two jobs at once | Accepted (amended by [0030](0030-separate-worker-for-speech-preparation.md), [0041](0041-judge-worker-runs-one-background-job-at-a-time.md)) |
| [0027](0027-structured-logging-and-request-tracing.md) | Structured logging: `tracing` with JSON on AWS, a request id from the app through the workers, metrics from the log lines | Accepted |
| [0028](0028-whisper-small-model.md) | Transcribe with Whisper `small`, on the same 4 vCPU worker | Accepted (amended by [0032](0032-whisper-worker-on-8-vcpu.md)) |
| [0029](0029-smoke-test-in-github-actions.md) | Smoke test of test in GitHub Actions, after every deploy and hourly | Accepted (amended by [0045](0045-smoke-test-only-after-deploys-and-on-demand.md)) |
| [0030](0030-separate-worker-for-speech-preparation.md) | A separate worker prepares spoken text; the judge worker only judges | Superseded by [0038](0038-judge-on-an-on-demand-16-vcpu-fargate-task.md) |
| [0031](0031-piper-in-its-own-service.md) | Piper runs as its own always-on service, reached over Cloud Map | Accepted |
| [0032](0032-whisper-worker-on-8-vcpu.md) | The Whisper worker runs on 8 vCPU and uses all of them | Accepted |
| [0033](0033-manual-terraform-apply-without-reviewed-plan.md) | A manual Terraform apply on `main` without a reviewed plan, for applies a re-run can't fix | Accepted |
| [0034](0034-app-restarts-after-database-password-rotation.md) | The app restarts after the database password rotates | Accepted |
| [0035](0035-accounts-in-cognito.md) | Accounts in Amazon Cognito, with e-mail and password or Google | Accepted |
| [0036](0036-judge-on-a-spot-gpu-instance-that-stops-when-idle.md) | The judge runs on a Spot GPU instance that stops when idle | Superseded by [0038](0038-judge-on-an-on-demand-16-vcpu-fargate-task.md) |
| [0037](0037-game-waits-for-the-judge.md) | A game also waits for a judge worker to be up | Accepted (amended by [0038](0038-judge-on-an-on-demand-16-vcpu-fargate-task.md)) |
| [0038](0038-judge-on-an-on-demand-16-vcpu-fargate-task.md) | The judge runs on a 16 vCPU Fargate task that starts on demand | Accepted (amended by [0041](0041-judge-worker-runs-one-background-job-at-a-time.md)) |
| [0039](0039-texts-prepared-when-a-question-is-saved.md) | A question's texts are prepared when it is saved, and a backfill prepares the rest | Accepted (amended by [0040](0040-backfill-marker-written-when-every-question-was-tried.md)) |
| [0040](0040-backfill-marker-written-when-every-question-was-tried.md) | The backfill marker is written once every question was tried | Accepted |
| [0041](0041-judge-worker-runs-one-background-job-at-a-time.md) | The judge worker runs one background job at a time, and keeps the judge prompt's slot | Accepted (amended by [0043](0043-judge-keeps-three-slots-slow-prefill-came-with-the-host.md)) |
| [0042](0042-judge-worker-keeps-three-llama-slots.md) | The judge worker keeps 3 llama.cpp slots and reads the judge prompt again after every other foreground job | Superseded by [0043](0043-judge-keeps-three-slots-slow-prefill-came-with-the-host.md) |
| [0043](0043-judge-keeps-three-slots-slow-prefill-came-with-the-host.md) | The judge worker keeps 3 llama.cpp slots; the slow warm-up came with the host, not the 4th slot | Accepted (amended by [0044](0044-judge-runs-ggml-neon-backend-on-every-graviton.md), [0049](0049-llm-explains-wrong-answers-after-the-game.md)) |
| [0044](0044-judge-runs-ggml-neon-backend-on-every-graviton.md) | Experiment: the judge runs ggml's NEON CPU backend on every Graviton | Accepted |
| [0045](0045-smoke-test-only-after-deploys-and-on-demand.md) | The smoke test runs only after deploys and on demand, without the hourly schedule | Accepted |
| [0046](0046-pronunciation-hints-in-the-question-text.md) | Pronunciation hints in the question text, hidden from players | Accepted (amended by [0056](0056-hints-substituted-by-the-backend-before-speech.md)) |
| [0047](0047-question-ranking-by-all-players-answers.md) | Ranking of questions by the share of correct answers of all players | Accepted |
| [0048](0048-practice-round-from-the-players-mistakes.md) | A practice round takes 75% of its questions from the player's mistakes | Accepted |
| [0049](0049-llm-explains-wrong-answers-after-the-game.md) | The LLM explains each wrong answer after the game, with a Wikipedia search link | Accepted (amended by [0050](0050-explain-jobs-limited-per-client.md)) |
| [0050](0050-explain-jobs-limited-per-client.md) | Each client may queue at most 40 new explain jobs in 10 minutes | Accepted |
| [0051](0051-multiplayer-buzzer-game-on-one-computer.md) | A multiplayer buzzer game on one computer: buzzers, 3 chances, 10/20 points, the winner picks the next player | Accepted (amended by [0053](0053-buzzer-keys-that-dont-touch.md), [0054](0054-buzzers-until-three-right-and-the-choice-spoken.md), [0058](0058-multiplayer-rules-read-at-the-start.md)) |
| [0052](0052-rules-read-aloud-fixed-lines-prepared-from-the-start-screen.md) | The rules are read aloud, and the start screen has the game's fixed lines prepared | Accepted (amended by [0058](0058-multiplayer-rules-read-at-the-start.md)) |
| [0053](0053-buzzer-keys-that-dont-touch.md) | The buzzer keys don't touch: A D G J L, then 1 3 5 7 9, matched on the physical key | Accepted |
| [0054](0054-buzzers-until-three-right-and-the-choice-spoken.md) | Buzzers until someone has 3 right answers; the next player is chosen by voice, understood by the LLM | Accepted (amended by [0055](0055-each-switch-explained.md), [0057](0057-spoken-choices-heard-reliably.md)) |
| [0055](0055-each-switch-explained.md) | Each switch between buzzers and choosing is explained right away; a choice after a choice only after 10 s of silence | Accepted |
| [0056](0056-hints-substituted-by-the-backend-before-speech.md) | Pronunciation hints are put in place of their words by the backend before speech | Accepted |
| [0057](0057-spoken-choices-heard-reliably.md) | Spoken choices: Whisper gets the vocabulary of a choice, each choice is logged, the players see what was heard | Accepted |
| [0058](0058-multiplayer-rules-read-at-the-start.md) | The multiplayer game starts with its rules read aloud in the rules popup, prepared from the setup screen | Accepted |
