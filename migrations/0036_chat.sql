-- Chat (phase 4): channels, their people, messages and what hangs off them. New tables, wider
-- checks and columns that may now be empty, so the previous server and desktop app keep working.
CREATE TABLE channels (
    workspace_id uuid NOT NULL REFERENCES workspaces (id),
    -- A direct channel's id comes from its two people, who may share more than one workspace.
    id uuid NOT NULL,
    kind text NOT NULL CHECK (kind IN ('public', 'private', 'client', 'direct')),
    name text NOT NULL CHECK (char_length(name) <= 80),
    topic text NOT NULL DEFAULT '' CHECK (char_length(topic) <= 250),
    creator_id uuid NOT NULL,
    -- The number of the last message, taken in the transaction that writes one.
    message_counter bigint NOT NULL DEFAULT 0,
    first_id uuid,
    second_id uuid,
    archived_at timestamptz,
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id, id),
    CHECK ((kind = 'direct') = (first_id IS NOT NULL AND second_id IS NOT NULL)),
    CHECK ((kind = 'direct') = (name = '')),
    CHECK (first_id < second_id),
    FOREIGN KEY (workspace_id, creator_id) REFERENCES memberships (workspace_id, user_id),
    FOREIGN KEY (workspace_id, first_id) REFERENCES memberships (workspace_id, user_id),
    FOREIGN KEY (workspace_id, second_id) REFERENCES memberships (workspace_id, user_id)
);
-- One direct channel for two people.
CREATE UNIQUE INDEX channels_pair ON channels (workspace_id, first_id, second_id)
    WHERE kind = 'direct';
-- Only among public ones: a taken name must not tell that a private channel exists.
CREATE UNIQUE INDEX channels_name ON channels (workspace_id, name)
    WHERE kind = 'public' AND archived_at IS NULL;

CREATE TABLE channel_members (
    workspace_id uuid NOT NULL REFERENCES workspaces (id),
    channel_id uuid NOT NULL,
    user_id uuid NOT NULL,
    notify text NOT NULL DEFAULT 'all' CHECK (notify IN ('all', 'mentions', 'nothing')),
    -- The number of the last message they read.
    read_up_to bigint NOT NULL DEFAULT 0,
    PRIMARY KEY (workspace_id, channel_id, user_id),
    FOREIGN KEY (workspace_id, channel_id) REFERENCES channels (workspace_id, id),
    FOREIGN KEY (workspace_id, user_id) REFERENCES memberships (workspace_id, user_id)
);
CREATE INDEX channel_members_user ON channel_members (workspace_id, user_id);

CREATE TABLE messages (
    -- Made by the app, so a message sent twice is stored once.
    id uuid PRIMARY KEY,
    workspace_id uuid NOT NULL REFERENCES workspaces (id),
    channel_id uuid NOT NULL,
    author_id uuid NOT NULL,
    number bigint NOT NULL,
    -- The message it answers.
    thread_id uuid,
    body text NOT NULL CHECK (char_length(body) <= 10000),
    card_id uuid REFERENCES issues (id) ON DELETE SET NULL,
    -- The message it passes on, and what that said then: a later edit is for its own channel only.
    shared_id uuid,
    shared_body text CHECK (char_length(shared_body) <= 10000),
    created_at timestamptz NOT NULL DEFAULT now(),
    edited_at timestamptz,
    deleted_at timestamptz,
    deleted_by uuid,
    pinned_at timestamptz,
    pinned_by uuid,
    decided_at timestamptz,
    decided_by uuid,
    CHECK ((deleted_at IS NULL) = (deleted_by IS NULL)),
    CHECK ((pinned_at IS NULL) = (pinned_by IS NULL)),
    CHECK ((decided_at IS NULL) = (decided_by IS NULL)),
    UNIQUE (workspace_id, channel_id, number),
    UNIQUE (workspace_id, channel_id, id),
    UNIQUE (workspace_id, id),
    FOREIGN KEY (workspace_id, channel_id) REFERENCES channels (workspace_id, id),
    FOREIGN KEY (workspace_id, channel_id, thread_id)
        REFERENCES messages (workspace_id, channel_id, id),
    FOREIGN KEY (workspace_id, shared_id) REFERENCES messages (workspace_id, id)
        ON DELETE SET NULL (shared_id),
    FOREIGN KEY (workspace_id, author_id) REFERENCES memberships (workspace_id, user_id),
    FOREIGN KEY (workspace_id, deleted_by) REFERENCES memberships (workspace_id, user_id),
    FOREIGN KEY (workspace_id, pinned_by) REFERENCES memberships (workspace_id, user_id),
    FOREIGN KEY (workspace_id, decided_by) REFERENCES memberships (workspace_id, user_id)
);
CREATE INDEX messages_channel ON messages (workspace_id, channel_id, number)
    WHERE thread_id IS NULL;
CREATE INDEX messages_thread ON messages (thread_id, number) WHERE thread_id IS NOT NULL;
CREATE INDEX messages_marked ON messages (workspace_id, channel_id, number)
    WHERE pinned_at IS NOT NULL OR decided_at IS NOT NULL OR card_id IS NOT NULL;
CREATE INDEX messages_shared ON messages (shared_id) WHERE shared_id IS NOT NULL;
CREATE INDEX messages_card ON messages (card_id) WHERE card_id IS NOT NULL;
CREATE INDEX messages_deleted ON messages (workspace_id, deleted_at)
    WHERE deleted_at IS NOT NULL;

CREATE TABLE message_mentions (
    workspace_id uuid NOT NULL REFERENCES workspaces (id),
    message_id uuid NOT NULL,
    user_id uuid NOT NULL,
    PRIMARY KEY (message_id, user_id),
    FOREIGN KEY (workspace_id, message_id) REFERENCES messages (workspace_id, id),
    FOREIGN KEY (workspace_id, user_id) REFERENCES memberships (workspace_id, user_id)
);

CREATE TABLE message_reactions (
    workspace_id uuid NOT NULL REFERENCES workspaces (id),
    message_id uuid NOT NULL,
    user_id uuid NOT NULL,
    emoji text NOT NULL CHECK (char_length(emoji) BETWEEN 1 AND 8),
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (message_id, user_id, emoji),
    FOREIGN KEY (workspace_id, message_id) REFERENCES messages (workspace_id, id),
    FOREIGN KEY (workspace_id, user_id) REFERENCES memberships (workspace_id, user_id)
);

-- Each person's own list.
CREATE TABLE saved_messages (
    workspace_id uuid NOT NULL REFERENCES workspaces (id),
    user_id uuid NOT NULL,
    message_id uuid NOT NULL,
    saved_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id, user_id, message_id),
    FOREIGN KEY (workspace_id, message_id) REFERENCES messages (workspace_id, id),
    FOREIGN KEY (workspace_id, user_id) REFERENCES memberships (workspace_id, user_id)
);
CREATE INDEX saved_messages_message ON saved_messages (message_id);

-- A file goes on an issue, in a project, or into a channel, where it waits for its message.
ALTER TABLE attachments
    ALTER COLUMN project_id DROP NOT NULL,
    ADD COLUMN channel_id uuid,
    ADD COLUMN message_id uuid,
    -- Its place among the message's files.
    ADD COLUMN place smallint NOT NULL DEFAULT 0,
    ADD FOREIGN KEY (workspace_id, channel_id) REFERENCES channels (workspace_id, id),
    ADD FOREIGN KEY (workspace_id, channel_id, message_id)
        REFERENCES messages (workspace_id, channel_id, id),
    ADD CONSTRAINT attachments_place_check CHECK (
        (project_id IS NULL) <> (channel_id IS NULL)
        AND (channel_id IS NULL OR issue_id IS NULL)
        AND (channel_id IS NOT NULL OR message_id IS NULL)),
    DROP CONSTRAINT attachments_size_check,
    ADD CONSTRAINT attachments_size_check CHECK (
        size BETWEEN 0 AND CASE WHEN channel_id IS NULL THEN 26214400 ELSE 52428800 END);
CREATE INDEX attachments_message ON attachments (message_id) WHERE message_id IS NOT NULL;
-- What a person uploaded and has not sent, which is limited.
CREATE INDEX attachments_waiting ON attachments (workspace_id, uploader_id)
    WHERE channel_id IS NOT NULL AND message_id IS NULL;
CREATE INDEX attachments_channel ON attachments (workspace_id, channel_id)
    WHERE channel_id IS NOT NULL;

-- Activity about a message names no issue; the previous server joins issues and so skips it.
ALTER TABLE notifications
    ALTER COLUMN issue_id DROP NOT NULL,
    ADD COLUMN message_id uuid,
    ADD FOREIGN KEY (workspace_id, message_id) REFERENCES messages (workspace_id, id),
    ADD CONSTRAINT notifications_about_check CHECK ((issue_id IS NULL) <> (message_id IS NULL)),
    DROP CONSTRAINT notifications_kind_check,
    ADD CONSTRAINT notifications_kind_check CHECK (kind IN ('mention', 'assigned', 'reply'));
CREATE UNIQUE INDEX notifications_message ON notifications (message_id, user_id)
    WHERE message_id IS NOT NULL;

-- What was logged about a message goes with it; a repeated write is answered with the last of it.
CREATE INDEX change_log_chat ON change_log (entity_id) WHERE entity IN ('channel', 'message');

ALTER TABLE channels ENABLE ROW LEVEL SECURITY;
ALTER TABLE channels FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON channels
    USING (workspace_id = NULLIF(current_setting('app.workspace_id', true), '')::uuid)
    WITH CHECK (workspace_id = NULLIF(current_setting('app.workspace_id', true), '')::uuid);

ALTER TABLE channel_members ENABLE ROW LEVEL SECURITY;
ALTER TABLE channel_members FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON channel_members
    USING (workspace_id = NULLIF(current_setting('app.workspace_id', true), '')::uuid)
    WITH CHECK (workspace_id = NULLIF(current_setting('app.workspace_id', true), '')::uuid);

ALTER TABLE messages ENABLE ROW LEVEL SECURITY;
ALTER TABLE messages FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON messages
    USING (workspace_id = NULLIF(current_setting('app.workspace_id', true), '')::uuid)
    WITH CHECK (workspace_id = NULLIF(current_setting('app.workspace_id', true), '')::uuid);

ALTER TABLE message_mentions ENABLE ROW LEVEL SECURITY;
ALTER TABLE message_mentions FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON message_mentions
    USING (workspace_id = NULLIF(current_setting('app.workspace_id', true), '')::uuid)
    WITH CHECK (workspace_id = NULLIF(current_setting('app.workspace_id', true), '')::uuid);

ALTER TABLE message_reactions ENABLE ROW LEVEL SECURITY;
ALTER TABLE message_reactions FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON message_reactions
    USING (workspace_id = NULLIF(current_setting('app.workspace_id', true), '')::uuid)
    WITH CHECK (workspace_id = NULLIF(current_setting('app.workspace_id', true), '')::uuid);

ALTER TABLE saved_messages ENABLE ROW LEVEL SECURITY;
ALTER TABLE saved_messages FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON saved_messages
    USING (workspace_id = NULLIF(current_setting('app.workspace_id', true), '')::uuid)
    WITH CHECK (workspace_id = NULLIF(current_setting('app.workspace_id', true), '')::uuid);

ALTER TABLE change_log DROP CONSTRAINT change_log_entity_check;
ALTER TABLE change_log ADD CONSTRAINT change_log_entity_check
    CHECK (entity IN ('project', 'workflow_state', 'issue', 'member', 'view', 'project_member',
                      'comment', 'reaction', 'notification', 'label', 'milestone', 'attachment',
                      'purge', 'time_entry', 'rate', 'budget', 'project_cost', 'currency',
                      'repo', 'git_link', 'cycle', 'time_zone',
                      'expense', 'billing', 'project_profit', 'week_approval', 'template',
                      'recurring', 'dependency', 'webhook', 'milestone_link', 'calendar',
                      'role', 'invitation', 'workspace', 'channel', 'channel_member',
                      'channel_read', 'channel_notify', 'message', 'saved_message',
                      'chat_notice'))
    NOT VALID;
ALTER TABLE change_log DROP CONSTRAINT change_log_check;
ALTER TABLE change_log ADD CONSTRAINT change_log_check
    CHECK (entity IN ('member', 'rate', 'currency', 'time_zone', 'week_approval', 'calendar',
                      'role', 'invitation', 'workspace', 'channel', 'channel_member',
                      'channel_read', 'channel_notify', 'message', 'saved_message',
                      'chat_notice')
           OR project_id IS NOT NULL)
    NOT VALID;
