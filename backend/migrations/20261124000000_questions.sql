CREATE TABLE questions (
    id         TEXT PRIMARY KEY,
    source     TEXT,
    question   TEXT NOT NULL UNIQUE,
    answer     TEXT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
