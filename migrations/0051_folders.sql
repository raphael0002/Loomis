-- Folders for a project's documents (phase 6, part 6). A folder in the trash takes along what lies in
-- it without marking it, so it comes back as it was. A new table and an empty column only: older apps
-- go on listing every document, without folders.
CREATE TABLE folders (
    id uuid PRIMARY KEY,
    workspace_id uuid NOT NULL REFERENCES workspaces (id),
    project_id uuid NOT NULL,
    -- NULL at the top.
    parent_id uuid CHECK (parent_id <> id),
    name text NOT NULL CHECK (char_length(name) BETWEEN 1 AND 80),
    archived_at timestamptz,
    created_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (id, project_id),
    FOREIGN KEY (project_id, workspace_id) REFERENCES projects (id, workspace_id),
    FOREIGN KEY (parent_id, project_id) REFERENCES folders (id, project_id)
);
CREATE INDEX folders_project ON folders (project_id);
CREATE INDEX folders_parent ON folders (parent_id) WHERE parent_id IS NOT NULL;
CREATE INDEX folders_trash ON folders (workspace_id, archived_at) WHERE archived_at IS NOT NULL;
ALTER TABLE folders ENABLE ROW LEVEL SECURITY;
ALTER TABLE folders FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON folders
    USING (workspace_id = NULLIF(current_setting('app.workspace_id', true), '')::uuid)
    WITH CHECK (workspace_id = NULLIF(current_setting('app.workspace_id', true), '')::uuid);

ALTER TABLE attachments
    -- NULL for a document at the top, and for whatever is no document.
    ADD COLUMN folder_id uuid,
    ADD CONSTRAINT attachments_folder FOREIGN KEY (folder_id, project_id)
        REFERENCES folders (id, project_id) NOT VALID,
    ADD CONSTRAINT attachments_folder_documents
        CHECK (folder_id IS NULL OR (issue_id IS NULL AND project_id IS NOT NULL)) NOT VALID;
CREATE INDEX attachments_folder ON attachments (folder_id) WHERE folder_id IS NOT NULL;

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
                      'workspace_ban', 'rings_from', 'folder'))
    NOT VALID;
