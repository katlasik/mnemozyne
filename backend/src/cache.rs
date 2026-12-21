//! The `TextCache` (ADR 0008): its keys, the in-memory cache of builds without AWS, and picking one at startup.

use std::{collections::HashMap, sync::Mutex};

use crate::services::{BoxFuture, TextCache};

/// The in-memory cache starts over once it holds this many texts, so arbitrary /api/tts input can't grow it forever.
const MAX_MEMORY_ENTRIES: usize = 10_000;

/// The key of the LLM's reply to `prompt` with `schema` from `model`: editing a question, changing a prompt or the
/// schema, or switching the model leads to a new entry. Two 64-bit FNV-1a hashes (different offset bases) as hex.
pub fn key(model: &str, prompt: &str, schema: &serde_json::Value) -> String {
    let input = [model, prompt, &schema.to_string()].join("\0");
    format!("{:016x}{:016x}", fnv1a(FNV_OFFSET, input.as_bytes()), fnv1a(FNV_OFFSET_2, input.as_bytes()))
}

/// FNV-1a's standard 64-bit offset basis.
pub const FNV_OFFSET: u64 = 0xcbf29ce484222325;
/// Any other offset basis gives an independent second hash.
const FNV_OFFSET_2: u64 = 0x84222325cbf29ce4;
const FNV_PRIME: u64 = 0x100000001b3;

/// 64-bit FNV-1a starting from `offset`; also hashes question ids (std's DefaultHasher is not stable across Rust
/// versions).
pub fn fnv1a(offset: u64, bytes: &[u8]) -> u64 {
    bytes.iter().fold(offset, |h, &b| (h ^ b as u64).wrapping_mul(FNV_PRIME))
}

/// Texts in memory: they last until the server stops.
#[derive(Default)]
pub struct MemoryCache(Mutex<HashMap<String, String>>);

impl TextCache for MemoryCache {
    fn get<'a>(&'a self, key: &'a str) -> BoxFuture<'a, anyhow::Result<Option<String>>> {
        let text = self.0.lock().unwrap().get(key).cloned();
        Box::pin(async move { Ok(text) })
    }

    fn put<'a>(&'a self, key: &'a str, text: String) -> BoxFuture<'a, anyhow::Result<()>> {
        let mut texts = self.0.lock().unwrap();
        if texts.len() >= MAX_MEMORY_ENTRIES && !texts.contains_key(key) {
            texts.clear();
        }
        texts.insert(key.to_string(), text);
        Box::pin(async { Ok(()) })
    }
}

/// The cache configuration asks for: the DynamoDB table `table` (a build with the `aws` feature), or memory.
pub async fn connect(table: Option<String>) -> Box<dyn TextCache> {
    match table {
        #[cfg(feature = "aws")]
        Some(table) => Box::new(crate::dynamo::Dynamo::from_env(table).await),
        // Config refuses TEXT_CACHE_TABLE in a build without the aws feature
        _ => Box::new(MemoryCache::default()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_changes_with_the_model_the_prompt_and_the_schema() {
        let schema = serde_json::json!({ "type": "object" });
        let k = key("m", "p", &schema);
        assert_eq!(k.len(), 32);
        assert_eq!(k, key("m", "p", &schema));
        assert_ne!(k, key("m2", "p", &schema));
        assert_ne!(k, key("m", "p2", &schema));
        assert_ne!(k, key("m", "p", &serde_json::json!({ "type": "string" })));
        // the separator keeps the parts apart
        assert_ne!(key("ab", "c", &schema), key("a", "bc", &schema));
    }

    #[tokio::test]
    async fn memory_cache_returns_what_was_put() {
        let cache = MemoryCache::default();
        assert_eq!(cache.get("k").await.unwrap(), None);
        cache.put("k", "tekst".into()).await.unwrap();
        assert_eq!(cache.get("k").await.unwrap().as_deref(), Some("tekst"));
    }

    #[tokio::test]
    async fn memory_cache_starts_over_when_full() {
        let cache = MemoryCache::default();
        for i in 0..MAX_MEMORY_ENTRIES {
            cache.put(&i.to_string(), "t".into()).await.unwrap();
        }
        cache.put("0", "again".into()).await.unwrap();
        assert_eq!(cache.get("1").await.unwrap().as_deref(), Some("t"), "replacing a key does not clear");
        cache.put("new", "n".into()).await.unwrap();
        assert_eq!(cache.get("1").await.unwrap(), None);
        assert_eq!(cache.get("new").await.unwrap().as_deref(), Some("n"));
    }
}
