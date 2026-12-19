//! Postgres: connection, migrations, dev seeding and every query on the `questions` table.

use sqlx::{postgres::PgPoolOptions, PgPool};

use anyhow::Context;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::{question_id, PublicQuestion, Question};

const DEFAULT_PER_PAGE: i64 = 50;
const MAX_PER_PAGE: i64 = 200;

/// A question as the admin panel sees it.
#[derive(Debug, Serialize, sqlx::FromRow)]
pub struct AdminQuestion {
    pub id: String,
    pub source: Option<String>,
    pub question: String,
    pub answer: String,
    pub updated_at: DateTime<Utc>,
}

/// Body of an admin create/update.
#[derive(Debug, Deserialize)]
pub struct QuestionInput {
    #[serde(default)]
    pub source: Option<String>,
    pub question: String,
    pub answer: String,
}

impl QuestionInput {
    /// Trims every field; question and answer must be non-empty, an empty source becomes `None`.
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
        Ok(QuestionInput { source, question, answer })
    }
}

/// Query string of the admin list.
#[derive(Debug, Default, Deserialize)]
pub struct ListFilter {
    pub q: Option<String>,
    pub source: Option<String>,
    pub page: Option<i64>,
    pub per_page: Option<i64>,
}

#[derive(Debug, Serialize)]
pub struct Page {
    pub total: i64,
    pub items: Vec<AdminQuestion>,
}

#[derive(Debug)]
pub enum DbError {
    /// The named field is empty.
    Invalid(&'static str),
    /// Another question already has this text.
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

/// One page of questions, filtered by a search over question + answer and by source.
pub async fn list(pool: &PgPool, f: &ListFilter) -> Result<Page, DbError> {
    let per_page = f.per_page.unwrap_or(DEFAULT_PER_PAGE).clamp(1, MAX_PER_PAGE);
    let page = f.page.unwrap_or(1).max(1);
    let search = f.q.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(like_pattern);
    let source = f.source.as_deref().filter(|s| !s.is_empty());
    const WHERE: &str = "WHERE ($1::text IS NULL OR question ILIKE $1 OR answer ILIKE $1)
                           AND ($2::text IS NULL OR source = $2)";
    let total: i64 = sqlx::query_scalar(&format!("SELECT COUNT(*) FROM questions {WHERE}"))
        .bind(&search)
        .bind(source)
        .fetch_one(pool)
        .await?;
    let items = sqlx::query_as(&format!(
        "SELECT id, source, question, answer, updated_at FROM questions {WHERE}
         ORDER BY source NULLS LAST, question LIMIT $3 OFFSET $4"
    ))
    .bind(&search)
    .bind(source)
    .bind(per_page)
    .bind((page - 1).saturating_mul(per_page))
    .fetch_all(pool)
    .await?;
    Ok(Page { total, items })
}

pub async fn sources(pool: &PgPool) -> Result<Vec<String>, DbError> {
    Ok(sqlx::query_scalar(
        "SELECT DISTINCT source FROM questions WHERE source IS NOT NULL ORDER BY source",
    )
    .fetch_all(pool)
    .await?)
}

/// Adds a question; its id is the hash of its text, or of `text#2`, `text#3`, … when that id is
/// still held by a question whose text was since edited.
pub async fn create(pool: &PgPool, input: QuestionInput) -> Result<AdminQuestion, DbError> {
    let input = input.validated()?;
    let mut id = question_id(&input.question);
    for n in 2.. {
        let taken: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM questions WHERE id = $1)")
            .bind(&id)
            .fetch_one(pool)
            .await?;
        if !taken {
            break;
        }
        id = question_id(&format!("{}#{n}", input.question));
    }
    Ok(sqlx::query_as(
        "INSERT INTO questions (id, source, question, answer) VALUES ($1, $2, $3, $4)
         RETURNING id, source, question, answer, updated_at",
    )
    .bind(&id)
    .bind(&input.source)
    .bind(&input.question)
    .bind(&input.answer)
    .fetch_one(pool)
    .await?)
}

/// Changes a question's text, answer and source; its id stays the same.
pub async fn update(pool: &PgPool, id: &str, input: QuestionInput) -> Result<AdminQuestion, DbError> {
    let input = input.validated()?;
    sqlx::query_as(
        "UPDATE questions SET source = $2, question = $3, answer = $4, updated_at = now()
         WHERE id = $1 RETURNING id, source, question, answer, updated_at",
    )
    .bind(id)
    .bind(&input.source)
    .bind(&input.question)
    .bind(&input.answer)
    .fetch_optional(pool)
    .await?
    .ok_or(DbError::NotFound)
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

/// Up to `n` random questions, without answers.
pub async fn random_round(pool: &PgPool, n: i64) -> Result<Vec<PublicQuestion>, sqlx::Error> {
    sqlx::query_as("SELECT id, question FROM questions ORDER BY random() LIMIT $1")
        .bind(n)
        .fetch_all(pool)
        .await
}

pub async fn get_question(pool: &PgPool, id: &str) -> Result<Option<Question>, sqlx::Error> {
    sqlx::query_as("SELECT id, source, question, answer FROM questions WHERE id = $1")
        .bind(id)
        .fetch_optional(pool)
        .await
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

/// Inserts `questions` in one transaction if the table is empty; returns how many were inserted
/// (0 when the table already had rows — it is then left untouched).
pub async fn seed_if_empty(pool: &PgPool, questions: &[Question]) -> Result<u64, sqlx::Error> {
    let mut tx = pool.begin().await?;
    // keeps two servers starting at once from seeding twice
    sqlx::query("LOCK TABLE questions IN EXCLUSIVE MODE").execute(&mut *tx).await?;
    let existing: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM questions").fetch_one(&mut *tx).await?;
    if existing > 0 {
        return Ok(0);
    }
    let ids: Vec<&str> = questions.iter().map(|q| q.id.as_str()).collect();
    let sources: Vec<Option<&str>> = questions.iter().map(|q| q.source.as_deref()).collect();
    let texts: Vec<&str> = questions.iter().map(|q| q.question.as_str()).collect();
    let answers: Vec<&str> = questions.iter().map(|q| q.answer.as_str()).collect();
    let inserted = sqlx::query(
        "INSERT INTO questions (id, source, question, answer)
         SELECT * FROM UNNEST($1::text[], $2::text[], $3::text[], $4::text[])",
    )
    .bind(&ids)
    .bind(&sources)
    .bind(&texts)
    .bind(&answers)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    tx.commit().await?;
    Ok(inserted)
}

#[cfg(test)]
mod tests {
    use super::*;

    const TWO: &str = r#"{"id": "a1", "source": "s1", "question": "Q1?", "answer": "A1"}
{"question": "Q2?", "answer": "A2"}"#;

    #[sqlx::test]
    async fn seed_fills_an_empty_table(pool: PgPool) {
        let qs = crate::parse_questions(TWO).unwrap();
        assert_eq!(seed_if_empty(&pool, &qs).await.unwrap(), 2);
        assert_eq!(count(&pool).await.unwrap(), 2);
        let src: Option<String> = sqlx::query_scalar("SELECT source FROM questions WHERE id = 'a1'")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(src.as_deref(), Some("s1"));
    }

    #[sqlx::test]
    async fn seed_skips_a_non_empty_table(pool: PgPool) {
        sqlx::query("INSERT INTO questions (id, question, answer) VALUES ('x', 'X?', 'x')")
            .execute(&pool)
            .await
            .unwrap();
        let qs = crate::parse_questions(TWO).unwrap();
        assert_eq!(seed_if_empty(&pool, &qs).await.unwrap(), 0);
        assert_eq!(count(&pool).await.unwrap(), 1);
    }

    async fn seeded(pool: &PgPool, raw: &str) {
        seed_if_empty(pool, &crate::parse_questions(raw).unwrap()).await.unwrap();
    }

    #[sqlx::test]
    async fn round_has_at_most_n_questions_and_no_answers(pool: PgPool) {
        seeded(&pool, &format!("{TWO}\n{{\"question\": \"Q3?\", \"answer\": \"A3\"}}")).await;
        assert_eq!(random_round(&pool, 2).await.unwrap().len(), 2);
        let round = random_round(&pool, 40).await.unwrap();
        assert_eq!(round.len(), 3);
        let json = serde_json::to_string(&round).unwrap();
        assert!(!json.contains("answer") && !json.contains("A1"), "{json}");
    }

    #[sqlx::test]
    async fn get_question_finds_by_id_and_misses_deleted(pool: PgPool) {
        seeded(&pool, TWO).await;
        assert_eq!(get_question(&pool, "a1").await.unwrap().unwrap().answer, "A1");
        sqlx::query("DELETE FROM questions WHERE id = 'a1'").execute(&pool).await.unwrap();
        assert!(get_question(&pool, "a1").await.unwrap().is_none());
    }

    fn input(source: &str, question: &str, answer: &str) -> QuestionInput {
        QuestionInput { source: Some(source.into()), question: question.into(), answer: answer.into() }
    }

    fn filter(q: &str, source: &str, page: i64, per_page: i64) -> ListFilter {
        let opt = |s: &str| (!s.is_empty()).then(|| s.to_string());
        ListFilter { q: opt(q), source: opt(source), page: Some(page), per_page: Some(per_page) }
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
        seeded(&pool, &format!(r#"{{"id": "{taken}", "question": "Y?", "answer": "y"}}"#)).await;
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

    #[sqlx::test]
    async fn bundled_questions_seed(pool: PgPool) {
        if !crate::bundled_bank_present() {
            return;
        }
        let qs = crate::load_questions(crate::BUNDLED_QUESTIONS).unwrap();
        assert_eq!(seed_if_empty(&pool, &qs).await.unwrap() as usize, qs.len());
    }
}
