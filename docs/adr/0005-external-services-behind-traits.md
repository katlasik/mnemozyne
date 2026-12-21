# 0005. Reach speech-to-text, the LLM and the AWS services through traits

- Status: Accepted
- Date: 2026-12-19, compressed 2026-12-21
- Discussion: https://github.com/katlasik/mnemozyne/issues/1

## Context

AWS is one way to run Mnemozyne. It should also run on one machine for development, and later ship as a self-hosted
web app (one server or `docker compose`, no AWS) and as a desktop app (one process). The game code shouldn't know
which of these it runs in.

## Decision

The backend reaches every replaceable service through a trait, and configuration picks the implementation:

| Trait | One machine | AWS |
|---|---|---|
| `SpeechToText` | Whisper (whisper.cpp) in the server process | a job on the Whisper queue ([0004](0004-whisper-and-judge-requests-over-sqs.md)) |
| `Judge` (the LLM) | Ollama or a hosted OpenAI-compatible API over HTTP | a job on the judge queue |
| `JobQueue` | in memory (tests) | SQS |
| `TextCache` | in memory | DynamoDB ([0008](0008-cached-llm-text-in-dynamodb.md)) |
| `Inbox` (dev-bar reports) | a local folder | none: development only |

- Game code holds only the traits; it never sees SQS, HTTP clients or whisper.cpp.
- The workers are the same binary in worker mode: they take jobs from a `JobQueue` and answer them with the same
  in-process implementations the server uses on one machine, so AWS runs the code that runs locally.
- Job and reply messages are serde types defined in one module.
- The AWS SDK sits behind the `aws` Cargo feature; builds without it refuse AWS settings at startup.

## Consequences

- One codebase for every deployment; the queued path is testable without AWS.
- The database (Postgres) and speech output (Piper over HTTP) are not behind traits yet; a desktop build will need
  that, in later ADRs.
