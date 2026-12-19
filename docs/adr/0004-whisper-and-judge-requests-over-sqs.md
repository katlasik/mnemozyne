# 0004. Send Whisper and judge requests over SQS

- Status: Accepted
- Date: 2026-12-19
- Discussion: https://github.com/katlasik/mnemozyne/issues/1

## Context

With Whisper and the judge as separate services that scale to zero ([0003](0003-ecs-fargate-scale-to-zero.md)), something has to start them. ECS autoscaling cannot start the first task on CPU or traffic metrics, because at zero tasks there is nothing to measure. Having the app call the ECS API to wake and stop services means wake/sleep code, idle timers, races and ECS permissions in the app.

## Decision

We will send each transcription and judging request as a job on an SQS queue (`whisper-jobs`, `judge-jobs`); workers reply on a `replies` queue with the same job id.

- Workers scale on queue length: jobs waiting → 0 → N tasks; no jobs sent for 15 min → 0. AWS alarms do this, not app code.
- When a game opens, the app sends a warm-up job so the cold start overlaps the loading screen.
- Long polling (20 s waits) everywhere; visibility timeout sized to the slowest job; dead-letter queue after 3 tries; a timeout in the app with a clear message.
- The Whisper worker is a second binary in the Rust workspace reusing `stt.rs`; the judge worker is the same binary in judge mode next to Ollama.

## Consequences

- No wake-up code or ECS permissions in the app; jobs wait safely while a task starts; one rule covers 0→1 and 1→N.
- ~0.1 s queue overhead per answer (est.), small next to seconds of CPU inference.
- New code: workers, matching replies to requests, timeouts. Kept behind traits ([0006](0006-external-services-behind-traits.md)).
