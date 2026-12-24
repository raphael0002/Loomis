//! Inbox writes: notifying someone, and a person marking their own notifications read.
use domain::{
    CommentId, IssueId, NotificationId, ProjectId, READ_BATCH_MAX, UserId, notified_assignee,
};
use protocol::{IssueRow, NotificationRow, RejectCode, Row};
use uuid::Uuid;

use super::{MutationError, Write, reject};
use crate::db::NotificationRecord;

/// What a notification points at.
pub(super) struct About {
    pub(super) issue: IssueId,
    pub(super) project: ProjectId,
    pub(super) comment: Option<CommentId>,
}

impl Write {
    /// Notifies `user` from the actor, streamed to that person only; a mention already made by
    /// the same comment is not repeated.
    pub(super) async fn notify(
        &mut self,
        user: UserId,
        kind: &str,
        about: About,
    ) -> Result<(), MutationError> {
        if self.quiet {
            return Ok(());
        }
        let inserted = sqlx::query_as!(
            NotificationRecord,
            r#"INSERT INTO notifications (id, workspace_id, user_id, kind, issue_id, comment_id,
                   actor_id)
               VALUES ($1, $2, $3, $4, $5, $6, $7)
               ON CONFLICT DO NOTHING
               RETURNING id, user_id, kind, issue_id AS "issue_id!", $8::uuid AS "project_id!", comment_id,
                   actor_id, (extract(epoch FROM created_at) * 1000)::bigint AS "created_ms!",
                   read_at IS NOT NULL AS "read!""#,
            Uuid::now_v7(),
            self.workspace.as_uuid(),
            user.as_uuid(),
            kind,
            about.issue.as_uuid(),
            about.comment.map(CommentId::as_uuid),
            self.actor.user.as_uuid(),
            about.project.as_uuid()
        )
        .fetch_optional(&mut *self.tx)
        .await?;
        let Some(record) = inserted else {
            return Ok(());
        };
        let row = NotificationRow::from(record);
        let id = row.id.as_uuid();
        self.log(about.project, Row::Notification(row), id, "insert")
            .await
    }

    /// Sends a restored comment's mentions again: they left the Inbox when it was deleted.
    pub(super) async fn mentions_again(
        &mut self,
        comment: CommentId,
        project: ProjectId,
    ) -> Result<(), MutationError> {
        let records = sqlx::query_as!(
            NotificationRecord,
            r#"SELECT id, user_id, kind, issue_id AS "issue_id!", $2::uuid AS "project_id!", comment_id, actor_id,
                   (extract(epoch FROM created_at) * 1000)::bigint AS "created_ms!",
                   read_at IS NOT NULL AS "read!"
               FROM notifications WHERE comment_id = $1 ORDER BY id"#,
            comment.as_uuid(),
            project.as_uuid()
        )
        .fetch_all(&mut *self.tx)
        .await?;
        for record in records {
            let row = NotificationRow::from(record);
            let id = row.id.as_uuid();
            self.log(project, Row::Notification(row), id, "update")
                .await?;
        }
        Ok(())
    }

    /// Tells a newly assigned person, unless they assigned themselves. The assignee was already
    /// checked to see the project.
    pub(super) async fn notify_assignee(
        &mut self,
        before: Option<&IssueRow>,
        after: &IssueRow,
    ) -> Result<(), MutationError> {
        let Some(user) = notified_assignee(
            self.actor.user,
            before.and_then(|issue| issue.assignee),
            after.assignee,
        ) else {
            return Ok(());
        };
        let about = About {
            issue: after.id,
            project: after.project,
            comment: None,
        };
        self.notify(user, "assigned", about).await
    }

    /// Marks the caller's own notifications; anyone else's ids match nothing, nor do mentions in
    /// deleted comments, which have left the Inbox.
    pub(super) async fn read_notifications(
        &mut self,
        ids: &[NotificationId],
        read: bool,
    ) -> Result<(), MutationError> {
        if ids.is_empty() || ids.len() > READ_BATCH_MAX {
            return Err(reject(RejectCode::Invalid));
        }
        self.read_chat_notices(ids, read).await?;
        let ids: Vec<Uuid> = ids.iter().map(|id| id.as_uuid()).collect();
        let updated = sqlx::query_as!(
            NotificationRecord,
            r#"UPDATE notifications n
               SET read_at = CASE WHEN $3 THEN coalesce(n.read_at, now()) END
               FROM issues i
               WHERE n.id = ANY($1) AND n.user_id = $2 AND i.id = n.issue_id
                 AND NOT EXISTS (SELECT 1 FROM comments c
                                 WHERE c.id = n.comment_id AND c.archived_at IS NOT NULL)
                   AND (n.read_at IS NOT NULL) <> $3
               RETURNING n.id, n.user_id, n.kind, n.issue_id AS "issue_id!", i.project_id, n.comment_id,
                   n.actor_id, (extract(epoch FROM n.created_at) * 1000)::bigint AS "created_ms!",
                   n.read_at IS NOT NULL AS "read!""#,
            &ids,
            self.actor.user.as_uuid(),
            read
        )
        .fetch_all(&mut *self.tx)
        .await?;
        // Only real changes are logged; a read of read ones still needs one row to acknowledge.
        let logged = if updated.is_empty() && self.changes.is_empty() {
            sqlx::query_as!(
                NotificationRecord,
                r#"SELECT n.id, n.user_id, n.kind, n.issue_id AS "issue_id!", i.project_id, n.comment_id,
                       n.actor_id, (extract(epoch FROM n.created_at) * 1000)::bigint AS "created_ms!",
                       n.read_at IS NOT NULL AS "read!"
                   FROM notifications n JOIN issues i ON i.id = n.issue_id
                   WHERE n.id = ANY($1) AND n.user_id = $2
                     AND NOT EXISTS (SELECT 1 FROM comments c
                                 WHERE c.id = n.comment_id AND c.archived_at IS NOT NULL)
                   LIMIT 1"#,
                &ids,
                self.actor.user.as_uuid()
            )
            .fetch_optional(&mut *self.tx)
            .await?
            .into_iter()
            .collect()
        } else {
            updated
        };
        if logged.is_empty() && self.changes.is_empty() {
            return Err(reject(RejectCode::NotFound));
        }
        for record in logged {
            let row = NotificationRow::from(record);
            let (project, id) = (row.project, row.id.as_uuid());
            self.log(project, Row::Notification(row), id, "update")
                .await?;
        }
        Ok(())
    }
}
