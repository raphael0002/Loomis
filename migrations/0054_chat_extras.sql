-- Polls, messages sent later, reminders and one's own channel groups. New tables and wider
-- checks, so the previous server and apps keep working.

-- The question is the message's text, which is all an older app shows.
CREATE TABLE polls (
    message_id uuid PRIMARY KEY REFERENCES messages (id) ON DELETE CASCADE,
    workspace_id uuid NOT NULL REFERENCES workspaces (id),
    options text[] NOT NULL CHECK (cardinality(options) BETWEEN 2 AND 10),
    -- Whether one person may choose several.
    many boolean NOT NULL DEFAULT false,
    -- Whether nobody sees who chose what.
    secret boolean NOT NULL DEFAULT false,
    ends_at timestamptz,
    closed_at timestamptz
);
CREATE TABLE poll_votes (
    message_id uuid NOT NULL REFERENCES polls (message_id) ON DELETE CASCADE,
    workspace_id uuid NOT NULL REFERENCES workspaces (id),
    user_id uuid NOT NULL,
    -- The place of the option, from 0.
    option smallint NOT NULL,
    voted_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (message_id, user_id, option),
    FOREIGN KEY (workspace_id, user_id) REFERENCES memberships (workspace_id, user_id)
);

-- It becomes a message of the same id.
CREATE TABLE scheduled_messages (
    id uuid PRIMARY KEY,
    workspace_id uuid NOT NULL REFERENCES workspaces (id),
    user_id uuid NOT NULL,
    channel_id uuid NOT NULL,
    thread_id uuid,
    body text NOT NULL CHECK (char_length(body) <= 10000),
    mentions uuid[] NOT NULL DEFAULT '{}',
    send_at timestamptz NOT NULL,
    -- It could not be sent, and waits for its author.
    failed boolean NOT NULL DEFAULT false,
    FOREIGN KEY (workspace_id, channel_id) REFERENCES channels (workspace_id, id),
    FOREIGN KEY (workspace_id, user_id) REFERENCES memberships (workspace_id, user_id)
);
CREATE INDEX scheduled_messages_user ON scheduled_messages (workspace_id, user_id);
CREATE INDEX scheduled_messages_due ON scheduled_messages (workspace_id, send_at) WHERE NOT failed;

CREATE TABLE reminders (
    workspace_id uuid NOT NULL REFERENCES workspaces (id),
    user_id uuid NOT NULL,
    message_id uuid NOT NULL REFERENCES messages (id) ON DELETE CASCADE,
    remind_at timestamptz NOT NULL,
    PRIMARY KEY (workspace_id, user_id, message_id),
    FOREIGN KEY (workspace_id, user_id) REFERENCES memberships (workspace_id, user_id)
);
CREATE INDEX reminders_due ON reminders (workspace_id, remind_at);

-- How one person sorts their channels: favourites and groups, whole, as their app last sent it.
CREATE TABLE channel_layouts (
    workspace_id uuid NOT NULL REFERENCES workspaces (id),
    user_id uuid NOT NULL,
    layout jsonb NOT NULL,
    PRIMARY KEY (workspace_id, user_id),
    FOREIGN KEY (workspace_id, user_id) REFERENCES memberships (workspace_id, user_id)
);

DO $$
DECLARE
    name text;
BEGIN
    FOREACH name IN ARRAY ARRAY['polls', 'poll_votes', 'scheduled_messages', 'reminders',
                                'channel_layouts']
    LOOP
        EXECUTE format('ALTER TABLE %I ENABLE ROW LEVEL SECURITY', name);
        EXECUTE format('ALTER TABLE %I FORCE ROW LEVEL SECURITY', name);
        EXECUTE format(
            'CREATE POLICY tenant ON %I '
            'USING (workspace_id = NULLIF(current_setting(''app.workspace_id'', true), '''')::uuid) '
            'WITH CHECK (workspace_id = NULLIF(current_setting(''app.workspace_id'', true), '''')::uuid)',
            name);
    END LOOP;
END;
$$;

ALTER TABLE notifications DROP CONSTRAINT notifications_kind_check;
ALTER TABLE notifications ADD CONSTRAINT notifications_kind_check
    CHECK (kind IN ('mention', 'assigned', 'reply', 'comment', 'moved', 'pull_opened',
                    'pull_merged', 'pull_closed', 'week_submitted', 'week_approved',
                    'week_rejected', 'shout', 'missed_call', 'reminder'));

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
                      'chat_notice', 'week_notice', 'time_out', 'channel_ban',
                      'workspace_ban', 'rings_from', 'folder', 'scheduled_message', 'reminder',
                      'channel_layout'))
    NOT VALID;
ALTER TABLE change_log DROP CONSTRAINT change_log_check;
ALTER TABLE change_log ADD CONSTRAINT change_log_check
    CHECK (entity IN ('member', 'rate', 'currency', 'time_zone', 'week_approval', 'calendar',
                      'role', 'invitation', 'workspace', 'channel', 'channel_member',
                      'channel_read', 'channel_notify', 'message', 'saved_message',
                      'chat_notice', 'week_notice', 'time_out', 'channel_ban',
                      'workspace_ban', 'rings_from', 'scheduled_message', 'reminder',
                      'channel_layout')
           OR project_id IS NOT NULL)
    NOT VALID;

-- Sends what is due and reminds.
ALTER TABLE jobs DROP CONSTRAINT jobs_kind_check;
ALTER TABLE jobs ADD CONSTRAINT jobs_kind_check
    CHECK (kind IN ('nightly', 'webhooks', 'mail', 'notices', 'bans', 'later'));
