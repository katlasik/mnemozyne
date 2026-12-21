# 0004. Send Whisper and judge requests over SQS, with the audio inline

- Status: Accepted; the shared `replies` queue replaced by a reply queue per app task in [0013](0013-reply-queue-per-app-task.md)
- Date: 2026-12-19, compressed 2026-12-21
- Discussion: https://github.com/katlasik/mnemozyne/issues/1

## Context

Whisper and the judge run as services that scale to zero ([0003](0003-ecs-fargate-in-eu-north-1.md)), so something
has to start them. ECS autoscaling can't start the first task on CPU or traffic metrics, because at zero tasks there
is nothing to measure. Having the app call the ECS API to start and stop services would mean wake-up code, idle
timers, races and ECS permissions in the app.

A transcription job needs the recorded answer: at most 15 s of 16 kHz mono audio. SQS messages can be up to 1 MiB.

## Decision

- The app sends each transcription and judging request as a job on an SQS queue (`whisper-jobs`, `judge-jobs`).
  Workers answer on a `replies` queue with the same job id.
- **Scaling** is done by CloudWatch alarms, not by the app: jobs waiting in a queue add tasks (0 → N); no job sent
  for 15 minutes takes the service back to 0.
- When a game opens, the app sends a **warm-up job**, so a cold worker starts while the player reads the first
  question.
- Long polling (20 s waits) everywhere; the visibility timeout is longer than the slowest job; a job that fails 3
  times goes to a dead-letter queue; the app gives up after a timeout and tells the player.
- **Audio travels inline** in the job, as 16-bit PCM in base64: at most about 640 KB for 15 s, within the SQS limit.

## Consequences

- No wake-up code or ECS permissions in the app; jobs wait safely in the queue while a task starts.
- About 0.1 s of queue overhead per answer (est.), small next to seconds of inference on a CPU.
- No S3 bucket for audio. Recordings longer than about 20 s would not fit; they would need the audio in S3 and only
  its key in the job, in a new ADR.
- The app runs **one task**: every app task reads the same `replies` queue and removes what it reads, also replies
  meant for another task. Running more app tasks needs a reply queue per task first.
