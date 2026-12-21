//! Every setting the server reads from an environment variable. Loaded once at startup (`Config::load`) and passed to
//! whatever needs it: nothing else in the backend reads the environment.

use anyhow::{bail, anyhow};
use tryphon::{Config as _, ErrorPrintMode, Secret};

/// Bielik 4.5B v3.0 Instruct, a small model trained for Polish (8-bit, about 5 GB). Matches the justfile.
const DEFAULT_OLLAMA_MODEL: &str = "SpeakLeash/bielik-4.5b-v3.0-instruct:Q8_0";
/// Matches docker-compose.yml.
const DEFAULT_DATABASE_URL: &str = "postgres://mnemozyne:mnemozyne@localhost:5432/mnemozyne";
const DEFAULT_STATIC_DIR: &str = "frontend/dist";
/// Where `uv tool install piper-tts` puts the interpreter, relative to `$HOME`.
const PIPER_PYTHON_IN_HOME: &str = ".local/share/uv/tools/piper-tts/bin/python";

/// The LLM that judges answers and prepares text for speech.
#[derive(Debug)]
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

/// The variables exactly as they are read; `Config` is the checked result.
#[derive(Debug, tryphon::Config)]
struct RawConfig {
    #[env("BIND")]
    #[default("127.0.0.1:3000")]
    bind: String,
    #[env("DATABASE_URL")]
    #[default(Secret(DEFAULT_DATABASE_URL.to_string()))]
    database_url: Secret<String>,
    #[env("WHISPER_MODEL")]
    #[default("models/ggml-large-v3-turbo-q5_0.bin")]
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
    #[env("JWT_SECRET")]
    jwt_secret: Option<Secret<String>>,
    #[env("COOKIE_SECURE")]
    #[default(false)]
    cookie_secure: bool,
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
    pub static_dir: String,
    /// Signs login tokens; `None` = a random secret, so every login ends when the server restarts.
    pub jwt_secret: Option<Secret<String>>,
    /// Mark the login cookie `Secure`, so it is only sent over HTTPS. Off by default for local http development.
    pub cookie_secure: bool,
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
        Self::from_raw(raw)
    }

    fn from_raw(raw: RawConfig) -> anyhow::Result<Self> {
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
            static_dir: raw.static_dir,
            jwt_secret: raw.jwt_secret.filter(|s| !s.is_empty()),
            cookie_secure: raw.cookie_secure,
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
