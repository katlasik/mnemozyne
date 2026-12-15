-- tags exist on their own (also without questions), with an optional description that helps the LLM
-- choose them; renaming or deleting a tag carries over to every question that has it
CREATE TABLE tags (
    name        TEXT PRIMARY KEY,
    description TEXT,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);

INSERT INTO tags (name) SELECT DISTINCT tag FROM question_tags;

ALTER TABLE question_tags
    ADD CONSTRAINT question_tags_tag_fkey FOREIGN KEY (tag) REFERENCES tags (name) ON UPDATE CASCADE ON DELETE CASCADE;
