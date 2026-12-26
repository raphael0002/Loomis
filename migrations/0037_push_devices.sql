-- Phones that get notifications (P4-M05): one per sign-in, gone with it. The token is Firebase's
-- address of the app on that phone. A user's sessions belong to no workspace, so there is no
-- tenant policy here. A new table only.
CREATE TABLE push_devices (
    session_id uuid PRIMARY KEY REFERENCES sessions (id) ON DELETE CASCADE,
    -- One phone has one person: whoever signed in on it last.
    token text NOT NULL UNIQUE CHECK (length(token) BETWEEN 1 AND 4096),
    updated_at timestamptz NOT NULL DEFAULT now()
);
