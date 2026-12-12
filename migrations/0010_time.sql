-- Time tracking (P1-M19). A new table and a widened check only, so the previous desktop build
-- keeps working.
CREATE TABLE time_entries (
    id uuid PRIMARY KEY,
    workspace_id uuid NOT NULL REFERENCES workspaces (id),
    project_id uuid NOT NULL,
    issue_id uuid NOT NULL,
    user_id uuid NOT NULL,
    work_date date NOT NULL,
    started_at timestamptz,
    ended_at timestamptz,
    minutes integer NOT NULL DEFAULT 0 CHECK (minutes BETWEEN 0 AND 1440),
    billable boolean NOT NULL DEFAULT true,
    note text NOT NULL DEFAULT '' CHECK (char_length(note) <= 500),
    source text NOT NULL CHECK (source IN ('timer', 'manual')),
    archived_at timestamptz,
    created_at timestamptz NOT NULL DEFAULT now(),
    CHECK (source = 'manual' OR started_at IS NOT NULL),
    FOREIGN KEY (issue_id, project_id) REFERENCES issues (id, project_id),
    FOREIGN KEY (workspace_id, user_id) REFERENCES memberships (workspace_id, user_id)
);
-- Covers the per-issue sum of logged minutes without touching the table.
CREATE INDEX time_entries_issue ON time_entries (issue_id) INCLUDE (minutes) WHERE archived_at IS NULL;
CREATE INDEX time_entries_user_day ON time_entries (user_id, work_date);
-- One running timer per person in each workspace; each workspace sees and stops only its own.
CREATE UNIQUE INDEX time_entries_one_running ON time_entries (workspace_id, user_id)
    WHERE source = 'timer' AND ended_at IS NULL AND archived_at IS NULL;

ALTER TABLE change_log DROP CONSTRAINT change_log_entity_check;
ALTER TABLE change_log ADD CONSTRAINT change_log_entity_check
    CHECK (entity IN ('project', 'workflow_state', 'issue', 'member', 'view', 'project_member',
                      'comment', 'reaction', 'notification', 'label', 'milestone', 'attachment',
                      'purge', 'time_entry'))
    NOT VALID;

ALTER TABLE time_entries ENABLE ROW LEVEL SECURITY;
ALTER TABLE time_entries FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON time_entries
    USING (workspace_id = NULLIF(current_setting('app.workspace_id', true), '')::uuid)
    WITH CHECK (workspace_id = NULLIF(current_setting('app.workspace_id', true), '')::uuid);
