-- Pictures of people and workspaces, and the abstract shape a workspace wears without one. Only the
-- server's own small copies are kept, never what was sent. A picture is replaced by another row, so
-- that whoever has its number has the picture for good. New columns are empty: older apps go on.
CREATE TABLE pictures (
    id uuid PRIMARY KEY,
    bytes bytea NOT NULL CHECK (octet_length(bytes) BETWEEN 1 AND 262144),
    created_at timestamptz NOT NULL DEFAULT now()
);
ALTER TABLE pictures ALTER COLUMN bytes SET STORAGE EXTERNAL;

ALTER TABLE users ADD COLUMN picture_id uuid REFERENCES pictures (id);
ALTER TABLE workspaces
    ADD COLUMN picture_id uuid REFERENCES pictures (id),
    -- Which of the app's looks: a shape in a colour.
    ADD COLUMN look smallint CHECK (look BETWEEN 0 AND 95);
