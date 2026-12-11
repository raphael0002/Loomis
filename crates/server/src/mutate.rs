//! Client mutations (ADR 0002): the domain decides who may do what; rows and `change_log` are
//! written in one transaction; a mutation id is applied at most once.
use domain::{
    Action, Actor, DEFAULT_STATES, IssueId, IssueType, MembershipStatus, Priority, ProjectId,
    SortKey, Stamp, StatusCategory, Target, UserId, Visibility, WorkflowStateId, WorkspaceId, can,
    can_create_project,
};
use protocol::{
    Assignee, Change, IssuePatch, IssueRow, Mutation, Op, ProjectRow, RejectCode, Row, StateRow,
};
use sqlx::PgPool;
use uuid::Uuid;

use crate::db::{self, DbError, IssueRecord, Tx};

/// What a mutation produced. A replay carries its original `sync_id` and no changes.
#[derive(Debug)]
pub struct Applied {
    pub sync_id: i64,
    pub changes: Vec<Change>,
}

#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum MutationError {
    /// The client's fault; nothing was written.
    #[error("rejected: {0:?}")]
    Rejected(RejectCode),
    #[error(transparent)]
    Db(DbError),
}

impl From<DbError> for MutationError {
    fn from(error: DbError) -> Self {
        match error {
            DbError::Conflict => Self::Rejected(RejectCode::Conflict),
            DbError::InvalidReference | DbError::Invalid => Self::Rejected(RejectCode::Invalid),
            other => Self::Db(other),
        }
    }
}

impl From<sqlx::Error> for MutationError {
    fn from(error: sqlx::Error) -> Self {
        DbError::from(error).into()
    }
}

const fn reject(code: RejectCode) -> MutationError {
    MutationError::Rejected(code)
}

/// Applies one client mutation as `user` in `workspace`.
pub async fn apply(
    pool: &PgPool,
    workspace: WorkspaceId,
    user: UserId,
    mutation: Mutation,
) -> Result<Applied, MutationError> {
    let mut tx = db::begin_write(pool, workspace).await?;
    // Under the workspace lock, so a concurrent retry of the same id sees this one's commit.
    let found = sqlx::query!(
        r#"SELECT done.user_id AS "done_by?", done.sync_id AS "done_at?", m.role AS "role?",
               m.can_view_financials AS "finance?", m.status AS "status?"
           FROM (SELECT 1) AS one
           LEFT JOIN mutations done ON done.id = $1
           LEFT JOIN memberships m ON m.user_id = $2"#,
        mutation.id,
        user.as_uuid()
    )
    .fetch_one(&mut *tx)
    .await?;
    if let (Some(done_by), Some(sync_id)) = (found.done_by, found.done_at) {
        return if done_by == user.as_uuid() {
            Ok(Applied {
                sync_id,
                changes: Vec::new(),
            })
        } else {
            Err(reject(RejectCode::Conflict))
        };
    }
    // Only active members write.
    let (Some(role), Some(finance), Some(status)) = (found.role, found.finance, found.status)
    else {
        return Err(reject(RejectCode::Forbidden));
    };
    let status = db::membership_status(&status)?;
    if status != MembershipStatus::Active {
        return Err(reject(RejectCode::Forbidden));
    }
    let actor = Actor {
        user,
        workspace_role: db::workspace_role(&role)?,
        project_role: None,
        can_view_financials: finance,
        status,
    };
    let mut write = Write {
        tx,
        workspace,
        actor,
        changes: Vec::new(),
    };
    write.run(mutation.op).await?;
    let Write {
        mut tx, changes, ..
    } = write;
    let sync_id = changes
        .last()
        .map(|change| change.sync_id)
        .ok_or(DbError::Stored("empty mutation"))?;
    sqlx::query!(
        "INSERT INTO mutations (id, workspace_id, user_id, sync_id) VALUES ($1, $2, $3, $4)",
        mutation.id,
        workspace.as_uuid(),
        user.as_uuid(),
        sync_id
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Applied { sync_id, changes })
}

struct NewIssue {
    id: IssueId,
    project: ProjectId,
    title: String,
    description_md: String,
    state: WorkflowStateId,
    issue_type: IssueType,
    priority: Priority,
    assignee: Option<UserId>,
    sort_key: SortKey,
}

struct Write {
    tx: Tx,
    workspace: WorkspaceId,
    actor: Actor,
    changes: Vec<Change>,
}

impl Write {
    async fn run(&mut self, op: Op) -> Result<(), MutationError> {
        match op {
            Op::CreateProject {
                id,
                key,
                name,
                color,
                visibility,
            } => {
                self.create_project(ProjectRow {
                    id,
                    key,
                    name,
                    color,
                    lead: Some(self.actor.user),
                    visibility,
                    archived: false,
                })
                .await
            }
            Op::CreateIssue {
                id,
                project,
                title,
                description_md,
                state,
                issue_type,
                priority,
                assignee,
                sort_key,
            } => {
                self.create_issue(NewIssue {
                    id,
                    project,
                    title,
                    description_md,
                    state,
                    issue_type,
                    priority,
                    assignee,
                    sort_key,
                })
                .await
            }
            Op::UpdateIssue { id, patch } => self.update_issue(id, patch).await,
            Op::MoveIssue {
                id,
                state,
                sort_key,
            } => self.move_issue(id, state, sort_key).await,
            Op::Unknown => Err(reject(RejectCode::Invalid)),
        }
    }

    async fn log(
        &mut self,
        project: ProjectId,
        row: Row,
        entity: Uuid,
        op: &str,
    ) -> Result<(), MutationError> {
        let sync_id = db::log_change(
            &mut self.tx,
            self.workspace,
            Some(project),
            self.actor.user,
            &row,
            entity,
            op,
        )
        .await?;
        self.changes.push(Change { sync_id, row });
        Ok(())
    }

    /// The actor as seen inside `project`, which must exist and be open.
    async fn in_project(
        &mut self,
        project: ProjectId,
    ) -> Result<(Actor, Visibility), MutationError> {
        let found = sqlx::query!(
            r#"SELECT p.visibility, pm.role AS "role?" FROM projects p
               LEFT JOIN project_members pm ON pm.project_id = p.id AND pm.user_id = $2
               WHERE p.id = $1 AND p.archived_at IS NULL"#,
            project.as_uuid(),
            self.actor.user.as_uuid()
        )
        .fetch_optional(&mut *self.tx)
        .await?
        .ok_or(reject(RejectCode::NotFound))?;
        let actor = Actor {
            project_role: found.role.as_deref().map(db::project_role).transpose()?,
            ..self.actor
        };
        let visibility = db::visibility(&found.visibility)?;
        // A project the actor may not see does not exist for them: no probing private ids.
        if !can(&actor, Action::ViewProject, &visibility_only(visibility)) {
            return Err(reject(RejectCode::NotFound));
        }
        Ok((actor, visibility))
    }

    /// An assignee must be an active member who can see the issue's project.
    async fn require_assignable(
        &mut self,
        user: UserId,
        project: ProjectId,
        visibility: Visibility,
    ) -> Result<(), MutationError> {
        let member = sqlx::query!(
            r#"SELECT m.role, m.can_view_financials, m.status, pm.role AS "project_role?"
               FROM memberships m
               LEFT JOIN project_members pm ON pm.project_id = $2 AND pm.user_id = m.user_id
               WHERE m.user_id = $1"#,
            user.as_uuid(),
            project.as_uuid()
        )
        .fetch_optional(&mut *self.tx)
        .await?
        .ok_or(reject(RejectCode::Invalid))?;
        let assignee = Actor {
            user,
            workspace_role: db::workspace_role(&member.role)?,
            project_role: member
                .project_role
                .as_deref()
                .map(db::project_role)
                .transpose()?,
            can_view_financials: member.can_view_financials,
            status: db::membership_status(&member.status)?,
        };
        if can(&assignee, Action::ViewProject, &visibility_only(visibility)) {
            Ok(())
        } else {
            Err(reject(RejectCode::Invalid))
        }
    }

    /// Category of an open state in `project`.
    async fn state_category(
        &mut self,
        state: WorkflowStateId,
        project: ProjectId,
    ) -> Result<StatusCategory, MutationError> {
        let category = sqlx::query_scalar!(
            "SELECT category FROM workflow_states \
             WHERE id = $1 AND project_id = $2 AND archived_at IS NULL",
            state.as_uuid(),
            project.as_uuid()
        )
        .fetch_optional(&mut *self.tx)
        .await?
        .ok_or(reject(RejectCode::NotFound))?;
        Ok(db::category(&category)?)
    }

    /// The creator leads the new project, which starts with the default workflow.
    async fn create_project(&mut self, project: ProjectRow) -> Result<(), MutationError> {
        let members_may_create = sqlx::query_scalar!(
            // Unset or not a JSON boolean = unset; the domain holds the default.
            r#"SELECT CASE jsonb_typeof(settings->'members_can_create_projects')
                      WHEN 'boolean' THEN (settings->>'members_can_create_projects')::boolean
                   END AS "open?"
               FROM workspaces WHERE id = $1"#,
            self.workspace.as_uuid()
        )
        .fetch_one(&mut *self.tx)
        .await?;
        if !can_create_project(&self.actor, members_may_create) {
            return Err(reject(RejectCode::Forbidden));
        }
        let (id, user) = (project.id.as_uuid(), self.actor.user.as_uuid());
        sqlx::query!(
            "INSERT INTO projects (id, workspace_id, key, name, color, lead_id, visibility) \
             VALUES ($1, $2, $3, $4, $5, $6, $7)",
            id,
            self.workspace.as_uuid(),
            project.key,
            project.name,
            project.color,
            user,
            db::visibility_sql(project.visibility)
        )
        .execute(&mut *self.tx)
        .await?;
        sqlx::query!(
            "INSERT INTO project_members (project_id, workspace_id, user_id, role) \
             VALUES ($1, $2, $3, 'lead')",
            id,
            self.workspace.as_uuid(),
            user
        )
        .execute(&mut *self.tx)
        .await?;
        let project_id = project.id;
        self.log(project_id, Row::Project(project), id, "insert")
            .await?;
        let keys = SortKey::spread(DEFAULT_STATES.len())
            .map_err(|_| DbError::Stored("default state keys"))?;
        for (state, sort_key) in DEFAULT_STATES.iter().zip(keys) {
            let state_id = WorkflowStateId::from_uuid(Uuid::now_v7());
            sqlx::query!(
                "INSERT INTO workflow_states (id, workspace_id, project_id, name, category, sort_key) \
                 VALUES ($1, $2, $3, $4, $5, $6)",
                state_id.as_uuid(),
                self.workspace.as_uuid(),
                id,
                state.name,
                db::category_sql(state.category),
                sort_key.as_str()
            )
            .execute(&mut *self.tx)
            .await?;
            let row = Row::State(StateRow {
                id: state_id,
                project: project_id,
                name: state.name.into(),
                category: state.category,
                sort_key,
            });
            self.log(project_id, row, state_id.as_uuid(), "insert")
                .await?;
        }
        Ok(())
    }

    /// Inserts an issue with the project's next number, stamped for its starting category.
    async fn create_issue(&mut self, issue: NewIssue) -> Result<(), MutationError> {
        let (actor, visibility) = self.in_project(issue.project).await?;
        let target = Target {
            visibility,
            assignee: None,
        };
        if !can(&actor, Action::CreateIssue, &target) {
            return Err(reject(RejectCode::Forbidden));
        }
        if let Some(assignee) = issue.assignee {
            self.require_assignable(assignee, issue.project, visibility)
                .await?;
        }
        let lifecycle = self
            .state_category(issue.state, issue.project)
            .await?
            .lifecycle();
        let record = sqlx::query_as!(
            IssueRecord,
            r#"WITH numbered AS (
                   UPDATE projects SET issue_counter = issue_counter + 1
                   WHERE id = $2 RETURNING issue_counter
               )
               INSERT INTO issues (id, workspace_id, project_id, number, title, description_md,
                   state_id, type, priority, assignee_id, creator_id, sort_key,
                   started_at, completed_at, canceled_at)
               SELECT $1, $3, $2, issue_counter, $4, $5, $6, $7, $8, $9, $10, $11,
                   CASE WHEN $12 THEN now() END, CASE WHEN $13 THEN now() END,
                   CASE WHEN $14 THEN now() END
               FROM numbered
               RETURNING id, project_id, number, title, description_md, state_id,
                   type AS issue_type, priority, assignee_id, sort_key,
                   archived_at IS NOT NULL AS "archived!""#,
            issue.id.as_uuid(),
            issue.project.as_uuid(),
            self.workspace.as_uuid(),
            issue.title,
            issue.description_md,
            issue.state.as_uuid(),
            db::issue_type_sql(issue.issue_type),
            i16::from(issue.priority.as_u8()),
            issue.assignee.map(UserId::as_uuid),
            actor.user.as_uuid(),
            issue.sort_key.as_str(),
            lifecycle.started == Stamp::SetIfEmpty,
            lifecycle.completed == Stamp::SetIfEmpty,
            lifecycle.canceled == Stamp::SetIfEmpty,
        )
        .fetch_one(&mut *self.tx)
        .await?;
        let row = IssueRow::try_from(record)?;
        self.log(issue.project, Row::Issue(row), issue.id.as_uuid(), "insert")
            .await
    }

    /// Locks the issue and checks the actor may edit it; returns its project.
    async fn editable(&mut self, id: IssueId) -> Result<(ProjectId, Visibility), MutationError> {
        let issue = sqlx::query!(
            "SELECT project_id, assignee_id FROM issues WHERE id = $1 FOR UPDATE",
            id.as_uuid()
        )
        .fetch_optional(&mut *self.tx)
        .await?
        .ok_or(reject(RejectCode::NotFound))?;
        let project = ProjectId::from_uuid(issue.project_id);
        let (actor, visibility) = self.in_project(project).await?;
        let target = Target {
            visibility,
            assignee: issue.assignee_id.map(UserId::from_uuid),
        };
        if !can(&actor, Action::EditIssue, &target) {
            return Err(reject(RejectCode::Forbidden));
        }
        Ok((project, visibility))
    }

    /// Writes only the patched fields: concurrent edits to other fields both survive.
    async fn update_issue(&mut self, id: IssueId, patch: IssuePatch) -> Result<(), MutationError> {
        if patch == IssuePatch::default() {
            return Err(reject(RejectCode::Invalid));
        }
        let (project, visibility) = self.editable(id).await?;
        let assignee = match patch.assignee {
            Some(Assignee::User(user)) => {
                self.require_assignable(user, project, visibility).await?;
                Some(Some(user.as_uuid()))
            }
            Some(Assignee::Nobody) => Some(None),
            None => None,
        };
        let record = sqlx::query_as!(
            IssueRecord,
            r#"UPDATE issues SET
                   title = COALESCE($2, title),
                   description_md = COALESCE($3, description_md),
                   priority = COALESCE($4, priority),
                   type = COALESCE($5, type),
                   assignee_id = CASE WHEN $6 THEN $7 ELSE assignee_id END,
                   archived_at = CASE WHEN $8::boolean IS NULL THEN archived_at
                                      WHEN $8 THEN COALESCE(archived_at, now()) END
               WHERE id = $1
               RETURNING id, project_id, number, title, description_md, state_id,
                   type AS issue_type, priority, assignee_id, sort_key,
                   archived_at IS NOT NULL AS "archived!""#,
            id.as_uuid(),
            patch.title,
            patch.description_md,
            patch.priority.map(|p| i16::from(p.as_u8())),
            patch.issue_type.map(db::issue_type_sql),
            assignee.is_some(),
            assignee.flatten(),
            patch.archived,
        )
        .fetch_one(&mut *self.tx)
        .await?;
        let row = IssueRow::try_from(record)?;
        self.log(project, Row::Issue(row), id.as_uuid(), "update")
            .await
    }

    /// Moves the issue to `state` (same project) and applies the category's lifecycle stamps.
    async fn move_issue(
        &mut self,
        id: IssueId,
        state: WorkflowStateId,
        sort_key: SortKey,
    ) -> Result<(), MutationError> {
        let (project, _) = self.editable(id).await?;
        let lifecycle = self.state_category(state, project).await?.lifecycle();
        let record = sqlx::query_as!(
            IssueRecord,
            r#"UPDATE issues SET state_id = $2, sort_key = $3,
                   started_at = CASE $4 WHEN 'set' THEN COALESCE(started_at, now())
                                        WHEN 'clear' THEN NULL ELSE started_at END,
                   completed_at = CASE $5 WHEN 'set' THEN COALESCE(completed_at, now())
                                          WHEN 'clear' THEN NULL ELSE completed_at END,
                   canceled_at = CASE $6 WHEN 'set' THEN COALESCE(canceled_at, now())
                                         WHEN 'clear' THEN NULL ELSE canceled_at END
               WHERE id = $1
               RETURNING id, project_id, number, title, description_md, state_id,
                   type AS issue_type, priority, assignee_id, sort_key,
                   archived_at IS NOT NULL AS "archived!""#,
            id.as_uuid(),
            state.as_uuid(),
            sort_key.as_str(),
            stamp_sql(lifecycle.started),
            stamp_sql(lifecycle.completed),
            stamp_sql(lifecycle.canceled),
        )
        .fetch_one(&mut *self.tx)
        .await?;
        let row = IssueRow::try_from(record)?;
        self.log(project, Row::Issue(row), id.as_uuid(), "update")
            .await
    }
}

const fn stamp_sql(stamp: Stamp) -> &'static str {
    match stamp {
        Stamp::Keep => "keep",
        Stamp::SetIfEmpty => "set",
        Stamp::Clear => "clear",
    }
}

const fn visibility_only(visibility: Visibility) -> Target {
    Target {
        visibility,
        assignee: None,
    }
}
