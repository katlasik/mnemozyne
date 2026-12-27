-- A new account must confirm its e-mail address (a link sent to it) before it can log in. Accounts that existed
-- before, the admin account among them, count as confirmed.
ALTER TABLE users
    ADD COLUMN email_confirmed_at TIMESTAMPTZ,
    -- When the last mail (confirmation or password reset) went to the account, so a new one is refused for a while.
    ADD COLUMN mail_sent_at TIMESTAMPTZ;

UPDATE users SET email_confirmed_at = created_at;
