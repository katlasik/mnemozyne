//! Cache of LLM-generated text that doesn't depend on the player (ADR 0015): the spoken form of a line and the
//! correct-answer sentence. Filled on first use; values are the model's replies, stored as opaque strings.

use std::collections::HashMap;
use std::sync::Mutex;

#[cfg(feature = "aws")]
use anyhow::Context;
use async_trait::async_trait;
#[cfg(feature = "aws")]
use aws_sdk_dynamodb::{types::AttributeValue, Client};

/// Partition key of the DynamoDB table (a string); the Terraform table must use the same name.
#[cfg(feature = "aws")]
const KEY_ATTRIBUTE: &str = "key";
#[cfg(feature = "aws")]
const VALUE_ATTRIBUTE: &str = "value";

#[async_trait]
pub trait TextCache: Send + Sync {
    async fn get(&self, key: &str) -> anyhow::Result<Option<String>>;
    async fn put(&self, key: &str, value: &str) -> anyhow::Result<()>;
}

/// The cache key of one LLM call: a hash of the model and the whole filled-in prompt, so editing a question,
/// changing a prompt template or switching the model each lead to a new entry.
pub fn key(model: &str, prompt: &str) -> String {
    format!("{:016x}", crate::fnv1a(format!("{model}\0{prompt}").as_bytes()))
}

/// For running everything on one machine: lives as long as the process.
#[derive(Default)]
pub struct InMemoryCache {
    entries: Mutex<HashMap<String, String>>,
}

impl InMemoryCache {
    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, String>> {
        self.entries.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

#[async_trait]
impl TextCache for InMemoryCache {
    async fn get(&self, key: &str) -> anyhow::Result<Option<String>> {
        Ok(self.lock().get(key).cloned())
    }

    async fn put(&self, key: &str, value: &str) -> anyhow::Result<()> {
        self.lock().insert(key.to_string(), value.to_string());
        Ok(())
    }
}

/// A DynamoDB on-demand table; the app's role may only `GetItem` and `PutItem` on it.
#[cfg(feature = "aws")]
pub struct DynamoCache {
    client: Client,
    table: String,
}

#[cfg(feature = "aws")]
impl DynamoCache {
    /// Connects with the default AWS credentials.
    pub async fn connect(table: String) -> Self {
        let sdk = aws_config::load_from_env().await;
        Self { client: Client::new(&sdk), table }
    }
}

#[cfg(feature = "aws")]
#[async_trait]
impl TextCache for DynamoCache {
    async fn get(&self, key: &str) -> anyhow::Result<Option<String>> {
        let item = self
            .client
            .get_item()
            .table_name(&self.table)
            .key(KEY_ATTRIBUTE, AttributeValue::S(key.to_string()))
            .send()
            .await
            .with_context(|| format!("cannot read {key} from DynamoDB table {}", self.table))?
            .item;
        Ok(item.and_then(|mut item| item.remove(VALUE_ATTRIBUTE)).and_then(|v| v.as_s().ok().cloned()))
    }

    async fn put(&self, key: &str, value: &str) -> anyhow::Result<()> {
        self.client
            .put_item()
            .table_name(&self.table)
            .item(KEY_ATTRIBUTE, AttributeValue::S(key.to_string()))
            .item(VALUE_ATTRIBUTE, AttributeValue::S(value.to_string()))
            .send()
            .await
            .with_context(|| format!("cannot write {key} to DynamoDB table {}", self.table))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_changes_with_the_model_and_the_prompt() {
        assert_eq!(key("m", "p"), key("m", "p"));
        assert_ne!(key("m", "p"), key("m2", "p"));
        assert_ne!(key("m", "p"), key("m", "p2"));
        // the separator keeps the model and the prompt apart
        assert_ne!(key("ab", "c"), key("a", "bc"));
    }

    #[tokio::test]
    async fn in_memory_cache_returns_what_was_put() {
        let cache = InMemoryCache::default();
        assert_eq!(cache.get("k").await.unwrap(), None);
        cache.put("k", "v").await.unwrap();
        assert_eq!(cache.get("k").await.unwrap().as_deref(), Some("v"));
    }
}
