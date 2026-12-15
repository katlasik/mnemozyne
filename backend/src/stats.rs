//! Statistics: the logged-in player's own (`GET /api/stats`) and the public ranking of all players
//! (`GET /api/ranking`). The SQL is in the "Statistics and ranking" section of `db.rs`. Only public player names
//! ever leave the server; e-mails and ids never do.

use std::sync::Arc;

use axum::{
    extract::{Query, State},
    http::StatusCode,
    routing::get,
    Json, Router,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;

use crate::{
    auth::AuthUser,
    db::{self, GameSummary, GlobalQuestion, PlayerQuestion, RankedPlayer, TagStat},
    internal_error, AppState,
};

/// A tag (or the untagged group) is ranked only with at least this many answers.
const MIN_TAG_ANSWERS: i64 = 5;
/// Games in the "recent games" chart.
const RECENT_GAMES: usize = 20;
/// A question is hard after this many wrong answers.
const HARD_MIN_WRONG: i64 = 2;
const HARD_QUESTIONS_LIMIT: i64 = 20;
/// A question is mastered when every answer was right and there were at least this many.
const MASTERED_MIN_ANSWERS: i64 = 3;
const MASTERED_LIMIT: i64 = 10;
/// Answers a player needs to appear in the all-time ranking.
const RANKING_MIN_ANSWERS: i64 = 50;
/// Answers a player needs to appear in the ranking of the last week.
const RANKING_MIN_ANSWERS_WEEK: i64 = 20;
const WEEK_DAYS: i64 = 7;
/// Answers (from all players) a question or tag needs to be shown in the global lists.
const MIN_GLOBAL_ANSWERS: i64 = 5;
const HARDEST_QUESTIONS_LIMIT: i64 = 15;
const EASIEST_QUESTIONS_LIMIT: i64 = 10;

pub fn router() -> Router<Arc<AppState>> {
    Router::new().route("/api/stats", get(stats)).route("/api/ranking", get(ranking_handler))
}

#[derive(Debug, Serialize)]
pub struct BestGame {
    pub started_at: DateTime<Utc>,
    pub correct: i64,
    pub answered: i64,
}

#[derive(Debug, Serialize)]
pub struct Summary {
    pub games_finished: i64,
    /// Games not played to the end (including one still running).
    pub games_interrupted: i64,
    pub answered: i64,
    pub correct: i64,
    /// Correct answers per finished game; `None` before the first finished game.
    pub average_score: Option<f64>,
    /// The finished game with the most correct answers (fewer answers, then the newest, on a tie).
    pub best_game: Option<BestGame>,
}

#[derive(Debug, Serialize)]
pub struct RecentGame {
    pub started_at: DateTime<Utc>,
    pub correct: i64,
    pub answered: i64,
}

/// `GET /api/stats`.
#[derive(Debug, Serialize)]
pub struct PlayerStats {
    pub summary: Summary,
    /// The last `RECENT_GAMES` games with at least one answer, oldest first.
    pub recent_games: Vec<RecentGame>,
    /// Tags with fewer answers are listed but not ranked.
    pub min_tag_answers: i64,
    /// Every tag the player answered, best share of correct answers first.
    pub tags: Vec<TagStat>,
    /// Wrong answers that make a question hard.
    pub hard_min_wrong: i64,
    pub hard_questions: Vec<PlayerQuestion>,
    /// Answers, all correct, that make a question mastered.
    pub mastered_min_answers: i64,
    pub mastered_questions: Vec<PlayerQuestion>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Period {
    Week,
    #[default]
    All,
}

#[derive(Deserialize)]
struct RankingQuery {
    #[serde(default)]
    period: Period,
}

/// The logged-in player's standing in the ranking.
#[derive(Debug, Serialize)]
pub struct RankingMe {
    /// Their answers in the period.
    pub answered: i64,
    /// Answers still needed to be ranked; 0 when ranked.
    pub missing: i64,
}

/// `GET /api/ranking`.
#[derive(Debug, Serialize)]
pub struct Ranking {
    pub period: Period,
    /// Answers in the period needed to be ranked.
    pub min_answers: i64,
    pub players: Vec<RankedPlayer>,
    /// `None` when logged out.
    pub me: Option<RankingMe>,
    /// Answers a question or tag needs to be listed below.
    pub min_question_answers: i64,
    /// Lowest share of correct answers first.
    pub hardest_questions: Vec<GlobalQuestion>,
    /// Highest share of correct answers first.
    pub easiest_questions: Vec<GlobalQuestion>,
    /// Lowest share of correct answers first.
    pub tags: Vec<TagStat>,
}

/// 401 also when the token names a user that no longer exists.
async fn stats(
    State(state): State<Arc<AppState>>,
    AuthUser(user_id): AuthUser,
) -> Result<Json<PlayerStats>, StatusCode> {
    db::user_name(&state.db, user_id).await.map_err(internal_error)?.ok_or(StatusCode::UNAUTHORIZED)?;
    Ok(Json(player_stats(&state.db, user_id).await.map_err(internal_error)?))
}

/// Open to everyone; a logged-in player also gets their own standing.
async fn ranking_handler(
    State(state): State<Arc<AppState>>,
    Query(query): Query<RankingQuery>,
    user: Option<AuthUser>,
) -> Result<Json<Ranking>, StatusCode> {
    let user_id = user.map(|AuthUser(id)| id);
    Ok(Json(ranking(&state.db, user_id, query.period, Utc::now()).await.map_err(internal_error)?))
}

pub async fn player_stats(pool: &PgPool, user_id: i64) -> Result<PlayerStats, sqlx::Error> {
    let games = db::list_games(pool, user_id).await?;
    Ok(PlayerStats {
        summary: summary(&games),
        recent_games: recent_games(&games),
        min_tag_answers: MIN_TAG_ANSWERS,
        tags: db::tag_stats(pool, Some(user_id), 0).await?,
        hard_min_wrong: HARD_MIN_WRONG,
        hard_questions: db::hard_questions(pool, user_id, HARD_MIN_WRONG, HARD_QUESTIONS_LIMIT).await?,
        mastered_min_answers: MASTERED_MIN_ANSWERS,
        mastered_questions: db::mastered_questions(pool, user_id, MASTERED_MIN_ANSWERS, MASTERED_LIMIT).await?,
    })
}

pub async fn ranking(
    pool: &PgPool,
    user_id: Option<i64>,
    period: Period,
    now: DateTime<Utc>,
) -> Result<Ranking, sqlx::Error> {
    let (since, min_answers) = match period {
        Period::Week => (Some(now - chrono::Duration::days(WEEK_DAYS)), RANKING_MIN_ANSWERS_WEEK),
        Period::All => (None, RANKING_MIN_ANSWERS),
    };
    let mut players = db::player_ranking(pool, since, min_answers).await?;
    for p in &mut players {
        p.me = Some(p.user_id) == user_id;
    }
    let me = match user_id {
        Some(id) => {
            let answered = db::answer_count(pool, id, since).await?;
            Some(RankingMe { answered, missing: (min_answers - answered).max(0) })
        }
        None => None,
    };
    let mut tags = db::tag_stats(pool, None, MIN_GLOBAL_ANSWERS).await?;
    tags.reverse();
    Ok(Ranking {
        period,
        min_answers,
        players,
        me,
        min_question_answers: MIN_GLOBAL_ANSWERS,
        hardest_questions: db::global_questions(pool, true, MIN_GLOBAL_ANSWERS, HARDEST_QUESTIONS_LIMIT).await?,
        easiest_questions: db::global_questions(pool, false, MIN_GLOBAL_ANSWERS, EASIEST_QUESTIONS_LIMIT).await?,
        tags,
    })
}

fn summary(games: &[GameSummary]) -> Summary {
    let finished: Vec<&GameSummary> = games.iter().filter(|g| g.finished_at.is_some()).collect();
    let average_score =
        (!finished.is_empty()).then(|| finished.iter().map(|g| g.correct).sum::<i64>() as f64 / finished.len() as f64);
    // `games` is newest first, so on a tie `min_by` keeps the newest
    let best_game = finished
        .iter()
        .min_by(|a, b| b.correct.cmp(&a.correct).then(a.answered.cmp(&b.answered)))
        .map(|g| BestGame { started_at: g.started_at, correct: g.correct, answered: g.answered });
    Summary {
        games_finished: finished.len() as i64,
        games_interrupted: (games.len() - finished.len()) as i64,
        answered: games.iter().map(|g| g.answered).sum(),
        correct: games.iter().map(|g| g.correct).sum(),
        average_score,
        best_game,
    }
}

/// `games` is newest first; the result is oldest first.
fn recent_games(games: &[GameSummary]) -> Vec<RecentGame> {
    let mut recent: Vec<RecentGame> = games
        .iter()
        .filter(|g| g.answered > 0)
        .take(RECENT_GAMES)
        .map(|g| RecentGame { started_at: g.started_at, correct: g.correct, answered: g.answered })
        .collect();
    recent.reverse();
    recent
}

#[cfg(test)]
mod tests {
    use super::*;

    fn game(id: i64, finished: bool, correct: i64, answered: i64) -> GameSummary {
        let started_at = DateTime::from_timestamp(1_800_000_000 - id * 3600, 0).unwrap();
        GameSummary { id, started_at, finished_at: finished.then_some(started_at), correct, answered }
    }

    #[test]
    fn the_best_game_prefers_more_correct_then_fewer_answers_then_the_newest() {
        // newest first, as `list_games` returns them
        let games = [game(1, true, 3, 5), game(2, true, 3, 4), game(3, true, 3, 4), game(4, false, 9, 9)];
        let best = summary(&games).best_game.unwrap();
        assert_eq!((best.started_at, best.correct, best.answered), (games[1].started_at, 3, 4));
    }

    #[test]
    fn recent_games_keep_the_newest_with_answers_oldest_first() {
        let games: Vec<_> = (0..25).map(|i| game(i, true, i, if i == 0 { 0 } else { 30 })).collect();
        let recent = recent_games(&games);
        assert_eq!(recent.len(), RECENT_GAMES);
        assert_eq!((recent[0].correct, recent[RECENT_GAMES - 1].correct), (20, 1));
    }

    #[test]
    fn the_period_defaults_to_all_time() {
        let q: RankingQuery = serde_json::from_str("{}").unwrap();
        assert_eq!(q.period, Period::All);
        let q: RankingQuery = serde_json::from_str(r#"{"period": "week"}"#).unwrap();
        assert_eq!(q.period, Period::Week);
    }
}
