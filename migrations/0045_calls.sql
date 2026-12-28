-- Ringing and direct calls (phase 7): each call with the people in it and its line in the channel,
-- each ring and how it ended, and whose calls ring for a person. New tables, and columns that are
-- empty or have a default, so the previous server and desktop app keep working.
CREATE TABLE calls (
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    workspace_id uuid NOT NULL REFERENCES workspaces (id),
    channel_id uuid NOT NULL,
    by_id uuid NOT NULL,
    began_at timestamptz NOT NULL DEFAULT now(),
    -- When there were two in it for the first time.
    met_at timestamptz,
    ended_at timestamptz,
    -- The caller gave up before anyone came: it need not wait for the caller either.
    stopped boolean NOT NULL DEFAULT false,
    -- The line in the channel that says how it went.
    message_id uuid,
    UNIQUE (workspace_id, id),
    FOREIGN KEY (workspace_id, channel_id) REFERENCES channels (workspace_id, id),
    FOREIGN KEY (workspace_id, by_id) REFERENCES memberships (workspace_id, user_id),
    FOREIGN KEY (workspace_id, message_id) REFERENCES messages (workspace_id, id)
        ON DELETE SET NULL (message_id)
);
-- One call at a time in a channel.
CREATE UNIQUE INDEX calls_running ON calls (workspace_id, channel_id) WHERE ended_at IS NULL;
CREATE UNIQUE INDEX calls_message ON calls (message_id) WHERE message_id IS NOT NULL;

CREATE TABLE call_people (
    workspace_id uuid NOT NULL REFERENCES workspaces (id),
    call_id uuid NOT NULL,
    user_id uuid NOT NULL,
    came_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (call_id, user_id),
    FOREIGN KEY (workspace_id, call_id) REFERENCES calls (workspace_id, id),
    FOREIGN KEY (workspace_id, user_id) REFERENCES memberships (workspace_id, user_id)
);

-- Who rang whom. It holds what the caller must not learn (`how`), so no row of it ever leaves the
-- server; kept for a day.
CREATE TABLE rings (
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    workspace_id uuid NOT NULL REFERENCES workspaces (id),
    call_id uuid NOT NULL,
    user_id uuid NOT NULL,
    by_id uuid NOT NULL,
    at timestamptz NOT NULL DEFAULT now(),
    until timestamptz NOT NULL,
    -- What the devices of the one called did, as domain::Ringing.
    how text NOT NULL CHECK (how IN ('loud', 'soft', 'silent', 'quiet')),
    -- They chose Do not disturb until then, if they said when.
    quiet_until timestamptz,
    -- The caller was told that they were in another call.
    in_call boolean NOT NULL DEFAULT false,
    ended_at timestamptz,
    answer text CHECK (answer IN ('accepted', 'declined', 'missed', 'stopped', 'gone')),
    said text NOT NULL DEFAULT '' CHECK (char_length(said) <= 80),
    CHECK ((ended_at IS NULL) = (answer IS NULL)),
    FOREIGN KEY (workspace_id, call_id) REFERENCES calls (workspace_id, id),
    FOREIGN KEY (workspace_id, user_id) REFERENCES memberships (workspace_id, user_id),
    FOREIGN KEY (workspace_id, by_id) REFERENCES memberships (workspace_id, user_id)
);
-- Nobody is rung twice at once into the same call by the same person.
CREATE UNIQUE INDEX rings_open ON rings (call_id, user_id, by_id) WHERE ended_at IS NULL;
CREATE INDEX rings_user ON rings (workspace_id, user_id, at);
CREATE INDEX rings_by ON rings (workspace_id, by_id, at);

DO $$
DECLARE
    name text;
BEGIN
    FOREACH name IN ARRAY ARRAY['calls', 'call_people', 'rings'] LOOP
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

ALTER TABLE memberships
    -- Whose calls ring for this person, as domain::RingsFrom.
    ADD COLUMN rings_from text NOT NULL DEFAULT 'all'
        CHECK (rings_from IN ('all', 'shared', 'nobody'));
ALTER TABLE channel_members
    -- Calls into this channel do not ring for this person.
    ADD COLUMN rings_off boolean NOT NULL DEFAULT false;
ALTER TABLE messages
    -- Deleted together with what else its author wrote, so it can be brought back with it.
    ADD COLUMN wiped boolean NOT NULL DEFAULT false,
    DROP CONSTRAINT messages_event_check,
    ADD CONSTRAINT messages_event_check CHECK (event IN ('pin', 'call'));
CREATE INDEX messages_wiped ON messages (workspace_id, author_id) WHERE wiped;

ALTER TABLE notifications DROP CONSTRAINT notifications_kind_check;
ALTER TABLE notifications ADD CONSTRAINT notifications_kind_check
    CHECK (kind IN ('mention', 'assigned', 'reply', 'comment', 'moved', 'pull_opened',
                    'pull_merged', 'pull_closed', 'week_submitted', 'week_approved',
                    'week_rejected', 'shout', 'missed_call'));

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
                      'workspace_ban', 'rings_from'))
    NOT VALID;
ALTER TABLE change_log DROP CONSTRAINT change_log_check;
ALTER TABLE change_log ADD CONSTRAINT change_log_check
    CHECK (entity IN ('member', 'rate', 'currency', 'time_zone', 'week_approval', 'calendar',
                      'role', 'invitation', 'workspace', 'channel', 'channel_member',
                      'channel_read', 'channel_notify', 'message', 'saved_message',
                      'chat_notice', 'week_notice', 'time_out', 'channel_ban',
                      'workspace_ban', 'rings_from')
           OR project_id IS NOT NULL)
    NOT VALID;
