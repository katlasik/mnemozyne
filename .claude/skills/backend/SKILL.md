---
name: backend
description: Use when writing, changing, reviewing or testing Rust code in this repo (backend/src/*.rs, backend/Cargo.toml, backend/migrations/), including axum handlers, sqlx queries and migrations, whisper/Ollama/Piper integration, or when cargo test hangs with "PoolTimedOut" / "failed to connect to setup test database".
---

# Mnemozyne backend (Rust)

Axum 0.7 + tokio server, Postgres via sqlx 0.8, Whisper (whisper-rs, Metal) in-process, Ollama and Piper over HTTP. One binary crate in `backend/` (a member of the root Cargo workspace; run cargo from the repo root so `models/` and `frontend/dist` resolve): `main.rs` (router, game handlers, judge), `db.rs` (all SQL), `admin.rs` (admin CRUD routes), `services.rs` (the `SpeechToText`, `Judge`, `JobQueue` and `TextCache` traits, ADR 0005), `stt.rs` (Whisper, the local `SpeechToText`), `llm.rs` (Ollama or a hosted API, the local `Judge`), `jobs.rs` (the queued `SpeechToText` and `Judge`, the worker mode and the job messages, ADR 0004), `sqs.rs` (the SQS `JobQueue`, only with the `aws` feature), `cache.rs` (text cache keys and the in-memory `TextCache`, ADR 0008), `dynamo.rs` (the DynamoDB `TextCache`, only with the `aws` feature). Game code reaches Whisper and the LLM only through `state.stt` and `state.judge`. LLM prompts are text files in `backend/prompts/`, compiled in with `include_str!`; `{name}` slots are filled by `fill_prompt`. Never parse or rewrite natural-language text in code (see AGENTS.md): change the prompt.

## Verify a change — in this order

| Step | Command | Notes |
|---|---|---|
| 1. Compile | `cargo check --all-targets` | Fast; do this first. |
| 2. Lint | `cargo clippy --all-targets -- -D warnings` | The tree is clippy-clean; keep it that way. |
| 2b. Lint with AWS | `cargo clippy --all-targets --features aws -- -D warnings` | When you touched `jobs.rs`, `sqs.rs`, `cache.rs`, `dynamo.rs` or the queue or cache config: `sqs.rs` and `dynamo.rs` only compile with the feature. |
| 3. DB up? | `docker compose ps --status running -q db` | Non-empty output = running. Empty = container stopped. Error "Cannot connect to the Docker daemon" = Docker itself is off. |
| 4a. Tests (DB up) | `cargo test` | All tests. |
| 4b. Tests (DB down) | `cargo test -- --skip db::` | Pure-logic tests only. |

**`db::tests` need Postgres.** `#[sqlx::test]` connects to `DATABASE_URL` (set in `.cargo/config.toml`). With no database they do not fail fast: each one waits ~60 s and then panics with `PoolTimedOut`. So:
- If step 3 shows the DB is down, try `docker compose up -d --wait`. If Docker itself isn't running ("Cannot connect to the Docker daemon"), do not start Docker Desktop yourself. Run 4b and **report that the `db::` tests (every `#[sqlx::test]` in `db.rs`) were not run**, including any you just wrote, and why.

Run each command as its own Bash call. A shell hook rejects `;` chains and `$?`.
- Never claim "all tests pass" after 4b.

Use `--release` only to run the app (`cargo run --release` or `bacon`). Whisper is unusably slow in debug builds. Tests and checks use debug.

## Formatting: do NOT run `cargo fmt`

The code is hand-formatted to ~120 columns and there is no `rustfmt.toml`. `cargo fmt` would rewrite every file in `backend/src/` and bury your change in noise. Match the surrounding code:
- lines up to ~120 chars; keep a method chain on one line when it fits (`sqlx::query(...).bind(id).execute(pool).await?`)
- short struct literals and `if a { x } else { y }` stay on one line
- if you must format, format only your own lines by hand

## Conventions

**Errors.** Use `anyhow` for everything outside the HTTP layer. Don't add `thiserror`.
- Fallible non-handler code returns `anyhow::Result<T>`. Add context with `.context("...")` / `.with_context(|| format!(...))`, and use `bail!` for early errors. Don't use `Result<_, String>` or `.map_err(|e| e.to_string())`.
- `main` returns `anyhow::Result<()>`. Startup failures propagate with `?` and a context that says how to fix them (`"... — is it running? (docker compose up -d)"`). No `panic!`/`process::exit`.
- Log through `tracing` (`info!`, `warn!`, `error!`; ADR 0027), never `println!`/`eprintln!`. Log an anyhow error with `{e:#}` so the whole cause chain prints on one line.
- Never log what a player said (transcripts) at info level or above.
- Handlers return `Result<T, StatusCode>` (game routes) or `Result<T, DbError>` (admin routes; `DbError` implements `IntoResponse` in `admin.rs`).
- Log the cause with `tracing::error!` at the point where you map to a status, then return the status. Example: `internal_error` in `main.rs`, which logs and returns 500.
- External service down (Ollama, Piper) → `503 SERVICE_UNAVAILABLE`, never 500.
- Unique violations become `DbError::Duplicate` via `From<sqlx::Error>`. Rely on that instead of pre-checking.
- Lookup by id in admin code: `.fetch_optional(pool).await?.ok_or(DbError::NotFound)`. `NotFound` already maps to 404.

**sqlx.**
- Runtime-checked queries only: `sqlx::query` / `query_as` / `query_scalar` with `.bind(...)`. Do **not** use the `query!` / `query_as!` macros, because they need a live DB at compile time and the repo has no `.sqlx` offline data.
- All SQL lives in `db.rs`. Handlers call `db::*` functions.
- `LIKE` input must go through `like_pattern` (it escapes `%` and `_`).
- Schema change = new file `backend/migrations/<YYYYMMDDHHMMSS>_<name>.sql`. Never edit an existing migration: databases that already ran it won't rerun it. `sqlx::migrate!()` embeds migrations at compile time and there is no `build.rs`, so if a new migration isn't picked up, `touch backend/src/db.rs` and rebuild.

**Async and state.**
- Shared state is `Arc<AppState>`, extracted with `State(state): State<Arc<AppState>>`.
- CPU-heavy or blocking work (Whisper transcription) goes in `tokio::task::spawn_blocking`. `Transcriber` holds a `std::sync::Mutex`, so never hold it across an `.await`.
- **Axum 0.7 path syntax:** params are `:id` and the catch-all is `*rest`. `{id}` is 0.8 syntax. In 0.7 it compiles but is treated as a literal segment and never matches.
- Admin routes go in `admin::router()`. Game routes go in `main.rs`. Unknown `/api/*` paths must stay 404 (the catch-all route) and must not fall through to the SPA.

**Language.** Text players hear or see (prompts, TTS input, judge prompt) is Polish. Logs, errors, comments and test names are English.

**Config.** Every setting is a field of the tryphon `RawConfig` in `config.rs` (never `std::env::var` elsewhere), with `#[default(..)]` where it has one; cross-field checks go in `Config::from_raw`. When you add one, add a test and a row to the README's "Configuration (env vars)" table.

**Dependencies.** Ask before adding a crate. Prefer what's already in `backend/Cargo.toml` (`reqwest` with rustls, `serde_json`, `chrono`, `rand`).

## Tests

- Put tests in a `#[cfg(test)] mod tests` at the bottom of the same file.
- Name each test as a sentence about the behaviour: `update_keeps_id_and_bumps_updated_at`, `list_treats_percent_and_underscore_literally`.
- Pure logic → `#[test]`. Anything touching SQL → `#[sqlx::test]` with a `pool: PgPool` argument. Each test gets a fresh database with migrations applied, so no cleanup is needed.
- Routing behaviour (fallbacks, catch-alls) → build a stateless stand-in `Router` and call it with `tower::ServiceExt::oneshot` (see `spa_fallback_and_api_catch_all`). No server and no ports.
- Handlers that use `AppState` (all of `admin::router()` and the game handlers) can't easily be built in a test, because `AppState` needs a database pool and a JWT key. Keep those handlers to a thin call into `db::` and test the `db::` function with `#[sqlx::test]`; test code that uses the LLM or speech-to-text with a stand-in `Judge` or `SpeechToText` (see `CannedJudge` in `main.rs`).
- Don't call real Ollama, Piper or Whisper in tests. Test the pure parts around them (prompt building such as `whisper_prompt`, PCM decoding, parsing).
- Tests run with `backend/` as the working directory, not the repo root. Reach repo-root files through `CARGO_MANIFEST_DIR`, never a bare relative path.
- The database starts with no questions; a `#[sqlx::test]` that needs some inserts them itself (`create`, or a direct `INSERT` when the id matters).

## Common mistakes

| Mistake | Instead |
|---|---|
| `cargo test` with Docker off, then waiting minutes | Check step 3 first. If the DB is down, run with `--skip db::` and say so. |
| Running `cargo fmt` | Hand-match the style. Leave unrelated lines alone. |
| `sqlx::query!` macro | `sqlx::query(...).bind(...)` |
| Editing `backend/migrations/2026..._questions.sql` | Add a new migration file. |
| `.unwrap()` in a handler | Map to a `StatusCode` or `DbError` and log the cause. |
| Calling `transcribe` directly in an async handler | `spawn_blocking` |
| New env var without a README row | Add the row. |
| Route `"/x/{id}"` | `"/x/:id"` (axum 0.7) |
