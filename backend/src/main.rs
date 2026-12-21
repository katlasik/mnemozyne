mod admin;
mod cloud;
mod config;
mod db;
mod inbox;
mod llm;
mod queue;
#[cfg(feature = "aws")]
mod sqs;
mod stt;
mod text_cache;
mod warm_up;
mod worker;

use std::sync::Arc;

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

use config::{Config, Env};
use inbox::DirInbox;
use llm::{HttpLlm, Judge};
use queue::{QueuedJudge, QueuedWhisper};
use stt::{LocalWhisper, SpeechToText, Transcriber};
use text_cache::{InMemoryCache, TextCache};
use warm_up::WarmUp;

const ROUND_SIZE: usize = 40;
/// Longest recording accepted by /api/answer, in seconds.
const MAX_AUDIO_SECS: usize = 15;
/// Longest text accepted by /api/tts, in characters.
const MAX_TTS_CHARS: usize = 1000;
/// Asked of the model so the spoken explanation stays short (and well under MAX_TTS_CHARS).
const MAX_EXPLANATION_CHARS: usize = 300;
/// Limits for outgoing HTTP calls (LLM, Piper). Generous: a local Ollama may load its model on the first call.
const HTTP_CONNECT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);
const HTTP_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(120);
/// How long the app waits for a worker's reply; covers a worker scaling up from zero (~1–2 min, ADR 0004).
const QUEUE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(180);
/// How long /api/warm-up waits for the workers before answering "still starting"; under API Gateway's 30 s limit.
const WARM_UP_WAIT: std::time::Duration = std::time::Duration::from_secs(20);
/// LLM prompts, kept in backend/prompts/ so they can be read and edited apart from the code.
/// Slots such as `{question}` are filled by `fill_prompt`.
const JUDGE_PROMPT: &str = include_str!("../prompts/judge.txt");
const FACT_PROMPT: &str = include_str!("../prompts/fact.txt");
const SPEAKABLE_PROMPT: &str = include_str!("../prompts/speakable.txt");
/// Spoken before the correct answer when the player's answer was too broad.
const TOO_GENERAL_PREFIX: &str = "Za mało konkretnie — ";
/// Ten made-up questions in the `questions.jsonl` format, for tests: the real bank is kept out of the repo.
#[cfg(test)]
const SAMPLE_QUESTIONS: &str = r#"{"question": "Ile to dwa plus dwa?", "answer": "cztery"}
{"question": "Jaka jest stolica Polski?", "answer": "Warszawa"}
{"question": "Ile nóg ma pająk?", "answer": "osiem"}
{"question": "Jakiego koloru jest niebo w pogodny dzień?", "answer": "niebieskiego"}
{"question": "Który ocean jest największy?", "answer": "Spokojny"}
{"source": "Przyroda", "question": "Jaki gaz wydychają ludzie?", "answer": "dwutlenek węgla"}
{"source": "Przyroda", "question": "Jak nazywa się najbliższa Ziemi gwiazda?", "answer": "Słońce"}
{"source": "Historia", "question": "W którym roku zaczęła się druga wojna światowa?", "answer": "1939"}
{"source": "Literatura", "question": "Kto napisał Pana Tadeusza?", "answer": "Adam Mickiewicz"}
{"source": "Geografia", "question": "Jaka rzeka przepływa przez Kraków?", "answer": "Wisła"}"#;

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
    judge: Arc<dyn Judge>,
    piper_url: String,
    piper_voice: String,
    stt: Arc<dyn SpeechToText>,
    /// Spoken text and correct-answer sentences generated before (ADR 0015).
    text_cache: Arc<dyn TextCache>,
    /// Where /api/reports saves the reports (INBOX_DIR); `None` doesn't serve the route.
    inbox: Option<DirInbox>,
    warm_up: WarmUp,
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

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let config = Config::load()?;

    let mut args = std::env::args().skip(1);
    if args.next().as_deref() == Some("worker") {
        let kind = args.next().unwrap_or_default();
        return worker::start(&kind, config).await;
    }

    // bind first so a busy port fails fast, before the models are loaded
    let addr = &config.bind;
    let listener = tokio::net::TcpListener::bind(addr).await.with_context(|| {
        format!("cannot listen on {addr} — is another Mnemozyne already running? (set BIND to use another port)")
    })?;

    let db = db::connect(&config.database_url)
        .await
        .context("cannot use the database — is it running? (docker compose up -d)")?;
    if config.app_env == Env::Dev {
        let path = &config.questions_file;
        let seeded = db::seed_if_empty(&db, &load_questions(path)?)
            .await
            .with_context(|| format!("seeding from {path} failed"))?;
        if seeded > 0 {
            println!("seeded {seeded} questions from {path}");
        }
    }

    ensure_piper(&config.piper_url, &config.piper_voice, &config.piper_python).await;

    // hosted LLMs can stall; a hung request would leave the player's answer waiting forever
    let http = reqwest::Client::builder()
        .connect_timeout(HTTP_CONNECT_TIMEOUT)
        .timeout(HTTP_TIMEOUT)
        .build()
        .context("cannot build the HTTP client")?;
    let whisper_model = &config.whisper_model;
    let queued = config.queues.is_some();
    let (stt, judge): (Arc<dyn SpeechToText>, Arc<dyn Judge>) = match config.queues {
        // Whisper and the judge run on workers (ADR 0004); they start when a game sends its warm-up
        Some(urls) => {
            let queue = cloud::job_queue(urls).await?;
            let judge = QueuedJudge::new(queue.clone(), QUEUE_TIMEOUT, config.llm.model().to_string());
            (Arc::new(QueuedWhisper::new(queue, QUEUE_TIMEOUT)), Arc::new(judge))
        }
        None => {
            let transcriber = Transcriber::load(whisper_model, config.whisper_beam)?;
            if let Err(e) = transcriber.warm_up() {
                eprintln!("whisper warm-up failed: {e:#}");
            }
            (Arc::new(LocalWhisper::new(transcriber)), Arc::new(HttpLlm::new(http.clone(), config.llm)))
        }
    };
    let text_cache: Arc<dyn TextCache> = match config.text_cache_table {
        Some(table) => cloud::text_cache(table).await?,
        None => Arc::new(InMemoryCache::default()),
    };
    let inbox = config.inbox_dir.map(|dir| DirInbox::new(dir.into()));
    let serve_reports = inbox.is_some();
    let state = Arc::new(AppState {
        db,
        http,
        judge,
        piper_url: config.piper_url,
        piper_voice: config.piper_voice,
        stt,
        text_cache,
        inbox,
        warm_up: WarmUp::default(),
    });

    let mut api = Router::new()
        .route("/api/questions", get(questions_handler))
        .route("/api/judge", post(judge_handler))
        .route("/api/answer/:id", post(answer_handler))
        .route("/api/tts", post(tts_handler))
        .route("/api/warm-up", post(warm_up_handler))
        .merge(admin::router());
    // the dev bar's reports exist only in local development (INBOX_DIR); deployed environments are public
    if serve_reports {
        api = api.route("/api/reports", post(report_handler));
    }
    let app = api
        // an unknown API path is a 404, not the app's index.html
        .route("/api/*rest", any(|| async { StatusCode::NOT_FOUND }))
        .fallback_service(frontend(&config.static_dir))
        .with_state(state.clone());

    // load the judge model into memory now rather than on the first answer; queued workers wait for a game instead,
    // so they can stay at zero while nobody plays
    let warm = state.clone();
    if !queued {
        tokio::spawn(async move {
            let question = "Ile to dwa plus dwa?".into();
            let probe = Question { id: String::new(), source: None, question, answer: "cztery".into() };
            if let Err(e) = ask_judge(&warm, &probe, "cztery").await {
                eprintln!("LLM warm-up failed: {e:#}");
            }
        });
    }

    println!(
        "Mnemozyne: {} questions in the database, whisper {}, judge model {} — open http://{addr}",
        db::count(&state.db).await.unwrap_or(-1),
        if queued { "on a queue worker" } else { whisper_model },
        state.judge.model()
    );
    axum::serve(listener, app).await.context("server failed")
}

/// Starts the Piper TTS server in the background unless one already answers at `url`.
/// It is left running on purpose: it outlives server restarts (e.g. under bacon), and the next
/// start finds and reuses it. Set PIPER_PYTHON to "" to never start it.
async fn ensure_piper(url: &str, voice: &str, python: &str) {
    if reachable(url).await {
        return;
    }
    if python.is_empty() || !std::path::Path::new(python).exists() {
        eprintln!("Piper not running at {url} and {python:?} not found — the game will be silent");
        return;
    }
    let Some(port) = url_port(url) else {
        eprintln!("cannot read a port from PIPER_URL={url}; start Piper yourself");
        return;
    };
    let args = ["-m", "piper.http_server", "--data-dir", "models", "-m", voice, "--host", "127.0.0.1", "--port", port];
    if !spawn_logged("Piper", python, &args, "piper.log") {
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

/// Called when a game opens, and again until it says ready: wakes Whisper and the judge so a cold worker starts
/// while the game loads (ADR 0004). 204 when both are ready, 202 while one is still starting, 503 if one failed.
async fn warm_up_handler(State(state): State<Arc<AppState>>) -> StatusCode {
    let (stt, judge) = (state.stt.clone(), state.judge.clone());
    let start = || async move {
        let (stt, judge) = tokio::join!(stt.warm_up(), judge.warm_up());
        stt.context("Whisper")?;
        judge.context("judge")
    };
    match state.warm_up.check(WARM_UP_WAIT, start).await {
        warm_up::Status::Ready => StatusCode::NO_CONTENT,
        warm_up::Status::Starting => StatusCode::ACCEPTED,
        warm_up::Status::Failed => StatusCode::SERVICE_UNAVAILABLE,
    }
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
    let transcript = state.stt.transcribe(audio, whisper_prompt(&q)).await.map_err(|e| {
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
    let Some(inbox) = &state.inbox else {
        return Err(StatusCode::NOT_FOUND);
    };
    let q = find_question(&state, &req.question_id).await?;
    let now = chrono::Local::now();
    let stem = format!("{}-{}", now.format("%Y%m%d-%H%M%S"), q.id);
    let report = report_json(&q, &req, &stem, &now.to_rfc3339());
    save_report(inbox, &stem, &report, &req.audio).await.map_err(|e| {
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

/// Saves the recording before the JSON, so a report that is there is complete.
async fn save_report(inbox: &DirInbox, stem: &str, report: &serde_json::Value, audio: &[f32]) -> anyhow::Result<()> {
    if !audio.is_empty() {
        inbox.save(&format!("{stem}.wav"), stt::wav_f32(audio)).await?;
    }
    let json = serde_json::to_string_pretty(report)? + "\n";
    let saved = inbox.save(&format!("{stem}.json"), json.into_bytes()).await?;
    println!("report saved: {saved}");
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
    Ok(cached_llm_json::<Sentence>(state, &fact_prompt(q), string_schema("sentence")).await?.sentence)
}

fn explanation(fact: &str, grade: Grade) -> String {
    if grade == Grade::TooGeneral && !fact.is_empty() { format!("{TOO_GENERAL_PREFIX}{fact}") } else { fact.to_string() }
}

/// Text rewritten by the LLM into the words to say.
async fn speakable(state: &AppState, text: &str) -> anyhow::Result<String> {
    Ok(cached_llm_json::<Speakable>(state, &speakable_prompt(text), string_schema("text")).await?.text)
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

/// One chat turn whose reply the LLM constrains to `schema`, so the code reads fields
/// and never has to pick words out of free text.
async fn llm_json<T: serde::de::DeserializeOwned>(
    state: &AppState,
    prompt: &str,
    schema: serde_json::Value,
) -> anyhow::Result<T> {
    let content = state.judge.chat_json(prompt, schema).await?;
    parse_reply(&content)
}

/// `llm_json` for prompts whose reply doesn't depend on the player: the reply is reused from the text cache, and
/// stored there on a miss. A cache that fails only costs the LLM call, so its errors are logged, not returned.
async fn cached_llm_json<T: serde::de::DeserializeOwned>(
    state: &AppState,
    prompt: &str,
    schema: serde_json::Value,
) -> anyhow::Result<T> {
    let key = text_cache::key(state.judge.model(), prompt);
    match state.text_cache.get(&key).await {
        Ok(Some(content)) => match parse_reply(&content) {
            Ok(reply) => return Ok(reply),
            Err(e) => eprintln!("text cache: ignoring {key}: {e:#}"),
        },
        Ok(None) => {}
        Err(e) => eprintln!("text cache: {e:#}"),
    }
    let content = state.judge.chat_json(prompt, schema).await?;
    let reply = parse_reply(&content)?;
    if let Err(e) = state.text_cache.put(&key, &content).await {
        eprintln!("text cache: {e:#}");
    }
    Ok(reply)
}

fn parse_reply<T: serde::de::DeserializeOwned>(content: &str) -> anyhow::Result<T> {
    serde_json::from_str(content).with_context(|| format!("reply does not match the schema: {content}"))
}

#[cfg(test)]
mod tests {
    use super::*;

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
        for q in &parse_questions(crate::SAMPLE_QUESTIONS).unwrap() {
            let prompt = whisper_prompt(q);
            assert!(prompt.starts_with(&q.question), "{prompt}");
            assert!(prompt.ends_with(&q.answer), "{prompt}");
        }
    }

    #[test]
    fn sample_questions_parse() {
        let qs = parse_questions(crate::SAMPLE_QUESTIONS).unwrap();
        assert_eq!(qs.len(), 10);
        assert_eq!(qs[5].source.as_deref(), Some("Przyroda"));
        assert_eq!(qs[0].id, question_id("Ile to dwa plus dwa?"));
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
}
