-- A tag is an opaque string, compared exactly. Tags exist on their own (also without questions), with an optional
-- description that helps the LLM choose them. Renaming or deleting a tag carries over to every question that has it;
-- deleting a question deletes its tags.
CREATE TABLE tags (
    name        TEXT PRIMARY KEY,
    description TEXT,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE question_tags (
    question_id TEXT NOT NULL REFERENCES questions (id) ON DELETE CASCADE,
    tag         TEXT NOT NULL REFERENCES tags (name) ON UPDATE CASCADE ON DELETE CASCADE,
    PRIMARY KEY (question_id, tag)
);

CREATE INDEX question_tags_tag ON question_tags (tag);
