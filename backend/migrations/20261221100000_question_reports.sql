-- "Something went wrong" reports about an answer, sent from the game (ADR 0016). The question and its expected
-- answer are copied, so a report outlives the question being edited or deleted.
CREATE TABLE question_reports (
    id          BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    question_id TEXT REFERENCES questions (id) ON DELETE SET NULL,
    question    TEXT NOT NULL,
    expected    TEXT NOT NULL,
    -- who sent it; null for a player who is not logged in
    user_id     BIGINT REFERENCES users (id) ON DELETE SET NULL,
    transcript  TEXT,
    correct     BOOLEAN,
    explanation TEXT,
    note        TEXT NOT NULL,
    -- the recording as a WAV file; null when there was none
    audio       BYTEA,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX question_reports_created_at ON question_reports (created_at DESC);
