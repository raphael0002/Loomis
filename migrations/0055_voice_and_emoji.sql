-- Spoken messages and a workspace's own emoji. New columns are empty and one check is wider: the
-- previous server and apps keep working.

-- How long a spoken message lasts, and how loud each part of it is.
ALTER TABLE attachments
    ADD COLUMN voice_ms integer,
    ADD COLUMN voice_bars bytea,
    ADD CONSTRAINT attachments_voice_check CHECK ((voice_ms IS NULL) = (voice_bars IS NULL));

CREATE TABLE workspace_emoji (
    workspace_id uuid NOT NULL REFERENCES workspaces (id),
    -- Written ":name:" in messages and reactions.
    name text NOT NULL CHECK (name ~ '^[a-z0-9_]{2,32}$'),
    picture_id uuid NOT NULL REFERENCES pictures (id),
    added_by uuid NOT NULL,
    added_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id, name),
    FOREIGN KEY (workspace_id, added_by) REFERENCES memberships (workspace_id, user_id)
);
ALTER TABLE workspace_emoji ENABLE ROW LEVEL SECURITY;
ALTER TABLE workspace_emoji FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON workspace_emoji
    USING (workspace_id = NULLIF(current_setting('app.workspace_id', true), '')::uuid)
    WITH CHECK (workspace_id = NULLIF(current_setting('app.workspace_id', true), '')::uuid);

ALTER TABLE message_reactions
    DROP CONSTRAINT message_reactions_emoji_check,
    ADD CONSTRAINT message_reactions_emoji_check CHECK (char_length(emoji) BETWEEN 1 AND 34);
