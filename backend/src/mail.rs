//! E-mail to players: the `Mailer` that sends it (ADR 0005) and the mails the app writes. Mail text is Polish and lives
//! in `backend/mail/`, with `{name}` slots filled by `fill_prompt`.

use crate::{
    fill_prompt,
    services::{BoxFuture, Mailer},
};

const CONFIRM_EMAIL_SUBJECT: &str = "Potwierdź adres e-mail w Mnemozyne";
const CONFIRM_EMAIL_BODY: &str = include_str!("../mail/confirm_email.txt");
const RESET_PASSWORD_SUBJECT: &str = "Ustaw nowe hasło w Mnemozyne";
const RESET_PASSWORD_BODY: &str = include_str!("../mail/reset_password.txt");

/// A mail ready to send, as plain text.
#[derive(Debug, PartialEq)]
pub struct Mail {
    pub to: String,
    pub subject: String,
    pub body: String,
}

/// The mail with the link that confirms a new account's address.
pub fn confirm_email(to: &str, name: &str, link: &str) -> Mail {
    let body = fill_prompt(CONFIRM_EMAIL_BODY, &[("name", name), ("link", link)]);
    Mail { to: to.to_string(), subject: CONFIRM_EMAIL_SUBJECT.to_string(), body }
}

/// The mail with the link that sets a new password.
pub fn reset_password(to: &str, name: &str, link: &str) -> Mail {
    let body = fill_prompt(RESET_PASSWORD_BODY, &[("name", name), ("link", link)]);
    Mail { to: to.to_string(), subject: RESET_PASSWORD_SUBJECT.to_string(), body }
}

/// Logs every mail instead of sending it, for local development and for test until SES is in place: the link is in the
/// log, so this is the one place that logs a player's address at info level.
pub struct LogMailer;

impl Mailer for LogMailer {
    fn send(&self, mail: Mail) -> BoxFuture<'_, anyhow::Result<()>> {
        Box::pin(async move {
            tracing::info!("mail to {} (not sent, no mailer configured): {}\n{}", mail.to, mail.subject, mail.body);
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_confirmation_mail_carries_the_name_and_the_link() {
        let mail = confirm_email("ala@example.com", "Ala", "https://example.com/confirm?token=t");
        assert_eq!(mail.to, "ala@example.com");
        assert!(mail.body.contains("Cześć Ala!"), "{}", mail.body);
        assert!(mail.body.contains("\nhttps://example.com/confirm?token=t\n"), "{}", mail.body);
        assert!(!mail.body.contains('{'), "{}", mail.body);
    }

    #[test]
    fn the_reset_mail_carries_the_name_and_the_link() {
        let mail = reset_password("ala@example.com", "Ala", "https://example.com/reset-password?token=t");
        assert_eq!((mail.to.as_str(), mail.subject.as_str()), ("ala@example.com", RESET_PASSWORD_SUBJECT));
        assert!(mail.body.contains("Cześć Ala!"), "{}", mail.body);
        assert!(mail.body.contains("\nhttps://example.com/reset-password?token=t\n"), "{}", mail.body);
        assert!(!mail.body.contains('{'), "{}", mail.body);
    }
}
