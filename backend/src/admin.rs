//! `/api/admin/*`: JSON endpoints behind the admin page. No login (for now).

use std::sync::Arc;

use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, put},
    Json, Router,
};

use crate::{
    db::{self, AdminQuestion, DbError, ListFilter, Page, QuestionInput},
    AppState,
};

pub fn router() -> Router<Arc<AppState>> {
    Router::new()
        .route("/api/admin/questions", get(list).post(create))
        .route("/api/admin/questions/:id", put(update).delete(delete))
        .route("/api/admin/sources", get(sources))
}

impl IntoResponse for DbError {
    fn into_response(self) -> Response {
        let (status, message) = match self {
            DbError::Invalid(field) => (StatusCode::BAD_REQUEST, format!("{field} is empty")),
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
