//! Client mutations (ADR 0002): the domain decides who may do what; rows and `change_log` are
//! written in one transaction; a mutation id is applied at most once.
use std::collections::HashSet;

use domain::{
    Action, Actor, DEFAULT_STATES, IssueId, IssueType, LinkedMoves, Priority, ProjectId,
    ProjectRole, Shout, SortKey, Stamp, StatusCategory, Target, UserId, VIEWS_MAX, ViewId,
    Visibility, WorkflowStateId, WorkspaceId, can, can_create_project, label_color, view_name,
};
use protocol::{
    Assignee, Change, IssuePatch, IssueRow, Mutation, Op, ProjectMemberRow, ProjectRow, RejectCode,
    Row, Set, StateRow, ViewRow, encode_row,
};
use sqlx::PgPool;
use uuid::Uuid;

use crate::{
    db::{self, DbError, Tx, ViewRecord},
    limit::LOGGED,
    notices, order,
    sync::Hub,
};

mod approval;
mod chat;
mod comments;
mod cycles;
mod expense;
mod folders;
mod github;
mod import;
mod later;
mod moderation;
mod money;
mod notifications;
mod people;
mod planning;
mod project;
mod schedule;
mod subscription;
mod template;
mod time;
mod webhook;
mod workspace;

pub(crate) use approval::{ApprovalRecord, waiting_minutes};
pub use import::Imported;
pub(crate) use planning::NewAttachment;

/// Most one write may change, as stored: every connected app is sent it whole.
const LOGGED_MAX: usize = 32 * 1024 * 1024;

/// What a mutation produced. A replay carries its original `sync_id` and no changes.
#[derive(Debug)]
pub struct Applied {
    pub sync_id: i64,
    pub changes: Vec<Change>,
    /// Sign-ins it ended, whose open connections must close.
    pub signed_out: Vec<Uuid>,
    /// The caller goes by another name now, which their other workspaces do not know yet.
    pub renamed: bool,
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

/// Applies one client mutation as `user` in `workspace`; `session` is the sign-in it came from,
/// for the audit log. Nobody counts as online.
pub async fn apply(
    pool: &PgPool,
    workspace: WorkspaceId,
    user: UserId,
    session: Option<Uuid>,
    mutation: Mutation,
) -> Result<Applied, MutationError> {
    apply_among(Around::default(), pool, workspace, user, session, mutation).await
}

/// `apply` with whoever `hub` knows to be online.
pub(crate) async fn apply_live(
    hub: &Hub,
    pool: &PgPool,
    workspace: WorkspaceId,
    user: UserId,
    session: Option<Uuid>,
    mutation: Mutation,
) -> Result<Applied, MutationError> {
    let here = match mutation.op {
        Op::PostMessage {
            shout: Some(Shout::Here),
            ..
        } => hub.here(pool, workspace).await?,
        _ => HashSet::new(),
    };
    let reads = matches!(mutation.op, Op::ReadChannel { .. } | Op::UnreadFrom { .. });
    let around = Around {
        here,
        hidden: reads && hub.hides(workspace, user),
    };
    apply_among(around, pool, workspace, user, session, mutation).await
}

/// What a write asks of who is around at that moment.
#[derive(Default)]
struct Around {
    /// Who is here, for a write that tells them.
    here: HashSet<UserId>,
    /// Whether whoever writes appears offline.
    hidden: bool,
}

/// Runs one op inside a transaction that goes on, for a request that does more than that; what it
/// changed.
pub(crate) async fn within(
    tx: Tx,
    workspace: WorkspaceId,
    (user, session): (UserId, Option<Uuid>),
    op: Op,
) -> Result<(Tx, Vec<Change>), MutationError> {
    let mut write = Write::start(tx, workspace, user, session).await?;
    write.run(op).await?;
    Ok((write.tx, write.changes))
}

async fn apply_among(
    around: Around,
    pool: &PgPool,
    workspace: WorkspaceId,
    user: UserId,
    session: Option<Uuid>,
    mutation: Mutation,
) -> Result<Applied, MutationError> {
    let mut tx = db::begin_write(pool, workspace).await?;
    // Under the workspace lock, so a concurrent retry of the same id sees this one's commit.
    let done = sqlx::query!(
        "SELECT user_id, sync_id FROM mutations WHERE id = $1",
        mutation.id
    )
    .fetch_optional(&mut *tx)
    .await?;
    if let Some(done) = done {
        return if done.user_id == user.as_uuid() {
            Ok(Applied {
                sync_id: done.sync_id,
                changes: Vec::new(),
                signed_out: Vec::new(),
                renamed: false,
            })
        } else {
            Err(reject(RejectCode::Conflict))
        };
    }
    let mut write = Write::start(tx, workspace, user, session).await?;
    write.around = around;
    write.run(mutation.op).await?;
    let Write {
        mut tx,
        changes,
        signed_out,
        renamed,
        already,
        ..
    } = write;
    let sync_id = changes
        .last()
        .map(|change| change.sync_id)
        .or(already)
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
    Ok(Applied {
        sync_id,
        changes,
        signed_out,
        renamed,
    })
}

/// Stores an uploaded file as `user`. The client mints the id, so a retry of the same upload is
/// refused as a conflict. One for a channel reaches nobody until its message is sent, so it does
/// not hold up other writers.
pub(crate) async fn attach(
    pool: &PgPool,
    workspace: WorkspaceId,
    user: UserId,
    file: NewAttachment,
) -> Result<Vec<Change>, MutationError> {
    let tx = match file.to {
        protocol::AttachTo::Channel(_) => db::begin_files(pool, workspace).await?,
        _ => db::begin_write(pool, workspace).await?,
    };
    let mut write = Write::start(tx, workspace, user, None).await?;
    write.attach(file).await?;
    let Write { tx, changes, .. } = write;
    tx.commit().await?;
    Ok(changes)
}

/// Imports `issues` of an export into `project` as `user`, in one transaction: either all of them
/// land or none. Rows imported before are kept as they are.
pub async fn import(
    pool: &PgPool,
    workspace: WorkspaceId,
    user: UserId,
    project: ProjectId,
    format: domain::ImportFormat,
    issues: &[domain::ImportedIssue],
) -> Result<Imported, MutationError> {
    let tx = db::begin_write(pool, workspace).await?;
    let mut write = Write::start(tx, workspace, user, None).await?;
    write.quiet = true;
    let done = write.import_rows(project, format, issues).await?;
    let Write { tx, .. } = write;
    tx.commit().await?;
    Ok(done)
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
    session: Option<Uuid>,
    changes: Vec<Change>,
    signed_out: Vec<Uuid>,
    renamed: bool,
    /// How many bytes `changes` take as stored.
    logged: usize,
    /// The change that already made it so, for a write with nothing to do.
    already: Option<i64>,
    /// An import brings old work in: no webhook or notification for each of its tasks.
    quiet: bool,
    around: Around,
}

/// What keeps a workspace civil.
macro_rules! moderation_op {
    () => {
        Op::TimeOut { .. }
            | Op::BanFromChannel { .. }
            | Op::BanFromWorkspace { .. }
            | Op::WipeMessages { .. }
            | Op::SetChannelManager { .. }
            | Op::SetCallPlaces { .. }
    };
}

/// The writes to chat.
macro_rules! chat_op {
    () => {
        Op::CreateChannel { .. }
            | Op::UpdateChannel { .. }
            | Op::OpenDirect { .. }
            | Op::SetChannelMember { .. }
            | Op::ReadChannel { .. }
            | Op::SetChannelNotify { .. }
            | Op::MuteChannel { .. }
            | Op::SetChannelRings { .. }
            | Op::SetRingsFrom { .. }
            | Op::SetChannelWriters { .. }
            | Op::UnreadFrom { .. }
            | Op::PostMessage { .. }
            | Op::EditMessage { .. }
            | Op::DeleteMessage { .. }
            | Op::PinMessage { .. }
            | Op::DecideMessage { .. }
            | Op::SetMessageCard { .. }
            | Op::ReactToMessage { .. }
            | Op::SaveMessage { .. }
    };
}

impl Write {
    /// Writes as `user`, who must be an active member, signed in a way the workspace allows.
    async fn start(
        mut tx: Tx,
        workspace: WorkspaceId,
        user: UserId,
        session: Option<Uuid>,
    ) -> Result<Self, MutationError> {
        if !LOGGED.has(user, 0) {
            tracing::warn!(%workspace, "someone changes more than one may in an hour");
            return Err(reject(RejectCode::Invalid));
        }
        match db::acting(&mut tx, user, session).await? {
            Some((actor, _)) => Ok(Self {
                tx,
                workspace,
                actor,
                session,
                changes: Vec::new(),
                logged: 0,
                signed_out: Vec::new(),
                renamed: false,
                already: None,
                quiet: false,
                around: Around::default(),
            }),
            None => Err(reject(RejectCode::Forbidden)),
        }
    }

    async fn workspace_op(&mut self, op: Op) -> Result<(), MutationError> {
        match op {
            Op::SetTimeZone { name } => self.set_time_zone(&name).await,
            Op::RenameWorkspace { name } => self.rename_workspace(&name).await,
            Op::SetSecurity {
                idle_days,
                providers,
            } => self.set_security(idle_days, providers).await,
            Op::SetEntryRules {
                email_domains,
                session_days,
                second_step,
            } => {
                self.set_entry_rules(&email_domains, session_days, second_step)
                    .await
            }
            Op::SignEverybodyOut => self.sign_everybody_out().await,
            _ => Err(reject(RejectCode::Invalid)),
        }
    }

    async fn run(&mut self, op: Op) -> Result<(), MutationError> {
        match op {
            Op::CreateProject { .. } => self.create_project_op(op).await,
            Op::CreateIssue { .. } => self.create_issue_op(op).await,
            Op::UpdateIssue { .. } | Op::MoveIssue { .. } => self.issue_op(op).await,
            Op::SaveView { .. } | Op::ArchiveView { .. } => self.view_op(op).await,
            Op::InviteMember { .. }
            | Op::SetMemberRole { .. }
            | Op::ArchiveMember { .. }
            | Op::SaveRole { .. }
            | Op::AssignRole { .. }
            | Op::SetLead { .. }
            | Op::Invite { .. }
            | Op::ResendInvitation { .. }
            | Op::CancelInvitation { .. }
            | Op::SetProjectRole { .. }
            | Op::SetProfile { .. }
            | Op::SetWeekHours { .. }
            | Op::SignOutMember { .. }
            | Op::ResetSecondStep { .. } => self.people_op(op).await,
            Op::CreateComment { .. }
            | Op::EditComment { .. }
            | Op::ArchiveComment { .. }
            | Op::React { .. } => self.comment_op(op).await,
            Op::ReadNotifications { ids, read } => self.read_notifications(&ids, read).await,
            Op::CreateLabel { .. }
            | Op::CreateMilestone { .. }
            | Op::SetMilestoneTarget { .. }
            | Op::UpdateMilestone { .. }
            | Op::ArchiveAttachment { .. }
            | Op::RenameAttachment { .. }
            | Op::EraseAttachment { .. }
            | Op::PurgeIssue { .. } => self.planning_op(op).await,
            Op::MoveAttachment { .. }
            | Op::CreateFolder { .. }
            | Op::RenameFolder { .. }
            | Op::MoveFolder { .. }
            | Op::ArchiveFolder { .. }
            | Op::EraseFolder { .. } => self.folder_op(op).await,
            Op::AddDependency { .. } | Op::RemoveDependency { .. } => self.link_op(op).await,
            Op::StartTimer { .. }
            | Op::StopTimer { .. }
            | Op::LogTime { .. }
            | Op::UpdateTimeEntry { .. } => self.time_op(op).await,
            Op::SetRate { .. }
            | Op::ArchiveRate { .. }
            | Op::SetBudget { .. }
            | Op::SetFinanceAccess { .. }
            | Op::SetCurrency { .. }
            | Op::AddExpense { .. }
            | Op::UpdateExpense { .. }
            | Op::SetBilling { .. } => self.money_op(op).await,
            Op::AddSubscription { .. }
            | Op::UpdateSubscription { .. }
            | Op::RenewSubscription { .. } => self.subscription_op(op).await,
            Op::SetProjectDates { .. } | Op::UpdateProject { .. } | Op::ArchiveProject { .. } => {
                self.project_op(op).await
            }
            Op::ConnectRepo { .. }
            | Op::ArchiveRepo { .. }
            | Op::LinkGit { .. }
            | Op::ArchiveGitLink { .. } => self.github_op(op).await,
            Op::CreateCycle { .. }
            | Op::ArchiveCycle { .. }
            | Op::UpdateCycle { .. }
            | Op::CompleteCycle { .. } => self.cycle_op(op).await,
            Op::SetTimeZone { .. }
            | Op::RenameWorkspace { .. }
            | Op::SetSecurity { .. }
            | Op::SetEntryRules { .. }
            | Op::SignEverybodyOut => self.workspace_op(op).await,
            Op::Reschedule { .. }
            | Op::LinkTasks { .. }
            | Op::UnlinkTasks { .. }
            | Op::RestorePlan { .. }
            | Op::LockDates { .. }
            | Op::SetWorkWeek { .. }
            | Op::SetDayOff { .. } => self.schedule_op(op).await,
            Op::SubmitWeek { .. } | Op::WithdrawWeek { .. } | Op::DecideWeek { .. } => {
                self.approval_op(op).await
            }
            Op::CreateTemplate { .. }
            | Op::ArchiveTemplate { .. }
            | Op::CreateIssueFromTemplate { .. }
            | Op::TriageIssue { .. } => self.template_op(op).await,
            Op::CreateRecurring { .. } | Op::ArchiveRecurring { .. } => self.repeat_op(op).await,
            Op::ConnectWebhook { .. } | Op::ArchiveWebhook { .. } => self.webhook_op(op).await,
            chat_op!() => self.chat_op(op).await,
            Op::PostVoice { .. }
            | Op::PostPoll { .. }
            | Op::Vote { .. }
            | Op::ClosePoll { .. }
            | Op::ScheduleMessage { .. }
            | Op::UnscheduleMessage { .. }
            | Op::RemindOfMessage { .. }
            | Op::SortChannels { .. } => self.later_op(op).await,
            moderation_op!() => self.moderation_op(op).await,
            Op::Unknown => Err(reject(RejectCode::Invalid)),
        }
    }

    async fn issue_op(&mut self, op: Op) -> Result<(), MutationError> {
        match op {
            Op::UpdateIssue { id, patch } => self.update_issue(id, patch).await,
            Op::MoveIssue {
                id,
                state,
                sort_key,
            } => self.move_issue(id, state, sort_key).await,
            _ => Err(reject(RejectCode::Invalid)),
        }
    }

    async fn view_op(&mut self, op: Op) -> Result<(), MutationError> {
        match op {
            Op::SaveView {
                id,
                project,
                name,
                filter,
                grouping,
                order,
                layout,
            } => {
                self.save_view(ViewRow {
                    id,
                    project,
                    owner: self.actor.user,
                    name,
                    filter,
                    grouping,
                    order,
                    layout,
                    archived: false,
                })
                .await
            }
            Op::ArchiveView { id, archived } => self.archive_view(id, archived).await,
            _ => Err(reject(RejectCode::Invalid)),
        }
    }

    async fn create_project_op(&mut self, op: Op) -> Result<(), MutationError> {
        let Op::CreateProject {
            id,
            key,
            name,
            color,
            visibility,
            states,
        } = op
        else {
            return Err(reject(RejectCode::Invalid));
        };
        let lead = Some(self.actor.user);
        let project = ProjectRow {
            id,
            key,
            name,
            color,
            lead,
            visibility,
            archived: false,
            start: None,
            target: None,
            health: None,
            linked_moves: LinkedMoves::default(),
        };
        self.create_project(project, &states).await
    }

    async fn create_issue_op(&mut self, op: Op) -> Result<(), MutationError> {
        let Op::CreateIssue {
            id,
            project,
            title,
            description_md,
            state,
            issue_type,
            priority,
            assignee,
            sort_key,
        } = op
        else {
            return Err(reject(RejectCode::Invalid));
        };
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

    /// Lets go of what the log says of some things in a project: a device that was away must not be
    /// sent what they said before. The oldest row stays, as it tells how far back the log goes.
    async fn forget(
        &mut self,
        project: ProjectId,
        entity: &str,
        ids: &[Uuid],
    ) -> Result<(), MutationError> {
        sqlx::query!(
            "DELETE FROM change_log WHERE project_id = $1 AND entity = $2 AND entity_id = ANY($3) \
             AND sync_id > (SELECT min(sync_id) FROM change_log WHERE project_id = $1)",
            project.as_uuid(),
            entity,
            ids
        )
        .execute(&mut *self.tx)
        .await?;
        Ok(())
    }

    async fn log(
        &mut self,
        project: ProjectId,
        row: Row,
        entity: Uuid,
        op: &str,
    ) -> Result<(), MutationError> {
        let bytes = encode_row(&row).map_err(DbError::from)?.len();
        self.logged += bytes;
        if self.logged > LOGGED_MAX {
            return Err(reject(RejectCode::Invalid));
        }
        LOGGED.spend(self.actor.user, i64::try_from(bytes).unwrap_or(i64::MAX));
        let sync_id = db::log_change(
            &mut self.tx,
            self.workspace,
            Some(project),
            Some(self.actor.user),
            &row,
            entity,
            op,
        )
        .await?;
        // A changed issue is an event for the project's webhooks, in this same transaction.
        if let Row::Issue(issue) = &row
            && !self.quiet
        {
            crate::webhooks::queue_issue(&mut self.tx, self.workspace, issue, "issue.changed")
                .await?;
        }
        self.changes.push(Change { sync_id, row });
        Ok(())
    }

    /// The actor as seen inside `project`, which must exist and be open.
    async fn in_project(
        &mut self,
        project: ProjectId,
    ) -> Result<(Actor, Visibility), MutationError> {
        self.in_any_project(project, false).await
    }

    /// As `in_project`; with `archived_too` the project may be archived.
    async fn in_any_project(
        &mut self,
        project: ProjectId,
        archived_too: bool,
    ) -> Result<(Actor, Visibility), MutationError> {
        let found = sqlx::query!(
            r#"SELECT p.visibility, pm.role AS "role?" FROM projects p
               LEFT JOIN project_members pm ON pm.project_id = p.id AND pm.user_id = $2
               WHERE p.id = $1 AND (p.archived_at IS NULL OR $3)"#,
            project.as_uuid(),
            self.actor.user.as_uuid(),
            archived_too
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
        if notices::may_see(&mut self.tx, user, project, visibility).await? {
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
    async fn create_project(
        &mut self,
        project: ProjectRow,
        states: &[WorkflowStateId],
    ) -> Result<(), MutationError> {
        if !can_create_project(&self.actor) {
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
        let lead = Row::ProjectMember(ProjectMemberRow {
            project: project_id,
            user: self.actor.user,
            role: Some(ProjectRole::Lead),
        });
        self.log(project_id, lead, user, "insert").await?;
        let keys = SortKey::spread(DEFAULT_STATES.len())
            .map_err(|_| DbError::Stored("default state keys"))?;
        let ids = if states.len() == DEFAULT_STATES.len() {
            states.to_vec()
        } else {
            let new = |_| WorkflowStateId::from_uuid(Uuid::now_v7());
            DEFAULT_STATES.iter().map(new).collect()
        };
        for ((state, sort_key), state_id) in DEFAULT_STATES.iter().zip(keys).zip(ids) {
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
        let sort_key = self.fit(issue.state, issue.id, issue.sort_key).await?;
        sqlx::query!(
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
               FROM numbered"#,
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
            sort_key.as_str(),
            lifecycle.started == Stamp::SetIfEmpty,
            lifecycle.completed == Stamp::SetIfEmpty,
            lifecycle.canceled == Stamp::SetIfEmpty,
        )
        .execute(&mut *self.tx)
        .await?;
        let row = self.reload(issue.id).await?;
        self.record_activity(None, &row).await?;
        self.log(issue.project, Row::Issue(row), issue.id.as_uuid(), "insert")
            .await
    }

    /// The key for `id` at the end of `state`.
    async fn last(&mut self, state: WorkflowStateId, id: IssueId) -> Result<SortKey, DbError> {
        let changes = &mut self.changes;
        order::last(&mut self.tx, self.workspace, state, id, changes).await
    }

    async fn fit(
        &mut self,
        state: WorkflowStateId,
        id: IssueId,
        sent: SortKey,
    ) -> Result<SortKey, DbError> {
        let column = (self.workspace, state);
        order::fit(&mut self.tx, column, id, sent, &mut self.changes).await
    }

    /// Locks the issue and checks the actor may edit it; returns it as it was.
    async fn editable(&mut self, id: IssueId) -> Result<(IssueRow, Visibility), MutationError> {
        sqlx::query_scalar!(
            "SELECT id FROM issues WHERE id = $1 FOR UPDATE",
            id.as_uuid()
        )
        .fetch_optional(&mut *self.tx)
        .await?
        .ok_or(reject(RejectCode::NotFound))?;
        let issue = self.reload(id).await?;
        let (actor, visibility) = self.in_project(issue.project).await?;
        let target = Target {
            visibility,
            assignee: issue.assignee,
        };
        if !can(&actor, Action::EditIssue, &target) {
            return Err(reject(RejectCode::Forbidden));
        }
        Ok((issue, visibility))
    }

    /// Writes only the patched fields: concurrent edits to other fields both survive.
    async fn update_issue(&mut self, id: IssueId, patch: IssuePatch) -> Result<(), MutationError> {
        if patch == IssuePatch::default() {
            return Err(reject(RejectCode::Invalid));
        }
        let (before, visibility) = self.editable(id).await?;
        let project = before.project;
        if patch.due.is_some() || patch.due_minute.is_some() || patch.start.is_some() {
            let (actor, _) = self.in_project(project).await?;
            if !can(&actor, Action::PlanTimeline, &visibility_only(visibility)) {
                return Err(reject(RejectCode::Forbidden));
            }
        }
        let assignee = match patch.assignee {
            Some(Assignee::User(user)) => {
                self.require_assignable(user, project, visibility).await?;
                Some(Some(user.as_uuid()))
            }
            Some(Assignee::Nobody) => Some(None),
            None => None,
        };
        let plan = self.plan(&before, &patch).await?;
        let color = patch.color;
        if let Some(Set::To(color)) = &color {
            label_color(color).map_err(|_| reject(RejectCode::Invalid))?;
        }
        sqlx::query!(
            r#"UPDATE issues SET
                   title = COALESCE($2, title),
                   description_md = COALESCE($3, description_md),
                   priority = COALESCE($4, priority),
                   type = COALESCE($5, type),
                   assignee_id = CASE WHEN $6 THEN $7 ELSE assignee_id END,
                   archived_at = CASE WHEN $8::boolean IS NULL THEN archived_at
                                      WHEN $8 THEN COALESCE(archived_at, now()) END,
                   parent_id = CASE WHEN $9 THEN $10 ELSE parent_id END,
                   milestone_id = CASE WHEN $11 THEN $12 ELSE milestone_id END,
                   due_date = CASE WHEN $13 THEN DATE '1970-01-01' + $14::integer
                                   ELSE due_date END,
                   due_minute = CASE WHEN $13 AND $14::integer IS NULL THEN NULL
                                     WHEN $23 THEN $24 ELSE due_minute END,
                   estimate_points = CASE WHEN $15 THEN $16 ELSE estimate_points END,
                   cycle_id = CASE WHEN $17 THEN $18 ELSE cycle_id END,
                   start_date = CASE WHEN $19 THEN DATE '1970-01-01' + $20::integer
                                     ELSE start_date END,
                   first_start_date = CASE WHEN ($13 OR $19) AND first_due_date IS NULL
                                           THEN COALESCE(first_start_date, start_date)
                                           ELSE first_start_date END,
                   first_due_date = CASE WHEN ($13 OR $19) AND first_start_date IS NULL
                                         THEN COALESCE(first_due_date, due_date)
                                         ELSE first_due_date END,
                   bar_color = CASE WHEN $21 THEN $22 ELSE bar_color END,
                   release_id = CASE WHEN $25 THEN $26 ELSE release_id END
               WHERE id = $1"#,
            id.as_uuid(),
            patch.title,
            patch.description_md,
            patch.priority.map(|p| i16::from(p.as_u8())),
            patch.issue_type.map(db::issue_type_sql),
            assignee.is_some(),
            assignee.flatten(),
            patch.archived,
            plan.parent.is_some(),
            plan.parent.and_then(Set::into_option),
            plan.milestone.is_some(),
            plan.milestone.and_then(Set::into_option),
            plan.due.is_some(),
            plan.due.and_then(Set::into_option),
            plan.estimate.is_some(),
            plan.estimate.and_then(Set::into_option),
            plan.cycle.is_some(),
            plan.cycle.and_then(Set::into_option),
            plan.start.is_some(),
            plan.start.and_then(Set::into_option),
            color.is_some(),
            color.and_then(Set::into_option),
            plan.due_minute.is_some(),
            plan.due_minute.and_then(Set::into_option),
            plan.release.is_some(),
            plan.release.and_then(Set::into_option),
        )
        .execute(&mut *self.tx)
        .await?;
        if let Some(labels) = &plan.labels {
            self.set_labels(id, project, labels).await?;
        }
        let row = self.reload(id).await?;
        self.record_activity(Some(&before), &row).await?;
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
        let (before, _) = self.editable(id).await?;
        let project = before.project;
        let lifecycle = self.state_category(state, project).await?.lifecycle();
        let sort_key = self.fit(state, id, sort_key).await?;
        sqlx::query!(
            r#"UPDATE issues SET state_id = $2, sort_key = $3,
                   started_at = CASE $4 WHEN 'set' THEN COALESCE(started_at, now())
                                        WHEN 'clear' THEN NULL ELSE started_at END,
                   completed_at = CASE $5 WHEN 'set' THEN COALESCE(completed_at, now())
                                          WHEN 'clear' THEN NULL ELSE completed_at END,
                   canceled_at = CASE $6 WHEN 'set' THEN COALESCE(canceled_at, now())
                                         WHEN 'clear' THEN NULL ELSE canceled_at END
               WHERE id = $1"#,
            id.as_uuid(),
            state.as_uuid(),
            sort_key.as_str(),
            stamp_sql(lifecycle.started),
            stamp_sql(lifecycle.completed),
            stamp_sql(lifecycle.canceled),
        )
        .execute(&mut *self.tx)
        .await?;
        let row = self.reload(id).await?;
        self.record_activity(Some(&before), &row).await?;
        self.log(project, Row::Issue(row), id.as_uuid(), "update")
            .await
    }

    /// The actor's view `id`, locked: its project and whether it is archived. Another member's
    /// view is Forbidden; a view in a project the actor no longer sees is `NotFound`.
    async fn own_view(&mut self, id: ViewId) -> Result<Option<(ProjectId, bool)>, MutationError> {
        let Some(found) = sqlx::query!(
            r#"SELECT owner_id, project_id, archived_at IS NOT NULL AS "archived!"
               FROM saved_views WHERE id = $1 FOR UPDATE"#,
            id.as_uuid()
        )
        .fetch_optional(&mut *self.tx)
        .await?
        else {
            return Ok(None);
        };
        if found.owner_id != self.actor.user.as_uuid() {
            return Err(reject(RejectCode::Forbidden));
        }
        let project = ProjectId::from_uuid(found.project_id);
        self.in_project(project).await?;
        Ok(Some((project, found.archived)))
    }

    /// Refuses one more live view when the owner already keeps `VIEWS_MAX` in `project`.
    async fn room_for_view(&mut self, project: ProjectId) -> Result<(), MutationError> {
        let live = sqlx::query_scalar!(
            r#"SELECT count(*) AS "live!" FROM saved_views
               WHERE owner_id = $1 AND project_id = $2 AND archived_at IS NULL"#,
            self.actor.user.as_uuid(),
            project.as_uuid()
        )
        .fetch_one(&mut *self.tx)
        .await?;
        if live >= i64::from(VIEWS_MAX) {
            return Err(reject(RejectCode::Invalid));
        }
        Ok(())
    }

    /// Creates the actor's view, or replaces all of it (the last save wins).
    async fn save_view(&mut self, view: ViewRow) -> Result<(), MutationError> {
        let name = view_name(&view.name).map_err(|_| reject(RejectCode::Invalid))?;
        view.filter
            .validate()
            .map_err(|_| reject(RejectCode::Invalid))?;
        let op = match self.own_view(view.id).await? {
            Some((project, _)) if project != view.project => {
                return Err(reject(RejectCode::Invalid));
            }
            // A deleted view comes back only through its Undo, which re-checks the limit.
            Some((_, true)) => return Err(reject(RejectCode::NotFound)),
            Some((_, false)) => "update",
            None => {
                self.in_project(view.project).await?;
                self.room_for_view(view.project).await?;
                "insert"
            }
        };
        let record = sqlx::query_as!(
            ViewRecord,
            r#"INSERT INTO saved_views (id, workspace_id, project_id, owner_id, name, filter,
                   grouping, ordering, layout)
               VALUES ($1, $2, $3, $4, $5, $6::text::jsonb, $7, $8, $9)
               ON CONFLICT (id) DO UPDATE SET name = EXCLUDED.name, filter = EXCLUDED.filter,
                   grouping = EXCLUDED.grouping, ordering = EXCLUDED.ordering,
                   layout = EXCLUDED.layout, updated_at = now()
               WHERE saved_views.owner_id = EXCLUDED.owner_id
               RETURNING id, project_id, owner_id, name, filter::text AS "filter!", grouping,
                   ordering, layout, archived_at IS NOT NULL AS "archived!""#,
            view.id.as_uuid(),
            self.workspace.as_uuid(),
            view.project.as_uuid(),
            self.actor.user.as_uuid(),
            name,
            db::filter_sql(&view.filter)?,
            db::grouping_sql(view.grouping),
            db::order_sql(view.order),
            db::layout_sql(view.layout),
        )
        .fetch_optional(&mut *self.tx)
        .await?
        .ok_or(reject(RejectCode::Forbidden))?;
        let row = ViewRow::try_from(record)?;
        self.log(view.project, Row::View(row), view.id.as_uuid(), op)
            .await
    }

    /// Deleting a view archives it; `archived: false` is its Undo.
    async fn archive_view(&mut self, id: ViewId, archived: bool) -> Result<(), MutationError> {
        let (project, was_archived) = self
            .own_view(id)
            .await?
            .ok_or(reject(RejectCode::NotFound))?;
        if was_archived && !archived {
            self.room_for_view(project).await?;
        }
        let record = sqlx::query_as!(
            ViewRecord,
            r#"UPDATE saved_views SET updated_at = now(),
                   archived_at = CASE WHEN $2 THEN COALESCE(archived_at, now()) END
               WHERE id = $1
               RETURNING id, project_id, owner_id, name, filter::text AS "filter!", grouping,
                   ordering, layout, archived_at IS NOT NULL AS "archived!""#,
            id.as_uuid(),
            archived,
        )
        .fetch_one(&mut *self.tx)
        .await?;
        let row = ViewRow::try_from(record)?;
        self.log(project, Row::View(row), id.as_uuid(), "update")
            .await
    }
}

pub(crate) const fn stamp_sql(stamp: Stamp) -> &'static str {
    match stamp {
        Stamp::Keep => "keep",
        Stamp::SetIfEmpty => "set",
        Stamp::Clear => "clear",
    }
}

pub(crate) const fn visibility_only(visibility: Visibility) -> Target {
    Target {
        visibility,
        assignee: None,
    }
}
