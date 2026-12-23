-- GitHub health (P2-M14 G): when each connected repo's webhook last delivered and last failed, and
-- how new the news behind each pull request link is, so a late delivery cannot undo a newer one.
-- Nullable columns only, so the previous server and desktop build keep working.
ALTER TABLE github_repos
    ADD COLUMN last_delivery_at timestamptz,
    -- A fixed sentence of the server's own, never anything the sender wrote.
    ADD COLUMN last_error text CHECK (char_length(last_error) <= 200),
    ADD COLUMN last_error_at timestamptz;

-- GitHub's own updated_at of the pull request.
ALTER TABLE git_links ADD COLUMN github_updated_at timestamptz;
