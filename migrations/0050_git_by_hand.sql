-- Links between a task and GitHub made and taken away by hand, and how a pull request's checks
-- stand.
ALTER TABLE git_links
    -- Taken away by a person: deliveries keep it up to date but never bring it back.
    ADD COLUMN archived_at timestamptz,
    -- The newest commit of a pull request, and how each check on it ended, by the check's name.
    ADD COLUMN head text CHECK (char_length(head) <= 64),
    ADD COLUMN runs jsonb NOT NULL DEFAULT '{}',
    ADD COLUMN checks text CHECK (checks IN ('running', 'passed', 'failed'));

-- A delivery finds the links of one pull request or commit.
CREATE INDEX git_links_external ON git_links (repo_id, kind, external);
CREATE INDEX git_links_head ON git_links (repo_id, head) WHERE head IS NOT NULL;
