//! Postgres: connection, migrations and every query (questions, users and their games).

use sqlx::{postgres::PgPoolOptions, PgPool};

use anyhow::Context;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::{question_id, PublicQuestion, Question};

const DEFAULT_PER_PAGE: i64 = 50;
const MAX_PER_PAGE: i64 = 200;
/// Longest tag accepted, in characters.
pub const MAX_TAG_CHARS: usize = 40;
/// Columns of an `AdminQuestion`, selected from `questions`; its tags come sorted.
const ADMIN_COLUMNS: &str = "id, source, question, answer, updated_at,
    ARRAY(SELECT tag FROM question_tags t WHERE t.question_id = questions.id ORDER BY tag) AS tags";

/// A question as the admin panel sees it.
#[derive(Debug, Serialize, sqlx::FromRow)]
pub struct AdminQuestion {
    pub id: String,
    pub source: Option<String>,
    pub question: String,
    pub answer: String,
    pub updated_at: DateTime<Utc>,
    /// Sorted.
    pub tags: Vec<String>,
}

/// Body of an admin create/update.
#[derive(Debug, Deserialize)]
pub struct QuestionInput {
    #[serde(default)]
    pub source: Option<String>,
    pub question: String,
    pub answer: String,
    /// The question's whole tag set; it replaces the stored one.
    #[serde(default)]
    pub tags: Vec<String>,
}

impl QuestionInput {
    /// Trims every field; question and answer must be non-empty, an empty source becomes `None`,
    /// and the tags must pass `valid_tags`.
    fn validated(self) -> Result<QuestionInput, DbError> {
        let question = self.question.trim().to_string();
        let answer = self.answer.trim().to_string();
        if question.is_empty() {
            return Err(DbError::Invalid("question"));
        }
        if answer.is_empty() {
            return Err(DbError::Invalid("answer"));
        }
        let source = self.source.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
        let tags = valid_tags(self.tags).ok_or(DbError::Invalid("tags"))?;
        Ok(QuestionInput { source, question, answer, tags })
    }
}

/// Trims every tag and returns them sorted, without duplicates. `None` when a tag is empty, longer
/// than `MAX_TAG_CHARS` or contains a comma (commas separate tags in query strings).
pub fn valid_tags(tags: Vec<String>) -> Option<Vec<String>> {
    let mut valid = tags.iter().map(|tag| valid_tag(tag)).collect::<Option<Vec<_>>>()?;
    valid.sort();
    valid.dedup();
    Some(valid)
}

/// The tag trimmed; `None` when it is empty, longer than `MAX_TAG_CHARS` or contains a comma.
pub fn valid_tag(tag: &str) -> Option<String> {
    let tag = tag.trim();
    (!tag.is_empty() && tag.chars().count() <= MAX_TAG_CHARS && !tag.contains(',')).then(|| tag.to_string())
}

/// Query string of the admin list.
#[derive(Debug, Default, Deserialize)]
pub struct ListFilter {
    pub q: Option<String>,
    pub source: Option<String>,
    /// Only questions carrying this tag.
    pub tag: Option<String>,
    pub page: Option<i64>,
    pub per_page: Option<i64>,
}

/// A tag in use, with how many questions carry it.
#[derive(Debug, PartialEq, Serialize, sqlx::FromRow)]
pub struct TagCount {
    pub tag: String,
    pub count: i64,
}

#[derive(Debug, Serialize)]
pub struct Page {
    pub total: i64,
    pub items: Vec<AdminQuestion>,
}

#[derive(Debug)]
pub enum DbError {
    /// The named field is empty or otherwise invalid (a bad tag).
    Invalid(&'static str),
    /// A unique column already holds this value (question text).
    Duplicate,
    NotFound,
    Db(sqlx::Error),
}

impl From<sqlx::Error> for DbError {
    fn from(e: sqlx::Error) -> Self {
        if e.as_database_error().is_some_and(|d| d.is_unique_violation()) {
            DbError::Duplicate
        } else {
            DbError::Db(e)
        }
    }
}

/// `%text%` for ILIKE, with LIKE's own wildcards in `text` matched literally.
fn like_pattern(text: &str) -> String {
    let escaped = text.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_");
    format!("%{escaped}%")
}

/// The admin list's filters: `$1` search pattern over question + answer, `$2` source, `$3` tag.
const LIST_WHERE: &str = "WHERE ($1::text IS NULL OR question ILIKE $1 OR answer ILIKE $1)
                           AND ($2::text IS NULL OR source = $2)
                           AND ($3::text IS NULL OR EXISTS
                                (SELECT 1 FROM question_tags t WHERE t.question_id = questions.id AND t.tag = $3))";
const LIST_ORDER: &str = "ORDER BY source NULLS LAST, question";

/// The `LIST_WHERE` parameters of `f`; a blank filter is `None` (matches everything).
fn list_params(f: &ListFilter) -> (Option<String>, Option<&str>, Option<&str>) {
    let search = f.q.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(like_pattern);
    let source = f.source.as_deref().filter(|s| !s.is_empty());
    let tag = f.tag.as_deref().filter(|s| !s.is_empty());
    (search, source, tag)
}

/// One page of questions, filtered by a search over question + answer, by source and by tag.
pub async fn list(pool: &PgPool, f: &ListFilter) -> Result<Page, DbError> {
    let per_page = f.per_page.unwrap_or(DEFAULT_PER_PAGE).clamp(1, MAX_PER_PAGE);
    let page = f.page.unwrap_or(1).max(1);
    let (search, source, tag) = list_params(f);
    let total: i64 = sqlx::query_scalar(&format!("SELECT COUNT(*) FROM questions {LIST_WHERE}"))
        .bind(&search)
        .bind(source)
        .bind(tag)
        .fetch_one(pool)
        .await?;
    let items = sqlx::query_as(&format!("SELECT {ADMIN_COLUMNS} FROM questions {LIST_WHERE} {LIST_ORDER} LIMIT $4 OFFSET $5"))
        .bind(&search)
        .bind(source)
        .bind(tag)
        .bind(per_page)
        .bind((page - 1).saturating_mul(per_page))
        .fetch_all(pool)
        .await?;
    Ok(Page { total, items })
}

/// Every question matching the admin list's filters, in the list's order; paging is ignored.
pub async fn export(pool: &PgPool, f: &ListFilter) -> Result<Vec<AdminQuestion>, DbError> {
    let (search, source, tag) = list_params(f);
    Ok(sqlx::query_as(&format!("SELECT {ADMIN_COLUMNS} FROM questions {LIST_WHERE} {LIST_ORDER}"))
        .bind(&search)
        .bind(source)
        .bind(tag)
        .fetch_all(pool)
        .await?)
}

pub async fn sources(pool: &PgPool) -> Result<Vec<String>, DbError> {
    Ok(sqlx::query_scalar(
        "SELECT DISTINCT source FROM questions WHERE source IS NOT NULL ORDER BY source",
    )
    .fetch_all(pool)
    .await?)
}

/// Every tag in use, sorted, with how many questions carry it.
pub async fn tags(pool: &PgPool) -> Result<Vec<TagCount>, sqlx::Error> {
    sqlx::query_as("SELECT tag, COUNT(*) AS count FROM question_tags GROUP BY tag ORDER BY tag").fetch_all(pool).await
}

/// Replaces the question's tags with `tags` (already validated); a tag that does not exist yet is created
/// (by a trigger on `question_tags`).
async fn replace_tags(tx: &mut sqlx::PgConnection, id: &str, tags: &[String]) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM question_tags WHERE question_id = $1").bind(id).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO question_tags (question_id, tag) SELECT $1, UNNEST($2::text[])")
        .bind(id)
        .bind(tags)
        .execute(&mut *tx)
        .await?;
    Ok(())
}

async fn admin_question(tx: &mut sqlx::PgConnection, id: &str) -> Result<AdminQuestion, sqlx::Error> {
    sqlx::query_as(&format!("SELECT {ADMIN_COLUMNS} FROM questions WHERE id = $1")).bind(id).fetch_one(tx).await
}

/// Adds a question with its tags; its id is the hash of its text, or of `text#2`, `text#3`, … when
/// that id is still held by a question whose text was since edited.
pub async fn create(pool: &PgPool, input: QuestionInput) -> Result<AdminQuestion, DbError> {
    let input = input.validated()?;
    let mut tx = pool.begin().await?;
    let mut id = question_id(&input.question);
    for n in 2.. {
        let taken: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM questions WHERE id = $1)")
            .bind(&id)
            .fetch_one(&mut *tx)
            .await?;
        if !taken {
            break;
        }
        id = question_id(&format!("{}#{n}", input.question));
    }
    sqlx::query("INSERT INTO questions (id, source, question, answer) VALUES ($1, $2, $3, $4)")
        .bind(&id)
        .bind(&input.source)
        .bind(&input.question)
        .bind(&input.answer)
        .execute(&mut *tx)
        .await?;
    replace_tags(&mut tx, &id, &input.tags).await?;
    let created = admin_question(&mut tx, &id).await?;
    tx.commit().await?;
    Ok(created)
}

/// Changes a question's text, answer, source and tags; its id stays the same.
pub async fn update(pool: &PgPool, id: &str, input: QuestionInput) -> Result<AdminQuestion, DbError> {
    let input = input.validated()?;
    let mut tx = pool.begin().await?;
    let updated = sqlx::query(
        "UPDATE questions SET source = $2, question = $3, answer = $4, updated_at = now() WHERE id = $1",
    )
    .bind(id)
    .bind(&input.source)
    .bind(&input.question)
    .bind(&input.answer)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if updated == 0 {
        return Err(DbError::NotFound);
    }
    replace_tags(&mut tx, id, &input.tags).await?;
    let question = admin_question(&mut tx, id).await?;
    tx.commit().await?;
    Ok(question)
}

pub async fn delete(pool: &PgPool, id: &str) -> Result<(), DbError> {
    let deleted = sqlx::query("DELETE FROM questions WHERE id = $1")
        .bind(id)
        .execute(pool)
        .await?
        .rows_affected();
    if deleted == 0 {
        return Err(DbError::NotFound);
    }
    Ok(())
}

/// Up to `n` random questions, without answers. With `tags`, only questions carrying any of them.
pub async fn random_round(pool: &PgPool, n: i64, tags: &[String]) -> Result<Vec<PublicQuestion>, sqlx::Error> {
    sqlx::query_as(
        "SELECT id, question FROM questions
         WHERE cardinality($2::text[]) = 0
            OR EXISTS (SELECT 1 FROM question_tags t WHERE t.question_id = questions.id AND t.tag = ANY ($2))
         ORDER BY random() LIMIT $1",
    )
    .bind(n)
    .bind(tags)
    .fetch_all(pool)
    .await
}

pub async fn get_question(pool: &PgPool, id: &str) -> Result<Option<Question>, sqlx::Error> {
    sqlx::query_as("SELECT id, question, answer FROM questions WHERE id = $1")
        .bind(id)
        .fetch_optional(pool)
        .await
}

#[derive(Debug, sqlx::FromRow)]
pub struct UserLogin {
    pub id: i64,
    pub name: String,
    /// PHC string. `None` for an account made through Google, which has no password.
    pub password_hash: Option<String>,
}

/// A user found when signing in with Google.
#[derive(Debug, PartialEq, sqlx::FromRow)]
pub struct UserRef {
    pub id: i64,
    pub name: String,
}

/// A game on the profile page.
#[derive(Debug, Serialize, sqlx::FromRow)]
pub struct GameSummary {
    pub id: i64,
    pub started_at: DateTime<Utc>,
    /// `None` while the game is running or when it was abandoned.
    pub finished_at: Option<DateTime<Utc>>,
    pub correct: i64,
    pub answered: i64,
}

#[derive(Debug, Serialize, sqlx::FromRow)]
pub struct GameAnswer {
    pub question: String,
    pub expected: String,
    pub transcript: String,
    pub correct: bool,
}

#[derive(Debug, Serialize)]
pub struct GameDetail {
    pub id: i64,
    pub started_at: DateTime<Utc>,
    pub finished_at: Option<DateTime<Utc>>,
    /// In the order they were given.
    pub answers: Vec<GameAnswer>,
}

/// What `GET /api/me` shows the player about their own account.
#[derive(Debug, Serialize, sqlx::FromRow)]
pub struct Account {
    /// Public: other players see it.
    pub name: String,
    /// Private. `None` for an account made before e-mail login.
    pub email: Option<String>,
    /// False for an account made through Google, until the player sets a password.
    pub has_password: bool,
    pub google_linked: bool,
}

/// Unique indexes on `users` (migrations `20261215200000_user_email.sql` and `20261215300000_google_sso.sql`).
const USERS_EMAIL_INDEX: &str = "users_email_lower_key";
const USERS_NAME_INDEX: &str = "users_name_lower_key";
const USERS_GOOGLE_SUB_INDEX: &str = "users_google_sub_key";

/// Why `create_user` or `rename_user` failed.
#[derive(Debug)]
pub enum NewUserError {
    /// Another account has this e-mail, ignoring case.
    EmailTaken,
    /// Another account has this player name, ignoring case.
    NameTaken,
    Db(sqlx::Error),
}

impl From<sqlx::Error> for NewUserError {
    fn from(e: sqlx::Error) -> Self {
        match e.as_database_error().filter(|d| d.is_unique_violation()).and_then(|d| d.constraint()) {
            Some(USERS_EMAIL_INDEX) => NewUserError::EmailTaken,
            Some(USERS_NAME_INDEX) => NewUserError::NameTaken,
            _ => NewUserError::Db(e),
        }
    }
}

/// Adds a user and returns their id. `email` and `name` are stored as given and must be unique ignoring case.
pub async fn create_user(pool: &PgPool, email: &str, name: &str, password_hash: &str) -> Result<i64, NewUserError> {
    Ok(sqlx::query_scalar("INSERT INTO users (email, name, password_hash) VALUES ($1, $2, $3) RETURNING id")
        .bind(email)
        .bind(name)
        .bind(password_hash)
        .fetch_one(pool)
        .await?)
}

/// Adds a user who signs in with Google (no password) and returns their id. The same uniqueness rules as
/// `create_user`.
pub async fn create_google_user(pool: &PgPool, email: &str, name: &str, google_sub: &str) -> Result<i64, NewUserError> {
    Ok(sqlx::query_scalar("INSERT INTO users (email, name, google_sub) VALUES ($1, $2, $3) RETURNING id")
        .bind(email)
        .bind(name)
        .bind(google_sub)
        .fetch_one(pool)
        .await?)
}

/// The user linked to this Google account.
pub async fn find_user_by_google_sub(pool: &PgPool, google_sub: &str) -> Result<Option<UserRef>, sqlx::Error> {
    sqlx::query_as("SELECT id, name FROM users WHERE google_sub = $1").bind(google_sub).fetch_optional(pool).await
}

/// Links the Google account to the user with this e-mail (ignoring case) and returns that user; `None` when
/// no user has the e-mail or theirs is already linked to another Google account.
pub async fn attach_google_sub(pool: &PgPool, email: &str, google_sub: &str) -> Result<Option<UserRef>, sqlx::Error> {
    sqlx::query_as(
        "UPDATE users SET google_sub = $2 WHERE lower(email) = lower($1) AND google_sub IS NULL RETURNING id, name",
    )
    .bind(email)
    .bind(google_sub)
    .fetch_optional(pool)
    .await
}

/// The user with this e-mail, ignoring case. Accounts without an e-mail are never found.
pub async fn find_user_by_email(pool: &PgPool, email: &str) -> Result<Option<UserLogin>, sqlx::Error> {
    sqlx::query_as("SELECT id, name, password_hash FROM users WHERE lower(email) = lower($1)")
        .bind(email)
        .fetch_optional(pool)
        .await
}

pub async fn user_name(pool: &PgPool, user_id: i64) -> Result<Option<String>, sqlx::Error> {
    sqlx::query_scalar("SELECT name FROM users WHERE id = $1").bind(user_id).fetch_optional(pool).await
}

pub async fn account(pool: &PgPool, user_id: i64) -> Result<Option<Account>, sqlx::Error> {
    sqlx::query_as(
        "SELECT name, email, password_hash IS NOT NULL AS has_password, google_sub IS NOT NULL AS google_linked
         FROM users WHERE id = $1",
    )
    .bind(user_id)
    .fetch_optional(pool)
    .await
}

/// Gives the user a new player name, stored as given; the same uniqueness rule as `create_user`, so only
/// the user's own name may come back in another case. False when the user does not exist.
pub async fn rename_user(pool: &PgPool, user_id: i64, name: &str) -> Result<bool, NewUserError> {
    let updated = sqlx::query("UPDATE users SET name = $2 WHERE id = $1").bind(user_id).bind(name).execute(pool).await?;
    Ok(updated.rows_affected() > 0)
}

/// The user's password hash: `None` when the user does not exist, `Some(None)` for an account without a password.
pub async fn password_hash(pool: &PgPool, user_id: i64) -> Result<Option<Option<String>>, sqlx::Error> {
    sqlx::query_scalar("SELECT password_hash FROM users WHERE id = $1").bind(user_id).fetch_optional(pool).await
}

/// Replaces (or sets the first) password hash of the user; false when the user does not exist.
pub async fn set_password_hash(pool: &PgPool, user_id: i64, hash: &str) -> Result<bool, sqlx::Error> {
    let updated =
        sqlx::query("UPDATE users SET password_hash = $2 WHERE id = $1").bind(user_id).bind(hash).execute(pool).await?;
    Ok(updated.rows_affected() > 0)
}

/// What linking a Google account to a logged-in user did.
#[derive(Debug, PartialEq)]
pub enum GoogleLink {
    /// The user is now (or already was) linked to this Google account.
    Linked,
    /// Another user is linked to this Google account.
    Taken,
    /// The user does not exist or is linked to another Google account.
    Refused,
}

/// Links the Google account to the user, unless they are linked to another one or the Google account to
/// another user.
pub async fn link_google_sub(pool: &PgPool, user_id: i64, google_sub: &str) -> Result<GoogleLink, sqlx::Error> {
    let updated = sqlx::query(
        "UPDATE users SET google_sub = $2 WHERE id = $1 AND (google_sub IS NULL OR google_sub = $2)",
    )
    .bind(user_id)
    .bind(google_sub)
    .execute(pool)
    .await;
    match updated {
        Ok(done) if done.rows_affected() > 0 => Ok(GoogleLink::Linked),
        Ok(_) => Ok(GoogleLink::Refused),
        Err(e) if e.as_database_error().and_then(|d| d.constraint()) == Some(USERS_GOOGLE_SUB_INDEX) => {
            Ok(GoogleLink::Taken)
        }
        Err(e) => Err(e),
    }
}

/// Deletes the user, with their games and answers, if `name` is their player name ignoring case;
/// false (nothing deleted) otherwise.
pub async fn delete_user(pool: &PgPool, user_id: i64, name: &str) -> Result<bool, sqlx::Error> {
    let deleted = sqlx::query("DELETE FROM users WHERE id = $1 AND lower(name) = lower($2)")
        .bind(user_id)
        .bind(name)
        .execute(pool)
        .await?;
    Ok(deleted.rows_affected() > 0)
}

/// Starts a game for the user and returns its id.
pub async fn create_game(pool: &PgPool, user_id: i64) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar("INSERT INTO games (user_id) VALUES ($1) RETURNING id").bind(user_id).fetch_one(pool).await
}

/// Marks the user's game finished (keeping an earlier finish time); false when it is not theirs.
pub async fn finish_game(pool: &PgPool, user_id: i64, game_id: i64) -> Result<bool, sqlx::Error> {
    let updated = sqlx::query(
        "UPDATE games SET finished_at = COALESCE(finished_at, now()) WHERE id = $1 AND user_id = $2",
    )
    .bind(game_id)
    .bind(user_id)
    .execute(pool)
    .await?
    .rows_affected();
    Ok(updated > 0)
}

/// Records an answer in the user's unfinished game, copying the question and its expected answer.
/// False (nothing saved) when the game is not theirs or is already finished.
pub async fn save_answer(
    pool: &PgPool,
    user_id: i64,
    game_id: i64,
    q: &Question,
    transcript: &str,
    correct: bool,
) -> Result<bool, sqlx::Error> {
    let inserted = sqlx::query(
        "INSERT INTO game_answers (game_id, question_id, question, expected, transcript, correct)
         SELECT id, $3, $4, $5, $6, $7 FROM games WHERE id = $1 AND user_id = $2 AND finished_at IS NULL",
    )
    .bind(game_id)
    .bind(user_id)
    .bind(&q.id)
    .bind(&q.question)
    .bind(&q.answer)
    .bind(transcript)
    .bind(correct)
    .execute(pool)
    .await?
    .rows_affected();
    Ok(inserted > 0)
}

/// The user's games, newest first, with how many answers each has and how many were correct.
pub async fn list_games(pool: &PgPool, user_id: i64) -> Result<Vec<GameSummary>, sqlx::Error> {
    sqlx::query_as(
        "SELECT g.id, g.started_at, g.finished_at,
                COUNT(a.id) FILTER (WHERE a.correct) AS correct, COUNT(a.id) AS answered
         FROM games g LEFT JOIN game_answers a ON a.game_id = g.id
         WHERE g.user_id = $1
         GROUP BY g.id
         ORDER BY g.started_at DESC, g.id DESC",
    )
    .bind(user_id)
    .fetch_all(pool)
    .await
}

/// One of the user's games with its answers; `None` when it is not theirs.
pub async fn game_detail(pool: &PgPool, user_id: i64, game_id: i64) -> Result<Option<GameDetail>, sqlx::Error> {
    let game: Option<(i64, DateTime<Utc>, Option<DateTime<Utc>>)> =
        sqlx::query_as("SELECT id, started_at, finished_at FROM games WHERE id = $1 AND user_id = $2")
            .bind(game_id)
            .bind(user_id)
            .fetch_optional(pool)
            .await?;
    let Some((id, started_at, finished_at)) = game else {
        return Ok(None);
    };
    let answers = sqlx::query_as(
        "SELECT question, expected, transcript, correct FROM game_answers WHERE game_id = $1 ORDER BY answered_at, id",
    )
    .bind(id)
    .fetch_all(pool)
    .await?;
    Ok(Some(GameDetail { id, started_at, finished_at, answers }))
}

/// Connects to Postgres and applies the migrations in `migrations/`.
pub async fn connect(url: &str) -> anyhow::Result<PgPool> {
    let pool = PgPoolOptions::new()
        .max_connections(5)
        .acquire_timeout(std::time::Duration::from_secs(5))
        .connect(url)
        .await
        .context("cannot connect")?;
    sqlx::migrate!().run(&pool).await.context("migrations failed")?;
    Ok(pool)
}

pub async fn count(pool: &PgPool) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar("SELECT COUNT(*) FROM questions").fetch_one(pool).await
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Inserts questions with the given ids directly, bypassing `create` (which derives ids from the text).
    async fn insert(pool: &PgPool, rows: &[(&str, &str, &str)]) {
        for &(id, question, answer) in rows {
            sqlx::query("INSERT INTO questions (id, question, answer) VALUES ($1, $2, $3)")
                .bind(id)
                .bind(question)
                .bind(answer)
                .execute(pool)
                .await
                .unwrap();
        }
    }

    #[sqlx::test]
    async fn round_has_at_most_n_questions_and_no_answers(pool: PgPool) {
        insert(&pool, &[("a1", "Q1?", "A1"), ("a2", "Q2?", "A2"), ("a3", "Q3?", "A3")]).await;
        assert_eq!(random_round(&pool, 2, &[]).await.unwrap().len(), 2);
        let round = random_round(&pool, 40, &[]).await.unwrap();
        assert_eq!(round.len(), 3);
        let json = serde_json::to_string(&round).unwrap();
        assert!(!json.contains("answer") && !json.contains("A1"), "{json}");
    }

    #[sqlx::test]
    async fn get_question_finds_by_id_and_misses_deleted(pool: PgPool) {
        insert(&pool, &[("a1", "Q1?", "A1")]).await;
        assert_eq!(get_question(&pool, "a1").await.unwrap().unwrap().answer, "A1");
        sqlx::query("DELETE FROM questions WHERE id = 'a1'").execute(&pool).await.unwrap();
        assert!(get_question(&pool, "a1").await.unwrap().is_none());
    }

    fn input(source: &str, question: &str, answer: &str) -> QuestionInput {
        tagged(source, question, answer, &[])
    }

    fn tagged(source: &str, question: &str, answer: &str, tags: &[&str]) -> QuestionInput {
        let tags = tags.iter().map(|t| t.to_string()).collect();
        QuestionInput { source: Some(source.into()), question: question.into(), answer: answer.into(), tags }
    }

    fn filter(q: &str, source: &str, page: i64, per_page: i64) -> ListFilter {
        let opt = |s: &str| (!s.is_empty()).then(|| s.to_string());
        ListFilter { q: opt(q), source: opt(source), tag: None, page: Some(page), per_page: Some(per_page) }
    }

    fn strings(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn valid_tags_trims_sorts_and_drops_duplicates() {
        assert_eq!(valid_tags(strings(&[" sport", "historia ", "sport"])), Some(strings(&["historia", "sport"])));
        assert_eq!(valid_tags(Vec::new()), Some(Vec::new()));
        assert_eq!(valid_tags(strings(&[&"ż".repeat(MAX_TAG_CHARS)])), Some(strings(&[&"ż".repeat(MAX_TAG_CHARS)])));
    }

    #[test]
    fn valid_tags_rejects_empty_too_long_and_comma_tags() {
        assert_eq!(valid_tags(strings(&["ok", "  "])), None);
        assert_eq!(valid_tags(strings(&[&"a".repeat(MAX_TAG_CHARS + 1)])), None);
        assert_eq!(valid_tags(strings(&["a,b"])), None);
    }

    #[sqlx::test]
    async fn round_respects_count_and_matches_any_of_the_tags(pool: PgPool) {
        create(&pool, tagged("", "A?", "a", &["sport"])).await.unwrap();
        create(&pool, tagged("", "B?", "b", &["historia", "sport"])).await.unwrap();
        create(&pool, tagged("", "C?", "c", &["geografia"])).await.unwrap();
        create(&pool, input("", "D?", "d")).await.unwrap();
        assert_eq!(random_round(&pool, 3, &[]).await.unwrap().len(), 3);
        let texts = |round: Vec<PublicQuestion>| {
            let mut t: Vec<String> = round.into_iter().map(|q| q.question).collect();
            t.sort();
            t
        };
        assert_eq!(texts(random_round(&pool, 10, &strings(&["sport"])).await.unwrap()), ["A?", "B?"]);
        assert_eq!(texts(random_round(&pool, 10, &strings(&["historia", "geografia"])).await.unwrap()), ["B?", "C?"]);
        assert_eq!(random_round(&pool, 1, &strings(&["sport"])).await.unwrap().len(), 1);
        assert!(random_round(&pool, 10, &strings(&["Sport"])).await.unwrap().is_empty());
    }

    #[sqlx::test]
    async fn tags_lists_only_used_tags_sorted_with_counts(pool: PgPool) {
        assert!(tags(&pool).await.unwrap().is_empty());
        create(&pool, tagged("", "A?", "a", &["sport", "historia"])).await.unwrap();
        let b = create(&pool, tagged("", "B?", "b", &["sport", "geografia"])).await.unwrap();
        update(&pool, &b.id, tagged("", "B?", "b", &["sport"])).await.unwrap();
        let counts: Vec<_> = tags(&pool).await.unwrap().into_iter().map(|t| (t.tag, t.count)).collect();
        assert_eq!(counts, vec![("historia".to_string(), 1), ("sport".to_string(), 2)]);
    }

    #[sqlx::test]
    async fn create_and_update_replace_the_whole_tag_set(pool: PgPool) {
        let q = create(&pool, tagged("", "Q?", "a", &["b", " a ", "b"])).await.unwrap();
        assert_eq!(q.tags, ["a", "b"]);
        let q = update(&pool, &q.id, tagged("", "Q?", "a", &["c", "a"])).await.unwrap();
        assert_eq!(q.tags, ["a", "c"]);
        let q = update(&pool, &q.id, input("", "Q?", "a")).await.unwrap();
        assert!(q.tags.is_empty());
        assert!(tags(&pool).await.unwrap().is_empty());
    }

    #[sqlx::test]
    async fn an_invalid_tag_rejects_the_whole_write(pool: PgPool) {
        let bad = tagged("", "Q?", "a", &["a,b"]);
        assert!(matches!(create(&pool, bad).await, Err(DbError::Invalid("tags"))));
        assert_eq!(count(&pool).await.unwrap(), 0);
        let q = create(&pool, tagged("", "Q?", "a", &["ok"])).await.unwrap();
        let bad = tagged("", "Q edited?", "a", &["ok", " "]);
        assert!(matches!(update(&pool, &q.id, bad).await, Err(DbError::Invalid("tags"))));
        let now = list(&pool, &ListFilter::default()).await.unwrap().items.remove(0);
        assert_eq!((now.question.as_str(), now.tags), ("Q?", strings(&["ok"])));
    }

    #[sqlx::test]
    async fn a_failed_update_leaves_the_tags_alone(pool: PgPool) {
        create(&pool, input("", "A?", "a")).await.unwrap();
        let b = create(&pool, tagged("", "B?", "b", &["x"])).await.unwrap();
        assert!(matches!(update(&pool, &b.id, tagged("", "A?", "b", &["y"])).await, Err(DbError::Duplicate)));
        assert_eq!(tags(&pool).await.unwrap(), vec![TagCount { tag: "x".into(), count: 1 }]);
    }

    #[sqlx::test]
    async fn list_filters_by_tag_together_with_the_other_filters(pool: PgPool) {
        create(&pool, tagged("s1", "A?", "a", &["sport", "historia"])).await.unwrap();
        create(&pool, tagged("s2", "B?", "b", &["sport"])).await.unwrap();
        create(&pool, tagged("s1", "C?", "c", &["historia"])).await.unwrap();
        let by_tag = |q: &str, source: &str, tag: &str| ListFilter { tag: Some(tag.into()), ..filter(q, source, 1, 50) };
        let sport = list(&pool, &by_tag("", "", "sport")).await.unwrap();
        assert_eq!((sport.total, sport.items[0].question.as_str()), (2, "A?"));
        assert_eq!(sport.items[0].tags, ["historia", "sport"]);
        assert_eq!(list(&pool, &by_tag("", "s1", "sport")).await.unwrap().total, 1);
        assert_eq!(list(&pool, &by_tag("C?", "", "historia")).await.unwrap().total, 1);
        assert_eq!(list(&pool, &by_tag("", "", "nope")).await.unwrap().total, 0);
        assert_eq!(list(&pool, &by_tag("", "", "")).await.unwrap().total, 3);
    }

    #[sqlx::test]
    async fn export_applies_the_list_filters_in_list_order_without_paging(pool: PgPool) {
        create(&pool, tagged("s2", "A?", "a", &["sport"])).await.unwrap();
        create(&pool, input("", "B?", "b")).await.unwrap();
        create(&pool, tagged("s1", "C?", "c", &["sport"])).await.unwrap();
        create(&pool, input("s1", "D?", "d")).await.unwrap();
        async fn questions(pool: &PgPool, f: ListFilter) -> Vec<String> {
            export(pool, &f).await.unwrap().into_iter().map(|q| q.question).collect()
        }
        assert_eq!(questions(&pool, filter("", "", 2, 1)).await, ["C?", "D?", "A?", "B?"]);
        assert_eq!(questions(&pool, filter("", "s1", 1, 50)).await, ["C?", "D?"]);
        let sport = ListFilter { tag: Some("sport".into()), ..filter("", "", 1, 50) };
        assert_eq!(questions(&pool, sport).await, ["C?", "A?"]);
        assert_eq!(questions(&pool, filter("d", "", 1, 50)).await, ["D?"]);
    }

    #[sqlx::test]
    async fn deleting_a_question_deletes_its_tags(pool: PgPool) {
        let q = create(&pool, tagged("", "Q?", "a", &["sport"])).await.unwrap();
        delete(&pool, &q.id).await.unwrap();
        let left: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM question_tags").fetch_one(&pool).await.unwrap();
        assert_eq!(left, 0);
        assert!(tags(&pool).await.unwrap().is_empty());
    }

    #[sqlx::test]
    async fn create_derives_id_from_text(pool: PgPool) {
        let q = create(&pool, input("", "  Nowe pytanie? ", " tak ")).await.unwrap();
        assert_eq!(q.id, crate::question_id("Nowe pytanie?"));
        assert_eq!((q.source, q.question.as_str(), q.answer.as_str()), (None, "Nowe pytanie?", "tak"));
    }

    #[sqlx::test]
    async fn create_rejects_blank_fields(pool: PgPool) {
        assert!(matches!(create(&pool, input("s", "  ", "a")).await, Err(DbError::Invalid("question"))));
        assert!(matches!(create(&pool, input("s", "Q?", "")).await, Err(DbError::Invalid("answer"))));
        assert_eq!(count(&pool).await.unwrap(), 0);
    }

    #[sqlx::test]
    async fn create_rejects_duplicate_text(pool: PgPool) {
        create(&pool, input("s", "Q?", "a")).await.unwrap();
        assert!(matches!(create(&pool, input("t", "Q?", "b")).await, Err(DbError::Duplicate)));
    }

    #[sqlx::test]
    async fn create_retries_when_hash_id_is_taken(pool: PgPool) {
        // a question whose text was edited away from "X?" still holds X?'s hash id
        let taken = crate::question_id("X?");
        insert(&pool, &[(taken.as_str(), "Y?", "y")]).await;
        let q = create(&pool, input("", "X?", "x")).await.unwrap();
        assert_eq!(q.id, crate::question_id("X?#2"));
    }

    #[sqlx::test]
    async fn update_keeps_id_and_bumps_updated_at(pool: PgPool) {
        let before = create(&pool, input("s", "Q?", "a")).await.unwrap();
        let after = update(&pool, &before.id, input("t", "Q edited?", "b")).await.unwrap();
        assert_eq!(after.id, before.id);
        assert_eq!((after.source.as_deref(), after.question.as_str(), after.answer.as_str()), (Some("t"), "Q edited?", "b"));
        assert!(after.updated_at > before.updated_at);
        assert_eq!(get_question(&pool, &before.id).await.unwrap().unwrap().answer, "b");
    }

    #[sqlx::test]
    async fn update_to_existing_text_is_duplicate_and_changes_nothing(pool: PgPool) {
        create(&pool, input("s", "A?", "a")).await.unwrap();
        let b = create(&pool, input("s", "B?", "b")).await.unwrap();
        assert!(matches!(update(&pool, &b.id, input("s", "A?", "changed")).await, Err(DbError::Duplicate)));
        let b_now = get_question(&pool, &b.id).await.unwrap().unwrap();
        assert_eq!((b_now.question.as_str(), b_now.answer.as_str()), ("B?", "b"));
    }

    #[sqlx::test]
    async fn update_and_delete_unknown_id_are_not_found(pool: PgPool) {
        assert!(matches!(update(&pool, "nope", input("s", "Q?", "a")).await, Err(DbError::NotFound)));
        assert!(matches!(delete(&pool, "nope").await, Err(DbError::NotFound)));
        let q = create(&pool, input("s", "Q?", "a")).await.unwrap();
        delete(&pool, &q.id).await.unwrap();
        assert!(get_question(&pool, &q.id).await.unwrap().is_none());
    }

    #[sqlx::test]
    async fn list_searches_question_and_answer_case_insensitively(pool: PgPool) {
        create(&pool, input("s", "Ursynów jest dzielnicą której stolicy?", "Warszawy")).await.unwrap();
        create(&pool, input("s", "Inne pytanie?", "nic")).await.unwrap();
        let by_question = list(&pool, &filter("URSYNÓW", "", 1, 50)).await.unwrap();
        assert_eq!((by_question.total, by_question.items.len()), (1, 1));
        let by_answer = list(&pool, &filter("warszawy", "", 1, 50)).await.unwrap();
        assert_eq!(by_answer.items[0].answer, "Warszawy");
    }

    #[sqlx::test]
    async fn list_treats_percent_and_underscore_literally(pool: PgPool) {
        create(&pool, input("s", "Rabat 50% ceny?", "tak")).await.unwrap();
        create(&pool, input("s", "Rabat 500 ceny?", "nie")).await.unwrap();
        create(&pool, input("s", "Pole a_b?", "tak")).await.unwrap();
        create(&pool, input("s", "Pole axb?", "nie")).await.unwrap();
        assert_eq!(list(&pool, &filter("50%", "", 1, 50)).await.unwrap().total, 1);
        assert_eq!(list(&pool, &filter("a_b", "", 1, 50)).await.unwrap().total, 1);
    }

    #[sqlx::test]
    async fn list_filters_by_source_and_paginates(pool: PgPool) {
        create(&pool, input("s1", "A?", "a")).await.unwrap();
        create(&pool, input("s1", "B?", "b")).await.unwrap();
        create(&pool, input("s2", "C?", "c")).await.unwrap();
        let p2 = list(&pool, &filter("", "", 2, 2)).await.unwrap();
        assert_eq!((p2.total, p2.items.len(), p2.items[0].question.as_str()), (3, 1, "C?"));
        let past = list(&pool, &filter("", "", 9, 2)).await.unwrap();
        assert_eq!((past.total, past.items.len()), (3, 0));
        assert_eq!(list(&pool, &filter("", "", 1, 0)).await.unwrap().items.len(), 1);
        assert_eq!(list(&pool, &filter("", "", 1, 10_000)).await.unwrap().items.len(), 3);
        assert_eq!(list(&pool, &filter("", "", 0, 50)).await.unwrap().items.len(), 3);
        let s1 = list(&pool, &filter("", "s1", 1, 50)).await.unwrap();
        assert_eq!((s1.total, s1.items.len()), (2, 2));
        assert_eq!(list(&pool, &ListFilter::default()).await.unwrap().total, 3);
    }

    #[sqlx::test]
    async fn sources_are_distinct_sorted_and_skip_null(pool: PgPool) {
        create(&pool, input("s2", "A?", "a")).await.unwrap();
        create(&pool, input("s1", "B?", "b")).await.unwrap();
        create(&pool, input("s2", "C?", "c")).await.unwrap();
        create(&pool, input("", "D?", "d")).await.unwrap();
        assert_eq!(sources(&pool).await.unwrap(), vec!["s1", "s2"]);
    }

    fn question(id: &str) -> Question {
        Question { id: id.into(), question: format!("{id}?"), answer: format!("{id}!") }
    }

    /// A user, with the questions a1 and a2 inserted.
    async fn player(pool: &PgPool, name: &str) -> i64 {
        if count(pool).await.unwrap() == 0 {
            insert(pool, &[("a1", "Q1?", "A1"), ("a2", "Q2?", "A2")]).await;
        }
        create_user(pool, &format!("{name}@example.com"), name, "hash").await.unwrap()
    }

    #[sqlx::test]
    async fn create_user_stores_the_email_name_and_hash(pool: PgPool) {
        let id = create_user(&pool, "Ala.Nowak@Example.com", "Ala", "$argon2id$x").await.unwrap();
        let login = find_user_by_email(&pool, "Ala.Nowak@Example.com").await.unwrap().unwrap();
        assert_eq!((login.id, login.name.as_str(), login.password_hash.as_deref()), (id, "Ala", Some("$argon2id$x")));
        assert_eq!(user_name(&pool, id).await.unwrap().as_deref(), Some("Ala"));
        let me = account(&pool, id).await.unwrap().unwrap();
        assert_eq!((me.name.as_str(), me.email.as_deref()), ("Ala", Some("Ala.Nowak@Example.com")));
        assert!(user_name(&pool, id + 1).await.unwrap().is_none());
        assert!(account(&pool, id + 1).await.unwrap().is_none());
    }

    #[sqlx::test]
    async fn a_user_is_found_by_email_ignoring_case(pool: PgPool) {
        let id = create_user(&pool, "Ala.Nowak@Example.com", "Ala", "h").await.unwrap();
        assert_eq!(find_user_by_email(&pool, "ala.nowak@EXAMPLE.COM").await.unwrap().map(|u| u.id), Some(id));
        assert!(find_user_by_email(&pool, "ola@example.com").await.unwrap().is_none());
    }

    #[sqlx::test]
    async fn an_email_differing_only_in_case_is_taken(pool: PgPool) {
        create_user(&pool, "ala@example.com", "Ala", "h1").await.unwrap();
        let again = create_user(&pool, "ALA@Example.com", "Ola", "h2").await;
        assert!(matches!(again, Err(NewUserError::EmailTaken)), "{again:?}");
    }

    #[sqlx::test]
    async fn a_player_name_differing_only_in_case_is_taken(pool: PgPool) {
        create_user(&pool, "ala@example.com", "Ola", "h1").await.unwrap();
        let again = create_user(&pool, "ola@example.com", "oLA", "h2").await;
        assert!(matches!(again, Err(NewUserError::NameTaken)), "{again:?}");
    }

    #[sqlx::test]
    async fn a_legacy_user_without_email_is_never_found(pool: PgPool) {
        sqlx::query("INSERT INTO users (name, password_hash) VALUES ('Ala', 'h')").execute(&pool).await.unwrap();
        assert!(find_user_by_email(&pool, "").await.unwrap().is_none());
        assert!(find_user_by_email(&pool, "Ala").await.unwrap().is_none());
    }

    #[sqlx::test]
    async fn a_google_user_has_no_password_and_is_found_by_their_google_sub(pool: PgPool) {
        let id = create_google_user(&pool, "Ala@Example.com", "Ala", "g-123").await.unwrap();
        let found = find_user_by_google_sub(&pool, "g-123").await.unwrap();
        assert_eq!(found, Some(UserRef { id, name: "Ala".into() }));
        assert!(find_user_by_google_sub(&pool, "g-999").await.unwrap().is_none());
        let login = find_user_by_email(&pool, "ala@example.com").await.unwrap().unwrap();
        assert_eq!((login.id, login.password_hash), (id, None));
    }

    #[sqlx::test]
    async fn a_google_user_follows_the_email_and_name_rules(pool: PgPool) {
        create_user(&pool, "ala@example.com", "Ala", "h").await.unwrap();
        let email = create_google_user(&pool, "ALA@example.com", "Ola", "g-1").await;
        assert!(matches!(email, Err(NewUserError::EmailTaken)), "{email:?}");
        let name = create_google_user(&pool, "ola@example.com", "aLA", "g-1").await;
        assert!(matches!(name, Err(NewUserError::NameTaken)), "{name:?}");
    }

    #[sqlx::test]
    async fn a_google_account_attaches_to_the_user_with_its_email(pool: PgPool) {
        let id = create_user(&pool, "Ala@Example.com", "Ala", "h").await.unwrap();
        let attached = attach_google_sub(&pool, "ala@EXAMPLE.com", "g-1").await.unwrap();
        assert_eq!(attached, Some(UserRef { id, name: "Ala".into() }));
        assert_eq!(find_user_by_google_sub(&pool, "g-1").await.unwrap().map(|u| u.id), Some(id));
        // the password still works
        let login = find_user_by_email(&pool, "ala@example.com").await.unwrap().unwrap();
        assert_eq!(login.password_hash.as_deref(), Some("h"));
    }

    #[sqlx::test]
    async fn a_google_account_never_replaces_another_one_or_creates_a_user(pool: PgPool) {
        create_google_user(&pool, "ala@example.com", "Ala", "g-1").await.unwrap();
        assert!(attach_google_sub(&pool, "ala@example.com", "g-2").await.unwrap().is_none());
        assert!(find_user_by_google_sub(&pool, "g-2").await.unwrap().is_none());
        assert!(attach_google_sub(&pool, "ola@example.com", "g-3").await.unwrap().is_none());
        assert_eq!(count_users(&pool).await, 1);
    }

    async fn count_users(pool: &PgPool) -> i64 {
        sqlx::query_scalar("SELECT count(*) FROM users").fetch_one(pool).await.unwrap()
    }

    #[sqlx::test]
    async fn the_account_tells_whether_it_has_a_password_and_google(pool: PgPool) {
        let ala = create_user(&pool, "ala@example.com", "Ala", "h").await.unwrap();
        let ola = create_google_user(&pool, "ola@example.com", "Ola", "g-1").await.unwrap();
        let flags = |a: Account| (a.has_password, a.google_linked);
        assert_eq!(flags(account(&pool, ala).await.unwrap().unwrap()), (true, false));
        assert_eq!(flags(account(&pool, ola).await.unwrap().unwrap()), (false, true));
    }

    #[sqlx::test]
    async fn a_rename_to_another_players_name_in_any_case_is_taken(pool: PgPool) {
        let ala = create_user(&pool, "ala@example.com", "Ala", "h").await.unwrap();
        create_user(&pool, "ola@example.com", "Ola", "h").await.unwrap();
        let renamed = rename_user(&pool, ala, "oLA").await;
        assert!(matches!(renamed, Err(NewUserError::NameTaken)), "{renamed:?}");
        assert_eq!(user_name(&pool, ala).await.unwrap().as_deref(), Some("Ala"));
    }

    #[sqlx::test]
    async fn a_player_may_change_the_case_of_their_own_name(pool: PgPool) {
        let ala = create_user(&pool, "ala@example.com", "Ala", "h").await.unwrap();
        assert!(rename_user(&pool, ala, "ALA").await.unwrap());
        assert_eq!(user_name(&pool, ala).await.unwrap().as_deref(), Some("ALA"));
        assert!(rename_user(&pool, ala, "Alicja").await.unwrap());
        assert_eq!(user_name(&pool, ala).await.unwrap().as_deref(), Some("Alicja"));
        assert!(!rename_user(&pool, ala + 1, "Ktoś").await.unwrap());
    }

    #[sqlx::test]
    async fn a_password_is_changed_or_set_for_the_first_time(pool: PgPool) {
        let ala = create_user(&pool, "ala@example.com", "Ala", "h1").await.unwrap();
        assert!(set_password_hash(&pool, ala, "h2").await.unwrap());
        assert_eq!(password_hash(&pool, ala).await.unwrap(), Some(Some("h2".to_string())));
        let ola = create_google_user(&pool, "ola@example.com", "Ola", "g-1").await.unwrap();
        assert_eq!(password_hash(&pool, ola).await.unwrap(), Some(None));
        assert!(set_password_hash(&pool, ola, "h3").await.unwrap());
        let login = find_user_by_email(&pool, "ola@example.com").await.unwrap().unwrap();
        assert_eq!(login.password_hash.as_deref(), Some("h3"));
        assert_eq!(password_hash(&pool, ola + 1).await.unwrap(), None);
        assert!(!set_password_hash(&pool, ola + 1, "h4").await.unwrap());
    }

    #[sqlx::test]
    async fn deleting_a_user_removes_their_games_and_answers_only(pool: PgPool) {
        let ala = player(&pool, "Ala").await;
        let ola = player(&pool, "Ola").await;
        for user in [ala, ola] {
            let game = create_game(&pool, user).await.unwrap();
            assert!(save_answer(&pool, user, game, &question("a1"), "x", true).await.unwrap());
        }
        assert!(!delete_user(&pool, ala, "Ola").await.unwrap());
        assert!(delete_user(&pool, ala, "aLA").await.unwrap());
        assert!(account(&pool, ala).await.unwrap().is_none());
        let games: Vec<i64> = sqlx::query_scalar("SELECT user_id FROM games").fetch_all(&pool).await.unwrap();
        assert_eq!(games, vec![ola]);
        let answers: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM game_answers").fetch_one(&pool).await.unwrap();
        assert_eq!(answers, 1);
        assert_eq!(count_users(&pool).await, 1);
    }

    #[sqlx::test]
    async fn google_links_to_the_current_user_unless_another_user_has_it(pool: PgPool) {
        let ala = create_user(&pool, "ala@example.com", "Ala", "h").await.unwrap();
        let ola = create_google_user(&pool, "ola@example.com", "Ola", "g-ola").await.unwrap();
        assert_eq!(link_google_sub(&pool, ala, "g-ola").await.unwrap(), GoogleLink::Taken);
        assert_eq!(link_google_sub(&pool, ala, "g-ala").await.unwrap(), GoogleLink::Linked);
        assert_eq!(find_user_by_google_sub(&pool, "g-ala").await.unwrap().map(|u| u.id), Some(ala));
        // linking again is harmless; linking another Google account is not allowed
        assert_eq!(link_google_sub(&pool, ala, "g-ala").await.unwrap(), GoogleLink::Linked);
        assert_eq!(link_google_sub(&pool, ola, "g-new").await.unwrap(), GoogleLink::Refused);
        assert_eq!(link_google_sub(&pool, ola + 100, "g-new").await.unwrap(), GoogleLink::Refused);
        assert_eq!(find_user_by_google_sub(&pool, "g-ola").await.unwrap().map(|u| u.id), Some(ola));
    }

    #[sqlx::test]
    async fn games_are_listed_newest_first_with_correct_and_answered_counts(pool: PgPool) {
        let ala = player(&pool, "Ala").await;
        let older = create_game(&pool, ala).await.unwrap();
        let newer = create_game(&pool, ala).await.unwrap();
        sqlx::query("UPDATE games SET started_at = started_at - interval '1 hour' WHERE id = $1")
            .bind(older)
            .execute(&pool)
            .await
            .unwrap();
        assert!(save_answer(&pool, ala, older, &question("a1"), "x", true).await.unwrap());
        assert!(save_answer(&pool, ala, older, &question("a1"), "y", false).await.unwrap());
        assert!(save_answer(&pool, ala, older, &question("a1"), "z", true).await.unwrap());
        let other = player(&pool, "Ola").await;
        create_game(&pool, other).await.unwrap();

        let games = list_games(&pool, ala).await.unwrap();
        let summary: Vec<_> = games.iter().map(|g| (g.id, g.correct, g.answered)).collect();
        assert_eq!(summary, vec![(newer, 0, 0), (older, 2, 3)]);
        assert!(games.iter().all(|g| g.finished_at.is_none()));
    }

    #[sqlx::test]
    async fn an_answer_is_not_saved_to_someone_elses_or_a_finished_game(pool: PgPool) {
        let ala = player(&pool, "Ala").await;
        let ola = player(&pool, "Ola").await;
        let olas = create_game(&pool, ola).await.unwrap();
        assert!(!save_answer(&pool, ala, olas, &question("a1"), "x", true).await.unwrap());
        let finished = create_game(&pool, ala).await.unwrap();
        assert!(finish_game(&pool, ala, finished).await.unwrap());
        assert!(!save_answer(&pool, ala, finished, &question("a1"), "x", true).await.unwrap());
        assert!(!save_answer(&pool, ala, finished + 100, &question("a1"), "x", true).await.unwrap());
        let saved: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM game_answers").fetch_one(&pool).await.unwrap();
        assert_eq!(saved, 0);
    }

    #[sqlx::test]
    async fn finishing_keeps_the_first_finish_time_and_only_works_for_the_owner(pool: PgPool) {
        let ala = player(&pool, "Ala").await;
        let ola = player(&pool, "Ola").await;
        let game = create_game(&pool, ala).await.unwrap();
        assert!(!finish_game(&pool, ola, game).await.unwrap());
        assert!(game_detail(&pool, ala, game).await.unwrap().unwrap().finished_at.is_none());
        assert!(finish_game(&pool, ala, game).await.unwrap());
        let first = game_detail(&pool, ala, game).await.unwrap().unwrap().finished_at.unwrap();
        assert!(finish_game(&pool, ala, game).await.unwrap());
        assert_eq!(game_detail(&pool, ala, game).await.unwrap().unwrap().finished_at, Some(first));
    }

    #[sqlx::test]
    async fn game_detail_returns_copied_answers_in_order(pool: PgPool) {
        let ala = player(&pool, "Ala").await;
        let game = create_game(&pool, ala).await.unwrap();
        let q2 = get_question(&pool, "a2").await.unwrap().unwrap();
        save_answer(&pool, ala, game, &q2, "pierwsza", false).await.unwrap();
        save_answer(&pool, ala, game, &get_question(&pool, "a1").await.unwrap().unwrap(), "druga", true).await.unwrap();
        // the copy survives the question being deleted
        delete(&pool, "a1").await.unwrap();

        let detail = game_detail(&pool, ala, game).await.unwrap().unwrap();
        assert_eq!(detail.id, game);
        let answers: Vec<_> =
            detail.answers.iter().map(|a| (a.question.as_str(), a.expected.as_str(), a.transcript.as_str(), a.correct)).collect();
        assert_eq!(answers, vec![("Q2?", "A2", "pierwsza", false), ("Q1?", "A1", "druga", true)]);
    }

    #[sqlx::test]
    async fn game_detail_of_someone_elses_game_is_none(pool: PgPool) {
        let ala = player(&pool, "Ala").await;
        let ola = player(&pool, "Ola").await;
        let game = create_game(&pool, ola).await.unwrap();
        assert!(game_detail(&pool, ala, game).await.unwrap().is_none());
        assert!(game_detail(&pool, ola, game + 100).await.unwrap().is_none());
    }
}

// =====================================================================================================================
// Statistics and ranking (`stats.rs`): a player's own statistics and the public ranking.
//
// Answers are grouped per question by its id, or by the copied question text once the question is deleted (its id is
// then NULL). Tags are joined through `question_tags` only: an answer to a question with several tags counts in each
// of them, and one to an untagged or deleted question counts in the untagged group (`tag` NULL). A `$1` user id of
// NULL means every player's answers. Nothing here ever selects an e-mail or any other private account data.
// =====================================================================================================================

/// Answers to one tag; `tag` is `None` for untagged (and deleted) questions.
#[derive(Debug, PartialEq, Serialize, sqlx::FromRow)]
pub struct TagStat {
    pub tag: Option<String>,
    pub answered: i64,
    pub correct: i64,
}

/// A question the player answered, with the newest answer's copied text, expected answer and transcript.
#[derive(Debug, Serialize, sqlx::FromRow)]
pub struct PlayerQuestion {
    pub question: String,
    pub expected: String,
    /// What was heard the last time the player answered it.
    pub last_transcript: String,
    pub last_correct: bool,
    pub answered: i64,
    pub wrong: i64,
    pub last_answered_at: DateTime<Utc>,
}

/// A question as all players answered it. No transcripts: what one player said is not shown to others.
#[derive(Debug, Serialize, sqlx::FromRow)]
pub struct GlobalQuestion {
    pub question: String,
    pub expected: String,
    pub answered: i64,
    pub correct: i64,
    /// How many different players answered it.
    pub players: i64,
}

/// A row of the player ranking. Only the public player name leaves the server.
#[derive(Debug, Serialize, sqlx::FromRow)]
pub struct RankedPlayer {
    /// Players with the same share of correct answers and the same number of them share a rank.
    pub rank: i64,
    pub name: String,
    pub answered: i64,
    pub correct: i64,
    /// Games with at least one answer in the period.
    pub games: i64,
    #[serde(skip)]
    pub user_id: i64,
    /// The logged-in player's own row; set by the caller.
    #[sqlx(skip)]
    pub me: bool,
}

/// Per-question statistics of the answers of `$1` (everyone's when NULL), followed by `rest` (filter, order, limit;
/// a fixed string, never user input). The text, expected answer and transcript are the newest answer's copies.
fn question_stats_sql(rest: &str) -> String {
    format!(
        "WITH a AS (
             SELECT COALESCE('id:' || a.question_id, 'text:' || a.question) AS key, a.id, a.question, a.expected,
                    a.transcript, a.correct, a.answered_at, g.user_id
             FROM game_answers a JOIN games g ON g.id = a.game_id
             WHERE $1::bigint IS NULL OR g.user_id = $1
         ), per_question AS (
             SELECT key, COUNT(*) AS answered, COUNT(*) FILTER (WHERE correct) AS correct,
                    COUNT(DISTINCT user_id) AS players, MAX(answered_at) AS last_answered_at
             FROM a GROUP BY key
         ), latest AS (
             SELECT DISTINCT ON (key) key, question, expected, transcript, correct
             FROM a ORDER BY key, answered_at DESC, id DESC
         )
         SELECT l.question, l.expected, l.transcript AS last_transcript, l.correct AS last_correct, p.answered,
                p.correct, p.answered - p.correct AS wrong, p.players, p.last_answered_at
         FROM per_question p JOIN latest l USING (key)
         {rest}"
    )
}

/// The player's questions answered wrong at least `min_wrong` times: most wrong answers first, then the most
/// recently answered; at most `limit`.
pub async fn hard_questions(
    pool: &PgPool,
    user_id: i64,
    min_wrong: i64,
    limit: i64,
) -> Result<Vec<PlayerQuestion>, sqlx::Error> {
    let sql = question_stats_sql(
        "WHERE p.answered - p.correct >= $2 ORDER BY p.answered - p.correct DESC, p.last_answered_at DESC LIMIT $3",
    );
    sqlx::query_as(&sql).bind(user_id).bind(min_wrong).bind(limit).fetch_all(pool).await
}

/// The player's questions answered correctly every time and at least `min_answers` times: most answered first,
/// then the most recently answered; at most `limit`.
pub async fn mastered_questions(
    pool: &PgPool,
    user_id: i64,
    min_answers: i64,
    limit: i64,
) -> Result<Vec<PlayerQuestion>, sqlx::Error> {
    let sql = question_stats_sql(
        "WHERE p.correct = p.answered AND p.answered >= $2 ORDER BY p.answered DESC, p.last_answered_at DESC LIMIT $3",
    );
    sqlx::query_as(&sql).bind(user_id).bind(min_answers).bind(limit).fetch_all(pool).await
}

/// Questions every player together answered at least `min_answers` times, by share of correct answers: lowest
/// first when `hardest`, else highest first; ties by more answers, then the text. At most `limit`.
pub async fn global_questions(
    pool: &PgPool,
    hardest: bool,
    min_answers: i64,
    limit: i64,
) -> Result<Vec<GlobalQuestion>, sqlx::Error> {
    let direction = if hardest { "ASC" } else { "DESC" };
    let sql = question_stats_sql(&format!(
        "WHERE p.answered >= $2
         ORDER BY p.correct::float8 / p.answered {direction}, p.answered DESC, l.question LIMIT $3"
    ));
    sqlx::query_as(&sql).bind(None::<i64>).bind(min_answers).bind(limit).fetch_all(pool).await
}

/// Answers per tag of `user_id` (every player's when `None`), only tags with at least `min_answers`, best share of
/// correct answers first; ties by more answers, then the tag, untagged last.
pub async fn tag_stats(pool: &PgPool, user_id: Option<i64>, min_answers: i64) -> Result<Vec<TagStat>, sqlx::Error> {
    sqlx::query_as(
        "SELECT t.tag, COUNT(*) AS answered, COUNT(*) FILTER (WHERE a.correct) AS correct
         FROM game_answers a JOIN games g ON g.id = a.game_id
         LEFT JOIN question_tags t ON t.question_id = a.question_id
         WHERE $1::bigint IS NULL OR g.user_id = $1
         GROUP BY t.tag
         HAVING COUNT(*) >= $2
         ORDER BY COUNT(*) FILTER (WHERE a.correct)::float8 / COUNT(*) DESC, COUNT(*) DESC, t.tag NULLS LAST",
    )
    .bind(user_id)
    .bind(min_answers)
    .fetch_all(pool)
    .await
}

/// Players with at least `min_answers` answers since `since` (ever when `None`), best share of correct answers
/// first, ties by more correct answers, then by name.
pub async fn player_ranking(
    pool: &PgPool,
    since: Option<DateTime<Utc>>,
    min_answers: i64,
) -> Result<Vec<RankedPlayer>, sqlx::Error> {
    sqlx::query_as(
        "SELECT rank, name, answered, correct, games, user_id FROM (
             SELECT u.id AS user_id, u.name, COUNT(*) AS answered, COUNT(*) FILTER (WHERE a.correct) AS correct,
                    COUNT(DISTINCT g.id) AS games,
                    RANK() OVER (ORDER BY COUNT(*) FILTER (WHERE a.correct)::float8 / COUNT(*) DESC,
                                          COUNT(*) FILTER (WHERE a.correct) DESC) AS rank
             FROM users u JOIN games g ON g.user_id = u.id JOIN game_answers a ON a.game_id = g.id
             WHERE $1::timestamptz IS NULL OR a.answered_at >= $1
             GROUP BY u.id
             HAVING COUNT(*) >= $2
         ) r
         ORDER BY rank, lower(name)",
    )
    .bind(since)
    .bind(min_answers)
    .fetch_all(pool)
    .await
}

/// How many answers the player gave since `since` (ever when `None`).
pub async fn answer_count(pool: &PgPool, user_id: i64, since: Option<DateTime<Utc>>) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT COUNT(*) FROM game_answers a JOIN games g ON g.id = a.game_id
         WHERE g.user_id = $1 AND ($2::timestamptz IS NULL OR a.answered_at >= $2)",
    )
    .bind(user_id)
    .bind(since)
    .fetch_one(pool)
    .await
}

#[cfg(test)]
mod stats_tests {
    use super::*;
    use crate::stats::{player_stats, ranking, Period};

    /// The questions "a" to "f" ("a" and "b" tagged "sport", "b" also "historia", "c" "historia", the rest untagged).
    async fn questions(pool: &PgPool) {
        for id in ["a", "b", "c", "d", "e", "f"] {
            sqlx::query("INSERT INTO questions (id, question, answer) VALUES ($1, $1 || '?', $1 || '!')")
                .bind(id)
                .execute(pool)
                .await
                .unwrap();
        }
        for (id, tag) in [("a", "sport"), ("b", "sport"), ("b", "historia"), ("c", "historia")] {
            sqlx::query("INSERT INTO question_tags (question_id, tag) VALUES ($1, $2)")
                .bind(id)
                .bind(tag)
                .execute(pool)
                .await
                .unwrap();
        }
    }

    async fn user(pool: &PgPool, name: &str) -> i64 {
        create_user(pool, &format!("{name}@example.com"), name, "hash").await.unwrap()
    }

    /// A game of `user` with `answers` as (question id, transcript, correct), finished unless `finished` is false.
    async fn game(pool: &PgPool, user_id: i64, answers: &[(&str, &str, bool)], finished: bool) -> i64 {
        let game = create_game(pool, user_id).await.unwrap();
        for (id, transcript, correct) in answers {
            let q = get_question(pool, id).await.unwrap().unwrap();
            assert!(save_answer(pool, user_id, game, &q, transcript, *correct).await.unwrap());
        }
        if finished {
            finish_game(pool, user_id, game).await.unwrap();
        }
        game
    }

    /// Moves every answer and the start of `game` `days` days into the past.
    async fn age(pool: &PgPool, game: i64, days: i32) {
        sqlx::query("UPDATE games SET started_at = started_at - make_interval(days => $2) WHERE id = $1")
            .bind(game)
            .bind(days)
            .execute(pool)
            .await
            .unwrap();
        sqlx::query("UPDATE game_answers SET answered_at = answered_at - make_interval(days => $2) WHERE game_id = $1")
            .bind(game)
            .bind(days)
            .execute(pool)
            .await
            .unwrap();
    }

    #[sqlx::test]
    async fn a_new_player_has_empty_statistics(pool: PgPool) {
        let ala = user(&pool, "Ala").await;
        let stats = player_stats(&pool, ala).await.unwrap();
        let s = &stats.summary;
        assert_eq!((s.games_finished, s.games_interrupted, s.answered, s.correct), (0, 0, 0, 0));
        assert!(s.average_score.is_none() && s.best_game.is_none());
        assert!(stats.recent_games.is_empty() && stats.tags.is_empty());
        assert!(stats.hard_questions.is_empty() && stats.mastered_questions.is_empty());
    }

    #[sqlx::test]
    async fn the_summary_counts_games_answers_average_and_best_game(pool: PgPool) {
        questions(&pool).await;
        let ala = user(&pool, "Ala").await;
        let first = game(&pool, ala, &[("a", "x", true), ("b", "x", false)], true).await;
        age(&pool, first, 2).await;
        let best = game(&pool, ala, &[("a", "x", true), ("b", "x", true), ("c", "x", false)], true).await;
        age(&pool, best, 1).await;
        game(&pool, ala, &[("a", "x", true), ("b", "x", true), ("c", "x", true)], false).await;
        game(&pool, ala, &[], false).await;

        let stats = player_stats(&pool, ala).await.unwrap();
        let s = &stats.summary;
        assert_eq!((s.games_finished, s.games_interrupted, s.answered, s.correct), (2, 2, 8, 6));
        assert_eq!(s.average_score, Some(1.5));
        let b = s.best_game.as_ref().unwrap();
        assert_eq!((b.correct, b.answered), (2, 3));
        // oldest first; the game without answers is left out
        let recent: Vec<_> = stats.recent_games.iter().map(|g| (g.correct, g.answered)).collect();
        assert_eq!(recent, vec![(1, 2), (2, 3), (3, 3)]);
    }

    #[sqlx::test]
    async fn tags_count_every_tag_of_a_question_and_untagged_answers(pool: PgPool) {
        questions(&pool).await;
        let ala = user(&pool, "Ala").await;
        game(&pool, ala, &[("a", "x", true), ("b", "x", false), ("c", "x", true), ("d", "x", false)], true).await;
        let tags = player_stats(&pool, ala).await.unwrap().tags;
        let stat = |tag: Option<&str>, answered, correct| TagStat { tag: tag.map(String::from), answered, correct };
        // sorted by share of correct answers; "b" counts in both of its tags
        assert_eq!(
            tags,
            vec![stat(Some("historia"), 2, 1), stat(Some("sport"), 2, 1), stat(None, 1, 0)]
        );
    }

    #[sqlx::test]
    async fn a_deleted_question_counts_as_untagged(pool: PgPool) {
        questions(&pool).await;
        let ala = user(&pool, "Ala").await;
        game(&pool, ala, &[("a", "x", true)], true).await;
        delete(&pool, "a").await.unwrap();
        assert_eq!(tag_stats(&pool, Some(ala), 0).await.unwrap(), vec![TagStat { tag: None, answered: 1, correct: 1 }]);
    }

    #[sqlx::test]
    async fn the_tag_threshold_drops_tags_with_too_few_answers(pool: PgPool) {
        questions(&pool).await;
        let ala = user(&pool, "Ala").await;
        let five = [("a", "x", true), ("a", "x", true), ("a", "x", false), ("a", "x", true), ("a", "x", true)];
        game(&pool, ala, &five, true).await;
        game(&pool, ala, &[("c", "x", true), ("c", "x", true), ("c", "x", true), ("c", "x", true)], true).await;
        let ranked = tag_stats(&pool, Some(ala), 5).await.unwrap();
        assert_eq!(ranked, vec![TagStat { tag: Some("sport".into()), answered: 5, correct: 4 }]);
    }

    #[sqlx::test]
    async fn hard_questions_need_two_wrong_answers_and_group_deleted_ones_by_text(pool: PgPool) {
        questions(&pool).await;
        let ala = user(&pool, "Ala").await;
        let old = game(&pool, ala, &[("a", "pierwsza", false), ("b", "x", false), ("c", "x", false)], true).await;
        age(&pool, old, 1).await;
        game(&pool, ala, &[("a", "druga", false), ("a", "trzecia", true), ("b", "ostatnia", false)], true).await;
        game(&pool, ala, &[("c", "x", false), ("c", "x", true)], true).await;
        game(&pool, ala, &[("d", "x", false)], true).await;
        // "b" is deleted: its answers now have no id and are grouped by the copied text
        delete(&pool, "b").await.unwrap();

        let hard = player_stats(&pool, ala).await.unwrap().hard_questions;
        let rows: Vec<_> = hard
            .iter()
            .map(|q| (q.question.as_str(), q.expected.as_str(), q.wrong, q.answered, q.last_transcript.as_str()))
            .collect();
        // "a" and "b" both have 2 wrong answers; "c" was answered last, then "a" (after "b" in the same game)
        assert_eq!(rows, vec![("c?", "c!", 2, 3, "x"), ("b?", "b!", 2, 2, "ostatnia"), ("a?", "a!", 2, 3, "trzecia")]);
        assert!(hard[2].last_correct);
    }

    #[sqlx::test]
    async fn mastered_questions_are_always_right_and_answered_at_least_three_times(pool: PgPool) {
        questions(&pool).await;
        let ala = user(&pool, "Ala").await;
        game(&pool, ala, &[("a", "x", true), ("a", "x", true), ("a", "x", true), ("a", "x", true)], true).await;
        game(&pool, ala, &[("b", "x", true), ("b", "x", true)], true).await;
        game(&pool, ala, &[("c", "x", true), ("c", "x", true), ("c", "x", false)], true).await;
        game(&pool, ala, &[("d", "x", true), ("d", "x", true), ("d", "x", true)], true).await;
        let mastered = player_stats(&pool, ala).await.unwrap().mastered_questions;
        let rows: Vec<_> = mastered.iter().map(|q| (q.question.as_str(), q.answered)).collect();
        assert_eq!(rows, vec![("a?", 4), ("d?", 3)]);
    }

    #[sqlx::test]
    async fn another_players_answers_never_reach_the_statistics(pool: PgPool) {
        questions(&pool).await;
        let ala = user(&pool, "Ala").await;
        let ola = user(&pool, "Ola").await;
        let olas = [("a", "x", false), ("a", "x", false), ("b", "x", true), ("b", "x", true), ("b", "x", true)];
        game(&pool, ola, &olas, true).await;
        game(&pool, ala, &[("c", "moja", false)], false).await;

        let stats = player_stats(&pool, ala).await.unwrap();
        assert_eq!((stats.summary.answered, stats.summary.games_finished, stats.summary.games_interrupted), (1, 0, 1));
        assert_eq!(stats.tags, vec![TagStat { tag: Some("historia".into()), answered: 1, correct: 0 }]);
        assert!(stats.hard_questions.is_empty() && stats.mastered_questions.is_empty());
        assert_eq!(stats.recent_games.len(), 1);
        let json = serde_json::to_string(&stats).unwrap();
        assert!(!json.contains("Ola") && !json.contains("a?"), "{json}");
    }

    /// `n` answers of `user` in one finished game, the first `correct` of them right, all to question "a".
    async fn answers(pool: &PgPool, user_id: i64, n: usize, correct: usize) -> i64 {
        let list: Vec<_> = (0..n).map(|i| ("a", "x", i < correct)).collect();
        game(pool, user_id, &list, true).await
    }

    #[sqlx::test]
    async fn the_ranking_needs_enough_answers_and_sorts_ties_by_correct_answers(pool: PgPool) {
        questions(&pool).await;
        let (ala, ola) = (user(&pool, "Ala").await, user(&pool, "Ola").await);
        let (ela, iza) = (user(&pool, "Ela").await, user(&pool, "Iza").await);
        answers(&pool, ala, 50, 40).await; // 80 %
        answers(&pool, ola, 60, 48).await; // 80 %, more correct answers
        answers(&pool, ela, 30, 30).await;
        answers(&pool, ela, 30, 0).await; // 50 % over two games
        answers(&pool, iza, 49, 49).await; // too few answers

        let r = ranking(&pool, Some(iza), Period::All, Utc::now()).await.unwrap();
        let rows: Vec<_> =
            r.players.iter().map(|p| (p.rank, p.name.as_str(), p.correct, p.answered, p.games)).collect();
        assert_eq!(rows, vec![(1, "Ola", 48, 60, 1), (2, "Ala", 40, 50, 1), (3, "Ela", 30, 60, 2)]);
        assert!(r.players.iter().all(|p| !p.me));
        let me = r.me.unwrap();
        assert_eq!((me.answered, me.missing), (49, 1));

        let r = ranking(&pool, Some(ala), Period::All, Utc::now()).await.unwrap();
        let mine: Vec<_> = r.players.iter().filter(|p| p.me).map(|p| p.name.as_str()).collect();
        assert_eq!(mine, vec!["Ala"]);
        assert_eq!(r.me.unwrap().missing, 0);
        assert!(ranking(&pool, None, Period::All, Utc::now()).await.unwrap().me.is_none());
    }

    #[sqlx::test]
    async fn equal_results_share_a_rank(pool: PgPool) {
        questions(&pool).await;
        let (ala, ola) = (user(&pool, "Ala").await, user(&pool, "Ola").await);
        answers(&pool, ola, 50, 25).await;
        answers(&pool, ala, 50, 25).await;
        let r = ranking(&pool, None, Period::All, Utc::now()).await.unwrap();
        let rows: Vec<_> = r.players.iter().map(|p| (p.rank, p.name.as_str())).collect();
        assert_eq!(rows, vec![(1, "Ala"), (1, "Ola")]);
    }

    #[sqlx::test]
    async fn the_week_ranking_counts_only_the_last_seven_days(pool: PgPool) {
        questions(&pool).await;
        let (ala, ola) = (user(&pool, "Ala").await, user(&pool, "Ola").await);
        let old = answers(&pool, ala, 50, 50).await;
        age(&pool, old, 8).await;
        answers(&pool, ala, 20, 10).await;
        answers(&pool, ola, 19, 19).await;

        let week = ranking(&pool, Some(ola), Period::Week, Utc::now()).await.unwrap();
        assert_eq!(week.min_answers, 20);
        let rows: Vec<_> = week.players.iter().map(|p| (p.name.as_str(), p.correct, p.answered, p.games)).collect();
        assert_eq!(rows, vec![("Ala", 10, 20, 1)]);
        assert_eq!(week.me.unwrap().missing, 1);

        let all = ranking(&pool, None, Period::All, Utc::now()).await.unwrap();
        assert_eq!(all.min_answers, 50);
        let rows: Vec<_> = all.players.iter().map(|p| (p.name.as_str(), p.correct, p.answered)).collect();
        assert_eq!(rows, vec![("Ala", 60, 70)]);
    }

    #[sqlx::test]
    async fn global_questions_need_five_answers_and_count_distinct_players(pool: PgPool) {
        questions(&pool).await;
        let (ala, ola) = (user(&pool, "Ala").await, user(&pool, "Ola").await);
        let alas = [("a", "x", false), ("a", "x", false), ("a", "x", true), ("b", "x", true), ("b", "x", true)];
        game(&pool, ala, &alas, true).await;
        let olas = [("a", "x", false), ("a", "x", true), ("b", "x", true), ("b", "x", true), ("b", "x", false)];
        game(&pool, ola, &olas, true).await;
        game(&pool, ola, &[("c", "x", false), ("c", "x", false), ("c", "x", false), ("c", "x", false)], true).await;

        let r = ranking(&pool, None, Period::All, Utc::now()).await.unwrap();
        let hardest: Vec<_> =
            r.hardest_questions.iter().map(|q| (q.question.as_str(), q.correct, q.answered, q.players)).collect();
        assert_eq!(hardest, vec![("a?", 2, 5, 2), ("b?", 4, 5, 2)]);
        let easiest: Vec<_> = r.easiest_questions.iter().map(|q| q.question.as_str()).collect();
        assert_eq!(easiest, vec!["b?", "a?"]);
        // hardest first: "historia" is "b" (5 answers) and "c" (4); nothing untagged
        let tags: Vec<_> = r.tags.iter().map(|t| (t.tag.as_deref(), t.correct, t.answered)).collect();
        assert_eq!(tags, vec![(Some("historia"), 4, 9), (Some("sport"), 6, 10)]);
    }

    #[sqlx::test]
    async fn the_ranking_never_shows_emails(pool: PgPool) {
        questions(&pool).await;
        let ala = user(&pool, "Ala").await;
        answers(&pool, ala, 50, 50).await;
        let json = serde_json::to_string(&ranking(&pool, Some(ala), Period::All, Utc::now()).await.unwrap()).unwrap();
        assert!(json.contains("\"Ala\""), "{json}");
        assert!(!json.contains("example.com") && !json.contains("user_id") && !json.contains("email"), "{json}");
    }
}

// =====================================================================================================================
// Tags (the admin tag screen) and auto-tagging (`admin/ai.rs`).
//
// A tag is a row of `tags`; `question_tags.tag` references it with ON UPDATE / ON DELETE CASCADE, so renaming or
// deleting a tag carries over to every question that has it, and a trigger creates a tag the first time a question
// gets it. Names are compared exactly and follow `valid_tag`.
// =====================================================================================================================

/// Longest tag description accepted, in characters.
pub const MAX_TAG_DESCRIPTION_CHARS: usize = 200;

/// A tag with how many questions have it (also 0).
#[derive(Debug, Clone, PartialEq, Serialize, sqlx::FromRow)]
pub struct TagInfo {
    pub name: String,
    pub description: Option<String>,
    pub count: i64,
}

/// Body of a tag create/update.
#[derive(Debug, Deserialize)]
pub struct TagInput {
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
}

impl TagInput {
    /// The name must pass `valid_tag`; the description is trimmed, a blank one becomes `None`.
    fn validated(self) -> Result<TagInput, DbError> {
        let name = valid_tag(&self.name).ok_or(DbError::Invalid("name"))?;
        let description = self.description.map(|d| d.trim().to_string()).filter(|d| !d.is_empty());
        if description.as_ref().is_some_and(|d| d.chars().count() > MAX_TAG_DESCRIPTION_CHARS) {
            return Err(DbError::Invalid("description"));
        }
        Ok(TagInput { name, description })
    }
}

const TAG_INFO: &str = "SELECT t.name, t.description, COUNT(qt.question_id) AS count
                        FROM tags t LEFT JOIN question_tags qt ON qt.tag = t.name";

/// Every tag, used or not, sorted by name.
pub async fn all_tags(pool: &PgPool) -> Result<Vec<TagInfo>, sqlx::Error> {
    sqlx::query_as(&format!("{TAG_INFO} GROUP BY t.name ORDER BY t.name")).fetch_all(pool).await
}

async fn tag_info(tx: &mut sqlx::PgConnection, name: &str) -> Result<TagInfo, sqlx::Error> {
    sqlx::query_as(&format!("{TAG_INFO} WHERE t.name = $1 GROUP BY t.name")).bind(name).fetch_one(tx).await
}

/// Adds a tag without questions; `Duplicate` when the name is taken.
pub async fn create_tag(pool: &PgPool, input: TagInput) -> Result<TagInfo, DbError> {
    let input = input.validated()?;
    let mut tx = pool.begin().await?;
    sqlx::query("INSERT INTO tags (name, description) VALUES ($1, $2)")
        .bind(&input.name)
        .bind(&input.description)
        .execute(&mut *tx)
        .await?;
    let created = tag_info(&mut tx, &input.name).await?;
    tx.commit().await?;
    Ok(created)
}

/// Renames a tag (on every question that has it) and sets its description; `Duplicate` when the new name is
/// another tag's.
pub async fn update_tag(pool: &PgPool, name: &str, input: TagInput) -> Result<TagInfo, DbError> {
    let input = input.validated()?;
    let mut tx = pool.begin().await?;
    let updated = sqlx::query("UPDATE tags SET name = $2, description = $3 WHERE name = $1")
        .bind(name)
        .bind(&input.name)
        .bind(&input.description)
        .execute(&mut *tx)
        .await?
        .rows_affected();
    if updated == 0 {
        return Err(DbError::NotFound);
    }
    let tag = tag_info(&mut tx, &input.name).await?;
    tx.commit().await?;
    Ok(tag)
}

/// Deletes a tag and takes it off every question.
pub async fn delete_tag(pool: &PgPool, name: &str) -> Result<(), DbError> {
    let deleted = sqlx::query("DELETE FROM tags WHERE name = $1").bind(name).execute(pool).await?.rows_affected();
    if deleted == 0 {
        return Err(DbError::NotFound);
    }
    Ok(())
}

/// Ids of the questions without any tag, in the admin list's order.
pub async fn untagged_question_ids(pool: &PgPool) -> Result<Vec<String>, sqlx::Error> {
    sqlx::query_scalar(&format!(
        "SELECT id FROM questions
         WHERE NOT EXISTS (SELECT 1 FROM question_tags t WHERE t.question_id = questions.id) {LIST_ORDER}"
    ))
    .fetch_all(pool)
    .await
}

/// Gives the question those of `tags` that exist, but only if it still has no tags (the admin may have tagged it
/// in the meantime). Returns how many tags it got.
pub async fn tag_untagged_question(pool: &PgPool, id: &str, tags: &[String]) -> Result<u64, sqlx::Error> {
    Ok(sqlx::query(
        "INSERT INTO question_tags (question_id, tag)
         SELECT q.id, t.name FROM questions q JOIN tags t ON t.name = ANY ($2)
         WHERE q.id = $1 AND NOT EXISTS (SELECT 1 FROM question_tags qt WHERE qt.question_id = $1)",
    )
    .bind(id)
    .bind(tags)
    .execute(pool)
    .await?
    .rows_affected())
}

#[cfg(test)]
mod tags_tests {
    use super::*;

    fn tag(name: &str, description: Option<&str>) -> TagInput {
        TagInput { name: name.into(), description: description.map(str::to_string) }
    }

    fn tagged(question: &str, tags: &[&str]) -> QuestionInput {
        let tags = tags.iter().map(|t| t.to_string()).collect();
        QuestionInput { source: None, question: question.into(), answer: "a".into(), tags }
    }

    async fn names_and_counts(pool: &PgPool) -> Vec<(String, i64)> {
        all_tags(pool).await.unwrap().into_iter().map(|t| (t.name, t.count)).collect()
    }

    async fn tags_of(pool: &PgPool, question: &str) -> Vec<String> {
        let f = ListFilter { q: Some(question.into()), ..ListFilter::default() };
        list(pool, &f).await.unwrap().items.remove(0).tags
    }

    #[sqlx::test(migrations = false)]
    async fn the_migration_backfills_tags_from_question_tags(pool: PgPool) {
        // every migration before the tags table, then a tagged question, then the rest
        let migrator = sqlx::migrate!();
        let (before, after): (Vec<_>, Vec<_>) = migrator.iter().partition(|m| m.version < 20261215600000);
        let mut conn = pool.acquire().await.unwrap();
        for m in before {
            sqlx::raw_sql(&m.sql).execute(&mut *conn).await.unwrap();
        }
        sqlx::query("INSERT INTO questions (id, question, answer) VALUES ('a', 'A?', 'a'), ('b', 'B?', 'b')")
            .execute(&mut *conn)
            .await
            .unwrap();
        sqlx::query("INSERT INTO question_tags VALUES ('a', 'sport'), ('b', 'sport'), ('b', 'historia')")
            .execute(&mut *conn)
            .await
            .unwrap();
        for m in after {
            sqlx::raw_sql(&m.sql).execute(&mut *conn).await.unwrap();
        }
        drop(conn);
        assert_eq!(names_and_counts(&pool).await, vec![("historia".into(), 1), ("sport".into(), 2)]);
        assert!(all_tags(&pool).await.unwrap().iter().all(|t| t.description.is_none()));
    }

    #[sqlx::test]
    async fn a_tag_can_exist_without_questions_and_is_not_public(pool: PgPool) {
        let created = create_tag(&pool, tag(" kino ", Some("  filmy i aktorzy "))).await.unwrap();
        assert_eq!(created, TagInfo { name: "kino".into(), description: Some("filmy i aktorzy".into()), count: 0 });
        assert!(matches!(create_tag(&pool, tag("kino", None)).await, Err(DbError::Duplicate)));
        // names are exact: another case is another tag (a blank description is none)
        let other = create_tag(&pool, tag("Kino", Some("  "))).await.unwrap();
        assert_eq!(other, TagInfo { name: "Kino".into(), description: None, count: 0 });
        assert_eq!(all_tags(&pool).await.unwrap().len(), 2);
        // the public list has only tags in use
        assert!(tags(&pool).await.unwrap().is_empty());
    }

    #[sqlx::test]
    async fn a_tag_name_and_description_are_validated(pool: PgPool) {
        for bad in ["", "  ", "a,b", &"x".repeat(MAX_TAG_CHARS + 1)] {
            assert!(matches!(create_tag(&pool, tag(bad, None)).await, Err(DbError::Invalid("name"))), "{bad:?}");
        }
        let long = "d".repeat(MAX_TAG_DESCRIPTION_CHARS + 1);
        assert!(matches!(create_tag(&pool, tag("ok", Some(&long))).await, Err(DbError::Invalid("description"))));
        assert!(all_tags(&pool).await.unwrap().is_empty());
    }

    #[sqlx::test]
    async fn creating_a_question_with_a_new_tag_creates_the_tag(pool: PgPool) {
        create_tag(&pool, tag("sport", Some("dyscypliny"))).await.unwrap();
        create(&pool, tagged("A?", &["sport", "nowy"])).await.unwrap();
        let all = all_tags(&pool).await.unwrap();
        assert_eq!(all[0], TagInfo { name: "nowy".into(), description: None, count: 1 });
        // an existing tag keeps its description
        assert_eq!(all[1], TagInfo { name: "sport".into(), description: Some("dyscypliny".into()), count: 1 });
        // taking a tag off its last question keeps the tag
        let b = create(&pool, tagged("B?", &["nowy"])).await.unwrap();
        update(&pool, &b.id, tagged("B?", &[])).await.unwrap();
        assert_eq!(names_and_counts(&pool).await, vec![("nowy".into(), 1), ("sport".into(), 1)]);
    }

    #[sqlx::test]
    async fn renaming_a_tag_renames_it_on_every_question(pool: PgPool) {
        create(&pool, tagged("A?", &["sport", "historia"])).await.unwrap();
        create(&pool, tagged("B?", &["sport"])).await.unwrap();
        let renamed = update_tag(&pool, "sport", tag("sporty", Some("dyscypliny"))).await.unwrap();
        assert_eq!(renamed, TagInfo { name: "sporty".into(), description: Some("dyscypliny".into()), count: 2 });
        assert_eq!(tags_of(&pool, "A?").await, ["historia", "sporty"]);
        assert_eq!(tags_of(&pool, "B?").await, ["sporty"]);
        assert_eq!(tags(&pool).await.unwrap(), vec![
            TagCount { tag: "historia".into(), count: 1 },
            TagCount { tag: "sporty".into(), count: 2 },
        ]);
        // only the description
        let same = update_tag(&pool, "sporty", tag("sporty", None)).await.unwrap();
        assert_eq!((same.description, same.count), (None, 2));
    }

    #[sqlx::test]
    async fn renaming_onto_another_tag_or_a_missing_tag_fails_and_changes_nothing(pool: PgPool) {
        create(&pool, tagged("A?", &["sport", "historia"])).await.unwrap();
        assert!(matches!(update_tag(&pool, "sport", tag("historia", None)).await, Err(DbError::Duplicate)));
        assert!(matches!(update_tag(&pool, "nope", tag("x", None)).await, Err(DbError::NotFound)));
        assert!(matches!(update_tag(&pool, "sport", tag("a,b", None)).await, Err(DbError::Invalid("name"))));
        assert_eq!(tags_of(&pool, "A?").await, ["historia", "sport"]);
    }

    #[sqlx::test]
    async fn deleting_a_tag_takes_it_off_its_questions(pool: PgPool) {
        create(&pool, tagged("A?", &["sport", "historia"])).await.unwrap();
        create(&pool, tagged("B?", &["sport"])).await.unwrap();
        delete_tag(&pool, "sport").await.unwrap();
        assert_eq!(tags_of(&pool, "A?").await, ["historia"]);
        assert!(tags_of(&pool, "B?").await.is_empty());
        assert_eq!(names_and_counts(&pool).await, vec![("historia".into(), 1)]);
        assert!(matches!(delete_tag(&pool, "sport").await, Err(DbError::NotFound)));
    }

    #[sqlx::test]
    async fn a_tag_given_directly_in_question_tags_is_created(pool: PgPool) {
        let a = create(&pool, tagged("A?", &[])).await.unwrap();
        let b = create(&pool, tagged("B?", &[])).await.unwrap();
        sqlx::query("INSERT INTO question_tags (question_id, tag) VALUES ($1, 'sport'), ($1, 'historia'), ($2, 'sport')")
            .bind(&a.id)
            .bind(&b.id)
            .execute(&pool)
            .await
            .unwrap();
        assert_eq!(names_and_counts(&pool).await, vec![("historia".into(), 1), ("sport".into(), 2)]);
    }

    #[sqlx::test]
    async fn auto_tagging_sees_only_untagged_questions_and_gives_only_existing_tags(pool: PgPool) {
        create_tag(&pool, tag("sport", None)).await.unwrap();
        let a = create(&pool, tagged("A?", &[])).await.unwrap();
        create(&pool, tagged("B?", &["historia"])).await.unwrap();
        let c = create(&pool, tagged("C?", &[])).await.unwrap();
        assert_eq!(untagged_question_ids(&pool).await.unwrap(), [a.id.clone(), c.id.clone()]);

        let given = tag_untagged_question(&pool, &a.id, &["sport".into(), "wymyślony".into()]).await.unwrap();
        assert_eq!(given, 1);
        assert_eq!(tags_of(&pool, "A?").await, ["sport"]);
        assert!(all_tags(&pool).await.unwrap().iter().all(|t| t.name != "wymyślony"));
        // a question tagged meanwhile is left as it is
        assert_eq!(tag_untagged_question(&pool, &a.id, &["historia".into()]).await.unwrap(), 0);
        assert_eq!(tags_of(&pool, "A?").await, ["sport"]);
        // a deleted question gets nothing
        delete(&pool, &c.id).await.unwrap();
        assert_eq!(tag_untagged_question(&pool, &c.id, &["sport".into()]).await.unwrap(), 0);
        assert!(untagged_question_ids(&pool).await.unwrap().is_empty());
    }
}
