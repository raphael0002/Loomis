-- A sprint's name and goal, and when someone completed it (P2-M14 E). Nullable columns only, so the
-- previous server and desktop build keep working.
ALTER TABLE cycles
    ADD COLUMN name text CHECK (char_length(name) BETWEEN 1 AND 60),
    ADD COLUMN goal text CHECK (char_length(goal) BETWEEN 1 AND 200),
    ADD COLUMN completed_at timestamptz;
