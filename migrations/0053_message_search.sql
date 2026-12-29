-- Finding messages by their words. As with the text of files, the index stands beside them and is
-- open to every read; whoever reads it goes on through `messages`, which show each workspace its
-- own.
CREATE TABLE message_words (
    message_id uuid PRIMARY KEY REFERENCES messages (id) ON DELETE CASCADE,
    workspace_id uuid NOT NULL REFERENCES workspaces (id),
    -- As written, and the English word forms.
    words tsvector NOT NULL
);

CREATE FUNCTION message_words_keep() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE
    said text := NEW.body || ' ' || coalesce(NEW.shared_body, '');
BEGIN
    INSERT INTO message_words (message_id, workspace_id, words)
    VALUES (NEW.id, NEW.workspace_id,
            to_tsvector('simple', said) || to_tsvector('english', said))
    ON CONFLICT (message_id) DO UPDATE SET words = EXCLUDED.words;
    RETURN NULL;
END;
$$;
CREATE TRIGGER message_words_keep AFTER INSERT OR UPDATE OF body, shared_body ON messages
    FOR EACH ROW EXECUTE FUNCTION message_words_keep();

ALTER TABLE messages NO FORCE ROW LEVEL SECURITY;
INSERT INTO message_words (message_id, workspace_id, words)
SELECT id, workspace_id, to_tsvector('simple', said) || to_tsvector('english', said)
FROM messages, LATERAL (SELECT body || ' ' || coalesce(shared_body, '') AS said) s;
ALTER TABLE messages FORCE ROW LEVEL SECURITY;

CREATE INDEX message_words_words ON message_words USING gin (words);

ALTER TABLE message_words ENABLE ROW LEVEL SECURITY;
ALTER TABLE message_words FORCE ROW LEVEL SECURITY;
CREATE POLICY readable ON message_words FOR SELECT USING (true);
CREATE POLICY added ON message_words FOR INSERT
    WITH CHECK (workspace_id = NULLIF(current_setting('app.workspace_id', true), '')::uuid);
CREATE POLICY changed ON message_words FOR UPDATE
    USING (workspace_id = NULLIF(current_setting('app.workspace_id', true), '')::uuid);
CREATE POLICY removed ON message_words FOR DELETE
    USING (workspace_id = NULLIF(current_setting('app.workspace_id', true), '')::uuid);
