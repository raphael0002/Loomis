-- The time of the day a task is due, in minutes after midnight on the workspace's clock, as its due
-- date is one of the workspace's days. An empty column, so the previous server and apps keep working.
ALTER TABLE issues
    ADD COLUMN due_minute smallint CHECK (due_minute BETWEEN 0 AND 1439);
