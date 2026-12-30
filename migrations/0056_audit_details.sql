-- Where each thing in the audit log was done from: the address, the app and the sign-in. Entries
-- from before this keep none, and an older app reads the log as it did.
ALTER TABLE sessions
    -- As the last request of the sign-in came in.
    ADD COLUMN ip inet,
    ADD COLUMN app text CHECK (char_length(app) <= 120);

ALTER TABLE audit_log
    ADD COLUMN ip inet,
    ADD COLUMN app text NOT NULL DEFAULT '' CHECK (char_length(app) <= 120),
    ADD COLUMN provider text,
    -- Not a reference: sign-ins that ended are deleted, their entries are not.
    ADD COLUMN session_id uuid,
    DROP CONSTRAINT audit_log_kind_check,
    ADD CONSTRAINT audit_log_kind_check
        CHECK (kind IN ('role', 'member', 'security', 'private', 'sign_in', 'work'));

CREATE INDEX audit_log_by_actor ON audit_log (workspace_id, actor_id, at DESC, id DESC);

-- The entries that every way of reading the log shows for the same filters. Row-level security
-- holds inside it as outside.
CREATE FUNCTION audit_found(kinds text[], search text, person uuid, from_ms bigint,
                            until_ms bigint, address text)
RETURNS SETOF audit_log LANGUAGE sql STABLE AS $$
    SELECT a.* FROM audit_log a LEFT JOIN users u ON u.id = a.actor_id
    WHERE (kinds IS NULL OR a.kind = ANY(kinds))
      AND (person IS NULL OR a.actor_id = person)
      AND (from_ms IS NULL OR a.at >= to_timestamp(from_ms / 1000.0))
      AND (until_ms IS NULL OR a.at < to_timestamp(until_ms / 1000.0))
      AND (address IS NULL OR host(a.ip) = address)
      AND strpos(lower(concat_ws(' ', a.what, u.name, u.email, a.device, host(a.ip))),
                 lower(search)) > 0
$$;
