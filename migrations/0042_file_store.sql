-- Files in a folder of the server instead of in this database (ADR 0013). Without that folder
-- nothing here is used but the settings, and `attachment_blobs` holds every file as before.

-- The mark the folder carries too, so a wrong or lost folder is noticed before a file is.
CREATE TABLE file_store (
    one boolean PRIMARY KEY DEFAULT true CHECK (one),
    mark uuid NOT NULL,
    made_at timestamptz NOT NULL DEFAULT now()
);

-- What the folder holds, each content once per workspace.
CREATE TABLE file_contents (
    workspace_id uuid NOT NULL REFERENCES workspaces (id),
    sha256 bytea NOT NULL CHECK (octet_length(sha256) = 32),
    size bigint NOT NULL CHECK (size >= 0),
    kind text NOT NULL,
    -- Its smaller copies, or its pages if it is a PDF.
    picture text NOT NULL CHECK (picture IN ('waiting', 'ready', 'none', 'failed')),
    -- Its text in `file_texts`: 'cut' holds only the beginning, 'empty' has none to find.
    words text NOT NULL CHECK (words IN ('waiting', 'ready', 'cut', 'empty', 'none', 'failed')),
    -- How often it stopped the helper.
    tries smallint NOT NULL DEFAULT 0,
    -- How often in a row the server began with it and never came to an end.
    unanswered smallint NOT NULL DEFAULT 0,
    -- Whatever was tried last comes after the others.
    tried_at timestamptz,
    width integer,
    height integer,
    pages integer,
    -- The picture says where it was taken.
    located boolean NOT NULL DEFAULT false,
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id, sha256)
);
CREATE INDEX file_contents_waiting ON file_contents (workspace_id, created_at DESC)
    WHERE picture = 'waiting' OR words = 'waiting';
ALTER TABLE file_contents ENABLE ROW LEVEL SECURITY;
ALTER TABLE file_contents FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON file_contents
    USING (workspace_id = NULLIF(current_setting('app.workspace_id', true), '')::uuid)
    WITH CHECK (workspace_id = NULLIF(current_setting('app.workspace_id', true), '')::uuid);

-- The words in a file, page by page; a long page in parts. Can be read again at any time.
CREATE TABLE file_texts (
    workspace_id uuid NOT NULL,
    sha256 bytea NOT NULL,
    page integer NOT NULL CHECK (page > 0),
    part integer NOT NULL CHECK (part >= 0),
    body text NOT NULL,
    PRIMARY KEY (workspace_id, sha256, page, part),
    FOREIGN KEY (workspace_id, sha256) REFERENCES file_contents (workspace_id, sha256)
        ON DELETE CASCADE
);
ALTER TABLE file_texts ENABLE ROW LEVEL SECURITY;
ALTER TABLE file_texts FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON file_texts
    USING (workspace_id = NULLIF(current_setting('app.workspace_id', true), '')::uuid)
    WITH CHECK (workspace_id = NULLIF(current_setting('app.workspace_id', true), '')::uuid);

-- What a workspace settled about its files; without a row the defaults hold.
CREATE TABLE file_settings (
    workspace_id uuid PRIMARY KEY REFERENCES workspaces (id),
    quality text NOT NULL CHECK (quality IN ('balanced', 'high', 'lossless')),
    max_bytes bigint CHECK (max_bytes BETWEEN 1048576 AND 104857600),
    kinds text[] CHECK (cardinality(kinds) > 0),
    trash_days integer NOT NULL CHECK (trash_days BETWEEN 1 AND 365),
    space_bytes bigint CHECK (space_bytes > 0)
);
ALTER TABLE file_settings ENABLE ROW LEVEL SECURITY;
ALTER TABLE file_settings FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON file_settings
    USING (workspace_id = NULLIF(current_setting('app.workspace_id', true), '')::uuid)
    WITH CHECK (workspace_id = NULLIF(current_setting('app.workspace_id', true), '')::uuid);

ALTER TABLE attachments
    -- Which content in the folder; NULL while the file is in `attachment_blobs`.
    ADD COLUMN content bytea,
    ADD COLUMN archived_by uuid,
    -- The trash time starts here at the earliest: what was removed before anything was ever erased
    -- gets the whole time too.
    ADD COLUMN kept_from timestamptz NOT NULL DEFAULT now(),
    ADD FOREIGN KEY (workspace_id, content) REFERENCES file_contents (workspace_id, sha256),
    ADD FOREIGN KEY (workspace_id, archived_by) REFERENCES memberships (workspace_id, user_id),
    DROP CONSTRAINT attachments_size_check,
    ADD CONSTRAINT attachments_size_check CHECK (size BETWEEN 0 AND 104857600);
CREATE INDEX attachments_content ON attachments (workspace_id, content) WHERE content IS NOT NULL;
CREATE INDEX attachments_unmoved ON attachments (workspace_id, created_at DESC)
    WHERE content IS NULL;
CREATE INDEX attachments_trash ON attachments (workspace_id, archived_at)
    WHERE archived_at IS NOT NULL;
-- What a person uploaded in the last hour, which is limited.
CREATE INDEX attachments_uploader ON attachments (workspace_id, uploader_id, created_at);
