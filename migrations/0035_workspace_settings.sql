-- What Settings changes: who a workspace lets in and for how long, how a person shows in it, and
-- how long its invite link works. Every default is what held before.
ALTER TABLE workspaces
    -- Days without use after which its people's sign-ins end; empty for never.
    ADD COLUMN idle_days smallint CHECK (idle_days IN (1, 7, 30)),
    -- The sign-in methods that open it.
    ADD COLUMN providers text[] NOT NULL DEFAULT '{google,microsoft,github}'
        CHECK (cardinality(providers) > 0 AND providers <@ '{google,microsoft,github}'),
    ADD COLUMN invite_code_expires_at timestamptz,
    ADD CHECK (invite_code IS NOT NULL OR invite_code_expires_at IS NULL);

ALTER TABLE sessions
    -- What the person signed in with; empty for sign-ins from before this was kept.
    ADD COLUMN provider text CHECK (provider IN ('google', 'microsoft', 'github'));

ALTER TABLE memberships
    ADD COLUMN title text NOT NULL DEFAULT '' CHECK (char_length(title) <= 60),
    -- The usual day, in minutes from midnight.
    ADD COLUMN starts_minute smallint CHECK (starts_minute BETWEEN 0 AND 1439),
    ADD COLUMN ends_minute smallint CHECK (ends_minute BETWEEN 0 AND 1439),
    -- Agreed hours a week.
    ADD COLUMN week_minutes smallint NOT NULL DEFAULT 2400 CHECK (week_minutes BETWEEN 0 AND 10080),
    ADD CHECK ((starts_minute IS NULL) = (ends_minute IS NULL));

ALTER TABLE change_log DROP CONSTRAINT change_log_entity_check;
ALTER TABLE change_log ADD CONSTRAINT change_log_entity_check
    CHECK (entity IN ('project', 'workflow_state', 'issue', 'member', 'view', 'project_member',
                      'comment', 'reaction', 'notification', 'label', 'milestone', 'attachment',
                      'purge', 'time_entry', 'rate', 'budget', 'project_cost', 'currency',
                      'repo', 'git_link', 'cycle', 'time_zone',
                      'expense', 'billing', 'project_profit', 'week_approval', 'template',
                      'recurring', 'dependency', 'webhook', 'milestone_link', 'calendar',
                      'role', 'invitation', 'workspace'))
    NOT VALID;
ALTER TABLE change_log DROP CONSTRAINT change_log_check;
ALTER TABLE change_log ADD CONSTRAINT change_log_check
    CHECK (entity IN ('member', 'rate', 'currency', 'time_zone', 'week_approval', 'calendar',
                      'role', 'invitation', 'workspace')
           OR project_id IS NOT NULL)
    NOT VALID;
