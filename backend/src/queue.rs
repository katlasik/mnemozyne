use std::sync::Arc;
use std::time::Duration;

use anyhow::Context;
use async_trait::async_trait;
use serde::{Deserialize, Serialize};

use crate::llm::Judge;
use crate::stt::SpeechToText;

/// The work queues of ADR 0004. Replies travel back on a separate queue, matched to the request by job id.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Queue {
    Whisper,
    Judge,
}

/// A request for a worker.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Job {
    /// Mono f32 PCM at 16 kHz and the question text as Whisper's hint.
    Transcribe { audio: Vec<f32>, hint: String },
    /// One JSON-constrained chat turn (see `Judge::chat_json`).
    Chat { prompt: String, schema: serde_json::Value },
    /// Does nothing; sent when a game opens so a cold worker starts while the player reads the first question.
    WarmUp,
}

/// A worker's answer to a job: the text, or why it failed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Reply {
    Text(String),
    Failed(String),
}

/// A job a worker has taken; it stays invisible to other workers until `complete` is called.
// Only SqsQueue reads every field; builds without it (no `aws` feature) would warn.
#[cfg_attr(not(feature = "aws"), allow(dead_code))]
#[derive(Debug)]
pub struct Delivery {
    pub queue: Queue,
    pub id: String,
    pub job: Job,
    /// What the queue needs to acknowledge the job (SQS receipt handle).
    pub receipt: String,
}

/// Where the queues are (WHISPER_QUEUE_URL, JUDGE_QUEUE_URL, REPLIES_QUEUE_URL).
#[cfg_attr(not(feature = "aws"), allow(dead_code))]
#[derive(Debug, Clone)]
pub struct QueueUrls {
    pub whisper: String,
    pub judge: String,
    pub replies: String,
}

/// Job queues. The app calls `submit`; workers loop on `next_job` and `complete`.
#[async_trait]
pub trait JobQueue: Send + Sync {
    /// Sends `job` and waits up to `timeout` for the worker's reply.
    async fn submit(&self, queue: Queue, job: Job, timeout: Duration) -> anyhow::Result<String>;

    /// Waits up to `wait` for a job; `None` when there was none.
    async fn next_job(&self, queue: Queue, wait: Duration) -> anyhow::Result<Option<Delivery>>;

    /// Sends the reply for `delivery` and removes the job from the queue.
    async fn complete(&self, delivery: Delivery, reply: Reply) -> anyhow::Result<()>;
}

/// Queues inside this process, for tests: the app side and a worker loop share one instance.
#[cfg(test)]
pub mod in_memory {
    use std::collections::{HashMap, VecDeque};
    use std::sync::Mutex;
    use std::time::Duration;

    use anyhow::{anyhow, bail};
    use async_trait::async_trait;
    use tokio::sync::{oneshot, Notify};

    use super::{Delivery, Job, JobQueue, Queue, Reply};

    #[derive(Default)]
    pub struct InMemoryQueue {
        state: Mutex<InMemoryState>,
        arrived: Notify,
    }

    #[derive(Default)]
    struct InMemoryState {
        next_id: u64,
        waiting: HashMap<Queue, VecDeque<(String, Job)>>,
        replies: HashMap<String, oneshot::Sender<Reply>>,
    }

    impl InMemoryQueue {
        fn lock(&self) -> std::sync::MutexGuard<'_, InMemoryState> {
            self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
        }
    }

    #[async_trait]
    impl JobQueue for InMemoryQueue {
        async fn submit(&self, queue: Queue, job: Job, timeout: Duration) -> anyhow::Result<String> {
            let (tx, rx) = oneshot::channel();
            let id = {
                let mut state = self.lock();
                state.next_id += 1;
                let id = state.next_id.to_string();
                state.replies.insert(id.clone(), tx);
                state.waiting.entry(queue).or_default().push_back((id.clone(), job));
                id
            };
            self.arrived.notify_waiters();
            let reply = tokio::time::timeout(timeout, rx).await;
            self.lock().replies.remove(&id);
            match reply {
                Ok(Ok(Reply::Text(text))) => Ok(text),
                Ok(Ok(Reply::Failed(why))) => bail!("worker failed: {why}"),
                Ok(Err(_)) => Err(anyhow!("reply channel closed")),
                Err(_) => Err(anyhow!("no reply within {timeout:?}")),
            }
        }

        async fn next_job(&self, queue: Queue, wait: Duration) -> anyhow::Result<Option<Delivery>> {
            let deadline = tokio::time::Instant::now() + wait;
            loop {
                // register interest before looking, so a job sent in between is not missed
                let notified = self.arrived.notified();
                tokio::pin!(notified);
                notified.as_mut().enable();
                if let Some((id, job)) = self.lock().waiting.entry(queue).or_default().pop_front() {
                    return Ok(Some(Delivery { queue, receipt: id.clone(), id, job }));
                }
                if tokio::time::timeout_at(deadline, notified).await.is_err() {
                    return Ok(None);
                }
            }
        }

        async fn complete(&self, delivery: Delivery, reply: Reply) -> anyhow::Result<()> {
            // the requester may have given up already; its reply is then dropped, like a late SQS reply
            if let Some(tx) = self.lock().replies.remove(&delivery.id) {
                tx.send(reply).ok();
            }
            Ok(())
        }
    }
}

#[cfg(test)]
pub use in_memory::InMemoryQueue;

/// Speech to text on a Whisper worker behind a queue.
pub struct QueuedWhisper {
    queue: Arc<dyn JobQueue>,
    timeout: Duration,
}

impl QueuedWhisper {
    pub fn new(queue: Arc<dyn JobQueue>, timeout: Duration) -> Self {
        Self { queue, timeout }
    }
}

#[async_trait]
impl SpeechToText for QueuedWhisper {
    async fn transcribe(&self, audio: Vec<f32>, hint: String) -> anyhow::Result<String> {
        self.queue.submit(Queue::Whisper, Job::Transcribe { audio, hint }, self.timeout).await
    }

    async fn warm_up(&self) -> anyhow::Result<()> {
        self.queue.submit(Queue::Whisper, Job::WarmUp, self.timeout).await.map(drop)
    }
}

/// The language model on a judge worker behind a queue.
pub struct QueuedJudge {
    queue: Arc<dyn JobQueue>,
    timeout: Duration,
    model: String,
}

impl QueuedJudge {
    pub fn new(queue: Arc<dyn JobQueue>, timeout: Duration, model: String) -> Self {
        Self { queue, timeout, model }
    }
}

#[async_trait]
impl Judge for QueuedJudge {
    async fn chat_json(&self, prompt: &str, schema: serde_json::Value) -> anyhow::Result<String> {
        self.queue.submit(Queue::Judge, Job::Chat { prompt: prompt.into(), schema }, self.timeout).await
    }

    fn model(&self) -> &str {
        &self.model
    }

    async fn warm_up(&self) -> anyhow::Result<()> {
        self.queue.submit(Queue::Judge, Job::WarmUp, self.timeout).await.map(drop)
    }
}

/// Runs the worker side once: takes one job, answers it with `handle`. Returns whether a job was handled.
pub async fn work_once<F, Fut>(queue: &dyn JobQueue, which: Queue, wait: Duration, handle: F) -> anyhow::Result<bool>
where
    F: FnOnce(Job) -> Fut,
    Fut: std::future::Future<Output = anyhow::Result<String>>,
{
    let Some(delivery) = queue.next_job(which, wait).await.context("cannot poll the queue")? else {
        return Ok(false);
    };
    let reply = match handle(delivery.job.clone()).await {
        Ok(text) => Reply::Text(text),
        Err(e) => Reply::Failed(format!("{e:#}")),
    };
    queue.complete(delivery, reply).await?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::bail;

    const SHORT: Duration = Duration::from_millis(200);

    fn chat(prompt: &str) -> Job {
        Job::Chat { prompt: prompt.into(), schema: serde_json::json!({}) }
    }

    #[tokio::test]
    async fn submit_returns_the_workers_reply() {
        let queue = Arc::new(InMemoryQueue::default());
        let worker = queue.clone();
        let handled = tokio::spawn(async move {
            work_once(&*worker, Queue::Judge, Duration::from_secs(5), |job| async move {
                match job {
                    Job::Chat { prompt, .. } => Ok(format!("echo {prompt}")),
                    other => bail!("unexpected {other:?}"),
                }
            })
            .await
        });
        let reply = queue.submit(Queue::Judge, chat("hi"), Duration::from_secs(5)).await.unwrap();
        assert_eq!(reply, "echo hi");
        assert!(handled.await.unwrap().unwrap());
    }

    #[tokio::test]
    async fn submit_reports_a_failed_job() {
        let queue = Arc::new(InMemoryQueue::default());
        let worker = queue.clone();
        tokio::spawn(async move {
            work_once(&*worker, Queue::Whisper, Duration::from_secs(5), |_| async { bail!("no model") }).await
        });
        let job = Job::Transcribe { audio: vec![0.0], hint: String::new() };
        let err = queue.submit(Queue::Whisper, job, Duration::from_secs(5)).await.unwrap_err();
        assert!(format!("{err:#}").contains("no model"));
    }

    #[tokio::test]
    async fn submit_times_out_without_a_worker() {
        let queue = InMemoryQueue::default();
        assert!(queue.submit(Queue::Judge, chat("hi"), SHORT).await.is_err());
    }

    #[tokio::test]
    async fn jobs_stay_in_their_own_queue() {
        let queue = Arc::new(InMemoryQueue::default());
        let sender = queue.clone();
        tokio::spawn(async move { sender.submit(Queue::Judge, chat("hi"), Duration::from_secs(1)).await });
        assert!(queue.next_job(Queue::Whisper, SHORT).await.unwrap().is_none());
        assert!(queue.next_job(Queue::Judge, Duration::from_secs(1)).await.unwrap().is_some());
    }

    #[tokio::test]
    async fn next_job_gives_up_when_nothing_arrives() {
        let queue = InMemoryQueue::default();
        assert!(queue.next_job(Queue::Judge, SHORT).await.unwrap().is_none());
    }

    #[tokio::test]
    async fn queued_judge_sends_the_prompt_to_the_judge_queue() {
        let queue = Arc::new(InMemoryQueue::default());
        let worker = queue.clone();
        tokio::spawn(async move {
            work_once(&*worker, Queue::Judge, Duration::from_secs(5), |job| async move {
                match job {
                    Job::Chat { prompt, .. } => Ok(prompt.to_uppercase()),
                    other => bail!("unexpected {other:?}"),
                }
            })
            .await
        });
        let judge = QueuedJudge::new(queue, Duration::from_secs(5), "m".into());
        assert_eq!(judge.chat_json("hi", serde_json::json!({})).await.unwrap(), "HI");
        assert_eq!(judge.model(), "m");
    }

    #[tokio::test]
    async fn queued_whisper_sends_audio_and_hint_to_the_whisper_queue() {
        let queue = Arc::new(InMemoryQueue::default());
        let worker = queue.clone();
        tokio::spawn(async move {
            work_once(&*worker, Queue::Whisper, Duration::from_secs(5), |job| async move {
                match job {
                    Job::Transcribe { audio, hint } => Ok(format!("{hint}:{}", audio.len())),
                    other => bail!("unexpected {other:?}"),
                }
            })
            .await
        });
        let stt = QueuedWhisper::new(queue, Duration::from_secs(5));
        assert_eq!(stt.transcribe(vec![0.0; 3], "q".into()).await.unwrap(), "q:3");
    }

    #[tokio::test]
    async fn warm_ups_go_to_each_adapters_own_queue() {
        let queue = Arc::new(InMemoryQueue::default());
        let worker = queue.clone();
        tokio::spawn(async move {
            for which in [Queue::Whisper, Queue::Judge] {
                work_once(&*worker, which, Duration::from_secs(5), |job| async move {
                    match job {
                        Job::WarmUp => Ok(String::new()),
                        other => bail!("unexpected {other:?}"),
                    }
                })
                .await
                .unwrap();
            }
        });
        QueuedWhisper::new(queue.clone(), Duration::from_secs(5)).warm_up().await.unwrap();
        QueuedJudge::new(queue, Duration::from_secs(5), "m".into()).warm_up().await.unwrap();
    }

    #[test]
    fn jobs_survive_a_json_round_trip() {
        let job = Job::Transcribe { audio: vec![0.25, -0.5], hint: "Ile?".into() };
        let json = serde_json::to_string(&job).unwrap();
        assert_eq!(serde_json::from_str::<Job>(&json).unwrap(), job);
    }
}
