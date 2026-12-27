//! The `Judge` on one machine: a local Ollama or a hosted OpenAI-compatible API, over HTTP.

use anyhow::{bail, Context};

use crate::{
    config::Llm,
    services::{BoxFuture, Judge, Purpose},
};

/// Ollama's context window in tokens. Its default (4096) truncates the speech prompt (~4.7k tokens) to its last ~2k,
/// dropping most of the instructions and leaving no prefix shared between calls to reuse. Bielik is trained on 8192.
/// Every call must send the same value: a different one makes Ollama reload the model.
const OLLAMA_NUM_CTX: u32 = 8192;

pub struct HttpLlm {
    http: reqwest::Client,
    llm: Llm,
}

impl HttpLlm {
    pub fn new(http: reqwest::Client, llm: Llm) -> Self {
        Self { http, llm }
    }

    async fn chat(&self, prompt: &str, schema: serde_json::Value, max_tokens: u32) -> anyhow::Result<String> {
        let messages = serde_json::json!([{ "role": "user", "content": prompt }]);
        let content = match &self.llm {
            Llm::Ollama { url, model } => {
                let body = serde_json::json!({
                    "model": model,
                    "messages": messages,
                    "format": schema,
                    // thinking models would reason before the JSON, which only adds latency here
                    "think": false,
                    "stream": false,
                    // no keep_alive: how long the model stays loaded is Ollama's setting (OLLAMA_KEEP_ALIVE; the
                    // judge image keeps it loaded for good)
                    "options": { "temperature": 0, "num_ctx": OLLAMA_NUM_CTX, "num_predict": max_tokens }
                });
                let resp = self.post_json(&format!("{url}/api/chat"), None, &body).await?;
                if resp["done_reason"] == "length" {
                    bail!("reply cut off at {max_tokens} tokens");
                }
                resp["message"]["content"].as_str().context("missing message content")?.to_string()
            }
            // no reply limit: reasoning models count their reasoning in it, and a hosted model doesn't hold our worker
            Llm::Api { url, key, model, reasoning_effort } => {
                let mut body = serde_json::json!({
                    "model": model,
                    "messages": messages,
                    "response_format": {
                        "type": "json_schema",
                        "json_schema": { "name": "reply", "strict": true, "schema": schema }
                    },
                    "temperature": 0
                });
                if let Some(effort) = reasoning_effort {
                    body["reasoning_effort"] = effort.as_str().into();
                }
                let resp = self.post_json(&format!("{url}/chat/completions"), Some(key.as_str()), &body).await?;
                resp["choices"][0]["message"]["content"].as_str().context("missing message content")?.to_string()
            }
        };
        Ok(content)
    }

    /// POSTs `body` and returns the JSON reply; an error status carries the response body, which says what was wrong.
    async fn post_json(
        &self,
        url: &str,
        key: Option<&str>,
        body: &serde_json::Value,
    ) -> anyhow::Result<serde_json::Value> {
        let mut req = self.http.post(url).json(body);
        if let Some(key) = key {
            req = req.bearer_auth(key);
        }
        let resp = req.send().await.with_context(|| format!("cannot reach {url}"))?;
        let status = resp.status();
        if !status.is_success() {
            bail!("{url} returned {status}: {}", resp.text().await.unwrap_or_default());
        }
        resp.json().await.context("invalid LLM response")
    }
}

impl Judge for HttpLlm {
    fn complete(&self, _: Purpose, prompt: String, schema: serde_json::Value, max_tokens: u32)
        -> BoxFuture<'_, anyhow::Result<String>> {
        Box::pin(async move { self.chat(&prompt, schema, max_tokens).await })
    }

    fn model(&self) -> &str {
        self.llm.model()
    }
}
