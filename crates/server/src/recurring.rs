//! Recurring issues: the nightly run turns each due template into issues.
use domain::{Day, IssueId, ProjectId, UserId, WorkflowStateId, WorkspaceId, recurrence_due};
use uuid::Uuid;

use crate::{
    db::{self, DbError, Tx},
    order,
};

/// One live recurrence with its template, as the run reads them. The template's text is left out: many
/// may share a long one, and all of them are held at once.
struct Due {
    id: Uuid,
    project_id: Uuid,
    every_days: i32,
    next_on: i32,
    title: String,
    name: String,
    template: Uuid,
    issue_type: String,
    priority: i16,
    labels: Vec<Uuid>,
    estimate: Option<i16>,
    created_by: Uuid,
    /// The project's.
    archived: bool,
}

/// Makes the issues due by `today` for every live recurrence of the transaction's workspace,
/// then moves each recurrence past them. One issue per recurrence and day (a unique index), so
/// running it twice makes nothing twice. A project with no Todo state waits for the next run. An
/// archived project gets none, and still moves on: restoring it brings no pile of missed issues.
pub(crate) async fn make_due(
    tx: &mut Tx,
    workspace: WorkspaceId,
    today: Day,
) -> Result<(), DbError> {
    let due = sqlx::query_as!(
        Due,
        r#"SELECT r.id, r.project_id, r.every_days, r.next_on - DATE '1970-01-01' AS "next_on!",
               t.title, t.name, t.id AS template, t.issue_type, t.priority, t.labels,
               t.estimate, t.created_by, p.archived_at IS NOT NULL AS "archived!"
           FROM recurring_issues r JOIN issue_templates t ON t.id = r.template_id
               JOIN projects p ON p.id = r.project_id
           WHERE r.archived_at IS NULL AND t.archived_at IS NULL
             AND r.next_on <= DATE '1970-01-01' + $1::integer
           ORDER BY r.next_on, r.id
           FOR UPDATE OF r"#,
        today.days()
    )
    .fetch_all(&mut **tx)
    .await?;
    for repeat in due {
        sqlx::query!("SAVEPOINT repeat").execute(&mut **tx).await?;
        match make(tx, workspace, today, &repeat).await {
            // One that cannot be made does not keep the others from their issues.
            Err(error) if error.permanent() => {
                tracing::warn!(%error, recurring = %repeat.id, "a repeating task was not made");
                sqlx::query!("ROLLBACK TO SAVEPOINT repeat")
                    .execute(&mut **tx)
                    .await?;
            }
            made => made?,
        }
    }
    Ok(())
}

/// The issues of one recurrence.
async fn make(
    tx: &mut Tx,
    workspace: WorkspaceId,
    today: Day,
    repeat: &Due,
) -> Result<(), DbError> {
    let state = sqlx::query_scalar!(
        "SELECT id FROM workflow_states WHERE project_id = $1 AND category = 'todo' \
             AND archived_at IS NULL ORDER BY sort_key LIMIT 1",
        repeat.project_id
    )
    .fetch_optional(&mut **tx)
    .await?;
    let Some(state) = state else {
        return Ok(());
    };
    let every = u32::try_from(repeat.every_days).unwrap_or(1);
    let (made, next) = recurrence_due(Day::from_days(repeat.next_on), today, every);
    let mut on = Day::from_days(repeat.next_on);
    let made = if repeat.archived { 0 } else { made };
    for _ in 0..made {
        make_one(tx, workspace, repeat, state, on).await?;
        on = on.plus(repeat.every_days);
    }
    let updated = sqlx::query_as!(
        crate::db::RecurringRecord,
        r#"UPDATE recurring_issues SET next_on = DATE '1970-01-01' + $2::integer
               WHERE id = $1
               RETURNING id, project_id, template_id, every_days,
                   next_on - DATE '1970-01-01' AS "next_on!", false AS "archived!""#,
        repeat.id,
        next.days()
    )
    .fetch_one(&mut **tx)
    .await?;
    // The row streams so the page shows the new next day.
    let row = protocol::RecurringRow::try_from(updated)?;
    db::log_change(
        tx,
        workspace,
        Some(ProjectId::from_uuid(repeat.project_id)),
        None,
        &protocol::Row::Recurring(row),
        repeat.id,
        "update",
    )
    .await?;
    Ok(())
}

/// One occurrence of `repeat` on `day`, in `state`, unless it exists already.
async fn make_one(
    tx: &mut Tx,
    workspace: WorkspaceId,
    repeat: &Due,
    state: Uuid,
    day: Day,
) -> Result<(), DbError> {
    let there = sqlx::query_scalar!(
        r#"SELECT EXISTS (
               SELECT 1 FROM issues
               WHERE recurring_id = $1 AND recurring_on = DATE '1970-01-01' + $2::integer
           ) AS "there!""#,
        repeat.id,
        day.days()
    )
    .fetch_one(&mut **tx)
    .await?;
    if there {
        return Ok(());
    }
    let id = Uuid::now_v7();
    let (column, moving) = (WorkflowStateId::from_uuid(state), IssueId::from_uuid(id));
    // The clients connected now read them from the log, like the issue itself.
    let mut moved = Vec::new();
    let sort_key = order::last(tx, workspace, column, moving, &mut moved).await?;
    let title = if repeat.title.trim().is_empty() {
        repeat.name.clone()
    } else {
        repeat.title.clone()
    };
    sqlx::query!(
        r#"WITH numbered AS (
               UPDATE projects SET issue_counter = issue_counter + 1
               WHERE id = $2 RETURNING issue_counter
           )
           INSERT INTO issues (id, workspace_id, project_id, number, title, description_md,
               state_id, type, priority, creator_id, sort_key, estimate_points, recurring_id,
               recurring_on)
           SELECT $1, $3, $2, issue_counter, $4,
               (SELECT description_md FROM issue_templates WHERE id = $5), $6, $7, $8, $9, $10, $11, $12,
               DATE '1970-01-01' + $13::integer
           FROM numbered"#,
        id,
        repeat.project_id,
        workspace.as_uuid(),
        title,
        repeat.template,
        state,
        repeat.issue_type,
        repeat.priority,
        repeat.created_by,
        sort_key.as_str(),
        repeat.estimate,
        repeat.id,
        day.days()
    )
    .execute(&mut **tx)
    .await?;
    for label in &repeat.labels {
        sqlx::query!(
            "INSERT INTO issue_labels (issue_id, label_id, workspace_id, project_id) \
             VALUES ($1, $2, $3, $4) ON CONFLICT DO NOTHING",
            id,
            label,
            workspace.as_uuid(),
            repeat.project_id
        )
        .execute(&mut **tx)
        .await?;
    }
    sqlx::query!(
        "INSERT INTO activity (id, workspace_id, issue_id, actor_id, field) \
         VALUES ($1, (SELECT workspace_id FROM projects WHERE id = $2), $3, $4, 'created')",
        Uuid::now_v7(),
        repeat.project_id,
        id,
        repeat.created_by
    )
    .execute(&mut **tx)
    .await?;
    // Every write is logged for the clients connected now.
    let issue = db::issue(tx, IssueId::from_uuid(id))
        .await?
        .ok_or(DbError::Stored("recurring issue"))?;
    db::log_change(
        tx,
        workspace,
        Some(ProjectId::from_uuid(repeat.project_id)),
        Some(UserId::from_uuid(repeat.created_by)),
        &protocol::Row::Issue(issue),
        id,
        "insert",
    )
    .await?;
    Ok(())
}
