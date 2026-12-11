-- Applied client mutations (ADR 0002): a replayed mutation id returns its original ack.
CREATE TABLE mutations (
    id uuid PRIMARY KEY,
    workspace_id uuid NOT NULL REFERENCES workspaces (id),
    user_id uuid NOT NULL,
    sync_id bigint NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    FOREIGN KEY (workspace_id, user_id) REFERENCES memberships (workspace_id, user_id)
);
ALTER TABLE mutations ENABLE ROW LEVEL SECURITY;
ALTER TABLE mutations FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON mutations
    USING (workspace_id = NULLIF(current_setting('app.workspace_id', true), '')::uuid)
    WITH CHECK (workspace_id = NULLIF(current_setting('app.workspace_id', true), '')::uuid);

-- A signed-in user may read their own memberships and those workspaces, across tenants, when
-- the server sets app.user_id. Read only: writes still need app.workspace_id.
CREATE POLICY self ON memberships FOR SELECT
    USING (user_id = NULLIF(current_setting('app.user_id', true), '')::uuid);
CREATE POLICY self ON workspaces FOR SELECT
    USING (id IN (SELECT workspace_id FROM memberships
                  WHERE user_id = NULLIF(current_setting('app.user_id', true), '')::uuid));
