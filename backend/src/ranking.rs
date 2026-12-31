//! The ranking of questions by all players' answers (`GET /api/ranking`, ADR 0047): the easiest and the hardest.
//! Open to everyone, logged in or not. The SQL is in the "Ranking" section of `db.rs`.

use std::sync::Arc;

use axum::{
    extract::{Query, State},
    http::StatusCode,
    routing::get,
    Json, Router,
};
use serde::{Deserialize, Serialize};

use crate::{
    comma_list,
    db::{self, RankedQuestion},
    internal_error, AppState,
};

/// A question is ranked only with at least this many answers, so one lucky answer doesn't top the list.
const MIN_ANSWERS: i64 = 5;
/// Questions in each list.
const LIST_SIZE: i64 = 20;

pub fn router() -> Router<Arc<AppState>> {
    Router::new().route("/api/ranking", get(ranking))
}

#[derive(Deserialize)]
struct RankingQuery {
    /// Comma-separated; a question matches if it has any of them. All questions when absent or empty.
    tags: Option<String>,
}

/// `GET /api/ranking`.
#[derive(Debug, Serialize)]
pub struct Ranking {
    /// Questions with fewer answers are not ranked.
    pub min_answers: i64,
    /// Highest share of correct answers first.
    pub easiest: Vec<RankedQuestion>,
    /// Lowest share of correct answers first; never a question that is among the easiest.
    pub hardest: Vec<RankedQuestion>,
}

async fn ranking(
    State(state): State<Arc<AppState>>,
    Query(query): Query<RankingQuery>,
) -> Result<Json<Ranking>, StatusCode> {
    let tags = comma_list(query.tags.as_deref().unwrap_or_default());
    let rows = db::question_ranking(&state.db, MIN_ANSWERS, &tags, LIST_SIZE).await.map_err(internal_error)?;
    let (hardest, easiest) = rows.into_iter().partition(|q| q.hardest);
    Ok(Json(Ranking { min_answers: MIN_ANSWERS, easiest, hardest }))
}
