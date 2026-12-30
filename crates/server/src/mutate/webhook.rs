//! Outgoing webhooks: a project's Slack, Teams or generic hook. Project managers only; the URL
//! and secret never stream back.
use domain::{HOOKS_MAX, ProjectId, WebhookId, hook_url};
use protocol::{Op, RejectCode, Row, WebhookKind, WebhookRow};

use super::{MutationError, Write, reject};
use crate::{audit::Kind, db::DbError};

/// Shortest and longest signing secret kept.
const SECRET_MIN: usize = 16;
const SECRET_MAX: usize = 100;

impl Write {
    pub(super) async fn webhook_op(&mut self, op: Op) -> Result<(), MutationError> {
        match op {
            Op::ConnectWebhook {
                id,
                project,
                kind,
                url,
                secret,
            } => {
                self.connect_webhook(id, project, kind, &url, secret.expose())
                    .await
            }
            Op::ArchiveWebhook { id, archived } => self.archive_webhook(id, archived).await,
            _ => Err(reject(RejectCode::Invalid)),
        }
    }

    /// Whether `project` may send to one hook more.
    async fn has_room_for_hook(&mut self, project: ProjectId) -> Result<(), MutationError> {
        let hooks = sqlx::query_scalar!(
            r#"SELECT count(*) AS "count!" FROM webhooks
               WHERE project_id = $1 AND archived_at IS NULL"#,
            project.as_uuid()
        )
        .fetch_one(&mut *self.tx)
        .await?;
        if hooks < HOOKS_MAX {
            Ok(())
        } else {
            Err(reject(RejectCode::Invalid))
        }
    }

    async fn connect_webhook(
        &mut self,
        id: WebhookId,
        project: ProjectId,
        kind: WebhookKind,
        url: &str,
        secret: &str,
    ) -> Result<(), MutationError> {
        self.may_manage(project).await?;
        let url = hook_url(url).map_err(|_| reject(RejectCode::Invalid))?;
        if kind == WebhookKind::Unknown {
            return Err(reject(RejectCode::Invalid));
        }
        if !(SECRET_MIN..=SECRET_MAX).contains(&secret.chars().count()) {
            return Err(reject(RejectCode::Invalid));
        }
        self.has_room_for_hook(project).await?;
        sqlx::query!(
            "INSERT INTO webhooks (id, workspace_id, project_id, kind, url, secret, created_by) \
             VALUES ($1, $2, $3, $4, $5, $6, $7)",
            id.as_uuid(),
            self.workspace.as_uuid(),
            project.as_uuid(),
            db_kind(kind),
            url,
            secret,
            self.actor.user.as_uuid()
        )
        .execute(&mut *self.tx)
        .await
        .map_err(DbError::from)?;
        let name = self.project_name(project).await?;
        let what = format!("Connected {} to the project {name}", service(kind));
        self.audit(Kind::Work, &what).await?;
        let row = WebhookRow {
            id,
            project,
            kind,
            url: url.to_owned(),
            archived: false,
        };
        self.log(project, Row::Webhook(row), id.as_uuid(), "insert")
            .await
    }

    async fn archive_webhook(
        &mut self,
        id: WebhookId,
        archived: bool,
    ) -> Result<(), MutationError> {
        let project = sqlx::query_scalar!(
            "SELECT project_id FROM webhooks WHERE id = $1",
            id.as_uuid()
        )
        .fetch_optional(&mut *self.tx)
        .await?
        .ok_or(reject(RejectCode::NotFound))?;
        self.may_manage(ProjectId::from_uuid(project)).await?;
        self.turn_hook(id, archived).await
    }

    /// Turns a hook off or on again.
    pub(super) async fn turn_hook(
        &mut self,
        id: WebhookId,
        archived: bool,
    ) -> Result<(), MutationError> {
        let found = sqlx::query!(
            "SELECT project_id, kind, url FROM webhooks WHERE id = $1",
            id.as_uuid()
        )
        .fetch_one(&mut *self.tx)
        .await?;
        let project = ProjectId::from_uuid(found.project_id);
        if !archived {
            self.has_room_for_hook(project).await?;
        }
        sqlx::query!(
            "UPDATE webhooks SET archived_at = CASE WHEN $2 THEN now() END WHERE id = $1",
            id.as_uuid(),
            archived
        )
        .execute(&mut *self.tx)
        .await?;
        let kind = crate::db::webhook_kind(&found.kind)?;
        let name = self.project_name(project).await?;
        let what = if archived {
            format!("Disconnected {} from the project {name}", service(kind))
        } else {
            format!("Connected {} to the project {name}", service(kind))
        };
        self.audit(Kind::Work, &what).await?;
        let row = WebhookRow {
            id,
            project,
            kind,
            url: found.url,
            archived,
        };
        self.log(project, Row::Webhook(row), id.as_uuid(), "update")
            .await
    }
}

/// What the audit log calls a connection. Its address stays out: whoever has it can post there.
const fn service(kind: WebhookKind) -> &'static str {
    match kind {
        WebhookKind::Slack => "Slack",
        WebhookKind::Teams => "Teams",
        WebhookKind::Generic | WebhookKind::Unknown => "a webhook",
    }
}

fn db_kind(kind: WebhookKind) -> &'static str {
    crate::db::webhook_kind_sql(kind)
}
