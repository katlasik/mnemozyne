//! The `Judge` on one machine: a local Ollama or a hosted OpenAI-compatible API, over HTTP.

use std::time::Duration;

use anyhow::{bail, Context};

use crate::{
    config::Llm,
    logging,
    services::{BoxFuture, Judge, Purpose},
};

/// Ollama's context window in tokens. Its default (4096) truncates the speech prompt (~4.7k tokens) to its last ~2k,
/// dropping most of the instructions and leaving no prefix shared between calls to reuse. Bielik is trained on 8192.
/// Every call must send the same value: a different one makes Ollama reload the model.
const OLLAMA_NUM_CTX: u32 = 8192;
/// How much of a speech rewrite cut off by its reply limit the error quotes, in characters: enough to see what the
/// model was producing when it ran out.
const CUT_OFF_TAIL_CHARS: usize = 200;

/// The numbers an LLM reply comes with, for the judge worker's line for the job (ADR 0027). `None` when the reply
/// doesn't give one.
#[derive(Debug, Default, PartialEq)]
struct Usage {
    prompt_tokens: Option<u64>,
    /// How many prompt tokens came from the cache; only hosted APIs say.
    cached_tokens: Option<u64>,
    generated_tokens: Option<u64>,
    prompt_time: Option<Duration>,
    generation_time: Option<Duration>,
}

impl Usage {
    /// From an Ollama `/api/chat` reply: counts, and durations in nanoseconds.
    fn from_ollama(resp: &serde_json::Value) -> Self {
        let nanos = |field: &str| resp[field].as_u64().map(Duration::from_nanos);
        Self {
            prompt_tokens: resp["prompt_eval_count"].as_u64(),
            cached_tokens: None,
            generated_tokens: resp["eval_count"].as_u64(),
            prompt_time: nanos("prompt_eval_duration"),
            generation_time: nanos("eval_duration"),
        }
    }

    /// From an OpenAI-compatible `/chat/completions` reply, which gives no times.
    fn from_api(resp: &serde_json::Value) -> Self {
        let usage = &resp["usage"];
        Self {
            prompt_tokens: usage["prompt_tokens"].as_u64(),
            cached_tokens: usage["prompt_tokens_details"]["cached_tokens"].as_u64(),
            generated_tokens: usage["completion_tokens"].as_u64(),
            ..Self::default()
        }
    }

    /// Puts the numbers on the current span: the worker's `job` span declares them, so they end up on the job's
    /// line. Elsewhere (a server calling the LLM itself) the span has no such fields and nothing is recorded.
    fn record(&self) {
        let span = tracing::Span::current();
        span.record("prompt_tokens", self.prompt_tokens);
        span.record("cached_tokens", self.cached_tokens);
        span.record("generated_tokens", self.generated_tokens);
        span.record("prompt_time", self.prompt_time.map(logging::secs));
        span.record("generation_time", self.generation_time.map(logging::secs));
    }
}

pub struct HttpLlm {
    http: reqwest::Client,
    llm: Llm,
}

impl HttpLlm {
    pub fn new(http: reqwest::Client, llm: Llm) -> Self {
        Self { http, llm }
    }

    async fn chat(&self, purpose: Purpose, prompt: &str, schema: serde_json::Value, max_tokens: u32)
        -> anyhow::Result<String> {
        let messages = serde_json::json!([{ "role": "user", "content": prompt }]);
        let content = match &self.llm {
            Llm::Ollama { url, model, threads } => {
                let mut options =
                    serde_json::json!({ "temperature": 0, "num_ctx": OLLAMA_NUM_CTX, "num_predict": max_tokens });
                // like num_ctx, the same on every call: it is a setting of the loaded model
                if let Some(threads) = threads {
                    options["num_thread"] = (*threads).into();
                }
                let body = serde_json::json!({
                    "model": model,
                    "messages": messages,
                    "format": schema,
                    // thinking models would reason before the JSON, which only adds latency here
                    "think": false,
                    "stream": false,
                    // no keep_alive: how long the model stays loaded is Ollama's setting (OLLAMA_KEEP_ALIVE; the
                    // judge image keeps it loaded for good)
                    "options": options
                });
                let resp = self.post_json(&format!("{url}/api/chat"), None, &body).await?;
                Usage::from_ollama(&resp).record();
                let content = resp["message"]["content"].as_str().context("missing message content")?;
                if resp["done_reason"] == "length" {
                    bail!("reply cut off at {max_tokens} tokens{}", cut_off_tail(purpose, content));
                }
                content.to_string()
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
                Usage::from_api(&resp).record();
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

/// The end of a reply cut off by its limit, for the error, or nothing. Only speech rewrites are quoted: their text is
/// already logged with every spoken line (`tts_handler`), while other replies may repeat what a player said.
fn cut_off_tail(purpose: Purpose, content: &str) -> String {
    if purpose != Purpose::Speech {
        return String::new();
    }
    let skip = content.chars().count().saturating_sub(CUT_OFF_TAIL_CHARS);
    format!(", ending in {:?}", content.chars().skip(skip).collect::<String>())
}

impl Judge for HttpLlm {
    fn complete(&self, purpose: Purpose, prompt: String, schema: serde_json::Value, max_tokens: u32)
        -> BoxFuture<'_, anyhow::Result<String>> {
        Box::pin(async move { self.chat(purpose, &prompt, schema, max_tokens).await })
    }

    fn model(&self) -> &str {
        self.llm.model()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cut_off_tail_quotes_the_end_of_a_speech_rewrite_only() {
        let reply = format!("{}{}", "a".repeat(10), "b".repeat(CUT_OFF_TAIL_CHARS));
        assert_eq!(cut_off_tail(Purpose::Speech, &reply), format!(", ending in \"{}\"", "b".repeat(CUT_OFF_TAIL_CHARS)));
        assert_eq!(cut_off_tail(Purpose::Speech, "{\"names\": ["), ", ending in \"{\\\"names\\\": [\"");
        assert_eq!(cut_off_tail(Purpose::Explain, &reply), "");
    }

    #[test]
    fn ollama_usage_has_counts_and_times_but_no_cached_tokens() {
        let resp = serde_json::json!({
            "prompt_eval_count": 120,
            "eval_count": 9,
            "prompt_eval_duration": 1_500_000_000u64,
            "eval_duration": 250_000
        });
        let expected = Usage {
            prompt_tokens: Some(120),
            cached_tokens: None,
            generated_tokens: Some(9),
            prompt_time: Some(Duration::from_millis(1500)),
            generation_time: Some(Duration::from_micros(250)),
        };
        assert_eq!(Usage::from_ollama(&resp), expected);
        assert_eq!(Usage::from_ollama(&serde_json::json!({})), Usage::default());
    }

    #[test]
    fn api_usage_has_counts_and_cached_tokens_but_no_times() {
        let usage = serde_json::json!({
            "prompt_tokens": 300, "completion_tokens": 12, "prompt_tokens_details": { "cached_tokens": 256 }
        });
        let (prompt_tokens, cached_tokens, generated_tokens) = (Some(300), Some(256), Some(12));
        let expected = Usage { prompt_tokens, cached_tokens, generated_tokens, ..Usage::default() };
        assert_eq!(Usage::from_api(&serde_json::json!({ "usage": usage })), expected);
        assert_eq!(Usage::from_api(&serde_json::json!({})), Usage::default());
    }
}
