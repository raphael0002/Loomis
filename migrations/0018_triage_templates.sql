-- Triage, templates and recurring issues (P2-M07). New tables and defaulted columns only, so the
-- previous desktop build keeps working.

-- An issue that is in but not accepted yet: on the Triage page, not on the board or list.
ALTER TABLE issues ADD COLUMN triage boolean NOT NULL DEFAULT false;
-- The recurring issue an issue was made from, and the day of that occurrence: one issue each.
ALTER TABLE issues ADD COLUMN recurring_id uuid, ADD COLUMN recurring_on date;
CREATE UNIQUE INDEX issues_recurring_once ON issues (recurring_id, recurring_on)
    WHERE recurring_id IS NOT NULL;

CREATE TABLE issue_templates (
    id uuid PRIMARY KEY,
    workspace_id uuid NOT NULL REFERENCES workspaces (id),
    project_id uuid NOT NULL,
    name text NOT NULL CHECK (length(name) BETWEEN 1 AND 60),
    title text NOT NULL DEFAULT '' CHECK (length(title) <= 200),
    description_md text NOT NULL DEFAULT '',
    issue_type text NOT NULL DEFAULT 'task'
        CHECK (issue_type IN ('task', 'bug', 'feature', 'improvement')),
    priority smallint NOT NULL DEFAULT 0 CHECK (priority BETWEEN 0 AND 4),
    labels uuid[] NOT NULL DEFAULT '{}',
    estimate smallint CHECK (estimate BETWEEN 0 AND 1000),
    created_by uuid NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    archived_at timestamptz,
    FOREIGN KEY (project_id, workspace_id) REFERENCES projects (id, workspace_id),
    FOREIGN KEY (workspace_id, created_by) REFERENCES memberships (workspace_id, user_id)
);
CREATE INDEX issue_templates_project ON issue_templates (project_id) WHERE archived_at IS NULL;

CREATE TABLE recurring_issues (
    id uuid PRIMARY KEY,
    workspace_id uuid NOT NULL REFERENCES workspaces (id),
    project_id uuid NOT NULL,
    template_id uuid NOT NULL REFERENCES issue_templates (id),
    starts_on date NOT NULL,
    every_days integer NOT NULL CHECK (every_days BETWEEN 1 AND 365),
    next_on date NOT NULL,
    created_by uuid NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    archived_at timestamptz,
    FOREIGN KEY (project_id, workspace_id) REFERENCES projects (id, workspace_id),
    FOREIGN KEY (workspace_id, created_by) REFERENCES memberships (workspace_id, user_id)
);
-- The nightly run reads the due ones.
CREATE INDEX recurring_issues_due ON recurring_issues (workspace_id, next_on)
    WHERE archived_at IS NULL;

ALTER TABLE change_log DROP CONSTRAINT change_log_entity_check;
ALTER TABLE change_log ADD CONSTRAINT change_log_entity_check
    CHECK (entity IN ('project', 'workflow_state', 'issue', 'member', 'view', 'project_member',
                      'comment', 'reaction', 'notification', 'label', 'milestone', 'attachment',
                      'purge', 'time_entry', 'rate', 'budget', 'project_cost', 'currency',
                      'expense', 'billing', 'project_profit', 'week_approval', 'template',
                      'recurring'))
    NOT VALID;

ALTER TABLE issue_templates ENABLE ROW LEVEL SECURITY;
ALTER TABLE issue_templates FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON issue_templates
    USING (workspace_id = NULLIF(current_setting('app.workspace_id', true), '')::uuid)
    WITH CHECK (workspace_id = NULLIF(current_setting('app.workspace_id', true), '')::uuid);

ALTER TABLE recurring_issues ENABLE ROW LEVEL SECURITY;
ALTER TABLE recurring_issues FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON recurring_issues
    USING (workspace_id = NULLIF(current_setting('app.workspace_id', true), '')::uuid)
    WITH CHECK (workspace_id = NULLIF(current_setting('app.workspace_id', true), '')::uuid);
