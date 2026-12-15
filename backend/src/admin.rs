//! `/api/admin/*`: JSON endpoints behind the admin page. No login (for now).

use std::sync::Arc;

use anyhow::Context;
use axum::{
    extract::{Path, Query, State},
    http::{header, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, put},
    Json, Router,
};
use serde::Serialize;
use serde_json::ser::Formatter;

use crate::{
    db::{self, AdminQuestion, DbError, ListFilter, Page, QuestionInput},
    AppState,
};

/// Headers of an export: JSON Lines, saved by the browser as a `questions.jsonl` file.
const EXPORT_HEADERS: [(header::HeaderName, &str); 2] = [
    (header::CONTENT_TYPE, "application/x-ndjson; charset=utf-8"),
    (header::CONTENT_DISPOSITION, "attachment; filename=\"questions.jsonl\""),
];

pub fn router() -> Router<Arc<AppState>> {
    Router::new()
        .route("/api/admin/questions", get(list).post(create))
        // a static segment wins over `:id`, so this is not taken for a question id
        .route("/api/admin/questions/export", get(export))
        .route("/api/admin/questions/:id", put(update).delete(delete))
        .route("/api/admin/sources", get(sources))
}

impl IntoResponse for DbError {
    fn into_response(self) -> Response {
        let (status, message) = match self {
            DbError::Invalid(field) => (StatusCode::BAD_REQUEST, format!("invalid {field}")),
            DbError::Duplicate => (StatusCode::CONFLICT, "duplicate question".into()),
            DbError::NotFound => (StatusCode::NOT_FOUND, "question not found".into()),
            DbError::Db(e) => {
                eprintln!("database error: {e}");
                (StatusCode::INTERNAL_SERVER_ERROR, "database error".into())
            }
        };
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
            eprintln!("export failed: {e:#}");
            Ok(StatusCode::INTERNAL_SERVER_ERROR.into_response())
        }
    }
}

/// One line of `questions.jsonl`; `source` and `tags` are left out when empty, as in the file.
#[derive(Serialize)]
struct FileLine {
    id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    source: Option<String>,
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
        let line = FileLine { id: q.id, source: q.source, question: q.question, answer: q.answer, tags: q.tags };
        line.serialize(&mut serde_json::Serializer::with_formatter(&mut out, FileFormatter))
            .with_context(|| format!("cannot serialize question {}", line.id))?;
        out.push(b'\n');
    }
    String::from_utf8(out).context("export is not UTF-8")
}

async fn sources(State(state): State<Arc<AppState>>) -> Result<Json<Vec<String>>, DbError> {
    Ok(Json(db::sources(&state.db).await?))
}

async fn create(
    State(state): State<Arc<AppState>>,
    Json(input): Json<QuestionInput>,
) -> Result<(StatusCode, Json<AdminQuestion>), DbError> {
    Ok((StatusCode::CREATED, Json(db::create(&state.db, input).await?)))
}

async fn update(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Json(input): Json<QuestionInput>,
) -> Result<Json<AdminQuestion>, DbError> {
    Ok(Json(db::update(&state.db, &id, input).await?))
}

async fn delete(State(state): State<Arc<AppState>>, Path(id): Path<String>) -> Result<StatusCode, DbError> {
    db::delete(&state.db, &id).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;
    use sqlx::PgPool;

    fn admin_question(id: &str, source: Option<&str>, question: &str, tags: &[&str]) -> AdminQuestion {
        AdminQuestion {
            id: id.into(),
            source: source.map(str::to_string),
            question: question.into(),
            answer: "tak".into(),
            updated_at: chrono::Utc::now(),
            tags: tags.iter().map(|t| t.to_string()).collect(),
        }
    }

    #[test]
    fn export_lines_look_like_the_bundled_file() {
        let questions = vec![
            admin_question("5cc23ff2e1e1f036", Some("s79e12"), "Ursynów \"jest\"?", &[]),
            admin_question("x", None, "B?", &["historia", "sport"]),
        ];
        assert_eq!(
            questions_jsonl(questions).unwrap(),
            "{\"id\": \"5cc23ff2e1e1f036\", \"source\": \"s79e12\", \"question\": \"Ursynów \\\"jest\\\"?\", \"answer\": \"tak\"}\n\
             {\"id\": \"x\", \"question\": \"B?\", \"answer\": \"tak\", \"tags\": [\"historia\", \"sport\"]}\n"
        );
        assert_eq!(questions_jsonl(Vec::new()).unwrap(), "");
    }

    #[sqlx::test]
    async fn an_export_holds_the_stored_questions_and_ids(pool: PgPool) {
        let input = |source: &str, question: &str, tags: &[&str]| QuestionInput {
            source: Some(source.into()),
            question: question.into(),
            answer: format!("{question} odpowiedź"),
            tags: tags.iter().map(|t| t.to_string()).collect(),
        };
        let a = db::create(&pool, input("s1", "Ile to \"dwa\" plus dwa?", &["sport", "historia"])).await.unwrap();
        db::create(&pool, input("", "Bez źródła?", &[])).await.unwrap();
        db::update(&pool, &a.id, input("s1", "Ile to dwa plus dwa, po zmianie?", &["sport"])).await.unwrap();

        let stored = db::export(&pool, &ListFilter::default()).await.unwrap();
        let expected: Vec<_> =
            stored.iter().map(|q| (q.id.clone(), q.source.clone(), q.question.clone(), q.answer.clone(), q.tags.clone())).collect();
        let text = |v: &serde_json::Value| v.as_str().map(str::to_string);
        let loaded: Vec<_> = questions_jsonl(stored)
            .unwrap()
            .lines()
            .map(|line| {
                let q: serde_json::Value = serde_json::from_str(line).unwrap();
                let tags = q["tags"].as_array().map(|t| t.iter().filter_map(text).collect()).unwrap_or_default();
                (text(&q["id"]).unwrap(), text(&q["source"]), text(&q["question"]).unwrap(), text(&q["answer"]).unwrap(), tags)
            })
            .collect();
        assert_eq!(loaded, expected);
        // the edited question keeps the id of its original text
        assert_eq!(loaded[0].0, crate::question_id("Ile to \"dwa\" plus dwa?"));
        assert_eq!(loaded.len(), 2);
    }
}
