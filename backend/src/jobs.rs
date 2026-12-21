//! Whisper and judge requests as jobs on queues (ADR 0004). The server's `QueuedStt` and `QueuedJudge` send a job and
//! wait for its reply through a `Dispatcher`; a `Worker` (the same binary in worker mode) takes the jobs and answers
//! them with the in-process `SpeechToText` and `Judge` the server uses on one machine. The messages are defined here.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::Duration,
};

use anyhow::{anyhow, bail, Context};
use base64::{engine::general_purpose::STANDARD as BASE64, Engine};
use serde::{Deserialize, Serialize};
use tokio::sync::oneshot;

use crate::services::{BoxFuture, Judge, JobQueue, Received, SpeechToText};

/// How long the server waits for a reply before telling the player the answer could not be judged.
pub const JOB_TIMEOUT: Duration = Duration::from_secs(120);
/// Pause after a failed receive, so an unreachable queue does not spin.
const RECEIVE_RETRY: Duration = Duration::from_secs(5);
/// SQS hands out at most 10 messages per receive.
const MAX_REPLIES_PER_RECEIVE: usize = 10;

/// A request for a worker. `reply_to` is the URL of the queue the reply goes to, with the same `id`.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub struct Job {
    pub id: String,
    pub reply_to: String,
    pub task: Task,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Task {
    /// `audio` is 16-bit little-endian PCM at `stt::SAMPLE_RATE`, in base64 (`encode_audio`).
    Transcribe { audio: String, hint: String },
    /// One `Judge::complete` call.
    Complete { prompt: String, schema: serde_json::Value },
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub struct Reply {
    pub id: String,
    pub outcome: Outcome,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    /// The transcript or the LLM's reply.
    Text(String),
    /// Why the worker could not do the job.
    Error(String),
}

/// Mono f32 samples as base64 16-bit PCM: half the size of f32, and 15 s fit well within an SQS message.
pub fn encode_audio(audio: &[f32]) -> String {
    let pcm: Vec<u8> =
        audio.iter().flat_map(|s| ((s.clamp(-1.0, 1.0) * i16::MAX as f32).round() as i16).to_le_bytes()).collect();
    BASE64.encode(pcm)
}

pub fn decode_audio(audio: &str) -> anyhow::Result<Vec<f32>> {
    let pcm = BASE64.decode(audio).context("audio is not base64")?;
    Ok(pcm.as_chunks::<2>().0.iter().map(|b| i16::from_le_bytes(*b) as f32 / i16::MAX as f32).collect())
}

/// Sends jobs and hands each reply that comes back on this server's reply queue to the request waiting for it.
pub struct Dispatcher {
    queue: Arc<dyn JobQueue>,
    replies: String,
    timeout: Duration,
    waiting: Mutex<HashMap<String, oneshot::Sender<Outcome>>>,
}

impl Dispatcher {
    /// Starts reading `replies` in the background.
    pub fn start(queue: Arc<dyn JobQueue>, replies: String, timeout: Duration) -> Arc<Self> {
        let dispatcher = Arc::new(Self { queue, replies, timeout, waiting: Mutex::default() });
        tokio::spawn(dispatcher.clone().receive_replies());
        dispatcher
    }

    async fn receive_replies(self: Arc<Self>) {
        loop {
            let received = match self.queue.receive(&self.replies, MAX_REPLIES_PER_RECEIVE).await {
                Ok(received) => received,
                Err(e) => {
                    eprintln!("cannot read replies from {}: {e:#}", self.replies);
                    tokio::time::sleep(RECEIVE_RETRY).await;
                    continue;
                }
            };
            for Received { body, receipt } in received {
                match serde_json::from_str::<Reply>(&body) {
                    Ok(reply) => self.hand_over(reply),
                    Err(e) => eprintln!("dropping a malformed reply: {e}"),
                }
                if let Err(e) = self.queue.delete(&self.replies, receipt).await {
                    eprintln!("cannot delete a reply: {e:#}");
                }
            }
        }
    }

    /// A reply nobody waits for any more (it came after the timeout) is dropped.
    fn hand_over(&self, reply: Reply) {
        if let Some(waiting) = self.lock().remove(&reply.id) {
            let _ = waiting.send(reply.outcome);
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, oneshot::Sender<Outcome>>> {
        // the map stays consistent even if a holder panicked: each step is a single insert or remove
        self.waiting.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Sends `task` to the queue `jobs` and waits for the worker's reply.
    pub async fn run(&self, jobs: &str, task: Task) -> anyhow::Result<String> {
        let id = format!("{:032x}", rand::random::<u128>());
        let (sender, reply) = oneshot::channel();
        self.lock().insert(id.clone(), sender);
        let job = Job { id: id.clone(), reply_to: self.replies.clone(), task };
        let body = serde_json::to_string(&job).context("cannot encode the job")?;
        let outcome = match self.queue.send(jobs, body).await {
            Ok(()) => tokio::time::timeout(self.timeout, reply).await,
            Err(e) => {
                self.lock().remove(&id);
                return Err(e.context(format!("cannot send a job to {jobs}")));
            }
        };
        self.lock().remove(&id);
        match outcome {
            Ok(Ok(Outcome::Text(text))) => Ok(text),
            Ok(Ok(Outcome::Error(e))) => Err(anyhow!("the worker failed: {e}")),
            Ok(Err(_)) => bail!("the reply was lost"),
            Err(_) => bail!("no reply from {jobs} within {:?}", self.timeout),
        }
    }
}

/// The `SpeechToText` on AWS: a job for the Whisper workers.
pub struct QueuedStt {
    pub dispatcher: Arc<Dispatcher>,
    pub jobs: String,
}

impl SpeechToText for QueuedStt {
    fn transcribe(&self, audio: Vec<f32>, hint: String) -> BoxFuture<'_, anyhow::Result<String>> {
        let task = Task::Transcribe { audio: encode_audio(&audio), hint };
        Box::pin(async move { self.dispatcher.run(&self.jobs, task).await })
    }
}

/// The `Judge` on AWS: a job for the judge workers.
pub struct QueuedJudge {
    pub dispatcher: Arc<Dispatcher>,
    pub jobs: String,
}

impl Judge for QueuedJudge {
    fn complete(&self, prompt: String, schema: serde_json::Value) -> BoxFuture<'_, anyhow::Result<String>> {
        Box::pin(async move { self.dispatcher.run(&self.jobs, Task::Complete { prompt, schema }).await })
    }

    fn model(&self) -> &str {
        "the judge workers"
    }
}

/// Takes jobs from a queue and answers them with what it was given; a job it has nothing for gets an error reply.
pub struct Worker {
    pub stt: Option<Box<dyn SpeechToText>>,
    pub judge: Option<Box<dyn Judge>>,
}

impl Worker {
    /// Answers the jobs on `jobs` one at a time, forever. Taking one job per receive leaves the others to other
    /// workers, and keeps each job well within the visibility timeout.
    pub async fn serve(&self, queue: &dyn JobQueue, jobs: &str) {
        loop {
            match queue.receive(jobs, 1).await {
                Ok(received) => {
                    for message in received {
                        self.answer(queue, jobs, message).await;
                    }
                }
                Err(e) => {
                    eprintln!("cannot take jobs from {jobs}: {e:#}");
                    tokio::time::sleep(RECEIVE_RETRY).await;
                }
            }
        }
    }

    /// Replies and deletes the job. A reply that cannot be sent (its server is gone) is dropped and the job still
    /// counts as done (ADR 0004); a worker that dies mid-job leaves it to come back for another try.
    async fn answer(&self, queue: &dyn JobQueue, jobs: &str, Received { body, receipt }: Received) {
        match serde_json::from_str::<Job>(&body) {
            Ok(job) => {
                let outcome = match self.run(job.task).await {
                    Ok(text) => Outcome::Text(text),
                    Err(e) => {
                        eprintln!("job {} failed: {e:#}", job.id);
                        Outcome::Error(format!("{e:#}"))
                    }
                };
                let reply = serde_json::to_string(&Reply { id: job.id, outcome }).expect("a reply always encodes");
                if let Err(e) = queue.send(&job.reply_to, reply).await {
                    eprintln!("cannot reply to {}: {e:#}", job.reply_to);
                }
            }
            Err(e) => eprintln!("dropping a malformed job: {e}"),
        }
        if let Err(e) = queue.delete(jobs, receipt).await {
            eprintln!("cannot delete a job: {e:#}");
        }
    }

    async fn run(&self, task: Task) -> anyhow::Result<String> {
        match task {
            Task::Transcribe { audio, hint } => {
                let stt = self.stt.as_ref().context("this worker does not transcribe")?;
                stt.transcribe(decode_audio(&audio)?, hint).await
            }
            Task::Complete { prompt, schema } => {
                self.judge.as_ref().context("this worker does not judge")?.complete(prompt, schema).await
            }
        }
    }
}

/// The queue service the queue settings point at: SQS, in a build with the `aws` feature.
pub async fn connect() -> anyhow::Result<Arc<dyn JobQueue>> {
    #[cfg(feature = "aws")]
    return Ok(Arc::new(crate::sqs::Sqs::from_env().await));
    #[cfg(not(feature = "aws"))]
    bail!("job queues need a build with the aws feature (--features aws)")
}

/// Queues in memory, for tests. A received message is gone at once; deleting is a no-op.
#[cfg(test)]
#[derive(Default)]
pub struct MemoryQueue(Mutex<HashMap<String, std::collections::VecDeque<String>>>);

#[cfg(test)]
impl MemoryQueue {
    const POLL: Duration = Duration::from_millis(5);
    const WAIT: Duration = Duration::from_millis(200);

    fn take(&self, queue: &str, max: usize) -> Vec<Received> {
        let mut queues = self.0.lock().unwrap();
        let messages = queues.entry(queue.to_string()).or_default();
        let n = max.min(messages.len());
        messages.drain(..n).map(|body| Received { body, receipt: String::new() }).collect()
    }
}

#[cfg(test)]
impl JobQueue for MemoryQueue {
    fn send<'a>(&'a self, queue: &'a str, body: String) -> BoxFuture<'a, anyhow::Result<()>> {
        self.0.lock().unwrap().entry(queue.to_string()).or_default().push_back(body);
        Box::pin(async { Ok(()) })
    }

    fn receive<'a>(&'a self, queue: &'a str, max: usize) -> BoxFuture<'a, anyhow::Result<Vec<Received>>> {
        Box::pin(async move {
            let deadline = tokio::time::Instant::now() + Self::WAIT;
            loop {
                let received = self.take(queue, max);
                if !received.is_empty() || tokio::time::Instant::now() >= deadline {
                    return Ok(received);
                }
                tokio::time::sleep(Self::POLL).await;
            }
        })
    }

    fn delete<'a>(&'a self, _: &'a str, _: String) -> BoxFuture<'a, anyhow::Result<()>> {
        Box::pin(async { Ok(()) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const JOBS: &str = "jobs";
    const REPLIES: &str = "replies";

    /// Says how many samples it heard, and the hint, so a test sees what travelled.
    struct CountingStt;

    impl SpeechToText for CountingStt {
        fn transcribe(&self, audio: Vec<f32>, hint: String) -> BoxFuture<'_, anyhow::Result<String>> {
            Box::pin(async move { Ok(format!("{} {hint}", audio.len())) })
        }
    }

    /// Echoes the prompt, or fails when it is empty.
    struct EchoJudge;

    impl Judge for EchoJudge {
        fn complete(&self, prompt: String, _: serde_json::Value) -> BoxFuture<'_, anyhow::Result<String>> {
            Box::pin(async move { if prompt.is_empty() { bail!("empty prompt") } else { Ok(prompt) } })
        }

        fn model(&self) -> &str {
            "echo"
        }
    }

    /// A server side and one worker with `worker`'s services, sharing in-memory queues.
    fn start(worker: Worker, timeout: Duration) -> Arc<Dispatcher> {
        let queue = Arc::new(MemoryQueue::default());
        let worker_queue = queue.clone();
        tokio::spawn(async move { worker.serve(worker_queue.as_ref(), JOBS).await });
        Dispatcher::start(queue, REPLIES.into(), timeout)
    }

    #[test]
    fn audio_survives_the_trip_as_16_bit_pcm_and_out_of_range_samples_are_clipped() {
        let audio = [0.0f32, 0.5, -0.25, 1.0, -1.0];
        let decoded = decode_audio(&encode_audio(&audio)).unwrap();
        assert_eq!(decoded.len(), audio.len());
        assert!(audio.iter().zip(&decoded).all(|(a, b)| (a - b).abs() <= 1.0 / i16::MAX as f32));
        assert_eq!(decode_audio(&encode_audio(&[3.0, -3.0])).unwrap(), [1.0, -1.0]);
        assert!(decode_audio("not base64!").is_err());
    }

    #[test]
    fn fifteen_seconds_of_audio_fit_in_an_sqs_message() {
        const SQS_MAX_MESSAGE_BYTES: usize = 1024 * 1024;
        let audio = vec![0.3; 15 * crate::stt::SAMPLE_RATE];
        let task = Task::Transcribe { audio: encode_audio(&audio), hint: "h".into() };
        let job = Job { id: "1".into(), reply_to: "r".into(), task };
        assert!(serde_json::to_string(&job).unwrap().len() < SQS_MAX_MESSAGE_BYTES);
    }

    #[test]
    fn messages_have_a_stable_json_shape() {
        let task = Task::Complete { prompt: "p".into(), schema: serde_json::json!({}) };
        let job = Job { id: "7".into(), reply_to: "r".into(), task };
        let task = serde_json::json!({ "kind": "complete", "prompt": "p", "schema": {} });
        assert_eq!(serde_json::to_value(&job).unwrap(), serde_json::json!({ "id": "7", "reply_to": "r", "task": task }));
        let reply = Reply { id: "7".into(), outcome: Outcome::Text("t".into()) };
        assert_eq!(serde_json::to_value(&reply).unwrap(), serde_json::json!({ "id": "7", "outcome": { "text": "t" } }));
    }

    #[tokio::test]
    async fn queued_judge_and_stt_get_the_workers_answers() {
        let worker = Worker { stt: Some(Box::new(CountingStt)), judge: Some(Box::new(EchoJudge)) };
        let dispatcher = start(worker, JOB_TIMEOUT);
        let judge = QueuedJudge { dispatcher: dispatcher.clone(), jobs: JOBS.into() };
        let stt = QueuedStt { dispatcher, jobs: JOBS.into() };
        let verdict = judge.complete("ok?".into(), serde_json::json!({}));
        let (verdict, transcript) = tokio::join!(verdict, stt.transcribe(vec![0.1; 3], "hint".into()));
        assert_eq!(verdict.unwrap(), "ok?");
        assert_eq!(transcript.unwrap(), "3 hint");
    }

    #[tokio::test]
    async fn a_failed_job_comes_back_as_an_error() {
        let dispatcher = start(Worker { stt: None, judge: Some(Box::new(EchoJudge)) }, JOB_TIMEOUT);
        let judge = QueuedJudge { dispatcher: dispatcher.clone(), jobs: JOBS.into() };
        let failed = judge.complete(String::new(), serde_json::json!({})).await.unwrap_err();
        assert!(failed.to_string().contains("empty prompt"));
        let stt = QueuedStt { dispatcher, jobs: JOBS.into() };
        assert!(stt.transcribe(vec![], String::new()).await.unwrap_err().to_string().contains("does not transcribe"));
    }

    #[tokio::test]
    async fn no_worker_means_a_timeout_and_a_late_reply_is_dropped() {
        let queue = Arc::new(MemoryQueue::default());
        let dispatcher = Dispatcher::start(queue.clone(), REPLIES.into(), Duration::from_millis(20));
        let judge = QueuedJudge { dispatcher: dispatcher.clone(), jobs: JOBS.into() };
        let failed = judge.complete("p".into(), serde_json::json!({})).await.unwrap_err();
        assert!(failed.to_string().contains("no reply"));
        let job: Job = serde_json::from_str(&queue.take(JOBS, 1).pop().unwrap().body).unwrap();
        assert_eq!(job.reply_to, REPLIES);
        dispatcher.hand_over(Reply { id: job.id, outcome: Outcome::Text("late".into()) });
        assert!(dispatcher.lock().is_empty());
    }
}
