# 0006. Put speech-to-text, judge and job transport behind traits

- Status: Accepted
- Date: 2026-12-19
- Discussion: https://github.com/katlasik/mnemozyne/issues/1

## Context

AWS with SQS is one way to run Mnemozyne. It should also ship later as a self-hosted web app (one server or `docker compose`, no AWS) and as a standalone desktop app (one process). Today `AppState` holds a concrete `Transcriber` (whisper-rs) and an `Llm` enum (Ollama or an OpenAI-compatible API).

## Decision

The backend reaches Whisper and the judge only through traits; configuration picks the implementations:

```rust
#[async_trait]
pub trait SpeechToText: Send + Sync {
    async fn transcribe(&self, audio: Audio) -> anyhow::Result<Transcript>;
}

#[async_trait]
pub trait Judge: Send + Sync {
    async fn judge(&self, req: JudgeRequest) -> anyhow::Result<Verdict>;
}

/// Transport for queued jobs; only the queued implementations use it.
#[async_trait]
pub trait JobQueue: Send + Sync {
    async fn send(&self, job: Job) -> anyhow::Result<JobId>;
    async fn reply(&self, id: JobId, timeout: Duration) -> anyhow::Result<JobResult>;
}
```

| Deployment | `SpeechToText` | `Judge` |
|---|---|---|
| AWS | queued over `SqsQueue` | queued over `SqsQueue` |
| Self-hosted web app | `LocalWhisper` (today's `stt.rs`) | `OllamaJudge` or `OpenAiJudge` (today's `Llm`) |
| Desktop app | `LocalWhisper` | a local model |
| Tests | fakes, or queued over `InMemoryQueue` | fakes |

- `AppState` holds `Arc<dyn SpeechToText>` and `Arc<dyn Judge>`; game code never sees SQS, HTTP or whisper-rs.
- Selected by config, e.g. `STT_BACKEND=local|queue`, `JUDGE_BACKEND=ollama|openai|queue`, `QUEUE_BACKEND=sqs|memory`.
- The worker binary is generic over `JobQueue` and calls the local/remote implementation, so AWS workers run the same code as the desktop app.
- Job messages are versioned serde types in one module. The AWS SDK sits behind a Cargo feature (`aws`).

## Consequences

- One codebase for all three deployments; the queued path is testable without AWS.
- The same pattern will be needed for the database (Postgres today; desktop likely needs SQLite or embedded Postgres) and speech output (Piper over HTTP) — future ADRs.
