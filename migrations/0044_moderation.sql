-- Rights and moderation of calls and chats (phase 7): time outs, bans, call limits, channel
-- managers and four more rights. New tables, and columns that are empty or have a default, so the
-- previous server and desktop app keep working.
CREATE TABLE time_outs (
    workspace_id uuid NOT NULL REFERENCES workspaces (id),
    user_id uuid NOT NULL,
    -- Over by itself then; nothing has to remove the row.
    until timestamptz NOT NULL,
    by_id uuid NOT NULL,
    reason text NOT NULL DEFAULT '' CHECK (char_length(reason) <= 200),
    PRIMARY KEY (workspace_id, user_id),
    FOREIGN KEY (workspace_id, user_id) REFERENCES memberships (workspace_id, user_id),
    FOREIGN KEY (workspace_id, by_id) REFERENCES memberships (workspace_id, user_id)
);

CREATE TABLE channel_bans (
    workspace_id uuid NOT NULL REFERENCES workspaces (id),
    channel_id uuid NOT NULL,
    user_id uuid NOT NULL,
    by_id uuid NOT NULL,
    at timestamptz NOT NULL DEFAULT now(),
    -- The channel's name then, for the banned person, who gets no row of the channel.
    name text NOT NULL,
    reason text NOT NULL DEFAULT '' CHECK (char_length(reason) <= 200),
    PRIMARY KEY (workspace_id, channel_id, user_id),
    FOREIGN KEY (workspace_id, channel_id) REFERENCES channels (workspace_id, id),
    FOREIGN KEY (workspace_id, user_id) REFERENCES memberships (workspace_id, user_id),
    FOREIGN KEY (workspace_id, by_id) REFERENCES memberships (workspace_id, user_id)
);
CREATE INDEX channel_bans_user ON channel_bans (workspace_id, user_id);

CREATE TABLE workspace_bans (
    workspace_id uuid NOT NULL REFERENCES workspaces (id),
    user_id uuid NOT NULL,
    -- As it was then: no invitation to it, whoever signs in with it later.
    email text NOT NULL CHECK (email = lower(email)),
    by_id uuid NOT NULL,
    at timestamptz NOT NULL DEFAULT now(),
    -- Empty until someone lifts it.
    until timestamptz,
    reason text NOT NULL DEFAULT '' CHECK (char_length(reason) <= 200),
    -- The ban suspended them, so lifting it lets them back in.
    suspended boolean NOT NULL,
    PRIMARY KEY (workspace_id, user_id),
    FOREIGN KEY (workspace_id, user_id) REFERENCES memberships (workspace_id, user_id),
    FOREIGN KEY (workspace_id, by_id) REFERENCES memberships (workspace_id, user_id)
);
CREATE INDEX workspace_bans_email ON workspace_bans (workspace_id, email);

-- What moderators took from someone in a call; gone when it is lifted or the call is over. Not in
-- the change log: it is shown live with the call.
CREATE TABLE call_limits (
    workspace_id uuid NOT NULL REFERENCES workspaces (id),
    channel_id uuid NOT NULL,
    user_id uuid NOT NULL,
    muted_by uuid,
    sound_off_by uuid,
    PRIMARY KEY (workspace_id, channel_id, user_id),
    CHECK (muted_by IS NOT NULL OR sound_off_by IS NOT NULL),
    FOREIGN KEY (workspace_id, channel_id) REFERENCES channels (workspace_id, id),
    FOREIGN KEY (workspace_id, user_id) REFERENCES memberships (workspace_id, user_id),
    FOREIGN KEY (workspace_id, muted_by) REFERENCES memberships (workspace_id, user_id),
    FOREIGN KEY (workspace_id, sound_off_by) REFERENCES memberships (workspace_id, user_id)
);

DO $$
DECLARE
    name text;
BEGIN
    FOREACH name IN ARRAY ARRAY['time_outs', 'channel_bans', 'workspace_bans', 'call_limits'] LOOP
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
-- Whoever signs in learns which workspace banned them, and why, before any workspace is known.
CREATE POLICY self ON workspace_bans FOR SELECT
    USING (user_id = NULLIF(current_setting('app.user_id', true), '')::uuid);

ALTER TABLE channels
    -- Most people in its call; empty for as many as any call holds.
    ADD COLUMN call_places smallint CHECK (call_places BETWEEN 2 AND 25);
ALTER TABLE channel_members
    -- Named to moderate the channel and its calls.
    ADD COLUMN manager boolean NOT NULL DEFAULT false;
ALTER TABLE memberships
    -- Why they were suspended, for as long as they are.
    ADD COLUMN suspended_reason text NOT NULL DEFAULT ''
        CHECK (char_length(suspended_reason) <= 200);

-- The end of a ban from the workspace lets its person in again.
ALTER TABLE jobs DROP CONSTRAINT jobs_kind_check;
ALTER TABLE jobs ADD CONSTRAINT jobs_kind_check
    CHECK (kind IN ('nightly', 'webhooks', 'mail', 'notices', 'bans'));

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
                      'workspace_ban'))
    NOT VALID;
ALTER TABLE change_log DROP CONSTRAINT change_log_check;
ALTER TABLE change_log ADD CONSTRAINT change_log_check
    CHECK (entity IN ('member', 'rate', 'currency', 'time_zone', 'week_approval', 'calendar',
                      'role', 'invitation', 'workspace', 'channel', 'channel_member',
                      'channel_read', 'channel_notify', 'message', 'saved_message',
                      'chat_notice', 'week_notice', 'time_out', 'channel_ban',
                      'workspace_ban')
           OR project_id IS NOT NULL)
    NOT VALID;

-- The four rights of calls and moderation. A role someone made does not say which one it was copied
-- from, so it gets what goes with the rights it has: whoever manages members moderates people and
-- calls, whoever approves a team's time moderates calls like a team lead, and every role but a
-- guest's calls people and shows a screen. The table's own policy would hide every role from this.
ALTER TABLE roles NO FORCE ROW LEVEL SECURITY;
UPDATE roles SET levels = levels || '{"CallPeople": "All", "ShareScreen": "All"}'
    WHERE kind NOT IN ('guest', 'custom_guest');
UPDATE roles SET levels = levels || '{"ModerateCalls": "All"}'
    WHERE kind IN ('owner', 'admin', 'team_lead')
        OR (kind = 'custom' AND (levels ->> 'ManageMembers' = 'All'
                                 OR levels ->> 'ApproveTime' IN ('Team', 'All')));
UPDATE roles SET levels = levels || '{"ModeratePeople": "All"}'
    WHERE kind IN ('owner', 'admin')
        OR (kind = 'custom' AND levels ->> 'ManageMembers' = 'All');
ALTER TABLE roles FORCE ROW LEVEL SECURITY;

-- As in 0040, with those rights; domain::RoleKind::rights is the same table.
CREATE OR REPLACE FUNCTION seed_roles() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    INSERT INTO roles (id, workspace_id, kind, name, description, levels) VALUES
        (gen_random_uuid(), NEW.id, 'owner', 'Owner',
         'Full control, including billing and deleting the workspace.',
         '{"SeeProjects": "All", "EditTasks": "All", "PlanTimeline": "All",
           "CreateProjects": "All", "SeeTime": "All", "ApproveTime": "All", "SeePeople": "All",
           "SeeBudgets": "All", "SeeRates": "All", "ManageBilling": "All", "PostPublicly": "All",
           "CreateChannels": "All", "ManageMembers": "All", "ManageRoles": "All",
           "ReadAudit": "All", "TellEveryone": "All", "CallPeople": "All", "ShareScreen": "All",
           "ModerateCalls": "All", "ModeratePeople": "All"}'),
        (gen_random_uuid(), NEW.id, 'admin', 'Admin',
         'Runs the workspace. Cannot change billing or remove the owner.',
         '{"SeeProjects": "All", "EditTasks": "All", "PlanTimeline": "All",
           "CreateProjects": "All", "SeeTime": "All", "ApproveTime": "All", "SeePeople": "All",
           "SeeBudgets": "All", "SeeRates": "All", "PostPublicly": "All", "CreateChannels": "All",
           "ManageMembers": "All", "ManageRoles": "All", "ReadAudit": "All",
           "TellEveryone": "All", "CallPeople": "All", "ShareScreen": "All",
           "ModerateCalls": "All", "ModeratePeople": "All"}'),
        (gen_random_uuid(), NEW.id, 'team_lead', 'Team lead',
         'Plans work and sees hours for their own team.',
         '{"SeeProjects": "Team", "EditTasks": "Team", "PlanTimeline": "All",
           "CreateProjects": "All", "SeeTime": "Team", "ApproveTime": "Team", "SeePeople": "Team",
           "PostPublicly": "All", "CreateChannels": "All", "TellEveryone": "All",
           "CallPeople": "All", "ShareScreen": "All", "ModerateCalls": "All"}'),
        (gen_random_uuid(), NEW.id, 'member', 'Member',
         'Works in the projects they belong to.',
         '{"SeeProjects": "Team", "EditTasks": "Team", "PlanTimeline": "All", "SeeTime": "Own",
           "SeePeople": "Own", "PostPublicly": "All", "CreateChannels": "All",
           "CallPeople": "All", "ShareScreen": "All"}'),
        (gen_random_uuid(), NEW.id, 'guest', 'Guest',
         'For clients. Sees only the projects you choose, and never money.',
         '{"SeeProjects": "Team", "EditTasks": "Own"}');
    RETURN NULL;
END;
$$;
