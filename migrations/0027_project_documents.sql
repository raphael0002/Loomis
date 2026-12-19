-- A project document (architecture, SRS, ...) is an attachment on no issue. Rows with an issue
-- keep their composite key to it; the project key covers documents.
ALTER TABLE attachments ALTER COLUMN issue_id DROP NOT NULL;
ALTER TABLE attachments ADD CONSTRAINT attachments_project_fkey
    FOREIGN KEY (project_id) REFERENCES projects (id);
CREATE INDEX attachments_project_documents ON attachments (project_id) WHERE issue_id IS NULL;
