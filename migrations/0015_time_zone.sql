-- Time zones and status history (P2-M04): the workspace's own days for charts and the nightly
-- run, and an index for replaying recent activity. A defaulted column, a widened check and an
-- index only, so the previous desktop build keeps working.
ALTER TABLE workspaces ADD COLUMN time_zone text NOT NULL DEFAULT 'UTC'
    CHECK (length(time_zone) BETWEEN 1 AND 64);

CREATE INDEX activity_recent ON activity (workspace_id, created_at);

ALTER TABLE change_log DROP CONSTRAINT change_log_entity_check;
ALTER TABLE change_log ADD CONSTRAINT change_log_entity_check
    CHECK (entity IN ('project', 'workflow_state', 'issue', 'member', 'view', 'project_member',
                      'comment', 'reaction', 'notification', 'label', 'milestone', 'attachment',
                      'purge', 'time_entry', 'rate', 'budget', 'project_cost', 'currency',
                      'repo', 'git_link', 'cycle', 'time_zone'))
    NOT VALID;

-- The time zone belongs to no project, like the currency.
ALTER TABLE change_log DROP CONSTRAINT change_log_check;
ALTER TABLE change_log ADD CONSTRAINT change_log_check
    CHECK (entity IN ('member', 'rate', 'currency', 'time_zone') OR project_id IS NOT NULL)
    NOT VALID;
