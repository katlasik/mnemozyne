//! The replaceable services the game reaches through traits (ADR 0005): configuration picks the implementation, and
//! game code never sees whisper.cpp or an HTTP client. On one machine they run in or next to the server.

use std::{future::Future, pin::Pin};

/// A future the traits return, so they can be used as `dyn` objects behind `Arc`.
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Turns a recorded answer into text.
pub trait SpeechToText: Send + Sync {
    /// `audio` is mono f32 PCM at `stt::SAMPLE_RATE`; `hint` is Whisper's initial prompt (see `whisper_prompt`).
    fn transcribe(&self, audio: Vec<f32>, hint: String) -> BoxFuture<'_, anyhow::Result<String>>;
}

/// The LLM: judges answers, rewrites lines for speech and writes explanations (ADR 0002, 0007).
pub trait Judge: Send + Sync {
    /// One chat turn with `prompt` whose reply is constrained to the JSON `schema`; returns the reply as it came.
    fn complete(&self, prompt: String, schema: serde_json::Value) -> BoxFuture<'_, anyhow::Result<String>>;

    /// The model's name, for logs.
    fn model(&self) -> &str;
}
