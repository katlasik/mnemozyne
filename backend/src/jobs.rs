//! Whisper and judge requests as jobs on queues (ADR 0004). The server's `QueuedStt` and `QueuedJudge` send a job and
//! wait for its reply through a `Dispatcher`; a `Worker` (the same binary in worker mode) takes the jobs and answers
//! them with the in-process `SpeechToText` and `Judge` the server uses on one machine. The messages are defined here.

use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant, SystemTime},
};

use anyhow::{anyhow, bail, Context};
use base64::{engine::general_purpose::STANDARD as BASE64, Engine};
use serde::{Deserialize, Serialize};
use tokio::sync::oneshot;
use tracing::{field::Empty, Instrument};

use crate::{
    logging::{self, JOB_LINE},
    services::{BoxFuture, Judge, JobQueue, Purpose, Received, SpeechToText},
};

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
    /// The id of the server request that sent it, for the worker's log lines (ADR 0027); empty for a job sent outside
    /// a request, or by a server from before request ids.
    #[serde(default)]
    pub req: String,
    pub reply_to: String,
    pub task: Task,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Task {
    /// `audio` is 16-bit little-endian PCM at `stt::SAMPLE_RATE`, in base64 (`encode_audio`).
    Transcribe { audio: String, hint: String },
    /// One `Judge::complete` call. A job from a server older than the reply limit has none: it gets
    /// `UNSET_MAX_TOKENS`.
    Complete {
        /// A job from a server older than the field has none: `Purpose::Unknown`.
        #[serde(default)]
        purpose: Purpose,
        prompt: String,
        schema: serde_json::Value,
        #[serde(default = "unset_max_tokens")]
        max_tokens: u32,
        /// Sent by the app's preparation (`prepare`), which nobody waits for: the judge worker runs these one at a
        /// time, next to its other jobs (ADR 0041). A job from a server older than the field is not.
        #[serde(default)]
        background: bool,
    },
    /// Answered at once: it only makes the queue's scaling start a worker (`WarmUp`).
    WarmUp,
}

/// The reply limit of a judge job that doesn't carry one: the largest limit the server sets.
const UNSET_MAX_TOKENS: u32 = crate::ADMIN_MAX_TOKENS;

fn unset_max_tokens() -> u32 {
    UNSET_MAX_TOKENS
}

impl Job {
    /// A judge job nobody waits for (ADR 0041).
    fn is_background(&self) -> bool {
        matches!(self.task, Task::Complete { background: true, .. })
    }
}

impl Task {
    /// The `kind` on the worker's line for the job (ADR 0027).
    fn kind(&self) -> &'static str {
        match self {
            Self::Transcribe { .. } => "transcribe",
            Self::Complete { purpose, .. } => purpose.as_str(),
            Self::WarmUp => "warm-up",
        }
    }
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
                    tracing::warn!("cannot read replies from {}: {e:#}", self.replies);
                    tokio::time::sleep(RECEIVE_RETRY).await;
                    continue;
                }
            };
            for Received { body, receipt, .. } in received {
                match serde_json::from_str::<Reply>(&body) {
                    Ok(reply) => self.hand_over(reply),
                    Err(e) => tracing::warn!("dropping a malformed reply: {e}"),
                }
                if let Err(e) = self.queue.delete(&self.replies, receipt).await {
                    tracing::warn!("cannot delete a reply: {e:#}");
                }
            }
        }
    }

    /// Deletes the reply queue, once no request waits for a reply any more (ADR 0004).
    pub async fn close(&self) {
        match self.queue.delete_queue(&self.replies).await {
            Ok(()) => tracing::info!("deleted the reply queue {}", self.replies),
            Err(e) => tracing::warn!("{e:#}"),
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
        self.run_for(jobs, task, self.timeout).await
    }

    /// `run`, waiting up to `timeout` instead of the dispatcher's own.
    pub async fn run_for(&self, jobs: &str, task: Task, timeout: Duration) -> anyhow::Result<String> {
        let id = format!("{:032x}", rand::random::<u128>());
        let (sender, reply) = oneshot::channel();
        self.lock().insert(id.clone(), sender);
        let job = Job { id: id.clone(), req: logging::current_request(), reply_to: self.replies.clone(), task };
        let body = serde_json::to_string(&job).context("cannot encode the job")?;
        let outcome = match self.queue.send(jobs, body).await {
            Ok(()) => tokio::time::timeout(timeout, reply).await,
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
            Err(_) => bail!("no reply from {jobs} within {timeout:?}"),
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
    /// The model the workers run (the server's OLLAMA_MODEL, set to the workers' own): it keys the text cache.
    pub model: String,
    /// How long to wait for a reply; `None`: the dispatcher's timeout.
    pub timeout: Option<Duration>,
    /// Its jobs are background jobs, which nobody waits for (ADR 0041).
    pub background: bool,
}

impl Judge for QueuedJudge {
    fn complete(&self, purpose: Purpose, prompt: String, schema: serde_json::Value, max_tokens: u32)
        -> BoxFuture<'_, anyhow::Result<String>> {
        let task = Task::Complete { purpose, prompt, schema, max_tokens, background: self.background };
        Box::pin(async move {
            match self.timeout {
                Some(timeout) => self.dispatcher.run_for(&self.jobs, task, timeout).await,
                None => self.dispatcher.run(&self.jobs, task).await,
            }
        })
    }

    fn model(&self) -> &str {
        &self.model
    }
}

/// The name of a queue, the last part of its URL (`https://sqs.<region>.amazonaws.com/<account>/<name>`).
fn queue_name(url: &str) -> &str {
    url.rsplit('/').next().unwrap_or(url)
}

/// This ECS task's id, the last part of its ARN, from the task metadata endpoint at `metadata_url`.
pub async fn task_id(http: &reqwest::Client, metadata_url: &str) -> anyhow::Result<String> {
    #[derive(Deserialize)]
    struct TaskMetadata {
        #[serde(rename = "TaskARN")]
        task_arn: String,
    }
    let url = format!("{metadata_url}/task");
    let response = http.get(&url).send().await.and_then(|r| r.error_for_status());
    let metadata: TaskMetadata = response.with_context(|| format!("cannot read {url}"))?.json().await?;
    Ok(queue_name(&metadata.task_arn).to_string())
}

/// How long a warm-up waits for its reply: long enough for a stopped judge's Fargate task to start, pull its image and
/// load its model (ADR 0038), so a cold start sends one warm-up, not one every `JOB_TIMEOUT`.
const WARM_UP_TIMEOUT: Duration = Duration::from_secs(8 * 60);
/// A queue whose warm-up was answered this recently still has a worker: it is shorter than the 15 minutes without a
/// job after which the idle alarm stops the workers (ADR 0004).
const ANSWERED_RECENTLY: Duration = Duration::from_secs(10 * 60);

/// Wakes the workers when a game opens (ADR 0004): a job on each queue makes its scaling start a worker while the
/// player reads the first question. One warm-up per queue at a time, so a burst of new games sends no pile of them.
pub struct WarmUp {
    dispatcher: Arc<Dispatcher>,
    queues: Vec<WarmUpQueue>,
}

struct WarmUpQueue {
    jobs: String,
    /// A warm-up sent here still waits for its reply.
    pending: AtomicBool,
    /// When a worker last answered a warm-up sent here.
    answered: Mutex<Option<Instant>>,
}

impl WarmUp {
    pub fn new(dispatcher: Arc<Dispatcher>, queues: Vec<String>) -> Arc<Self> {
        let queues = queues.into_iter().map(|jobs| WarmUpQueue { jobs, pending: false.into(), answered: None.into() });
        Arc::new(Self { dispatcher, queues: queues.collect() })
    }

    /// Sends the warm-up jobs in the background.
    pub fn send(self: &Arc<Self>) {
        for i in 0..self.queues.len() {
            if self.queues[i].pending.swap(true, Ordering::Relaxed) {
                continue;
            }
            let this = self.clone();
            tokio::spawn(async move {
                let queue = &this.queues[i];
                match this.dispatcher.run_for(&queue.jobs, Task::WarmUp, WARM_UP_TIMEOUT).await {
                    Ok(_) => *queue.answered.lock().unwrap_or_else(|p| p.into_inner()) = Some(Instant::now()),
                    Err(e) => tracing::warn!("warm-up: {e:#}"),
                }
                queue.pending.store(false, Ordering::Relaxed);
            });
        }
    }

    /// A worker answered a warm-up sent to `jobs` within `ANSWERED_RECENTLY`, so one is up and has its model loaded.
    pub fn answered_recently(&self, jobs: &str) -> bool {
        let queue = self.queues.iter().find(|q| q.jobs == jobs);
        let answered = queue.and_then(|q| *q.answered.lock().unwrap_or_else(|p| p.into_inner()));
        answered.is_some_and(|at| at.elapsed() < ANSWERED_RECENTLY)
    }
}

/// Background jobs a judge worker holds at most (running or waiting for their turn) before a slot that takes one more
/// runs it itself, waiting for its turn too. The app sends one background job at a time, so only leftovers of an
/// earlier app task make more than one; this bounds how long one waits in hand, well within the job queue's visibility
/// timeout (infra/envs/test/queues.tf).
const MAX_BACKGROUND_IN_HAND: usize = 4;

/// Takes jobs from a queue and answers them with what it was given; a job it has nothing for gets an error reply.
pub struct Worker {
    /// Which worker this is (`whisper`, `judge`), the dimension of its job metrics (ADR 0027).
    pub name: &'static str,
    pub stt: Option<Box<dyn SpeechToText>>,
    pub judge: Option<Box<dyn Judge>>,
    /// Answers the background jobs instead of `judge` when set (ADR 0043).
    pub background_judge: Option<Box<dyn Judge>>,
    /// Replies go only to queues whose name starts with this, the environment's reply prefix (ADR 0004).
    pub reply_prefix: String,
    /// How many jobs other than background jobs it answers at once (ADR 0026).
    pub jobs_at_once: usize,
}

/// A worker's background jobs (ADR 0041).
#[derive(Default)]
struct Background {
    /// Held while one runs, so they run one at a time.
    turn: tokio::sync::Mutex<()>,
    /// How many are in hand, running or waiting for their turn.
    in_hand: AtomicUsize,
}

/// Counts a background job in hand until it is dropped, even if the job panics.
struct InHand<'a>(&'a AtomicUsize);

impl Drop for InHand<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

/// A job taken from a queue.
struct Taken {
    job: serde_json::Result<Job>,
    receipt: String,
    sent_at: Option<SystemTime>,
}

impl From<Received> for Taken {
    fn from(Received { body, receipt, sent_at }: Received) -> Self {
        Self { job: serde_json::from_str(&body), receipt, sent_at }
    }
}

impl Taken {
    fn is_background(&self) -> bool {
        self.job.as_ref().is_ok_and(Job::is_background)
    }
}

impl Worker {
    /// Answers the jobs on `jobs`, up to `jobs_at_once` at a time plus one background job (ADR 0041), until
    /// `stopping` is set; the jobs in hand are finished first. Each slot takes one job per receive, which leaves the
    /// others to other workers and keeps each job well within the visibility timeout.
    pub async fn serve(self: Arc<Self>, queue: Arc<dyn JobQueue>, jobs: String, stopping: Arc<AtomicBool>) {
        let background = Arc::new(Background::default());
        let mut slots = tokio::task::JoinSet::new();
        for slot in 0..self.jobs_at_once.max(1) {
            let (worker, queue, jobs) = (self.clone(), queue.clone(), jobs.clone());
            let (stopping, background) = (stopping.clone(), background.clone());
            slots.spawn(async move { worker.serve_one_at_a_time(slot, queue, jobs, &stopping, background).await });
        }
        while let Some(slot) = slots.join_next().await {
            if let Err(e) = slot {
                tracing::error!("a job slot of {jobs} died: {e}");
            }
        }
    }

    /// The `slot` on the job line of a background job: the one after the slots.
    fn background_slot(&self) -> usize {
        self.jobs_at_once.max(1)
    }

    /// Takes one job at a time and answers it, except a background job: that one waits for its turn on its own while
    /// the slot takes the next job, so a verdict always finds the slot free.
    async fn serve_one_at_a_time(
        self: Arc<Self>,
        slot: usize,
        queue: Arc<dyn JobQueue>,
        jobs: String,
        stopping: &AtomicBool,
        background: Arc<Background>,
    ) {
        let mut waiting = tokio::task::JoinSet::new();
        while !stopping.load(Ordering::Relaxed) {
            match queue.receive(&jobs, 1).await {
                Ok(received) => {
                    for taken in received.into_iter().map(Taken::from) {
                        if !taken.is_background() {
                            self.answer(slot, queue.as_ref(), &jobs, taken).await;
                            continue;
                        }
                        let in_hand = background.in_hand.fetch_add(1, Ordering::Relaxed) + 1;
                        let (worker, queue, jobs, background) =
                            (self.clone(), queue.clone(), jobs.clone(), background.clone());
                        let job = async move {
                            let _in_hand = InHand(&background.in_hand);
                            let _turn = background.turn.lock().await;
                            worker.answer(worker.background_slot(), queue.as_ref(), &jobs, taken).await;
                        };
                        if in_hand > MAX_BACKGROUND_IN_HAND {
                            job.await;
                        } else {
                            waiting.spawn(job);
                        }
                    }
                }
                Err(e) => {
                    tracing::warn!("cannot take jobs from {jobs}: {e:#}");
                    tokio::time::sleep(RECEIVE_RETRY).await;
                }
            }
            while let Some(done) = waiting.try_join_next() {
                log_if_died(&jobs, done);
            }
        }
        while let Some(done) = waiting.join_next().await {
            log_if_died(&jobs, done);
        }
    }

    /// Replies and deletes the job, and logs one line for it (ADR 0027): its kind, the slot that took it (`slot`), how
    /// long it waited in the queue and ran, the LLM's token counts and times for a judge job, and ok or the error.
    /// A reply that cannot be sent (its server is gone) is dropped and the job still counts as done (ADR 0004); a
    /// worker that dies mid-job leaves it to come back for another try.
    async fn answer(&self, slot: usize, queue: &dyn JobQueue, jobs: &str, taken: Taken) {
        let Taken { job, receipt, sent_at } = taken;
        let queued = sent_at.and_then(|sent_at| SystemTime::now().duration_since(sent_at).ok()).map(logging::secs);
        match job {
            Ok(job) => {
                // the LLM's numbers are recorded by `llm::HttpLlm` while the job runs
                let span = tracing::info_span!(
                    "job",
                    id = %job.id,
                    req = %job.req,
                    kind = job.task.kind(),
                    slot,
                    prompt_tokens = Empty,
                    cached_tokens = Empty,
                    generated_tokens = Empty,
                    prompt_time = Empty,
                    generation_time = Empty,
                );
                let worker = self.name;
                let started = Instant::now();
                let result = self.run(job.task).instrument(span.clone()).await;
                let ran = logging::secs(started.elapsed());
                let outcome = match result {
                    Ok(text) => {
                        span.in_scope(|| tracing::info!(worker, queued, ran, result = "ok", "{JOB_LINE}"));
                        Outcome::Text(text)
                    }
                    Err(e) => {
                        let error = format!("{e:#}");
                        span.in_scope(|| tracing::error!(worker, queued, ran, result = "failed", error, "{JOB_LINE}"));
                        Outcome::Error(error)
                    }
                };
                let reply = serde_json::to_string(&Reply { id: job.id, outcome }).expect("a reply always encodes");
                if !queue_name(&job.reply_to).starts_with(&self.reply_prefix) {
                    tracing::warn!("not replying to {}: outside {}*", job.reply_to, self.reply_prefix);
                } else if let Err(e) = queue.send(&job.reply_to, reply).await {
                    tracing::warn!("cannot reply to {}: {e:#}", job.reply_to);
                }
            }
            Err(e) => tracing::warn!("dropping a malformed job: {e}"),
        }
        if let Err(e) = queue.delete(jobs, receipt).await {
            tracing::warn!("cannot delete a job: {e:#}");
        }
    }

    async fn run(&self, task: Task) -> anyhow::Result<String> {
        match task {
            Task::Transcribe { audio, hint } => {
                let stt = self.stt.as_ref().context("this worker does not transcribe")?;
                stt.transcribe(decode_audio(&audio)?, hint).await
            }
            Task::Complete { purpose, prompt, schema, max_tokens, background } => {
                let background_judge = self.background_judge.as_ref().filter(|_| background);
                let judge = background_judge.or(self.judge.as_ref()).context("this worker does not judge")?;
                judge.complete(purpose, prompt, schema, max_tokens).await
            }
            Task::WarmUp => Ok(String::new()),
        }
    }
}

/// Logs a background job of `jobs` that panicked.
fn log_if_died(jobs: &str, done: Result<(), tokio::task::JoinError>) {
    if let Err(e) = done {
        tracing::error!("a background job of {jobs} died: {e}");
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
        let Some(messages) = queues.get_mut(queue) else { return Vec::new() };
        let n = max.min(messages.len());
        messages.drain(..n).map(|body| Received { body, receipt: String::new(), sent_at: None }).collect()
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

    fn create_reply_queue<'a>(&'a self, name: &'a str, _: &'a str) -> BoxFuture<'a, anyhow::Result<String>> {
        let url = format!("memory/{name}");
        self.0.lock().unwrap().insert(url.clone(), Default::default());
        Box::pin(async { Ok(url) })
    }

    fn delete_queue<'a>(&'a self, queue: &'a str) -> BoxFuture<'a, anyhow::Result<()>> {
        self.0.lock().unwrap().remove(queue);
        Box::pin(async { Ok(()) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const JOBS: &str = "jobs";
    const PREFIX: &str = "mnemozyne-t-replies-";
    const REPLIES: &str = "memory/mnemozyne-t-replies-1";

    /// Says how many samples it heard, and the hint, so a test sees what travelled.
    struct CountingStt;

    impl SpeechToText for CountingStt {
        fn transcribe(&self, audio: Vec<f32>, hint: String) -> BoxFuture<'_, anyhow::Result<String>> {
            Box::pin(async move { Ok(format!("{} {hint}", audio.len())) })
        }
    }

    /// The reply limit the tests' judge jobs carry.
    const MAX_TOKENS: u32 = 64;

    /// The prompt EchoJudge never answers, standing in for a slow job.
    const HANG: &str = "hang";

    /// Echoes the prompt, fails when it is empty and never answers HANG.
    struct EchoJudge;

    impl Judge for EchoJudge {
        fn complete(&self, _: Purpose, prompt: String, _: serde_json::Value, _: u32)
            -> BoxFuture<'_, anyhow::Result<String>> {
            Box::pin(async move {
                match prompt.as_str() {
                    "" => bail!("empty prompt"),
                    HANG => std::future::pending().await,
                    _ => Ok(prompt),
                }
            })
        }

        fn model(&self) -> &str {
            "echo"
        }
    }

    /// A judge job with the prompt "p".
    fn verdict_task() -> Task {
        let (schema, max_tokens) = (serde_json::json!({}), MAX_TOKENS);
        Task::Complete { purpose: Purpose::Verdict, prompt: "p".into(), schema, max_tokens, background: false }
    }

    /// A judge on the tests' queue, whose jobs are `background` jobs.
    fn queued_judge(dispatcher: Arc<Dispatcher>, timeout: Option<Duration>, background: bool) -> QueuedJudge {
        QueuedJudge { dispatcher, jobs: JOBS.into(), model: "m".into(), timeout, background }
    }

    fn echo_worker() -> Worker {
        let judge: Option<Box<dyn Judge>> = Some(Box::new(EchoJudge));
        let reply_prefix = PREFIX.into();
        Worker { name: "judge", stt: None, judge, background_judge: None, reply_prefix, jobs_at_once: 1 }
    }

    /// A server side and one worker with `worker`'s services, sharing in-memory queues.
    fn start(worker: Worker, timeout: Duration) -> Arc<Dispatcher> {
        let queue = Arc::new(MemoryQueue::default());
        let stopping = Arc::new(AtomicBool::new(false));
        tokio::spawn(Arc::new(worker).serve(queue.clone(), JOBS.into(), stopping));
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
        let job = Job { id: "1".into(), req: String::new(), reply_to: "r".into(), task };
        assert!(serde_json::to_string(&job).unwrap().len() < SQS_MAX_MESSAGE_BYTES);
    }

    #[test]
    fn messages_have_a_stable_json_shape() {
        let task = verdict_task();
        let job = Job { id: "7".into(), req: "q".into(), reply_to: "r".into(), task };
        let task = serde_json::json!({
            "kind": "complete", "purpose": "verdict", "prompt": "p", "schema": {}, "max_tokens": MAX_TOKENS,
            "background": false
        });
        let expected = serde_json::json!({ "id": "7", "req": "q", "reply_to": "r", "task": task });
        assert_eq!(serde_json::to_value(&job).unwrap(), expected);
        let reply = Reply { id: "7".into(), outcome: Outcome::Text("t".into()) };
        assert_eq!(serde_json::to_value(&reply).unwrap(), serde_json::json!({ "id": "7", "outcome": { "text": "t" } }));
    }

    #[test]
    fn a_job_without_a_request_id_gets_an_empty_one() {
        let old = serde_json::json!({ "id": "7", "reply_to": "r", "task": { "kind": "warm_up" } });
        assert_eq!(serde_json::from_value::<Job>(old).unwrap().req, "");
    }

    #[test]
    fn a_judge_job_without_a_reply_limit_or_purpose_gets_the_largest_limit_and_an_unknown_purpose() {
        let old = serde_json::json!({ "kind": "complete", "prompt": "p", "schema": {} });
        let task: Task = serde_json::from_value(old).unwrap();
        let (schema, max_tokens) = (serde_json::json!({}), UNSET_MAX_TOKENS);
        let purpose = Purpose::Unknown;
        let expected = Task::Complete { purpose, prompt: "p".into(), schema, max_tokens, background: false };
        assert_eq!(task, expected);
        assert_eq!(task.kind(), "llm");
    }

    #[test]
    fn a_judge_job_with_a_purpose_this_worker_does_not_know_has_an_unknown_purpose() {
        let newer = serde_json::json!({ "kind": "complete", "purpose": "from_the_future", "prompt": "p", "schema": {} });
        let Task::Complete { purpose, .. } = serde_json::from_value(newer).unwrap() else { panic!("not a judge job") };
        assert_eq!(purpose, Purpose::Unknown);
    }

    #[test]
    fn a_job_is_logged_with_the_kind_of_its_task() {
        assert_eq!(verdict_task().kind(), "verdict");
        assert_eq!(Task::Transcribe { audio: String::new(), hint: String::new() }.kind(), "transcribe");
        assert_eq!(Task::WarmUp.kind(), "warm-up");
    }

    #[tokio::test]
    async fn queued_judge_and_stt_get_the_workers_answers() {
        let worker = Worker { stt: Some(Box::new(CountingStt)), ..echo_worker() };
        let dispatcher = start(worker, JOB_TIMEOUT);
        let judge = queued_judge(dispatcher.clone(), None, false);
        let stt = QueuedStt { dispatcher, jobs: JOBS.into() };
        let verdict = judge.complete(Purpose::Verdict, "ok?".into(), serde_json::json!({}), MAX_TOKENS);
        let (verdict, transcript) = tokio::join!(verdict, stt.transcribe(vec![0.1; 3], "hint".into()));
        assert_eq!(verdict.unwrap(), "ok?");
        assert_eq!(transcript.unwrap(), "3 hint");
    }

    #[tokio::test]
    async fn a_worker_with_two_slots_answers_a_job_while_another_is_stuck() {
        let dispatcher = start(Worker { jobs_at_once: 2, ..echo_worker() }, JOB_TIMEOUT);
        let judge = queued_judge(dispatcher, None, false);
        let stuck = judge.complete(Purpose::Verdict, HANG.into(), serde_json::json!({}), MAX_TOKENS);
        let quick = async {
            tokio::time::sleep(Duration::from_millis(50)).await;
            judge.complete(Purpose::Verdict, "quick".into(), serde_json::json!({}), MAX_TOKENS).await
        };
        tokio::select! {
            _ = stuck => panic!("the stuck job was answered"),
            reply = tokio::time::timeout(Duration::from_secs(5), quick) => {
                assert_eq!(reply.expect("the quick job waited behind the stuck one").unwrap(), "quick")
            }
        }
    }

    /// Sends a speech job with `prompt` through `judge` after `delay`, so the jobs reach the worker in a known order.
    async fn complete_after(judge: &QueuedJudge, delay: u64, prompt: &str) -> anyhow::Result<String> {
        tokio::time::sleep(Duration::from_millis(delay)).await;
        judge.complete(Purpose::Speech, prompt.into(), serde_json::json!({}), MAX_TOKENS).await
    }

    #[tokio::test]
    async fn a_background_job_leaves_the_slot_free_for_a_verdict() {
        let dispatcher = start(echo_worker(), JOB_TIMEOUT);
        let background = queued_judge(dispatcher.clone(), None, true);
        let verdicts = queued_judge(dispatcher, None, false);
        let quick = async {
            tokio::time::sleep(Duration::from_millis(50)).await;
            verdicts.complete(Purpose::Verdict, "quick".into(), serde_json::json!({}), MAX_TOKENS).await
        };
        tokio::select! {
            _ = complete_after(&background, 0, HANG) => panic!("the stuck job was answered"),
            reply = tokio::time::timeout(Duration::from_secs(5), quick) => {
                assert_eq!(reply.expect("the verdict waited behind the background job").unwrap(), "quick")
            }
        }
    }

    /// Answers every prompt with "background".
    struct BackgroundJudge;

    impl Judge for BackgroundJudge {
        fn complete(&self, _: Purpose, _: String, _: serde_json::Value, _: u32)
            -> BoxFuture<'_, anyhow::Result<String>> {
            Box::pin(async { Ok("background".to_string()) })
        }

        fn model(&self) -> &str {
            "background"
        }
    }

    #[tokio::test]
    async fn background_jobs_go_to_the_background_judge_and_the_others_to_the_judge() {
        let background_judge: Option<Box<dyn Judge>> = Some(Box::new(BackgroundJudge));
        let dispatcher = start(Worker { background_judge, ..echo_worker() }, JOB_TIMEOUT);
        let background = queued_judge(dispatcher.clone(), None, true);
        let foreground = queued_judge(dispatcher, None, false);
        assert_eq!(complete_after(&background, 0, "p").await.unwrap(), "background");
        assert_eq!(complete_after(&foreground, 0, "p").await.unwrap(), "p");
    }

    #[tokio::test]
    async fn background_jobs_run_one_at_a_time() {
        let dispatcher = start(Worker { jobs_at_once: 2, ..echo_worker() }, JOB_TIMEOUT);
        let background = queued_judge(dispatcher, None, true);
        let waited = tokio::time::timeout(Duration::from_millis(500), async {
            tokio::join!(complete_after(&background, 0, HANG), complete_after(&background, 50, "next"))
        });
        assert!(waited.await.is_err(), "a background job ran next to another");
    }

    #[tokio::test]
    async fn a_failed_job_comes_back_as_an_error() {
        let dispatcher = start(echo_worker(), JOB_TIMEOUT);
        let judge = queued_judge(dispatcher.clone(), None, false);
        let failed = judge.complete(Purpose::Verdict, String::new(), serde_json::json!({}), MAX_TOKENS).await;
        let failed = failed.unwrap_err();
        assert!(failed.to_string().contains("empty prompt"));
        let stt = QueuedStt { dispatcher, jobs: JOBS.into() };
        assert!(stt.transcribe(vec![], String::new()).await.unwrap_err().to_string().contains("does not transcribe"));
    }

    #[tokio::test]
    async fn no_worker_means_a_timeout_and_a_late_reply_is_dropped() {
        let queue = Arc::new(MemoryQueue::default());
        let dispatcher = Dispatcher::start(queue.clone(), REPLIES.into(), Duration::from_millis(20));
        let judge = queued_judge(dispatcher.clone(), None, false);
        let failed = judge.complete(Purpose::Verdict, "p".into(), serde_json::json!({}), MAX_TOKENS).await.unwrap_err();
        assert!(failed.to_string().contains("no reply"));
        let job: Job = serde_json::from_str(&queue.take(JOBS, 1).pop().unwrap().body).unwrap();
        assert_eq!(job.reply_to, REPLIES);
        dispatcher.hand_over(Reply { id: job.id, outcome: Outcome::Text("late".into()) });
        assert!(dispatcher.lock().is_empty());
    }

    #[tokio::test]
    async fn a_job_sent_in_a_request_carries_its_id() {
        let queue = Arc::new(MemoryQueue::default());
        let dispatcher = Dispatcher::start(queue.clone(), REPLIES.into(), Duration::from_millis(20));
        let _ = logging::in_request("abc".into(), dispatcher.run(JOBS, Task::WarmUp)).await;
        let job: Job = serde_json::from_str(&queue.take(JOBS, 1).pop().unwrap().body).unwrap();
        assert_eq!(job.req, "abc");
    }

    #[tokio::test]
    async fn a_judge_with_its_own_timeout_waits_longer_than_the_dispatcher() {
        let queue = Arc::new(MemoryQueue::default());
        let dispatcher = Dispatcher::start(queue.clone(), REPLIES.into(), Duration::from_millis(20));
        let timeout = Some(Duration::from_secs(5));
        let judge = queued_judge(dispatcher.clone(), timeout, false);
        let late_reply = async {
            tokio::time::sleep(Duration::from_millis(100)).await;
            let job: Job = serde_json::from_str(&queue.take(JOBS, 1).pop().unwrap().body).unwrap();
            dispatcher.hand_over(Reply { id: job.id, outcome: Outcome::Text("late".into()) });
        };
        let reply = judge.complete(Purpose::Verdict, "p".into(), serde_json::json!({}), MAX_TOKENS);
        let (reply, ()) = tokio::join!(reply, late_reply);
        assert_eq!(reply.unwrap(), "late");
    }

    #[tokio::test]
    async fn a_worker_replies_only_to_the_environments_queues() {
        let queue = MemoryQueue::default();
        let task = verdict_task;
        for reply_to in [REPLIES, "memory/mnemozyne-prod-replies-1", "memory/other"] {
            let job = Job { id: "1".into(), req: String::new(), reply_to: reply_to.into(), task: task() };
            queue.send(JOBS, serde_json::to_string(&job).unwrap()).await.unwrap();
            let received = queue.take(JOBS, 1).pop().unwrap();
            echo_worker().answer(0, &queue, JOBS, received.into()).await;
        }
        assert_eq!(queue.take(REPLIES, 10).len(), 1);
        assert!(queue.take("memory/mnemozyne-prod-replies-1", 10).is_empty());
        assert!(queue.take("memory/other", 10).is_empty());
    }

    #[test]
    fn a_queue_is_named_by_the_end_of_its_url_and_a_task_by_the_end_of_its_arn() {
        let url = "https://sqs.eu-north-1.amazonaws.com/1/mnemozyne-test-replies-ab";
        assert_eq!(queue_name(url), "mnemozyne-test-replies-ab");
        assert_eq!(queue_name("arn:aws:ecs:eu-north-1:1:task/mnemozyne-test/0f1e"), "0f1e");
    }

    #[tokio::test]
    async fn a_stopping_worker_takes_no_more_jobs() {
        let queue = Arc::new(MemoryQueue::default());
        let task = verdict_task();
        let job = Job { id: "1".into(), req: String::new(), reply_to: REPLIES.into(), task };
        queue.send(JOBS, serde_json::to_string(&job).unwrap()).await.unwrap();
        let worker = Worker { jobs_at_once: 2, ..echo_worker() };
        Arc::new(worker).serve(queue.clone(), JOBS.into(), Arc::new(AtomicBool::new(true))).await;
        assert_eq!(queue.take(JOBS, 10).len(), 1);
    }

    #[tokio::test]
    async fn closing_deletes_the_reply_queue() {
        let queue = Arc::new(MemoryQueue::default());
        let replies = queue.create_reply_queue("mnemozyne-t-replies-1", "t").await.unwrap();
        assert_eq!(replies, REPLIES);
        Dispatcher::start(queue.clone(), replies, JOB_TIMEOUT).close().await;
        assert!(!queue.0.lock().unwrap().contains_key(REPLIES));
    }

    #[tokio::test]
    async fn a_warm_up_sends_one_job_per_queue_until_it_is_answered() {
        let queue = Arc::new(MemoryQueue::default());
        let dispatcher = Dispatcher::start(queue.clone(), REPLIES.into(), JOB_TIMEOUT);
        let warm_up = WarmUp::new(dispatcher, vec!["w".into(), "j".into()]);
        warm_up.send();
        warm_up.send();
        tokio::time::sleep(MemoryQueue::POLL).await;
        for jobs in ["w", "j"] {
            let mut sent = queue.take(jobs, 10);
            assert_eq!(sent.len(), 1, "{jobs}");
            let job = sent.pop().unwrap();
            assert_eq!(serde_json::from_str::<Job>(&job.body).unwrap().task, Task::WarmUp);
            echo_worker().answer(0, queue.as_ref(), jobs, job.into()).await;
        }
        tokio::time::sleep(MemoryQueue::WAIT).await;
        warm_up.send();
        tokio::time::sleep(MemoryQueue::POLL).await;
        assert_eq!(queue.take("w", 10).len(), 1);
    }

    #[tokio::test]
    async fn a_queue_counts_as_up_once_its_warm_up_is_answered() {
        let queue = Arc::new(MemoryQueue::default());
        let dispatcher = Dispatcher::start(queue.clone(), REPLIES.into(), JOB_TIMEOUT);
        let warm_up = WarmUp::new(dispatcher, vec!["w".into(), "j".into()]);
        warm_up.send();
        tokio::time::sleep(MemoryQueue::POLL).await;
        assert!(!warm_up.answered_recently("j"));
        let job = queue.take("j", 10).pop().unwrap();
        echo_worker().answer(0, queue.as_ref(), "j", job.into()).await;
        tokio::time::sleep(MemoryQueue::WAIT).await;
        assert!(warm_up.answered_recently("j"));
        assert!(!warm_up.answered_recently("w"));
        assert!(!warm_up.answered_recently("unknown"));
    }
}
