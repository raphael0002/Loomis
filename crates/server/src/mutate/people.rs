//! Invites, workspace roles, archiving members and project roles. Who may do what is decided by
//! `domain::can_manage_member` and `domain::can_set_project_role`.
use domain::{
    ProjectId, ProjectRole, UserId, WorkspaceRole, can_manage_member, can_set_project_role,
    invite_email, invitee_name, project_role_for,
};
use protocol::{ProjectMemberRow, RejectCode, Row};

use uuid::Uuid;

use super::{MutationError, Write, reject};
use crate::db::{self, DbError};

impl Write {
    /// A new email gets a user; an email that already has an account keeps it, so one person is
    /// one user across workspaces. They become a member at once and sign in with that email.
    pub(super) async fn invite(
        &mut self,
        user: UserId,
        email: &str,
        name: &str,
        role: WorkspaceRole,
    ) -> Result<(), MutationError> {
        let email = invite_email(email).map_err(|_| reject(RejectCode::Invalid))?;
        let name = invitee_name(name, &email);
        let id = sqlx::query_scalar!(
            "INSERT INTO users (id, email, name) VALUES ($1, $2, $3) \
             ON CONFLICT (email) DO UPDATE SET email = EXCLUDED.email RETURNING id",
            user.as_uuid(),
            email,
            name
        )
        .fetch_one(&mut *self.tx)
        .await?;
        let user = UserId::from_uuid(id);
        if !can_manage_member(&self.actor, None, role, user) {
            return Err(reject(RejectCode::Forbidden));
        }
        sqlx::query!(
            "INSERT INTO memberships (workspace_id, user_id, role) VALUES ($1, $2, $3)",
            self.workspace.as_uuid(),
            id,
            db::workspace_role_sql(role)
        )
        .execute(&mut *self.tx)
        .await?;
        self.queue_invite(user).await?;
        self.log_member(user, "insert").await
    }

    /// Makes (or remakes) the invite token and queues its email, in the invite's transaction: an
    /// invite that cannot be mailed is not made (Copy invite covers a person already in).
    async fn queue_invite(&mut self, user: UserId) -> Result<(), MutationError> {
        let token = crate::auth::new_token()
            .map_err(|_| MutationError::Db(DbError::Stored("invite token")))?;
        sqlx::query!(
            r#"INSERT INTO invite_tokens (workspace_id, user_id, token_hash, expires_at)
               VALUES ($1, $2, $3, now() + interval '14 days')
               ON CONFLICT (workspace_id, user_id) DO UPDATE
                   SET token_hash = EXCLUDED.token_hash, created_at = now(),
                       expires_at = EXCLUDED.expires_at, opened_at = NULL"#,
            self.workspace.as_uuid(),
            user.as_uuid(),
            crate::auth::hash_token(&token)
        )
        .execute(&mut *self.tx)
        .await?;
        let named = sqlx::query!(
            r#"SELECT w.name AS workspace, u.name AS inviter, i.email AS "email!"
               FROM workspaces w, users u, users i
               WHERE w.id = $1 AND u.id = $2 AND i.id = $3"#,
            self.workspace.as_uuid(),
            self.actor.user.as_uuid(),
            user.as_uuid()
        )
        .fetch_one(&mut *self.tx)
        .await?;
        let base = crate::mail::public_url().unwrap_or_else(|| "http://127.0.0.1:8080".to_owned());
        let link = format!("{}/auth/invite/{token}", base.trim_end_matches('/'));
        let (subject, text, html) = crate::mail::invite_message(&crate::mail::Invite {
            workspace: &named.workspace,
            inviter: &named.inviter,
            email: &named.email,
            link: &link,
        });
        sqlx::query!(
            r#"INSERT INTO mail_outbox (id, workspace_id, to_email, subject, text_body, html_body)
               VALUES ($1, $2, $3, $4, $5, $6)"#,
            Uuid::now_v7(),
            self.workspace.as_uuid(),
            named.email,
            subject,
            text,
            html
        )
        .execute(&mut *self.tx)
        .await?;
        sqlx::query!(
            "INSERT INTO jobs (id, workspace_id, kind, run_at) VALUES ($1, $2, 'mail', now()) \
             ON CONFLICT (workspace_id, kind) DO UPDATE SET run_at = least(jobs.run_at, now())",
            Uuid::now_v7(),
            self.workspace.as_uuid()
        )
        .execute(&mut *self.tx)
        .await?;
        Ok(())
    }

    /// A member who becomes a guest stops leading projects: guests never lead.
    pub(super) async fn set_member_role(
        &mut self,
        user: UserId,
        role: WorkspaceRole,
    ) -> Result<(), MutationError> {
        let current = self.workspace_role(user).await?;
        if !can_manage_member(&self.actor, Some(current), role, user) {
            return Err(reject(RejectCode::Forbidden));
        }
        // Guests never hold finance access (`FinanceDenied::Guest`), so demotion takes it away.
        sqlx::query!(
            "UPDATE memberships SET role = $2, can_view_financials = can_view_financials AND $3 \
             WHERE user_id = $1",
            user.as_uuid(),
            db::workspace_role_sql(role),
            role != WorkspaceRole::Guest
        )
        .execute(&mut *self.tx)
        .await?;
        let lead = project_role_for(role, ProjectRole::Lead);
        if lead != ProjectRole::Lead {
            let demoted = sqlx::query_scalar!(
                "UPDATE project_members SET role = $2 WHERE user_id = $1 AND role = 'lead' \
                 RETURNING project_id",
                user.as_uuid(),
                db::project_role_sql(lead)
            )
            .fetch_all(&mut *self.tx)
            .await?;
            for project in demoted {
                let project = ProjectId::from_uuid(project);
                self.end_lead(project, user).await?;
                self.log_project_role(project, user, Some(lead)).await?;
            }
        }
        self.log_member(user, "update").await
    }

    /// Archiving ends access and keeps everything they did; `archived: false` restores them.
    pub(super) async fn archive_member(
        &mut self,
        user: UserId,
        archived: bool,
    ) -> Result<(), MutationError> {
        let current = self.workspace_role(user).await?;
        if !can_manage_member(&self.actor, Some(current), current, user) {
            return Err(reject(RejectCode::Forbidden));
        }
        let status = if archived { "archived" } else { "active" };
        sqlx::query!(
            "UPDATE memberships SET status = $2 WHERE user_id = $1",
            user.as_uuid(),
            status
        )
        .execute(&mut *self.tx)
        .await?;
        self.log_member(user, "update").await
    }

    pub(super) async fn set_project_role(
        &mut self,
        project: ProjectId,
        user: UserId,
        role: Option<ProjectRole>,
    ) -> Result<(), MutationError> {
        let (actor, _) = self.in_project(project).await?;
        let member = self.workspace_role(user).await?;
        if !can_set_project_role(&actor, member, role) {
            return Err(reject(RejectCode::Forbidden));
        }
        if let Some(role) = role {
            sqlx::query!(
                "INSERT INTO project_members (project_id, workspace_id, user_id, role) \
                 VALUES ($1, $2, $3, $4) \
                 ON CONFLICT (project_id, user_id) DO UPDATE SET role = EXCLUDED.role",
                project.as_uuid(),
                self.workspace.as_uuid(),
                user.as_uuid(),
                db::project_role_sql(role)
            )
            .execute(&mut *self.tx)
            .await?;
        } else {
            sqlx::query!(
                "DELETE FROM project_members WHERE project_id = $1 AND user_id = $2",
                project.as_uuid(),
                user.as_uuid()
            )
            .execute(&mut *self.tx)
            .await?;
        }
        if role != Some(ProjectRole::Lead) {
            self.end_lead(project, user).await?;
        }
        self.log_project_role(project, user, role).await
    }

    /// A member's workspace role; `NotFound` for anyone outside the workspace.
    pub(super) async fn workspace_role(
        &mut self,
        user: UserId,
    ) -> Result<WorkspaceRole, MutationError> {
        let role = sqlx::query_scalar!(
            "SELECT role FROM memberships WHERE user_id = $1",
            user.as_uuid()
        )
        .fetch_optional(&mut *self.tx)
        .await?
        .ok_or(reject(RejectCode::NotFound))?;
        Ok(db::workspace_role(&role)?)
    }

    pub(super) async fn log_member(&mut self, user: UserId, op: &str) -> Result<(), MutationError> {
        let row = db::member_row(&mut self.tx, user)
            .await?
            .ok_or(DbError::Stored("member"))?;
        let row = Row::Member(row);
        let sync_id = db::log_change(
            &mut self.tx,
            self.workspace,
            None,
            Some(self.actor.user),
            &row,
            user.as_uuid(),
            op,
        )
        .await?;
        self.changes.push(protocol::Change { sync_id, row });
        Ok(())
    }

    async fn log_project_role(
        &mut self,
        project: ProjectId,
        user: UserId,
        role: Option<ProjectRole>,
    ) -> Result<(), MutationError> {
        let row = Row::ProjectMember(ProjectMemberRow {
            project,
            user,
            role,
        });
        self.log(project, row, user.as_uuid(), "update").await
    }
}
