//! The replaceable services the game reaches through traits (ADR 0005): configuration picks the implementation, and
//! game code never sees whisper.cpp or an HTTP client. On one machine they run in or next to the server.

use std::{future::Future, pin::Pin, time::SystemTime};

use serde::{Deserialize, Serialize};

/// A future the traits return, so they can be used as `dyn` objects behind `Arc`.
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Turns a recorded answer into text.
pub trait SpeechToText: Send + Sync {
    /// `audio` is mono f32 PCM at `stt::SAMPLE_RATE`; `hint` is Whisper's initial prompt (see `whisper_prompt`).
    fn transcribe(&self, audio: Vec<f32>, hint: String) -> BoxFuture<'_, anyhow::Result<String>>;
}

/// What an LLM call is for, so the judge worker's line for the job says which kind it was (ADR 0027).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Purpose {
    /// Judging a player's answer.
    Verdict,
    /// The sentence stating the correct answer.
    Fact,
    /// Why the player's answer was wrong, for the game summary.
    Explain,
    /// Rewriting a line into the words to say.
    Speech,
    /// Suggesting tags for questions (questions page).
    Tags,
    /// Checking a question draft (questions page).
    Check,
    /// Suggesting rephrasings of a question draft (questions page).
    Rephrase,
    /// Telling whom a multiplayer chooser named (ADR 0054).
    Choice,
    /// A job from a server that doesn't say, or names a purpose this one doesn't know yet.
    #[default]
    #[serde(other)]
    Unknown,
}

impl Purpose {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Verdict => "verdict",
            Self::Fact => "fact",
            Self::Explain => "explain",
            Self::Speech => "speech",
            Self::Tags => "tags",
            Self::Check => "check",
            Self::Rephrase => "rephrase",
            Self::Choice => "choice",
            Self::Unknown => "llm",
        }
    }
}

/// The LLM: judges answers, rewrites lines for speech and writes explanations (ADR 0002, 0007).
pub trait Judge: Send + Sync {
    /// One chat turn with `prompt` whose reply is constrained to the JSON `schema`; returns the reply as it came.
    /// A reply longer than `max_tokens` is an error, so a model stuck repeating itself can't hold the judge worker
    /// for minutes.
    fn complete(&self, purpose: Purpose, prompt: String, schema: serde_json::Value, max_tokens: u32)
        -> BoxFuture<'_, anyhow::Result<String>>;

    /// The model's name, for logs.
    fn model(&self) -> &str;
}

/// A message taken from a queue; `receipt` deletes it once it has been handled.
pub struct Received {
    pub body: String,
    pub receipt: String,
    /// When it was sent, for how long it waited in the queue; `None` when the queue doesn't say.
    pub sent_at: Option<SystemTime>,
}

/// Queues that carry Whisper and judge jobs and their replies (ADR 0004): SQS on AWS, in memory in tests. A queue is
/// named by its URL.
pub trait JobQueue: Send + Sync {
    fn send<'a>(&'a self, queue: &'a str, body: String) -> BoxFuture<'a, anyhow::Result<()>>;

    /// Waits (long polling) for up to `max` messages; an empty list when none came. A message taken and not deleted
    /// comes back after the queue's visibility timeout.
    fn receive<'a>(&'a self, queue: &'a str, max: usize) -> BoxFuture<'a, anyhow::Result<Vec<Received>>>;

    fn delete<'a>(&'a self, queue: &'a str, receipt: String) -> BoxFuture<'a, anyhow::Result<()>>;

    /// Creates the reply queue `name`, tagged with the environment `env`, and returns its URL. Its messages live
    /// 5 minutes, and a receive waits up to 20 s for one (ADR 0004).
    fn create_reply_queue<'a>(&'a self, name: &'a str, env: &'a str) -> BoxFuture<'a, anyhow::Result<String>>;

    /// Deletes a queue; one that is already gone counts as deleted.
    fn delete_queue<'a>(&'a self, queue: &'a str) -> BoxFuture<'a, anyhow::Result<()>>;
}

/// LLM text that doesn't depend on the player (spoken forms, explanations), kept so it is generated once (ADR 0008):
/// DynamoDB on AWS, in memory elsewhere. Keys come from `cache::key`.
pub trait TextCache: Send + Sync {
    /// `None` when nothing is stored under `key`.
    fn get<'a>(&'a self, key: &'a str) -> BoxFuture<'a, anyhow::Result<Option<String>>>;

    fn put<'a>(&'a self, key: &'a str, text: String) -> BoxFuture<'a, anyhow::Result<()>>;
}

/// Why the account service turned a request down; the player can fix each of these.
#[derive(Debug, PartialEq)]
pub enum Refusal {
    /// Another account has this e-mail.
    EmailTaken,
    /// The password breaks the service's password rule.
    WeakPassword,
    /// The e-mail or the password is wrong; the service doesn't say which.
    WrongCredentials,
    /// The password is right, but the address isn't confirmed yet.
    NotConfirmed,
    /// The code from the mail is wrong or expired.
    InvalidCode,
}

/// What the account service did, or why it refused; the outer error is a failure of the service itself.
pub type AccountResult<T> = anyhow::Result<Result<T, Refusal>>;

/// Players' e-mails and passwords, the mailed codes that confirm an address or reset a password (ADR 0035): Cognito
/// on AWS, in memory elsewhere. An account is named by the service's own id for it (Cognito's username), which
/// `users.account` keeps; the player's name and games stay in Postgres.
pub trait Accounts: Send + Sync {
    /// Creates an unconfirmed account and mails it a confirmation code; the new account's id.
    fn sign_up<'a>(&'a self, email: &'a str, password: &'a str) -> BoxFuture<'a, AccountResult<String>>;

    /// Confirms the address with the mailed code; an address that already is confirmed counts as done.
    fn confirm<'a>(&'a self, email: &'a str, code: &'a str) -> BoxFuture<'a, AccountResult<()>>;

    /// Mails a new confirmation code if the account exists and is unconfirmed; tells nothing either way.
    fn resend_code<'a>(&'a self, email: &'a str) -> BoxFuture<'a, anyhow::Result<()>>;

    /// The account's id when the password is right and the address confirmed.
    fn log_in<'a>(&'a self, email: &'a str, password: &'a str) -> BoxFuture<'a, AccountResult<String>>;

    /// Mails a password reset code if the account exists; tells nothing either way.
    fn forgot_password<'a>(&'a self, email: &'a str) -> BoxFuture<'a, anyhow::Result<()>>;

    /// Sets a new password with the mailed code, which also confirms the address.
    fn reset_password<'a>(&'a self, email: &'a str, code: &'a str, password: &'a str)
        -> BoxFuture<'a, AccountResult<()>>;

    fn change_password<'a>(&'a self, email: &'a str, current: &'a str, new: &'a str) -> BoxFuture<'a, AccountResult<()>>;

    /// Deletes the account; one that is already gone counts as deleted.
    fn delete<'a>(&'a self, account: &'a str) -> BoxFuture<'a, anyhow::Result<()>>;
}
