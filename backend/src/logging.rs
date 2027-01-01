//! Logs through `tracing` (ADR 0027): readable text by default, one JSON object per line with `LOG_FORMAT=json` (test's
//! ECS tasks), so CloudWatch Logs Insights can filter on fields. Each `/api/answer`, `/api/choose`, `/api/judge` and
//! `/api/tts` request gets a request id: every line logged while it is handled carries it (`span.req` in JSON), and the
//! jobs it sends take it along to the workers (`jobs::Job::req`). The `answer` and `job` lines also carry CloudWatch's
//! embedded metric format (`_aws`), so CloudWatch makes metrics of their times without extra calls.

use std::{
    fmt,
    future::Future,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use axum::{extract::Request, middleware::Next, response::Response};
use serde_json::{json, Map, Value};
use tracing::{
    field::{Field, Visit},
    Event, Instrument, Span, Subscriber,
};
use tracing_subscriber::{
    filter::{LevelFilter, Targets},
    fmt::{
        format::{JsonFields, Writer},
        time::FormatTime,
        FmtContext, FormatEvent, FormatFields, FormattedFields,
    },
    layer::SubscriberExt,
    registry::LookupSpan,
    util::SubscriberInitExt,
};

/// The message of the one line per answer (`/api/answer`).
pub const ANSWER_LINE: &str = "answer";
/// The message of the one line per spoken choice (`/api/choose`, ADR 0055).
pub const CHOICE_LINE: &str = "choice";
/// The message of the one line per worker job.
pub const JOB_LINE: &str = "job";
/// The CloudWatch namespace of the metrics taken from the log lines.
const METRICS_NAMESPACE: &str = "Mnemozyne";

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
        LogFormat::Json => builder.fmt_fields(JsonFields::new()).event_format(JsonLines).finish().with(filter).init(),
    }
}

/// One JSON object per line: `timestamp`, `level`, the event's fields at the top (`message` among them), the current
/// span's fields under `span` (`span.req`), and `_aws` on the lines CloudWatch makes metrics of.
struct JsonLines;

impl<S, N> FormatEvent<S, N> for JsonLines
where
    S: Subscriber + for<'a> LookupSpan<'a>,
    N: for<'a> FormatFields<'a> + 'static,
{
    fn format_event(&self, ctx: &FmtContext<'_, S, N>, mut writer: Writer<'_>, event: &Event<'_>) -> fmt::Result {
        let mut line = Map::new();
        event.record(&mut JsonVisitor(&mut line));
        let mut timestamp = String::new();
        tracing_subscriber::fmt::time::SystemTime.format_time(&mut Writer::new(&mut timestamp))?;
        line.insert("timestamp".into(), timestamp.into());
        line.insert("level".into(), event.metadata().level().as_str().into());
        if let Some(span) = ctx.lookup_current() {
            // with `JsonFields` a span's fields are kept as a JSON object
            let fields = span.extensions().get::<FormattedFields<N>>().map(|f| f.fields.clone()).unwrap_or_default();
            let mut fields = serde_json::from_str::<Map<String, Value>>(&fields).unwrap_or_default();
            fields.insert("name".into(), span.name().into());
            line.insert("span".into(), fields.into());
        }
        let millis = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as u64;
        if let Some(metrics) = embedded_metrics(&line, millis) {
            line.insert("_aws".into(), metrics);
        }
        writeln!(writer, "{}", Value::Object(line))
    }
}

/// Copies an event's fields into a JSON object, numbers as numbers.
struct JsonVisitor<'a>(&'a mut Map<String, Value>);

impl Visit for JsonVisitor<'_> {
    fn record_f64(&mut self, field: &Field, value: f64) {
        self.0.insert(field.name().into(), value.into());
    }

    fn record_i64(&mut self, field: &Field, value: i64) {
        self.0.insert(field.name().into(), value.into());
    }

    fn record_u64(&mut self, field: &Field, value: u64) {
        self.0.insert(field.name().into(), value.into());
    }

    fn record_bool(&mut self, field: &Field, value: bool) {
        self.0.insert(field.name().into(), value.into());
    }

    fn record_str(&mut self, field: &Field, value: &str) {
        self.0.insert(field.name().into(), value.into());
    }

    fn record_debug(&mut self, field: &Field, value: &dyn fmt::Debug) {
        self.0.insert(field.name().into(), format!("{value:?}").into());
    }
}

/// CloudWatch's embedded metric format for an `answer` or `job` line (ADR 0027), `None` for other lines. Only times
/// on the line become metrics, so a stage that didn't finish adds no zero. Few metrics and no per-question dimensions
/// keep the cost small: transcription and verdict time per answer, total time per result (its sample count is the
/// number of answers with that result, e.g. deadline misses), and queue wait and run time per worker.
fn embedded_metrics(line: &Map<String, Value>, millis: u64) -> Option<Value> {
    let directive = |dimensions: &[&str], metrics: &[&str]| {
        let metrics: Vec<_> = metrics
            .iter()
            .filter(|m| line.get(**m).is_some_and(Value::is_number))
            .map(|m| json!({ "Name": m, "Unit": "Seconds" }))
            .collect();
        let dimensions_given = dimensions.iter().all(|d| line.get(*d).is_some_and(Value::is_string));
        (dimensions_given && !metrics.is_empty())
            .then(|| json!({ "Namespace": METRICS_NAMESPACE, "Dimensions": [dimensions], "Metrics": metrics }))
    };
    let directives: Vec<_> = match line.get("message").and_then(Value::as_str)? {
        ANSWER_LINE => [directive(&[], &["transcribe", "verdict"]), directive(&["result"], &["total"])].into(),
        JOB_LINE => [directive(&["worker"], &["queued", "ran"])].into(),
        _ => return None,
    };
    let directives: Vec<_> = directives.into_iter().flatten().collect();
    (!directives.is_empty()).then(|| json!({ "Timestamp": millis, "CloudWatchMetrics": directives }))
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

    fn line(fields: Value) -> Map<String, Value> {
        fields.as_object().unwrap().clone()
    }

    #[test]
    fn an_answer_line_carries_its_stage_times_as_metrics() {
        let answer =
            line(json!({ "message": "answer", "transcribe": 1.2, "verdict": 3.4, "total": 5.0, "result": "ok" }));
        assert_eq!(
            embedded_metrics(&answer, 7).unwrap(),
            json!({ "Timestamp": 7, "CloudWatchMetrics": [
                { "Namespace": "Mnemozyne", "Dimensions": [[]], "Metrics": [
                    { "Name": "transcribe", "Unit": "Seconds" }, { "Name": "verdict", "Unit": "Seconds" }] },
                { "Namespace": "Mnemozyne", "Dimensions": [["result"]], "Metrics": [
                    { "Name": "total", "Unit": "Seconds" }] },
            ] })
        );
    }

    #[test]
    fn a_stage_that_did_not_finish_is_no_metric() {
        let missed = line(json!({ "message": "answer", "transcribe": 1.2, "total": 27.0, "result": "deadline" }));
        let metrics = embedded_metrics(&missed, 7).unwrap();
        let names: Vec<_> = metrics["CloudWatchMetrics"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|d| d["Metrics"].as_array().unwrap().iter().map(|m| m["Name"].as_str().unwrap()))
            .collect();
        assert_eq!(names, ["transcribe", "total"]);
    }

    #[test]
    fn a_job_line_carries_its_times_per_worker() {
        let job = line(json!({ "message": "job", "worker": "judge", "queued": 0.5, "ran": 8.1, "result": "ok" }));
        let metrics = embedded_metrics(&job, 7).unwrap();
        assert_eq!(metrics["CloudWatchMetrics"][0]["Dimensions"], json!([["worker"]]));
        assert_eq!(metrics["CloudWatchMetrics"][0]["Metrics"].as_array().unwrap().len(), 2);
        let unknown_wait = line(json!({ "message": "job", "worker": "judge", "ran": 8.1 }));
        let metrics = embedded_metrics(&unknown_wait, 7).unwrap();
        assert_eq!(metrics["CloudWatchMetrics"][0]["Metrics"], json!([{ "Name": "ran", "Unit": "Seconds" }]));
    }

    #[test]
    fn a_json_line_has_the_fields_at_the_top_the_span_under_span_and_the_metrics() {
        let written = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let sink = written.clone();
        let subscriber = tracing_subscriber::fmt()
            .fmt_fields(JsonFields::new())
            .event_format(JsonLines)
            .with_writer(move || Sink(sink.clone()))
            .finish();
        tracing::subscriber::with_default(subscriber, || {
            tracing::info_span!("request", req = "abc").in_scope(|| {
                tracing::info!(q = "q1", verdict = 3.4, total = 5.0, result = "ok", "{ANSWER_LINE}");
            });
        });
        let written = String::from_utf8(written.lock().unwrap().clone()).unwrap();
        let logged: Value = serde_json::from_str(written.trim_end()).unwrap();
        assert_eq!(logged["message"], "answer");
        assert_eq!(logged["level"], "INFO");
        assert_eq!(logged["verdict"], 3.4);
        assert_eq!(logged["span"], json!({ "req": "abc", "name": "request" }));
        assert_eq!(logged["_aws"]["CloudWatchMetrics"][1]["Dimensions"], json!([["result"]]));
        assert!(logged["timestamp"].is_string());
    }

    struct Sink(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);

    impl std::io::Write for Sink {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn other_lines_carry_no_metrics() {
        assert_eq!(embedded_metrics(&line(json!({ "message": "stopping", "total": 1.0 })), 7), None);
        assert_eq!(embedded_metrics(&line(json!({ "message": "job", "result": "ok" })), 7), None);
    }

    #[test]
    fn request_ids_are_sixteen_hex_digits() {
        let id = new_request_id();
        assert_eq!(id.len(), 16);
        assert!(id.chars().all(|c| c.is_ascii_hexdigit()), "{id}");
    }
}
