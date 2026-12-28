-- Releases: a milestone of its own kind, which tasks name beside their milestone and which is
-- shipped on a day. Older desktops show one as a milestone and cannot put tasks in it.
ALTER TABLE milestones
    ADD COLUMN kind text NOT NULL DEFAULT 'goal' CHECK (kind IN ('goal', 'release')),
    ADD COLUMN released_on date,
    ADD CONSTRAINT milestones_released CHECK (released_on IS NULL OR kind = 'release');

ALTER TABLE issues ADD COLUMN release_id uuid;
ALTER TABLE issues ADD CONSTRAINT issues_release
    FOREIGN KEY (release_id, project_id) REFERENCES milestones (id, project_id)
    -- Empty in every row so far; checking them all would hold the table up.
    NOT VALID;

ALTER TABLE activity DROP CONSTRAINT activity_field_check;
ALTER TABLE activity ADD CONSTRAINT activity_field_check
    CHECK (field IN ('created', 'title', 'description', 'state', 'priority', 'type', 'assignee',
                     'archived', 'labels', 'parent', 'milestone', 'release', 'due', 'estimate',
                     'cycle'))
    NOT VALID;
