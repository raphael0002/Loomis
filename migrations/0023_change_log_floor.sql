-- Compaction (P1-M25) keeps each project's oldest change_log row as a floor, so
-- `lost_or_found_history` still sees that a project's history starts before a client's cursor.
-- This index finds each floor without scanning the log.
CREATE INDEX change_log_project_floor ON change_log (project_id, sync_id);

-- Retention deletes old rows, so only updates and truncation stay refused: history is never
-- rewritten, only let go.
DROP TRIGGER change_log_no_update_delete ON change_log;
CREATE TRIGGER change_log_no_update BEFORE UPDATE ON change_log
    FOR EACH ROW EXECUTE FUNCTION change_log_append_only();
