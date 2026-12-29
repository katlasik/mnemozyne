-- Accounts move to Cognito (ADR 0035): Cognito keeps the password and confirms the address, and each player is
-- named by Cognito's username for the account. The accounts made so far, admin among them, are dropped with their
-- games; their reports about questions stay, with no player.
DELETE FROM users;

ALTER TABLE users
    DROP COLUMN password_hash,
    DROP COLUMN email_confirmed_at,
    DROP COLUMN mail_sent_at,
    ADD COLUMN account TEXT NOT NULL CONSTRAINT users_account_key UNIQUE,
    -- A player who logs in with Google has no password to change.
    ADD COLUMN google BOOLEAN NOT NULL DEFAULT false;
