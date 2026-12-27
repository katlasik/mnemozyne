//! Logs through `tracing` (ADR 0027): readable text by default, one JSON object per line with `LOG_FORMAT=json` (test's
//! ECS tasks), so CloudWatch Logs Insights can filter on fields. Each `/api/answer`, `/api/judge` and `/api/tts` request
//! gets a request id: every line logged while it is handled carries it (`span.req` in JSON), and the jobs it sends
//! take it along to the workers (`jobs::Job::req`).

use std::future::Future;

use axum::{extract::Request, middleware::Next, response::Response};
use tracing::{Instrument, Span};
use tracing_subscriber::filter::{LevelFilter, Targets};

/// How the log lines look (LOG_FORMAT).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LogFormat {
    /// Readable text, for local runs, `docker compose` and the desktop build.
    Text,
    /// One JSON object per line, for CloudWatch Logs Insights.
    Json,
}

tokio::task_local! {
    /// The id of the request being handled, for the jobs it sends.
    static REQUEST: String;
}

/// Starts logging: this crate's lines from info up, other crates' (sqlx, hyper, the AWS SDK) only from warn up, so
/// their debug output stays out of the log.
pub fn init(format: LogFormat) {
    let filter = Targets::new().with_default(LevelFilter::WARN).with_target(env!("CARGO_CRATE_NAME"), LevelFilter::INFO);
    let builder = tracing_subscriber::fmt().with_max_level(LevelFilter::INFO).with_target(false);
    use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt};
    match format {
        LogFormat::Text => builder.finish().with(filter).init(),
        LogFormat::Json => builder.json().flatten_event(true).with_span_list(false).finish().with(filter).init(),
    }
}

/// A new request id: 16 hex digits, short enough to read and to type into a query.
fn new_request_id() -> String {
    format!("{:016x}", rand::random::<u64>())
}

/// Middleware: gives the request an id for its log lines and its jobs.
pub async fn with_request_id(request: Request, next: Next) -> Response {
    let req = new_request_id();
    let span = tracing::info_span!("request", req = %req);
    in_request(req, next.run(request).instrument(span)).await
}

/// `work` as part of the request `req`: the jobs it sends carry the id.
pub fn in_request<T>(req: String, work: impl Future<Output = T>) -> impl Future<Output = T> {
    REQUEST.scope(req, work)
}

/// The id of the request being handled; empty outside one (e.g. a warm-up or preparing a round's texts).
pub fn current_request() -> String {
    REQUEST.try_with(String::clone).unwrap_or_default()
}

/// `work` with the current request's id and log span, for a task it is spawned as.
pub fn in_this_request<T>(work: impl Future<Output = T>) -> impl Future<Output = T> {
    in_request(current_request(), work.instrument(Span::current()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn current_request_is_empty_outside_a_request() {
        assert_eq!(current_request(), "");
    }

    #[tokio::test]
    async fn a_spawned_task_keeps_the_request_id() {
        let spawned = in_request("abc".into(), async { tokio::spawn(in_this_request(async { current_request() })).await });
        assert_eq!(spawned.await.unwrap(), "abc");
    }

    #[test]
    fn request_ids_are_sixteen_hex_digits() {
        let id = new_request_id();
        assert_eq!(id.len(), 16);
        assert!(id.chars().all(|c| c.is_ascii_hexdigit()), "{id}");
    }
}
