-- Better messages (phase 7): replies, lines about pins, telling a whole channel, channels that only
-- some write in, muting for a while and marking unread. New columns, wider checks and one more
-- right, so the previous server and desktop app keep working.
ALTER TABLE messages
    -- The message it replies to; empty once that is gone for good.
    ADD COLUMN reply_to uuid,
    ADD COLUMN shout text CHECK (shout IN ('everyone', 'here')),
    -- What happened, for a line that nobody wrote; `body` says it for older apps.
    ADD COLUMN event text CHECK (event IN ('pin')),
    ADD FOREIGN KEY (workspace_id, channel_id, reply_to)
        REFERENCES messages (workspace_id, channel_id, id) ON DELETE SET NULL (reply_to);
CREATE INDEX messages_reply ON messages (reply_to) WHERE reply_to IS NOT NULL;

ALTER TABLE channels
    ADD COLUMN writers text NOT NULL DEFAULT 'everyone' CHECK (writers IN ('everyone', 'chosen'));

ALTER TABLE channel_members
    -- Chosen to write where only chosen people do.
    ADD COLUMN writes boolean NOT NULL DEFAULT false,
    ADD COLUMN muted_until timestamptz,
    -- As far as they had read before they marked the channel unread: what a direct channel's other
    -- person sees, and what no email tells of again.
    ADD COLUMN seen_up_to bigint NOT NULL DEFAULT 0;

-- Joined emoji with skin tones are up to 10 characters long.
ALTER TABLE message_reactions
    DROP CONSTRAINT message_reactions_emoji_check,
    ADD CONSTRAINT message_reactions_emoji_check CHECK (char_length(emoji) BETWEEN 1 AND 16);

ALTER TABLE notifications
    DROP CONSTRAINT notifications_kind_check,
    ADD CONSTRAINT notifications_kind_check
        CHECK (kind IN ('mention', 'assigned', 'reply', 'comment', 'moved', 'pull_opened',
                        'pull_merged', 'pull_closed', 'week_submitted', 'week_approved',
                        'week_rejected', 'shout'));

-- Telling everyone in a channel: whoever runs the workspace or a team. The table's own policy
-- would hide every role from this update.
ALTER TABLE roles NO FORCE ROW LEVEL SECURITY;
UPDATE roles SET levels = levels || '{"TellEveryone": "All"}'
    WHERE kind IN ('owner', 'admin', 'team_lead');
ALTER TABLE roles FORCE ROW LEVEL SECURITY;

-- As in 0034, with that right; domain::RoleKind::rights is the same table.
CREATE OR REPLACE FUNCTION seed_roles() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    INSERT INTO roles (id, workspace_id, kind, name, description, levels) VALUES
        (gen_random_uuid(), NEW.id, 'owner', 'Owner',
         'Full control, including billing and deleting the workspace.',
         '{"SeeProjects": "All", "EditTasks": "All", "PlanTimeline": "All",
           "CreateProjects": "All", "SeeTime": "All", "ApproveTime": "All", "SeePeople": "All",
           "SeeBudgets": "All", "SeeRates": "All", "ManageBilling": "All", "PostPublicly": "All",
           "CreateChannels": "All", "ManageMembers": "All", "ManageRoles": "All",
           "ReadAudit": "All", "TellEveryone": "All"}'),
        (gen_random_uuid(), NEW.id, 'admin', 'Admin',
         'Runs the workspace. Cannot change billing or remove the owner.',
         '{"SeeProjects": "All", "EditTasks": "All", "PlanTimeline": "All",
           "CreateProjects": "All", "SeeTime": "All", "ApproveTime": "All", "SeePeople": "All",
           "SeeBudgets": "All", "SeeRates": "All", "PostPublicly": "All", "CreateChannels": "All",
           "ManageMembers": "All", "ManageRoles": "All", "ReadAudit": "All",
           "TellEveryone": "All"}'),
        (gen_random_uuid(), NEW.id, 'team_lead', 'Team lead',
         'Plans work and sees hours for their own team.',
         '{"SeeProjects": "Team", "EditTasks": "Team", "PlanTimeline": "All",
           "CreateProjects": "All", "SeeTime": "Team", "ApproveTime": "Team", "SeePeople": "Team",
           "PostPublicly": "All", "CreateChannels": "All", "TellEveryone": "All"}'),
        (gen_random_uuid(), NEW.id, 'member', 'Member',
         'Works in the projects they belong to.',
         '{"SeeProjects": "Team", "EditTasks": "Team", "PlanTimeline": "All", "SeeTime": "Own",
           "SeePeople": "Own", "PostPublicly": "All", "CreateChannels": "All"}'),
        (gen_random_uuid(), NEW.id, 'guest', 'Guest',
         'For clients. Sees only the projects you choose, and never money.',
         '{"SeeProjects": "Team", "EditTasks": "Own"}');
    RETURN NULL;
END;
$$;
