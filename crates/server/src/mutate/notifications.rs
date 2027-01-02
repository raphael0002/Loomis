//! Inbox writes: notifying someone, and a person marking their own notifications read.
use domain::{
    CommentId, Day, IssueId, NotificationId, ProjectId, READ_BATCH_MAX, UserId, notified_assignee,
};
use protocol::{IssueRow, NotificationRow, RejectCode, Row, WeekNoticeRow};
use uuid::Uuid;

use super::{MutationError, Write, reject};
use crate::{
    db::NotificationRecord,
    notices::{self, Notice},
    renewals,
};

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
        let notice = Notice {
            user,
            kind,
            issue: about.issue,
            project: about.project,
            comment: about.comment,
            actor: Some(self.actor.user),
        };
        let Some(row) = notices::add(&mut self.tx, self.workspace, &notice).await? else {
            return Ok(());
        };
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

    /// Tells whose task it is that it has another status. Someone it was just assigned to heard.
    pub(super) async fn notify_moved(
        &mut self,
        before: Option<&IssueRow>,
        after: &IssueRow,
    ) -> Result<(), MutationError> {
        if self.quiet || before.is_none_or(|before| before.state == after.state) {
            return Ok(());
        }
        let told: Vec<UserId> = (after.assignee.into_iter())
            .filter(|_| before.and_then(|before| before.assignee) != after.assignee)
            .collect();
        let actor = Some(self.actor.user);
        for user in notices::owners(&mut self.tx, after.id, false, actor, &told).await? {
            let about = About {
                issue: after.id,
                project: after.project,
                comment: None,
            };
            self.notify(user, "moved", about).await?;
        }
        Ok(())
    }

    /// Tells `users` about `owner`'s week.
    pub(super) async fn notify_week(
        &mut self,
        users: &[UserId],
        kind: &str,
        week: (UserId, Day),
    ) -> Result<(), MutationError> {
        for &user in users {
            let actor = self.actor.user;
            let rows =
                notices::add_week(&mut self.tx, self.workspace, user, kind, week, actor).await?;
            self.log_weeks(rows).await?;
        }
        Ok(())
    }

    async fn log_weeks(&mut self, rows: Vec<WeekNoticeRow>) -> Result<(), MutationError> {
        for row in rows {
            let id = row.id.as_uuid();
            self.log_in(None, Row::WeekNotice(row), id).await?;
        }
        Ok(())
    }

    /// As `read_chat_notices`, for notices about weeks.
    async fn read_week_notices(&mut self, ids: &[Uuid], read: bool) -> Result<(), MutationError> {
        let user = self.actor.user;
        let changed = sqlx::query_scalar!(
            "UPDATE notifications SET read_at = CASE WHEN $3 THEN now() END \
             WHERE id = ANY($1) AND user_id = $2 AND week_user IS NOT NULL \
               AND (read_at IS NOT NULL) <> $3 \
             RETURNING id",
            ids,
            user.as_uuid(),
            read
        )
        .fetch_all(&mut *self.tx)
        .await?;
        let mut rows = notices::week_rows(&mut self.tx, user, Some(&changed)).await?;
        if rows.is_empty() && self.changes.is_empty() {
            rows = notices::week_rows(&mut self.tx, user, Some(ids)).await?;
            rows.truncate(1);
        }
        self.log_weeks(rows).await
    }

    /// As `read_chat_notices`, for reminders of renewals.
    async fn read_renewals(&mut self, ids: &[Uuid], read: bool) -> Result<(), MutationError> {
        let user = self.actor.user;
        let changed = sqlx::query_scalar!(
            "UPDATE notifications SET read_at = CASE WHEN $3 THEN now() END \
             WHERE id = ANY($1) AND user_id = $2 AND subscription_id IS NOT NULL \
               AND (read_at IS NOT NULL) <> $3 \
             RETURNING id",
            ids,
            user.as_uuid(),
            read
        )
        .fetch_all(&mut *self.tx)
        .await?;
        let mut rows = renewals::notice_rows(&mut self.tx, user, Some(&changed)).await?;
        if rows.is_empty() && self.changes.is_empty() {
            rows = renewals::notice_rows(&mut self.tx, user, Some(ids)).await?;
            rows.truncate(1);
        }
        for row in rows {
            let (project, id) = (row.project, row.id.as_uuid());
            self.log(project, Row::RenewalNotice(row), id, "update")
                .await?;
        }
        Ok(())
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
        self.read_week_notices(&ids, read).await?;
        self.read_renewals(&ids, read).await?;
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
