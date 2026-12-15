-- Weekly timesheet approval (P2-M06): a person submits a week, an admin approves or rejects it.
-- A submitted or approved week locks its time entries. New table only.
CREATE TABLE week_approvals (
    workspace_id uuid NOT NULL REFERENCES workspaces (id),
    user_id uuid NOT NULL,
    week_start date NOT NULL,
    status text NOT NULL CHECK (status IN ('submitted', 'approved', 'rejected')),
    note text NOT NULL DEFAULT '' CHECK (length(note) <= 200),
    decided_by uuid,
    decided_at timestamptz,
    updated_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id, user_id, week_start),
    FOREIGN KEY (workspace_id, user_id) REFERENCES memberships (workspace_id, user_id),
    FOREIGN KEY (workspace_id, decided_by) REFERENCES memberships (workspace_id, user_id),
    -- Only a decided week names who decided it.
    CHECK ((status = 'submitted') = (decided_by IS NULL))
);
CREATE INDEX week_approvals_pending ON week_approvals (workspace_id, status)
    WHERE status = 'submitted';

ALTER TABLE change_log DROP CONSTRAINT change_log_entity_check;
ALTER TABLE change_log ADD CONSTRAINT change_log_entity_check
    CHECK (entity IN ('project', 'workflow_state', 'issue', 'member', 'view', 'project_member',
                      'comment', 'reaction', 'notification', 'label', 'milestone', 'attachment',
                      'purge', 'time_entry', 'rate', 'budget', 'project_cost', 'currency',
                      'expense', 'billing', 'project_profit', 'week_approval'))
    NOT VALID;
-- An approval belongs to no project, like a member or the currency.
ALTER TABLE change_log DROP CONSTRAINT change_log_check;
ALTER TABLE change_log ADD CONSTRAINT change_log_check
    CHECK (entity IN ('member', 'rate', 'currency', 'week_approval') OR project_id IS NOT NULL)
    NOT VALID;

ALTER TABLE week_approvals ENABLE ROW LEVEL SECURITY;
ALTER TABLE week_approvals FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON week_approvals
    USING (workspace_id = NULLIF(current_setting('app.workspace_id', true), '')::uuid)
    WITH CHECK (workspace_id = NULLIF(current_setting('app.workspace_id', true), '')::uuid);
