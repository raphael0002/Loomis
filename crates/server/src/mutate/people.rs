//! Roles, teams, invitations, suspending members and project roles. Who may do what is decided
//! by `domain`; each change of access is written to the audit log with it.
use domain::{
    Action, Held, INVITE_DAYS, InvitationId, MembershipStatus, Permission, ProjectId, ProjectRole,
    ROLE_NAME_MAX, ROLE_TEXT_MAX, Rights, RoleId, RoleKind, UserId, WEEK_MINUTES_MAX, can,
    can_change_role, can_invite, can_invite_as, can_manage_member, can_save_role, can_set_lead,
    can_set_project_role, can_set_week_hours, duration_text, finance_denied, invite_email,
    job_title, member_name, project_role_for, valid_usual_day,
};
use protocol::{InvitationState, MemberRow, Op, ProjectMemberRow, RejectCode, RoleRow, Row};

use uuid::Uuid;

use super::{MutationError, Write, reject, visibility_only};
use crate::{
    audit::{self, Kind},
    db::{self, DbError},
};

impl Write {
    pub(super) async fn people_op(&mut self, op: Op) -> Result<(), MutationError> {
        match op {
            Op::SaveRole {
                id,
                copy_of,
                name,
                description,
                rights,
            } => {
                self.save_role(id, copy_of, name.trim(), description.trim(), rights)
                    .await
            }
            Op::AssignRole { user, role } => {
                let role = self.role(role).await?;
                self.assign_role(user, &role).await
            }
            // An older app names one of the four roles it knows.
            Op::SetMemberRole { user, role } => {
                let role = self.built_in(RoleKind::of(role)).await?;
                self.assign_role(user, &role).await
            }
            Op::SetLead { user, lead } => self.set_lead(user, lead).await,
            Op::Invite {
                id,
                email,
                role,
                projects,
            } => {
                let role = self.role(role).await?;
                if role.kind.guest() && projects.is_empty() {
                    return Err(reject(RejectCode::Invalid));
                }
                self.invite(id, &email, &role, &projects).await
            }
            Op::InviteMember { email, role, .. } => {
                let role = self.built_in(RoleKind::of(role)).await?;
                let id = InvitationId::from_uuid(Uuid::now_v7());
                self.invite(id, &email, &role, &[]).await
            }
            Op::SetProjectRole {
                project,
                user,
                role,
            } => self.set_project_role(project, user, role).await,
            Op::ResendInvitation { id } => self.resend(id).await,
            Op::CancelInvitation { id, cancelled } => self.cancel(id, cancelled).await,
            Op::ArchiveMember { user, archived } => self.suspend(user, archived).await,
            Op::SignOutMember { user } => self.sign_out_member(user).await,
            Op::SetProfile {
                name,
                title,
                starts,
                ends,
            } => self.set_profile(&name, &title, (starts, ends)).await,
            Op::SetWeekHours { user, minutes } => self.set_week_hours(user, minutes).await,
            _ => Err(reject(RejectCode::Invalid)),
        }
    }

    /// A role of this workspace.
    async fn role(&mut self, id: RoleId) -> Result<RoleRow, MutationError> {
        let mut found = db::role_rows(&mut self.tx, Some(id)).await?;
        found.pop().ok_or(reject(RejectCode::NotFound))
    }

    async fn built_in(&mut self, kind: RoleKind) -> Result<RoleRow, MutationError> {
        db::role_rows(&mut self.tx, None)
            .await?
            .into_iter()
            .find(|role| role.kind == kind)
            .ok_or(DbError::Stored("built-in roles").into())
    }

    /// A member of this workspace and their role; `NotFound` for anyone else.
    pub(super) async fn member(
        &mut self,
        user: UserId,
    ) -> Result<(MemberRow, RoleRow), MutationError> {
        let member = db::member_row(&mut self.tx, user)
            .await?
            .ok_or(reject(RejectCode::NotFound))?;
        let role = member.role_id.ok_or(DbError::Stored("member role"))?;
        Ok((member, self.role(role).await?))
    }

    pub(super) async fn audit(&mut self, kind: Kind, what: &str) -> Result<(), MutationError> {
        let by = audit::By {
            user: self.actor.user,
            session: self.session,
        };
        Ok(audit::record(&mut self.tx, self.workspace, by, kind, what).await?)
    }

    async fn save_role(
        &mut self,
        id: RoleId,
        copy_of: Option<RoleId>,
        name: &str,
        description: &str,
        rights: Rights,
    ) -> Result<(), MutationError> {
        let fits = !name.is_empty()
            && name.chars().count() <= ROLE_NAME_MAX
            && description.chars().count() <= ROLE_TEXT_MAX;
        if !fits {
            return Err(reject(RejectCode::Invalid));
        }
        let (kind, old) = if let Some(copied) = copy_of {
            (self.role(copied).await?.kind.copied(), Rights::default())
        } else {
            let role = self.role(id).await?;
            (role.kind, role.rights)
        };
        if !can_save_role(&self.actor.rights, kind, &old, &rights) {
            return Err(reject(RejectCode::Forbidden));
        }
        let levels = db::rights_sql(&rights)?;
        let what = if copy_of.is_some() {
            sqlx::query!(
                "INSERT INTO roles (id, workspace_id, kind, name, description, levels) \
                 VALUES ($1, $2, $3, $4, $5, $6::text::jsonb)",
                id.as_uuid(),
                self.workspace.as_uuid(),
                db::role_kind_sql(kind),
                name,
                description,
                levels
            )
            .execute(&mut *self.tx)
            .await?;
            format!("Created the role {name}")
        } else {
            sqlx::query!(
                "UPDATE roles SET name = $2, description = $3, levels = $4::text::jsonb \
                 WHERE id = $1",
                id.as_uuid(),
                name,
                description,
                levels
            )
            .execute(&mut *self.tx)
            .await?;
            let changed = Permission::ALL
                .into_iter()
                .filter(|&permission| old.level(permission) != rights.level(permission))
                .count();
            let s = if changed == 1 { "" } else { "s" };
            format!("Changed the role {name} ({changed} permission{s})")
        };
        self.audit(Kind::Role, &what).await?;
        let role = self.role(id).await?;
        self.log_in(None, Row::Role(role), id.as_uuid()).await?;
        // Whether someone sees money may come from the role.
        let members = db::member_rows(&mut self.tx, None).await?;
        for member in members.into_iter().filter(|m| m.role_id == Some(id)) {
            let user = member.user.as_uuid();
            self.log_in(None, Row::Member(member), user).await?;
        }
        Ok(())
    }

    /// A member who becomes a guest leaves their team, stops leading and loses finance access:
    /// guests never have any of them.
    async fn assign_role(&mut self, user: UserId, new: &RoleRow) -> Result<(), MutationError> {
        let (member, current) = self.member(user).await?;
        if !can_change_role(&self.actor, &held(&current), &held(new), user) {
            return Err(reject(RejectCode::Forbidden));
        }
        sqlx::query!(
            "UPDATE memberships SET role = $2, role_id = $3, \
                 can_view_financials = can_view_financials AND $4, \
                 lead_id = CASE WHEN $4 THEN lead_id END \
             WHERE user_id = $1",
            user.as_uuid(),
            db::workspace_role_sql(new.kind.base()),
            new.id.as_uuid(),
            !new.kind.guest()
        )
        .execute(&mut *self.tx)
        .await?;
        if new.kind.guest() {
            self.end_leading(user).await?;
        }
        let what = format!(
            "Changed {} from {} to {}",
            member.name, current.name, new.name
        );
        self.audit(Kind::Role, &what).await?;
        self.log_member(user, "update").await
    }

    /// Takes the lead of projects and people away from someone who is now a guest.
    async fn end_leading(&mut self, user: UserId) -> Result<(), MutationError> {
        let lead = project_role_for(RoleKind::Guest, ProjectRole::Lead);
        let demoted = sqlx::query_scalar!(
            "UPDATE project_members SET role = $2 WHERE user_id = $1 AND role = 'lead' \
             RETURNING project_id",
            user.as_uuid(),
            db::project_role_sql(lead)
        )
        .fetch_all(&mut *self.tx)
        .await?;
        for project in demoted.into_iter().map(ProjectId::from_uuid) {
            self.end_lead(project, user).await?;
            self.log_project_role(project, user, Some(lead)).await?;
        }
        let team = sqlx::query_scalar!(
            "UPDATE memberships SET lead_id = NULL WHERE lead_id = $1 RETURNING user_id",
            user.as_uuid()
        )
        .fetch_all(&mut *self.tx)
        .await?;
        for member in team {
            self.log_member(UserId::from_uuid(member), "update").await?;
        }
        Ok(())
    }

    async fn set_lead(&mut self, user: UserId, lead: Option<UserId>) -> Result<(), MutationError> {
        let (member, role) = self.member(user).await?;
        let what = if let Some(lead) = lead {
            let (leader, leads) = self.member(lead).await?;
            if leader.status != MembershipStatus::Active {
                return Err(reject(RejectCode::Invalid));
            }
            if !can_set_lead(&self.actor, (user, role.kind), (lead, leads.kind)) {
                return Err(reject(RejectCode::Forbidden));
            }
            format!("Put {} in {}'s team", member.name, leader.name)
        } else {
            // Taking someone out of a team shows nobody anything new.
            if !can_invite(&self.actor) {
                return Err(reject(RejectCode::Forbidden));
            }
            format!("Took {} out of their team", member.name)
        };
        sqlx::query!(
            "UPDATE memberships SET lead_id = $2 WHERE user_id = $1",
            user.as_uuid(),
            lead.map(UserId::as_uuid)
        )
        .execute(&mut *self.tx)
        .await?;
        self.audit(Kind::Member, &what).await?;
        self.log_member(user, "update").await
    }

    /// Asks an address to join. Its person becomes a member by signing in with it.
    async fn invite(
        &mut self,
        id: InvitationId,
        email: &str,
        role: &RoleRow,
        projects: &[ProjectId],
    ) -> Result<(), MutationError> {
        let email = invite_email(email).map_err(|_| reject(RejectCode::Invalid))?;
        if !can_invite_as(&self.actor, &held(role)) {
            return Err(reject(RejectCode::Forbidden));
        }
        for &project in projects {
            let (actor, visibility) = self.in_project(project).await?;
            if !can(&actor, Action::ManageProject, &visibility_only(visibility)) {
                return Err(reject(RejectCode::Forbidden));
            }
        }
        let known = sqlx::query_scalar!(
            r#"SELECT EXISTS (SELECT 1 FROM memberships m JOIN users u ON u.id = m.user_id
                              WHERE u.email = $1) AS "known!""#,
            email
        )
        .fetch_one(&mut *self.tx)
        .await?;
        if known {
            return Err(reject(RejectCode::Conflict));
        }
        // One that ran out makes room for the new one.
        let lapsed = sqlx::query_scalar!(
            "UPDATE invitations SET cancelled_at = now() WHERE email = $1 AND used_at IS NULL \
             AND cancelled_at IS NULL AND expires_at <= now() RETURNING id",
            email
        )
        .fetch_all(&mut *self.tx)
        .await?;
        for id in lapsed {
            self.log_invitation(InvitationId::from_uuid(id)).await?;
        }
        let token = new_token()?;
        let projects: Vec<Uuid> = projects.iter().map(|id| id.as_uuid()).collect();
        sqlx::query!(
            "INSERT INTO invitations (id, workspace_id, email, role_id, projects, invited_by, \
                 token_hash, expires_at) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, now() + make_interval(days => $8::int))",
            id.as_uuid(),
            self.workspace.as_uuid(),
            email,
            role.id.as_uuid(),
            &projects,
            self.actor.user.as_uuid(),
            crate::auth::hash_token(&token),
            INVITE_DAYS
        )
        .execute(&mut *self.tx)
        .await?;
        self.mail_invitation(&email, &token).await?;
        let what = format!("Invited {email} as {}", role.name);
        self.audit(Kind::Member, &what).await?;
        self.log_invitation(id).await
    }

    /// The address of invitation `id`, if nobody accepted it yet and the actor may act on it.
    async fn waiting(&mut self, id: InvitationId) -> Result<String, MutationError> {
        let found = db::invitation_rows(&mut self.tx, Some(id))
            .await?
            .pop()
            .ok_or(reject(RejectCode::NotFound))?;
        let role = self.role(found.role).await?;
        if !can_invite_as(&self.actor, &held(&role)) {
            return Err(reject(RejectCode::Forbidden));
        }
        if found.state == InvitationState::Accepted {
            return Err(reject(RejectCode::Conflict));
        }
        Ok(found.email)
    }

    async fn resend(&mut self, id: InvitationId) -> Result<(), MutationError> {
        let email = self.waiting(id).await?;
        let token = new_token()?;
        let renewed = sqlx::query!(
            "UPDATE invitations SET token_hash = $2, \
                 expires_at = now() + make_interval(days => $3::int) \
             WHERE id = $1 AND cancelled_at IS NULL",
            id.as_uuid(),
            crate::auth::hash_token(&token),
            INVITE_DAYS
        )
        .execute(&mut *self.tx)
        .await?;
        if renewed.rows_affected() == 0 {
            return Err(reject(RejectCode::Conflict));
        }
        self.mail_invitation(&email, &token).await?;
        self.audit(Kind::Member, &format!("Invited {email} again"))
            .await?;
        self.log_invitation(id).await
    }

    async fn cancel(&mut self, id: InvitationId, cancelled: bool) -> Result<(), MutationError> {
        let email = self.waiting(id).await?;
        sqlx::query!(
            "UPDATE invitations SET cancelled_at = CASE WHEN $2 THEN now() END WHERE id = $1",
            id.as_uuid(),
            cancelled
        )
        .execute(&mut *self.tx)
        .await?;
        let done = if cancelled { "Cancelled" } else { "Restored" };
        self.audit(Kind::Member, &format!("{done} the invitation for {email}"))
            .await?;
        self.log_invitation(id).await
    }

    /// Queues the invitation's email in its transaction: one that cannot be mailed is not made.
    async fn mail_invitation(&mut self, email: &str, token: &str) -> Result<(), MutationError> {
        let named = sqlx::query!(
            "SELECT w.name AS workspace, u.name AS inviter FROM workspaces w, users u \
             WHERE w.id = $1 AND u.id = $2",
            self.workspace.as_uuid(),
            self.actor.user.as_uuid()
        )
        .fetch_one(&mut *self.tx)
        .await?;
        let link = crate::mail::invite_link(token);
        let message = crate::mail::invite_message(&crate::mail::Invite {
            workspace: &named.workspace,
            inviter: &named.inviter,
            email,
            link: &link,
        });
        Ok(crate::mail::queue(&mut self.tx, self.workspace, email, message).await?)
    }

    /// Suspending ends access on every device and keeps everything they did; `suspended: false`
    /// lets them back in.
    async fn suspend(&mut self, user: UserId, suspended: bool) -> Result<(), MutationError> {
        let member = self.managed(user).await?;
        sqlx::query!(
            "UPDATE memberships SET status = $2 WHERE user_id = $1",
            user.as_uuid(),
            if suspended { "archived" } else { "active" }
        )
        .execute(&mut *self.tx)
        .await?;
        if suspended {
            self.end_sessions(user).await?;
        }
        let done = if suspended { "Suspended" } else { "Restored" };
        self.audit(Kind::Member, &format!("{done} {}", member.name))
            .await?;
        self.log_member(user, "update").await
    }

    async fn sign_out_member(&mut self, user: UserId) -> Result<(), MutationError> {
        let member = self.managed(user).await?;
        self.end_sessions(user).await?;
        let what = format!("Signed {} out everywhere", member.name);
        self.audit(Kind::Security, &what).await?;
        self.log_member(user, "update").await
    }

    /// The actor's own name, title and usual day.
    async fn set_profile(
        &mut self,
        name: &str,
        title: &str,
        (starts, ends): (Option<u16>, Option<u16>),
    ) -> Result<(), MutationError> {
        let invalid = |_| reject(RejectCode::Invalid);
        let name = member_name(name).map_err(invalid)?;
        let title = job_title(title).map_err(invalid)?;
        if !valid_usual_day(starts, ends) {
            return Err(reject(RejectCode::Invalid));
        }
        let user = self.actor.user;
        sqlx::query!(
            "UPDATE memberships SET title = $2, starts_minute = $3, ends_minute = $4 \
             WHERE user_id = $1",
            user.as_uuid(),
            title,
            starts.map(minutes_sql).transpose()?,
            ends.map(minutes_sql).transpose()?
        )
        .execute(&mut *self.tx)
        .await?;
        self.renamed = sqlx::query!(
            "UPDATE users SET name = $2 WHERE id = $1 AND name <> $2",
            user.as_uuid(),
            name
        )
        .execute(&mut *self.tx)
        .await?
        .rows_affected()
            > 0;
        self.log_member(user, "update").await
    }

    async fn set_week_hours(&mut self, user: UserId, minutes: u16) -> Result<(), MutationError> {
        let (member, role) = self.member(user).await?;
        if !can_set_week_hours(&self.actor, &held(&role), user) {
            return Err(reject(RejectCode::Forbidden));
        }
        if minutes > WEEK_MINUTES_MAX {
            return Err(reject(RejectCode::Invalid));
        }
        sqlx::query!(
            "UPDATE memberships SET week_minutes = $2 WHERE user_id = $1",
            user.as_uuid(),
            minutes_sql(minutes)?
        )
        .execute(&mut *self.tx)
        .await?;
        let hours = duration_text(minutes.into());
        self.audit(
            Kind::Member,
            &format!("Set {}'s week to {hours}", member.name),
        )
        .await?;
        self.log_member(user, "update").await
    }

    /// A member the actor may suspend or sign out.
    async fn managed(&mut self, user: UserId) -> Result<MemberRow, MutationError> {
        let (member, role) = self.member(user).await?;
        if can_manage_member(&self.actor, &held(&role), user) {
            Ok(member)
        } else {
            Err(reject(RejectCode::Forbidden))
        }
    }

    async fn end_sessions(&mut self, user: UserId) -> Result<(), MutationError> {
        let ended = sqlx::query_scalar!(
            "UPDATE sessions SET revoked_at = now() WHERE user_id = $1 AND revoked_at IS NULL \
             RETURNING id",
            user.as_uuid()
        )
        .fetch_all(&mut *self.tx)
        .await?;
        self.signed_out.extend(ended);
        Ok(())
    }

    pub(super) async fn set_finance_access(
        &mut self,
        user: UserId,
        on: bool,
    ) -> Result<(), MutationError> {
        // Writers of a workspace run one at a time (`begin_write`) and read the actor after the
        // lock, so two people taking each other's access cannot both succeed.
        let (member, role) = self.member(user).await?;
        if finance_denied(&self.actor, &held(&role), user).is_some() {
            return Err(reject(RejectCode::Forbidden));
        }
        sqlx::query!(
            "UPDATE memberships SET can_view_financials = $2 WHERE user_id = $1",
            user.as_uuid(),
            on
        )
        .execute(&mut *self.tx)
        .await?;
        let what = if on {
            format!("Gave finance access to {}", member.name)
        } else {
            format!("Removed finance access from {}", member.name)
        };
        self.audit(Kind::Role, &what).await?;
        self.log_member(user, "update").await
    }

    pub(super) async fn set_project_role(
        &mut self,
        project: ProjectId,
        user: UserId,
        role: Option<ProjectRole>,
    ) -> Result<(), MutationError> {
        let (actor, _) = self.in_project(project).await?;
        let (_, member) = self.member(user).await?;
        if !can_set_project_role(&actor, member.kind, role) {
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

    async fn log_invitation(&mut self, id: InvitationId) -> Result<(), MutationError> {
        let row = db::invitation_rows(&mut self.tx, Some(id))
            .await?
            .pop()
            .ok_or(DbError::Stored("invitation"))?;
        self.log_in(None, Row::Invitation(row), id.as_uuid()).await
    }

    async fn log_member(&mut self, user: UserId, op: &str) -> Result<(), MutationError> {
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

/// A role as `domain` weighs it.
fn held(role: &RoleRow) -> Held {
    Held {
        kind: role.kind,
        rights: role.rights,
    }
}

fn minutes_sql(minutes: u16) -> Result<i16, MutationError> {
    i16::try_from(minutes).map_err(|_| reject(RejectCode::Invalid))
}

fn new_token() -> Result<String, MutationError> {
    crate::auth::new_token().map_err(|_| MutationError::Db(DbError::Stored("invite token")))
}
