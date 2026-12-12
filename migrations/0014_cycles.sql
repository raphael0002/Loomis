-- Cycles (P2-M03): optional time boxes per project, issues in them, and a nightly snapshot per
-- cycle day for burndown and burnup. New tables, a nullable column and widened checks only, so
-- the previous desktop build keeps working.
CREATE TABLE cycles (
    id uuid PRIMARY KEY,
    workspace_id uuid NOT NULL REFERENCES workspaces (id),
    project_id uuid NOT NULL,
    number integer NOT NULL CHECK (number > 0),
    starts_on date NOT NULL,
    ends_on date NOT NULL,
    archived_at timestamptz,
    created_at timestamptz NOT NULL DEFAULT now(),
    CHECK (ends_on >= starts_on AND ends_on - starts_on < 56),
    UNIQUE (id, project_id),
    UNIQUE (project_id, number),
    FOREIGN KEY (project_id, workspace_id) REFERENCES projects (id, workspace_id)
);
ALTER TABLE cycles ENABLE ROW LEVEL SECURITY;
ALTER TABLE cycles FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON cycles
    USING (workspace_id = NULLIF(current_setting('app.workspace_id', true), '')::uuid)
    WITH CHECK (workspace_id = NULLIF(current_setting('app.workspace_id', true), '')::uuid);

ALTER TABLE issues ADD COLUMN cycle_id uuid;
ALTER TABLE issues ADD CONSTRAINT issues_cycle
    FOREIGN KEY (cycle_id, project_id) REFERENCES cycles (id, project_id);
CREATE INDEX issues_cycle ON issues (cycle_id) WHERE cycle_id IS NOT NULL;

CREATE TABLE cycle_snapshots (
    workspace_id uuid NOT NULL REFERENCES workspaces (id),
    cycle_id uuid NOT NULL REFERENCES cycles (id),
    day date NOT NULL,
    scope_points integer NOT NULL,
    done_points integer NOT NULL,
    scope_issues integer NOT NULL,
    done_issues integer NOT NULL,
    PRIMARY KEY (cycle_id, day)
);
ALTER TABLE cycle_snapshots ENABLE ROW LEVEL SECURITY;
ALTER TABLE cycle_snapshots FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON cycle_snapshots
    USING (workspace_id = NULLIF(current_setting('app.workspace_id', true), '')::uuid)
    WITH CHECK (workspace_id = NULLIF(current_setting('app.workspace_id', true), '')::uuid);

ALTER TABLE activity DROP CONSTRAINT activity_field_check;
ALTER TABLE activity ADD CONSTRAINT activity_field_check
    CHECK (field IN ('created', 'title', 'description', 'state', 'priority', 'type', 'assignee',
                     'archived', 'labels', 'parent', 'milestone', 'due', 'estimate', 'cycle'))
    NOT VALID;

ALTER TABLE change_log DROP CONSTRAINT change_log_entity_check;
ALTER TABLE change_log ADD CONSTRAINT change_log_entity_check
    CHECK (entity IN ('project', 'workflow_state', 'issue', 'member', 'view', 'project_member',
                      'comment', 'reaction', 'notification', 'label', 'milestone', 'attachment',
                      'purge', 'time_entry', 'rate', 'budget', 'project_cost', 'currency',
                      'repo', 'git_link', 'cycle'))
    NOT VALID;
