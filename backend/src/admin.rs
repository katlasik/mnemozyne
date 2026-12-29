//! `/api/admin/*`: JSON endpoints behind the questions page (questions, tags, LLM tools). Reading is open; every
//! change and every LLM tool needs a logged-in user.

mod ai;

use std::sync::Arc;

use anyhow::Context;
use axum::{
    extract::{DefaultBodyLimit, Path, Query, State},
    http::{header, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post, put},
    Json, Router,
};
use serde::Serialize;
use serde_json::ser::Formatter;

use crate::{
    auth::AuthUser,
    db::{self, AdminQuestion, DbError, ImportLine, ImportReport, ListFilter, Page, QuestionInput, TagInfo, TagInput},
    prepare::Prep,
    AppState, Question,
};
use ai::{CheckReport, Draft, JobStatus, Rephrasings, TagSuggestion, JOB};

/// Headers of an export: JSON Lines, saved by the browser as a `questions.jsonl` file.
const EXPORT_HEADERS: [(header::HeaderName, &str); 2] = [
    (header::CONTENT_TYPE, "application/x-ndjson; charset=utf-8"),
    (header::CONTENT_DISPOSITION, "attachment; filename=\"questions.jsonl\""),
];
/// Largest `questions.jsonl` an import accepts (the full question set is under 1 MB).
const MAX_IMPORT_BYTES: usize = 16 * 1024 * 1024;
/// Bad lines listed in a refused import; the rest are only counted.
const MAX_REPORTED_LINES: usize = 20;

pub fn router() -> Router<Arc<AppState>> {
    Router::new()
        .route("/api/admin/questions", get(list).post(create))
        // a static segment wins over `:id`, so this is not taken for a question id
        .route("/api/admin/questions/export", get(export))
        .route("/api/admin/questions/import", post(import).layer(DefaultBodyLimit::max(MAX_IMPORT_BYTES)))
        .route("/api/admin/questions/autotag", post(autotag))
        .route("/api/admin/questions/prepare", post(prepare_all))
        .route("/api/admin/questions/check", post(check))
        .route("/api/admin/questions/rephrase", post(rephrase))
        .route("/api/admin/questions/:id", put(update).delete(delete))
        .route("/api/admin/tags", get(tags).post(create_tag))
        .route("/api/admin/tags/:name", put(update_tag).delete(delete_tag))
        .route("/api/admin/autotag-job", get(job_status).post(start_job).delete(stop_job))
}

impl DbError {
    /// The HTTP status and the `error` message sent for it; a database error is logged here.
    fn status_and_message(self) -> (StatusCode, String) {
        match self {
            DbError::Invalid(field) => (StatusCode::BAD_REQUEST, format!("invalid {field}")),
            DbError::Duplicate => (StatusCode::CONFLICT, "duplicate".into()),
            DbError::NotFound => (StatusCode::NOT_FOUND, "not found".into()),
            DbError::Db(e) => {
                tracing::error!("database error: {e}");
                (StatusCode::INTERNAL_SERVER_ERROR, "database error".into())
            }
        }
    }
}

impl IntoResponse for DbError {
    fn into_response(self) -> Response {
        let (status, message) = self.status_and_message();
        (status, Json(serde_json::json!({ "error": message }))).into_response()
    }
}

async fn list(State(state): State<Arc<AppState>>, Query(f): Query<ListFilter>) -> Result<Json<Page>, DbError> {
    Ok(Json(db::list(&state.db, &f).await?))
}

/// The questions matching the list's filters, as a `questions.jsonl` file.
async fn export(State(state): State<Arc<AppState>>, Query(f): Query<ListFilter>) -> Result<Response, DbError> {
    match questions_jsonl(db::export(&state.db, &f).await?) {
        Ok(body) => Ok((EXPORT_HEADERS, body).into_response()),
        Err(e) => {
            tracing::error!("export failed: {e:#}");
            Ok(StatusCode::INTERNAL_SERVER_ERROR.into_response())
        }
    }
}

/// One line of `questions.jsonl`; `tags` are left out when empty, as in the file.
#[derive(Serialize)]
struct FileLine {
    id: String,
    question: String,
    answer: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    tags: Vec<String>,
}

/// Writes JSON with a space after `:` and `,`, like the lines of `questions.jsonl`.
struct FileFormatter;

impl Formatter for FileFormatter {
    fn begin_object_key<W: ?Sized + std::io::Write>(&mut self, w: &mut W, first: bool) -> std::io::Result<()> {
        if first { Ok(()) } else { w.write_all(b", ") }
    }

    fn begin_object_value<W: ?Sized + std::io::Write>(&mut self, w: &mut W) -> std::io::Result<()> {
        w.write_all(b": ")
    }

    fn begin_array_value<W: ?Sized + std::io::Write>(&mut self, w: &mut W, first: bool) -> std::io::Result<()> {
        if first { Ok(()) } else { w.write_all(b", ") }
    }
}

/// `questions` in the `questions.jsonl` format, one per line.
fn questions_jsonl(questions: Vec<AdminQuestion>) -> anyhow::Result<String> {
    let mut out = Vec::new();
    for q in questions {
        let line = FileLine { id: q.id, question: q.question, answer: q.answer, tags: q.tags };
        line.serialize(&mut serde_json::Serializer::with_formatter(&mut out, FileFormatter))
            .with_context(|| format!("cannot serialize question {}", line.id))?;
        out.push(b'\n');
    }
    String::from_utf8(out).context("export is not UTF-8")
}

/// A line of an import that cannot be imported: its number (from 1) and why, e.g. `invalid json`, `invalid answer`.
#[derive(Debug, PartialEq, Serialize)]
struct BadLine {
    line: usize,
    error: String,
}

/// The lines of a `questions.jsonl` file, each parsed and validated; blank lines are left out. On failure, every bad
/// line.
fn import_lines(file: &str) -> Result<Vec<ImportLine>, Vec<BadLine>> {
    let (mut lines, mut bad) = (Vec::new(), Vec::new());
    let file = file.strip_prefix('\u{feff}').unwrap_or(file); // a byte order mark some editors save
    for (i, text) in file.lines().enumerate().filter(|(_, text)| !text.trim().is_empty()) {
        let parsed = serde_json::from_str::<ImportLine>(text).map_err(|_| "invalid json".to_string());
        match parsed.and_then(|line| line.validated().map_err(|e| e.status_and_message().1)) {
            Ok(line) => lines.push(line),
            Err(error) => bad.push(BadLine { line: i + 1, error }),
        }
    }
    if bad.is_empty() { Ok(lines) } else { Err(bad) }
}

/// Adds or updates questions from a `questions.jsonl` file (the request body, as the export writes it). Nothing is
/// imported when any line is bad: the answer is then a 400 with the first `MAX_REPORTED_LINES` bad lines.
async fn import(_user: AuthUser, State(state): State<Arc<AppState>>, body: String) -> Result<Response, DbError> {
    match import_lines(&body) {
        Ok(lines) => {
            let report = db::import(&state.db, lines).await?;
            // the added and changed questions are somewhere among all of them
            crate::start_backfill(state);
            Ok(Json::<ImportReport>(report).into_response())
        }
        Err(bad) => {
            let body = serde_json::json!({
                "error": "invalid lines",
                "bad_lines": bad.len(),
                "lines": &bad[..bad.len().min(MAX_REPORTED_LINES)],
            });
            Ok((StatusCode::BAD_REQUEST, Json(body)).into_response())
        }
    }
}

async fn create(
    _user: AuthUser,
    State(state): State<Arc<AppState>>,
    Json(input): Json<QuestionInput>,
) -> Result<(StatusCode, Json<AdminQuestion>), DbError> {
    let saved = db::create(&state.db, input).await?;
    prepare(&state, &saved);
    Ok((StatusCode::CREATED, Json(saved)))
}

async fn update(
    _user: AuthUser,
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Json(input): Json<QuestionInput>,
) -> Result<Json<AdminQuestion>, DbError> {
    let saved = db::update(&state.db, &id, input).await?;
    prepare(&state, &saved);
    Ok(Json(saved))
}

/// Queues a saved question's texts, so a round that picks it finds them in the cache (ADR 0038).
fn prepare(state: &AppState, q: &AdminQuestion) {
    let question = Question { id: q.id.clone(), question: q.question.clone(), answer: q.answer.clone() };
    state.preparer.add([Prep::Question(question)]);
}

/// Prepares, in the background and behind everything else, the texts of every question not in the cache yet.
async fn prepare_all(_user: AuthUser, State(state): State<Arc<AppState>>) -> StatusCode {
    crate::start_backfill(state);
    StatusCode::ACCEPTED
}

async fn delete(
    _user: AuthUser,
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> Result<StatusCode, DbError> {
    db::delete(&state.db, &id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Every tag, used or not, with its description and question count.
async fn tags(State(state): State<Arc<AppState>>) -> Result<Json<Vec<TagInfo>>, DbError> {
    Ok(Json(db::all_tags(&state.db).await?))
}

async fn create_tag(
    _user: AuthUser,
    State(state): State<Arc<AppState>>,
    Json(input): Json<TagInput>,
) -> Result<(StatusCode, Json<TagInfo>), DbError> {
    Ok((StatusCode::CREATED, Json(db::create_tag(&state.db, input).await?)))
}

/// Renames the tag on every question and sets its description.
async fn update_tag(
    _user: AuthUser,
    State(state): State<Arc<AppState>>,
    Path(name): Path<String>,
    Json(input): Json<TagInput>,
) -> Result<Json<TagInfo>, DbError> {
    Ok(Json(db::update_tag(&state.db, &name, input).await?))
}

async fn delete_tag(
    _user: AuthUser,
    State(state): State<Arc<AppState>>,
    Path(name): Path<String>,
) -> Result<StatusCode, DbError> {
    db::delete_tag(&state.db, &name).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// An error of the LLM tools and the job, sent as `{"error": ...}` like the other admin errors.
struct ToolError(StatusCode, &'static str);

impl IntoResponse for ToolError {
    fn into_response(self) -> Response {
        (self.0, Json(serde_json::json!({ "error": self.1 }))).into_response()
    }
}

impl From<sqlx::Error> for ToolError {
    fn from(e: sqlx::Error) -> Self {
        tracing::error!("database error: {e}");
        ToolError(StatusCode::INTERNAL_SERVER_ERROR, "database error")
    }
}

fn ollama_unavailable(e: anyhow::Error) -> ToolError {
    tracing::warn!("ollama unavailable: {e:#}");
    ToolError(StatusCode::SERVICE_UNAVAILABLE, "ollama unavailable")
}

/// The form's question and answer, both non-blank, or a 400.
fn valid_draft(draft: Draft) -> Result<Draft, ToolError> {
    draft.validated().ok_or(ToolError(StatusCode::BAD_REQUEST, "invalid question"))
}

/// Tags the LLM picks for the form's question from the existing tags, plus at most one new tag. Nothing is saved.
async fn autotag(
    _user: AuthUser,
    State(state): State<Arc<AppState>>,
    Json(draft): Json<Draft>,
) -> Result<Json<TagSuggestion>, ToolError> {
    let draft = valid_draft(draft)?;
    let known = db::all_tags(&state.db).await?;
    Ok(Json(ai::suggest_tags(&state, &draft, &known).await.map_err(ollama_unavailable)?))
}

/// The LLM's review of the form's question and answer. Nothing is saved.
async fn check(
    _user: AuthUser,
    State(state): State<Arc<AppState>>,
    Json(draft): Json<Draft>,
) -> Result<Json<CheckReport>, ToolError> {
    let draft = valid_draft(draft)?;
    Ok(Json(ai::check(&state, &draft).await.map_err(ollama_unavailable)?))
}

/// Rewordings of the form's question that read well aloud. Nothing is saved.
async fn rephrase(
    _user: AuthUser,
    State(state): State<Arc<AppState>>,
    Json(draft): Json<Draft>,
) -> Result<Json<Rephrasings>, ToolError> {
    let draft = valid_draft(draft)?;
    Ok(Json(ai::rephrase(&state, &draft).await.map_err(ollama_unavailable)?))
}

async fn job_status() -> Json<JobStatus> {
    Json(JOB.status())
}

/// Starts tagging every untagged question with existing tags, one at a time, in the background: 409 while a run is
/// going, 400 when there are no tags to choose from.
async fn start_job(
    _user: AuthUser,
    State(state): State<Arc<AppState>>,
) -> Result<(StatusCode, Json<JobStatus>), ToolError> {
    let known = db::all_tags(&state.db).await?;
    if known.is_empty() {
        return Err(ToolError(StatusCode::BAD_REQUEST, "no tags"));
    }
    let ids = db::untagged_question_ids(&state.db).await?;
    let status = JOB.try_start(ids.len()).ok_or(ToolError(StatusCode::CONFLICT, "already running"))?;
    tokio::spawn(async move {
        let tag = |q: Question| {
            let (state, known) = (state.clone(), known.clone());
            async move { Ok(ai::suggest_tags(&state, &q.into(), &known).await?.tags) }
        };
        ai::run_job(&state.db, &JOB, ids, tag).await;
    });
    Ok((StatusCode::ACCEPTED, Json(status)))
}

/// Asks the job to stop after the question it is on.
async fn stop_job(_user: AuthUser) -> Json<JobStatus> {
    Json(JOB.request_stop())
}

#[cfg(test)]
mod tests {
    use super::*;
    use sqlx::PgPool;

    fn admin_question(id: &str, question: &str, tags: &[&str]) -> AdminQuestion {
        AdminQuestion {
            id: id.into(),
            question: question.into(),
            answer: "tak".into(),
            updated_at: chrono::Utc::now(),
            tags: tags.iter().map(|t| t.to_string()).collect(),
        }
    }

    #[test]
    fn export_lines_look_like_the_bundled_file() {
        let questions = vec![
            admin_question("5cc23ff2e1e1f036", "Ursynów \"jest\"?", &[]),
            admin_question("x", "B?", &["historia", "sport"]),
        ];
        assert_eq!(
            questions_jsonl(questions).unwrap(),
            "{\"id\": \"5cc23ff2e1e1f036\", \"question\": \"Ursynów \\\"jest\\\"?\", \"answer\": \"tak\"}\n\
             {\"id\": \"x\", \"question\": \"B?\", \"answer\": \"tak\", \"tags\": [\"historia\", \"sport\"]}\n"
        );
        assert_eq!(questions_jsonl(Vec::new()).unwrap(), "");
    }

    #[sqlx::test]
    async fn an_export_holds_the_stored_questions_and_ids(pool: PgPool) {
        let input = |question: &str, tags: &[&str]| QuestionInput {
            question: question.into(),
            answer: format!("{question} odpowiedź"),
            tags: tags.iter().map(|t| t.to_string()).collect(),
        };
        let a = db::create(&pool, input("Ile to \"dwa\" plus dwa?", &["sport", "historia"])).await.unwrap();
        db::create(&pool, input("Bez tagów?", &[])).await.unwrap();
        db::update(&pool, &a.id, input("Ile to dwa plus dwa, po zmianie?", &["sport"])).await.unwrap();

        let stored = db::export(&pool, &ListFilter::default()).await.unwrap();
        let expected: Vec<_> =
            stored.iter().map(|q| (q.id.clone(), q.question.clone(), q.answer.clone(), q.tags.clone())).collect();
        let text = |v: &serde_json::Value| v.as_str().map(str::to_string);
        let loaded: Vec<_> = questions_jsonl(stored)
            .unwrap()
            .lines()
            .map(|line| {
                let q: serde_json::Value = serde_json::from_str(line).unwrap();
                let tags = q["tags"].as_array().map(|t| t.iter().filter_map(text).collect()).unwrap_or_default();
                (text(&q["id"]).unwrap(), text(&q["question"]).unwrap(), text(&q["answer"]).unwrap(), tags)
            })
            .collect();
        assert_eq!(loaded, expected);
        // the edited question keeps the id of its original text
        assert!(loaded.iter().any(|q| q.0 == crate::question_id("Ile to \"dwa\" plus dwa?")));
        assert_eq!(loaded.len(), 2);
    }

    #[test]
    fn import_lines_read_the_export_format_and_skip_blank_lines() {
        let file = "\u{feff}{\"question\": \" A? \", \"answer\": \"a\", \"source\": \"s1\"}\r\n\n   \n\
                    {\"id\": \"x\", \"question\": \"B?\", \"answer\": \"b\", \"tags\": [\"sport\"]}";
        let lines: Vec<_> = import_lines(file)
            .unwrap()
            .into_iter()
            .map(|l| (l.id, l.input.question, l.input.answer, l.input.tags))
            .collect();
        assert_eq!(
            lines,
            vec![
                (None, "A?".to_string(), "a".to_string(), vec![]),
                (Some("x".to_string()), "B?".to_string(), "b".to_string(), vec!["sport".to_string()]),
            ]
        );
        assert!(import_lines("").unwrap().is_empty());
    }

    #[test]
    fn import_lines_report_every_bad_line_by_number() {
        let file = "{\"question\": \"A?\", \"answer\": \"a\"}\n\
                    nie json\n\
                    {\"question\": \"B?\"}\n\
                    {\"question\": \"C?\", \"answer\": \" \"}\n\
                    {\"id\": \" \", \"question\": \"D?\", \"answer\": \"d\"}\n\
                    {\"question\": \"E?\", \"answer\": \"e\", \"tags\": [\"a,b\"]}";
        let bad = |line, error: &str| BadLine { line, error: error.into() };
        assert_eq!(
            import_lines(file).unwrap_err(),
            vec![
                bad(2, "invalid json"),
                bad(3, "invalid json"),
                bad(4, "invalid answer"),
                bad(5, "invalid id"),
                bad(6, "invalid tags"),
            ]
        );
    }

    #[sqlx::test]
    async fn an_export_imports_back_unchanged(pool: PgPool) {
        let input = |question: &str, tags: &[&str]| QuestionInput {
            question: question.into(),
            answer: "tak".into(),
            tags: tags.iter().map(|t| t.to_string()).collect(),
        };
        db::create(&pool, input("A?", &["sport"])).await.unwrap();
        db::create(&pool, input("B?", &[])).await.unwrap();
        let before = db::export(&pool, &ListFilter::default()).await.unwrap();
        let file = questions_jsonl(db::export(&pool, &ListFilter::default()).await.unwrap()).unwrap();

        let report = db::import(&pool, import_lines(&file).unwrap()).await.unwrap();
        assert_eq!(report, ImportReport { added: 0, updated: 2, skipped: 0 });
        let after = db::export(&pool, &ListFilter::default()).await.unwrap();
        let rows =
            |qs: &[AdminQuestion]| qs.iter().map(|q| (q.id.clone(), q.question.clone(), q.tags.clone())).collect::<Vec<_>>();
        assert_eq!(rows(&after), rows(&before));
    }
}
