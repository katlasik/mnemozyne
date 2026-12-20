//! The worker side of the queues (ADR 0004): `mnemozyne worker whisper` or `mnemozyne worker judge` takes jobs from
//! its queue and answers them with the same `SpeechToText` and `Judge` the app uses in-process.

use std::time::Duration;

use anyhow::{anyhow, bail, Context};

use crate::config::Config;
use crate::llm::{HttpLlm, Judge};
use crate::queue::{work_once, Job, JobQueue, Queue};
use crate::sqs::SqsQueue;
use crate::stt::{LocalWhisper, SpeechToText, Transcriber};

/// How long one poll waits for a job; SQS long polling allows at most 20 seconds.
const POLL_WAIT: Duration = Duration::from_secs(20);
/// Pause after a failed poll so a broken queue doesn't turn the loop into a busy one.
const POLL_RETRY: Duration = Duration::from_secs(2);

/// Answers one job for the Whisper queue.
pub async fn handle_transcribe(stt: &dyn SpeechToText, job: Job) -> anyhow::Result<String> {
    match job {
        Job::Transcribe { audio, hint } => stt.transcribe(audio, hint).await,
        Job::WarmUp => Ok(String::new()),
        other => bail!("the Whisper worker cannot handle {other:?}"),
    }
}

/// Answers one job for the judge queue.
pub async fn handle_chat(judge: &dyn Judge, job: Job) -> anyhow::Result<String> {
    match job {
        Job::Chat { prompt, schema } => judge.chat_json(&prompt, schema).await,
        Job::WarmUp => Ok(String::new()),
        other => bail!("the judge worker cannot handle {other:?}"),
    }
}

/// Runs the worker named by the command line (`whisper` or `judge`) until the process is stopped.
pub async fn start(kind: &str, config: Config) -> anyhow::Result<()> {
    let urls = config
        .queues
        .clone()
        .ok_or_else(|| anyhow!("a worker needs WHISPER_QUEUE_URL, JUDGE_QUEUE_URL and REPLIES_QUEUE_URL"))?;
    match kind {
        "whisper" => {
            let transcriber = Transcriber::load(&config.whisper_model, config.whisper_beam)?;
            if let Err(e) = transcriber.warm_up() {
                eprintln!("whisper warm-up failed: {e:#}");
            }
            let stt = LocalWhisper::new(transcriber);
            let queue = SqsQueue::connect(urls).await;
            run(&queue, Queue::Whisper, |job| handle_transcribe(&stt, job)).await
        }
        "judge" => {
            let http = reqwest::Client::builder().build().context("cannot build the HTTP client")?;
            let judge = HttpLlm::new(http, config.llm);
            let queue = SqsQueue::connect(urls).await;
            run(&queue, Queue::Judge, |job| handle_chat(&judge, job)).await
        }
        other => bail!("unknown worker {other:?}: use `worker whisper` or `worker judge`"),
    }
}

/// Takes jobs from `which` forever, one at a time.
pub async fn run<F, Fut>(queue: &dyn JobQueue, which: Queue, handle: F) -> !
where
    F: Fn(Job) -> Fut,
    Fut: std::future::Future<Output = anyhow::Result<String>>,
{
    loop {
        if let Err(e) = work_once(queue, which, POLL_WAIT, &handle).await {
            eprintln!("worker: {e:#}");
            tokio::time::sleep(POLL_RETRY).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::queue::InMemoryQueue;
    use async_trait::async_trait;
    use std::sync::Arc;

    struct Echo;

    #[async_trait]
    impl SpeechToText for Echo {
        async fn transcribe(&self, audio: Vec<f32>, hint: String) -> anyhow::Result<String> {
            Ok(format!("{} samples, hint {hint}", audio.len()))
        }
    }

    #[async_trait]
    impl Judge for Echo {
        async fn chat_json(&self, prompt: &str, _schema: serde_json::Value) -> anyhow::Result<String> {
            Ok(format!("answer to {prompt}"))
        }

        fn model(&self) -> &str {
            "echo"
        }
    }

    #[tokio::test]
    async fn whisper_worker_transcribes_and_ignores_warm_ups() {
        let job = Job::Transcribe { audio: vec![0.0; 3], hint: "h".into() };
        assert_eq!(handle_transcribe(&Echo, job).await.unwrap(), "3 samples, hint h");
        assert_eq!(handle_transcribe(&Echo, Job::WarmUp).await.unwrap(), "");
    }

    #[tokio::test]
    async fn a_worker_rejects_jobs_for_the_other_queue() {
        let chat = Job::Chat { prompt: "p".into(), schema: serde_json::json!({}) };
        assert!(handle_transcribe(&Echo, chat).await.is_err());
        let transcribe = Job::Transcribe { audio: vec![], hint: String::new() };
        assert!(handle_chat(&Echo, transcribe).await.is_err());
    }

    #[tokio::test]
    async fn the_loop_answers_a_submitted_chat_job() {
        let queue = Arc::new(InMemoryQueue::default());
        let worker_queue = queue.clone();
        let worker = tokio::spawn(async move {
            run(worker_queue.as_ref(), Queue::Judge, |job| async move { handle_chat(&Echo, job).await }).await
        });
        let job = Job::Chat { prompt: "q".into(), schema: serde_json::json!({}) };
        let reply = queue.submit(Queue::Judge, job, Duration::from_secs(5)).await.unwrap();
        assert_eq!(reply, "answer to q");
        worker.abort();
    }
}
