-- Who gets into a workspace, and for how long. It only adds: an app or a server from before this
-- works with it as it did.

-- When everybody signed in before has to sign in again: a whole workspace, or one person in it. Both
-- say nothing about the other workspaces of the same sign-in.
ALTER TABLE workspaces
    ADD COLUMN signed_out_at timestamptz,
    -- Days after which everybody signs in again, used or not.
    ADD COLUMN session_days smallint CHECK (session_days IN (1, 7, 30, 90)),
    -- The only domains whose addresses get in; none for all.
    ADD COLUMN email_domains text[] NOT NULL DEFAULT '{}'
        CHECK (cardinality(email_domains) <= 10),
    ADD COLUMN second_step boolean NOT NULL DEFAULT false;

ALTER TABLE memberships ADD COLUMN signed_out_at timestamptz;

-- When this sign-in passed the second step.
ALTER TABLE sessions ADD COLUMN second_step_at timestamptz;

-- An API token ends with what it was made with. Those from before this name nothing, and stay.
ALTER TABLE api_tokens
    ADD COLUMN provider text,
    -- Not a reference: sign-ins that ended are deleted, their tokens are not.
    ADD COLUMN session_id uuid,
    ADD COLUMN expires_at timestamptz;

-- When the link mailed to the address was used to join, for an account that does not prove by itself
-- that the mailbox is its own.
ALTER TABLE invitations ADD COLUMN proven_at timestamptz;

-- The app that makes someone's six-digit codes. The server reads it by its person alone, as it
-- belongs to no workspace.
CREATE TABLE second_steps (
    user_id uuid PRIMARY KEY REFERENCES users (id),
    -- Encrypted with a key that is not in the database.
    secret bytea NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    -- Null until a first code was right.
    confirmed_at timestamptz,
    -- The half minute of the last code that was right: a code works once.
    used_step bigint NOT NULL DEFAULT 0,
    -- SHA-256 of the codes for a lost phone; a used one is taken out.
    spare bytea[] NOT NULL DEFAULT '{}',
    -- Wrong codes in a row, and when the last came: after a few, none is looked at for a while.
    wrong smallint NOT NULL DEFAULT 0,
    wrong_at timestamptz
);
