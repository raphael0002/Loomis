-- Notices about comments, moves, pull requests and timesheet weeks, and email for what nobody
-- read. Additions and widened checks only: the previous server and desktop skip kinds they do
-- not know, and join issues or messages, which a week's notice has not.
ALTER TABLE notifications
    ADD COLUMN week_user uuid,
    ADD COLUMN week_start date,
    ADD FOREIGN KEY (workspace_id, week_user, week_start)
        REFERENCES week_approvals (workspace_id, user_id, week_start),
    -- When an email tells of it, unless it is read by then; empty once that is settled.
    ADD COLUMN mail_at timestamptz,
    DROP CONSTRAINT notifications_kind_check,
    ADD CONSTRAINT notifications_kind_check
        CHECK (kind IN ('mention', 'assigned', 'reply', 'comment', 'moved', 'pull_opened',
                        'pull_merged', 'pull_closed', 'week_submitted', 'week_approved',
                        'week_rejected')),
    DROP CONSTRAINT notifications_about_check,
    ADD CONSTRAINT notifications_about_check
        CHECK (num_nonnulls(issue_id, message_id, week_start) = 1
               AND (week_user IS NULL) = (week_start IS NULL));
CREATE INDEX notifications_mail ON notifications (workspace_id, mail_at)
    WHERE mail_at IS NOT NULL;

-- The number of the last direct message an email told of.
ALTER TABLE channel_members ADD COLUMN mailed_up_to bigint NOT NULL DEFAULT 0;

-- What a member wants email about; no row means everything. `link` turns it off from an email,
-- without signing in, and can do nothing else.
CREATE TABLE email_choices (
    workspace_id uuid NOT NULL REFERENCES workspaces (id),
    user_id uuid NOT NULL,
    link uuid NOT NULL DEFAULT gen_random_uuid(),
    tasks boolean NOT NULL DEFAULT true,
    chat boolean NOT NULL DEFAULT true,
    github boolean NOT NULL DEFAULT true,
    timesheets boolean NOT NULL DEFAULT true,
    PRIMARY KEY (workspace_id, user_id),
    FOREIGN KEY (workspace_id, user_id) REFERENCES memberships (workspace_id, user_id)
);
CREATE UNIQUE INDEX email_choices_link ON email_choices (link);
ALTER TABLE email_choices ENABLE ROW LEVEL SECURITY;
ALTER TABLE email_choices FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON email_choices
    USING (workspace_id = NULLIF(current_setting('app.workspace_id', true), '')::uuid)
    WITH CHECK (workspace_id = NULLIF(current_setting('app.workspace_id', true), '')::uuid);

-- Where a mail program's own "unsubscribe" goes; an invitation has none.
ALTER TABLE mail_outbox ADD COLUMN off_url text;

ALTER TABLE jobs DROP CONSTRAINT jobs_kind_check;
ALTER TABLE jobs ADD CONSTRAINT jobs_kind_check
    CHECK (kind IN ('nightly', 'webhooks', 'mail', 'notices'));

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
                      'chat_notice', 'week_notice'))
    NOT VALID;
ALTER TABLE change_log DROP CONSTRAINT change_log_check;
ALTER TABLE change_log ADD CONSTRAINT change_log_check
    CHECK (entity IN ('member', 'rate', 'currency', 'time_zone', 'week_approval', 'calendar',
                      'role', 'invitation', 'workspace', 'channel', 'channel_member',
                      'channel_read', 'channel_notify', 'message', 'saved_message',
                      'chat_notice', 'week_notice')
           OR project_id IS NOT NULL)
    NOT VALID;
