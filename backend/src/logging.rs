//! Logs through `tracing` (ADR 0027): readable text by default, one JSON object per line with `LOG_FORMAT=json` (test's
//! ECS tasks), so CloudWatch Logs Insights can filter on fields. Each `/api/answer`, `/api/judge` and `/api/tts` request
//! gets a request id: every line logged while it is handled carries it (`span.req` in JSON), and the jobs it sends
//! take it along to the workers (`jobs::Job::req`).

use std::{future::Future, time::Duration};

use axum::{extract::Request, middleware::Next, response::Response};
use tracing::{Instrument, Span};
use tracing_subscriber::{
    filter::{LevelFilter, Targets},
    layer::SubscriberExt,
    util::SubscriberInitExt,
};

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
    let builder = tracing_subscriber::fmt().with_target(false);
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

/// Seconds rounded to milliseconds, for a log field.
pub fn secs(d: Duration) -> f64 {
    rounded(d.as_secs_f64(), 3)
}

/// `x` rounded to `decimals` places, so a log field doesn't show float noise (`3.4000001`).
pub fn rounded(x: f64, decimals: i32) -> f64 {
    let scale = 10f64.powi(decimals);
    (x * scale).round() / scale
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
    fn secs_rounds_to_milliseconds() {
        assert_eq!(secs(Duration::from_micros(3_456_789)), 3.457);
        assert_eq!(secs(Duration::ZERO), 0.0);
        assert_eq!(rounded(3.449_999, 1), 3.4);
    }

    #[test]
    fn request_ids_are_sixteen_hex_digits() {
        let id = new_request_id();
        assert_eq!(id.len(), 16);
        assert!(id.chars().all(|c| c.is_ascii_hexdigit()), "{id}");
    }
}
