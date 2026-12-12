-- GitHub (P1-M22): repos connected to projects by a per-repo webhook, receipts of its deliveries,
-- and the branches, pull requests and commits that name issues. New tables only, so the previous
-- desktop build keeps working.

-- Holds each repo's webhook secret. A delivery finds its repo before it knows the workspace, so
-- like jobs this table has no row-level security; every read for a workspace names it.
CREATE TABLE github_repos (
    id uuid PRIMARY KEY,
    workspace_id uuid NOT NULL REFERENCES workspaces (id),
    project_id uuid NOT NULL,
    full_name text NOT NULL CHECK (full_name ~ '^[A-Za-z0-9-]{1,39}/[A-Za-z0-9._-]{1,100}$'),
    secret text NOT NULL CHECK (char_length(secret) BETWEEN 32 AND 128),
    created_by uuid NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    archived_at timestamptz,
    FOREIGN KEY (project_id, workspace_id) REFERENCES projects (id, workspace_id),
    FOREIGN KEY (workspace_id, created_by) REFERENCES memberships (workspace_id, user_id)
);
CREATE UNIQUE INDEX github_repos_live ON github_repos (project_id, lower(full_name))
    WHERE archived_at IS NULL;
CREATE INDEX github_repos_workspace ON github_repos (workspace_id);

-- GitHub retries a delivery it thinks failed; its id is applied once. Pruned nightly.
CREATE TABLE github_deliveries (
    repo_id uuid NOT NULL REFERENCES github_repos (id),
    delivery text NOT NULL CHECK (char_length(delivery) BETWEEN 1 AND 100),
    received_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (repo_id, delivery)
);
CREATE INDEX github_deliveries_age ON github_deliveries (received_at);

CREATE TABLE git_links (
    id uuid PRIMARY KEY,
    workspace_id uuid NOT NULL REFERENCES workspaces (id),
    project_id uuid NOT NULL,
    issue_id uuid NOT NULL,
    repo_id uuid NOT NULL REFERENCES github_repos (id),
    kind text NOT NULL CHECK (kind IN ('branch', 'pull', 'commit')),
    external text NOT NULL CHECK (char_length(external) BETWEEN 1 AND 255),
    title text NOT NULL CHECK (char_length(title) <= 300),
    url text NOT NULL CHECK (char_length(url) <= 500),
    state text NOT NULL CHECK (state IN ('open', 'draft', 'merged', 'closed')),
    -- A pull request that moved its issue: from where and to where, so closing it unmerged can
    -- put the issue back if nobody moved it since.
    moved_from uuid REFERENCES workflow_states (id),
    moved_to uuid REFERENCES workflow_states (id),
    updated_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (issue_id, repo_id, kind, external),
    FOREIGN KEY (issue_id, project_id) REFERENCES issues (id, project_id)
);
CREATE INDEX git_links_project ON git_links (project_id);

ALTER TABLE git_links ENABLE ROW LEVEL SECURITY;
ALTER TABLE git_links FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON git_links
    USING (workspace_id = NULLIF(current_setting('app.workspace_id', true), '')::uuid)
    WITH CHECK (workspace_id = NULLIF(current_setting('app.workspace_id', true), '')::uuid);

ALTER TABLE change_log DROP CONSTRAINT change_log_entity_check;
ALTER TABLE change_log ADD CONSTRAINT change_log_entity_check
    CHECK (entity IN ('project', 'workflow_state', 'issue', 'member', 'view', 'project_member',
                      'comment', 'reaction', 'notification', 'label', 'milestone', 'attachment',
                      'purge', 'time_entry', 'rate', 'budget', 'project_cost', 'currency',
                      'repo', 'git_link'))
    NOT VALID;
