-- Project roles stream as their own change rows. Widening only: every existing row passed the
-- narrower check, so skip the full-table scan.
ALTER TABLE change_log DROP CONSTRAINT change_log_entity_check;
ALTER TABLE change_log ADD CONSTRAINT change_log_entity_check
    CHECK (entity IN ('project', 'workflow_state', 'issue', 'member', 'view', 'project_member'))
    NOT VALID;
