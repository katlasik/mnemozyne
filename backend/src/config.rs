//! Every setting the server reads from an environment variable. Loaded once at startup (`Config::load`) and passed to
//! whatever needs it: nothing else in the backend reads the environment.

use anyhow::{bail, anyhow};
use tryphon::{Config as _, ErrorPrintMode, Secret};

use crate::logging::LogFormat;

/// Bielik 4.5B v3.0 Instruct, a small model trained for Polish (8-bit, about 5 GB). Matches the justfile.
const DEFAULT_OLLAMA_MODEL: &str = "SpeakLeash/bielik-4.5b-v3.0-instruct:Q8_0";
/// Matches docker-compose.yml.
const DEFAULT_DATABASE_URL: &str = "postgres://mnemozyne:mnemozyne@localhost:5432/mnemozyne";
const DEFAULT_STATIC_DIR: &str = "frontend/dist";
/// Where the frontend runs in development (`npm run dev`).
const DEFAULT_PUBLIC_URL: &str = "http://localhost:5173";
/// Where `uv tool install piper-tts` puts the interpreter, relative to `$HOME`.
const PIPER_PYTHON_IN_HOME: &str = ".local/share/uv/tools/piper-tts/bin/python";

/// The LLM that judges answers and prepares text for speech.
#[derive(Clone, Debug)]
pub enum Llm {
    /// A local Ollama server (OLLAMA_URL, OLLAMA_MODEL): the default, keeps everything on the machine.
    Ollama { url: String, model: String },
    /// A hosted OpenAI-compatible chat completions API such as Groq (LLM_API_URL, LLM_API_KEY, LLM_API_MODEL),
    /// used instead of Ollama when LLM_API_URL is set. The model must support strict JSON-schema replies.
    Api { url: String, key: Secret<String>, model: String, reasoning_effort: Option<String> },
}

impl Llm {
    pub fn model(&self) -> &str {
        match self {
            Llm::Ollama { model, .. } | Llm::Api { model, .. } => model,
        }
    }
}

/// What this process does (WORKER). The workers are the same binary (ADR 0005): they take jobs from a queue and answer
/// them with the implementations the server uses on one machine.
#[derive(Debug, PartialEq)]
pub enum Mode {
    /// The game server (WORKER unset or empty, the default).
    Server,
    /// Transcribes the jobs on WHISPER_JOBS_URL (`WORKER=whisper`).
    WhisperWorker,
    /// Judges the jobs on JUDGE_JOBS_URL with OLLAMA_URL or the hosted API (`WORKER=judge`).
    JudgeWorker,
    /// Answers the background jobs on PREPARE_JOBS_URL (spoken text made before the game) like the judge worker, with
    /// its own LLM (`WORKER=prepare`, ADR 0030).
    PrepareWorker,
}

/// The SQS queues of ADR 0004, by URL. On one machine none is set and requests stay in the process.
#[derive(Debug)]
pub struct Queues {
    /// Set on the server: transcribe through Whisper workers instead of in the process. Read by the Whisper worker.
    pub whisper_jobs: Option<String>,
    /// Set on the server: judge through judge workers instead of calling the LLM. Read by the judge worker.
    pub judge_jobs: Option<String>,
    /// Set on the server: the background jobs (`prepare`) go to prepare workers, so they don't share the judge workers'
    /// LLM with verdicts (ADR 0030); unset, they go to JUDGE_JOBS_URL. Read by the prepare worker.
    pub prepare_jobs: Option<String>,
    /// The environment (`test`), which names the reply queues: each server creates its own, and workers reply only
    /// to queues with the environment's prefix. Required with either job queue on the server, and on the workers.
    pub env: Option<String>,
}

impl Queues {
    fn any(&self) -> bool {
        self.whisper_jobs.is_some() || self.judge_jobs.is_some() || self.prepare_jobs.is_some() || self.env.is_some()
    }

    /// The start of every reply queue name in the environment (ADR 0004).
    pub fn reply_prefix(&self) -> Option<String> {
        self.env.as_ref().map(|env| format!("mnemozyne-{env}-replies-"))
    }
}

/// The variables exactly as they are read; `Config` is the checked result.
#[derive(Debug, tryphon::Config)]
struct RawConfig {
    #[env("BIND")]
    #[default("127.0.0.1:3000")]
    bind: String,
    #[env("DATABASE_URL")]
    #[default(Secret(DEFAULT_DATABASE_URL.to_string()))]
    database_url: Secret<String>,
    /// `small` is 5× faster than `large-v3-turbo` on a CPU and as accurate once it gets the prompt (ADR 0028).
    #[env("WHISPER_MODEL")]
    #[default("models/ggml-small-q5_1.bin")]
    whisper_model: String,
    /// Beam search is noticeably more accurate than greedy decoding (1) and cheap on clips this short.
    #[env("WHISPER_BEAM")]
    #[default(5)]
    whisper_beam: i32,
    #[env("OLLAMA_URL")]
    #[default("http://localhost:11434")]
    ollama_url: String,
    #[env("OLLAMA_MODEL")]
    #[default(DEFAULT_OLLAMA_MODEL.to_string())]
    ollama_model: String,
    #[env("LLM_API_URL")]
    llm_api_url: Option<String>,
    #[env("LLM_API_KEY")]
    llm_api_key: Option<Secret<String>>,
    #[env("LLM_API_MODEL")]
    llm_api_model: Option<String>,
    #[env("LLM_API_REASONING_EFFORT")]
    llm_api_reasoning_effort: Option<String>,
    #[env("PIPER_URL")]
    #[default("http://127.0.0.1:5005")]
    piper_url: String,
    #[env("PIPER_VOICE")]
    #[default("pl_PL-mc_speech-medium")]
    piper_voice: String,
    #[env("PIPER_PYTHON")]
    piper_python: Option<String>,
    #[env("HOME")]
    home: Option<String>,
    #[env("STATIC_DIR")]
    #[default(DEFAULT_STATIC_DIR.to_string())]
    static_dir: String,
    #[env("TEXT_CACHE_TABLE")]
    text_cache_table: Option<String>,
    #[env("JWT_SECRET")]
    jwt_secret: Option<Secret<String>>,
    #[env("COOKIE_SECURE")]
    #[default(false)]
    cookie_secure: bool,
    #[env("WORKER")]
    worker: Option<String>,
    #[env("WHISPER_JOBS_URL")]
    whisper_jobs_url: Option<String>,
    #[env("JUDGE_JOBS_URL")]
    judge_jobs_url: Option<String>,
    #[env("PREPARE_JOBS_URL")]
    prepare_jobs_url: Option<String>,
    #[env("DEPLOY_ENV")]
    deploy_env: Option<String>,
    /// Set by ECS in every container; the task id names the server's reply queue.
    #[env("ECS_CONTAINER_METADATA_URI_V4")]
    task_metadata_url: Option<String>,
    #[env("LOG_FORMAT")]
    log_format: Option<String>,
    #[env("COGNITO_USER_POOL_ID")]
    cognito_user_pool_id: Option<String>,
    #[env("COGNITO_CLIENT_ID")]
    cognito_client_id: Option<String>,
    #[env("COGNITO_DOMAIN")]
    cognito_domain: Option<String>,
    #[env("COGNITO_GOOGLE")]
    #[default(false)]
    cognito_google: bool,
    #[env("PUBLIC_URL")]
    #[default(DEFAULT_PUBLIC_URL.to_string())]
    public_url: String,
}

/// The Cognito user pool that holds the accounts (ADR 0032).
#[derive(Debug, PartialEq)]
pub struct Cognito {
    pub user_pool_id: String,
    /// The app client, which has no secret.
    pub client_id: String,
    /// Login with Google; `None` = off.
    pub google: Option<Google>,
}

/// Login with Google through the user pool's OAuth endpoints (ADR 0032).
#[derive(Debug, PartialEq)]
pub struct Google {
    /// The pool's domain, e.g. `https://<prefix>.auth.eu-north-1.amazoncognito.com`, with no trailing slash.
    pub cognito_domain: String,
    /// Where players open the app, with no trailing slash; Cognito sends the login back to its callback there.
    pub public_url: String,
}

#[derive(Debug)]
pub struct Config {
    pub bind: String,
    pub database_url: Secret<String>,
    pub whisper_model: String,
    pub whisper_beam: i32,
    pub llm: Llm,
    pub piper_url: String,
    pub piper_voice: String,
    /// Empty = never start Piper.
    pub piper_python: String,
    /// The built frontend; `None` (STATIC_DIR empty) = serve only the API, as on AWS where CloudFront serves the
    /// frontend (ADR 0011).
    pub static_dir: Option<String>,
    /// The DynamoDB table that caches LLM text (ADR 0008); `None` = a cache in memory.
    pub text_cache_table: Option<String>,
    /// Signs login tokens; `None` = a random secret, so every login ends when the server restarts.
    pub jwt_secret: Option<Secret<String>>,
    /// Mark the login cookie `Secure`, so it is only sent over HTTPS. Off by default for local http development.
    pub cookie_secure: bool,
    /// `None` = accounts in memory, which end when the server stops.
    pub cognito: Option<Cognito>,
    pub mode: Mode,
    pub queues: Queues,
    /// ECS's task metadata endpoint; `None` outside ECS.
    pub task_metadata_url: Option<String>,
    pub log_format: LogFormat,
}

/// An empty variable counts as unset.
fn non_empty(v: Option<String>) -> Option<String> {
    v.filter(|v| !v.is_empty())
}

impl Config {
    /// Reads the environment; fails with one error naming every bad variable.
    pub fn load() -> anyhow::Result<Self> {
        let raw = RawConfig::load()
            .map_err(|e| anyhow!("invalid configuration:\n{}", e.pretty_print(ErrorPrintMode::List)))?;
        Self::from_raw(raw, cfg!(feature = "aws"))
    }

    /// `aws`: built with the `aws` feature, without which the queue settings are refused.
    fn from_raw(raw: RawConfig, aws: bool) -> anyhow::Result<Self> {
        let mode = match non_empty(raw.worker).as_deref() {
            None => Mode::Server,
            Some("whisper") => Mode::WhisperWorker,
            Some("judge") => Mode::JudgeWorker,
            Some("prepare") => Mode::PrepareWorker,
            Some(other) => bail!("WORKER must be whisper, judge, prepare or unset, not {other:?}"),
        };
        let log_format = match non_empty(raw.log_format).as_deref() {
            None | Some("text") => LogFormat::Text,
            Some("json") => LogFormat::Json,
            Some(other) => bail!("LOG_FORMAT must be text, json or unset, not {other:?}"),
        };
        let queues = Queues {
            whisper_jobs: non_empty(raw.whisper_jobs_url),
            judge_jobs: non_empty(raw.judge_jobs_url),
            prepare_jobs: non_empty(raw.prepare_jobs_url),
            env: non_empty(raw.deploy_env),
        };
        if queues.any() && !aws {
            bail!("the job queues (*_JOBS_URL) and DEPLOY_ENV need a build with the aws feature");
        }
        let text_cache_table = non_empty(raw.text_cache_table);
        if text_cache_table.is_some() && !aws {
            bail!("TEXT_CACHE_TABLE needs a build with the aws feature");
        }
        let cognito = match (non_empty(raw.cognito_user_pool_id), non_empty(raw.cognito_client_id)) {
            (None, None) => None,
            (Some(user_pool_id), Some(client_id)) => {
                let google = match (raw.cognito_google, non_empty(raw.cognito_domain)) {
                    (false, _) => None,
                    (true, None) => bail!("COGNITO_GOOGLE is on, so COGNITO_DOMAIN must be set"),
                    (true, Some(domain)) => Some(Google {
                        cognito_domain: domain.trim_end_matches('/').to_string(),
                        public_url: raw.public_url.trim_end_matches('/').to_string(),
                    }),
                };
                Some(Cognito { user_pool_id, client_id, google })
            }
            _ => bail!("COGNITO_USER_POOL_ID and COGNITO_CLIENT_ID go together"),
        };
        if raw.cognito_google && cognito.is_none() {
            bail!("COGNITO_GOOGLE needs COGNITO_USER_POOL_ID");
        }
        if cognito.is_some() && !aws {
            bail!("COGNITO_USER_POOL_ID needs a build with the aws feature");
        }
        let job_queue = queues.whisper_jobs.is_some() || queues.judge_jobs.is_some();
        match mode {
            Mode::Server if job_queue && queues.env.is_none() => bail!("a job queue is set, so DEPLOY_ENV must be too"),
            // background jobs are judge jobs on a queue of their own
            Mode::Server if queues.prepare_jobs.is_some() && queues.judge_jobs.is_none() => {
                bail!("PREPARE_JOBS_URL is set, so JUDGE_JOBS_URL must be too")
            }
            Mode::WhisperWorker | Mode::JudgeWorker | Mode::PrepareWorker if queues.env.is_none() => {
                bail!("a worker needs DEPLOY_ENV")
            }
            Mode::WhisperWorker if queues.whisper_jobs.is_none() => bail!("WORKER=whisper needs WHISPER_JOBS_URL"),
            Mode::JudgeWorker if queues.judge_jobs.is_none() => bail!("WORKER=judge needs JUDGE_JOBS_URL"),
            Mode::PrepareWorker if queues.prepare_jobs.is_none() => bail!("WORKER=prepare needs PREPARE_JOBS_URL"),
            _ => {}
        }
        let llm = match non_empty(raw.llm_api_url) {
            None => Llm::Ollama { url: raw.ollama_url, model: raw.ollama_model },
            Some(url) => {
                let Some(key) = raw.llm_api_key.filter(|k| !k.is_empty()) else {
                    bail!("LLM_API_URL is set, so LLM_API_KEY must be too");
                };
                let Some(model) = non_empty(raw.llm_api_model) else {
                    bail!("LLM_API_URL is set, so LLM_API_MODEL must be too");
                };
                // thinking models would reason before the JSON, which only adds latency; the switch is
                // provider-specific
                let reasoning_effort = non_empty(raw.llm_api_reasoning_effort);
                Llm::Api { url: url.trim_end_matches('/').into(), key, model, reasoning_effort }
            }
        };
        let piper_python = raw
            .piper_python
            .unwrap_or_else(|| format!("{}/{PIPER_PYTHON_IN_HOME}", raw.home.unwrap_or_default()));
        Ok(Self {
            bind: raw.bind,
            database_url: raw.database_url,
            whisper_model: raw.whisper_model,
            whisper_beam: raw.whisper_beam,
            llm,
            piper_url: raw.piper_url,
            piper_voice: raw.piper_voice,
            piper_python,
            static_dir: non_empty(Some(raw.static_dir)),
            text_cache_table,
            jwt_secret: raw.jwt_secret.filter(|s| !s.is_empty()),
            cookie_secure: raw.cookie_secure,
            cognito,
            mode,
            queues,
            task_metadata_url: non_empty(raw.task_metadata_url),
            log_format,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tryphon::env_vars;

    #[test]
    #[env_vars(HOME = "/home/x")]
    fn defaults_use_ollama() {
        let c = Config::load().unwrap();
        assert_eq!(c.whisper_beam, 5);
        assert_eq!(c.bind, "127.0.0.1:3000");
        assert!(!c.cookie_secure);
        assert_eq!(c.log_format, LogFormat::Text);
        assert_eq!(c.piper_python, "/home/x/.local/share/uv/tools/piper-tts/bin/python");
        assert!(matches!(c.llm, Llm::Ollama { ref url, ref model } if url == "http://localhost:11434" && model == DEFAULT_OLLAMA_MODEL));
    }

    #[test]
    #[env_vars(WHISPER_BEAM = "many")]
    fn bad_value_is_reported_by_name() {
        let e = Config::load().unwrap_err().to_string();
        assert!(e.contains("WHISPER_BEAM"), "{e}");
    }

    #[test]
    #[env_vars(LLM_API_URL = "", LLM_API_REASONING_EFFORT = "")]
    fn empty_llm_api_url_means_ollama() {
        assert!(matches!(Config::load().unwrap().llm, Llm::Ollama { .. }));
    }

    #[test]
    #[env_vars(LLM_API_URL = "https://api.example.com/v1/", LLM_API_KEY = "k", LLM_API_MODEL = "m", LLM_API_REASONING_EFFORT = "")]
    fn api_url_selects_hosted_llm_and_empty_effort_is_unset() {
        match Config::load().unwrap().llm {
            Llm::Api { url, model, reasoning_effort, .. } => {
                assert_eq!(url, "https://api.example.com/v1");
                assert_eq!(model, "m");
                assert_eq!(reasoning_effort, None);
            }
            other => panic!("expected the hosted API, got {other:?}"),
        }
    }

    #[test]
    #[env_vars(LLM_API_URL = "https://api.example.com/v1", LLM_API_MODEL = "m")]
    fn api_url_without_key_is_an_error() {
        assert!(Config::load().unwrap_err().to_string().contains("LLM_API_KEY"));
    }

    #[test]
    #[env_vars(LLM_API_URL = "https://api.example.com/v1", LLM_API_KEY = "k")]
    fn api_url_without_model_is_an_error() {
        assert!(Config::load().unwrap_err().to_string().contains("LLM_API_MODEL"));
    }

    #[test]
    #[env_vars(PIPER_PYTHON = "", HOME = "/home/x")]
    fn empty_piper_python_stays_empty() {
        assert_eq!(Config::load().unwrap().piper_python, "");
    }

    #[test]
    #[env_vars(JWT_SECRET = "")]
    fn empty_jwt_secret_is_unset() {
        assert!(Config::load().unwrap().jwt_secret.is_none());
    }

    #[test]
    #[env_vars(COOKIE_SECURE = "true")]
    fn cookie_secure_can_be_turned_on() {
        assert!(Config::load().unwrap().cookie_secure);
    }

    #[test]
    #[env_vars(LOG_FORMAT = "json")]
    fn log_format_can_be_json() {
        assert_eq!(Config::load().unwrap().log_format, LogFormat::Json);
    }

    #[test]
    #[env_vars(LOG_FORMAT = "xml")]
    fn unknown_log_format_is_an_error() {
        let e = Config::load().unwrap_err().to_string();
        assert!(e.contains("LOG_FORMAT"), "{e}");
    }

    fn load_built(aws: bool) -> anyhow::Result<Config> {
        Config::from_raw(RawConfig::load().unwrap(), aws)
    }

    #[test]
    #[env_vars(WORKER = "")]
    fn defaults_run_the_server_with_no_queues() {
        let c = load_built(false).unwrap();
        assert_eq!(c.mode, Mode::Server);
        assert!(!c.queues.any());
    }

    #[test]
    #[env_vars(WORKER = "piper")]
    fn unknown_worker_is_an_error() {
        assert!(load_built(true).unwrap_err().to_string().contains("WORKER"));
    }

    #[test]
    #[env_vars(WHISPER_JOBS_URL = "https://sqs/w", DEPLOY_ENV = "test")]
    fn queues_are_refused_without_the_aws_feature() {
        assert!(load_built(false).unwrap_err().to_string().contains("aws feature"));
        let c = load_built(true).unwrap();
        assert_eq!(c.queues.whisper_jobs.as_deref(), Some("https://sqs/w"));
        assert_eq!(c.queues.judge_jobs, None);
        assert_eq!(c.queues.reply_prefix().as_deref(), Some("mnemozyne-test-replies-"));
    }

    #[test]
    #[env_vars(TEXT_CACHE_TABLE = "mnemozyne-test-text")]
    fn text_cache_table_is_refused_without_the_aws_feature() {
        assert!(load_built(false).unwrap_err().to_string().contains("TEXT_CACHE_TABLE"));
        assert_eq!(load_built(true).unwrap().text_cache_table.as_deref(), Some("mnemozyne-test-text"));
    }

    #[test]
    #[env_vars(TEXT_CACHE_TABLE = "")]
    fn defaults_serve_the_frontend_and_cache_in_memory() {
        let c = load_built(false).unwrap();
        assert_eq!(c.static_dir.as_deref(), Some(DEFAULT_STATIC_DIR));
        assert_eq!(c.text_cache_table, None);
    }

    #[test]
    #[env_vars(COGNITO_USER_POOL_ID = "eu-north-1_x", COGNITO_CLIENT_ID = "c")]
    fn cognito_is_refused_without_the_aws_feature() {
        assert!(load_built(false).unwrap_err().to_string().contains("COGNITO_USER_POOL_ID"));
        let cognito = Cognito { user_pool_id: "eu-north-1_x".into(), client_id: "c".into(), google: None };
        assert_eq!(load_built(true).unwrap().cognito, Some(cognito));
    }

    #[test]
    #[env_vars(COGNITO_USER_POOL_ID = "eu-north-1_x", COGNITO_CLIENT_ID = "")]
    fn cognito_needs_its_client() {
        assert!(load_built(true).unwrap_err().to_string().contains("COGNITO_CLIENT_ID"));
    }

    #[test]
    #[env_vars(
        COGNITO_USER_POOL_ID = "eu-north-1_x",
        COGNITO_CLIENT_ID = "c",
        COGNITO_GOOGLE = "true",
        COGNITO_DOMAIN = "https://x.auth.eu-north-1.amazoncognito.com/",
        PUBLIC_URL = "https://test.example.com/"
    )]
    fn google_comes_back_to_the_public_url() {
        let google = load_built(true).unwrap().cognito.unwrap().google.unwrap();
        assert_eq!(google.cognito_domain, "https://x.auth.eu-north-1.amazoncognito.com");
        assert_eq!(google.public_url, "https://test.example.com");
    }

    #[test]
    #[env_vars(COGNITO_USER_POOL_ID = "eu-north-1_x", COGNITO_CLIENT_ID = "c", COGNITO_GOOGLE = "true", COGNITO_DOMAIN = "")]
    fn google_needs_the_cognito_domain() {
        assert!(load_built(true).unwrap_err().to_string().contains("COGNITO_DOMAIN"));
    }

    #[test]
    #[env_vars(COGNITO_USER_POOL_ID = "", COGNITO_CLIENT_ID = "", COGNITO_GOOGLE = "true")]
    fn google_needs_cognito() {
        assert!(load_built(true).unwrap_err().to_string().contains("COGNITO_GOOGLE"));
    }

    #[test]
    #[env_vars(COGNITO_USER_POOL_ID = "", COGNITO_CLIENT_ID = "")]
    fn defaults_keep_accounts_in_memory() {
        assert_eq!(load_built(false).unwrap().cognito, None);
    }

    #[test]
    #[env_vars(STATIC_DIR = "")]
    fn empty_static_dir_serves_only_the_api() {
        assert_eq!(Config::load().unwrap().static_dir, None);
    }

    #[test]
    #[env_vars(JUDGE_JOBS_URL = "https://sqs/j", DEPLOY_ENV = "")]
    fn server_with_a_job_queue_needs_the_environment() {
        assert!(load_built(true).unwrap_err().to_string().contains("DEPLOY_ENV"));
    }

    #[test]
    #[env_vars(WORKER = "judge", WHISPER_JOBS_URL = "https://sqs/w", DEPLOY_ENV = "test")]
    fn worker_needs_its_job_queue() {
        assert!(load_built(true).unwrap_err().to_string().contains("JUDGE_JOBS_URL"));
    }

    #[test]
    #[env_vars(WORKER = "prepare", JUDGE_JOBS_URL = "https://sqs/j", DEPLOY_ENV = "test")]
    fn prepare_worker_needs_its_own_job_queue() {
        assert!(load_built(true).unwrap_err().to_string().contains("PREPARE_JOBS_URL"));
    }

    #[test]
    #[env_vars(WORKER = "prepare", PREPARE_JOBS_URL = "https://sqs/p", DEPLOY_ENV = "test")]
    fn prepare_worker_reads_the_prepare_queue() {
        let c = load_built(true).unwrap();
        assert_eq!(c.mode, Mode::PrepareWorker);
        assert_eq!(c.queues.prepare_jobs.as_deref(), Some("https://sqs/p"));
    }

    #[test]
    #[env_vars(WORKER = "", PREPARE_JOBS_URL = "https://sqs/p", DEPLOY_ENV = "test")]
    fn server_with_a_prepare_queue_needs_the_judge_queue() {
        assert!(load_built(true).unwrap_err().to_string().contains("JUDGE_JOBS_URL"));
        assert!(load_built(false).unwrap_err().to_string().contains("aws feature"));
    }

    #[test]
    #[env_vars(WORKER = "whisper", WHISPER_JOBS_URL = "https://sqs/w", DEPLOY_ENV = "")]
    fn worker_needs_the_environment_to_check_where_it_replies() {
        assert!(load_built(true).unwrap_err().to_string().contains("DEPLOY_ENV"));
    }

    #[test]
    #[env_vars(
        DATABASE_URL = "postgres://u:hidden1@db/m",
        LLM_API_URL = "u",
        LLM_API_KEY = "hidden2",
        LLM_API_MODEL = "m",
        JWT_SECRET = "hidden3"
    )]
    fn secrets_stay_out_of_debug_output() {
        let shown = format!("{:?}", Config::load().unwrap());
        assert!(!shown.contains("hidden"), "{shown}");
    }
}
