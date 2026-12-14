mod admin;
mod db;
mod polish;
mod stt;

use std::{env, sync::Arc};

use anyhow::{bail, Context};
use axum::{
    body::Bytes,
    extract::{Path, State},
    http::{header, StatusCode},
    response::IntoResponse,
    routing::{any, get, post},
    Json, Router,
};
use serde::{Deserialize, Serialize};
use tower_http::{
    services::{ServeDir, ServeFile},
    set_header::SetResponseHeader,
};

use stt::Transcriber;

const ROUND_SIZE: usize = 40;
/// Matches docker-compose.yml.
const DEFAULT_DATABASE_URL: &str = "postgres://mnemozyne:mnemozyne@localhost:5432/mnemozyne";
/// Longest recording accepted by /api/answer, in seconds.
const MAX_AUDIO_SECS: usize = 15;
/// Longest text accepted by /api/tts, in characters.
const MAX_TTS_CHARS: usize = 1000;
/// The repo's questions.jsonl, for tests: they run with backend/ as the working directory.
#[cfg(test)]
const BUNDLED_QUESTIONS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../questions.jsonl");

#[derive(Clone, Deserialize, sqlx::FromRow)]
struct Question {
    /// Stable id stored in the file — initially the hash of the question text (see `question_id`),
    /// kept as is when the text is later edited. Derived from the text when a line has none.
    #[serde(default)]
    id: String,
    #[serde(default)]
    source: Option<String>,
    question: String,
    answer: String,
}

/// Stable id for a question: 64-bit FNV-1a of the trimmed text, as hex.
/// (std's DefaultHasher is not guaranteed stable across Rust versions.)
fn question_id(text: &str) -> String {
    format!("{:016x}", fnv1a(text.trim().as_bytes()))
}

fn fnv1a(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

/// Directory holding the built frontend (`npm run build` in frontend/).
const DEFAULT_STATIC_DIR: &str = "frontend/dist";

/// Serves the built single-page app. Unknown paths get index.html so client-side routes such as
/// /admin work on reload. Vite puts a content hash in asset file names, so a rebuilt frontend is
/// picked up on the next page load without restarting the server.
fn frontend(dir: &str) -> SetResponseHeader<ServeDir<ServeFile>, header::HeaderValue> {
    let index = std::path::Path::new(dir).join("index.html");
    if !index.exists() {
        eprintln!(
            "{} not found — build the frontend: (cd frontend && npm install && npm run build)",
            index.display()
        );
    }
    // no-cache: the browser revalidates (cheap 304s) instead of keeping a stale index.html
    SetResponseHeader::overriding(
        ServeDir::new(dir).fallback(ServeFile::new(index)),
        header::CACHE_CONTROL,
        header::HeaderValue::from_static("no-cache"),
    )
}

/// Reads JSON Lines: one `{ "id", "question", "answer", ... }` object per line; blank lines are
/// skipped. A line without an `id` gets one derived from its question text.
fn load_questions(path: &str) -> anyhow::Result<Vec<Question>> {
    let raw = std::fs::read_to_string(path).with_context(|| format!("cannot read {path}"))?;
    parse_questions(&raw).with_context(|| format!("invalid {path}"))
}

fn parse_questions(raw: &str) -> anyhow::Result<Vec<Question>> {
    let mut seen = std::collections::HashMap::new();
    let mut questions = Vec::new();
    for (i, line) in raw.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let mut q: Question = serde_json::from_str(line).with_context(|| format!("invalid line {}", i + 1))?;
        if q.id.trim().is_empty() {
            q.id = question_id(&q.question);
        }
        if let Some(prev) = seen.insert(q.id.clone(), i + 1) {
            bail!("line {} has the same id as line {prev}", i + 1);
        }
        questions.push(q);
    }
    Ok(questions)
}

struct AppState {
    db: sqlx::PgPool,
    http: reqwest::Client,
    ollama_url: String,
    ollama_model: String,
    piper_url: String,
    piper_voice: String,
    transcriber: Transcriber,
}

#[derive(Deserialize)]
struct TtsRequest {
    text: String,
}

#[derive(Serialize, sqlx::FromRow)]
struct PublicQuestion {
    id: String,
    question: String,
}

#[derive(Deserialize)]
struct JudgeRequest {
    id: String,
    answer: String,
}

#[derive(Serialize)]
struct JudgeResponse {
    correct: bool,
    expected: String,
}

#[derive(Serialize)]
struct AnswerResponse {
    transcript: String,
    #[serde(flatten)]
    verdict: JudgeResponse,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    // bind first so a busy port fails fast, before the models are loaded
    let addr = env::var("BIND").unwrap_or_else(|_| "127.0.0.1:3000".into());
    let listener = tokio::net::TcpListener::bind(&addr).await.with_context(|| {
        format!("cannot listen on {addr} — is another Mnemozyne already running? (set BIND to use another port)")
    })?;

    let db_url = env::var("DATABASE_URL").unwrap_or_else(|_| DEFAULT_DATABASE_URL.into());
    let db = db::connect(&db_url)
        .await
        .with_context(|| format!("cannot use the database at {db_url} — is it running? (docker compose up -d)"))?;
    if env::var("APP_ENV").is_ok_and(|v| v == "dev") {
        let path = env::var("QUESTIONS_FILE").unwrap_or_else(|_| "questions.jsonl".into());
        let seeded = db::seed_if_empty(&db, &load_questions(&path)?)
            .await
            .with_context(|| format!("seeding from {path} failed"))?;
        if seeded > 0 {
            println!("seeded {seeded} questions from {path}");
        }
    }

    let piper_url = env::var("PIPER_URL").unwrap_or_else(|_| "http://127.0.0.1:5005".into());
    let piper_voice = env::var("PIPER_VOICE").unwrap_or_else(|_| "pl_PL-gosia-medium".into());
    ensure_piper(&piper_url, &piper_voice).await;

    let whisper_model = env::var("WHISPER_MODEL")
        .unwrap_or_else(|_| "models/ggml-large-v3-turbo-q5_0.bin".into());
    let transcriber = Transcriber::load(&whisper_model)?;
    if let Err(e) = transcriber.warm_up() {
        eprintln!("whisper warm-up failed: {e:#}");
    }

    let state = Arc::new(AppState {
        db,
        http: reqwest::Client::new(),
        ollama_url: env::var("OLLAMA_URL").unwrap_or_else(|_| "http://localhost:11434".into()),
        ollama_model: env::var("OLLAMA_MODEL").unwrap_or_else(|_| "qwen2.5:7b".into()),
        piper_url,
        piper_voice,
        transcriber,
    });

    let app = Router::new()
        .route("/api/questions", get(questions_handler))
        .route("/api/judge", post(judge_handler))
        .route("/api/answer/:id", post(answer_handler))
        .route("/api/tts", post(tts_handler))
        .merge(admin::router())
        // an unknown API path is a 404, not the app's index.html
        .route("/api/*rest", any(|| async { StatusCode::NOT_FOUND }))
        .fallback_service(frontend(
            &env::var("STATIC_DIR").unwrap_or_else(|_| DEFAULT_STATIC_DIR.into()),
        ))
        .with_state(state.clone());

    // load the judge model into memory now rather than on the first answer
    let warm = state.clone();
    tokio::spawn(async move {
        let probe = Question { id: String::new(), source: None, question: "Ile to dwa plus dwa?".into(), answer: "cztery".into() };
        if let Err(e) = ask_ollama(&warm, &probe, "cztery").await {
            eprintln!("ollama warm-up failed: {e:#}");
        }
    });

    println!(
        "Mnemozyne: {} questions in the database, whisper {whisper_model}, judge model {} — open http://{addr}",
        db::count(&state.db).await.unwrap_or(-1),
        state.ollama_model
    );
    axum::serve(listener, app).await.context("server failed")
}

/// Starts the Piper TTS server in the background unless one already answers at `url`.
/// It is left running on purpose: it outlives server restarts (e.g. under bacon), and the next
/// start finds and reuses it. Set PIPER_PYTHON to "" to never start it.
async fn ensure_piper(url: &str, voice: &str) {
    let reachable = |url: String| async move {
        reqwest::Client::new()
            .get(&url)
            .timeout(std::time::Duration::from_millis(500))
            .send()
            .await
            .is_ok()
    };
    if reachable(url.to_string()).await {
        return;
    }
    let python = env::var("PIPER_PYTHON").unwrap_or_else(|_| {
        format!("{}/.local/share/uv/tools/piper-tts/bin/python", env::var("HOME").unwrap_or_default())
    });
    if python.is_empty() || !std::path::Path::new(&python).exists() {
        eprintln!("Piper not running at {url} and {python:?} not found — using the browser voice");
        return;
    }
    let Some(port) = url.rsplit(':').next().map(|p| p.trim_end_matches('/')).filter(|p| p.parse::<u16>().is_ok()) else {
        eprintln!("cannot read a port from PIPER_URL={url}; start Piper yourself");
        return;
    };
    let log = std::fs::File::create("piper.log");
    let mut cmd = std::process::Command::new(&python);
    cmd.args(["-m", "piper.http_server", "--data-dir", "models", "-m", voice])
        .args(["--host", "127.0.0.1", "--port", port])
        .stdin(std::process::Stdio::null());
    if let Ok(log) = log {
        if let Ok(err) = log.try_clone() {
            cmd.stdout(log).stderr(err);
        }
    }
    if let Err(e) = cmd.spawn() {
        eprintln!("cannot start Piper ({python}): {e}");
        return;
    }
    // the voice model takes a moment to load
    for _ in 0..40 {
        if reachable(url.to_string()).await {
            println!("Piper started at {url} (voice {voice}, log in piper.log)");
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
    }
    eprintln!("Piper did not come up within 10 s — see piper.log; using the browser voice until it does");
}

fn internal_error(e: sqlx::Error) -> StatusCode {
    eprintln!("database error: {e}");
    StatusCode::INTERNAL_SERVER_ERROR
}

async fn questions_handler(
    State(state): State<Arc<AppState>>,
) -> Result<Json<Vec<PublicQuestion>>, StatusCode> {
    Ok(Json(db::random_round(&state.db, ROUND_SIZE as i64).await.map_err(internal_error)?))
}

/// 404 when the question is gone (e.g. deleted in the admin panel mid-round).
async fn find_question(state: &AppState, id: &str) -> Result<Question, StatusCode> {
    db::get_question(&state.db, id).await.map_err(internal_error)?.ok_or(StatusCode::NOT_FOUND)
}

/// Whisper's initial prompt: the question and the reference answer last. Whisper strongly
/// prefers spellings it has just "seen", which is what fixes misheard country/person names.
/// whisper.cpp truncates long prompts from the front, so the answer at the end is never cut off.
fn whisper_prompt(q: &Question) -> String {
    let answer = q.answer.split('(').next().unwrap_or("").trim().trim_end_matches('.');
    format!("{} {}.", q.question, answer)
}

/// Speech for `text` as WAV, synthesized by the local Piper server. 503 when Piper is not running
/// (the browser then falls back to its built-in voice).
async fn tts_handler(
    State(state): State<Arc<AppState>>,
    Json(req): Json<TtsRequest>,
) -> Result<impl IntoResponse, StatusCode> {
    if req.text.trim().is_empty() {
        return Err(StatusCode::BAD_REQUEST);
    }
    if req.text.chars().count() > MAX_TTS_CHARS {
        return Err(StatusCode::PAYLOAD_TOO_LARGE);
    }
    let text = polish::expand_roman_numerals(&req.text);
    let body = serde_json::json!({ "text": text, "voice": state.piper_voice });
    let wav = async {
        state
            .http
            .post(format!("{}/synthesize", state.piper_url))
            .json(&body)
            .send()
            .await?
            .error_for_status()?
            .bytes()
            .await
    }
    .await
    .map_err(|e| {
        eprintln!("piper unavailable: {e}");
        StatusCode::SERVICE_UNAVAILABLE
    })?;
    Ok(([(header::CONTENT_TYPE, "audio/wav")], wav))
}

/// Text answer — handy for testing the judge without a microphone.
async fn judge_handler(
    State(state): State<Arc<AppState>>,
    Json(req): Json<JudgeRequest>,
) -> Result<Json<JudgeResponse>, StatusCode> {
    let q = find_question(&state, &req.id).await?;
    Ok(Json(judge(&state, &q, &req.answer).await?))
}

/// Spoken answer: body is mono f32 little-endian PCM at 16 kHz.
async fn answer_handler(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    body: Bytes,
) -> Result<Json<AnswerResponse>, StatusCode> {
    let q = find_question(&state, &id).await?;
    let audio = stt::decode_f32le(&body);
    if audio.len() > MAX_AUDIO_SECS * stt::SAMPLE_RATE {
        return Err(StatusCode::PAYLOAD_TOO_LARGE);
    }

    let st = state.clone();
    let hint = whisper_prompt(&q);
    let transcript = tokio::task::spawn_blocking(move || st.transcriber.transcribe(&audio, &hint))
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .map_err(|e| {
            eprintln!("transcription failed: {e:#}");
            StatusCode::INTERNAL_SERVER_ERROR
        })?;

    let verdict = judge(&state, &q, &transcript).await?;
    // one line per answer, to spot transcription errors
    println!(
        "[{}] {} | heard: {:?} | expected: {}",
        if verdict.correct { "ok" } else { "wrong" },
        q.question,
        transcript,
        q.answer
    );
    Ok(Json(AnswerResponse { transcript, verdict }))
}

/// The judge is the LLM only — if Ollama is unreachable the answer cannot be judged (503).
async fn judge(state: &AppState, q: &Question, answer: &str) -> Result<JudgeResponse, StatusCode> {
    let correct = if answer.trim().is_empty() {
        false
    } else {
        ask_ollama(state, q, answer).await.map_err(|e| {
            eprintln!("ollama unavailable: {e:#}");
            StatusCode::SERVICE_UNAVAILABLE
        })?
    };
    Ok(JudgeResponse { correct, expected: q.answer.clone() })
}

async fn ask_ollama(state: &AppState, q: &Question, answer: &str) -> anyhow::Result<bool> {
    let prompt = format!(
        "Jesteś sędzią w teleturnieju. Oceń, czy odpowiedź gracza jest merytorycznie poprawna.\n\
         Odpowiedź gracza pochodzi z rozpoznawania mowy, więc ignoruj literówki, brak polskich znaków \
         i drobne przekręcenia słów. Odpowiedź może być sformułowana inaczej niż wzorcowa — liczy się sens.\n\
         Jeśli pytanie wymienia opcje do wyboru (np. „A czy B?”), gracz może wskazać opcję przez jej \
         kolejność w pytaniu, np. „pierwsza”, „ta druga opcja”, „ostatnia”. Ustal wtedy, którą opcję \
         wskazał, licząc od początku pytania, i oceń tę opcję.\n\n\
         Pytanie: {}\nPoprawna odpowiedź: {}\nOdpowiedź gracza: {}\n\n\
         Odpowiedz jednym słowem: TAK jeśli poprawna, NIE jeśli niepoprawna. Odpowiadaj jak najkrócej.",
        q.question, q.answer, answer
    );

    let body = serde_json::json!({
        "model": state.ollama_model,
        "messages": [{ "role": "user", "content": prompt }],
        "stream": false,
        "keep_alive": "30m",
        "options": { "temperature": 0 }
    });

    let resp: serde_json::Value = state
        .http
        .post(format!("{}/api/chat", state.ollama_url))
        .json(&body)
        .send()
        .await
        .context("cannot reach ollama")?
        .error_for_status()?
        .json()
        .await
        .context("invalid ollama response")?;

    let text = resp["message"]["content"]
        .as_str()
        .context("missing message content")?
        .trim()
        .to_uppercase();
    Ok(text.starts_with("TAK"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn spa_fallback_and_api_catch_all() {
        use tower::ServiceExt;
        let dir = std::env::temp_dir().join(format!("mnemozyne-spa-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("index.html"), "<div id=root>").unwrap();
        // same shape as main(): specific API routes, the /api catch-all, then the SPA
        let app: Router = Router::new()
            .route("/api/questions", get(|| async { "q" }))
            .route("/api/answer/:id", post(|| async { "a" }))
            .route("/api/*rest", any(|| async { StatusCode::NOT_FOUND }))
            .fallback_service(frontend(dir.to_str().unwrap()));
        let get = |uri: &str| {
            let req = axum::http::Request::get(uri).body(axum::body::Body::empty()).unwrap();
            app.clone().oneshot(req)
        };
        assert_eq!(get("/api/questions").await.unwrap().status(), StatusCode::OK);
        assert_eq!(get("/api/nope").await.unwrap().status(), StatusCode::NOT_FOUND);
        let admin = get("/admin").await.unwrap();
        assert_eq!(admin.status(), StatusCode::OK);
        assert_eq!(admin.headers()[header::CACHE_CONTROL], "no-cache");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn question_id_is_stable_and_ignores_surrounding_whitespace() {
        assert_eq!(question_id(""), "cbf29ce484222325");
        assert_eq!(question_id("  Ile to dwa plus dwa? "), question_id("Ile to dwa plus dwa?"));
        assert_ne!(question_id("a"), question_id("b"));
    }

    #[test]
    fn whisper_prompt_ends_with_the_answer() {
        let bank = load_questions(crate::BUNDLED_QUESTIONS).unwrap();
        for q in bank.iter().take(50) {
            let prompt = whisper_prompt(q);
            let answer = q.answer.split('(').next().unwrap().trim().trim_end_matches('.');
            assert!(prompt.starts_with(&q.question), "{prompt}");
            assert!(prompt.ends_with(&format!("{answer}.")), "{prompt}");
        }
    }

    #[test]
    fn bundled_questions_load() {
        assert!(!load_questions(crate::BUNDLED_QUESTIONS).unwrap().is_empty());
    }

    #[test]
    fn stored_id_is_kept_and_missing_id_is_derived() {
        let raw = r#"{"id": "custom", "question": "Edited text?", "answer": "a"}
{"question": "Ile to dwa plus dwa?", "answer": "cztery"}"#;
        let qs = parse_questions(raw).unwrap();
        assert_eq!(qs[0].id, "custom");
        assert_eq!(qs[1].id, question_id("Ile to dwa plus dwa?"));
    }

    #[test]
    fn duplicate_ids_are_rejected() {
        let raw = r#"{"id": "x", "question": "A?", "answer": "a"}
{"id": "x", "question": "B?", "answer": "b"}"#;
        let err = parse_questions(raw).err().expect("duplicate ids must be rejected");
        assert!(err.to_string().contains("line 2"), "{err:#}");
    }

    #[test]
    fn bundled_ids_match_the_question_hash() {
        // true right after ids were added; an edited question may legitimately diverge later
        let raw = std::fs::read_to_string(crate::BUNDLED_QUESTIONS).unwrap();
        let first: serde_json::Value = serde_json::from_str(raw.lines().next().unwrap()).unwrap();
        assert_eq!(first["id"], question_id(first["question"].as_str().unwrap()));
    }
}
