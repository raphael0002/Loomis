-- Insights (P1-M21): a job queue, and a nightly run per workspace that snapshots its projects. New tables only, so the
-- previous desktop build keeps working. Project dates exist since 0001; their order is checked now.
ALTER TABLE projects ADD CONSTRAINT projects_dates_check CHECK (target_date >= start_date);

-- Server-side work queue. Rows hold ids and kinds only; each job runs in a transaction scoped to
-- its workspace, so the queue itself needs no row-level security.
CREATE TABLE jobs (
    id uuid PRIMARY KEY,
    workspace_id uuid NOT NULL REFERENCES workspaces (id),
    kind text NOT NULL CHECK (kind IN ('nightly')),
    payload jsonb NOT NULL DEFAULT '{}',
    run_at timestamptz NOT NULL,
    attempts integer NOT NULL DEFAULT 0,
    locked_until timestamptz,
    last_error text CHECK (length(last_error) <= 2000),
    created_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (workspace_id, kind)
);
CREATE INDEX jobs_due ON jobs (run_at);

CREATE TABLE daily_snapshots (
    workspace_id uuid NOT NULL REFERENCES workspaces (id),
    project_id uuid NOT NULL,
    day date NOT NULL,
    backlog integer NOT NULL,
    todo integer NOT NULL,
    in_progress integer NOT NULL,
    done integer NOT NULL,
    canceled integer NOT NULL,
    points_remaining integer NOT NULL,
    minutes_logged bigint NOT NULL,
    cost_minor bigint NOT NULL,
    PRIMARY KEY (project_id, day),
    FOREIGN KEY (project_id, workspace_id) REFERENCES projects (id, workspace_id)
);
ALTER TABLE daily_snapshots ENABLE ROW LEVEL SECURITY;
ALTER TABLE daily_snapshots FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON daily_snapshots
    USING (workspace_id = NULLIF(current_setting('app.workspace_id', true), '')::uuid)
    WITH CHECK (workspace_id = NULLIF(current_setting('app.workspace_id', true), '')::uuid);

-- One nightly job per existing workspace, at the next 00:05 UTC. Forced RLS would hide
-- every workspace from this statement, so it is lifted for it, inside this transaction.
ALTER TABLE workspaces NO FORCE ROW LEVEL SECURITY;
INSERT INTO jobs (id, workspace_id, kind, run_at)
SELECT gen_random_uuid(), id, 'nightly',
       (date_trunc('day', now() AT TIME ZONE 'UTC') + interval '1 day 5 minutes') AT TIME ZONE 'UTC'
FROM workspaces;
ALTER TABLE workspaces FORCE ROW LEVEL SECURITY;
