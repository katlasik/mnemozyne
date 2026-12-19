mod admin;
mod db;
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
/// Asked of the model so the spoken explanation stays short (and well under MAX_TTS_CHARS).
const MAX_EXPLANATION_CHARS: usize = 300;
/// Limits for outgoing HTTP calls (LLM, Piper). Generous: a local Ollama may load its model on the first call.
const HTTP_CONNECT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);
const HTTP_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(120);
/// LLM prompts, kept in backend/prompts/ so they can be read and edited apart from the code.
/// Slots such as `{question}` are filled by `fill_prompt`.
const JUDGE_PROMPT: &str = include_str!("../prompts/judge.txt");
const FACT_PROMPT: &str = include_str!("../prompts/fact.txt");
const SPEAKABLE_PROMPT: &str = include_str!("../prompts/speakable.txt");
/// Spoken before the correct answer when the player's answer was too broad.
const TOO_GENERAL_PREFIX: &str = "Za mało konkretnie — ";
/// The repo's questions.jsonl, for tests: they run with backend/ as the working directory.
#[cfg(test)]
const BUNDLED_QUESTIONS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../questions.jsonl");

/// Whether the question bank is here. It is kept out of the repo, so CI and fresh clones don't have it: tests of
/// the bank itself return early there instead of failing.
#[cfg(test)]
fn bundled_bank_present() -> bool {
    let present = std::path::Path::new(BUNDLED_QUESTIONS).exists();
    if !present {
        eprintln!("skipped: no question bank at {BUNDLED_QUESTIONS} (it is kept out of the repo)");
    }
    present
}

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
    llm: Llm,
    piper_url: String,
    piper_voice: String,
    transcriber: Transcriber,
    /// Where /api/reports saves the reports (INBOX_DIR).
    inbox_dir: std::path::PathBuf,
}

/// The LLM that judges answers and prepares text for speech.
enum Llm {
    /// A local Ollama server (OLLAMA_URL, OLLAMA_MODEL): the default, keeps everything on the machine.
    Ollama { url: String, model: String },
    /// A hosted OpenAI-compatible chat completions API such as Groq (LLM_API_URL, LLM_API_KEY, LLM_API_MODEL),
    /// used instead of Ollama when LLM_API_URL is set. The model must support strict JSON-schema replies.
    Api { url: String, key: String, model: String, reasoning_effort: Option<String> },
}

impl Llm {
    fn from_env() -> anyhow::Result<Self> {
        let Some(url) = env::var("LLM_API_URL").ok().filter(|u| !u.is_empty()) else {
            return Ok(Llm::Ollama {
                url: env::var("OLLAMA_URL").unwrap_or_else(|_| "http://localhost:11434".into()),
                model: env::var("OLLAMA_MODEL").unwrap_or_else(|_| "qwen4".into()),
            });
        };
        let key = env::var("LLM_API_KEY").context("LLM_API_URL is set, so LLM_API_KEY must be too")?;
        let model = env::var("LLM_API_MODEL").context("LLM_API_URL is set, so LLM_API_MODEL must be too")?;
        // thinking models would reason before the JSON, which only adds latency; the switch is provider-specific
        let reasoning_effort = env::var("LLM_API_REASONING_EFFORT").ok().filter(|v| !v.is_empty());
        Ok(Llm::Api { url: url.trim_end_matches('/').into(), key, model, reasoning_effort })
    }

    fn model(&self) -> &str {
        match self {
            Llm::Ollama { model, .. } | Llm::Api { model, .. } => model,
        }
    }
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
    /// A sentence giving the correct answer, read aloud instead of `expected`. Absent when the answer was
    /// correct, empty, or the explanation could not be generated.
    #[serde(skip_serializing_if = "Option::is_none")]
    explanation: Option<String>,
}

/// Dev tool: the player flags their last answer as mishandled and says what went wrong.
#[derive(Deserialize)]
struct ReportRequest {
    question_id: String,
    /// What Whisper heard; absent when the answer never reached the judge.
    transcript: Option<String>,
    /// The verdict shown; absent when judging failed.
    correct: Option<bool>,
    explanation: Option<String>,
    note: String,
    /// The recording as sent to /api/answer: mono f32 at 16 kHz. Empty when there is none.
    #[serde(default)]
    audio: Vec<f32>,
}

#[derive(Serialize)]
struct AnswerResponse {
    transcript: String,
    #[serde(flatten)]
    verdict: JudgeResponse,
}

/// Replaces the password in a `scheme://user:password@host/...` URL so it can be printed.
fn redact_password(url: &str) -> String {
    let Some((scheme, rest)) = url.split_once("://") else { return url.into() };
    let Some((userinfo, host)) = rest.split_once('@') else { return url.into() };
    match userinfo.split_once(':') {
        Some((user, _)) => format!("{scheme}://{user}:***@{host}"),
        None => url.into(),
    }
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
        .with_context(|| {
            format!("cannot use the database at {} — is it running? (docker compose up -d)", redact_password(&db_url))
        })?;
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
    let piper_voice = env::var("PIPER_VOICE").unwrap_or_else(|_| "pl_PL-mc_speech-medium".into());
    ensure_piper(&piper_url, &piper_voice).await;

    let whisper_model = env::var("WHISPER_MODEL")
        .unwrap_or_else(|_| "models/ggml-large-v3-turbo-q5_0.bin".into());
    let transcriber = Transcriber::load(&whisper_model)?;
    if let Err(e) = transcriber.warm_up() {
        eprintln!("whisper warm-up failed: {e:#}");
    }

    let state = Arc::new(AppState {
        db,
        // hosted LLMs can stall; a hung request would leave the player's answer waiting forever
        http: reqwest::Client::builder()
            .connect_timeout(HTTP_CONNECT_TIMEOUT)
            .timeout(HTTP_TIMEOUT)
            .build()
            .context("cannot build the HTTP client")?,
        llm: Llm::from_env()?,
        piper_url,
        piper_voice,
        transcriber,
        inbox_dir: env::var("INBOX_DIR").unwrap_or_else(|_| "inbox".into()).into(),
    });

    let app = Router::new()
        .route("/api/questions", get(questions_handler))
        .route("/api/judge", post(judge_handler))
        .route("/api/answer/:id", post(answer_handler))
        .route("/api/tts", post(tts_handler))
        .route("/api/reports", post(report_handler))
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
        if let Err(e) = ask_judge(&warm, &probe, "cztery").await {
            eprintln!("LLM warm-up failed: {e:#}");
        }
    });

    println!(
        "Mnemozyne: {} questions in the database, whisper {whisper_model}, judge model {} — open http://{addr}",
        db::count(&state.db).await.unwrap_or(-1),
        state.llm.model()
    );
    axum::serve(listener, app).await.context("server failed")
}

/// Starts the Piper TTS server in the background unless one already answers at `url`.
/// It is left running on purpose: it outlives server restarts (e.g. under bacon), and the next
/// start finds and reuses it. Set PIPER_PYTHON to "" to never start it.
async fn ensure_piper(url: &str, voice: &str) {
    if reachable(url).await {
        return;
    }
    let python = env::var("PIPER_PYTHON").unwrap_or_else(|_| {
        format!("{}/.local/share/uv/tools/piper-tts/bin/python", env::var("HOME").unwrap_or_default())
    });
    if python.is_empty() || !std::path::Path::new(&python).exists() {
        eprintln!("Piper not running at {url} and {python:?} not found — the game will be silent");
        return;
    }
    let Some(port) = url_port(url) else {
        eprintln!("cannot read a port from PIPER_URL={url}; start Piper yourself");
        return;
    };
    let args = ["-m", "piper.http_server", "--data-dir", "models", "-m", voice, "--host", "127.0.0.1", "--port", port];
    if !spawn_logged("Piper", &python, &args, "piper.log") {
        return;
    }
    // the voice model takes a moment to load
    for _ in 0..40 {
        if reachable(url).await {
            println!("Piper started at {url} (voice {voice}, log in piper.log)");
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
    }
    eprintln!("Piper did not come up within 10 s — see piper.log; the game is silent until it does");
}

async fn reachable(url: &str) -> bool {
    reqwest::Client::new().get(url).timeout(std::time::Duration::from_millis(500)).send().await.is_ok()
}

fn url_port(url: &str) -> Option<&str> {
    url.rsplit(':').next().map(|p| p.trim_end_matches('/')).filter(|p| p.parse::<u16>().is_ok())
}

/// Spawns a detached helper process with stdout and stderr going to `log`; false (and logged) on failure.
fn spawn_logged(name: &str, program: &str, args: &[&str], log: &str) -> bool {
    let mut cmd = std::process::Command::new(program);
    cmd.args(args).stdin(std::process::Stdio::null());
    if let Ok(out) = std::fs::File::create(log) {
        if let Ok(err) = out.try_clone() {
            cmd.stdout(out).stderr(err);
        }
    }
    match cmd.spawn() {
        Ok(_) => true,
        Err(e) => {
            eprintln!("cannot start {name} ({program}): {e}");
            false
        }
    }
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
    format!("{} {}", q.question, q.answer)
}

/// Speech for `text` as WAV, synthesized by the local Piper server. 503 when Piper is not running
/// (the line is then not spoken). The LLM first rewrites the text into the
/// words to say (Piper spells "XX" letter by letter); without the LLM the text is spoken as it is.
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
    let text = speakable(&state, &req.text).await.unwrap_or_else(|e| {
        eprintln!("cannot prepare text for speech: {e:#}");
        req.text.clone()
    });
    // one line per spoken text, to tell a bad rewrite from bad pronunciation
    println!("[tts] {:?} -> {:?}", req.text, text);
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
    .await;
    match wav {
        Ok(wav) => Ok(([(header::CONTENT_TYPE, "audio/wav")], wav)),
        Err(e) => {
            // not running (or still loading) is expected; say only what else went wrong
            if !e.is_connect() {
                eprintln!("Piper failed: {e}");
            }
            Err(StatusCode::SERVICE_UNAVAILABLE)
        }
    }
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

    let (secs, rms) = (audio.len() as f32 / stt::SAMPLE_RATE as f32, stt::rms(&audio));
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
        "[{}] {} | heard: {:?} | expected: {} | {secs:.1} s, rms {rms:.3}",
        if verdict.correct { "ok" } else { "wrong" },
        q.question,
        transcript,
        q.answer
    );
    Ok(Json(AnswerResponse { transcript, verdict }))
}

/// Dev tool: saves a report about the last answer to the inbox as `<time>-<question id>.json`, with the
/// recording next to it as `.wav`. The question and reference answer come from the database.
async fn report_handler(
    State(state): State<Arc<AppState>>,
    Json(req): Json<ReportRequest>,
) -> Result<StatusCode, StatusCode> {
    if req.audio.len() > MAX_AUDIO_SECS * stt::SAMPLE_RATE {
        return Err(StatusCode::PAYLOAD_TOO_LARGE);
    }
    let q = find_question(&state, &req.question_id).await?;
    let now = chrono::Local::now();
    let stem = format!("{}-{}", now.format("%Y%m%d-%H%M%S"), q.id);
    let report = report_json(&q, &req, &stem, &now.to_rfc3339());
    let dir = state.inbox_dir.clone();
    tokio::task::spawn_blocking(move || save_report(&dir, &stem, &report, &req.audio))
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .map_err(|e| {
            eprintln!("cannot save report: {e:#}");
            StatusCode::INTERNAL_SERVER_ERROR
        })?;
    Ok(StatusCode::CREATED)
}

fn report_json(q: &Question, req: &ReportRequest, stem: &str, created_at: &str) -> serde_json::Value {
    let has_audio = !req.audio.is_empty();
    serde_json::json!({
        "created_at": created_at,
        "question_id": q.id,
        "question": q.question,
        "expected": q.answer,
        "transcript": req.transcript,
        "correct": req.correct,
        "explanation": req.explanation,
        "note": req.note.trim(),
        "audio": has_audio.then(|| format!("{stem}.wav")),
        "audio_secs": has_audio.then(|| req.audio.len() as f32 / stt::SAMPLE_RATE as f32),
        "audio_rms": has_audio.then(|| stt::rms(&req.audio)),
    })
}

fn save_report(dir: &std::path::Path, stem: &str, report: &serde_json::Value, audio: &[f32]) -> anyhow::Result<()> {
    std::fs::create_dir_all(dir).with_context(|| format!("cannot create {}", dir.display()))?;
    if !audio.is_empty() {
        let wav = dir.join(format!("{stem}.wav"));
        std::fs::write(&wav, stt::wav_f32(audio)).with_context(|| format!("cannot write {}", wav.display()))?;
    }
    let json = dir.join(format!("{stem}.json"));
    std::fs::write(&json, serde_json::to_string_pretty(report)? + "\n")
        .with_context(|| format!("cannot write {}", json.display()))?;
    println!("report saved: {}", json.display());
    Ok(())
}

/// The judge is the LLM only — if it is unreachable the answer cannot be judged (503).
async fn judge(state: &AppState, q: &Question, answer: &str) -> Result<JudgeResponse, StatusCode> {
    let grade = if answer.trim().is_empty() {
        Grade::Wrong
    } else {
        ask_judge(state, q, answer).await.map_err(|e| {
            eprintln!("LLM unavailable: {e:#}");
            StatusCode::SERVICE_UNAVAILABLE
        })?
    };
    // the verdict stands even if the explanation fails — the player still hears the correct answer
    let explanation = if grade == Grade::Correct || answer.trim().is_empty() {
        None
    } else {
        match explain_mistake(state, q).await {
            Ok(fact) => Some(explanation(&fact, grade)).filter(|t| !t.is_empty()),
            Err(e) => {
                eprintln!("explanation failed: {e:#}");
                None
            }
        }
    };
    Ok(JudgeResponse { correct: grade == Grade::Correct, expected: q.answer.clone(), explanation })
}

/// The judge's grade. "Too general" is a wrong answer that is a broader term containing the correct one
/// ("Europa" for "Polska"); the player is told so before the correct answer.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Grade {
    Correct,
    TooGeneral,
    Wrong,
}

const GRADES: [&str; 3] = ["correct", "too_general", "wrong"];

#[derive(Deserialize)]
struct Verdict {
    verdict: Grade,
}

#[derive(Deserialize)]
struct Sentence {
    sentence: String,
}

#[derive(Deserialize)]
struct Speakable {
    text: String,
}

async fn ask_judge(state: &AppState, q: &Question, answer: &str) -> anyhow::Result<Grade> {
    let schema = object_schema("verdict", serde_json::json!({ "type": "string", "enum": GRADES }));
    Ok(llm_json::<Verdict>(state, &judge_prompt(q, answer), schema).await?.verdict)
}

/// One sentence stating the correct answer.
async fn explain_mistake(state: &AppState, q: &Question) -> anyhow::Result<String> {
    Ok(llm_json::<Sentence>(state, &fact_prompt(q), string_schema("sentence")).await?.sentence)
}

fn explanation(fact: &str, grade: Grade) -> String {
    if grade == Grade::TooGeneral && !fact.is_empty() { format!("{TOO_GENERAL_PREFIX}{fact}") } else { fact.to_string() }
}

/// Text rewritten by the LLM into the words to say.
async fn speakable(state: &AppState, text: &str) -> anyhow::Result<String> {
    Ok(llm_json::<Speakable>(state, &speakable_prompt(text), string_schema("text")).await?.text)
}

/// One sentence stating the correct answer. The reference answer is authoritative: the model must not
/// "correct" it from its own knowledge (it once claimed elephant tusks are canines).
fn fact_prompt(q: &Question) -> String {
    let max_chars = MAX_EXPLANATION_CHARS.to_string();
    fill_prompt(FACT_PROMPT, &[("question", &q.question), ("answer", &q.answer), ("max_chars", &max_chars)])
}

fn judge_prompt(q: &Question, answer: &str) -> String {
    fill_prompt(JUDGE_PROMPT, &[("question", &q.question), ("answer", &q.answer), ("player_answer", answer)])
}

/// Rewrites text into the words a speech synthesizer should say (Roman numerals as words). Only for
/// speech: what is shown on screen keeps the original text.
fn speakable_prompt(text: &str) -> String {
    fill_prompt(SPEAKABLE_PROMPT, &[("text", text)])
}

/// Puts the values in a prompt template's `{name}` slots.
fn fill_prompt(template: &str, values: &[(&str, &str)]) -> String {
    values.iter().fold(template.to_string(), |prompt, (name, value)| prompt.replace(&format!("{{{name}}}"), value))
}

/// JSON schema of an object with one required field and nothing else (as strict JSON-schema modes require).
fn object_schema(field: &str, field_schema: serde_json::Value) -> serde_json::Value {
    serde_json::json!({
        "type": "object",
        "properties": { field: field_schema },
        "required": [field],
        "additionalProperties": false
    })
}

fn string_schema(field: &str) -> serde_json::Value {
    object_schema(field, serde_json::json!({ "type": "string" }))
}

/// One non-streaming chat turn whose reply the LLM constrains to `schema`, so the code reads fields
/// and never has to pick words out of free text.
async fn llm_json<T: serde::de::DeserializeOwned>(
    state: &AppState,
    prompt: &str,
    schema: serde_json::Value,
) -> anyhow::Result<T> {
    let messages = serde_json::json!([{ "role": "user", "content": prompt }]);
    let content = match &state.llm {
        Llm::Ollama { url, model } => {
            let body = serde_json::json!({
                "model": model,
                "messages": messages,
                "format": schema,
                // thinking models would reason before the JSON, which only adds latency here
                "think": false,
                "stream": false,
                "keep_alive": "30m",
                "options": { "temperature": 0 }
            });
            let resp = post_json(state, &format!("{url}/api/chat"), None, &body).await?;
            resp["message"]["content"].as_str().context("missing message content")?.to_string()
        }
        Llm::Api { url, key, model, reasoning_effort } => {
            let mut body = serde_json::json!({
                "model": model,
                "messages": messages,
                "response_format": {
                    "type": "json_schema",
                    "json_schema": { "name": "reply", "strict": true, "schema": schema }
                },
                "temperature": 0
            });
            if let Some(effort) = reasoning_effort {
                body["reasoning_effort"] = effort.as_str().into();
            }
            let resp = post_json(state, &format!("{url}/chat/completions"), Some(key.as_str()), &body).await?;
            resp["choices"][0]["message"]["content"].as_str().context("missing message content")?.to_string()
        }
    };
    serde_json::from_str(&content).with_context(|| format!("reply does not match the schema: {content}"))
}

/// POSTs `body` and returns the JSON reply; an error status carries the response body, which says what was wrong.
async fn post_json(
    state: &AppState,
    url: &str,
    key: Option<&str>,
    body: &serde_json::Value,
) -> anyhow::Result<serde_json::Value> {
    let mut req = state.http.post(url).json(body);
    if let Some(key) = key {
        req = req.bearer_auth(key);
    }
    let resp = req.send().await.with_context(|| format!("cannot reach {url}"))?;
    let status = resp.status();
    if !status.is_success() {
        bail!("{url} returned {status}: {}", resp.text().await.unwrap_or_default());
    }
    resp.json().await.context("invalid LLM response")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts_database_password() {
        assert_eq!(redact_password("postgres://u:secret@db:5432/m?sslmode=require"), "postgres://u:***@db:5432/m?sslmode=require");
        assert_eq!(redact_password("postgres://u@db/m"), "postgres://u@db/m");
        assert_eq!(redact_password("not a url"), "not a url");
    }

    fn tour_de_ski() -> Question {
        Question {
            id: String::new(),
            source: None,
            question: "Tour de Ski to turniej w której dyscyplinie?".into(),
            answer: "w biegach narciarskich".into(),
        }
    }

    #[test]
    fn fact_prompt_ends_with_question_and_answer_and_omits_players_answer() {
        let p = fact_prompt(&tour_de_ski());
        assert!(p.ends_with(
            "<question>Tour de Ski to turniej w której dyscyplinie?</question>\n\
             <correct_answer>w biegach narciarskich</correct_answer>\n"
        ));
        assert!(p.contains(&format!("najwyżej {MAX_EXPLANATION_CHARS} znaków")));
        assert!(!p.contains("<player_answer>"));
    }

    #[test]
    fn prompts_have_every_slot_filled() {
        let q = tour_de_ski();
        for p in [fact_prompt(&q), judge_prompt(&q, "narciarstwo"), speakable_prompt("w XX wieku")] {
            for slot in ["{question}", "{answer}", "{player_answer}", "{max_chars}", "{text}"] {
                assert!(!p.contains(slot), "{slot} left in: {p}");
            }
        }
    }

    #[test]
    fn report_json_takes_question_from_the_database_and_names_the_wav() {
        let req = ReportRequest {
            question_id: "ignored".into(),
            transcript: Some("dzień dobry".into()),
            correct: Some(false),
            explanation: None,
            note: "  powiedziałem żeromski \n".into(),
            audio: vec![0.5; stt::SAMPLE_RATE],
        };
        let r = report_json(&tour_de_ski(), &req, "20261214-170000-abc", "2026-12-14T17:00:00+01:00");
        assert_eq!(r["question"], "Tour de Ski to turniej w której dyscyplinie?");
        assert_eq!(r["expected"], "w biegach narciarskich");
        assert_eq!(r["transcript"], "dzień dobry");
        assert_eq!(r["correct"], false);
        assert_eq!(r["note"], "powiedziałem żeromski");
        assert_eq!(r["audio"], "20261214-170000-abc.wav");
        assert_eq!(r["audio_secs"], 1.0);
    }

    #[test]
    fn report_json_without_audio_has_no_wav() {
        let req = ReportRequest {
            question_id: String::new(),
            transcript: None,
            correct: None,
            explanation: None,
            note: "serwer nie odpowiedział".into(),
            audio: Vec::new(),
        };
        let r = report_json(&tour_de_ski(), &req, "stem", "now");
        assert!(r["audio"].is_null());
        assert!(r["correct"].is_null());
    }

    #[test]
    fn explanation_prefixes_only_too_general_answers() {
        let fact = "Kraków leży w Polsce.";
        assert_eq!(explanation(fact, Grade::Wrong), fact);
        assert_eq!(explanation(fact, Grade::TooGeneral), "Za mało konkretnie — Kraków leży w Polsce.");
        assert_eq!(explanation("", Grade::TooGeneral), "");
    }

    #[test]
    fn judge_prompt_names_every_grade_and_contains_the_players_answer() {
        let p = judge_prompt(&tour_de_ski(), "biegi narciarskie");
        assert!(p.contains("liczba mnoga zamiast pojedynczej"));
        assert!(p.ends_with("<player_answer>biegi narciarskie</player_answer>\n"));
        for grade in GRADES {
            assert!(p.contains(&format!(r#"{{"verdict": "{grade}"}}"#)), "{grade}");
        }
    }

    #[test]
    fn speakable_prompt_ends_with_the_text_unchanged() {
        assert!(speakable_prompt("Kto rządził w XVI wieku?").ends_with("<input>Kto rządził w XVI wieku?</input>\n"));
    }

    #[test]
    fn url_port_reads_the_port_and_rejects_urls_without_one() {
        assert_eq!(url_port("http://127.0.0.1:5006"), Some("5006"));
        assert_eq!(url_port("http://127.0.0.1:5006/"), Some("5006"));
        assert_eq!(url_port("http://localhost"), None);
    }

    #[test]
    fn schemas_require_their_single_field_and_forbid_others() {
        let schema = string_schema("sentence");
        assert_eq!(schema["properties"]["sentence"]["type"], "string");
        assert_eq!(schema["required"], serde_json::json!(["sentence"]));
        assert_eq!(schema["additionalProperties"], false);
    }

    #[test]
    fn replies_matching_the_schemas_deserialize() {
        let grade = |v: &str| serde_json::from_str::<Verdict>(&format!(r#"{{"verdict": "{v}"}}"#)).unwrap().verdict;
        assert_eq!(GRADES.map(grade), [Grade::Correct, Grade::TooGeneral, Grade::Wrong]);
        let fact: Sentence = serde_json::from_str(r#"{"sentence": "Stolicą Australii jest Canberra."}"#).unwrap();
        assert_eq!(fact.sentence, "Stolicą Australii jest Canberra.");
    }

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
        let raw = r#"{"question": "Ile to dwa plus dwa?", "answer": "cztery"}
{"question": "Stolica Polski?", "answer": "Warszawa"}"#;
        for q in &parse_questions(raw).unwrap() {
            let prompt = whisper_prompt(q);
            assert!(prompt.starts_with(&q.question), "{prompt}");
            assert!(prompt.ends_with(&q.answer), "{prompt}");
        }
    }

    #[test]
    fn bundled_questions_load() {
        if !crate::bundled_bank_present() {
            return;
        }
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
        if !crate::bundled_bank_present() {
            return;
        }
        let raw = std::fs::read_to_string(crate::BUNDLED_QUESTIONS).unwrap();
        let first: serde_json::Value = serde_json::from_str(raw.lines().next().unwrap()).unwrap();
        assert_eq!(first["id"], question_id(first["question"].as_str().unwrap()));
    }
}
