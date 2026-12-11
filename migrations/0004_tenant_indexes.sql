-- Snapshot reads filter by tenant only through RLS; index the tenant first so a connect reads
-- its own workspace's rows instead of every workspace's.
CREATE INDEX workflow_states_workspace ON workflow_states (workspace_id, project_id, sort_key)
    WHERE archived_at IS NULL;
CREATE INDEX issues_workspace ON issues (workspace_id, project_id, number);
