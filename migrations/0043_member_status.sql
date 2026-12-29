-- Live status (phase 6, ADR 0015): what a person set theirs to, and when they were last here. Not in
-- the change log, which goes to everyone's device. No row means automatic. Written without the
-- workspace's writer lock, as no client is sent a row of it. A new table and an empty column only.
CREATE TABLE member_status (
    workspace_id uuid NOT NULL REFERENCES workspaces (id),
    user_id uuid NOT NULL,
    choice text NOT NULL DEFAULT 'automatic'
        CHECK (choice IN ('automatic', 'away', 'do_not_disturb', 'appear_offline')),
    until timestamptz,
    note text NOT NULL DEFAULT '' CHECK (char_length(note) <= 80),
    note_until timestamptz,
    -- Written once, when the last device leaves; never a history.
    last_seen timestamptz,
    hides_last_seen boolean NOT NULL DEFAULT false,
    -- What others see of the text and of hiding "last seen" while this person appears offline: as it
    -- was before, as someone who is gone changes nothing.
    outward_note text NOT NULL DEFAULT '' CHECK (char_length(outward_note) <= 80),
    outward_note_until timestamptz,
    outward_hides_last_seen boolean NOT NULL DEFAULT false,
    PRIMARY KEY (workspace_id, user_id),
    FOREIGN KEY (workspace_id, user_id) REFERENCES memberships (workspace_id, user_id),
    CHECK (choice <> 'do_not_disturb' OR until IS NOT NULL)
);
ALTER TABLE member_status ENABLE ROW LEVEL SECURITY;
ALTER TABLE member_status FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON member_status
    USING (workspace_id = NULLIF(current_setting('app.workspace_id', true), '')::uuid)
    WITH CHECK (workspace_id = NULLIF(current_setting('app.workspace_id', true), '')::uuid);

-- How far others were told that this member read, while they read on and appeared offline; it stands
-- until they read again and may be seen to.
ALTER TABLE channel_members ADD COLUMN told_up_to bigint;
