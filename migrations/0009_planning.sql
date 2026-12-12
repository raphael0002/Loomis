-- Labels, milestones and attachments (P1-M18). New tables, a nullable column and widened
-- checks only, so the previous desktop build keeps working.
CREATE TABLE labels (
    id uuid PRIMARY KEY,
    workspace_id uuid NOT NULL REFERENCES workspaces (id),
    project_id uuid NOT NULL,
    name text NOT NULL CHECK (char_length(name) BETWEEN 1 AND 40),
    color text NOT NULL CHECK (color ~ '^#[0-9A-Fa-f]{6}$'),
    archived_at timestamptz,
    created_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (id, project_id),
    FOREIGN KEY (project_id, workspace_id) REFERENCES projects (id, workspace_id)
);
CREATE UNIQUE INDEX labels_name ON labels (project_id, lower(name)) WHERE archived_at IS NULL;

CREATE TABLE issue_labels (
    issue_id uuid NOT NULL,
    label_id uuid NOT NULL,
    workspace_id uuid NOT NULL REFERENCES workspaces (id),
    project_id uuid NOT NULL,
    PRIMARY KEY (issue_id, label_id),
    FOREIGN KEY (issue_id, project_id) REFERENCES issues (id, project_id),
    FOREIGN KEY (label_id, project_id) REFERENCES labels (id, project_id)
);

CREATE TABLE milestones (
    id uuid PRIMARY KEY,
    workspace_id uuid NOT NULL REFERENCES workspaces (id),
    project_id uuid NOT NULL,
    name text NOT NULL CHECK (char_length(name) BETWEEN 1 AND 80),
    target_date date,
    sort_key text NOT NULL COLLATE "C",
    archived_at timestamptz,
    created_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (id, project_id),
    FOREIGN KEY (project_id, workspace_id) REFERENCES projects (id, workspace_id)
);

ALTER TABLE issues ADD COLUMN milestone_id uuid;
ALTER TABLE issues ADD CONSTRAINT issues_milestone
    FOREIGN KEY (milestone_id, project_id) REFERENCES milestones (id, project_id);
CREATE INDEX issues_parent ON issues (parent_id) WHERE parent_id IS NOT NULL;

CREATE TABLE attachments (
    id uuid PRIMARY KEY,
    workspace_id uuid NOT NULL REFERENCES workspaces (id),
    project_id uuid NOT NULL,
    issue_id uuid NOT NULL,
    filename text NOT NULL CHECK (char_length(filename) BETWEEN 1 AND 200),
    size bigint NOT NULL CHECK (size BETWEEN 0 AND 26214400),
    mime text NOT NULL,
    uploader_id uuid NOT NULL,
    archived_at timestamptz,
    created_at timestamptz NOT NULL DEFAULT now(),
    FOREIGN KEY (issue_id, project_id) REFERENCES issues (id, project_id),
    FOREIGN KEY (workspace_id, uploader_id) REFERENCES memberships (workspace_id, user_id)
);
CREATE INDEX attachments_issue ON attachments (issue_id);

-- Bytes apart from metadata, so listing attachments never reads them.
CREATE TABLE attachment_blobs (
    attachment_id uuid PRIMARY KEY REFERENCES attachments (id),
    workspace_id uuid NOT NULL REFERENCES workspaces (id),
    bytes bytea NOT NULL
);
ALTER TABLE attachment_blobs ALTER COLUMN bytes SET STORAGE EXTERNAL;

ALTER TABLE activity DROP CONSTRAINT activity_field_check;
ALTER TABLE activity ADD CONSTRAINT activity_field_check
    CHECK (field IN ('created', 'title', 'description', 'state', 'priority', 'type', 'assignee',
                     'archived', 'labels', 'parent', 'milestone', 'due', 'estimate'))
    NOT VALID;

ALTER TABLE change_log DROP CONSTRAINT change_log_entity_check;
ALTER TABLE change_log ADD CONSTRAINT change_log_entity_check
    CHECK (entity IN ('project', 'workflow_state', 'issue', 'member', 'view', 'project_member',
                      'comment', 'reaction', 'notification', 'label', 'milestone', 'attachment',
                      'purge'))
    NOT VALID;

ALTER TABLE labels ENABLE ROW LEVEL SECURITY;
ALTER TABLE labels FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON labels
    USING (workspace_id = NULLIF(current_setting('app.workspace_id', true), '')::uuid)
    WITH CHECK (workspace_id = NULLIF(current_setting('app.workspace_id', true), '')::uuid);
ALTER TABLE issue_labels ENABLE ROW LEVEL SECURITY;
ALTER TABLE issue_labels FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON issue_labels
    USING (workspace_id = NULLIF(current_setting('app.workspace_id', true), '')::uuid)
    WITH CHECK (workspace_id = NULLIF(current_setting('app.workspace_id', true), '')::uuid);
ALTER TABLE milestones ENABLE ROW LEVEL SECURITY;
ALTER TABLE milestones FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON milestones
    USING (workspace_id = NULLIF(current_setting('app.workspace_id', true), '')::uuid)
    WITH CHECK (workspace_id = NULLIF(current_setting('app.workspace_id', true), '')::uuid);
ALTER TABLE attachments ENABLE ROW LEVEL SECURITY;
ALTER TABLE attachments FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON attachments
    USING (workspace_id = NULLIF(current_setting('app.workspace_id', true), '')::uuid)
    WITH CHECK (workspace_id = NULLIF(current_setting('app.workspace_id', true), '')::uuid);
ALTER TABLE attachment_blobs ENABLE ROW LEVEL SECURITY;
ALTER TABLE attachment_blobs FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON attachment_blobs
    USING (workspace_id = NULLIF(current_setting('app.workspace_id', true), '')::uuid)
    WITH CHECK (workspace_id = NULLIF(current_setting('app.workspace_id', true), '')::uuid);
