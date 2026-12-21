-- Accounts log in with e-mail and password. The player name is public (shown to other players), so names, like
-- e-mails, are unique ignoring case.
CREATE TABLE users (
    id            BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    name          TEXT NOT NULL,
    email         TEXT NOT NULL,
    password_hash TEXT NOT NULL,
    created_at    TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE UNIQUE INDEX users_name_lower_key ON users (lower(name));
CREATE UNIQUE INDEX users_email_lower_key ON users (lower(email));

CREATE TABLE games (
    id          BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    user_id     BIGINT NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    started_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    finished_at TIMESTAMPTZ
);

CREATE INDEX games_user_id_started_at ON games (user_id, started_at DESC);

CREATE TABLE game_answers (
    id          BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    game_id     BIGINT NOT NULL REFERENCES games (id) ON DELETE CASCADE,
    question_id TEXT REFERENCES questions (id) ON DELETE SET NULL,
    question    TEXT NOT NULL,
    expected    TEXT NOT NULL,
    transcript  TEXT NOT NULL,
    correct     BOOLEAN NOT NULL,
    answered_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX game_answers_game_id ON game_answers (game_id);
