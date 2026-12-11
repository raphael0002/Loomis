-- Schema v1. Every workspace table is isolated by row-level security on app.workspace_id,
-- set per transaction by the server. FORCE applies the policy to the owning role too.
-- Foreign keys bypass RLS, so every reference is composite with workspace_id (or project_id),
-- and every user reference goes through memberships of the same workspace.

CREATE TABLE workspaces (
    id uuid PRIMARY KEY,
    name text NOT NULL CHECK (length(name) BETWEEN 1 AND 100),
    slug text NOT NULL UNIQUE CHECK (slug ~ '^[a-z0-9][a-z0-9-]{1,39}$'),
    settings jsonb NOT NULL DEFAULT '{}',
    created_at timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE users (
    id uuid PRIMARY KEY,
    email text NOT NULL UNIQUE CHECK (email = lower(email) AND position('@' in email) > 1),
    name text NOT NULL CHECK (length(name) BETWEEN 1 AND 100),
    avatar_url text,
    timezone text NOT NULL DEFAULT 'UTC',
    locale text NOT NULL DEFAULT 'en',
    created_at timestamptz NOT NULL DEFAULT now()
);

-- One row per provider account; a person signing in with Google and Microsoft is one user.
CREATE TABLE identities (
    provider text NOT NULL CHECK (provider IN ('google', 'microsoft')),
    subject text NOT NULL CHECK (length(subject) BETWEEN 1 AND 255),
    user_id uuid NOT NULL REFERENCES users (id),
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (provider, subject)
);
CREATE INDEX identities_user ON identities (user_id);

CREATE TABLE memberships (
    workspace_id uuid NOT NULL REFERENCES workspaces (id),
    user_id uuid NOT NULL REFERENCES users (id),
    role text NOT NULL CHECK (role IN ('owner', 'admin', 'member', 'guest')),
    can_view_financials boolean NOT NULL DEFAULT false,
    status text NOT NULL DEFAULT 'active' CHECK (status IN ('active', 'archived')),
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id, user_id)
);
CREATE INDEX memberships_user ON memberships (user_id);

CREATE TABLE projects (
    id uuid PRIMARY KEY,
    workspace_id uuid NOT NULL REFERENCES workspaces (id),
    key text NOT NULL CHECK (key ~ '^[A-Z][A-Z0-9]{1,9}$'),
    name text NOT NULL CHECK (length(name) BETWEEN 1 AND 100),
    icon text,
    color text NOT NULL CHECK (color ~ '^#[0-9A-Fa-f]{6}$'),
    lead_id uuid,
    visibility text NOT NULL DEFAULT 'public' CHECK (visibility IN ('public', 'private')),
    health text CHECK (health IN ('on_track', 'at_risk', 'off_track')),
    start_date date,
    target_date date,
    issue_counter integer NOT NULL DEFAULT 0 CHECK (issue_counter >= 0),
    created_at timestamptz NOT NULL DEFAULT now(),
    archived_at timestamptz,
    UNIQUE (workspace_id, key),
    UNIQUE (id, workspace_id),
    FOREIGN KEY (workspace_id, lead_id) REFERENCES memberships (workspace_id, user_id)
);

-- Money lives apart from projects so it streams only to users with can_view_financials.
CREATE TABLE project_financials (
    project_id uuid PRIMARY KEY,
    workspace_id uuid NOT NULL REFERENCES workspaces (id),
    billing_type text NOT NULL DEFAULT 'non_billable'
        CHECK (billing_type IN ('non_billable', 'time_materials', 'fixed_fee')),
    fee_amount bigint CHECK (fee_amount >= 0),
    currency char(3) NOT NULL CHECK (currency ~ '^[A-Z]{3}$'),
    FOREIGN KEY (project_id, workspace_id) REFERENCES projects (id, workspace_id)
);

CREATE TABLE project_members (
    project_id uuid NOT NULL,
    workspace_id uuid NOT NULL REFERENCES workspaces (id),
    user_id uuid NOT NULL,
    role text NOT NULL CHECK (role IN ('lead', 'member', 'viewer')),
    PRIMARY KEY (project_id, user_id),
    FOREIGN KEY (project_id, workspace_id) REFERENCES projects (id, workspace_id),
    FOREIGN KEY (workspace_id, user_id) REFERENCES memberships (workspace_id, user_id)
);
CREATE INDEX project_members_user ON project_members (user_id);

CREATE TABLE workflow_states (
    id uuid PRIMARY KEY,
    workspace_id uuid NOT NULL REFERENCES workspaces (id),
    project_id uuid NOT NULL,
    name text NOT NULL CHECK (length(name) BETWEEN 1 AND 50),
    category text NOT NULL
        CHECK (category IN ('backlog', 'todo', 'in_progress', 'done', 'canceled')),
    sort_key text COLLATE "C" NOT NULL,
    color text CHECK (color ~ '^#[0-9A-Fa-f]{6}$'),
    archived_at timestamptz,
    UNIQUE (id, project_id),
    FOREIGN KEY (project_id, workspace_id) REFERENCES projects (id, workspace_id)
);
CREATE INDEX workflow_states_project ON workflow_states (project_id, sort_key);

CREATE TABLE issues (
    id uuid PRIMARY KEY,
    workspace_id uuid NOT NULL REFERENCES workspaces (id),
    project_id uuid NOT NULL,
    number integer NOT NULL CHECK (number > 0),
    title text NOT NULL CHECK (length(title) BETWEEN 1 AND 500),
    description_md text NOT NULL DEFAULT '' CHECK (length(description_md) <= 200000),
    state_id uuid NOT NULL,
    type text NOT NULL DEFAULT 'task' CHECK (type IN ('task', 'bug', 'feature', 'improvement')),
    priority smallint NOT NULL DEFAULT 0 CHECK (priority BETWEEN 0 AND 4),
    assignee_id uuid,
    creator_id uuid NOT NULL,
    parent_id uuid CHECK (parent_id <> id),
    estimate_points smallint CHECK (estimate_points >= 0),
    estimate_minutes integer CHECK (estimate_minutes >= 0),
    start_date date,
    due_date date,
    sort_key text COLLATE "C" NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    started_at timestamptz,
    completed_at timestamptz,
    canceled_at timestamptz,
    archived_at timestamptz,
    UNIQUE (project_id, number),
    UNIQUE (id, project_id),
    FOREIGN KEY (project_id, workspace_id) REFERENCES projects (id, workspace_id),
    FOREIGN KEY (state_id, project_id) REFERENCES workflow_states (id, project_id),
    FOREIGN KEY (parent_id, project_id) REFERENCES issues (id, project_id),
    FOREIGN KEY (workspace_id, assignee_id) REFERENCES memberships (workspace_id, user_id),
    FOREIGN KEY (workspace_id, creator_id) REFERENCES memberships (workspace_id, user_id)
);
CREATE INDEX issues_board ON issues (project_id, state_id, sort_key);
CREATE INDEX issues_assignee ON issues (assignee_id) WHERE assignee_id IS NOT NULL;

-- Append-only total order of changes. Writers hold a per-workspace advisory lock, so within a
-- workspace sync_id order equals commit order; cursors are per workspace. payload is the row
-- after the change (protocol::Row, MessagePack).
CREATE TABLE change_log (
    sync_id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    workspace_id uuid NOT NULL REFERENCES workspaces (id),
    project_id uuid,
    entity text NOT NULL CHECK (entity IN ('project', 'workflow_state', 'issue', 'member')),
    entity_id uuid NOT NULL,
    op text NOT NULL CHECK (op IN ('insert', 'update')),
    payload bytea NOT NULL,
    actor_id uuid,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    CHECK (entity = 'member' OR project_id IS NOT NULL),
    FOREIGN KEY (project_id, workspace_id) REFERENCES projects (id, workspace_id),
    FOREIGN KEY (workspace_id, actor_id) REFERENCES memberships (workspace_id, user_id)
);
CREATE INDEX change_log_workspace ON change_log (workspace_id, sync_id);

CREATE FUNCTION change_log_append_only() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    RAISE EXCEPTION 'change_log is append-only';
END $$;
CREATE TRIGGER change_log_no_update_delete BEFORE UPDATE OR DELETE ON change_log
    FOR EACH ROW EXECUTE FUNCTION change_log_append_only();
CREATE TRIGGER change_log_no_truncate BEFORE TRUNCATE ON change_log
    FOR EACH STATEMENT EXECUTE FUNCTION change_log_append_only();

-- Sign-in sessions (ADR 0004): only SHA-256 hashes of tokens are stored.
CREATE TABLE sessions (
    id uuid PRIMARY KEY,
    user_id uuid NOT NULL REFERENCES users (id),
    access_hash bytea NOT NULL UNIQUE CHECK (length(access_hash) = 32),
    refresh_hash bytea NOT NULL UNIQUE CHECK (length(refresh_hash) = 32),
    access_expires_at timestamptz NOT NULL,
    refresh_expires_at timestamptz NOT NULL,
    device_name text CHECK (length(device_name) <= 100),
    created_at timestamptz NOT NULL DEFAULT now(),
    last_used_at timestamptz NOT NULL DEFAULT now(),
    revoked_at timestamptz
);
CREATE INDEX sessions_user ON sessions (user_id);

ALTER TABLE workspaces ENABLE ROW LEVEL SECURITY;
ALTER TABLE workspaces FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON workspaces
    USING (id = NULLIF(current_setting('app.workspace_id', true), '')::uuid)
    WITH CHECK (id = NULLIF(current_setting('app.workspace_id', true), '')::uuid);

DO $$
DECLARE t text;
BEGIN
    FOREACH t IN ARRAY ARRAY['memberships', 'projects', 'project_financials', 'project_members',
                             'workflow_states', 'issues', 'change_log']
    LOOP
        EXECUTE format('ALTER TABLE %I ENABLE ROW LEVEL SECURITY', t);
        EXECUTE format('ALTER TABLE %I FORCE ROW LEVEL SECURITY', t);
        EXECUTE format(
            'CREATE POLICY tenant ON %I USING (workspace_id = NULLIF(current_setting(%L, true), %L)::uuid) '
            'WITH CHECK (workspace_id = NULLIF(current_setting(%L, true), %L)::uuid)',
            t, 'app.workspace_id', '', 'app.workspace_id', '');
    END LOOP;
END $$;
