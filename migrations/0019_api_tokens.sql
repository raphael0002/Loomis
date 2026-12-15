-- API tokens (P2-M10): a personal credential for the public REST API. Like sessions, this is a
-- sign-in table read before a workspace is known (by the hash), so it has no RLS; every
-- management query filters on workspace and user.
CREATE TABLE api_tokens (
    id uuid PRIMARY KEY,
    workspace_id uuid NOT NULL REFERENCES workspaces (id),
    user_id uuid NOT NULL,
    name text NOT NULL CHECK (length(name) BETWEEN 1 AND 60),
    token_hash bytea NOT NULL UNIQUE,
    created_at timestamptz NOT NULL DEFAULT now(),
    last_used_at timestamptz,
    revoked_at timestamptz,
    FOREIGN KEY (workspace_id, user_id) REFERENCES memberships (workspace_id, user_id)
);
CREATE INDEX api_tokens_user ON api_tokens (workspace_id, user_id);
