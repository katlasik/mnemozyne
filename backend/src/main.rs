mod accounts;
mod admin;
mod auth;
mod cache;
mod choice;
#[cfg(feature = "aws")]
mod cognito;
mod config;
mod db;
mod google;
mod hints;
#[cfg(feature = "aws")]
mod dynamo;
mod jobs;
mod limit;
mod llm;
mod logging;
mod prepare;
mod ranking;
mod services;
#[cfg(feature = "aws")]
mod sqs;
mod stats;
mod stt;

use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::Duration,
};

use anyhow::Context;
use axum::{
    body::Bytes,
    extract::{DefaultBodyLimit, Path, Query, State},
    http::{header, HeaderMap, StatusCode},
    middleware,
    response::IntoResponse,
    routing::{any, get, post},
    Json, Router,
};
use serde::{Deserialize, Serialize};
use tokio::time::Instant;
use tower_http::{
    services::{ServeDir, ServeFile},
    set_header::SetResponseHeader,
};

use config::{Config, Mode};
use jobs::{Dispatcher, QueuedJudge, QueuedStt, WarmUp, Worker};
use llm::HttpLlm;
use logging::{rounded, secs, ANSWER_LINE};
use services::{Accounts, Judge, Purpose, SpeechToText, TextCache};
use stt::{Transcriber, Whisper};

/// ECS kills a task 30 s after asking it to stop; requests still running after this are given up, which leaves time
/// to delete the reply queue.
const DRAIN_TIMEOUT: Duration = Duration::from_secs(25);
/// Questions in a round when /api/questions is not given a count.
const ROUND_SIZE: i64 = 40;
/// Most questions /api/questions hands out at once.
const MAX_ROUND_SIZE: i64 = 100;
/// Longest recording accepted by /api/answer, in seconds.
const MAX_AUDIO_SECS: usize = 15;
/// Longest text accepted by /api/tts, in characters.
const MAX_TTS_CHARS: usize = 1000;
/// Longest note accepted by /api/reports, in characters (the frontend's MAX_REPORT_NOTE_CHARS).
const MAX_REPORT_NOTE_CHARS: usize = 1000;
/// Longest transcript or explanation accepted by /api/reports, in characters. Both come from the server, so this
/// only stops forged requests.
const MAX_REPORT_TEXT_CHARS: usize = 2000;
/// Body limit of /api/reports and /api/choose. The recording travels as a JSON array of floats, up to ~25 bytes per
/// sample, so MAX_AUDIO_SECS of it needs more than axum's default 2 MB.
const MAX_AUDIO_JSON_BYTES: usize = 8 * 1024 * 1024;
/// Asked of the model so the spoken explanation stays short (and well under MAX_TTS_CHARS).
const MAX_EXPLANATION_CHARS: usize = 300;
/// Reply limits in tokens, well above what a good reply needs: a model stuck repeating itself is cut off instead of
/// holding a judge worker's slot for minutes (at ~6 tokens/s on its CPUs).
const VERDICT_MAX_TOKENS: u32 = 64;
/// One sentence of up to MAX_EXPLANATION_CHARS.
const FACT_MAX_TOKENS: u32 = 256;
/// Asked of the model so the summary's explanation of a wrong answer stays at 2–3 short sentences.
const MAX_MISTAKE_CHARS: usize = 400;
/// An explanation of up to MAX_MISTAKE_CHARS and an article title (ADR 0049).
const EXPLAIN_MAX_TOKENS: u32 = 256;
/// Longest transcript accepted by /api/explanations, in characters: what Whisper makes of MAX_AUDIO_SECS is far
/// shorter, so this only stops forged requests.
const MAX_EXPLAINED_TRANSCRIPT_CHARS: usize = 500;
/// New explain jobs one client may queue within EXPLAIN_JOBS_WINDOW (ADR 0050): a few games' worth of wrong answers,
/// so a player never meets it, but a script can't keep the judge worker busy. Explanations already cached are free.
const EXPLAIN_JOBS_PER_CLIENT: usize = 40;
const EXPLAIN_JOBS_WINDOW: Duration = Duration::from_secs(10 * 60);
/// Most texts one /api/speech/prepare request may name: the start screen's fixed lines (ADR 0052).
const MAX_PREPARED_TEXTS: usize = 16;
/// New spoken-form jobs one client may queue through /api/speech/prepare within SPEECH_JOBS_WINDOW (ADR 0052): a few
/// start screens' worth of fixed lines. Texts already cached are free.
const SPEECH_JOBS_PER_CLIENT: usize = 32;
const SPEECH_JOBS_WINDOW: Duration = Duration::from_secs(10 * 60);
/// A speech rewrite gets SPEAKABLE_TOKENS_PER_CHAR per character of its text (numbers grow into words, names are
/// listed with their spelling) plus SPEAKABLE_BASE_TOKENS, up to SPEAKABLE_MAX_TOKENS.
const SPEAKABLE_TOKENS_PER_CHAR: u32 = 3;
const SPEAKABLE_BASE_TOKENS: u32 = 64;
const SPEAKABLE_MAX_TOKENS: u32 = 512;
/// The questions page's suggestions (tags, checks, rephrasings), which are longer than anything in a game.
pub const ADMIN_MAX_TOKENS: u32 = 1024;
/// Limits for outgoing HTTP calls (LLM, Piper). Generous: a local Ollama may load its model on the first call.
const HTTP_CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const HTTP_TIMEOUT: Duration = Duration::from_secs(120);
/// Jobs other than background jobs the judge worker answers at once (ADR 0026), next to one background job (ADR 0041),
/// so a verdict always finds a free slot instead of waiting behind a speech rewrite. With the judge prompt read again
/// after a job (`KeepsJudgePrompt`) they fill Ollama's OLLAMA_NUM_PARALLEL (Dockerfile).
const JUDGE_JOBS_AT_ONCE: usize = 2;
/// The Whisper worker transcribes one recording at a time (its model is behind a lock), leaving the rest to others.
const WHISPER_JOBS_AT_ONCE: usize = 1;
/// The judge worker's limit for one Ollama call during a job. Shorter than the job queue's visibility timeout
/// (infra/envs/test/queues.tf), so a job is never taken twice.
const WORKER_LLM_TIMEOUT: Duration = Duration::from_secs(600);
/// The judge worker's limit for one Ollama call while it reads the prompts at start (`warm_up_prompts`), before it
/// takes jobs. On the worker's 4 CPU cores Ollama slows down as a prompt grows: the speech prompt (~4.7k tokens) takes
/// about 10 min, longer than WORKER_LLM_TIMEOUT, and a prompt cut off by a timeout is not kept for later calls.
const WORKER_WARM_UP_TIMEOUT: Duration = Duration::from_secs(30 * 60);
/// API Gateway cuts every request at 30 s, however long the app would wait (a hard limit). A request stops waiting
/// for the LLM before that, so the player gets the app's answer instead of the gateway's 504: an answer must be judged
/// within ANSWER_DEADLINE of the request. Speech never waits for the LLM (`tts_handler`).
const ANSWER_DEADLINE: Duration = Duration::from_secs(27);
/// How long the app waits for the judge worker's reply to a background job (`prepare`): longer than a worker takes to
/// read the prompts at start and then do one job, so a background job is never given up while the worker still has
/// it. Each one given up would stay in the queue, ahead of later jobs.
const BACKGROUND_JOB_TIMEOUT: Duration = Duration::from_secs(45 * 60);
const _: () =
    assert!(BACKGROUND_JOB_TIMEOUT.as_secs() > WORKER_WARM_UP_TIMEOUT.as_secs() + WORKER_LLM_TIMEOUT.as_secs());
/// How often the LLM warm-up is retried while the LLM does not answer.
const LLM_RETRY: std::time::Duration = std::time::Duration::from_secs(5);
/// LLM prompts, kept in backend/prompts/ so they can be read and edited apart from the code.
/// Slots such as `{question}` are filled by `fill_prompt`.
const JUDGE_PROMPT: &str = include_str!("../prompts/judge.txt");
const FACT_PROMPT: &str = include_str!("../prompts/fact.txt");
const SPEAKABLE_PROMPT: &str = include_str!("../prompts/speakable.txt");
const EXPLAIN_PROMPT: &str = include_str!("../prompts/explain.txt");
/// Spoken before the correct answer when the player's answer was too broad.
const TOO_GENERAL_PREFIX: &str = "Za mało konkretnie — ";
#[derive(Clone, Debug, PartialEq, Eq, Hash, sqlx::FromRow)]
struct Question {
    /// Stable id: the hash of the question text when it was added (see `question_id`), kept when the text is
    /// later edited.
    id: String,
    question: String,
    answer: String,
}

/// Stable id for a question: 64-bit FNV-1a of the trimmed text, as hex.
/// (std's DefaultHasher is not guaranteed stable across Rust versions.)
fn question_id(text: &str) -> String {
    format!("{:016x}", cache::fnv1a(cache::FNV_OFFSET, text.trim().as_bytes()))
}

/// Serves the built single-page app. Unknown paths get index.html so client-side routes such as
/// /questions work on reload. Vite puts a content hash in asset file names, so a rebuilt frontend is
/// picked up on the next page load without restarting the server.
fn frontend(dir: &str) -> SetResponseHeader<ServeDir<ServeFile>, header::HeaderValue> {
    let index = std::path::Path::new(dir).join("index.html");
    if !index.exists() {
        tracing::warn!(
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

struct AppState {
    db: sqlx::PgPool,
    http: reqwest::Client,
    judge: Box<dyn Judge>,
    /// Spoken forms and explanations already generated (ADR 0008).
    text_cache: Box<dyn TextCache>,
    piper_url: String,
    piper_voice: String,
    stt: Box<dyn SpeechToText>,
    jwt: auth::Jwt,
    /// Mark the login cookie `Secure` (COOKIE_SECURE).
    cookie_secure: bool,
    /// Players' e-mails and passwords (ADR 0035).
    accounts: Box<dyn Accounts>,
    /// Login with Google through Cognito; `None` = off.
    google: Option<google::GoogleLogin>,
    /// Set once the LLM answered the warm-up question (`wait_for_llm`), or at once when judging is queued.
    llm_ready: AtomicBool,
    /// Wakes the Whisper and judge workers when a game opens; `None` when nothing is queued.
    warm_up: Option<Arc<WarmUp>>,
    /// The judge workers' queue; `None` when the judge runs in this process. A round starts only once a judge worker
    /// answered its warm-up (ADR 0037).
    judge_jobs: Option<String>,
    /// Makes the spoken texts of each round picked, saved question and backfill before they are needed.
    preparer: prepare::Preparer,
    /// How many new explain jobs each client may queue (ADR 0050).
    explain_limit: limit::JobLimit,
    /// How many new spoken-form jobs each client may queue through /api/speech/prepare (ADR 0052).
    speech_limit: limit::JobLimit,
}

#[derive(Deserialize)]
struct TtsRequest {
    text: String,
}

#[derive(Deserialize)]
struct PrepareSpeechRequest {
    texts: Vec<String>,
}

#[derive(Serialize)]
struct PublicQuestion {
    id: String,
    question: String,
}

/// A question as the player gets it: without its answer.
impl From<Question> for PublicQuestion {
    fn from(Question { id, question, .. }: Question) -> Self {
        Self { id, question }
    }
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

/// The player flags their last answer as mishandled and says what went wrong.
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

/// Query string of /api/questions.
#[derive(Deserialize)]
struct RoundQuery {
    /// 1 to MAX_ROUND_SIZE; ROUND_SIZE when absent.
    count: Option<i64>,
    /// Comma-separated; a question matches if it has any of them. All questions when absent or empty.
    tags: Option<String>,
    /// A practice round from the player's mistakes (ADR 0048); needs a login.
    #[serde(default)]
    mistakes: bool,
}

/// Query string of /api/questions/mistakes.
#[derive(Deserialize)]
struct MistakesQuery {
    /// As in `RoundQuery`.
    tags: Option<String>,
}

/// How many questions are in the player's mistakes pool (ADR 0048).
#[derive(Serialize)]
struct MistakesCount {
    count: i64,
}

/// Query string of /api/answer.
#[derive(Deserialize)]
struct AnswerQuery {
    /// The logged-in player's game to save the answer to.
    game: Option<i64>,
}

/// The wrong answers of a finished game whose explanations the summary asks for (ADR 0049).
#[derive(Deserialize)]
struct ExplanationsRequest {
    /// The logged-in player's game to save the explanations to.
    game: Option<i64>,
    /// At most MAX_ROUND_SIZE.
    answers: Vec<WrongAnswer>,
}

#[derive(Deserialize)]
struct WrongAnswer {
    question_id: String,
    /// What Whisper heard, as /api/answer returned it.
    transcript: String,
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
    logging::init(config.log_format);
    if config.mode != Mode::Server {
        return work(config).await;
    }

    // bind first so a busy port fails fast, before the models are loaded
    let addr = &config.bind;
    let listener = tokio::net::TcpListener::bind(addr).await.with_context(|| {
        format!("cannot listen on {addr} — is another Mnemozyne already running? (set BIND to use another port)")
    })?;

    let db = db::connect(&config.database_url)
        .await
        .context("cannot use the database — is it running? (docker compose up -d)")?;

    ensure_piper(&config.piper_url, &config.piper_voice, &config.piper_python).await;

    let http = http_client(HTTP_TIMEOUT)?;
    // with a job queue set, Whisper or the judge run in workers (ADR 0004) and this process only sends them jobs
    let queues = config.queues;
    let dispatcher = match (&queues.env, queues.reply_prefix()) {
        (Some(env), Some(prefix)) if queues.whisper_jobs.is_some() || queues.judge_jobs.is_some() => {
            let queue = jobs::connect().await?;
            let task = match &config.task_metadata_url {
                Some(url) => jobs::task_id(&http, url).await.context("cannot find this ECS task's id")?,
                None => format!("{:016x}", rand::random::<u64>()),
            };
            let replies = queue.create_reply_queue(&format!("{prefix}{task}"), env).await?;
            tracing::info!("replies come back on {replies}");
            Some(Dispatcher::start(queue, replies, jobs::JOB_TIMEOUT))
        }
        _ => None,
    };
    let warm_up = dispatcher.as_ref().map(|dispatcher| {
        let jobs = [&queues.whisper_jobs, &queues.judge_jobs];
        let jobs = jobs.into_iter().flatten().cloned().collect();
        WarmUp::new(dispatcher.clone(), jobs)
    });
    let (stt, whisper): (Box<dyn SpeechToText>, _) = match (queues.whisper_jobs, &dispatcher) {
        (Some(jobs), Some(dispatcher)) => {
            (Box::new(QueuedStt { dispatcher: dispatcher.clone(), jobs }), "in the workers".into())
        }
        _ => (Box::new(local_whisper(&config.whisper_model, config.whisper_beam)?), config.whisper_model),
    };
    // the background judge prepares speech (`prepare`) on the judge workers (ADR 0038); on one machine it is the
    // game's judge
    let judge_jobs = queues.judge_jobs.clone().filter(|_| dispatcher.is_some());
    let (judge, background_judge): (Box<dyn Judge>, Option<Box<dyn Judge>>) = match (queues.judge_jobs, &dispatcher) {
        (Some(jobs), Some(dispatcher)) => {
            let model = config.llm.model().to_string();
            let queued = |timeout, background| {
                let (dispatcher, jobs, model) = (dispatcher.clone(), jobs.clone(), model.clone());
                QueuedJudge { dispatcher, jobs, model, timeout, background }
            };
            (Box::new(queued(None, false)), Some(Box::new(queued(Some(BACKGROUND_JOB_TIMEOUT), true))))
        }
        _ => (Box::new(HttpLlm::new(http.clone(), config.llm)), None),
    };
    let queued_judge = background_judge.is_some();
    let google = config.cognito.as_ref().and_then(|c| Some(google::GoogleLogin::new(c.google.as_ref()?, &c.client_id)));
    let state = Arc::new(AppState {
        db,
        judge,
        text_cache: cache::connect(config.text_cache_table).await,
        http,
        piper_url: config.piper_url,
        piper_voice: config.piper_voice,
        stt,
        jwt: auth::Jwt::from_secret(config.jwt_secret.as_deref().map(String::as_str))?,
        cookie_secure: config.cookie_secure,
        google,
        accounts: accounts::connect(config.cognito).await,
        // queued jobs wait in the queue while a judge worker starts, so games need not wait for it
        llm_ready: AtomicBool::new(queued_judge),
        warm_up,
        judge_jobs,
        preparer: prepare::Preparer::default(),
        explain_limit: limit::JobLimit::new(EXPLAIN_JOBS_PER_CLIENT, EXPLAIN_JOBS_WINDOW),
        speech_limit: limit::JobLimit::new(SPEECH_JOBS_PER_CLIENT, SPEECH_JOBS_WINDOW),
    });
    {
        let state = state.clone();
        tokio::spawn(async move {
            let judge = background_judge.as_deref().unwrap_or(state.judge.as_ref());
            state.preparer.run(judge, state.text_cache.as_ref()).await
        });
    }

    let app = Router::new()
        .route("/api/questions", get(questions_handler))
        .route("/api/questions/ready", get(ready_handler))
        .route("/api/questions/mistakes", get(mistakes_handler))
        .route("/api/tags", get(tags_handler))
        .route("/api/status", get(status_handler))
        .route("/api/judge", post(judge_handler).layer(middleware::from_fn(logging::with_request_id)))
        .route("/api/answer/:id", post(answer_handler).layer(middleware::from_fn(logging::with_request_id)))
        .route("/api/tts", post(tts_handler).layer(middleware::from_fn(logging::with_request_id)))
        .route("/api/speech/prepare", post(prepare_speech_handler))
        .route("/api/explanations", post(explanations_handler))
        .route("/api/reports", post(report_handler).layer(DefaultBodyLimit::max(MAX_AUDIO_JSON_BYTES)))
        .merge(admin::router())
        .merge(auth::router())
        .merge(google::router())
        .merge(stats::router())
        .merge(ranking::router())
        .merge(choice::router())
        // an unknown API path is a 404, not the app's index.html
        .route("/api/*rest", any(|| async { StatusCode::NOT_FOUND }));
    // on AWS CloudFront serves the frontend and every other path is a 404 (ADR 0011)
    let app = match &config.static_dir {
        Some(dir) => app.fallback_service(frontend(dir)),
        None => app,
    }
    .with_state(state.clone());

    {
        let state = state.clone();
        tokio::spawn(async move {
            // load the judge model into memory now rather than on the first answer; games start once it is in
            if !queued_judge {
                wait_for_llm(state.judge.as_ref(), Purpose::Verdict).await;
                state.llm_ready.store(true, Ordering::Relaxed);
            }
            backfill(&state, false).await;
        });
    }

    tracing::info!(
        "Mnemozyne: {} questions in the database, whisper {whisper}, judge model {} — open http://{addr}",
        db::count(&state.db).await.unwrap_or(-1),
        state.judge.model()
    );
    let served = serve_until_stopped(listener, app).await;
    if let Some(dispatcher) = dispatcher {
        dispatcher.close().await;
    }
    served
}

/// Serves until SIGTERM (ECS stopping the task on a deploy or scale-in) or Ctrl-C, then stops taking requests and
/// lets the ones in flight finish, for at most `DRAIN_TIMEOUT`.
async fn serve_until_stopped(listener: tokio::net::TcpListener, app: Router) -> anyhow::Result<()> {
    let (stopping, stopped) = tokio::sync::oneshot::channel();
    let server = axum::serve(listener, app).with_graceful_shutdown(async move {
        stop_requested().await;
        let _ = stopping.send(());
    });
    let server = std::future::IntoFuture::into_future(server);
    tokio::pin!(server);
    tokio::select! {
        served = &mut server => return served.context("server failed"),
        _ = stopped => tracing::info!("stopping: finishing the requests in flight"),
    }
    match tokio::time::timeout(DRAIN_TIMEOUT, server).await {
        Ok(served) => served.context("server failed"),
        Err(_) => {
            tracing::warn!("requests still running after {DRAIN_TIMEOUT:?}, stopping anyway");
            Ok(())
        }
    }
}

/// Resolves on SIGTERM or Ctrl-C.
async fn stop_requested() {
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut terminate) => {
                terminate.recv().await;
            }
            Err(e) => {
                tracing::warn!("cannot listen for SIGTERM: {e}");
                std::future::pending::<()>().await;
            }
        }
    };
    tokio::select! {
        _ = tokio::signal::ctrl_c() => {}
        _ = terminate => {}
    }
}

/// Worker mode (ADR 0005): answers the jobs on one queue with the services the server uses on one machine. The judge
/// worker takes jobs only once its model is loaded and each prompt it serves has been read once (`warm_up_prompts`),
/// so a job's visibility timeout never covers the model loading and jobs reuse the prompts' processed beginnings.
/// It serves the verdict, fact and speech prompts (ADR 0038).
async fn work(config: Config) -> anyhow::Result<()> {
    let queues = config.queues;
    let reply_prefix = queues.reply_prefix().context("the environment (DEPLOY_ENV) is not set")?;
    if config.mode == Mode::WhisperWorker {
        let stt = local_whisper(&config.whisper_model, config.whisper_beam)?;
        let jobs_at_once = WHISPER_JOBS_AT_ONCE;
        let (name, stt, judge, background_judge) = ("whisper", Some(Box::new(stt) as _), None, None);
        let worker = Worker { name, stt, judge, background_judge, reply_prefix, jobs_at_once };
        return serve(worker, queues.whisper_jobs).await;
    }
    let warm_up_judge = HttpLlm::new(http_client(WORKER_WARM_UP_TIMEOUT)?, config.llm.clone());
    let llm: Arc<dyn Judge> = Arc::new(HttpLlm::new(http_client(WORKER_LLM_TIMEOUT)?, config.llm));
    wait_for_llm(llm.as_ref(), Purpose::Verdict).await;
    warm_up_prompts(&warm_up_judge, &[Purpose::Fact, Purpose::Speech]).await;
    let reading = Arc::<AtomicBool>::default();
    let keeping = |read_again_after| KeepsJudgePrompt { llm: llm.clone(), reading: reading.clone(), read_again_after };
    let judge: Option<Box<dyn Judge>> = Some(Box::new(keeping(foreground_reads_judge_prompt_again)));
    let background_judge: Option<Box<dyn Judge>> = Some(Box::new(keeping(background_reads_judge_prompt_again)));
    let jobs_at_once = JUDGE_JOBS_AT_ONCE;
    let worker = Worker { name: "judge", stt: None, judge, background_judge, reply_prefix, jobs_at_once };
    serve(worker, queues.judge_jobs).await
}

/// The judge worker's LLM (ADR 0043, 0049). After a job whose prompt may have taken the judge prompt's slot
/// (`read_again_after`), it reads the judge prompt again in the background. llama.cpp gives a prompt whose own slot is
/// busy, or that shares nothing with what its slots hold, the least recently used free slot, which can be the judge
/// prompt's: read again, the judge prompt's slot is newer than the others, so the next such prompt takes another one,
/// and a judge prompt that was pushed out is back before the next verdict.
struct KeepsJudgePrompt {
    llm: Arc<dyn Judge>,
    /// Set while the judge prompt is read again, so a burst of jobs reads it once; shared by the worker's two
    /// `KeepsJudgePrompt`s.
    reading: Arc<AtomicBool>,
    read_again_after: fn(Purpose) -> bool,
}

/// Every job other than a background job and a verdict: a correct-answer sentence that runs while a background job
/// holds the fact prompt's slot, the questions page's suggestions (ADR 0043).
fn foreground_reads_judge_prompt_again(purpose: Purpose) -> bool {
    purpose != Purpose::Verdict
}

/// Background jobs run one at a time, and the fact and speech prompts always find their own slot (ADR 0041). The
/// summary's explanations aren't read at start, so the first takes a free slot, which can be the judge prompt's
/// (ADR 0049).
fn background_reads_judge_prompt_again(purpose: Purpose) -> bool {
    !matches!(purpose, Purpose::Verdict | Purpose::Fact | Purpose::Speech)
}

impl Judge for KeepsJudgePrompt {
    fn complete(&self, purpose: Purpose, prompt: String, schema: serde_json::Value, max_tokens: u32)
        -> services::BoxFuture<'_, anyhow::Result<String>> {
        Box::pin(async move {
            let reply = self.llm.complete(purpose, prompt, schema, max_tokens).await;
            if (self.read_again_after)(purpose) && !self.reading.swap(true, Ordering::Relaxed) {
                let (llm, reading) = (self.llm.clone(), self.reading.clone());
                tokio::spawn(async move {
                    let started = Instant::now();
                    match read_prompt(llm.as_ref(), Purpose::Verdict).await {
                        Ok(()) => tracing::info!("judge prompt read again in {:?}", started.elapsed()),
                        Err(e) => tracing::warn!("cannot read the judge prompt again: {e:#}"),
                    }
                    reading.store(false, Ordering::Relaxed);
                });
            }
            reply
        })
    }

    fn model(&self) -> &str {
        self.llm.model()
    }
}

/// Answers the jobs on `jobs` until SIGTERM, then finishes the ones in hand.
async fn serve(worker: Worker, jobs: Option<String>) -> anyhow::Result<()> {
    let jobs = jobs.context("the worker's job queue is not set")?;
    let queue = jobs::connect().await?;
    tracing::info!("Mnemozyne worker: taking jobs from {jobs}");
    let stopping = Arc::new(AtomicBool::new(false));
    let flag = stopping.clone();
    tokio::spawn(async move {
        stop_requested().await;
        tracing::info!("stopping: finishing the jobs in hand");
        flag.store(true, Ordering::Relaxed);
    });
    Arc::new(worker).serve(queue, jobs, stopping).await;
    Ok(())
}

/// Whisper in this process, warmed up so the first answer is not slow.
fn local_whisper(model: &str, beam: i32) -> anyhow::Result<Whisper> {
    let transcriber = Transcriber::load(model, beam)?;
    if let Err(e) = transcriber.warm_up() {
        tracing::warn!("whisper warm-up failed: {e:#}");
    }
    Ok(Whisper::new(transcriber))
}

/// The client for the LLM and Piper. Hosted LLMs can stall; a hung request would leave the player's answer waiting
/// forever.
fn http_client(timeout: Duration) -> anyhow::Result<reqwest::Client> {
    reqwest::Client::builder()
        .connect_timeout(HTTP_CONNECT_TIMEOUT)
        .timeout(timeout)
        .build()
        .context("cannot build the HTTP client")
}

/// Starts the Piper TTS server in the background unless one already answers at `url`.
/// It is left running on purpose: it outlives server restarts (e.g. under bacon), and the next
/// start finds and reuses it. Set PIPER_PYTHON to "" to never start it.
async fn ensure_piper(url: &str, voice: &str, python: &str) {
    if reachable(url).await {
        return;
    }
    if python.is_empty() || !std::path::Path::new(python).exists() {
        tracing::warn!("Piper not running at {url} and {python:?} not found — the game will be silent");
        return;
    }
    let Some(port) = url_port(url) else {
        tracing::warn!("cannot read a port from PIPER_URL={url}; start Piper yourself");
        return;
    };
    let args = ["-m", "piper.http_server", "--data-dir", "models", "-m", voice, "--host", "127.0.0.1", "--port", port];
    if !spawn_logged("Piper", python, &args, "piper.log") {
        return;
    }
    // the voice model takes a moment to load
    for _ in 0..40 {
        if reachable(url).await {
            tracing::info!("Piper started at {url} (voice {voice}, log in piper.log)");
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
    }
    tracing::warn!("Piper did not come up within 10 s — see piper.log; the game is silent until it does");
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
            tracing::error!("cannot start {name} ({program}): {e}");
            false
        }
    }
}

fn internal_error(e: sqlx::Error) -> StatusCode {
    tracing::error!("database error: {e}");
    StatusCode::INTERNAL_SERVER_ERROR
}

/// A new round's questions; the start of a game, so queued workers are woken up here, and the round's spoken texts
/// start being prepared.
async fn questions_handler(
    State(state): State<Arc<AppState>>,
    user: Option<auth::AuthUser>,
    Query(query): Query<RoundQuery>,
) -> Result<Json<Vec<PublicQuestion>>, StatusCode> {
    let count = query.count.unwrap_or(ROUND_SIZE);
    if !(1..=MAX_ROUND_SIZE).contains(&count) {
        return Err(StatusCode::BAD_REQUEST);
    }
    let practice_for = match (query.mistakes, user) {
        (false, _) => None,
        (true, Some(auth::AuthUser(user_id))) => Some(user_id),
        (true, None) => return Err(StatusCode::UNAUTHORIZED),
    };
    if let Some(warm_up) = &state.warm_up {
        warm_up.send();
    }
    let tags = comma_list(query.tags.as_deref().unwrap_or_default());
    let round = match practice_for {
        Some(user_id) => db::practice_round(&state.db, user_id, count, &tags).await,
        None => db::random_round(&state.db, count, &tags).await,
    };
    let round = round.map_err(internal_error)?;
    state.preparer.round(&round);
    Ok(Json(round.into_iter().map(PublicQuestion::from).collect()))
}

/// The size of the player's mistakes pool with the given tags, shown next to the practice option.
async fn mistakes_handler(
    State(state): State<Arc<AppState>>,
    auth::AuthUser(user_id): auth::AuthUser,
    Query(query): Query<MistakesQuery>,
) -> Result<Json<MistakesCount>, StatusCode> {
    let tags = comma_list(query.tags.as_deref().unwrap_or_default());
    let count = db::mistakes_count(&state.db, user_id, &tags).await.map_err(internal_error)?;
    Ok(Json(MistakesCount { count }))
}

/// The items of a comma-separated query parameter (`tags=a,b`), trimmed; empty items are skipped.
fn comma_list(raw: &str) -> Vec<String> {
    raw.split(',').map(str::trim).filter(|t| !t.is_empty()).map(String::from).collect()
}

#[derive(Deserialize)]
struct ReadyQuery {
    /// Comma-separated question ids, in the order they are played; at most MAX_ROUND_SIZE.
    ids: String,
}

/// How many of a round's questions, from the first, are prepared (ADR 0023).
#[derive(Debug, PartialEq, Serialize)]
struct RoundReady {
    ready: usize,
    /// How far all of them are, for the progress bar.
    percent: usize,
}

/// How far a picked round's spoken texts are prepared; the game starts once its first questions are and a judge
/// worker is up (ADR 0037).
async fn ready_handler(
    State(state): State<Arc<AppState>>,
    Query(query): Query<ReadyQuery>,
) -> Result<Json<RoundReady>, StatusCode> {
    let ids = comma_list(&query.ids);
    if ids.len() as i64 > MAX_ROUND_SIZE {
        return Err(StatusCode::BAD_REQUEST);
    }
    let judge_up = match (&state.warm_up, &state.judge_jobs) {
        (Some(warm_up), Some(jobs)) => {
            let up = warm_up.answered_recently(jobs);
            if !up {
                // the judge may have stopped since the round was picked; sends nothing while a warm-up still waits
                warm_up.send();
            }
            up
        }
        _ => true,
    };
    Ok(Json(round_ready(state.preparer.ready(&ids), state.preparer.percent(&ids), judge_up)))
}

/// The progress bar stops short of full while the judge is not up yet, so it doesn't look finished.
const PERCENT_WITHOUT_JUDGE: usize = 99;

/// What `ready_handler` answers: no question is ready while the judge is not up.
fn round_ready(ready: usize, percent: usize, judge_up: bool) -> RoundReady {
    if judge_up {
        RoundReady { ready, percent }
    } else {
        RoundReady { ready: 0, percent: percent.min(PERCENT_WITHOUT_JUDGE) }
    }
}

async fn tags_handler(State(state): State<Arc<AppState>>) -> Result<Json<Vec<db::TagCount>>, StatusCode> {
    Ok(Json(db::tags(&state.db).await.map_err(internal_error)?))
}

/// Which services a game needs are up; the start screen waits for all of them. Whisper and the database need no
/// entry: they are ready before the server takes requests.
#[derive(Debug, PartialEq, Serialize)]
struct ServiceStatus {
    /// The LLM answered the warm-up question, so its model is loaded.
    llm: bool,
    /// Piper answers.
    speech: bool,
}

async fn status_handler(State(state): State<Arc<AppState>>) -> Json<ServiceStatus> {
    let llm = state.llm_ready.load(Ordering::Relaxed);
    Json(ServiceStatus { llm, speech: reachable(&state.piper_url).await })
}

/// The question the LLM warm-ups ask.
fn probe_question() -> Question {
    Question { id: String::new(), question: "Ile to dwa plus dwa?".into(), answer: "cztery".into() }
}

/// Sends the `purpose` prompt for the warm-up question until the LLM answers (loading its model on the way), which
/// also has it read that prompt. Only the first failure is logged, so a stopped Ollama does not flood the log.
async fn wait_for_llm(judge: &dyn Judge, purpose: Purpose) {
    for attempt in 1.. {
        match read_prompt(judge, purpose).await {
            Ok(()) => {
                tracing::info!("LLM ready (model {})", judge.model());
                return;
            }
            Err(e) if attempt == 1 => tracing::warn!("LLM not ready, retrying every {LLM_RETRY:?}: {e:#}"),
            Err(_) => {}
        }
        tokio::time::sleep(LLM_RETRY).await;
    }
}

/// Has the LLM read each of the `purposes`' prompts once (the first prompt was read by `wait_for_llm`). Ollama keeps
/// what it has processed of a prompt and reads only the part after what a new prompt shares with an earlier one;
/// every prompt begins with its fixed instructions and ends with the text, so later calls process little more than
/// the text. A failure is only logged: the first real call then reads the whole prompt.
async fn warm_up_prompts(judge: &dyn Judge, purposes: &[Purpose]) {
    let started = std::time::Instant::now();
    for &purpose in purposes {
        if let Err(e) = read_prompt(judge, purpose).await {
            tracing::warn!("{} prompt warm-up failed: {e:#}", purpose.as_str());
        }
    }
    tracing::info!("prompts read in {:?}", started.elapsed());
}

/// One call with the `purpose` prompt about the warm-up question. Only the game's prompts can be warmed up.
async fn read_prompt(judge: &dyn Judge, purpose: Purpose) -> anyhow::Result<()> {
    let probe = probe_question();
    match purpose {
        Purpose::Verdict => {
            ask_judge(judge, &probe, &probe.answer).await?;
        }
        Purpose::Fact => {
            let schema = string_schema("sentence");
            llm_json::<Sentence>(judge, purpose, &fact_prompt(&probe), schema, FACT_MAX_TOKENS).await?;
        }
        Purpose::Speech => {
            let (prompt, max_tokens) = (speakable_prompt(&probe.question), speakable_max_tokens(&probe.question));
            llm_json::<Speakable>(judge, purpose, &prompt, speakable_schema(), max_tokens).await?;
        }
        other => anyhow::bail!("no warm-up for the {} prompt", other.as_str()),
    }
    Ok(())
}

/// 404 when the question is gone (e.g. deleted on the questions page mid-round).
async fn find_question(state: &AppState, id: &str) -> Result<Question, StatusCode> {
    db::get_question(&state.db, id).await.map_err(internal_error)?.ok_or(StatusCode::NOT_FOUND)
}

/// Whisper's initial prompt: the question and the reference answer last. Whisper strongly
/// prefers spellings it has just "seen", which is what fixes misheard country/person names.
/// whisper.cpp truncates long prompts from the front, so the answer at the end is never cut off.
/// The answer goes without its pronunciation hints, so its written form is the spelling Whisper sees (ADR 0058).
fn whisper_prompt(q: &Question) -> String {
    format!("{} {}", q.question, hints::without_hints(&q.answer))
}

/// Speech for `text` as WAV, synthesized by the local Piper server. 503 when Piper is not running
/// (the line is then not spoken). Piper says the LLM's rewrite of the text into the words to say (Piper spells "XX"
/// letter by letter) when it is already in the text cache (ADR 0022). Otherwise it says the text as written, at once,
/// and the rewrite is prepared for the next time.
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
    let text = match speakable_if_ready(state.judge.as_ref(), state.text_cache.as_ref(), &req.text).await {
        Some(text) => text,
        None => {
            state.preparer.add([prepare::Prep::Speech(req.text.clone())]);
            req.text.clone()
        }
    };
    // the text said as written still carries its pronunciation hints (the rewrite never sees them, ADR 0056)
    let text = hints::with_spoken_hints(&text);
    // one line per spoken text, to tell a bad rewrite from bad pronunciation
    tracing::info!("[tts] {:?} -> {:?}", req.text, text);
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
                tracing::warn!("Piper failed: {e}");
            }
            Err(StatusCode::SERVICE_UNAVAILABLE)
        }
    }
}

/// Queues the spoken forms of `texts` that aren't in the text cache yet, so their first /api/tts already says the
/// rewrite: the start screen sends the game's fixed lines, such as the rules read before the first question (ADR 0052).
/// Never waits for the LLM. Each client may queue only SPEECH_JOBS_PER_CLIENT new texts in a while, since it needs no
/// login.
async fn prepare_speech_handler(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(req): Json<PrepareSpeechRequest>,
) -> StatusCode {
    if req.texts.len() > MAX_PREPARED_TEXTS || req.texts.iter().any(|text| text.trim().is_empty()) {
        return StatusCode::BAD_REQUEST;
    }
    if req.texts.iter().any(|text| text.chars().count() > MAX_TTS_CHARS) {
        return StatusCode::PAYLOAD_TOO_LARGE;
    }
    let mut missing = Vec::new();
    for text in req.texts {
        if speakable_if_ready(state.judge.as_ref(), state.text_cache.as_ref(), &text).await.is_none() {
            missing.push(prepare::Prep::Speech(text));
        }
    }
    state.preparer.add(state.speech_limit.admit(limit::client(&headers), missing, Instant::now()));
    StatusCode::ACCEPTED
}

/// Text answer — handy for testing the judge without a microphone.
async fn judge_handler(
    State(state): State<Arc<AppState>>,
    Json(req): Json<JudgeRequest>,
) -> Result<Json<JudgeResponse>, StatusCode> {
    let deadline = Instant::now() + ANSWER_DEADLINE;
    let q = find_question(&state, &req.id).await?;
    Ok(Json(judge(&state, &q, &req.answer, deadline, &mut Stages::default()).await?))
}

/// How long each stage of an answer took, for its summary line (ADR 0027); `None` for a stage that didn't finish or
/// wasn't needed.
#[derive(Default)]
struct Stages {
    transcribe: Option<Duration>,
    verdict: Option<Duration>,
    explain: Option<Duration>,
}

/// Why an answer got no verdict. Both are 503 for the player; the summary line tells them apart.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Failure {
    /// Whisper or the LLM failed.
    Error,
    /// No verdict by the deadline.
    Deadline,
}

impl From<Failure> for StatusCode {
    fn from(_: Failure) -> Self {
        StatusCode::SERVICE_UNAVAILABLE
    }
}

/// The `result` field of an answer's summary line.
fn answer_result(judged: &Result<JudgeResponse, Failure>) -> &'static str {
    match judged {
        Ok(verdict) if verdict.correct => "ok",
        Ok(_) => "wrong",
        Err(Failure::Error) => "error",
        Err(Failure::Deadline) => "deadline",
    }
}

/// Spoken answer: body is mono f32 little-endian PCM at 16 kHz. With `?game=<id>` and a logged-in
/// player, the judged answer is also saved to that game when it is theirs and unfinished.
async fn answer_handler(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Query(query): Query<AnswerQuery>,
    user: Option<auth::AuthUser>,
    body: Bytes,
) -> Result<Json<AnswerResponse>, StatusCode> {
    let deadline = Instant::now() + ANSWER_DEADLINE;
    let q = find_question(&state, &id).await?;
    let audio = stt::decode_f32le(&body);
    if audio.len() > MAX_AUDIO_SECS * stt::SAMPLE_RATE {
        return Err(StatusCode::PAYLOAD_TOO_LARGE);
    }

    let started = Instant::now();
    let (audio_secs, rms) = (audio.len() as f64 / stt::SAMPLE_RATE as f64, stt::rms(&audio));
    let mut stages = Stages::default();
    // one summary line per answer, on failure too; what the player said stays out of the logs (ADR 0027)
    let summary = |stages: &Stages, result: &str| {
        tracing::info!(
            q = %q.id,
            question = %q.question,
            audio = rounded(audio_secs, 1),
            rms = rounded(f64::from(rms), 3),
            transcribe = stages.transcribe.map(secs),
            verdict = stages.verdict.map(secs),
            explain = stages.explain.map(secs),
            total = secs(started.elapsed()),
            result,
            "{ANSWER_LINE}"
        )
    };
    let transcript = match state.stt.transcribe(audio, whisper_prompt(&q)).await {
        Ok(transcript) => transcript,
        Err(e) => {
            tracing::error!("transcription failed: {e:#}");
            summary(&stages, "error");
            return Err(StatusCode::INTERNAL_SERVER_ERROR);
        }
    };
    stages.transcribe = Some(started.elapsed());

    let judged = judge(&state, &q, &transcript, deadline, &mut stages).await;
    summary(&stages, answer_result(&judged));
    let verdict = judged?;
    if let (Some(auth::AuthUser(user_id)), Some(game_id)) = (user, query.game) {
        // the player still gets the verdict when saving fails
        match db::save_answer(&state.db, user_id, game_id, &q, &transcript, verdict.correct).await {
            Ok(true) => {}
            Ok(false) => tracing::warn!("answer not saved: game {game_id} is not user {user_id}'s or is finished"),
            Err(e) => tracing::error!("cannot save answer to game {game_id}: {e}"),
        }
    }
    Ok(Json(AnswerResponse { transcript, verdict }))
}

/// Saves a logged-in player's report about their last answer to the database, with the recording as a WAV file.
/// The question and its expected answer come from the database, not from the request.
async fn report_handler(
    State(state): State<Arc<AppState>>,
    auth::AuthUser(user_id): auth::AuthUser,
    Json(req): Json<ReportRequest>,
) -> Result<StatusCode, StatusCode> {
    check_report(&req)?;
    let q = find_question(&state, &req.question_id).await?;
    let report = db::NewReport {
        question: &q,
        user_id,
        transcript: req.transcript.as_deref(),
        correct: req.correct,
        explanation: req.explanation.as_deref(),
        note: req.note.trim(),
        audio: (!req.audio.is_empty()).then(|| stt::wav_f32(&req.audio)),
    };
    let id = db::save_report(&state.db, report).await.map_err(internal_error)?;
    tracing::info!("report {id} saved about question {} by user {user_id}", q.id);
    Ok(StatusCode::CREATED)
}

/// 400 for a blank note, 413 when a text or the recording is longer than its limit.
fn check_report(req: &ReportRequest) -> Result<(), StatusCode> {
    if req.note.trim().is_empty() {
        return Err(StatusCode::BAD_REQUEST);
    }
    let too_long = |text: Option<&str>, max: usize| text.is_some_and(|t| t.chars().count() > max);
    if too_long(Some(&req.note), MAX_REPORT_NOTE_CHARS)
        || too_long(req.transcript.as_deref(), MAX_REPORT_TEXT_CHARS)
        || too_long(req.explanation.as_deref(), MAX_REPORT_TEXT_CHARS)
        || req.audio.len() > MAX_AUDIO_SECS * stt::SAMPLE_RATE
    {
        return Err(StatusCode::PAYLOAD_TOO_LARGE);
    }
    Ok(())
}

/// The summary's explanations of a finished game's wrong answers, in the order asked; `null` for one that isn't
/// ready yet, whose question is gone, or that the LLM could not explain (ADR 0049). Never waits for the LLM: what isn't
/// in the text cache yet is queued as a background job while the client hasn't queued too many (ADR 0050), and the
/// frontend asks again for what is still missing. With `game` and a logged-in player, each explanation found is also
/// saved to that game's answer, when it is theirs.
async fn explanations_handler(
    State(state): State<Arc<AppState>>,
    user: Option<auth::AuthUser>,
    headers: HeaderMap,
    Json(req): Json<ExplanationsRequest>,
) -> Result<Json<Vec<Option<Mistake>>>, StatusCode> {
    if req.answers.len() as i64 > MAX_ROUND_SIZE {
        return Err(StatusCode::BAD_REQUEST);
    }
    if req.answers.iter().any(|a| a.transcript.chars().count() > MAX_EXPLAINED_TRANSCRIPT_CHARS) {
        return Err(StatusCode::PAYLOAD_TOO_LARGE);
    }
    let save_to = user.zip(req.game);
    let (mut found, mut missing) = (Vec::with_capacity(req.answers.len()), Vec::new());
    for WrongAnswer { question_id, transcript } in req.answers {
        let Some(q) = db::get_question(&state.db, &question_id).await.map_err(internal_error)? else {
            found.push(None);
            continue;
        };
        let Some(mistake) = mistake_if_ready(state.judge.as_ref(), state.text_cache.as_ref(), &q, &transcript).await
        else {
            missing.push(prepare::Prep::Explain { question: q, transcript });
            found.push(None);
            continue;
        };
        if let Some((auth::AuthUser(user_id), game_id)) = save_to {
            // the summary still shows it when saving fails
            if let Err(e) = db::save_explanation(&state.db, user_id, game_id, &q.id, &transcript, &mistake).await {
                tracing::error!("cannot save an explanation to game {game_id}: {e}");
            }
        }
        found.push(Some(mistake));
    }
    state.preparer.add(state.explain_limit.admit(limit::client(&headers), missing, Instant::now()));
    Ok(Json(found))
}

/// The judge is the LLM only — if it is unreachable or gives no verdict by `deadline` the answer cannot be judged
/// (503). Puts the time the verdict and the correct-answer sentence took into `stages`.
async fn judge(
    state: &Arc<AppState>,
    q: &Question,
    answer: &str,
    deadline: Instant,
    stages: &mut Stages,
) -> Result<JudgeResponse, Failure> {
    let grade = if answer.trim().is_empty() {
        Grade::Wrong
    } else {
        let verdict = {
            let (state, q, answer) = (state.clone(), q.clone(), answer.to_string());
            async move {
                let _waiting = state.preparer.verdict();
                ask_judge(state.judge.as_ref(), &q, &answer).await
            }
        };
        let started = Instant::now();
        let verdict = in_background_until(deadline, verdict).await;
        stages.verdict = verdict.is_some().then(|| started.elapsed());
        match verdict {
            Some(Ok(grade)) => grade,
            Some(Err(e)) => {
                tracing::error!("LLM unavailable: {e:#}");
                return Err(Failure::Error);
            }
            None => {
                tracing::warn!("no verdict within {ANSWER_DEADLINE:?} of the request");
                return Err(Failure::Deadline);
            }
        }
    };
    // the verdict stands without the explanation — the player still hears the correct answer
    let explanation = if grade == Grade::Correct || answer.trim().is_empty() {
        None
    } else {
        let fact = {
            let (state, q) = (state.clone(), q.clone());
            async move {
                let _waiting = state.preparer.verdict();
                explain_mistake(state.judge.as_ref(), state.text_cache.as_ref(), &q).await
            }
        };
        let started = Instant::now();
        let fact = in_background_until(deadline, fact).await;
        stages.explain = fact.is_some().then(|| started.elapsed());
        match fact {
            Some(Ok(fact)) => Some(explanation(&fact, grade)).filter(|t| !t.is_empty()),
            Some(Err(e)) => {
                tracing::warn!("explanation failed: {e:#}");
                None
            }
            None => {
                tracing::warn!("no explanation within {ANSWER_DEADLINE:?} of the request, left out");
                None
            }
        }
    };
    Ok(JudgeResponse { correct: grade == Grade::Correct, expected: q.answer.clone(), explanation })
}

/// Runs `work` as its own task, in the current request, and waits for it until `deadline`; `None` past it (or if the
/// task panicked). The task goes on after that, so a late LLM reply still reaches the text cache for the next request,
/// and a job's wait for its reply ends normally.
async fn in_background_until<T: Send + 'static>(
    deadline: Instant,
    work: impl std::future::Future<Output = T> + Send + 'static,
) -> Option<T> {
    tokio::time::timeout_at(deadline, tokio::spawn(logging::in_this_request(work))).await.ok()?.ok()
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

/// The summary's explanation of a wrong answer (ADR 0049).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Mistake {
    /// Why the answer is wrong, and the correct answer with a fact to remember it by.
    pub explanation: String,
    /// The title of a Polish Wikipedia article about the subject, as the model wrote it: the frontend links a search
    /// for it, never a URL the model wrote.
    pub article: String,
}

#[derive(Deserialize)]
struct Speakable {
    text: String,
}

async fn ask_judge(judge: &dyn Judge, q: &Question, answer: &str) -> anyhow::Result<Grade> {
    let schema = object_schema("verdict", serde_json::json!({ "type": "string", "enum": GRADES }));
    let prompt = judge_prompt(q, answer);
    Ok(llm_json::<Verdict>(judge, Purpose::Verdict, &prompt, schema, VERDICT_MAX_TOKENS).await?.verdict)
}

/// One sentence stating the correct answer.
async fn explain_mistake(judge: &dyn Judge, cache: &dyn TextCache, q: &Question) -> anyhow::Result<String> {
    let schema = string_schema("sentence");
    let prompt = fact_prompt(q);
    Ok(cached_llm_json::<Sentence>(judge, cache, Purpose::Fact, &prompt, schema, FACT_MAX_TOKENS).await?.sentence)
}

/// Why the player's `answer` to `q` was wrong, with the correct answer, and a Polish Wikipedia article to read
/// (ADR 0049). It depends on what the player said, so it is cached by question and transcript.
async fn explain_answer(judge: &dyn Judge, cache: &dyn TextCache, q: &Question, answer: &str)
    -> anyhow::Result<Mistake> {
    let prompt = explain_prompt(q, answer);
    cached_llm_json::<Mistake>(judge, cache, Purpose::Explain, &prompt, mistake_schema(), EXPLAIN_MAX_TOKENS).await
}

/// `explain_answer` when it is already in the text cache; `None` without asking the LLM otherwise.
async fn mistake_if_ready(judge: &dyn Judge, cache: &dyn TextCache, q: &Question, answer: &str) -> Option<Mistake> {
    let key = cache::key(judge.model(), &explain_prompt(q, answer), &mistake_schema());
    cached_json::<Mistake>(cache, &key).await
}

fn explanation(fact: &str, grade: Grade) -> String {
    if grade == Grade::TooGeneral && !fact.is_empty() { format!("{TOO_GENERAL_PREFIX}{fact}") } else { fact.to_string() }
}

/// Prepares the texts of every question that aren't in the text cache yet, behind every other text (ADR 0039).
/// Unless `always`, only when this model and these prompts weren't backfilled before: the cache then holds the
/// `backfill_marker`, written once every question was tried (ADR 0040). A question the LLM could not prepare is not
/// tried again on the next start, which would only fail again and start the judge for it; it is prepared when picked
/// or saved, or by a backfill by hand.
async fn backfill(state: &AppState, always: bool) {
    let marker = backfill_marker(state.judge.model());
    if !always {
        match state.text_cache.get(&marker).await {
            Ok(Some(_)) => return,
            Ok(None) => {}
            Err(e) => tracing::warn!("cannot read the backfill marker, backfilling anyway: {e:#}"),
        }
    }
    let questions = match db::all_questions(&state.db).await {
        Ok(questions) => questions,
        Err(e) => return tracing::error!("cannot read the questions to backfill: {e}"),
    };
    tracing::info!("backfill: preparing the uncached texts of {} questions", questions.len());
    match state.preparer.backfill(questions).await {
        0 => {}
        failed => tracing::warn!("backfill: {failed} questions could not be prepared; they are prepared when picked"),
    }
    match state.text_cache.put(&marker, BACKFILL_DONE.to_string()).await {
        Ok(()) => tracing::info!("backfill: done"),
        Err(e) => tracing::warn!("backfill: done, but cannot save the marker: {e:#}"),
    }
}

/// Starts `backfill` of every question in the background.
fn start_backfill(state: Arc<AppState>) {
    tokio::spawn(async move { backfill(&state, true).await });
}

/// What the cache holds under the `backfill_marker`.
const BACKFILL_DONE: &str = "done";

/// A cache key that changes with whatever changes every prepared text's key: the model, the prompts and the schemas.
fn backfill_marker(model: &str) -> String {
    let empty = Question { id: String::new(), question: String::new(), answer: String::new() };
    let prompts = [fact_prompt(&empty), speakable_prompt("")].join("\0");
    cache::key(model, &prompts, &serde_json::json!({ "backfill": [string_schema("sentence"), speakable_schema()] }))
}

/// Text rewritten by the LLM into the words to say.
async fn speakable(judge: &dyn Judge, cache: &dyn TextCache, text: &str) -> anyhow::Result<String> {
    let max_tokens = speakable_max_tokens(text);
    let (prompt, schema) = (speakable_prompt(text), speakable_schema());
    Ok(cached_llm_json::<Speakable>(judge, cache, Purpose::Speech, &prompt, schema, max_tokens).await?.text)
}

/// The reply limit of a speech rewrite, which grows with the text's length in characters.
fn speakable_max_tokens(text: &str) -> u32 {
    let chars = u32::try_from(text.chars().count()).unwrap_or(u32::MAX);
    chars.saturating_mul(SPEAKABLE_TOKENS_PER_CHAR).saturating_add(SPEAKABLE_BASE_TOKENS).min(SPEAKABLE_MAX_TOKENS)
}

/// `speakable` when it is already in the text cache; `None` without asking the LLM otherwise.
async fn speakable_if_ready(judge: &dyn Judge, cache: &dyn TextCache, text: &str) -> Option<String> {
    let key = cache::key(judge.model(), &speakable_prompt(text), &speakable_schema());
    Some(cached_json::<Speakable>(cache, &key).await?.text)
}

/// The rewritten text, preceded by every proper name with its spoken spelling. Listing the names first makes
/// the model respell each one; asked for the text alone it left most foreign names as written. Only `text`
/// is read.
fn speakable_schema() -> serde_json::Value {
    let name = serde_json::json!({
        "type": "object",
        "properties": { "word": { "type": "string" }, "spoken": { "type": "string" } },
        "required": ["word", "spoken"],
        "additionalProperties": false
    });
    serde_json::json!({
        "type": "object",
        "properties": { "names": { "type": "array", "items": name }, "text": { "type": "string" } },
        "required": ["names", "text"],
        "additionalProperties": false
    })
}

/// One sentence stating the correct answer. The reference answer is authoritative: the model must not
/// "correct" it from its own knowledge (it once claimed elephant tusks are canines).
fn fact_prompt(q: &Question) -> String {
    let max_chars = MAX_EXPLANATION_CHARS.to_string();
    fill_prompt(FACT_PROMPT, &[("question", &q.question), ("answer", &q.answer), ("max_chars", &max_chars)])
}

fn mistake_schema() -> serde_json::Value {
    let string = serde_json::json!({ "type": "string" });
    serde_json::json!({
        "type": "object",
        "properties": { "explanation": string, "article": string },
        "required": ["explanation", "article"],
        "additionalProperties": false
    })
}

fn explain_prompt(q: &Question, answer: &str) -> String {
    let max_chars = MAX_MISTAKE_CHARS.to_string();
    // the player's words last, so no slot written in them is filled
    let (question, correct) = (("question", q.question.as_str()), ("answer", q.answer.as_str()));
    fill_prompt(EXPLAIN_PROMPT, &[("max_chars", &max_chars), question, correct, ("player_answer", answer)])
}

/// The reference answer goes without its pronunciation hints: the judge compares written forms (ADR 0058).
fn judge_prompt(q: &Question, answer: &str) -> String {
    let correct = hints::without_hints(&q.answer);
    fill_prompt(JUDGE_PROMPT, &[("question", &q.question), ("answer", &correct), ("player_answer", answer)])
}

/// Rewrites text into the words a speech synthesizer should say (numbers as words, foreign names in Polish
/// spelling). Only for speech: what is shown on screen keeps the original text. Pronunciation hints are put in place
/// of their words before the LLM sees the text (ADR 0056).
fn speakable_prompt(text: &str) -> String {
    fill_prompt(SPEAKABLE_PROMPT, &[("text", &hints::with_spoken_hints(text))])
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
/// and never has to pick words out of free text. A reply longer than `max_tokens` is an error.
async fn llm_json<T: serde::de::DeserializeOwned>(
    judge: &dyn Judge,
    purpose: Purpose,
    prompt: &str,
    schema: serde_json::Value,
    max_tokens: u32,
) -> anyhow::Result<T> {
    let content = judge.complete(purpose, prompt.to_string(), schema, max_tokens).await?;
    serde_json::from_str(&content).with_context(|| format!("reply does not match the schema: {content}"))
}

/// `llm_json` for replies that don't depend on the player: the first reply that matches the schema is kept in the
/// text cache and reused (ADR 0008). A cache that fails only costs a model call; a reply cut off by `max_tokens` is
/// an error and isn't cached.
async fn cached_llm_json<T: serde::de::DeserializeOwned>(
    judge: &dyn Judge,
    cache: &dyn TextCache,
    purpose: Purpose,
    prompt: &str,
    schema: serde_json::Value,
    max_tokens: u32,
) -> anyhow::Result<T> {
    let key = cache::key(judge.model(), prompt, &schema);
    if let Some(value) = cached_json(cache, &key).await {
        return Ok(value);
    }
    let content = judge.complete(purpose, prompt.to_string(), schema, max_tokens).await?;
    let value = serde_json::from_str(&content).with_context(|| format!("reply does not match the schema: {content}"))?;
    if let Err(e) = cache.put(&key, content).await {
        tracing::warn!("cannot cache text: {e:#}");
    }
    Ok(value)
}

/// The reply kept under `key`; `None` when there is none, it misses the schema (then it is asked for again) or the
/// cache fails.
async fn cached_json<T: serde::de::DeserializeOwned>(cache: &dyn TextCache, key: &str) -> Option<T> {
    match cache.get(key).await {
        Ok(Some(content)) => match serde_json::from_str(&content) {
            Ok(value) => Some(value),
            Err(e) => {
                tracing::warn!("cached text {key} does not match the schema: {e}");
                None
            }
        },
        Ok(None) => None,
        Err(e) => {
            tracing::warn!("text cache unavailable: {e:#}");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(note: &str) -> ReportRequest {
        ReportRequest {
            question_id: "a1".into(),
            transcript: Some("dzień dobry".into()),
            correct: Some(false),
            explanation: None,
            note: note.into(),
            audio: vec![0.0; stt::SAMPLE_RATE],
        }
    }

    #[test]
    fn a_speech_rewrites_reply_limit_grows_with_its_text_up_to_a_cap() {
        assert_eq!(speakable_max_tokens(""), SPEAKABLE_BASE_TOKENS);
        // characters, not bytes
        assert_eq!(speakable_max_tokens("żółw"), SPEAKABLE_BASE_TOKENS + 4 * SPEAKABLE_TOKENS_PER_CHAR);
        assert_eq!(speakable_max_tokens(&"a".repeat(MAX_TTS_CHARS)), SPEAKABLE_MAX_TOKENS);
    }

    #[test]
    fn a_report_is_accepted_up_to_its_limits() {
        assert_eq!(check_report(&report("powiedziałem żeromski")), Ok(()));
        let mut longest = report(&"ż".repeat(MAX_REPORT_NOTE_CHARS));
        longest.transcript = Some("a".repeat(MAX_REPORT_TEXT_CHARS));
        longest.explanation = Some("a".repeat(MAX_REPORT_TEXT_CHARS));
        longest.audio = vec![0.0; MAX_AUDIO_SECS * stt::SAMPLE_RATE];
        assert_eq!(check_report(&longest), Ok(()));
    }

    #[test]
    fn a_report_with_a_blank_note_is_a_bad_request() {
        assert_eq!(check_report(&report("")), Err(StatusCode::BAD_REQUEST));
        assert_eq!(check_report(&report(" \n ")), Err(StatusCode::BAD_REQUEST));
    }

    #[test]
    fn a_report_over_any_limit_is_too_large() {
        assert_eq!(check_report(&report(&"a".repeat(MAX_REPORT_NOTE_CHARS + 1))), Err(StatusCode::PAYLOAD_TOO_LARGE));
        let mut r = report("x");
        r.transcript = Some("a".repeat(MAX_REPORT_TEXT_CHARS + 1));
        assert_eq!(check_report(&r), Err(StatusCode::PAYLOAD_TOO_LARGE));
        let mut r = report("x");
        r.explanation = Some("a".repeat(MAX_REPORT_TEXT_CHARS + 1));
        assert_eq!(check_report(&r), Err(StatusCode::PAYLOAD_TOO_LARGE));
        let mut r = report("x");
        r.audio = vec![0.0; MAX_AUDIO_SECS * stt::SAMPLE_RATE + 1];
        assert_eq!(check_report(&r), Err(StatusCode::PAYLOAD_TOO_LARGE));
    }

    fn tour_de_ski() -> Question {
        Question {
            id: String::new(),
            question: "Tour de Ski to turniej w której dyscyplinie?".into(),
            answer: "w biegach narciarskich".into(),
        }
    }

    #[test]
    fn a_public_question_has_no_answer() {
        let json = serde_json::to_string(&PublicQuestion::from(tour_de_ski())).unwrap();
        assert!(!json.contains("answer") && !json.contains(&tour_de_ski().answer), "{json}");
    }

    #[test]
    fn comma_list_splits_on_commas_trims_and_skips_empty_items() {
        assert_eq!(comma_list(" sport , historia,,  ,Polska "), vec!["sport", "historia", "Polska"]);
        assert!(comma_list("").is_empty());
        assert!(comma_list(" , ").is_empty());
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
        let explain = explain_prompt(&q, "");
        for p in [fact_prompt(&q), judge_prompt(&q, "narciarstwo"), speakable_prompt("w XX wieku"), explain] {
            for slot in ["{question}", "{answer}", "{player_answer}", "{max_chars}", "{text}"] {
                assert!(!p.contains(slot), "{slot} left in: {p}");
            }
        }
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
    fn explain_prompt_ends_with_the_players_answer_as_said() {
        let p = explain_prompt(&tour_de_ski(), "skoki {question}");
        assert!(p.contains(&format!("najwyżej {MAX_MISTAKE_CHARS} znaków")));
        assert!(p.ends_with(
            "<question>Tour de Ski to turniej w której dyscyplinie?</question>\n\
             <correct_answer>w biegach narciarskich</correct_answer>\n\
             <player_answer>skoki {question}</player_answer>\n"
        ));
    }

    #[test]
    fn only_explanations_among_background_jobs_have_the_judge_prompt_read_again() {
        assert!(background_reads_judge_prompt_again(Purpose::Explain));
        for purpose in [Purpose::Fact, Purpose::Speech] {
            assert!(!background_reads_judge_prompt_again(purpose));
            assert!(foreground_reads_judge_prompt_again(purpose));
        }
        assert!(!foreground_reads_judge_prompt_again(Purpose::Verdict));
    }

    #[sqlx::test]
    async fn explanations_come_from_the_cache_and_the_rest_are_queued(pool: sqlx::PgPool) {
        sqlx::query("INSERT INTO questions (id, question, answer) VALUES ('q1', 'Stolica Francji?', 'Paryż')")
            .execute(&pool)
            .await
            .unwrap();
        let state = test_state(pool);
        let ask = |answers: &[(&str, &str)]| {
            let answer = |&(id, said): &(&str, &str)| WrongAnswer { question_id: id.into(), transcript: said.into() };
            let req = ExplanationsRequest { game: None, answers: answers.iter().map(answer).collect() };
            explanations_handler(State(state.clone()), None, HeaderMap::new(), Json(req))
        };
        let Json(found) = ask(&[("q1", "Lyon"), ("gone", "x")]).await.unwrap();
        assert_eq!(found, vec![None, None]);
        let q = find_question(&state, "q1").await.unwrap();
        assert!(state.preparer.is_waiting(&prepare::Prep::Explain { question: q.clone(), transcript: "Lyon".into() }));

        let mistake = Mistake { explanation: "Lyon nie jest stolicą.".into(), article: "Paryż".into() };
        let key = cache::key(state.judge.model(), &explain_prompt(&q, "Lyon"), &mistake_schema());
        state.text_cache.put(&key, serde_json::to_string(&mistake).unwrap()).await.unwrap();
        let Json(found) = ask(&[("q1", "Lyon"), ("q1", "Marsylia")]).await.unwrap();
        assert_eq!(found, vec![Some(mistake), None]);

        let too_long = "a".repeat(MAX_EXPLAINED_TRANSCRIPT_CHARS + 1);
        assert_eq!(ask(&[("q1", &too_long)]).await.unwrap_err(), StatusCode::PAYLOAD_TOO_LARGE);
        let too_many = vec![("q1", "x"); MAX_ROUND_SIZE as usize + 1];
        assert_eq!(ask(&too_many).await.unwrap_err(), StatusCode::BAD_REQUEST);
    }

    #[sqlx::test]
    async fn over_its_limit_a_client_gets_cached_explanations_and_queues_nothing(pool: sqlx::PgPool) {
        sqlx::query("INSERT INTO questions (id, question, answer) VALUES ('q1', 'Stolica Francji?', 'Paryż')")
            .execute(&pool)
            .await
            .unwrap();
        let state = test_state(pool);
        let q = find_question(&state, "q1").await.unwrap();
        let mistake = Mistake { explanation: "Lyon nie jest stolicą.".into(), article: "Paryż".into() };
        let key = cache::key(state.judge.model(), &explain_prompt(&q, "Lyon"), &mistake_schema());
        state.text_cache.put(&key, serde_json::to_string(&mistake).unwrap()).await.unwrap();
        let ask = |client: &str, said: Vec<String>| {
            let address = (limit::VIEWER_ADDRESS_HEADER.parse().unwrap(), client.parse().unwrap());
            let headers = HeaderMap::from_iter([address]);
            let answers = said.into_iter().map(|transcript| WrongAnswer { question_id: "q1".into(), transcript });
            let req = ExplanationsRequest { game: None, answers: answers.collect() };
            explanations_handler(State(state.clone()), None, headers, Json(req))
        };
        let waiting = |said: &str| {
            state.preparer.is_waiting(&prepare::Prep::Explain { question: q.clone(), transcript: said.into() })
        };

        let made_up: Vec<String> = (0..=EXPLAIN_JOBS_PER_CLIENT).map(|i| format!("miasto {i}")).collect();
        let Json(found) = ask("192.0.2.1:1000", made_up.clone()).await.unwrap();
        assert!(found.iter().all(Option::is_none));
        assert!(made_up[..EXPLAIN_JOBS_PER_CLIENT].iter().all(|said| waiting(said)));
        assert!(!waiting(&made_up[EXPLAIN_JOBS_PER_CLIENT]));

        let Json(found) = ask("192.0.2.1:2000", vec!["Lyon".into(), "Marsylia".into()]).await.unwrap();
        assert_eq!(found, vec![Some(mistake), None]);
        assert!(!waiting("Marsylia"));

        let Json(found) = ask("192.0.2.2:1000", vec!["Marsylia".into()]).await.unwrap();
        assert_eq!(found, vec![None]);
        assert!(waiting("Marsylia"));
    }

    #[test]
    fn speakable_prompt_ends_with_the_text_unchanged() {
        assert!(speakable_prompt("Kto rządził w XVI wieku?").ends_with("<input>Kto rządził w XVI wieku?</input>\n"));
    }

    #[test]
    fn speakable_prompt_gets_the_text_with_its_hints_in_place_of_their_words() {
        assert!(speakable_prompt("Skąd jest Miami /Majami/?").ends_with("<input>Skąd jest Majami?</input>\n"));
    }

    #[test]
    fn speakable_schema_asks_for_the_names_before_the_text() {
        let schema = speakable_schema();
        assert_eq!(schema["required"], serde_json::json!(["names", "text"]));
        // the model writes fields in the order the schema lists them
        let keys: Vec<&String> = schema["properties"].as_object().unwrap().keys().collect();
        assert_eq!(keys, ["names", "text"]);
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
        let speech: Speakable =
            serde_json::from_str(r#"{"names": [{"word": "Canberra", "spoken": "Kanberra"}], "text": "To Kanberra."}"#)
                .unwrap();
        assert_eq!(speech.text, "To Kanberra.");
    }

    /// A `SpeechToText` for handler tests, which never transcribe.
    struct NoSpeechToText;

    impl SpeechToText for NoSpeechToText {
        fn transcribe(&self, _: Vec<f32>, _: String) -> services::BoxFuture<'_, anyhow::Result<String>> {
            Box::pin(async { anyhow::bail!("no speech-to-text in tests") })
        }
    }
    #[sqlx::test]
    async fn preparing_speech_queues_only_what_is_not_cached_within_the_clients_limit(pool: sqlx::PgPool) {
        let state = test_state(pool);
        let ask = |client: &str, texts: Vec<String>| {
            let address = (limit::VIEWER_ADDRESS_HEADER.parse().unwrap(), client.parse().unwrap());
            let req = PrepareSpeechRequest { texts };
            prepare_speech_handler(State(state.clone()), HeaderMap::from_iter([address]), Json(req))
        };
        let waiting = |text: &str| state.preparer.is_waiting(&prepare::Prep::Speech(text.into()));
        let key = cache::key(state.judge.model(), &speakable_prompt("Gotowe."), &speakable_schema());
        state.text_cache.put(&key, r#"{"names": [], "text": "Gotowe."}"#.into()).await.unwrap();

        assert_eq!(ask("192.0.2.1:1000", vec!["Gotowe.".into(), "Zasady.".into()]).await, StatusCode::ACCEPTED);
        assert!(waiting("Zasady."));
        assert!(!waiting("Gotowe."));

        let lines: Vec<String> = (0..SPEECH_JOBS_PER_CLIENT).map(|i| format!("Linia {i}.")).collect();
        for chunk in lines.chunks(MAX_PREPARED_TEXTS) {
            assert_eq!(ask("192.0.2.1:1000", chunk.to_vec()).await, StatusCode::ACCEPTED);
        }
        assert!(waiting(&lines[SPEECH_JOBS_PER_CLIENT - 2]));
        assert!(!waiting(&lines[SPEECH_JOBS_PER_CLIENT - 1]), "the client's limit counts the first request too");

        assert_eq!(ask("192.0.2.1:1000", vec![" ".into()]).await, StatusCode::BAD_REQUEST);
        assert_eq!(ask("192.0.2.1:1000", vec!["a".into(); MAX_PREPARED_TEXTS + 1]).await, StatusCode::BAD_REQUEST);
        assert_eq!(ask("192.0.2.1:1000", vec!["a".repeat(MAX_TTS_CHARS + 1)]).await, StatusCode::PAYLOAD_TOO_LARGE);
    }

    /// An `AppState` on `db` for handler tests: a canned judge, no speech-to-text or Piper, and accounts in memory.
    pub(crate) fn test_state(db: sqlx::PgPool) -> Arc<AppState> {
        test_state_with_accounts(db, accounts::MemoryAccounts::default())
    }

    /// `test_state` with `accounts`, a clone of which the test keeps to read the codes.
    pub(crate) fn test_state_with_accounts(db: sqlx::PgPool, accounts: accounts::MemoryAccounts) -> Arc<AppState> {
        Arc::new(AppState {
            db,
            http: reqwest::Client::new(),
            judge: Box::new(CannedJudge("{}")),
            text_cache: Box::<cache::MemoryCache>::default(),
            piper_url: String::new(),
            piper_voice: String::new(),
            stt: Box::new(NoSpeechToText),
            jwt: auth::Jwt::new(b"test secret").unwrap(),
            cookie_secure: false,
            accounts: Box::new(accounts),
            google: None,
            llm_ready: AtomicBool::new(true),
            warm_up: None,
            judge_jobs: None,
            preparer: prepare::Preparer::default(),
            explain_limit: limit::JobLimit::new(EXPLAIN_JOBS_PER_CLIENT, EXPLAIN_JOBS_WINDOW),
        speech_limit: limit::JobLimit::new(SPEECH_JOBS_PER_CLIENT, SPEECH_JOBS_WINDOW),
        })
    }

    #[test]
    fn no_question_is_ready_while_the_judge_is_not_up() {
        assert_eq!(round_ready(3, 100, true), RoundReady { ready: 3, percent: 100 });
        assert_eq!(round_ready(3, 100, false), RoundReady { ready: 0, percent: PERCENT_WITHOUT_JUDGE });
        assert_eq!(round_ready(1, 40, false), RoundReady { ready: 0, percent: 40 });
    }

    #[test]
    fn answer_result_tells_wrong_answers_from_missed_deadlines_and_errors() {
        let verdict = |correct| Ok(JudgeResponse { correct, expected: String::new(), explanation: None });
        assert_eq!(answer_result(&verdict(true)), "ok");
        assert_eq!(answer_result(&verdict(false)), "wrong");
        assert_eq!(answer_result(&Err(Failure::Deadline)), "deadline");
        assert_eq!(answer_result(&Err(Failure::Error)), "error");
        assert_eq!(StatusCode::from(Failure::Deadline), StatusCode::SERVICE_UNAVAILABLE);
    }

    /// A `Judge` that answers every prompt with the same reply.
    struct CannedJudge(&'static str);

    impl Judge for CannedJudge {
        fn complete(&self, _: Purpose, _: String, _: serde_json::Value, _: u32)
            -> services::BoxFuture<'_, anyhow::Result<String>> {
            Box::pin(async move { Ok(self.0.to_string()) })
        }

        fn model(&self) -> &str {
            "canned"
        }
    }

    /// Answers like the LLM would and records the purpose of each call.
    #[derive(Default)]
    struct RecordingJudge(std::sync::Mutex<Vec<Purpose>>);

    impl Judge for RecordingJudge {
        fn complete(&self, purpose: Purpose, _: String, _: serde_json::Value, _: u32)
            -> services::BoxFuture<'_, anyhow::Result<String>> {
            self.0.lock().unwrap().push(purpose);
            Box::pin(async { Ok(r#"{"verdict": "correct", "sentence": "s", "names": [], "text": "t"}"#.to_string()) })
        }

        fn model(&self) -> &str {
            "recording"
        }
    }

    #[tokio::test]
    async fn the_judge_prompt_is_read_again_after_a_job_other_than_a_verdict() {
        let llm = Arc::new(RecordingJudge::default());
        let read_again_after = foreground_reads_judge_prompt_again;
        let judge = KeepsJudgePrompt { llm: llm.clone(), reading: Arc::default(), read_again_after };
        judge.complete(Purpose::Verdict, String::new(), serde_json::json!({}), 1).await.unwrap();
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(*llm.0.lock().unwrap(), [Purpose::Verdict], "the judge prompt was read again after a verdict");
        judge.complete(Purpose::Fact, String::new(), serde_json::json!({}), 1).await.unwrap();
        tokio::time::timeout(Duration::from_secs(5), async {
            while judge.reading.load(Ordering::Relaxed) || llm.0.lock().unwrap().len() < 3 {
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("the judge prompt was not read again");
        assert_eq!(*llm.0.lock().unwrap(), [Purpose::Verdict, Purpose::Fact, Purpose::Verdict]);
    }

    #[tokio::test]
    async fn background_work_is_waited_for_only_until_the_deadline() {
        let deadline = Instant::now() + Duration::from_millis(100);
        assert_eq!(in_background_until(deadline, async { 7 }).await, Some(7));
        let (done, finished) = tokio::sync::oneshot::channel();
        let slow = async move {
            tokio::time::sleep(Duration::from_millis(200)).await;
            let _ = done.send(());
        };
        assert_eq!(in_background_until(deadline, slow).await, None);
        // the work goes on past the deadline
        assert!(finished.await.is_ok());
    }

    #[tokio::test]
    async fn llm_json_reads_the_judges_reply_and_rejects_one_that_does_not_match() {
        let schema = string_schema("sentence");
        let (good, bad) = (CannedJudge(r#"{"sentence": "To Canberra."}"#), CannedJudge(r#"{"text": "To Canberra."}"#));
        let reply = llm_json::<Sentence>(&good, Purpose::Fact, "", schema.clone(), FACT_MAX_TOKENS).await;
        assert_eq!(reply.unwrap().sentence, "To Canberra.");
        assert!(llm_json::<Sentence>(&bad, Purpose::Fact, "", schema, FACT_MAX_TOKENS).await.is_err());
    }

    /// `cached_llm_json` for a correct-answer sentence.
    async fn cached_sentence(judge: &dyn Judge, cache: &dyn TextCache, prompt: &str) -> anyhow::Result<Sentence> {
        cached_llm_json(judge, cache, Purpose::Fact, prompt, string_schema("sentence"), FACT_MAX_TOKENS).await
    }

    /// Answers with a fixed reply and counts the calls.
    struct CountingJudge(&'static str, std::sync::atomic::AtomicUsize);

    impl Judge for CountingJudge {
        fn complete(&self, _: Purpose, _: String, _: serde_json::Value, _: u32)
            -> services::BoxFuture<'_, anyhow::Result<String>> {
            self.1.fetch_add(1, Ordering::Relaxed);
            Box::pin(async move { Ok(self.0.to_string()) })
        }

        fn model(&self) -> &str {
            "counting"
        }
    }

    #[tokio::test]
    async fn cached_llm_json_asks_the_llm_once_per_prompt() {
        let judge = CountingJudge(r#"{"sentence": "To Canberra."}"#, Default::default());
        let cache = cache::MemoryCache::default();
        for _ in 0..2 {
            let reply = cached_sentence(&judge, &cache, "p").await.unwrap();
            assert_eq!(reply.sentence, "To Canberra.");
        }
        assert_eq!(judge.1.load(Ordering::Relaxed), 1);
        cached_sentence(&judge, &cache, "other").await.unwrap();
        assert_eq!(judge.1.load(Ordering::Relaxed), 2);
    }

    #[tokio::test]
    async fn cached_llm_json_keeps_no_reply_that_misses_the_schema() {
        let judge = CountingJudge(r#"{"text": "To Canberra."}"#, Default::default());
        let cache = cache::MemoryCache::default();
        assert!(cached_sentence(&judge, &cache, "p").await.is_err());
        let key = cache::key("counting", "p", &string_schema("sentence"));
        assert_eq!(cache.get(&key).await.unwrap(), None);
    }

    #[tokio::test]
    async fn cached_llm_json_asks_again_when_the_cached_text_misses_the_schema() {
        let judge = CountingJudge(r#"{"sentence": "To Canberra."}"#, Default::default());
        let cache = cache::MemoryCache::default();
        let key = cache::key("counting", "p", &string_schema("sentence"));
        cache.put(&key, "{}".into()).await.unwrap();
        let reply = cached_sentence(&judge, &cache, "p").await.unwrap();
        assert_eq!(reply.sentence, "To Canberra.");
        assert_eq!(cache.get(&key).await.unwrap().as_deref(), Some(r#"{"sentence": "To Canberra."}"#));
    }

    #[tokio::test]
    async fn without_a_frontend_every_other_path_is_a_404() {
        use tower::ServiceExt;
        let app: Router = Router::new().route("/api/questions", get(|| async { "q" }));
        let status = |uri: &'static str| {
            let app = app.clone();
            async move { app.oneshot(axum::http::Request::get(uri).body(axum::body::Body::empty()).unwrap()).await }
        };
        assert_eq!(status("/api/questions").await.unwrap().status(), StatusCode::OK);
        assert_eq!(status("/").await.unwrap().status(), StatusCode::NOT_FOUND);
        assert_eq!(status("/questions").await.unwrap().status(), StatusCode::NOT_FOUND);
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
        let page = get("/questions").await.unwrap();
        assert_eq!(page.status(), StatusCode::OK);
        assert_eq!(page.headers()[header::CACHE_CONTROL], "no-cache");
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
        let q = Question { id: "x".into(), question: "Ile to dwa plus dwa?".into(), answer: "cztery".into() };
        assert_eq!(whisper_prompt(&q), "Ile to dwa plus dwa? cztery");
    }

    #[test]
    fn the_judge_and_whisper_get_the_answer_without_its_hints() {
        let (question, answer) = ("Kto zilustrował „Ferdydurke”?".to_string(), "Bruno Schulz /Szulc/".to_string());
        let q = Question { id: "x".into(), question, answer };
        assert_eq!(whisper_prompt(&q), "Kto zilustrował „Ferdydurke”? Bruno Schulz");
        assert!(judge_prompt(&q, "Schulz").contains("<correct_answer>Bruno Schulz</correct_answer>"));
    }

    #[test]
    fn the_backfill_marker_changes_with_the_model_and_differs_from_the_texts() {
        assert_eq!(backfill_marker("a"), backfill_marker("a"));
        assert_ne!(backfill_marker("a"), backfill_marker("b"));
        assert_ne!(backfill_marker("a"), cache::key("a", &speakable_prompt(""), &speakable_schema()));
    }
}
