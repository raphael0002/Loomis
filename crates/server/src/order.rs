//! Where issues stand in their columns. Apps choose the sort keys, so one may leave no room for the
//! next: those around it then get new keys.
use domain::{IssueId, ProjectId, SortKey, WorkflowStateId, WorkspaceId};
use protocol::{Change, Row};
use uuid::Uuid;

use crate::db::{self, DbError, Tx};

struct Neighbour {
    id: Uuid,
    project_id: Uuid,
    sort_key: String,
}

/// The key for `moving` at the end of the column `state`.
pub(crate) async fn last(
    tx: &mut Tx,
    workspace: WorkspaceId,
    state: WorkflowStateId,
    moving: IssueId,
    changes: &mut Vec<Change>,
) -> Result<SortKey, DbError> {
    let last = sqlx::query_scalar!(
        "SELECT max(sort_key) FROM issues WHERE state_id = $1",
        state.as_uuid()
    )
    .fetch_one(&mut **tx)
    .await?;
    let last = last.map(stored).transpose()?;
    let sent = SortKey::after(last.as_ref());
    fit(tx, (workspace, state), moving, sent, changes).await
}

/// `sent`, or a shorter key for the same place in the column. The issues around that place get new
/// keys when there is none; `changes` then holds them.
pub(crate) async fn fit(
    tx: &mut Tx,
    (workspace, state): (WorkspaceId, WorkflowStateId),
    moving: IssueId,
    sent: SortKey,
    changes: &mut Vec<Change>,
) -> Result<SortKey, DbError> {
    if !sent.needs_rebalance() {
        return Ok(sent);
    }
    let mut reach = 0;
    loop {
        // One more on each side than get new keys: the two between which all have to fit.
        let limit = i64::try_from(reach + 1).unwrap_or(i64::MAX);
        let mut below = sqlx::query_as!(
            Neighbour,
            "SELECT id, project_id, sort_key FROM issues \
             WHERE state_id = $1 AND id <> $2 AND sort_key <= $3 \
             ORDER BY sort_key DESC, id DESC LIMIT $4",
            state.as_uuid(),
            moving.as_uuid(),
            sent.as_str(),
            limit
        )
        .fetch_all(&mut **tx)
        .await?;
        let mut above = sqlx::query_as!(
            Neighbour,
            "SELECT id, project_id, sort_key FROM issues \
             WHERE state_id = $1 AND id <> $2 AND sort_key > $3 \
             ORDER BY sort_key, id LIMIT $4",
            state.as_uuid(),
            moving.as_uuid(),
            sent.as_str(),
            limit
        )
        .fetch_all(&mut **tx)
        .await?;
        let outer = |side: &mut Vec<Neighbour>| {
            let edge = (side.len() > reach).then(|| side.pop()).flatten();
            edge.map(|edge| stored(edge.sort_key)).transpose()
        };
        let (low, high) = (outer(&mut below)?, outer(&mut above)?);
        let count = below.len() + 1 + above.len();
        let keys = SortKey::fill(low.as_ref(), high.as_ref(), count).unwrap_or_default();
        if keys.is_empty() || keys.iter().any(SortKey::needs_rebalance) {
            if low.is_none() && high.is_none() {
                return Err(DbError::Stored("issue sort key"));
            }
            reach = reach * 4 + 8;
            continue;
        }
        let mut keys = keys.into_iter();
        for neighbour in below.iter().rev() {
            if let Some(key) = keys.next() {
                give(tx, workspace, neighbour, &key, changes).await?;
            }
        }
        let place = keys.next().unwrap_or(sent);
        for (neighbour, key) in above.iter().zip(keys) {
            give(tx, workspace, neighbour, &key, changes).await?;
        }
        return Ok(place);
    }
}

fn stored(key: String) -> Result<SortKey, DbError> {
    SortKey::try_from(key).map_err(|_| DbError::Stored("issue sort key"))
}

async fn give(
    tx: &mut Tx,
    workspace: WorkspaceId,
    to: &Neighbour,
    key: &SortKey,
    changes: &mut Vec<Change>,
) -> Result<(), DbError> {
    if to.sort_key == key.as_str() {
        return Ok(());
    }
    sqlx::query!(
        "UPDATE issues SET sort_key = $2 WHERE id = $1",
        to.id,
        key.as_str()
    )
    .execute(&mut **tx)
    .await?;
    let issue = db::issue(tx, IssueId::from_uuid(to.id)).await?;
    let row = Row::Issue(issue.ok_or(DbError::Stored("issue"))?);
    let project = Some(ProjectId::from_uuid(to.project_id));
    let sync_id = db::log_change(tx, workspace, project, None, &row, to.id, "update").await?;
    changes.push(Change { sync_id, row });
    Ok(())
}
