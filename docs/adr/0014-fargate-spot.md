# 0014. Run the app and the workers on Fargate Spot

- Status: Accepted
- Date: 2026-12-21
- Discussion: https://github.com/katlasik/mnemozyne/issues/35
- Amends: [0009](0009-test-environment.md)

## Context

[0009](0009-test-environment.md) runs the app as one always-on task and priced it on regular Fargate (about $17–31 a
month), noting about $5–9 on Fargate Spot. Spot tasks cost about 70% less but can be stopped by AWS at any time,
with a `SIGTERM` and two minutes' notice.

Test is the only environment and nobody depends on it being up every minute. The app already handles a `SIGTERM`
cleanly (it finishes the replies in flight and deletes its reply queue), and the cleanup Lambda removes the queues of
tasks that were stopped without that ([0004](0004-whisper-and-judge-requests-over-sqs.md)). Workers take jobs from
queues, so a stopped worker's job returns to the queue and another task picks it up.

## Decision

- Test's ECS cluster has the capacity providers `FARGATE_SPOT` (the default) and `FARGATE`.
- The **app** (1 task) and the **Whisper and judge workers** (0..2 tasks each) run on **Fargate Spot**.
- ECS starts a new task when Spot stops one; nothing else is added for it.

## Consequences

- The always-on app task costs about $5–9 a month instead of $17–31 (est.), and workers about 70% less per hour of
  play.
- Now and then the app is gone for the minute or two a replacement takes to start; a game in progress sees errors
  meanwhile. Acceptable for test; a production environment would decide this again.
- When Spot stops a judge task, its replacement copies the model from S3 again
  ([0013](0013-judge-model-qwen4-from-s3.md)), a few minutes (est.). Jobs it had taken return to the queue.
- If Spot capacity for a size runs out, tasks wait; switching a service to `FARGATE` is a one-line change.
