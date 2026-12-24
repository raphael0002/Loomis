-- Every refresh token a session has retired, not only the last one: any of them presented again
-- means a copy was stolen, and the server ends the session (ADR 0004). Hashes only; they go with
-- their session. A user's sessions belong to no workspace, so there is no tenant policy here.
CREATE TABLE retired_refresh_tokens (
    refresh_hash bytea PRIMARY KEY CHECK (length(refresh_hash) = 32),
    session_id uuid NOT NULL REFERENCES sessions (id) ON DELETE CASCADE,
    retired_at timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX retired_refresh_tokens_session ON retired_refresh_tokens (session_id);

INSERT INTO retired_refresh_tokens (refresh_hash, session_id, retired_at)
SELECT previous_refresh_hash, id, last_used_at FROM sessions
WHERE previous_refresh_hash IS NOT NULL;
