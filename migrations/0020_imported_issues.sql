-- Importer keys (P2-M11): which issue an exported row became, so a re-import makes none twice.
-- New table only.
CREATE TABLE imported_issues (
    workspace_id uuid NOT NULL REFERENCES workspaces (id),
    project_id uuid NOT NULL,
    source text NOT NULL CHECK (source IN ('jira', 'linear', 'csv')),
    external text NOT NULL CHECK (length(external) BETWEEN 1 AND 400),
    issue_id uuid NOT NULL REFERENCES issues (id),
    imported_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (project_id, source, external),
    FOREIGN KEY (project_id, workspace_id) REFERENCES projects (id, workspace_id)
);

ALTER TABLE imported_issues ENABLE ROW LEVEL SECURITY;
ALTER TABLE imported_issues FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON imported_issues
    USING (workspace_id = NULLIF(current_setting('app.workspace_id', true), '')::uuid)
    WITH CHECK (workspace_id = NULLIF(current_setting('app.workspace_id', true), '')::uuid);
