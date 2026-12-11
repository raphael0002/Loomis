-- Refresh-token rotation keeps the previous hash: presenting it again means the token was
-- stolen, and the server revokes the session (ADR 0004).
ALTER TABLE sessions
    ADD COLUMN previous_refresh_hash bytea UNIQUE CHECK (length(previous_refresh_hash) = 32);

-- One account per provider per user: a different Google account that later claims the same
-- email cannot attach itself to an existing user.
CREATE UNIQUE INDEX identities_one_per_provider ON identities (user_id, provider);
