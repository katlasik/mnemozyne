//! The `JobQueue` on AWS: SQS, with credentials and region from the environment (the ECS task role).

use std::time::{Duration, SystemTime};

use anyhow::Context;
use aws_sdk_sqs::{
    operation::delete_queue::DeleteQueueError,
    types::{MessageSystemAttributeName, QueueAttributeName},
    Client,
};

use crate::services::{BoxFuture, JobQueue, Received};

/// Long polling (ADR 0004): a receive waits this long for a message before returning none.
const WAIT_SECS: i32 = 20;
/// The most SQS hands out per receive.
const MAX_MESSAGES: usize = 10;
/// A reply nobody took within this time is of no use: its request has long timed out (ADR 0004).
const REPLY_RETENTION_SECS: &str = "300";

pub struct Sqs(Client);

/// A message's SentTimestamp attribute (milliseconds since the epoch) as a time.
fn sent_time(millis: &str) -> Option<SystemTime> {
    Some(SystemTime::UNIX_EPOCH + Duration::from_millis(millis.parse().ok()?))
}

impl Sqs {
    pub async fn from_env() -> Self {
        Self(Client::new(&aws_config::load_from_env().await))
    }
}

impl JobQueue for Sqs {
    fn send<'a>(&'a self, queue: &'a str, body: String) -> BoxFuture<'a, anyhow::Result<()>> {
        Box::pin(async move {
            self.0.send_message().queue_url(queue).message_body(body).send().await.context("SQS send failed")?;
            Ok(())
        })
    }

    fn receive<'a>(&'a self, queue: &'a str, max: usize) -> BoxFuture<'a, anyhow::Result<Vec<Received>>> {
        Box::pin(async move {
            let out = self
                .0
                .receive_message()
                .queue_url(queue)
                .max_number_of_messages(max.clamp(1, MAX_MESSAGES) as i32)
                .wait_time_seconds(WAIT_SECS)
                .message_system_attribute_names(MessageSystemAttributeName::SentTimestamp)
                .send()
                .await
                .context("SQS receive failed")?;
            Ok(out
                .messages
                .unwrap_or_default()
                .into_iter()
                .map(|m| {
                    let sent_at = m.attributes.as_ref().and_then(|a| a.get(&MessageSystemAttributeName::SentTimestamp));
                    Received {
                        sent_at: sent_at.map(String::as_str).and_then(sent_time),
                        body: m.body.unwrap_or_default(),
                        receipt: m.receipt_handle.unwrap_or_default(),
                    }
                })
                .collect())
        })
    }

    fn delete<'a>(&'a self, queue: &'a str, receipt: String) -> BoxFuture<'a, anyhow::Result<()>> {
        Box::pin(async move {
            self.0.delete_message().queue_url(queue).receipt_handle(receipt).send().await.context("SQS delete failed")?;
            Ok(())
        })
    }

    fn create_reply_queue<'a>(&'a self, name: &'a str, env: &'a str) -> BoxFuture<'a, anyhow::Result<String>> {
        Box::pin(async move {
            let out = self
                .0
                .create_queue()
                .queue_name(name)
                .attributes(QueueAttributeName::MessageRetentionPeriod, REPLY_RETENTION_SECS)
                .attributes(QueueAttributeName::ReceiveMessageWaitTimeSeconds, WAIT_SECS.to_string())
                .attributes(QueueAttributeName::SqsManagedSseEnabled, "true")
                .tags("Environment", env)
                .send()
                .await
                .with_context(|| format!("cannot create the reply queue {name}"))?;
            out.queue_url.context("SQS returned no URL for the new queue")
        })
    }

    fn delete_queue<'a>(&'a self, queue: &'a str) -> BoxFuture<'a, anyhow::Result<()>> {
        Box::pin(async move {
            match self.0.delete_queue().queue_url(queue).send().await {
                Ok(_) => Ok(()),
                Err(e) if matches!(e.as_service_error(), Some(DeleteQueueError::QueueDoesNotExist(_))) => Ok(()),
                Err(e) => Err(e).with_context(|| format!("cannot delete the queue {queue}")),
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sent_timestamp_is_read_as_milliseconds_since_the_epoch() {
        assert_eq!(sent_time("1500"), Some(SystemTime::UNIX_EPOCH + Duration::from_millis(1500)));
        assert_eq!(sent_time("soon"), None);
    }
}
