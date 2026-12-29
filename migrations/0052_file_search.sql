-- Finding files by the words in them. The index stands beside the text, open to every read, because
-- PostgreSQL uses no index of words behind a rule on rows. Whoever reads it goes on through
-- `file_texts` and `attachments`, which show each workspace its own.
CREATE TABLE file_words (
    workspace_id uuid NOT NULL,
    sha256 bytea NOT NULL,
    page integer NOT NULL,
    part integer NOT NULL,
    -- As written, and the English word forms.
    words tsvector NOT NULL,
    PRIMARY KEY (workspace_id, sha256, page, part),
    FOREIGN KEY (workspace_id, sha256, page, part)
        REFERENCES file_texts (workspace_id, sha256, page, part) ON DELETE CASCADE
);

ALTER TABLE file_texts NO FORCE ROW LEVEL SECURITY;
INSERT INTO file_words (workspace_id, sha256, page, part, words)
SELECT workspace_id, sha256, page, part,
       to_tsvector('simple', body) || to_tsvector('english', body)
FROM file_texts;
ALTER TABLE file_texts FORCE ROW LEVEL SECURITY;

CREATE INDEX file_words_words ON file_words USING gin (words);

ALTER TABLE file_words ENABLE ROW LEVEL SECURITY;
ALTER TABLE file_words FORCE ROW LEVEL SECURITY;
CREATE POLICY readable ON file_words FOR SELECT USING (true);
CREATE POLICY added ON file_words FOR INSERT
    WITH CHECK (workspace_id = NULLIF(current_setting('app.workspace_id', true), '')::uuid);
CREATE POLICY removed ON file_words FOR DELETE
    USING (workspace_id = NULLIF(current_setting('app.workspace_id', true), '')::uuid);
