//! The AWS implementations of the queue, the text cache and the inbox (ADR 0006), picked by their settings. A build
//! without the `aws` feature (self-hosted, desktop) has none of them and refuses those settings at startup.

use std::sync::Arc;

use crate::inbox::Inbox;
use crate::queue::{JobQueue, QueueUrls};
use crate::text_cache::TextCache;

#[cfg(feature = "aws")]
pub async fn job_queue(urls: QueueUrls) -> anyhow::Result<Arc<dyn JobQueue>> {
    Ok(Arc::new(crate::sqs::SqsQueue::connect(urls).await))
}

#[cfg(feature = "aws")]
pub async fn text_cache(table: String) -> anyhow::Result<Arc<dyn TextCache>> {
    Ok(Arc::new(crate::text_cache::DynamoCache::connect(table).await))
}

#[cfg(feature = "aws")]
pub async fn inbox(bucket: String) -> anyhow::Result<Arc<dyn Inbox>> {
    Ok(Arc::new(crate::inbox::S3Inbox::connect(bucket).await))
}

#[cfg(not(feature = "aws"))]
const NO_AWS: &str = "this build has no AWS support (the `aws` Cargo feature)";

#[cfg(not(feature = "aws"))]
pub async fn job_queue(_urls: QueueUrls) -> anyhow::Result<Arc<dyn JobQueue>> {
    anyhow::bail!("WHISPER_QUEUE_URL, JUDGE_QUEUE_URL and REPLIES_QUEUE_URL are set, but {NO_AWS}")
}

#[cfg(not(feature = "aws"))]
pub async fn text_cache(_table: String) -> anyhow::Result<Arc<dyn TextCache>> {
    anyhow::bail!("TEXT_CACHE_TABLE is set, but {NO_AWS}")
}

#[cfg(not(feature = "aws"))]
pub async fn inbox(_bucket: String) -> anyhow::Result<Arc<dyn Inbox>> {
    anyhow::bail!("INBOX_BUCKET is set, but {NO_AWS}")
}
