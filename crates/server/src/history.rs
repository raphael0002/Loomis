//! An issue's comments, reactions and activity, read when a client opens the issue. Not part of
//! snapshots: most issues are never opened, and threads can be long.
use domain::{CommentId, IssueId, ProjectId, UserId};
use protocol::{ActivityRow, CommentRow, ReactionRow, ServerMessage};
use uuid::Uuid;

use crate::{
    db::{self, CommentRecord, DbError, Tx},
    view::View,
};

/// Newest comments and activity rows per reply; the queries read one more to tell.
// ponytail: only comments page; activity past its cap or the byte budget is left out.
const COMMENTS_MAX: usize = 500;
const ACTIVITY_MAX: usize = 1_000;
/// Estimated encoded bytes per reply, safely under the 1 MiB frame limit.
const BUDGET: usize = 768 * 1024;
/// The part of it that comments leave for their reactions and the activity.
const REST: usize = 192 * 1024;
/// Generous per-row overhead estimates: ids, field names and numbers.
const COMMENT_BYTES: usize = 256;
const REACTION_BYTES: usize = 192;
const ACTIVITY_BYTES: usize = 192;

/// Takes `cost` from `budget`; false when it does not fit.
fn spend(budget: &mut usize, cost: usize) -> bool {
    budget
        .checked_sub(cost)
        .map(|left| *budget = left)
        .is_some()
}

/// `History` for `issue` as `view`'s member may read it: empty when they cannot see it. With
/// `before`, only the comments older than that one.
pub(crate) async fn load(
    tx: &mut Tx,
    view: &View,
    issue: IssueId,
    before: Option<CommentId>,
) -> Result<ServerMessage, DbError> {
    let project = sqlx::query_scalar!(
        "SELECT project_id FROM issues WHERE id = $1",
        issue.as_uuid()
    )
    .fetch_optional(&mut **tx)
    .await?
    .map(ProjectId::from_uuid);
    let Some(project) = project.filter(|&project| view.sees_project(project)) else {
        return Ok(ServerMessage::History {
            issue,
            comments: Vec::new(),
            reactions: Vec::new(),
            activity: Vec::new(),
            complete: true,
            before,
            older: None,
            cut: false,
        });
    };
    let mut budget = BUDGET - REST;
    let (comments, older) = comments(tx, issue, before, &mut budget).await?;
    budget += REST;
    let (reactions, all_reactions) = reactions(tx, issue, project, &comments, &mut budget).await?;
    let (activity, all_activity) = if before.is_some() {
        (Vec::new(), true)
    } else {
        activity(tx, issue, &mut budget).await?
    };
    Ok(ServerMessage::History {
        issue,
        comments,
        reactions,
        activity,
        complete: older.is_none() && all_reactions && all_activity,
        before,
        older,
        cut: !(all_reactions && all_activity),
    })
}

/// Newest comments that fit, oldest first, and the oldest of them when some were left out.
async fn comments(
    tx: &mut Tx,
    issue: IssueId,
    before: Option<CommentId>,
    budget: &mut usize,
) -> Result<(Vec<CommentRow>, Option<CommentId>), DbError> {
    let records = sqlx::query_as!(
        CommentRecord,
        r#"SELECT id, issue_id, project_id, author_id, parent_id, body_md,
               (extract(epoch FROM created_at) * 1000)::bigint AS "created_ms!",
               edited_at IS NOT NULL AS "edited!", archived_at IS NOT NULL AS "archived!"
           FROM comments
           WHERE issue_id = $1 AND ($2::uuid IS NULL OR (created_at, id) <
               (SELECT created_at, id FROM comments WHERE id = $2 AND issue_id = $1))
           ORDER BY created_at DESC, id DESC LIMIT 501"#,
        issue.as_uuid(),
        before.map(CommentId::as_uuid)
    )
    .fetch_all(&mut **tx)
    .await?;
    let mut complete = true;
    let mut rows = Vec::with_capacity(records.len());
    for row in records.into_iter().map(CommentRow::from) {
        if rows.len() == COMMENTS_MAX || !spend(budget, row.body_md.len() + COMMENT_BYTES) {
            complete = false;
            break;
        }
        rows.push(row);
    }
    rows.reverse();
    let older = rows.first().filter(|_| !complete).map(|row| row.id);
    Ok((rows, older))
}

async fn reactions(
    tx: &mut Tx,
    issue: IssueId,
    project: ProjectId,
    comments: &[CommentRow],
    budget: &mut usize,
) -> Result<(Vec<ReactionRow>, bool), DbError> {
    let ids: Vec<Uuid> = comments.iter().map(|c| c.id.as_uuid()).collect();
    let found = sqlx::query!(
        "SELECT comment_id, user_id, reaction FROM comment_reactions \
         WHERE comment_id = ANY($1) ORDER BY created_at",
        &ids
    )
    .fetch_all(&mut **tx)
    .await?;
    let mut rows = Vec::with_capacity(found.len());
    for reaction in found {
        if !spend(budget, REACTION_BYTES) {
            return Ok((rows, false));
        }
        rows.push(ReactionRow {
            comment: CommentId::from_uuid(reaction.comment_id),
            issue,
            project,
            user: UserId::from_uuid(reaction.user_id),
            reaction: db::reaction(&reaction.reaction)?,
            on: true,
        });
    }
    Ok((rows, true))
}

/// Newest activity that fits, oldest first.
async fn activity(
    tx: &mut Tx,
    issue: IssueId,
    budget: &mut usize,
) -> Result<(Vec<ActivityRow>, bool), DbError> {
    let found = sqlx::query!(
        r#"SELECT actor_id, field, old_value, new_value,
               (extract(epoch FROM created_at) * 1000)::bigint AS "at_ms!"
           FROM activity WHERE issue_id = $1 ORDER BY created_at DESC, id DESC LIMIT 1001"#,
        issue.as_uuid()
    )
    .fetch_all(&mut **tx)
    .await?;
    let mut complete = true;
    let mut rows = Vec::with_capacity(found.len());
    for entry in found {
        let text = entry.old_value.as_ref().map_or(0, String::len)
            + entry.new_value.as_ref().map_or(0, String::len);
        if rows.len() == ACTIVITY_MAX || !spend(budget, text + ACTIVITY_BYTES) {
            complete = false;
            break;
        }
        rows.push(ActivityRow {
            actor: entry.actor_id.map(UserId::from_uuid),
            field: db::activity_field(&entry.field),
            old: entry.old_value,
            new: entry.new_value,
            at_ms: entry.at_ms,
        });
    }
    rows.reverse();
    Ok((rows, complete))
}
