//! `JobQueue` on Amazon SQS (ADR 0004): jobs go on `whisper-jobs` / `judge-jobs`, workers answer on `replies`.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{anyhow, bail, Context};
use async_trait::async_trait;
use aws_sdk_sqs::Client;
use serde::{Deserialize, Serialize};
use tokio::sync::oneshot;

use crate::queue::{Delivery, Job, JobQueue, Queue, Reply};

/// SQS long polling allows at most 20 seconds.
const MAX_LONG_POLL: Duration = Duration::from_secs(20);
/// Pause before polling again after the reply queue failed.
const REPLY_POLL_RETRY: Duration = Duration::from_secs(2);

#[derive(Debug, Clone)]
pub struct QueueUrls {
    pub whisper: String,
    pub judge: String,
    pub replies: String,
}

#[derive(Serialize, Deserialize)]
struct JobMessage {
    id: String,
    job: Job,
}

#[derive(Serialize, Deserialize)]
struct ReplyMessage {
    id: String,
    reply: Reply,
}

type Waiting = Mutex<HashMap<String, oneshot::Sender<Reply>>>;

pub struct SqsQueue {
    client: Client,
    urls: QueueUrls,
    waiting: Arc<Waiting>,
}

impl SqsQueue {
    /// Connects with the default AWS credentials and starts reading the reply queue. Must run inside a tokio runtime.
    pub async fn connect(urls: QueueUrls) -> Self {
        let sdk = aws_config::load_from_env().await;
        let client = Client::new(&sdk);
        let waiting = Arc::new(Waiting::default());
        tokio::spawn(read_replies(client.clone(), urls.replies.clone(), waiting.clone()));
        Self { client, urls, waiting }
    }

    fn url(&self, queue: Queue) -> &str {
        match queue {
            Queue::Whisper => &self.urls.whisper,
            Queue::Judge => &self.urls.judge,
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, oneshot::Sender<Reply>>> {
        self.waiting.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// Hands every reply to the `submit` call waiting for it; replies nobody waits for any more are dropped.
async fn read_replies(client: Client, url: String, waiting: Arc<Waiting>) {
    loop {
        match receive(&client, &url, MAX_LONG_POLL).await {
            Ok(Some((body, receipt))) => {
                match serde_json::from_str::<ReplyMessage>(&body) {
                    Ok(message) => {
                        let tx = waiting.lock().unwrap_or_else(|p| p.into_inner()).remove(&message.id);
                        if let Some(tx) = tx {
                            tx.send(message.reply).ok();
                        }
                    }
                    Err(e) => eprintln!("dropping unreadable reply: {e:#}"),
                }
                if let Err(e) = delete(&client, &url, &receipt).await {
                    eprintln!("deleting a reply failed: {e:#}");
                }
            }
            Ok(None) => {}
            Err(e) => {
                eprintln!("reading replies failed: {e:#}");
                tokio::time::sleep(REPLY_POLL_RETRY).await;
            }
        }
    }
}

/// One message (body, receipt handle) or `None` after `wait` without any.
async fn receive(client: &Client, url: &str, wait: Duration) -> anyhow::Result<Option<(String, String)>> {
    let wait_seconds = wait.min(MAX_LONG_POLL).as_secs() as i32;
    let out = client.receive_message().queue_url(url).max_number_of_messages(1).wait_time_seconds(wait_seconds)
        .send().await.context("receiving from SQS")?;
    let Some(message) = out.messages.unwrap_or_default().into_iter().next() else { return Ok(None) };
    match (message.body, message.receipt_handle) {
        (Some(body), Some(receipt)) => Ok(Some((body, receipt))),
        _ => bail!("SQS message without body or receipt handle"),
    }
}

async fn delete(client: &Client, url: &str, receipt: &str) -> anyhow::Result<()> {
    client.delete_message().queue_url(url).receipt_handle(receipt).send().await.context("deleting from SQS")?;
    Ok(())
}

#[async_trait]
impl JobQueue for SqsQueue {
    async fn submit(&self, queue: Queue, job: Job, timeout: Duration) -> anyhow::Result<String> {
        let id = format!("{:032x}", rand::random::<u128>());
        let body = serde_json::to_string(&JobMessage { id: id.clone(), job })?;
        let (tx, rx) = oneshot::channel();
        self.lock().insert(id.clone(), tx);
        let sent = self.client.send_message().queue_url(self.url(queue)).message_body(body).send().await;
        if let Err(e) = sent {
            self.lock().remove(&id);
            return Err(anyhow!(e).context("sending to SQS"));
        }
        let reply = tokio::time::timeout(timeout, rx).await;
        self.lock().remove(&id);
        match reply {
            Ok(Ok(Reply::Text(text))) => Ok(text),
            Ok(Ok(Reply::Failed(why))) => bail!("worker failed: {why}"),
            Ok(Err(_)) => Err(anyhow!("reply channel closed")),
            Err(_) => Err(anyhow!("no reply within {timeout:?}")),
        }
    }

    async fn next_job(&self, queue: Queue, wait: Duration) -> anyhow::Result<Option<Delivery>> {
        let Some((body, receipt)) = receive(&self.client, self.url(queue), wait).await? else { return Ok(None) };
        let JobMessage { id, job } = serde_json::from_str(&body).context("reading a job message")?;
        Ok(Some(Delivery { queue, id, job, receipt }))
    }

    async fn complete(&self, delivery: Delivery, reply: Reply) -> anyhow::Result<()> {
        let body = serde_json::to_string(&ReplyMessage { id: delivery.id, reply })?;
        self.client.send_message().queue_url(&self.urls.replies).message_body(body).send().await
            .context("sending the reply to SQS")?;
        delete(&self.client, self.url(delivery.queue), &delivery.receipt).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn job_message_round_trips_through_json() {
        let message = JobMessage { id: "a1".into(), job: Job::Transcribe { audio: vec![0.5, -0.25], hint: "h".into() } };
        let back: JobMessage = serde_json::from_str(&serde_json::to_string(&message).unwrap()).unwrap();
        assert_eq!(back.id, "a1");
        assert_eq!(back.job, message.job);
    }

    #[test]
    fn reply_message_round_trips_through_json() {
        let message = ReplyMessage { id: "b2".into(), reply: Reply::Failed("boom".into()) };
        let back: ReplyMessage = serde_json::from_str(&serde_json::to_string(&message).unwrap()).unwrap();
        assert_eq!(back.id, "b2");
        assert_eq!(back.reply, Reply::Failed("boom".into()));
    }
}
