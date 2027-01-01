-- Subscriptions (P9): what a project pays for again and again, such as its domain and hosting.
-- One new table, columns that stay empty for what was there, and widened checks only: the
-- previous server and desktop skip rows and notices of kinds they do not know.
CREATE TABLE subscriptions (
    id uuid PRIMARY KEY,
    workspace_id uuid NOT NULL REFERENCES workspaces (id),
    project_id uuid NOT NULL,
    name text NOT NULL CHECK (length(name) BETWEEN 1 AND 80),
    provider text NOT NULL DEFAULT '' CHECK (length(provider) <= 80),
    kind text NOT NULL
        CHECK (kind IN ('domain', 'hosting', 'media', 'email', 'software', 'other')),
    amount bigint NOT NULL CHECK (amount > 0 AND amount <= 1000000000000000),
    currency char(3) NOT NULL CHECK (currency ~ '^[A-Z]{3}$'),
    -- Paid every `every` of `unit`.
    every smallint NOT NULL CHECK (every BETWEEN 1 AND 120),
    unit text NOT NULL CHECK (unit IN ('week', 'month', 'year')),
    started_on date,
    next_on date NOT NULL,
    -- The day of the month renewals keep to where a month has it, and the last one recorded.
    anchor smallint NOT NULL CHECK (anchor BETWEEN 1 AND 31),
    renewed_on date,
    auto boolean NOT NULL DEFAULT false,
    state text NOT NULL DEFAULT 'active' CHECK (state IN ('active', 'paused', 'cancelled')),
    url text NOT NULL DEFAULT ''
        CHECK (length(url) <= 500 AND (url = '' OR url ~* '^https?://')),
    note text NOT NULL DEFAULT '' CHECK (length(note) <= 200),
    person_id uuid,
    created_by uuid NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    archived_at timestamptz,
    UNIQUE (id, workspace_id),
    FOREIGN KEY (project_id, workspace_id) REFERENCES projects (id, workspace_id),
    FOREIGN KEY (workspace_id, person_id) REFERENCES memberships (workspace_id, user_id),
    FOREIGN KEY (workspace_id, created_by) REFERENCES memberships (workspace_id, user_id)
);
CREATE INDEX subscriptions_project ON subscriptions (project_id) WHERE archived_at IS NULL;
CREATE INDEX subscriptions_next ON subscriptions (workspace_id, next_on)
    WHERE archived_at IS NULL AND state = 'active';

ALTER TABLE subscriptions ENABLE ROW LEVEL SECURITY;
ALTER TABLE subscriptions FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON subscriptions
    USING (workspace_id = NULLIF(current_setting('app.workspace_id', true), '')::uuid)
    WITH CHECK (workspace_id = NULLIF(current_setting('app.workspace_id', true), '')::uuid);

-- A reminder of the renewal on `renews_on`, `days_before` it: each person gets each one once.
ALTER TABLE notifications
    ADD COLUMN subscription_id uuid,
    ADD COLUMN renews_on date,
    ADD COLUMN days_before smallint,
    ADD FOREIGN KEY (subscription_id, workspace_id) REFERENCES subscriptions (id, workspace_id),
    DROP CONSTRAINT notifications_kind_check,
    ADD CONSTRAINT notifications_kind_check
        CHECK (kind IN ('mention', 'assigned', 'reply', 'comment', 'moved', 'pull_opened',
                        'pull_merged', 'pull_closed', 'week_submitted', 'week_approved',
                        'week_rejected', 'shout', 'missed_call', 'reminder', 'renewal')),
    DROP CONSTRAINT notifications_about_check,
    ADD CONSTRAINT notifications_about_check
        CHECK (num_nonnulls(issue_id, message_id, week_start, subscription_id) = 1
               AND (week_user IS NULL) = (week_start IS NULL)
               AND num_nonnulls(subscription_id, renews_on, days_before) IN (0, 3));
CREATE UNIQUE INDEX notifications_renewal
    ON notifications (subscription_id, user_id, renews_on, days_before)
    WHERE subscription_id IS NOT NULL;

-- Widening only: every existing row passed the narrower check, so skip the full-table scan. Both
-- entities carry their project, so change_log_check stays as it is.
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
                      'channel_layout', 'subscription', 'renewal_notice'))
    NOT VALID;

-- Looks at what renews soon, each morning.
ALTER TABLE jobs DROP CONSTRAINT jobs_kind_check;
ALTER TABLE jobs ADD CONSTRAINT jobs_kind_check
    CHECK (kind IN ('nightly', 'webhooks', 'mail', 'notices', 'bans', 'later', 'renewals'));
