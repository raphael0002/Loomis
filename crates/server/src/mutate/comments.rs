//! Comments, reactions and @mentions, and the activity rows issue edits leave. Who may do what
//! is decided by `domain::can`, `can_edit_comment` and `can_delete_comment`.
use domain::{
    Action, Actor, CommentId, IssueId, ProjectId, Reaction, UserId, Visibility, can,
    can_delete_comment, can_edit_comment, can_restore_comment, comment_body, mention_handles,
};
use protocol::{CommentRow, IssueRow, Op, ReactionRow, RejectCode, Row};
use uuid::Uuid;

use super::{MutationError, Write, notifications::About, reject, visibility_only};
use crate::{
    db::{self, CommentRecord},
    notices,
};

/// A comment as a mutation finds it, locked.
struct LockedComment {
    issue: IssueId,
    project: ProjectId,
    author: UserId,
    archived: bool,
}

impl Write {
    pub(super) async fn comment_op(&mut self, op: Op) -> Result<(), MutationError> {
        match op {
            Op::CreateComment {
                id,
                issue,
                parent,
                body_md,
            } => self.create_comment(id, issue, parent, &body_md).await,
            Op::EditComment { id, body_md } => self.edit_comment(id, &body_md).await,
            Op::ArchiveComment { id, archived } => self.archive_comment(id, archived).await,
            Op::React {
                comment,
                reaction,
                on,
            } => self.react(comment, reaction, on).await,
            _ => Err(reject(RejectCode::Invalid)),
        }
    }

    /// The actor in `project` if they may comment there.
    async fn may_comment(
        &mut self,
        project: ProjectId,
    ) -> Result<(Actor, Visibility), MutationError> {
        let (actor, visibility) = self.in_project(project).await?;
        if can(&actor, Action::Comment, &visibility_only(visibility)) {
            Ok((actor, visibility))
        } else {
            Err(reject(RejectCode::Forbidden))
        }
    }

    async fn find_comment(&mut self, id: CommentId) -> Result<LockedComment, MutationError> {
        let found = sqlx::query!(
            r#"SELECT issue_id, project_id, author_id, archived_at IS NOT NULL AS "archived!"
               FROM comments WHERE id = $1 FOR UPDATE"#,
            id.as_uuid()
        )
        .fetch_optional(&mut *self.tx)
        .await?
        .ok_or(reject(RejectCode::NotFound))?;
        Ok(LockedComment {
            issue: IssueId::from_uuid(found.issue_id),
            project: ProjectId::from_uuid(found.project_id),
            author: UserId::from_uuid(found.author_id),
            archived: found.archived,
        })
    }

    async fn create_comment(
        &mut self,
        id: CommentId,
        issue: IssueId,
        parent: Option<CommentId>,
        body: &str,
    ) -> Result<(), MutationError> {
        let body = comment_body(body).map_err(|_| reject(RejectCode::Invalid))?;
        let project = sqlx::query_scalar!(
            "SELECT project_id FROM issues WHERE id = $1",
            issue.as_uuid()
        )
        .fetch_optional(&mut *self.tx)
        .await?
        .map(ProjectId::from_uuid)
        .ok_or(reject(RejectCode::NotFound))?;
        let (_, visibility) = self.may_comment(project).await?;
        if let Some(parent) = parent {
            // Replies nest one level: the parent is a top-level comment on the same issue.
            let top = sqlx::query_scalar!(
                r#"SELECT parent_id IS NULL AS "top!" FROM comments
                   WHERE id = $1 AND issue_id = $2"#,
                parent.as_uuid(),
                issue.as_uuid()
            )
            .fetch_optional(&mut *self.tx)
            .await?;
            if top != Some(true) {
                return Err(reject(RejectCode::Invalid));
            }
        }
        let record = sqlx::query_as!(
            CommentRecord,
            r#"INSERT INTO comments (id, workspace_id, project_id, issue_id, author_id, parent_id,
                   body_md)
               VALUES ($1, $2, $3, $4, $5, $6, $7)
               RETURNING id, issue_id, project_id, author_id, parent_id, body_md,
                   (extract(epoch FROM created_at) * 1000)::bigint AS "created_ms!",
                   edited_at IS NOT NULL AS "edited!", archived_at IS NOT NULL AS "archived!""#,
            id.as_uuid(),
            self.workspace.as_uuid(),
            project.as_uuid(),
            issue.as_uuid(),
            self.actor.user.as_uuid(),
            parent.map(CommentId::as_uuid),
            body
        )
        .fetch_one(&mut *self.tx)
        .await?;
        let row = CommentRow::from(record);
        let mentioned = self.notify_mentions(&row, visibility).await?;
        let actor = Some(self.actor.user);
        for user in notices::owners(&mut self.tx, issue, true, actor, &mentioned).await? {
            let about = About {
                issue,
                project,
                comment: Some(id),
            };
            self.notify(user, "comment", about).await?;
        }
        self.log(project, Row::Comment(row), id.as_uuid(), "insert")
            .await
    }

    /// Only the author edits, and only while the comment is not deleted.
    async fn edit_comment(&mut self, id: CommentId, body: &str) -> Result<(), MutationError> {
        let body = comment_body(body).map_err(|_| reject(RejectCode::Invalid))?;
        let found = self.find_comment(id).await?;
        let (actor, visibility) = self.may_comment(found.project).await?;
        if !can_edit_comment(&actor, found.author) {
            return Err(reject(RejectCode::Forbidden));
        }
        if found.archived {
            return Err(reject(RejectCode::NotFound));
        }
        let record = sqlx::query_as!(
            CommentRecord,
            r#"UPDATE comments SET body_md = $2, edited_at = now() WHERE id = $1
               RETURNING id, issue_id, project_id, author_id, parent_id, body_md,
                   (extract(epoch FROM created_at) * 1000)::bigint AS "created_ms!",
                   edited_at IS NOT NULL AS "edited!", archived_at IS NOT NULL AS "archived!""#,
            id.as_uuid(),
            body
        )
        .fetch_one(&mut *self.tx)
        .await?;
        let row = CommentRow::from(record);
        self.notify_mentions(&row, visibility).await?;
        self.forget(found.project, "comment", &[id.as_uuid()])
            .await?;
        self.log(found.project, Row::Comment(row), id.as_uuid(), "update")
            .await
    }

    /// Deleting archives: the thread keeps the comment's place, Undo brings the words back.
    async fn archive_comment(
        &mut self,
        id: CommentId,
        archived: bool,
    ) -> Result<(), MutationError> {
        let found = self.find_comment(id).await?;
        let (actor, _) = self.may_comment(found.project).await?;
        if !can_delete_comment(&actor, found.author) {
            return Err(reject(RejectCode::Forbidden));
        }
        if found.archived && !archived {
            // Nothing else changes a deleted comment, so its last change is the deletion.
            let deleter = sqlx::query_scalar!(
                "SELECT actor_id FROM change_log \
                 WHERE project_id = $1 AND entity = 'comment' AND entity_id = $2 \
                 ORDER BY sync_id DESC LIMIT 1",
                found.project.as_uuid(),
                id.as_uuid()
            )
            .fetch_optional(&mut *self.tx)
            .await?;
            let deleter = deleter.flatten().map(UserId::from_uuid);
            if !can_restore_comment(&actor, found.author, deleter) {
                return Err(reject(RejectCode::Forbidden));
            }
        }
        let record = sqlx::query_as!(
            CommentRecord,
            r#"UPDATE comments SET archived_at = CASE WHEN $2 THEN COALESCE(archived_at, now()) END
               WHERE id = $1
               RETURNING id, issue_id, project_id, author_id, parent_id, body_md,
                   (extract(epoch FROM created_at) * 1000)::bigint AS "created_ms!",
                   edited_at IS NOT NULL AS "edited!", archived_at IS NOT NULL AS "archived!""#,
            id.as_uuid(),
            archived
        )
        .fetch_one(&mut *self.tx)
        .await?;
        let row = CommentRow::from(record);
        self.forget(found.project, "comment", &[id.as_uuid()])
            .await?;
        self.log(found.project, Row::Comment(row), id.as_uuid(), "update")
            .await?;
        if archived {
            return Ok(());
        }
        self.mentions_again(id, found.project).await
    }

    /// Adding a reaction twice keeps one and removing an absent one changes nothing; both still
    /// log the state, as every acknowledged write carries a `sync_id`. Reactions can be taken off
    /// a deleted comment, not added to one.
    async fn react(
        &mut self,
        comment: CommentId,
        reaction: Reaction,
        on: bool,
    ) -> Result<(), MutationError> {
        let found = self.find_comment(comment).await?;
        let (actor, _) = self.may_comment(found.project).await?;
        if found.archived && on {
            return Err(reject(RejectCode::NotFound));
        }
        if on {
            sqlx::query!(
                "INSERT INTO comment_reactions (comment_id, user_id, workspace_id, reaction) \
                 VALUES ($1, $2, $3, $4) ON CONFLICT DO NOTHING",
                comment.as_uuid(),
                actor.user.as_uuid(),
                self.workspace.as_uuid(),
                db::reaction_sql(reaction)
            )
            .execute(&mut *self.tx)
            .await?;
        } else {
            sqlx::query!(
                "DELETE FROM comment_reactions \
                 WHERE comment_id = $1 AND user_id = $2 AND reaction = $3",
                comment.as_uuid(),
                actor.user.as_uuid(),
                db::reaction_sql(reaction)
            )
            .execute(&mut *self.tx)
            .await?;
        }
        let row = Row::Reaction(ReactionRow {
            comment,
            issue: found.issue,
            project: found.project,
            user: actor.user,
            reaction,
            on,
        });
        let op = if on { "insert" } else { "update" };
        self.log(found.project, row, comment.as_uuid(), op).await
    }

    /// Notifies each active member named by an `@handle` who can see the issue, except the
    /// author; once per comment, so an edit only reaches the newly mentioned. Returns who they are.
    async fn notify_mentions(
        &mut self,
        comment: &CommentRow,
        visibility: Visibility,
    ) -> Result<Vec<UserId>, MutationError> {
        let handles = mention_handles(&comment.body_md);
        let mut told = Vec::new();
        if handles.is_empty() {
            return Ok(told);
        }
        // ponytail: handles are email names, so two `dana@…` members are both notified.
        let named = sqlx::query_scalar!(
            "SELECT m.user_id FROM memberships m JOIN users u ON u.id = m.user_id \
             WHERE lower(split_part(u.email, '@', 1)) = ANY($1) AND m.user_id <> $2",
            &handles,
            self.actor.user.as_uuid()
        )
        .fetch_all(&mut *self.tx)
        .await?;
        for user in named.into_iter().map(UserId::from_uuid) {
            match self
                .require_assignable(user, comment.project, visibility)
                .await
            {
                Ok(()) => {}
                Err(MutationError::Rejected(_)) => continue,
                Err(error) => return Err(error),
            }
            let about = About {
                issue: comment.issue,
                project: comment.project,
                comment: Some(comment.id),
            };
            self.notify(user, "mention", about).await?;
            told.push(user);
        }
        Ok(told)
    }

    /// One `activity` row per field `after` changed from `before`; a new issue gets one
    /// `created` row. A newly assigned person is notified, and whose task moved.
    pub(super) async fn record_activity(
        &mut self,
        before: Option<&IssueRow>,
        after: &IssueRow,
    ) -> Result<(), MutationError> {
        for (field, old, new) in changed_fields(before, after) {
            sqlx::query!(
                "INSERT INTO activity (id, workspace_id, issue_id, actor_id, field, old_value, \
                     new_value) \
                 VALUES ($1, $2, $3, $4, $5, $6, $7)",
                Uuid::now_v7(),
                self.workspace.as_uuid(),
                after.id.as_uuid(),
                self.actor.user.as_uuid(),
                field,
                old,
                new
            )
            .execute(&mut *self.tx)
            .await?;
        }
        self.notify_assignee(before, after).await?;
        self.notify_moved(before, after).await
    }
}

type Entry = (&'static str, Option<String>, Option<String>);

/// Stored field name, old and new value for each field that differs. Descriptions can be long,
/// so only the fact that one changed is kept.
fn changed_fields(before: Option<&IssueRow>, after: &IssueRow) -> Vec<Entry> {
    let Some(before) = before else {
        return vec![("created", None, None)];
    };
    let mut entries = Vec::new();
    if before.title != after.title {
        entries.push((
            "title",
            Some(before.title.clone()),
            Some(after.title.clone()),
        ));
    }
    if before.description_md != after.description_md {
        entries.push(("description", None, None));
    }
    if before.state != after.state {
        entries.push((
            "state",
            Some(before.state.to_string()),
            Some(after.state.to_string()),
        ));
    }
    if before.priority != after.priority {
        let priority = |issue: &IssueRow| Some(issue.priority.as_u8().to_string());
        entries.push(("priority", priority(before), priority(after)));
    }
    if before.issue_type != after.issue_type {
        let kind = |issue: &IssueRow| Some(db::issue_type_sql(issue.issue_type).to_owned());
        entries.push(("type", kind(before), kind(after)));
    }
    if before.assignee != after.assignee {
        let assignee = |issue: &IssueRow| issue.assignee.map(|user| user.to_string());
        entries.push(("assignee", assignee(before), assignee(after)));
    }
    if before.archived != after.archived {
        entries.push((
            "archived",
            Some(before.archived.to_string()),
            Some(after.archived.to_string()),
        ));
    }
    if before.labels != after.labels {
        // Comma-separated label ids.
        let labels = |issue: &IssueRow| {
            Some(
                issue
                    .labels
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(","),
            )
        };
        entries.push(("labels", labels(before), labels(after)));
    }
    if before.parent != after.parent {
        let parent = |issue: &IssueRow| issue.parent.map(|id| id.to_string());
        entries.push(("parent", parent(before), parent(after)));
    }
    if before.milestone != after.milestone {
        let milestone = |issue: &IssueRow| issue.milestone.map(|id| id.to_string());
        entries.push(("milestone", milestone(before), milestone(after)));
    }
    if before.release != after.release {
        let release = |issue: &IssueRow| issue.release.map(|id| id.to_string());
        entries.push(("release", release(before), release(after)));
    }
    if before.cycle != after.cycle {
        let cycle = |issue: &IssueRow| issue.cycle.map(|id| id.to_string());
        entries.push(("cycle", cycle(before), cycle(after)));
    }
    // Apps read these as days: the same one twice says that its time changed.
    if (before.due, before.due_minute) != (after.due, after.due_minute) {
        let due = |issue: &IssueRow| issue.due.map(|day| day.to_string());
        entries.push(("due", due(before), due(after)));
    }
    if before.estimate != after.estimate {
        let points = |issue: &IssueRow| issue.estimate.map(|points| points.to_string());
        entries.push(("estimate", points(before), points(after)));
    }
    entries
}
