//! Postgres: connection, migrations and every query (questions, users and their games, reports).

use sqlx::{postgres::PgPoolOptions, PgPool};

use anyhow::Context;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::{question_id, Mistake, Question};

const DEFAULT_PER_PAGE: i64 = 50;
const MAX_PER_PAGE: i64 = 200;
/// Longest tag accepted, in characters.
pub const MAX_TAG_CHARS: usize = 40;
/// Columns of an `AdminQuestion`, selected from `questions`; its tags come sorted.
const ADMIN_COLUMNS: &str = "id, question, answer, updated_at,
    ARRAY(SELECT tag FROM question_tags t WHERE t.question_id = questions.id ORDER BY tag) AS tags";

/// A question as the questions page sees it.
#[derive(Debug, Serialize, sqlx::FromRow)]
pub struct AdminQuestion {
    pub id: String,
    pub question: String,
    pub answer: String,
    pub updated_at: DateTime<Utc>,
    /// Sorted.
    pub tags: Vec<String>,
}

/// Body of an admin create/update.
#[derive(Debug, Deserialize)]
pub struct QuestionInput {
    pub question: String,
    pub answer: String,
    /// The question's whole tag set; it replaces the stored one.
    #[serde(default)]
    pub tags: Vec<String>,
}

impl QuestionInput {
    /// Trims every field; question and answer must be non-empty and the tags must pass `valid_tags`.
    fn validated(self) -> Result<QuestionInput, DbError> {
        let question = self.question.trim().to_string();
        let answer = self.answer.trim().to_string();
        if question.is_empty() {
            return Err(DbError::Invalid("question"));
        }
        if answer.is_empty() {
            return Err(DbError::Invalid("answer"));
        }
        let tags = valid_tags(self.tags).ok_or(DbError::Invalid("tags"))?;
        Ok(QuestionInput { question, answer, tags })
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

/// The admin list's filters: `$1` search pattern over question + answer, `$2` tag.
const LIST_WHERE: &str = "WHERE ($1::text IS NULL OR question ILIKE $1 OR answer ILIKE $1)
                           AND ($2::text IS NULL OR EXISTS
                                (SELECT 1 FROM question_tags t WHERE t.question_id = questions.id AND t.tag = $2))";
const LIST_ORDER: &str = "ORDER BY question";

/// The `LIST_WHERE` parameters of `f`; a blank filter is `None` (matches everything).
fn list_params(f: &ListFilter) -> (Option<String>, Option<&str>) {
    let search = f.q.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(like_pattern);
    let tag = f.tag.as_deref().filter(|s| !s.is_empty());
    (search, tag)
}

/// One page of questions, filtered by a search over question + answer and by tag.
pub async fn list(pool: &PgPool, f: &ListFilter) -> Result<Page, DbError> {
    let per_page = f.per_page.unwrap_or(DEFAULT_PER_PAGE).clamp(1, MAX_PER_PAGE);
    let page = f.page.unwrap_or(1).max(1);
    let (search, tag) = list_params(f);
    let total: i64 = sqlx::query_scalar(&format!("SELECT COUNT(*) FROM questions {LIST_WHERE}"))
        .bind(&search)
        .bind(tag)
        .fetch_one(pool)
        .await?;
    let items = sqlx::query_as(&format!("SELECT {ADMIN_COLUMNS} FROM questions {LIST_WHERE} {LIST_ORDER} LIMIT $3 OFFSET $4"))
        .bind(&search)
        .bind(tag)
        .bind(per_page)
        .bind((page - 1).saturating_mul(per_page))
        .fetch_all(pool)
        .await?;
    Ok(Page { total, items })
}

/// Every question matching the admin list's filters, in the list's order; paging is ignored.
pub async fn export(pool: &PgPool, f: &ListFilter) -> Result<Vec<AdminQuestion>, DbError> {
    let (search, tag) = list_params(f);
    Ok(sqlx::query_as(&format!("SELECT {ADMIN_COLUMNS} FROM questions {LIST_WHERE} {LIST_ORDER}"))
        .bind(&search)
        .bind(tag)
        .fetch_all(pool)
        .await?)
}

/// Every tag in use, sorted, with how many questions carry it.
pub async fn tags(pool: &PgPool) -> Result<Vec<TagCount>, sqlx::Error> {
    sqlx::query_as("SELECT tag, COUNT(*) AS count FROM question_tags GROUP BY tag ORDER BY tag").fetch_all(pool).await
}

/// Replaces the question's tags with `tags` (already validated); a tag that does not exist yet is created.
async fn replace_tags(tx: &mut sqlx::PgConnection, id: &str, tags: &[String]) -> Result<(), sqlx::Error> {
    create_missing_tags(&mut *tx, tags).await?;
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

async fn id_taken(tx: &mut sqlx::PgConnection, id: &str) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM questions WHERE id = $1)").bind(id).fetch_one(tx).await
}

/// The id of a new question: the hash of its text, or of `text#2`, `text#3`, … when that id is still held by a
/// question whose text was since edited.
async fn free_id(tx: &mut sqlx::PgConnection, question: &str) -> Result<String, sqlx::Error> {
    let mut id = question_id(question);
    for n in 2.. {
        if !id_taken(&mut *tx, &id).await? {
            break;
        }
        id = question_id(&format!("{question}#{n}"));
    }
    Ok(id)
}

/// Inserts a question (already validated) with its tags under `id`.
async fn insert(tx: &mut sqlx::PgConnection, id: &str, input: &QuestionInput) -> Result<(), sqlx::Error> {
    sqlx::query("INSERT INTO questions (id, question, answer) VALUES ($1, $2, $3)")
        .bind(id)
        .bind(&input.question)
        .bind(&input.answer)
        .execute(&mut *tx)
        .await?;
    replace_tags(tx, id, &input.tags).await
}

/// Overwrites a question's text, answer and tags (already validated); false when there is no question `id`.
async fn overwrite(tx: &mut sqlx::PgConnection, id: &str, input: &QuestionInput) -> Result<bool, sqlx::Error> {
    let updated = sqlx::query("UPDATE questions SET question = $2, answer = $3, updated_at = now() WHERE id = $1")
        .bind(id)
        .bind(&input.question)
        .bind(&input.answer)
        .execute(&mut *tx)
        .await?
        .rows_affected();
    if updated == 0 {
        return Ok(false);
    }
    replace_tags(tx, id, &input.tags).await?;
    Ok(true)
}

/// Adds a question with its tags, under the id `free_id` gives it.
pub async fn create(pool: &PgPool, input: QuestionInput) -> Result<AdminQuestion, DbError> {
    let input = input.validated()?;
    let mut tx = pool.begin().await?;
    let id = free_id(&mut tx, &input.question).await?;
    insert(&mut tx, &id, &input).await?;
    let created = admin_question(&mut tx, &id).await?;
    tx.commit().await?;
    Ok(created)
}

/// Changes a question's text, answer and tags; its id stays the same.
pub async fn update(pool: &PgPool, id: &str, input: QuestionInput) -> Result<AdminQuestion, DbError> {
    let input = input.validated()?;
    let mut tx = pool.begin().await?;
    if !overwrite(&mut tx, id, &input).await? {
        return Err(DbError::NotFound);
    }
    let question = admin_question(&mut tx, id).await?;
    tx.commit().await?;
    Ok(question)
}

/// One line of an imported `questions.jsonl`, in the format the export writes; other fields are ignored.
#[derive(Debug, Deserialize)]
pub struct ImportLine {
    /// Absent: a new question, with the id `free_id` gives it.
    pub id: Option<String>,
    #[serde(flatten)]
    pub input: QuestionInput,
}

impl ImportLine {
    /// Like `QuestionInput::validated`; an `id` must also be non-blank (it is trimmed).
    pub fn validated(self) -> Result<ImportLine, DbError> {
        let id = match self.id.map(|id| id.trim().to_string()) {
            Some(id) if id.is_empty() => return Err(DbError::Invalid("id")),
            id => id,
        };
        Ok(ImportLine { id, input: self.input.validated()? })
    }
}

/// What an import did, line by line.
#[derive(Debug, Default, PartialEq, Serialize)]
pub struct ImportReport {
    pub added: usize,
    /// Lines whose id belongs to an existing question, which they overwrote.
    pub updated: usize,
    /// Lines whose question text another question already has (also an earlier line of the file).
    pub skipped: usize,
}

/// Imports validated lines in one transaction, so a failure leaves the questions as they were. A line with the id
/// of an existing question overwrites it; any other line adds a question (under its own id, if it has one), unless
/// its text is already taken.
pub async fn import(pool: &PgPool, lines: Vec<ImportLine>) -> Result<ImportReport, DbError> {
    let mut tx = pool.begin().await?;
    let mut report = ImportReport::default();
    for ImportLine { id, input } in lines {
        let holder: Option<String> = sqlx::query_scalar("SELECT id FROM questions WHERE question = $1")
            .bind(&input.question)
            .fetch_optional(&mut *tx)
            .await?;
        let existing = match &id {
            Some(id) if id_taken(&mut tx, id).await? => Some(id.as_str()),
            _ => None,
        };
        match (existing, holder) {
            (Some(id), holder) if holder.as_deref().is_none_or(|h| h == id) => {
                overwrite(&mut tx, id, &input).await?;
                report.updated += 1;
            }
            (_, Some(_)) => report.skipped += 1,
            (_, None) => {
                let id = match id {
                    Some(id) => id,
                    None => free_id(&mut tx, &input.question).await?,
                };
                insert(&mut tx, &id, &input).await?;
                report.added += 1;
            }
        }
    }
    tx.commit().await?;
    Ok(report)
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

/// Up to `n` random questions. With `tags`, only questions carrying any of them.
pub async fn random_round(pool: &PgPool, n: i64, tags: &[String]) -> Result<Vec<Question>, sqlx::Error> {
    sqlx::query_as(
        "SELECT id, question, answer FROM questions
         WHERE cardinality($2::text[]) = 0
            OR EXISTS (SELECT 1 FROM question_tags t WHERE t.question_id = questions.id AND t.tag = ANY ($2))
         ORDER BY random() LIMIT $1",
    )
    .bind(n)
    .bind(tags)
    .fetch_all(pool)
    .await
}

/// The share of a practice round (ADR 0048) taken from the player's mistakes, in percent.
const MISTAKES_PERCENT: i64 = 75;

/// How many of a practice round's `n` questions come from the player's mistakes: `MISTAKES_PERCENT` of them rounded
/// down, but at least one (none are taken anyway when there are no mistakes).
pub fn mistakes_share(n: i64) -> i64 {
    (n * MISTAKES_PERCENT / 100).max(1)
}

/// The questions matching `$2` (tags, as in `random_round`) with `mistake`: whether the latest answer of the player
/// `$1` to it, in any game, was wrong (ADR 0048).
const CANDIDATES_SQL: &str = "WITH latest AS (
         SELECT DISTINCT ON (a.question_id) a.question_id, a.correct
         FROM game_answers a JOIN games g ON g.id = a.game_id
         WHERE g.user_id = $1 AND a.question_id IS NOT NULL
         ORDER BY a.question_id, a.answered_at DESC, a.id DESC
     ), candidates AS (
         SELECT q.id, q.question, q.answer,
                EXISTS (SELECT 1 FROM latest l WHERE l.question_id = q.id AND NOT l.correct) AS mistake
         FROM questions q
         WHERE cardinality($2::text[]) = 0
            OR EXISTS (SELECT 1 FROM question_tags t WHERE t.question_id = q.id AND t.tag = ANY ($2))
     )";

/// How many questions with `tags` (all when empty) the player last answered wrong (ADR 0048).
pub async fn mistakes_count(pool: &PgPool, user_id: i64, tags: &[String]) -> Result<i64, sqlx::Error> {
    let sql = format!("{CANDIDATES_SQL} SELECT COUNT(*) FROM candidates WHERE mistake");
    sqlx::query_scalar(&sql).bind(user_id).bind(tags).fetch_one(pool).await
}

/// A practice round (ADR 0048) of up to `n` questions with `tags`: `mistakes_share(n)` random ones from the player's
/// mistakes, filled up with random other questions (other mistakes only when the rest runs out), shuffled.
pub async fn practice_round(pool: &PgPool, user_id: i64, n: i64, tags: &[String]) -> Result<Vec<Question>, sqlx::Error> {
    let sql = format!(
        "{CANDIDATES_SQL}, from_mistakes AS (
             SELECT * FROM candidates WHERE mistake ORDER BY random() LIMIT $4
         ), fill AS (
             SELECT * FROM candidates WHERE id NOT IN (SELECT id FROM from_mistakes)
             ORDER BY mistake, random() LIMIT $3 - (SELECT COUNT(*) FROM from_mistakes)
         )
         SELECT id, question, answer FROM (SELECT * FROM from_mistakes UNION ALL SELECT * FROM fill) round
         ORDER BY random()"
    );
    sqlx::query_as(&sql).bind(user_id).bind(tags).bind(n).bind(mistakes_share(n)).fetch_all(pool).await
}

/// Every question, for preparing their texts (ADR 0039).
pub async fn all_questions(pool: &PgPool) -> Result<Vec<Question>, sqlx::Error> {
    sqlx::query_as("SELECT id, question, answer FROM questions ORDER BY id").fetch_all(pool).await
}

pub async fn get_question(pool: &PgPool, id: &str) -> Result<Option<Question>, sqlx::Error> {
    sqlx::query_as("SELECT id, question, answer FROM questions WHERE id = $1")
        .bind(id)
        .fetch_optional(pool)
        .await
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
    /// Why a wrong answer was wrong (ADR 0049); `None` for a correct one, and when it wasn't ready before the player
    /// left the summary.
    pub explanation: Option<String>,
    /// The Wikipedia article title that goes with `explanation`.
    pub article: Option<String>,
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
    /// Private.
    pub email: String,
    /// Logs in with Google, so has no password.
    pub google: bool,
}

/// The player behind an account (ADR 0035).
#[derive(Debug, PartialEq, sqlx::FromRow)]
pub struct Player {
    pub id: i64,
    pub name: String,
}

/// Unique indexes on `users` (migration `20261215000000_users_and_games.sql`).
const USERS_EMAIL_INDEX: &str = "users_email_lower_key";
const USERS_NAME_INDEX: &str = "users_name_lower_key";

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

/// Adds the player for a new `account` (the account service's id for it) and returns their id. `email` and `name`
/// are stored as given and must be unique ignoring case.
pub async fn create_user(pool: &PgPool, account: &str, email: &str, name: &str) -> Result<i64, NewUserError> {
    insert_user(pool, account, email, name, false).await
}

/// `create_user` for a player who logs in with Google.
pub async fn create_google_user(pool: &PgPool, account: &str, email: &str, name: &str) -> Result<i64, NewUserError> {
    insert_user(pool, account, email, name, true).await
}

async fn insert_user(pool: &PgPool, account: &str, email: &str, name: &str, google: bool) -> Result<i64, NewUserError> {
    Ok(sqlx::query_scalar("INSERT INTO users (account, email, name, google) VALUES ($1, $2, $3, $4) RETURNING id")
        .bind(account)
        .bind(email)
        .bind(name)
        .bind(google)
        .fetch_one(pool)
        .await?)
}

/// The player behind `account`.
pub async fn player(pool: &PgPool, account: &str) -> Result<Option<Player>, sqlx::Error> {
    sqlx::query_as("SELECT id, name FROM users WHERE account = $1").bind(account).fetch_optional(pool).await
}

/// Whether a player has this name, ignoring case.
pub async fn name_taken(pool: &PgPool, name: &str) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM users WHERE lower(name) = lower($1))").bind(name).fetch_one(pool).await
}

pub async fn user_name(pool: &PgPool, user_id: i64) -> Result<Option<String>, sqlx::Error> {
    sqlx::query_scalar("SELECT name FROM users WHERE id = $1").bind(user_id).fetch_optional(pool).await
}

pub async fn account(pool: &PgPool, user_id: i64) -> Result<Option<Account>, sqlx::Error> {
    sqlx::query_as("SELECT name, email, google FROM users WHERE id = $1").bind(user_id).fetch_optional(pool).await
}

/// Gives the user a new player name, stored as given; the same uniqueness rule as `create_user`, so only
/// the user's own name may come back in another case. False when the user does not exist.
pub async fn rename_user(pool: &PgPool, user_id: i64, name: &str) -> Result<bool, NewUserError> {
    let updated = sqlx::query("UPDATE users SET name = $2 WHERE id = $1").bind(user_id).bind(name).execute(pool).await?;
    Ok(updated.rows_affected() > 0)
}

/// The user's account, if `name` is their player name ignoring case; `None` when it isn't or the user is gone.
pub async fn account_to_delete(pool: &PgPool, user_id: i64, name: &str) -> Result<Option<String>, sqlx::Error> {
    sqlx::query_scalar("SELECT account FROM users WHERE id = $1 AND lower(name) = lower($2)")
        .bind(user_id)
        .bind(name)
        .fetch_optional(pool)
        .await
}

/// Deletes the user with their games and answers; false when the user is gone.
pub async fn delete_user(pool: &PgPool, user_id: i64) -> Result<bool, sqlx::Error> {
    let deleted = sqlx::query("DELETE FROM users WHERE id = $1").bind(user_id).execute(pool).await?;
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

/// Saves the summary's explanation to the wrong answers `transcript` to `question_id` in the user's game that don't
/// have one yet; false (nothing saved) when there is none such, or the game is not theirs.
pub async fn save_explanation(
    pool: &PgPool,
    user_id: i64,
    game_id: i64,
    question_id: &str,
    transcript: &str,
    mistake: &Mistake,
) -> Result<bool, sqlx::Error> {
    let updated = sqlx::query(
        "UPDATE game_answers a SET explanation = $5, article = $6 FROM games g
         WHERE g.id = a.game_id AND g.id = $1 AND g.user_id = $2 AND a.question_id = $3 AND a.transcript = $4
           AND NOT a.correct AND a.explanation IS NULL",
    )
    .bind(game_id)
    .bind(user_id)
    .bind(question_id)
    .bind(transcript)
    .bind(&mistake.explanation)
    .bind(&mistake.article)
    .execute(pool)
    .await?
    .rows_affected();
    Ok(updated > 0)
}

/// A "something went wrong" report about an answer to `question`, sent from the game.
pub struct NewReport<'a> {
    pub question: &'a Question,
    /// Only logged-in players can send reports.
    pub user_id: i64,
    pub transcript: Option<&'a str>,
    pub correct: Option<bool>,
    pub explanation: Option<&'a str>,
    pub note: &'a str,
    /// The recording as a WAV file.
    pub audio: Option<Vec<u8>>,
}

/// Saves a report, copying the question and its expected answer.
pub async fn save_report(pool: &PgPool, r: NewReport<'_>) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar(
        "INSERT INTO question_reports
             (question_id, question, expected, user_id, transcript, correct, explanation, note, audio)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9) RETURNING id",
    )
    .bind(&r.question.id)
    .bind(&r.question.question)
    .bind(&r.question.answer)
    .bind(r.user_id)
    .bind(r.transcript)
    .bind(r.correct)
    .bind(r.explanation)
    .bind(r.note)
    .bind(r.audio)
    .fetch_one(pool)
    .await
}

/// The user's games, newest first, with how many answers each has and how many were correct.
/// `limit` and `offset` cut out one page; a `None` limit returns them all.
pub async fn list_games(
    pool: &PgPool,
    user_id: i64,
    limit: Option<i64>,
    offset: i64,
) -> Result<Vec<GameSummary>, sqlx::Error> {
    sqlx::query_as(
        "SELECT g.id, g.started_at, g.finished_at,
                COUNT(a.id) FILTER (WHERE a.correct) AS correct, COUNT(a.id) AS answered
         FROM games g LEFT JOIN game_answers a ON a.game_id = g.id
         WHERE g.user_id = $1
         GROUP BY g.id
         ORDER BY g.started_at DESC, g.id DESC
         LIMIT $2 OFFSET $3",
    )
    .bind(user_id)
    .bind(limit)
    .bind(offset)
    .fetch_all(pool)
    .await
}

/// How many games the user has, and how many correct answers in all of them.
pub async fn game_totals(pool: &PgPool, user_id: i64) -> Result<(i64, i64), sqlx::Error> {
    sqlx::query_as(
        "SELECT (SELECT COUNT(*) FROM games WHERE user_id = $1),
                (SELECT COUNT(*) FROM game_answers a JOIN games g ON g.id = a.game_id
                 WHERE g.user_id = $1 AND a.correct)",
    )
    .bind(user_id)
    .fetch_one(pool)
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
        "SELECT question, expected, transcript, correct, explanation, article FROM game_answers
         WHERE game_id = $1 ORDER BY answered_at, id",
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
    async fn round_has_at_most_n_questions(pool: PgPool) {
        insert(&pool, &[("a1", "Q1?", "A1"), ("a2", "Q2?", "A2"), ("a3", "Q3?", "A3")]).await;
        assert_eq!(random_round(&pool, 2, &[]).await.unwrap().len(), 2);
        assert_eq!(random_round(&pool, 40, &[]).await.unwrap().len(), 3);
    }

    #[sqlx::test]
    async fn get_question_finds_by_id_and_misses_deleted(pool: PgPool) {
        insert(&pool, &[("a1", "Q1?", "A1")]).await;
        assert_eq!(get_question(&pool, "a1").await.unwrap().unwrap().answer, "A1");
        sqlx::query("DELETE FROM questions WHERE id = 'a1'").execute(&pool).await.unwrap();
        assert!(get_question(&pool, "a1").await.unwrap().is_none());
    }

    fn input(question: &str, answer: &str) -> QuestionInput {
        tagged(question, answer, &[])
    }

    fn tagged(question: &str, answer: &str, tags: &[&str]) -> QuestionInput {
        let tags = tags.iter().map(|t| t.to_string()).collect();
        QuestionInput { question: question.into(), answer: answer.into(), tags }
    }

    fn filter(q: &str, page: i64, per_page: i64) -> ListFilter {
        let q = (!q.is_empty()).then(|| q.to_string());
        ListFilter { q, tag: None, page: Some(page), per_page: Some(per_page) }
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
        create(&pool, tagged("A?", "a", &["sport"])).await.unwrap();
        create(&pool, tagged("B?", "b", &["historia", "sport"])).await.unwrap();
        create(&pool, tagged("C?", "c", &["geografia"])).await.unwrap();
        create(&pool, input("D?", "d")).await.unwrap();
        assert_eq!(random_round(&pool, 3, &[]).await.unwrap().len(), 3);
        let texts = |round: Vec<Question>| {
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
        create(&pool, tagged("A?", "a", &["sport", "historia"])).await.unwrap();
        let b = create(&pool, tagged("B?", "b", &["sport", "geografia"])).await.unwrap();
        update(&pool, &b.id, tagged("B?", "b", &["sport"])).await.unwrap();
        let counts: Vec<_> = tags(&pool).await.unwrap().into_iter().map(|t| (t.tag, t.count)).collect();
        assert_eq!(counts, vec![("historia".to_string(), 1), ("sport".to_string(), 2)]);
    }

    #[sqlx::test]
    async fn create_and_update_replace_the_whole_tag_set(pool: PgPool) {
        let q = create(&pool, tagged("Q?", "a", &["b", " a ", "b"])).await.unwrap();
        assert_eq!(q.tags, ["a", "b"]);
        let q = update(&pool, &q.id, tagged("Q?", "a", &["c", "a"])).await.unwrap();
        assert_eq!(q.tags, ["a", "c"]);
        let q = update(&pool, &q.id, input("Q?", "a")).await.unwrap();
        assert!(q.tags.is_empty());
        assert!(tags(&pool).await.unwrap().is_empty());
    }

    #[sqlx::test]
    async fn an_invalid_tag_rejects_the_whole_write(pool: PgPool) {
        let bad = tagged("Q?", "a", &["a,b"]);
        assert!(matches!(create(&pool, bad).await, Err(DbError::Invalid("tags"))));
        assert_eq!(count(&pool).await.unwrap(), 0);
        let q = create(&pool, tagged("Q?", "a", &["ok"])).await.unwrap();
        let bad = tagged("Q edited?", "a", &["ok", " "]);
        assert!(matches!(update(&pool, &q.id, bad).await, Err(DbError::Invalid("tags"))));
        let now = list(&pool, &ListFilter::default()).await.unwrap().items.remove(0);
        assert_eq!((now.question.as_str(), now.tags), ("Q?", strings(&["ok"])));
    }

    #[sqlx::test]
    async fn a_failed_update_leaves_the_tags_alone(pool: PgPool) {
        create(&pool, input("A?", "a")).await.unwrap();
        let b = create(&pool, tagged("B?", "b", &["x"])).await.unwrap();
        assert!(matches!(update(&pool, &b.id, tagged("A?", "b", &["y"])).await, Err(DbError::Duplicate)));
        assert_eq!(tags(&pool).await.unwrap(), vec![TagCount { tag: "x".into(), count: 1 }]);
    }

    #[sqlx::test]
    async fn list_filters_by_tag_together_with_the_other_filters(pool: PgPool) {
        create(&pool, tagged("A?", "a", &["sport", "historia"])).await.unwrap();
        create(&pool, tagged("B?", "b", &["sport"])).await.unwrap();
        create(&pool, tagged("C?", "c", &["historia"])).await.unwrap();
        let by_tag = |q: &str, tag: &str| ListFilter { tag: Some(tag.into()), ..filter(q, 1, 50) };
        let sport = list(&pool, &by_tag("", "sport")).await.unwrap();
        assert_eq!((sport.total, sport.items[0].question.as_str()), (2, "A?"));
        assert_eq!(sport.items[0].tags, ["historia", "sport"]);
        assert_eq!(list(&pool, &by_tag("B?", "sport")).await.unwrap().total, 1);
        assert_eq!(list(&pool, &by_tag("C?", "historia")).await.unwrap().total, 1);
        assert_eq!(list(&pool, &by_tag("", "nope")).await.unwrap().total, 0);
        assert_eq!(list(&pool, &by_tag("", "")).await.unwrap().total, 3);
    }

    #[sqlx::test]
    async fn export_applies_the_list_filters_in_list_order_without_paging(pool: PgPool) {
        create(&pool, tagged("A?", "a", &["sport"])).await.unwrap();
        create(&pool, input("B?", "b")).await.unwrap();
        create(&pool, tagged("C?", "c", &["sport"])).await.unwrap();
        create(&pool, input("D?", "d")).await.unwrap();
        async fn questions(pool: &PgPool, f: ListFilter) -> Vec<String> {
            export(pool, &f).await.unwrap().into_iter().map(|q| q.question).collect()
        }
        assert_eq!(questions(&pool, filter("", 2, 1)).await, ["A?", "B?", "C?", "D?"]);
        let sport = ListFilter { tag: Some("sport".into()), ..filter("", 1, 50) };
        assert_eq!(questions(&pool, sport).await, ["A?", "C?"]);
        assert_eq!(questions(&pool, filter("d", 1, 50)).await, ["D?"]);
    }

    fn line(id: Option<&str>, question: &str, answer: &str, tags: &[&str]) -> ImportLine {
        ImportLine { id: id.map(str::to_string), input: tagged(question, answer, tags) }
    }

    #[sqlx::test]
    async fn import_adds_updates_by_id_and_skips_taken_texts(pool: PgPool) {
        let kept = create(&pool, tagged("A?", "a", &["sport"])).await.unwrap();
        let lines = vec![
            line(Some(&kept.id), "A, poprawione?", "a2", &["historia"]), // overwrites A
            line(None, "B?", "b", &["nowy"]),                             // added under the hash of its text
            line(Some("own-id"), "C?", "c", &[]),                         // added under its own id
            line(None, "B?", "inna", &[]),                                // text taken by an earlier line
            line(Some("other"), "C?", "c", &[]),                          // text taken, unknown id
        ];
        let report = import(&pool, lines).await.unwrap();
        assert_eq!(report, ImportReport { added: 2, updated: 1, skipped: 2 });

        let rows: Vec<_> = export(&pool, &ListFilter::default())
            .await
            .unwrap()
            .into_iter()
            .map(|q| (q.id, q.question, q.answer, q.tags))
            .collect();
        assert_eq!(
            rows,
            vec![
                (kept.id, "A, poprawione?".into(), "a2".into(), strings(&["historia"])),
                (question_id("B?"), "B?".into(), "b".into(), strings(&["nowy"])),
                ("own-id".into(), "C?".into(), "c".into(), vec![]),
            ]
        );
    }

    #[sqlx::test]
    async fn import_does_not_let_an_update_take_another_questions_text(pool: PgPool) {
        create(&pool, input("A?", "a")).await.unwrap();
        let b = create(&pool, input("B?", "b")).await.unwrap();
        let report = import(&pool, vec![line(Some(&b.id), "A?", "zmiana", &[])]).await.unwrap();
        assert_eq!(report, ImportReport { added: 0, updated: 0, skipped: 1 });
        assert_eq!(get_question(&pool, &b.id).await.unwrap().unwrap().question, "B?");
    }

    #[sqlx::test]
    async fn deleting_a_question_deletes_its_tags(pool: PgPool) {
        let q = create(&pool, tagged("Q?", "a", &["sport"])).await.unwrap();
        delete(&pool, &q.id).await.unwrap();
        let left: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM question_tags").fetch_one(&pool).await.unwrap();
        assert_eq!(left, 0);
        assert!(tags(&pool).await.unwrap().is_empty());
    }

    #[sqlx::test]
    async fn create_derives_id_from_text(pool: PgPool) {
        let q = create(&pool, input("  Nowe pytanie? ", " tak ")).await.unwrap();
        assert_eq!(q.id, crate::question_id("Nowe pytanie?"));
        assert_eq!((q.question.as_str(), q.answer.as_str()), ("Nowe pytanie?", "tak"));
    }

    #[sqlx::test]
    async fn create_rejects_blank_fields(pool: PgPool) {
        assert!(matches!(create(&pool, input("  ", "a")).await, Err(DbError::Invalid("question"))));
        assert!(matches!(create(&pool, input("Q?", "")).await, Err(DbError::Invalid("answer"))));
        assert_eq!(count(&pool).await.unwrap(), 0);
    }

    #[sqlx::test]
    async fn create_rejects_duplicate_text(pool: PgPool) {
        create(&pool, input("Q?", "a")).await.unwrap();
        assert!(matches!(create(&pool, input("Q?", "b")).await, Err(DbError::Duplicate)));
    }

    #[sqlx::test]
    async fn create_retries_when_hash_id_is_taken(pool: PgPool) {
        // a question whose text was edited away from "X?" still holds X?'s hash id
        let taken = crate::question_id("X?");
        insert(&pool, &[(taken.as_str(), "Y?", "y")]).await;
        let q = create(&pool, input("X?", "x")).await.unwrap();
        assert_eq!(q.id, crate::question_id("X?#2"));
    }

    #[sqlx::test]
    async fn update_keeps_id_and_bumps_updated_at(pool: PgPool) {
        let before = create(&pool, input("Q?", "a")).await.unwrap();
        let after = update(&pool, &before.id, input("Q edited?", "b")).await.unwrap();
        assert_eq!(after.id, before.id);
        assert_eq!((after.question.as_str(), after.answer.as_str()), ("Q edited?", "b"));
        assert!(after.updated_at > before.updated_at);
        assert_eq!(get_question(&pool, &before.id).await.unwrap().unwrap().answer, "b");
    }

    #[sqlx::test]
    async fn update_to_existing_text_is_duplicate_and_changes_nothing(pool: PgPool) {
        create(&pool, input("A?", "a")).await.unwrap();
        let b = create(&pool, input("B?", "b")).await.unwrap();
        assert!(matches!(update(&pool, &b.id, input("A?", "changed")).await, Err(DbError::Duplicate)));
        let b_now = get_question(&pool, &b.id).await.unwrap().unwrap();
        assert_eq!((b_now.question.as_str(), b_now.answer.as_str()), ("B?", "b"));
    }

    #[sqlx::test]
    async fn update_and_delete_unknown_id_are_not_found(pool: PgPool) {
        assert!(matches!(update(&pool, "nope", input("Q?", "a")).await, Err(DbError::NotFound)));
        assert!(matches!(delete(&pool, "nope").await, Err(DbError::NotFound)));
        let q = create(&pool, input("Q?", "a")).await.unwrap();
        delete(&pool, &q.id).await.unwrap();
        assert!(get_question(&pool, &q.id).await.unwrap().is_none());
    }

    #[sqlx::test]
    async fn list_searches_question_and_answer_case_insensitively(pool: PgPool) {
        create(&pool, input("Ursynów jest dzielnicą której stolicy?", "Warszawy")).await.unwrap();
        create(&pool, input("Inne pytanie?", "nic")).await.unwrap();
        let by_question = list(&pool, &filter("URSYNÓW", 1, 50)).await.unwrap();
        assert_eq!((by_question.total, by_question.items.len()), (1, 1));
        let by_answer = list(&pool, &filter("warszawy", 1, 50)).await.unwrap();
        assert_eq!(by_answer.items[0].answer, "Warszawy");
    }

    #[sqlx::test]
    async fn list_treats_percent_and_underscore_literally(pool: PgPool) {
        create(&pool, input("Rabat 50% ceny?", "tak")).await.unwrap();
        create(&pool, input("Rabat 500 ceny?", "nie")).await.unwrap();
        create(&pool, input("Pole a_b?", "tak")).await.unwrap();
        create(&pool, input("Pole axb?", "nie")).await.unwrap();
        assert_eq!(list(&pool, &filter("50%", 1, 50)).await.unwrap().total, 1);
        assert_eq!(list(&pool, &filter("a_b", 1, 50)).await.unwrap().total, 1);
    }

    #[sqlx::test]
    async fn list_paginates(pool: PgPool) {
        create(&pool, input("A?", "a")).await.unwrap();
        create(&pool, input("B?", "b")).await.unwrap();
        create(&pool, input("C?", "c")).await.unwrap();
        let p2 = list(&pool, &filter("", 2, 2)).await.unwrap();
        assert_eq!((p2.total, p2.items.len(), p2.items[0].question.as_str()), (3, 1, "C?"));
        let past = list(&pool, &filter("", 9, 2)).await.unwrap();
        assert_eq!((past.total, past.items.len()), (3, 0));
        assert_eq!(list(&pool, &filter("", 1, 0)).await.unwrap().items.len(), 1);
        assert_eq!(list(&pool, &filter("", 1, 10_000)).await.unwrap().items.len(), 3);
        assert_eq!(list(&pool, &filter("", 0, 50)).await.unwrap().items.len(), 3);
        assert_eq!(list(&pool, &ListFilter::default()).await.unwrap().total, 3);
    }

    fn question(id: &str) -> Question {
        Question { id: id.into(), question: format!("{id}?"), answer: format!("{id}!") }
    }

    /// A user, with the questions a1 and a2 inserted.
    async fn player(pool: &PgPool, name: &str) -> i64 {
        if count(pool).await.unwrap() == 0 {
            insert(pool, &[("a1", "Q1?", "A1"), ("a2", "Q2?", "A2")]).await;
        }
        create_user(pool, &format!("{name}@example.com"), &format!("{name}@example.com"), name).await.unwrap()
    }

    #[sqlx::test]
    async fn create_user_stores_the_account_email_and_name(pool: PgPool) {
        let id = create_user(&pool, "sub-1", "Ala.Nowak@Example.com", "Ala").await.unwrap();
        assert_eq!(super::player(&pool, "sub-1").await.unwrap(), Some(Player { id, name: "Ala".into() }));
        assert_eq!(super::player(&pool, "sub-2").await.unwrap(), None);
        assert_eq!(user_name(&pool, id).await.unwrap().as_deref(), Some("Ala"));
        let me = account(&pool, id).await.unwrap().unwrap();
        assert_eq!((me.name.as_str(), me.email.as_str(), me.google), ("Ala", "Ala.Nowak@Example.com", false));
        assert!(user_name(&pool, id + 1).await.unwrap().is_none());
        assert!(account(&pool, id + 1).await.unwrap().is_none());
    }

    #[sqlx::test]
    async fn a_name_is_taken_ignoring_case(pool: PgPool) {
        create_user(&pool, "sub-1", "ala@example.com", "Ala").await.unwrap();
        assert!(name_taken(&pool, "aLA").await.unwrap());
        assert!(!name_taken(&pool, "Ola").await.unwrap());
    }

    #[sqlx::test]
    async fn the_accounts_made_before_cognito_are_gone(pool: PgPool) {
        assert!(!name_taken(&pool, "admin").await.unwrap());
    }

    #[sqlx::test]
    async fn an_email_differing_only_in_case_is_taken(pool: PgPool) {
        create_user(&pool, "ala@example.com", "ala@example.com", "Ala").await.unwrap();
        let again = create_user(&pool, "ALA@Example.com", "ALA@Example.com", "Ola").await;
        assert!(matches!(again, Err(NewUserError::EmailTaken)), "{again:?}");
    }

    #[sqlx::test]
    async fn a_player_name_differing_only_in_case_is_taken(pool: PgPool) {
        create_user(&pool, "ala@example.com", "ala@example.com", "Ola").await.unwrap();
        let again = create_user(&pool, "ola@example.com", "ola@example.com", "oLA").await;
        assert!(matches!(again, Err(NewUserError::NameTaken)), "{again:?}");
    }

    #[sqlx::test]
    async fn a_rename_to_another_players_name_in_any_case_is_taken(pool: PgPool) {
        let ala = create_user(&pool, "ala@example.com", "ala@example.com", "Ala").await.unwrap();
        create_user(&pool, "ola@example.com", "ola@example.com", "Ola").await.unwrap();
        let renamed = rename_user(&pool, ala, "oLA").await;
        assert!(matches!(renamed, Err(NewUserError::NameTaken)), "{renamed:?}");
        assert_eq!(user_name(&pool, ala).await.unwrap().as_deref(), Some("Ala"));
    }

    #[sqlx::test]
    async fn a_player_may_change_the_case_of_their_own_name(pool: PgPool) {
        let ala = create_user(&pool, "ala@example.com", "ala@example.com", "Ala").await.unwrap();
        assert!(rename_user(&pool, ala, "ALA").await.unwrap());
        assert_eq!(user_name(&pool, ala).await.unwrap().as_deref(), Some("ALA"));
        assert!(rename_user(&pool, ala, "Alicja").await.unwrap());
        assert_eq!(user_name(&pool, ala).await.unwrap().as_deref(), Some("Alicja"));
        assert!(!rename_user(&pool, ala + 1, "Ktoś").await.unwrap());
    }

    #[sqlx::test]
    async fn deleting_a_user_removes_their_games_and_answers_only(pool: PgPool) {
        let ala = player(&pool, "Ala").await;
        let ola = player(&pool, "Ola").await;
        for user in [ala, ola] {
            let game = create_game(&pool, user).await.unwrap();
            assert!(save_answer(&pool, user, game, &question("a1"), "x", true).await.unwrap());
        }
        assert_eq!(account_to_delete(&pool, ala, "Ola").await.unwrap(), None);
        assert_eq!(account_to_delete(&pool, ala, "aLA").await.unwrap().as_deref(), Some("Ala@example.com"));
        assert!(delete_user(&pool, ala).await.unwrap());
        assert!(!delete_user(&pool, ala).await.unwrap());
        assert!(account(&pool, ala).await.unwrap().is_none());
        let games: Vec<i64> = sqlx::query_scalar("SELECT user_id FROM games").fetch_all(&pool).await.unwrap();
        assert_eq!(games, vec![ola]);
        let answers: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM game_answers").fetch_one(&pool).await.unwrap();
        assert_eq!(answers, 1);
        assert!(account(&pool, ola).await.unwrap().is_some());
    }

    #[test]
    fn mistakes_share_is_three_quarters_rounded_down_but_at_least_one() {
        assert_eq!(mistakes_share(10), 7);
        assert_eq!(mistakes_share(4), 3);
        assert_eq!(mistakes_share(2), 1);
        assert_eq!(mistakes_share(1), 1);
    }

    /// Inserts the questions `ids` (text `<id>?`), each tagged with `tag` when given.
    async fn insert_tagged(pool: &PgPool, ids: &[&str], tag: Option<&str>) {
        for id in ids {
            insert(pool, &[(id, &format!("{id}?"), "x")]).await;
            if let Some(tag) = tag {
                let new_tag = "INSERT INTO tags (name) VALUES ($1) ON CONFLICT DO NOTHING";
                sqlx::query(new_tag).bind(tag).execute(pool).await.unwrap();
                sqlx::query("INSERT INTO question_tags (question_id, tag) VALUES ($1, $2)")
                    .bind(id)
                    .bind(tag)
                    .execute(pool)
                    .await
                    .unwrap();
            }
        }
    }

    /// Saves the user's answers in a new game, in order.
    async fn answer_all(pool: &PgPool, user: i64, answers: &[(&str, bool)]) {
        let game = create_game(pool, user).await.unwrap();
        for &(id, correct) in answers {
            assert!(save_answer(pool, user, game, &question(id), "x", correct).await.unwrap());
        }
    }

    /// The ids of a round's questions that are among `ids`, sorted.
    fn among(round: &[Question], ids: &[&str]) -> Vec<String> {
        let mut found: Vec<String> =
            round.iter().filter(|q| ids.contains(&q.id.as_str())).map(|q| q.id.clone()).collect();
        found.sort();
        found
    }

    #[sqlx::test]
    async fn mistakes_are_questions_whose_latest_answer_by_the_player_was_wrong(pool: PgPool) {
        let ala = player(&pool, "Ala").await;
        let ola = player(&pool, "Ola").await;
        insert_tagged(&pool, &["m1", "m2", "m3", "gone"], None).await;
        answer_all(&pool, ala, &[("m1", true), ("m2", false), ("m3", false), ("gone", false)]).await;
        answer_all(&pool, ala, &[("m1", false), ("m3", true)]).await;
        answer_all(&pool, ola, &[("a1", false), ("m1", true)]).await;
        sqlx::query("DELETE FROM questions WHERE id = 'gone'").execute(&pool).await.unwrap();
        assert_eq!(mistakes_count(&pool, ala, &[]).await.unwrap(), 2);
        let round = practice_round(&pool, ala, 10, &[]).await.unwrap();
        assert_eq!(round.len(), 5);
        assert_eq!(mistakes_count(&pool, ola, &[]).await.unwrap(), 1);
    }

    #[sqlx::test]
    async fn practice_round_takes_its_share_from_a_larger_pool_and_fills_up_with_the_rest(pool: PgPool) {
        let ala = player(&pool, "Ala").await;
        let mistakes = ["m1", "m2", "m3", "m4", "m5", "m6"];
        insert_tagged(&pool, &mistakes, None).await;
        answer_all(&pool, ala, &mistakes.map(|id| (id, false))).await;
        for _ in 0..5 {
            let round = practice_round(&pool, ala, 4, &[]).await.unwrap();
            assert_eq!(round.len(), 4);
            assert_eq!(among(&round, &mistakes).len(), 3);
            assert_eq!(among(&round, &["a1", "a2"]).len(), 1);
        }
    }

    #[sqlx::test]
    async fn practice_round_uses_a_smaller_pool_whole_and_fills_up_with_random_questions(pool: PgPool) {
        let ala = player(&pool, "Ala").await;
        insert_tagged(&pool, &["m1", "r1", "r2", "r3", "r4"], None).await;
        answer_all(&pool, ala, &[("m1", false), ("r1", true)]).await;
        let round = practice_round(&pool, ala, 4, &[]).await.unwrap();
        assert_eq!(round.len(), 4);
        assert_eq!(among(&round, &["m1"]), ["m1"]);
        let mut ids: Vec<&str> = round.iter().map(|q| q.id.as_str()).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), 4);
    }

    #[sqlx::test]
    async fn practice_round_without_mistakes_is_a_random_round(pool: PgPool) {
        let ala = player(&pool, "Ala").await;
        answer_all(&pool, ala, &[("a1", true)]).await;
        assert_eq!(mistakes_count(&pool, ala, &[]).await.unwrap(), 0);
        assert_eq!(practice_round(&pool, ala, 3, &[]).await.unwrap().len(), 2);
    }

    #[sqlx::test]
    async fn practice_round_takes_only_mistakes_and_questions_with_the_selected_tags(pool: PgPool) {
        let ala = player(&pool, "Ala").await;
        insert_tagged(&pool, &["s1", "s2", "s3"], Some("sport")).await;
        insert_tagged(&pool, &["h1", "h2"], Some("historia")).await;
        answer_all(&pool, ala, &[("s1", false), ("h1", false), ("h2", false)]).await;
        let sport = strings(&["sport"]);
        assert_eq!(mistakes_count(&pool, ala, &sport).await.unwrap(), 1);
        assert_eq!(mistakes_count(&pool, ala, &[]).await.unwrap(), 3);
        let round = practice_round(&pool, ala, 10, &sport).await.unwrap();
        assert_eq!(among(&round, &["s1", "s2", "s3"]), ["s1", "s2", "s3"]);
        assert_eq!(round.len(), 3);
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

        let games = list_games(&pool, ala, None, 0).await.unwrap();
        let summary: Vec<_> = games.iter().map(|g| (g.id, g.correct, g.answered)).collect();
        assert_eq!(summary, vec![(newer, 0, 0), (older, 2, 3)]);
        assert!(games.iter().all(|g| g.finished_at.is_none()));
        assert_eq!(game_totals(&pool, ala).await.unwrap(), (2, 2));
    }

    #[sqlx::test]
    async fn games_are_listed_one_page_at_a_time(pool: PgPool) {
        let ala = player(&pool, "Ala").await;
        let mut ids = Vec::new();
        for _ in 0..5 {
            ids.push(create_game(&pool, ala).await.unwrap());
        }
        ids.reverse(); // newest first
        let page = |limit, offset| list_games(&pool, ala, Some(limit), offset);
        let second: Vec<_> = page(2, 2).await.unwrap().iter().map(|g| g.id).collect();
        assert_eq!(second, ids[2..4]);
        let last: Vec<_> = page(2, 4).await.unwrap().iter().map(|g| g.id).collect();
        assert_eq!(last, ids[4..]);
        assert!(page(2, 6).await.unwrap().is_empty());
        assert_eq!(game_totals(&pool, ala).await.unwrap(), (5, 0));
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
    async fn a_report_keeps_its_copy_of_the_question_and_its_sender_after_the_question_is_deleted(pool: PgPool) {
        let ala = player(&pool, "Ala").await;
        let q = get_question(&pool, "a1").await.unwrap().unwrap();
        let report = NewReport {
            question: &q,
            user_id: ala,
            transcript: Some("dzień dobry"),
            correct: Some(false),
            explanation: None,
            note: "powiedziałem żeromski",
            audio: Some(vec![1, 2, 3]),
        };
        let id = save_report(&pool, report).await.unwrap();
        delete(&pool, "a1").await.unwrap();
        #[derive(sqlx::FromRow, Debug, PartialEq)]
        struct Saved {
            question_id: Option<String>,
            question: String,
            expected: String,
            user_id: Option<i64>,
            transcript: Option<String>,
            correct: Option<bool>,
            note: String,
            audio: Option<Vec<u8>>,
        }
        let saved: Saved = sqlx::query_as(
            "SELECT question_id, question, expected, user_id, transcript, correct, note, audio
             FROM question_reports WHERE id = $1",
        )
        .bind(id)
        .fetch_one(&pool)
        .await
        .unwrap();
        let expected = Saved {
            question_id: None,
            question: "Q1?".into(),
            expected: "A1".into(),
            user_id: Some(ala),
            transcript: Some("dzień dobry".into()),
            correct: Some(false),
            note: "powiedziałem żeromski".into(),
            audio: Some(vec![1, 2, 3]),
        };
        assert_eq!(saved, expected);
    }

    #[sqlx::test]
    async fn a_report_needs_no_verdict_or_recording(pool: PgPool) {
        let ala = player(&pool, "Ala").await;
        let q = get_question(&pool, "a2").await.unwrap().unwrap();
        let report = NewReport {
            question: &q,
            user_id: ala,
            transcript: None,
            correct: None,
            explanation: None,
            note: "serwer nie odpowiedział",
            audio: None,
        };
        save_report(&pool, report).await.unwrap();
        let saved: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM question_reports").fetch_one(&pool).await.unwrap();
        assert_eq!(saved, 1);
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

    #[sqlx::test]
    async fn an_explanation_is_saved_once_to_the_players_own_wrong_answer(pool: PgPool) {
        let ala = player(&pool, "Ala").await;
        let ola = player(&pool, "Ola").await;
        let game = create_game(&pool, ala).await.unwrap();
        let q = get_question(&pool, "a1").await.unwrap().unwrap();
        assert!(save_answer(&pool, ala, game, &q, "Paryż", false).await.unwrap());
        assert!(save_answer(&pool, ala, game, &q, "Rzym", true).await.unwrap());
        assert!(finish_game(&pool, ala, game).await.unwrap());
        let mistake = |explanation: &str| Mistake { explanation: explanation.into(), article: "Rzym".into() };

        assert!(!save_explanation(&pool, ola, game, "a1", "Paryż", &mistake("cudze")).await.unwrap());
        assert!(!save_explanation(&pool, ala, game, "a1", "Rzym", &mistake("poprawna")).await.unwrap());
        assert!(!save_explanation(&pool, ala, game, "a2", "Paryż", &mistake("inne pytanie")).await.unwrap());
        let right = mistake("Paryż to stolica Francji.");
        assert!(save_explanation(&pool, ala, game, "a1", "Paryż", &right).await.unwrap());
        assert!(!save_explanation(&pool, ala, game, "a1", "Paryż", &mistake("drugi raz")).await.unwrap());

        let detail = game_detail(&pool, ala, game).await.unwrap().unwrap();
        let saved: Vec<_> = detail.answers.iter().map(|a| (a.explanation.as_deref(), a.article.as_deref())).collect();
        assert_eq!(saved, vec![(Some("Paryż to stolica Francji."), Some("Rzym")), (None, None)]);
    }
}

// =====================================================================================================================
// Statistics (`stats.rs`): a player's own statistics.
//
// Answers are grouped per question by its id, or by the copied question text once the question is deleted (its id is
// then NULL). Tags are joined through `question_tags` only: an answer to a question with several tags counts in each
// of them, and one to an untagged or deleted question counts in the untagged group (`tag` NULL).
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

/// Per-question statistics of the answers of the player `$1`, followed by `rest` (filter, order, limit; a fixed
/// string, never user input). The text, expected answer and transcript are the newest answer's copies.
fn question_stats_sql(rest: &str) -> String {
    format!(
        "WITH a AS (
             SELECT COALESCE('id:' || a.question_id, 'text:' || a.question) AS key, a.id, a.question, a.expected,
                    a.transcript, a.correct, a.answered_at
             FROM game_answers a JOIN games g ON g.id = a.game_id
             WHERE g.user_id = $1
         ), per_question AS (
             SELECT key, COUNT(*) AS answered, COUNT(*) FILTER (WHERE correct) AS correct,
                    MAX(answered_at) AS last_answered_at
             FROM a GROUP BY key
         ), latest AS (
             SELECT DISTINCT ON (key) key, question, expected, transcript, correct
             FROM a ORDER BY key, answered_at DESC, id DESC
         )
         SELECT l.question, l.expected, l.transcript AS last_transcript, l.correct AS last_correct, p.answered,
                p.correct, p.answered - p.correct AS wrong, p.last_answered_at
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

/// Answers per tag of the player, only tags with at least `min_answers`, best share of correct answers first; ties
/// by more answers, then the tag, untagged last.
pub async fn tag_stats(pool: &PgPool, user_id: i64, min_answers: i64) -> Result<Vec<TagStat>, sqlx::Error> {
    sqlx::query_as(
        "SELECT t.tag, COUNT(*) AS answered, COUNT(*) FILTER (WHERE a.correct) AS correct
         FROM game_answers a JOIN games g ON g.id = a.game_id
         LEFT JOIN question_tags t ON t.question_id = a.question_id
         WHERE g.user_id = $1
         GROUP BY t.tag
         HAVING COUNT(*) >= $2
         ORDER BY COUNT(*) FILTER (WHERE a.correct)::float8 / COUNT(*) DESC, COUNT(*) DESC, t.tag NULLS LAST",
    )
    .bind(user_id)
    .bind(min_answers)
    .fetch_all(pool)
    .await
}

#[cfg(test)]
mod stats_tests {
    use super::*;
    use crate::stats::player_stats;

    /// The questions "a" to "f" ("a" and "b" tagged "sport", "b" also "historia", "c" "historia", the rest untagged).
    async fn questions(pool: &PgPool) {
        for id in ["a", "b", "c", "d", "e", "f"] {
            sqlx::query("INSERT INTO questions (id, question, answer) VALUES ($1, $1 || '?', $1 || '!')")
                .bind(id)
                .execute(pool)
                .await
                .unwrap();
        }
        sqlx::query("INSERT INTO tags (name) VALUES ('sport'), ('historia')").execute(pool).await.unwrap();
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
        create_user(pool, &format!("{name}@example.com"), &format!("{name}@example.com"), name).await.unwrap()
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
        assert_eq!(tag_stats(&pool, ala, 0).await.unwrap(), vec![TagStat { tag: None, answered: 1, correct: 1 }]);
    }

    #[sqlx::test]
    async fn the_tag_threshold_drops_tags_with_too_few_answers(pool: PgPool) {
        questions(&pool).await;
        let ala = user(&pool, "Ala").await;
        let five = [("a", "x", true), ("a", "x", true), ("a", "x", false), ("a", "x", true), ("a", "x", true)];
        game(&pool, ala, &five, true).await;
        game(&pool, ala, &[("c", "x", true), ("c", "x", true), ("c", "x", true), ("c", "x", true)], true).await;
        let ranked = tag_stats(&pool, ala, 5).await.unwrap();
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
}

// =====================================================================================================================
// Ranking (`ranking.rs`): the questions all players find easiest and hardest (ADR 0047).
//
// Every stored answer counts, from every player; anonymous games aren't stored. Only questions that still exist are
// ranked (a deleted question has no tags to filter by and can't be played any more), with their current text and
// answer. A question's difficulty is its share of correct answers.
// =====================================================================================================================

/// A ranked question: no player names or transcripts, only counts.
#[derive(Debug, PartialEq, Serialize, sqlx::FromRow)]
pub struct RankedQuestion {
    pub question: String,
    pub expected: String,
    pub answered: i64,
    pub correct: i64,
    /// In the hardest list rather than the easiest one.
    #[serde(skip)]
    pub hardest: bool,
}

/// The questions with at least `min_answers` answers, with any of `tags` (all questions when empty), split into the
/// easiest (highest share correct first) and the hardest (lowest first), at most `limit` each and never the same
/// question in both: with fewer than `2 * limit` ranked questions the easier half are the easiest. Ties go to the
/// question with more answers, then to the id. The easiest come first, then the hardest.
pub async fn question_ranking(
    pool: &PgPool,
    min_answers: i64,
    tags: &[String],
    limit: i64,
) -> Result<Vec<RankedQuestion>, sqlx::Error> {
    sqlx::query_as(
        "WITH per_question AS (
             SELECT q.id, q.question, q.answer, COUNT(*) AS answered, COUNT(*) FILTER (WHERE a.correct) AS correct
             FROM questions q JOIN game_answers a ON a.question_id = q.id
             WHERE cardinality($2::text[]) = 0
                OR EXISTS (SELECT 1 FROM question_tags t WHERE t.question_id = q.id AND t.tag = ANY ($2))
             GROUP BY q.id
             HAVING COUNT(*) >= $1
         ), ranked AS (
             SELECT *, ROW_NUMBER() OVER (ORDER BY correct::float8 / answered DESC, answered DESC, id) AS easy_rank,
                    LEAST($3, (COUNT(*) OVER () + 1) / 2) AS easy_count
             FROM per_question
         ), hard AS (
             SELECT *, ROW_NUMBER() OVER (ORDER BY correct::float8 / answered, answered DESC, id) AS hard_rank
             FROM ranked WHERE easy_rank > easy_count
         )
         SELECT question, answer AS expected, answered, correct, hardest FROM (
             SELECT question, answer, answered, correct, false AS hardest, easy_rank AS position FROM ranked
             WHERE easy_rank <= easy_count
             UNION ALL
             SELECT question, answer, answered, correct, true, hard_rank FROM hard WHERE hard_rank <= $3
         ) r
         ORDER BY hardest, position",
    )
    .bind(min_answers)
    .bind(tags)
    .bind(limit)
    .fetch_all(pool)
    .await
}

#[cfg(test)]
mod ranking_tests {
    use super::*;

    async fn question(pool: &PgPool, id: &str, tags: &[&str]) {
        sqlx::query("INSERT INTO questions (id, question, answer) VALUES ($1, $1 || '?', $1 || '!')")
            .bind(id)
            .execute(pool)
            .await
            .unwrap();
        for tag in tags {
            let insert = "INSERT INTO tags (name) VALUES ($1) ON CONFLICT DO NOTHING";
            sqlx::query(insert).bind(tag).execute(pool).await.unwrap();
            sqlx::query("INSERT INTO question_tags (question_id, tag) VALUES ($1, $2)")
                .bind(id)
                .bind(tag)
                .execute(pool)
                .await
                .unwrap();
        }
    }

    /// `correct` right and `wrong` wrong answers to `id`, each in a game of its own player, so they come from many
    /// players.
    async fn answers(pool: &PgPool, id: &str, correct: usize, wrong: usize) {
        let q = get_question(pool, id).await.unwrap().unwrap();
        for i in 0..correct + wrong {
            let name = format!("{id}-{i}");
            let user = create_user(pool, &name, &format!("{name}@example.com"), &name).await.unwrap();
            let game = create_game(pool, user).await.unwrap();
            assert!(save_answer(pool, user, game, &q, "odpowiedź", i < correct).await.unwrap());
        }
    }

    /// The ranking as (question, answered, correct, hardest).
    async fn ranking(pool: &PgPool, min: i64, tags: &[&str], limit: i64) -> Vec<(String, i64, i64, bool)> {
        let tags: Vec<String> = tags.iter().map(|t| t.to_string()).collect();
        let rows = question_ranking(pool, min, &tags, limit).await.unwrap();
        rows.into_iter().map(|r| (r.question, r.answered, r.correct, r.hardest)).collect()
    }

    fn row(question: &str, answered: i64, correct: i64, hardest: bool) -> (String, i64, i64, bool) {
        (question.to_string(), answered, correct, hardest)
    }

    #[sqlx::test]
    async fn no_answers_rank_no_questions(pool: PgPool) {
        question(&pool, "a", &[]).await;
        assert!(ranking(&pool, 5, &[], 20).await.is_empty());
    }

    #[sqlx::test]
    async fn questions_with_too_few_answers_are_not_ranked(pool: PgPool) {
        question(&pool, "a", &[]).await;
        question(&pool, "b", &[]).await;
        answers(&pool, "a", 5, 0).await;
        answers(&pool, "b", 4, 0).await;
        assert_eq!(ranking(&pool, 5, &[], 20).await, vec![row("a?", 5, 5, false)]);
    }

    #[sqlx::test]
    async fn the_easier_half_is_easiest_and_ties_go_to_more_answers(pool: PgPool) {
        for id in ["a", "b", "c", "d", "e"] {
            question(&pool, id, &[]).await;
        }
        answers(&pool, "a", 5, 0).await; // 100%
        answers(&pool, "b", 3, 3).await; // 50%, more answers than "c"
        answers(&pool, "c", 3, 2).await; // 60%
        answers(&pool, "d", 0, 5).await; // 0%
        answers(&pool, "e", 4, 4).await; // 50%, the most answers at 50%
        assert_eq!(
            ranking(&pool, 5, &[], 20).await,
            vec![
                row("a?", 5, 5, false),
                row("c?", 5, 3, false),
                row("e?", 8, 4, false),
                row("d?", 5, 0, true),
                row("b?", 6, 3, true),
            ]
        );
    }

    #[sqlx::test]
    async fn each_list_holds_at_most_the_limit(pool: PgPool) {
        for (i, id) in ["a", "b", "c", "d", "e"].into_iter().enumerate() {
            question(&pool, id, &[]).await;
            answers(&pool, id, i, 5 - i).await;
        }
        let rows = ranking(&pool, 5, &[], 2).await;
        assert_eq!(
            rows,
            vec![row("e?", 5, 4, false), row("d?", 5, 3, false), row("a?", 5, 0, true), row("b?", 5, 1, true)]
        );
    }

    #[sqlx::test]
    async fn the_tag_filter_keeps_questions_with_any_of_the_tags(pool: PgPool) {
        question(&pool, "a", &["sport"]).await;
        question(&pool, "b", &["historia", "sport"]).await;
        question(&pool, "c", &["historia"]).await;
        question(&pool, "d", &[]).await;
        for id in ["a", "b", "c", "d"] {
            answers(&pool, id, 5, 0).await;
        }
        let questions = |rows: Vec<(String, i64, i64, bool)>| rows.into_iter().map(|r| r.0).collect::<Vec<_>>();
        assert_eq!(questions(ranking(&pool, 5, &["historia"], 20).await), vec!["b?", "c?"]);
        assert_eq!(questions(ranking(&pool, 5, &["sport", "historia"], 20).await), vec!["a?", "b?", "c?"]);
        assert_eq!(questions(ranking(&pool, 5, &[], 20).await), vec!["a?", "b?", "c?", "d?"]);
    }

    #[sqlx::test]
    async fn a_deleted_question_leaves_the_ranking_and_an_edit_shows_the_new_text(pool: PgPool) {
        question(&pool, "a", &[]).await;
        question(&pool, "b", &[]).await;
        answers(&pool, "a", 5, 0).await;
        answers(&pool, "b", 5, 0).await;
        delete(&pool, "a").await.unwrap();
        sqlx::query("UPDATE questions SET question = 'nowe?', answer = 'nowa!' WHERE id = 'b'")
            .execute(&pool)
            .await
            .unwrap();
        let rows = question_ranking(&pool, 5, &[], 20).await.unwrap();
        let edited = RankedQuestion {
            question: "nowe?".into(),
            expected: "nowa!".into(),
            answered: 5,
            correct: 5,
            hardest: false,
        };
        assert_eq!(rows, vec![edited]);
    }
}

// =====================================================================================================================
// Tags (the tag screen of the questions page) and auto-tagging (`admin/ai.rs`).
//
// A tag is a row of `tags`; `question_tags.tag` references it with ON UPDATE / ON DELETE CASCADE, so renaming or
// deleting a tag carries over to every question that has it. Saving a question creates the tags it names that don't
// exist yet (`create_missing_tags`). Names are compared exactly and follow `valid_tag`.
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

/// Adds those of `tags` (already validated) that don't exist yet, without a description.
async fn create_missing_tags(tx: &mut sqlx::PgConnection, tags: &[String]) -> Result<(), sqlx::Error> {
    sqlx::query("INSERT INTO tags (name) SELECT UNNEST($1::text[]) ON CONFLICT DO NOTHING").bind(tags).execute(tx).await?;
    Ok(())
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
        QuestionInput { question: question.into(), answer: "a".into(), tags }
    }

    async fn names_and_counts(pool: &PgPool) -> Vec<(String, i64)> {
        all_tags(pool).await.unwrap().into_iter().map(|t| (t.name, t.count)).collect()
    }

    async fn tags_of(pool: &PgPool, question: &str) -> Vec<String> {
        let f = ListFilter { q: Some(question.into()), ..ListFilter::default() };
        list(pool, &f).await.unwrap().items.remove(0).tags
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
