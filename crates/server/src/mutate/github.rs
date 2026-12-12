//! Connecting GitHub repos to projects (P1-M22). The secret is stored once and never streamed.
use domain::{Action, ProjectId, RepoId, can, repo_name, valid_secret};
use protocol::{Op, RejectCode, RepoRow, Row};

use super::{MutationError, Write, reject, visibility_only};

impl Write {
    pub(super) async fn github_op(&mut self, op: Op) -> Result<(), MutationError> {
        match op {
            Op::ConnectRepo {
                id,
                project,
                full_name,
                secret,
            } => {
                self.connect_repo(id, project, &full_name, secret.expose())
                    .await
            }
            Op::ArchiveRepo { id, archived } => self.archive_repo(id, archived).await,
            _ => Err(reject(RejectCode::Invalid)),
        }
    }

    /// Project managers connect a repo; the same repo twice in one project is a conflict.
    async fn connect_repo(
        &mut self,
        id: RepoId,
        project: ProjectId,
        full_name: &str,
        secret: &str,
    ) -> Result<(), MutationError> {
        let full_name = repo_name(full_name).ok_or(reject(RejectCode::Invalid))?;
        if !valid_secret(secret) {
            return Err(reject(RejectCode::Invalid));
        }
        let (actor, visibility) = self.in_project(project).await?;
        if !can(&actor, Action::ManageProject, &visibility_only(visibility)) {
            return Err(reject(RejectCode::Forbidden));
        }
        sqlx::query!(
            "INSERT INTO github_repos (id, workspace_id, project_id, full_name, secret, created_by) \
             VALUES ($1, $2, $3, $4, $5, $6)",
            id.as_uuid(),
            self.workspace.as_uuid(),
            project.as_uuid(),
            full_name,
            secret,
            self.actor.user.as_uuid()
        )
        .execute(&mut *self.tx)
        .await?;
        let row = Row::Repo(RepoRow {
            id,
            project,
            full_name: full_name.to_owned(),
            archived: false,
        });
        self.log(project, row, id.as_uuid(), "insert").await
    }

    /// Disconnecting stops its deliveries at once; links already made stay on their issues.
    async fn archive_repo(&mut self, id: RepoId, archived: bool) -> Result<(), MutationError> {
        // github_repos has no row-level security, so the workspace is named here.
        let found = sqlx::query!(
            "SELECT project_id, full_name FROM github_repos \
             WHERE id = $1 AND workspace_id = $2 FOR UPDATE",
            id.as_uuid(),
            self.workspace.as_uuid()
        )
        .fetch_optional(&mut *self.tx)
        .await?
        .ok_or(reject(RejectCode::NotFound))?;
        let project = ProjectId::from_uuid(found.project_id);
        let (actor, visibility) = self.in_project(project).await?;
        if !can(&actor, Action::ManageProject, &visibility_only(visibility)) {
            return Err(reject(RejectCode::Forbidden));
        }
        sqlx::query!(
            "UPDATE github_repos SET archived_at = CASE WHEN $2 THEN COALESCE(archived_at, now()) \
             END WHERE id = $1",
            id.as_uuid(),
            archived
        )
        .execute(&mut *self.tx)
        .await?;
        let row = Row::Repo(RepoRow {
            id,
            project,
            full_name: found.full_name,
            archived,
        });
        self.log(project, row, id.as_uuid(), "update").await
    }
}
