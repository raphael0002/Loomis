-- Linked tasks on the timeline (platform phase 2): rules and gaps on links, links to milestones,
-- locked and first dates, bar colours, the company calendar and what each project does when a
-- linked task moves. New tables, defaulted or nullable columns and widened checks only, so the
-- previous desktop build keeps working.
ALTER TABLE issue_dependencies
    ADD COLUMN rule text NOT NULL DEFAULT 'finish_start'
        CHECK (rule IN ('finish_start', 'start_start', 'finish_finish', 'start_finish')),
    -- Working days between the two; below zero they overlap.
    ADD COLUMN gap_days smallint NOT NULL DEFAULT 0 CHECK (gap_days BETWEEN -10 AND 30);

-- A task and a milestone, either one first. One link per pair; removed ones stay, like tasks'.
CREATE TABLE milestone_links (
    workspace_id uuid NOT NULL REFERENCES workspaces (id),
    project_id uuid NOT NULL,
    milestone_id uuid NOT NULL,
    issue_id uuid NOT NULL,
    milestone_first boolean NOT NULL,
    rule text NOT NULL
        CHECK (rule IN ('finish_start', 'start_start', 'finish_finish', 'start_finish')),
    gap_days smallint NOT NULL CHECK (gap_days BETWEEN -10 AND 30),
    removed_at timestamptz,
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (milestone_id, issue_id),
    FOREIGN KEY (milestone_id, project_id) REFERENCES milestones (id, project_id),
    FOREIGN KEY (issue_id, project_id) REFERENCES issues (id, project_id),
    FOREIGN KEY (project_id, workspace_id) REFERENCES projects (id, workspace_id)
);
CREATE INDEX milestone_links_issue ON milestone_links (issue_id);
CREATE INDEX milestone_links_project ON milestone_links (project_id);

ALTER TABLE issues
    ADD COLUMN dates_locked boolean NOT NULL DEFAULT false,
    -- The first dates it was given: the original plan. Empty until the dates next change.
    ADD COLUMN first_start_date date,
    ADD COLUMN first_due_date date,
    ADD COLUMN bar_color text CHECK (bar_color ~ '^#[0-9A-Fa-f]{6}$');
ALTER TABLE milestones ADD COLUMN dates_locked boolean NOT NULL DEFAULT false;
ALTER TABLE projects ADD COLUMN linked_moves text NOT NULL DEFAULT 'if_needed'
    CHECK (linked_moves IN ('if_needed', 'together', 'leave'));

ALTER TABLE workspaces
    -- Monday first.
    ADD COLUMN work_week boolean[] NOT NULL DEFAULT '{t,t,t,t,t,f,f}'
        CHECK (cardinality(work_week) = 7 AND array_position(work_week, NULL) IS NULL
               AND true = ANY (work_week)),
    ADD COLUMN day_minutes smallint NOT NULL DEFAULT 480 CHECK (day_minutes BETWEEN 60 AND 1440);
CREATE TABLE company_days_off (
    workspace_id uuid NOT NULL REFERENCES workspaces (id),
    day date NOT NULL,
    name text NOT NULL CHECK (char_length(name) BETWEEN 1 AND 60),
    PRIMARY KEY (workspace_id, day)
);

ALTER TABLE change_log DROP CONSTRAINT change_log_entity_check;
ALTER TABLE change_log ADD CONSTRAINT change_log_entity_check
    CHECK (entity IN ('project', 'workflow_state', 'issue', 'member', 'view', 'project_member',
                      'comment', 'reaction', 'notification', 'label', 'milestone', 'attachment',
                      'purge', 'time_entry', 'rate', 'budget', 'project_cost', 'currency',
                      'repo', 'git_link', 'cycle', 'time_zone',
                      'expense', 'billing', 'project_profit', 'week_approval', 'template',
                      'recurring', 'dependency', 'webhook', 'milestone_link', 'calendar'))
    NOT VALID;
-- The calendar belongs to no project, like the time zone.
ALTER TABLE change_log DROP CONSTRAINT change_log_check;
ALTER TABLE change_log ADD CONSTRAINT change_log_check
    CHECK (entity IN ('member', 'rate', 'currency', 'time_zone', 'week_approval', 'calendar')
           OR project_id IS NOT NULL)
    NOT VALID;

ALTER TABLE milestone_links ENABLE ROW LEVEL SECURITY;
ALTER TABLE milestone_links FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON milestone_links
    USING (workspace_id = NULLIF(current_setting('app.workspace_id', true), '')::uuid)
    WITH CHECK (workspace_id = NULLIF(current_setting('app.workspace_id', true), '')::uuid);
ALTER TABLE company_days_off ENABLE ROW LEVEL SECURITY;
ALTER TABLE company_days_off FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON company_days_off
    USING (workspace_id = NULLIF(current_setting('app.workspace_id', true), '')::uuid)
    WITH CHECK (workspace_id = NULLIF(current_setting('app.workspace_id', true), '')::uuid);
