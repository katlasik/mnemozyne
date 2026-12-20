use anyhow::{bail, Context};
use async_trait::async_trait;

use crate::config::Llm;

/// The language model. The game code only sees this trait, so the deployment can choose where the model runs
/// (this process's HTTP client, or a worker behind a queue; ADR 0006).
#[async_trait]
pub trait Judge: Send + Sync {
    /// One non-streaming chat turn whose reply the model constrains to `schema`; returns the reply's JSON text.
    async fn chat_json(&self, prompt: &str, schema: serde_json::Value) -> anyhow::Result<String>;

    fn model(&self) -> &str;

    /// Gets the model ready for the first answer; only a worker behind a queue needs it (a cold start).
    async fn warm_up(&self) -> anyhow::Result<()> {
        Ok(())
    }
}

/// Ollama or a hosted OpenAI-compatible API, called over HTTP.
pub struct HttpLlm {
    http: reqwest::Client,
    llm: Llm,
}

impl HttpLlm {
    pub fn new(http: reqwest::Client, llm: Llm) -> Self {
        Self { http, llm }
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

#[async_trait]
impl Judge for HttpLlm {
    async fn chat_json(&self, prompt: &str, schema: serde_json::Value) -> anyhow::Result<String> {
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
                    "keep_alive": "30m",
                    "options": { "temperature": 0 }
                });
                let resp = self.post_json(&format!("{url}/api/chat"), None, &body).await?;
                resp["message"]["content"].as_str().context("missing message content")?.to_string()
            }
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

    fn model(&self) -> &str {
        self.llm.model()
    }
}
