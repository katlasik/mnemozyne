-- a tag is an opaque string, compared exactly; deleting a question deletes its tags
CREATE TABLE question_tags (
    question_id TEXT NOT NULL REFERENCES questions (id) ON DELETE CASCADE,
    tag         TEXT NOT NULL,
    PRIMARY KEY (question_id, tag)
);

CREATE INDEX question_tags_tag ON question_tags (tag);
