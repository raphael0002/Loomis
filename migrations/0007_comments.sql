-- Comments, reactions, issue activity and mention notifications (P1-M16). History is read when an
-- issue is opened; comments and reactions also stream through change_log while it is open.
CREATE TABLE comments (
    id uuid PRIMARY KEY,
    workspace_id uuid NOT NULL REFERENCES workspaces (id),
    project_id uuid NOT NULL,
    issue_id uuid NOT NULL,
    author_id uuid NOT NULL,
    parent_id uuid,
    body_md text NOT NULL CHECK (char_length(body_md) BETWEEN 1 AND 10000),
    created_at timestamptz NOT NULL DEFAULT now(),
    edited_at timestamptz,
    archived_at timestamptz,
    UNIQUE (id, issue_id),
    FOREIGN KEY (issue_id, project_id) REFERENCES issues (id, project_id),
    FOREIGN KEY (project_id, workspace_id) REFERENCES projects (id, workspace_id),
    FOREIGN KEY (workspace_id, author_id) REFERENCES memberships (workspace_id, user_id),
    FOREIGN KEY (parent_id, issue_id) REFERENCES comments (id, issue_id)
);
CREATE INDEX comments_issue ON comments (issue_id, created_at);

CREATE TABLE comment_reactions (
    comment_id uuid NOT NULL REFERENCES comments (id),
    user_id uuid NOT NULL,
    workspace_id uuid NOT NULL REFERENCES workspaces (id),
    reaction text NOT NULL
        CHECK (reaction IN ('thumbs_up', 'heart', 'party', 'laugh', 'eyes', 'thanks')),
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (comment_id, user_id, reaction),
    FOREIGN KEY (workspace_id, user_id) REFERENCES memberships (workspace_id, user_id)
);

CREATE TABLE activity (
    id uuid PRIMARY KEY,
    workspace_id uuid NOT NULL REFERENCES workspaces (id),
    issue_id uuid NOT NULL REFERENCES issues (id),
    actor_id uuid,
    actor_kind text NOT NULL DEFAULT 'user' CHECK (actor_kind IN ('user', 'agent', 'integration')),
    field text NOT NULL CHECK (field IN ('created', 'title', 'description', 'state', 'priority',
                                         'type', 'assignee', 'archived')),
    old_value text,
    new_value text,
    created_at timestamptz NOT NULL DEFAULT now(),
    FOREIGN KEY (workspace_id, actor_id) REFERENCES memberships (workspace_id, user_id)
);
CREATE INDEX activity_issue ON activity (issue_id, created_at);

CREATE TABLE notifications (
    id uuid PRIMARY KEY,
    workspace_id uuid NOT NULL REFERENCES workspaces (id),
    user_id uuid NOT NULL,
    kind text NOT NULL CHECK (kind IN ('mention')),
    issue_id uuid NOT NULL REFERENCES issues (id),
    comment_id uuid REFERENCES comments (id),
    actor_id uuid,
    created_at timestamptz NOT NULL DEFAULT now(),
    read_at timestamptz,
    snoozed_until timestamptz,
    UNIQUE (user_id, comment_id, kind),
    FOREIGN KEY (workspace_id, user_id) REFERENCES memberships (workspace_id, user_id),
    FOREIGN KEY (workspace_id, actor_id) REFERENCES memberships (workspace_id, user_id)
);
CREATE INDEX notifications_user ON notifications (workspace_id, user_id, created_at)
    WHERE read_at IS NULL;

ALTER TABLE comments ENABLE ROW LEVEL SECURITY;
ALTER TABLE comments FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON comments
    USING (workspace_id = NULLIF(current_setting('app.workspace_id', true), '')::uuid)
    WITH CHECK (workspace_id = NULLIF(current_setting('app.workspace_id', true), '')::uuid);
ALTER TABLE comment_reactions ENABLE ROW LEVEL SECURITY;
ALTER TABLE comment_reactions FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON comment_reactions
    USING (workspace_id = NULLIF(current_setting('app.workspace_id', true), '')::uuid)
    WITH CHECK (workspace_id = NULLIF(current_setting('app.workspace_id', true), '')::uuid);
ALTER TABLE activity ENABLE ROW LEVEL SECURITY;
ALTER TABLE activity FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON activity
    USING (workspace_id = NULLIF(current_setting('app.workspace_id', true), '')::uuid)
    WITH CHECK (workspace_id = NULLIF(current_setting('app.workspace_id', true), '')::uuid);
ALTER TABLE notifications ENABLE ROW LEVEL SECURITY;
ALTER TABLE notifications FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON notifications
    USING (workspace_id = NULLIF(current_setting('app.workspace_id', true), '')::uuid)
    WITH CHECK (workspace_id = NULLIF(current_setting('app.workspace_id', true), '')::uuid);

-- Widening only: every existing row passed the narrower check, so skip the full-table scan.
ALTER TABLE change_log DROP CONSTRAINT change_log_entity_check;
ALTER TABLE change_log ADD CONSTRAINT change_log_entity_check
    CHECK (entity IN ('project', 'workflow_state', 'issue', 'member', 'view', 'project_member',
                      'comment', 'reaction'))
    NOT VALID;
