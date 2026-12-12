-- Money (P1-M20): rates, budgets and the workspace currency. New tables, a defaulted column and
-- a widened check only, so the previous desktop build keeps working.
ALTER TABLE workspaces ADD COLUMN currency char(3) NOT NULL DEFAULT 'USD'
    CHECK (currency ~ '^[A-Z]{3}$');

-- Owners start with finance access; someone has to be able to grant it. Forced RLS would hide
-- every workspace's rows from this update, so it is lifted for it, inside this transaction.
ALTER TABLE memberships NO FORCE ROW LEVEL SECURITY;
UPDATE memberships SET can_view_financials = true WHERE role = 'owner';
ALTER TABLE memberships FORCE ROW LEVEL SECURITY;

CREATE TABLE rates (
    id uuid PRIMARY KEY,
    workspace_id uuid NOT NULL REFERENCES workspaces (id),
    user_id uuid NOT NULL,
    project_id uuid,
    cost_rate bigint NOT NULL CHECK (cost_rate >= 0),
    bill_rate bigint CHECK (bill_rate >= 0),
    currency char(3) NOT NULL CHECK (currency ~ '^[A-Z]{3}$'),
    effective_from date NOT NULL,
    archived_at timestamptz,
    created_at timestamptz NOT NULL DEFAULT now(),
    FOREIGN KEY (workspace_id, user_id) REFERENCES memberships (workspace_id, user_id),
    FOREIGN KEY (project_id, workspace_id) REFERENCES projects (id, workspace_id)
);
-- A rate holds until the next one starts, so one rate per member, project and start day.
CREATE UNIQUE INDEX rates_one_per_day ON rates (workspace_id, user_id, project_id, effective_from)
    NULLS NOT DISTINCT WHERE archived_at IS NULL;

CREATE TABLE budgets (
    project_id uuid NOT NULL,
    workspace_id uuid NOT NULL REFERENCES workspaces (id),
    kind text NOT NULL CHECK (kind IN ('hours', 'money')),
    amount bigint NOT NULL CHECK (amount > 0),
    currency char(3) CHECK (currency ~ '^[A-Z]{3}$'),
    thresholds smallint[] NOT NULL DEFAULT '{50,80,100}',
    archived_at timestamptz,
    PRIMARY KEY (project_id, kind),
    CHECK ((kind = 'money') = (currency IS NOT NULL)),
    FOREIGN KEY (project_id, workspace_id) REFERENCES projects (id, workspace_id)
);

ALTER TABLE change_log DROP CONSTRAINT change_log_entity_check;
ALTER TABLE change_log ADD CONSTRAINT change_log_entity_check
    CHECK (entity IN ('project', 'workflow_state', 'issue', 'member', 'view', 'project_member',
                      'comment', 'reaction', 'notification', 'label', 'milestone', 'attachment',
                      'purge', 'time_entry', 'rate', 'budget', 'project_cost', 'currency'))
    NOT VALID;
-- A default rate and the currency belong to no project, like a member.
ALTER TABLE change_log DROP CONSTRAINT change_log_check;
ALTER TABLE change_log ADD CONSTRAINT change_log_check
    CHECK (entity IN ('member', 'rate', 'currency') OR project_id IS NOT NULL) NOT VALID;

ALTER TABLE rates ENABLE ROW LEVEL SECURITY;
ALTER TABLE rates FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON rates
    USING (workspace_id = NULLIF(current_setting('app.workspace_id', true), '')::uuid)
    WITH CHECK (workspace_id = NULLIF(current_setting('app.workspace_id', true), '')::uuid);

ALTER TABLE budgets ENABLE ROW LEVEL SECURITY;
ALTER TABLE budgets FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON budgets
    USING (workspace_id = NULLIF(current_setting('app.workspace_id', true), '')::uuid)
    WITH CHECK (workspace_id = NULLIF(current_setting('app.workspace_id', true), '')::uuid);

-- Project cost reads a project's live entries on every time write and rate change.
CREATE INDEX time_entries_project ON time_entries (project_id) INCLUDE (user_id, work_date, minutes)
    WHERE archived_at IS NULL;
