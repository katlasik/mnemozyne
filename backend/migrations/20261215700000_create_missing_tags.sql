-- giving a question a tag that does not exist yet creates it, whoever inserts the row (editor, seeding)
CREATE FUNCTION create_missing_tag() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    INSERT INTO tags (name) VALUES (NEW.tag) ON CONFLICT DO NOTHING;
    RETURN NEW;
END $$;

CREATE TRIGGER question_tags_create_tag BEFORE INSERT ON question_tags
    FOR EACH ROW EXECUTE FUNCTION create_missing_tag();
