-- Inbox (P1-M17): assignments notify too, and notifications stream to their person through
-- change_log. Widening checks only, so the previous desktop build keeps working.
ALTER TABLE notifications DROP CONSTRAINT notifications_kind_check;
ALTER TABLE notifications ADD CONSTRAINT notifications_kind_check
    CHECK (kind IN ('mention', 'assigned'));

ALTER TABLE change_log DROP CONSTRAINT change_log_entity_check;
ALTER TABLE change_log ADD CONSTRAINT change_log_entity_check
    CHECK (entity IN ('project', 'workflow_state', 'issue', 'member', 'view', 'project_member',
                      'comment', 'reaction', 'notification'))
    NOT VALID;

-- The Inbox snapshot: a person's newest notifications.
CREATE INDEX notifications_inbox ON notifications (workspace_id, user_id, created_at DESC);
