//! The `JobQueue` on AWS: SQS, with credentials and region from the environment (the ECS task role).

use anyhow::Context;
use aws_sdk_sqs::Client;

use crate::services::{BoxFuture, JobQueue, Received};

/// Long polling (ADR 0004): a receive waits this long for a message before returning none.
const WAIT_SECS: i32 = 20;
/// The most SQS hands out per receive.
const MAX_MESSAGES: usize = 10;

pub struct Sqs(Client);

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
                .send()
                .await
                .context("SQS receive failed")?;
            Ok(out
                .messages
                .unwrap_or_default()
                .into_iter()
                .map(|m| Received { body: m.body.unwrap_or_default(), receipt: m.receipt_handle.unwrap_or_default() })
                .collect())
        })
    }

    fn delete<'a>(&'a self, queue: &'a str, receipt: String) -> BoxFuture<'a, anyhow::Result<()>> {
        Box::pin(async move {
            self.0.delete_message().queue_url(queue).receipt_handle(receipt).send().await.context("SQS delete failed")?;
            Ok(())
        })
    }
}
