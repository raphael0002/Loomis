-- Issue dependencies (P2-M01): one issue waits on another. New table only; a removed
-- dependency stays as a row with `removed_at`, like every archive.
CREATE TABLE issue_dependencies (
    workspace_id uuid NOT NULL REFERENCES workspaces (id),
    project_id uuid NOT NULL,
    blocker_id uuid NOT NULL REFERENCES issues (id),
    blocked_id uuid NOT NULL REFERENCES issues (id),
    removed_at timestamptz,
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (blocker_id, blocked_id),
    CHECK (blocker_id <> blocked_id),
    FOREIGN KEY (project_id, workspace_id) REFERENCES projects (id, workspace_id)
);
CREATE INDEX issue_dependencies_blocked ON issue_dependencies (blocked_id)
    WHERE removed_at IS NULL;

ALTER TABLE change_log DROP CONSTRAINT change_log_entity_check;
ALTER TABLE change_log ADD CONSTRAINT change_log_entity_check
    CHECK (entity IN ('project', 'workflow_state', 'issue', 'member', 'view', 'project_member',
                      'comment', 'reaction', 'notification', 'label', 'milestone', 'attachment',
                      'purge', 'time_entry', 'rate', 'budget', 'project_cost', 'currency',
                      'expense', 'billing', 'project_profit', 'week_approval', 'template',
                      'recurring', 'dependency'))
    NOT VALID;

ALTER TABLE issue_dependencies ENABLE ROW LEVEL SECURITY;
ALTER TABLE issue_dependencies FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON issue_dependencies
    USING (workspace_id = NULLIF(current_setting('app.workspace_id', true), '')::uuid)
    WITH CHECK (workspace_id = NULLIF(current_setting('app.workspace_id', true), '')::uuid);
