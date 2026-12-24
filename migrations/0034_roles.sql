-- Roles with a level for each permission, who leads whom, single-use invitations and the audit
-- log. Nothing existing is rewritten: a member without a role of their own keeps the built-in one
-- their `role` names.
CREATE TABLE roles (
    id uuid PRIMARY KEY,
    workspace_id uuid NOT NULL REFERENCES workspaces (id),
    kind text NOT NULL CHECK (kind IN ('owner', 'admin', 'team_lead', 'member', 'guest', 'custom',
                                       'custom_guest')),
    name text NOT NULL CHECK (char_length(name) BETWEEN 1 AND 40),
    description text NOT NULL DEFAULT '' CHECK (char_length(description) <= 160),
    -- {"SeeTime": "Own", ...}: domain::Rights.
    levels jsonb NOT NULL CHECK (jsonb_typeof(levels) = 'object'),
    created_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (id, workspace_id)
);
CREATE UNIQUE INDEX roles_built_in ON roles (workspace_id, kind)
    WHERE kind NOT IN ('custom', 'custom_guest');
CREATE UNIQUE INDEX roles_name ON roles (workspace_id, lower(name));

-- Every workspace starts with the five built-in roles; domain::RoleKind::rights is the same table.
CREATE FUNCTION seed_roles() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    INSERT INTO roles (id, workspace_id, kind, name, description, levels) VALUES
        (gen_random_uuid(), NEW.id, 'owner', 'Owner',
         'Full control, including billing and deleting the workspace.',
         '{"SeeProjects": "All", "EditTasks": "All", "PlanTimeline": "All",
           "CreateProjects": "All", "SeeTime": "All", "ApproveTime": "All", "SeePeople": "All",
           "SeeBudgets": "All", "SeeRates": "All", "ManageBilling": "All", "PostPublicly": "All",
           "CreateChannels": "All", "ManageMembers": "All", "ManageRoles": "All",
           "ReadAudit": "All"}'),
        (gen_random_uuid(), NEW.id, 'admin', 'Admin',
         'Runs the workspace. Cannot change billing or remove the owner.',
         '{"SeeProjects": "All", "EditTasks": "All", "PlanTimeline": "All",
           "CreateProjects": "All", "SeeTime": "All", "ApproveTime": "All", "SeePeople": "All",
           "SeeBudgets": "All", "SeeRates": "All", "PostPublicly": "All", "CreateChannels": "All",
           "ManageMembers": "All", "ManageRoles": "All", "ReadAudit": "All"}'),
        (gen_random_uuid(), NEW.id, 'team_lead', 'Team lead',
         'Plans work and sees hours for their own team.',
         '{"SeeProjects": "Team", "EditTasks": "Team", "PlanTimeline": "All",
           "CreateProjects": "All", "SeeTime": "Team", "ApproveTime": "Team", "SeePeople": "Team",
           "PostPublicly": "All", "CreateChannels": "All"}'),
        (gen_random_uuid(), NEW.id, 'member', 'Member',
         'Works in the projects they belong to.',
         '{"SeeProjects": "Team", "EditTasks": "Team", "PlanTimeline": "All", "SeeTime": "Own",
           "SeePeople": "Own", "PostPublicly": "All", "CreateChannels": "All"}'),
        (gen_random_uuid(), NEW.id, 'guest', 'Guest',
         'For clients. Sees only the projects you choose, and never money.',
         '{"SeeProjects": "Team", "EditTasks": "Own"}');
    RETURN NULL;
END;
$$;
CREATE TRIGGER workspaces_seed_roles AFTER INSERT ON workspaces
    FOR EACH ROW EXECUTE FUNCTION seed_roles();

-- The existing workspaces get theirs through the same function.
ALTER TABLE workspaces NO FORCE ROW LEVEL SECURITY;
CREATE TEMPORARY TABLE seeding (id uuid) ON COMMIT DROP;
CREATE TRIGGER seeding_roles AFTER INSERT ON seeding
    FOR EACH ROW EXECUTE FUNCTION seed_roles();
INSERT INTO seeding SELECT id FROM workspaces;
ALTER TABLE workspaces FORCE ROW LEVEL SECURITY;

ALTER TABLE roles ENABLE ROW LEVEL SECURITY;
ALTER TABLE roles FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON roles
    USING (workspace_id = NULLIF(current_setting('app.workspace_id', true), '')::uuid)
    WITH CHECK (workspace_id = NULLIF(current_setting('app.workspace_id', true), '')::uuid);

ALTER TABLE memberships
    -- Team lead or a custom role; `role` then holds what older apps take it for.
    ADD COLUMN role_id uuid,
    -- Whose team they are in.
    ADD COLUMN lead_id uuid CHECK (lead_id <> user_id),
    ADD FOREIGN KEY (role_id, workspace_id) REFERENCES roles (id, workspace_id),
    ADD FOREIGN KEY (workspace_id, lead_id) REFERENCES memberships (workspace_id, user_id);
CREATE INDEX memberships_lead ON memberships (workspace_id, lead_id) WHERE lead_id IS NOT NULL;

CREATE TABLE invitations (
    id uuid PRIMARY KEY,
    workspace_id uuid NOT NULL REFERENCES workspaces (id),
    email text NOT NULL CHECK (email = lower(email) AND length(email) BETWEEN 3 AND 254),
    role_id uuid NOT NULL,
    projects uuid[] NOT NULL DEFAULT '{}',
    -- Empty when they asked for it themself through the invite link.
    invited_by uuid,
    token_hash bytea NOT NULL UNIQUE CHECK (length(token_hash) = 32),
    created_at timestamptz NOT NULL DEFAULT now(),
    expires_at timestamptz NOT NULL,
    used_at timestamptz,
    cancelled_at timestamptz,
    CHECK (used_at IS NULL OR cancelled_at IS NULL),
    FOREIGN KEY (role_id, workspace_id) REFERENCES roles (id, workspace_id),
    FOREIGN KEY (workspace_id, invited_by) REFERENCES memberships (workspace_id, user_id)
);
CREATE UNIQUE INDEX invitations_waiting ON invitations (workspace_id, email)
    WHERE used_at IS NULL AND cancelled_at IS NULL;
CREATE INDEX invitations_email ON invitations (email)
    WHERE used_at IS NULL AND cancelled_at IS NULL;
ALTER TABLE invitations ENABLE ROW LEVEL SECURITY;
ALTER TABLE invitations FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON invitations
    USING (workspace_id = NULLIF(current_setting('app.workspace_id', true), '')::uuid)
    WITH CHECK (workspace_id = NULLIF(current_setting('app.workspace_id', true), '')::uuid);
-- Signing in and opening a link come before any workspace is known.
CREATE POLICY invitee ON invitations FOR SELECT
    USING (email = NULLIF(current_setting('app.email', true), ''));
CREATE POLICY link ON invitations FOR SELECT
    USING (token_hash = decode(NULLIF(current_setting('app.invite_hash', true), ''), 'hex'));

-- The page where people with a company address ask for an invitation; a new code replaces it.
ALTER TABLE workspaces
    ADD COLUMN invite_code text UNIQUE CHECK (length(invite_code) BETWEEN 20 AND 64);
CREATE POLICY invite_code ON workspaces FOR SELECT
    USING (invite_code = NULLIF(current_setting('app.invite_code', true), ''));

CREATE TABLE audit_log (
    id uuid PRIMARY KEY,
    workspace_id uuid NOT NULL REFERENCES workspaces (id),
    at timestamptz NOT NULL DEFAULT now(),
    actor_id uuid,
    kind text NOT NULL CHECK (kind IN ('role', 'member', 'security', 'private', 'sign_in')),
    what text NOT NULL CHECK (char_length(what) BETWEEN 1 AND 400),
    device text NOT NULL DEFAULT '' CHECK (char_length(device) <= 100),
    FOREIGN KEY (workspace_id, actor_id) REFERENCES memberships (workspace_id, user_id)
);
CREATE INDEX audit_log_newest ON audit_log (workspace_id, at DESC, id DESC);
-- Rows can only be added; the nightly job may drop those older than the two years they are kept.
CREATE FUNCTION audit_log_keep() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF TG_OP = 'DELETE' THEN
        IF OLD.at < now() - interval '2 years' THEN
            RETURN OLD;
        END IF;
    END IF;
    RAISE EXCEPTION 'audit_log is append-only';
END;
$$;
CREATE TRIGGER audit_log_keep BEFORE UPDATE OR DELETE ON audit_log
    FOR EACH ROW EXECUTE FUNCTION audit_log_keep();
CREATE TRIGGER audit_log_keep_all BEFORE TRUNCATE ON audit_log
    FOR EACH STATEMENT EXECUTE FUNCTION audit_log_keep();
ALTER TABLE audit_log ENABLE ROW LEVEL SECURITY;
ALTER TABLE audit_log FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON audit_log
    USING (workspace_id = NULLIF(current_setting('app.workspace_id', true), '')::uuid)
    WITH CHECK (workspace_id = NULLIF(current_setting('app.workspace_id', true), '')::uuid);

ALTER TABLE change_log DROP CONSTRAINT change_log_entity_check;
ALTER TABLE change_log ADD CONSTRAINT change_log_entity_check
    CHECK (entity IN ('project', 'workflow_state', 'issue', 'member', 'view', 'project_member',
                      'comment', 'reaction', 'notification', 'label', 'milestone', 'attachment',
                      'purge', 'time_entry', 'rate', 'budget', 'project_cost', 'currency',
                      'repo', 'git_link', 'cycle', 'time_zone',
                      'expense', 'billing', 'project_profit', 'week_approval', 'template',
                      'recurring', 'dependency', 'webhook', 'milestone_link', 'calendar',
                      'role', 'invitation'))
    NOT VALID;
-- Roles and invitations belong to no project, like the members they are for.
ALTER TABLE change_log DROP CONSTRAINT change_log_check;
ALTER TABLE change_log ADD CONSTRAINT change_log_check
    CHECK (entity IN ('member', 'rate', 'currency', 'time_zone', 'week_approval', 'calendar',
                      'role', 'invitation')
           OR project_id IS NOT NULL)
    NOT VALID;
