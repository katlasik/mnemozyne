//! The `Accounts` on one machine (ADR 0033): kept in memory, so they end when the server stops, with the codes logged
//! instead of mailed. Cognito (`cognito.rs`) takes over when COGNITO_USER_POOL_ID is set.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

use crate::{
    config::Cognito,
    services::{AccountResult, Accounts, BoxFuture, Refusal},
};

/// How many digits a mailed code has, as in Cognito.
const CODE_DIGITS: usize = 6;
/// Cognito's password policy (`infra/envs/test/accounts.tf`): this many characters, with a digit.
const POLICY_MIN_CHARS: usize = 8;

struct Entry {
    account: String,
    password: String,
    confirmed: bool,
    /// The last confirmation code, until it is used.
    confirmation: Option<String>,
    /// The last password reset code, until it is used.
    reset: Option<String>,
}

/// Accounts for development and tests, keyed by the e-mail as given (Cognito ignores its case; this doesn't need to).
/// Clones share the accounts, so a test can read the codes of the copy the server uses.
#[derive(Clone, Default)]
pub struct MemoryAccounts {
    entries: Arc<Mutex<HashMap<String, Entry>>>,
}

/// Whether `password` breaks Cognito's password policy, which is laxer than the app's own rule.
fn breaks_policy(password: &str) -> bool {
    password.chars().count() < POLICY_MIN_CHARS || !password.chars().any(|c| c.is_ascii_digit())
}

fn new_code() -> String {
    let max = 10u32.pow(CODE_DIGITS as u32);
    format!("{:0width$}", rand::random::<u32>() % max, width = CODE_DIGITS)
}

/// Logs the code that Cognito would mail: the one place that logs a player's address at info level.
fn log_code(kind: &str, email: &str, code: &str) {
    tracing::info!("{kind} code for {email}: {code} (not mailed, accounts are in memory)");
}

impl MemoryAccounts {
    /// Runs `f` on the entry for `email`, if there is one.
    fn with<T>(&self, email: &str, f: impl FnOnce(&mut Entry) -> T) -> Option<T> {
        self.entries.lock().unwrap_or_else(|e| e.into_inner()).get_mut(email).map(f)
    }

    /// The code last logged for `email`, for tests.
    #[cfg(test)]
    pub fn code(&self, email: &str) -> Option<String> {
        self.with(email, |e| e.confirmation.clone().or_else(|| e.reset.clone())).flatten()
    }
}

impl Accounts for MemoryAccounts {
    fn sign_up<'a>(&'a self, email: &'a str, password: &'a str) -> BoxFuture<'a, AccountResult<String>> {
        Box::pin(async move {
            if breaks_policy(password) {
                return Ok(Err(Refusal::WeakPassword));
            }
            let mut entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
            if entries.contains_key(email) {
                return Ok(Err(Refusal::EmailTaken));
            }
            let account = format!("memory-{}", rand::random::<u64>());
            let code = new_code();
            log_code("confirmation", email, &code);
            let entry = Entry {
                account: account.clone(),
                password: password.to_string(),
                confirmed: false,
                confirmation: Some(code),
                reset: None,
            };
            entries.insert(email.to_string(), entry);
            Ok(Ok(account))
        })
    }

    fn confirm<'a>(&'a self, email: &'a str, code: &'a str) -> BoxFuture<'a, AccountResult<()>> {
        Box::pin(async move {
            let confirmed = self.with(email, |e| {
                if e.confirmed || e.confirmation.as_deref() == Some(code) {
                    e.confirmed = true;
                    e.confirmation = None;
                }
                e.confirmed
            });
            Ok(if confirmed == Some(true) { Ok(()) } else { Err(Refusal::InvalidCode) })
        })
    }

    fn resend_code<'a>(&'a self, email: &'a str) -> BoxFuture<'a, anyhow::Result<()>> {
        Box::pin(async move {
            self.with(email, |e| {
                if !e.confirmed {
                    let code = new_code();
                    log_code("confirmation", email, &code);
                    e.confirmation = Some(code);
                }
            });
            Ok(())
        })
    }

    fn log_in<'a>(&'a self, email: &'a str, password: &'a str) -> BoxFuture<'a, AccountResult<String>> {
        Box::pin(async move {
            let found = self.with(email, |e| (e.password == password).then(|| (e.account.clone(), e.confirmed)));
            Ok(match found.flatten() {
                Some((account, true)) => Ok(account),
                Some((_, false)) => Err(Refusal::NotConfirmed),
                None => Err(Refusal::WrongCredentials),
            })
        })
    }

    fn forgot_password<'a>(&'a self, email: &'a str) -> BoxFuture<'a, anyhow::Result<()>> {
        Box::pin(async move {
            self.with(email, |e| {
                let code = new_code();
                log_code("password reset", email, &code);
                e.reset = Some(code);
            });
            Ok(())
        })
    }

    fn reset_password<'a>(
        &'a self,
        email: &'a str,
        code: &'a str,
        password: &'a str,
    ) -> BoxFuture<'a, AccountResult<()>> {
        Box::pin(async move {
            if breaks_policy(password) {
                return Ok(Err(Refusal::WeakPassword));
            }
            let reset = self.with(email, |e| {
                let valid = e.reset.as_deref() == Some(code);
                if valid {
                    (e.password, e.confirmed, e.reset) = (password.to_string(), true, None);
                }
                valid
            });
            Ok(if reset == Some(true) { Ok(()) } else { Err(Refusal::InvalidCode) })
        })
    }

    fn change_password<'a>(&'a self, email: &'a str, current: &'a str, new: &'a str) -> BoxFuture<'a, AccountResult<()>> {
        Box::pin(async move {
            if breaks_policy(new) {
                return Ok(Err(Refusal::WeakPassword));
            }
            let changed = self.with(email, |e| {
                let valid = e.password == current;
                if valid {
                    e.password = new.to_string();
                }
                valid
            });
            Ok(if changed == Some(true) { Ok(()) } else { Err(Refusal::WrongCredentials) })
        })
    }

    fn delete<'a>(&'a self, account: &'a str) -> BoxFuture<'a, anyhow::Result<()>> {
        Box::pin(async move {
            self.entries.lock().unwrap_or_else(|e| e.into_inner()).retain(|_, e| e.account != account);
            Ok(())
        })
    }
}

/// Cognito when it is configured, else accounts in memory (with a warning).
pub async fn connect(cognito: Option<Cognito>) -> Box<dyn Accounts> {
    match cognito {
        #[cfg(feature = "aws")]
        Some(cognito) => Box::new(crate::cognito::CognitoAccounts::from_env(cognito).await),
        // Config refuses the Cognito settings in a build without the aws feature
        _ => {
            tracing::warn!("COGNITO_USER_POOL_ID is not set — accounts are kept in memory and end when the server stops");
            Box::new(MemoryAccounts::default())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EMAIL: &str = "ala@example.com";

    #[tokio::test]
    async fn an_account_logs_in_only_once_its_address_is_confirmed() {
        let accounts = MemoryAccounts::default();
        let account = accounts.sign_up(EMAIL, "haslo123").await.unwrap().unwrap();
        assert_eq!(accounts.log_in(EMAIL, "haslo123").await.unwrap(), Err(Refusal::NotConfirmed));
        assert_eq!(accounts.confirm(EMAIL, "wrong").await.unwrap(), Err(Refusal::InvalidCode));
        let code = accounts.code(EMAIL).unwrap();
        assert_eq!(code.len(), CODE_DIGITS);
        assert_eq!(accounts.confirm(EMAIL, &code).await.unwrap(), Ok(()));
        assert_eq!(accounts.confirm(EMAIL, "used").await.unwrap(), Ok(()), "already confirmed counts as done");
        assert_eq!(accounts.log_in(EMAIL, "haslo123").await.unwrap(), Ok(account));
        assert_eq!(accounts.log_in(EMAIL, "haslo124").await.unwrap(), Err(Refusal::WrongCredentials));
        assert_eq!(accounts.log_in("ola@example.com", "haslo123").await.unwrap(), Err(Refusal::WrongCredentials));
    }

    #[tokio::test]
    async fn a_password_follows_cognitos_policy() {
        let accounts = MemoryAccounts::default();
        assert_eq!(accounts.sign_up(EMAIL, "haslo12").await.unwrap(), Err(Refusal::WeakPassword));
        assert_eq!(accounts.sign_up(EMAIL, "hasloooo").await.unwrap(), Err(Refusal::WeakPassword));
        accounts.sign_up(EMAIL, "haslo123").await.unwrap().unwrap();
        assert_eq!(accounts.change_password(EMAIL, "haslo123", "krotkie").await.unwrap(), Err(Refusal::WeakPassword));
    }

    #[tokio::test]
    async fn an_e_mail_has_one_account() {
        let accounts = MemoryAccounts::default();
        accounts.sign_up(EMAIL, "haslo123").await.unwrap().unwrap();
        assert_eq!(accounts.sign_up(EMAIL, "haslo456").await.unwrap(), Err(Refusal::EmailTaken));
    }

    #[tokio::test]
    async fn a_reset_code_sets_the_password_confirms_the_address_and_works_once() {
        let accounts = MemoryAccounts::default();
        accounts.sign_up(EMAIL, "haslo123").await.unwrap().unwrap();
        accounts.forgot_password(EMAIL).await.unwrap();
        let code = accounts.with(EMAIL, |e| e.reset.clone()).flatten().unwrap();
        assert_eq!(accounts.reset_password(EMAIL, &code, "nowe1234").await.unwrap(), Ok(()));
        assert_eq!(accounts.reset_password(EMAIL, &code, "inne1234").await.unwrap(), Err(Refusal::InvalidCode));
        assert!(accounts.log_in(EMAIL, "nowe1234").await.unwrap().is_ok());
    }

    #[tokio::test]
    async fn a_password_changes_only_with_the_current_one_and_a_deleted_account_is_gone() {
        let accounts = MemoryAccounts::default();
        let account = accounts.sign_up(EMAIL, "haslo123").await.unwrap().unwrap();
        let wrong = accounts.change_password(EMAIL, "zle12345", "nowe1234").await.unwrap();
        assert_eq!(wrong, Err(Refusal::WrongCredentials));
        assert_eq!(accounts.change_password(EMAIL, "haslo123", "nowe1234").await.unwrap(), Ok(()));
        accounts.delete(&account).await.unwrap();
        assert_eq!(accounts.log_in(EMAIL, "nowe1234").await.unwrap(), Err(Refusal::WrongCredentials));
    }
}
