//! Polls, messages sent later, reminders and channel groups, as they are read, and the job that
//! sends and reminds when it is time.
use std::collections::HashMap;

use domain::{ChannelId, MessageId, UserId, WorkspaceId};
use protocol::{
    Change, ChannelLayoutRow, Mutation, Op, Poll, PollOption, ReminderRow, Row, ScheduledMessageRow,
};
use sqlx::PgPool;
use uuid::Uuid;

use super::{notice_rows, user_ids};
use crate::{
    calls,
    db::{self, DbError, Tx},
    mutate::{self, MutationError},
    sync::Hub,
};

/// The polls of these messages, with every name: a view takes out those of a secret one.
pub(super) async fn polls(tx: &mut Tx, ids: &[Uuid]) -> Result<HashMap<Uuid, Poll>, DbError> {
    let found = sqlx::query!(
        r#"SELECT message_id, options, many, secret, closed_at IS NOT NULL AS "closed!",
               (extract(epoch FROM ends_at) * 1000)::bigint AS ends_ms
           FROM polls WHERE message_id = ANY($1)"#,
        ids
    )
    .fetch_all(&mut **tx)
    .await?;
    let mut polls: HashMap<Uuid, Poll> = (found.into_iter())
        .map(|poll| {
            let options = poll.options.into_iter().map(|text| PollOption {
                text,
                votes: 0,
                users: Vec::new(),
            });
            let options = options.collect();
            let poll_row = Poll {
                options,
                many: poll.many,
                secret: poll.secret,
                ends_ms: poll.ends_ms,
                closed: poll.closed,
                voters: 0,
            };
            (poll.message_id, poll_row)
        })
        .collect();
    if polls.is_empty() {
        return Ok(polls);
    }
    let votes = sqlx::query!(
        r#"SELECT message_id, option, array_agg(user_id ORDER BY voted_at, user_id) AS "users!"
           FROM poll_votes WHERE message_id = ANY($1) GROUP BY message_id, option"#,
        ids
    )
    .fetch_all(&mut **tx)
    .await?;
    for vote in votes {
        let options = polls
            .get_mut(&vote.message_id)
            .map(|poll| &mut poll.options);
        let at = usize::try_from(vote.option).map_err(|_| DbError::Stored("vote"))?;
        if let Some(option) = options.and_then(|options| options.get_mut(at)) {
            option.votes = u32::try_from(vote.users.len()).unwrap_or(u32::MAX);
            option.users = user_ids(vote.users);
        }
    }
    let counted = sqlx::query!(
        r#"SELECT message_id, count(DISTINCT user_id) AS "voters!" FROM poll_votes
           WHERE message_id = ANY($1) GROUP BY message_id"#,
        ids
    )
    .fetch_all(&mut **tx)
    .await?;
    for row in counted {
        if let Some(poll) = polls.get_mut(&row.message_id) {
            poll.voters = u32::try_from(row.voters).unwrap_or(u32::MAX);
        }
    }
    Ok(polls)
}

/// What `user` has waiting to be sent, or `only` one of it.
pub(crate) async fn scheduled(
    tx: &mut Tx,
    user: UserId,
    only: Option<MessageId>,
) -> Result<Vec<ScheduledMessageRow>, DbError> {
    let found = sqlx::query!(
        r#"SELECT id, channel_id, thread_id, body, mentions, failed,
               (extract(epoch FROM send_at) * 1000)::bigint AS "send_ms!"
           FROM scheduled_messages
           WHERE user_id = $1 AND ($2::uuid IS NULL OR id = $2) ORDER BY send_at"#,
        user.as_uuid(),
        only.map(MessageId::as_uuid)
    )
    .fetch_all(&mut **tx)
    .await?;
    let rows = found.into_iter().map(|row| ScheduledMessageRow {
        id: MessageId::from_uuid(row.id),
        user,
        channel: ChannelId::from_uuid(row.channel_id),
        thread: row.thread_id.map(MessageId::from_uuid),
        text: row.body,
        mentions: user_ids(row.mentions),
        send_ms: row.send_ms,
        failed: row.failed,
        removed: false,
    });
    Ok(rows.collect())
}

/// What only `me` gets of all this, for a snapshot.
pub(super) async fn own_rows(tx: &mut Tx, me: UserId) -> Result<Vec<Row>, DbError> {
    let mut rows: Vec<Row> = (scheduled(tx, me, None).await?.into_iter())
        .map(Row::ScheduledMessage)
        .collect();
    let reminders = sqlx::query!(
        r#"SELECT r.message_id, m.channel_id,
               (extract(epoch FROM r.remind_at) * 1000)::bigint AS "at_ms!"
           FROM reminders r JOIN messages m ON m.id = r.message_id
           WHERE r.user_id = $1 AND m.deleted_at IS NULL"#,
        me.as_uuid()
    )
    .fetch_all(&mut **tx)
    .await?;
    rows.extend(reminders.into_iter().map(|row| {
        Row::Reminder(ReminderRow {
            message: MessageId::from_uuid(row.message_id),
            channel: ChannelId::from_uuid(row.channel_id),
            user: me,
            at_ms: row.at_ms,
            removed: false,
        })
    }));
    let layout = sqlx::query_scalar!(
        "SELECT layout FROM channel_layouts WHERE user_id = $1",
        me.as_uuid()
    )
    .fetch_optional(&mut **tx)
    .await?;
    if let Some(layout) = layout {
        let layout = serde_json::from_value(layout).map_err(|_| DbError::Stored("layout"))?;
        rows.push(Row::ChannelLayout(ChannelLayoutRow { user: me, layout }));
    }
    Ok(rows)
}

/// Has the job look at what waits at `at_ms`.
pub(crate) async fn look_at(
    tx: &mut Tx,
    workspace: WorkspaceId,
    at_ms: i64,
) -> Result<(), DbError> {
    sqlx::query!(
        "INSERT INTO jobs (id, workspace_id, kind, run_at) \
         VALUES ($1, $2, 'later', to_timestamp($3::bigint::float8 / 1000)) \
         ON CONFLICT (workspace_id, kind) DO UPDATE \
             SET run_at = least(jobs.run_at, EXCLUDED.run_at)",
        Uuid::now_v7(),
        workspace.as_uuid(),
        at_ms
    )
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// Sends the messages whose time has come and reminds of others, then sets when to look again.
/// `hub` tells the open apps.
pub(crate) async fn run_due(
    pool: &PgPool,
    hub: Option<&Hub>,
    workspace: WorkspaceId,
) -> Result<(), DbError> {
    for (id, user) in due(pool, workspace).await? {
        send(pool, hub, workspace, (id, user)).await?;
    }
    let writer = match hub {
        Some(hub) => Some(hub.writer_soon(workspace).await?),
        None => None,
    };
    let mut tx = db::begin_write(pool, workspace).await?;
    let changes = remind(&mut tx, workspace).await?;
    sqlx::query!(
        "UPDATE jobs SET run_at = COALESCE( \
             least((SELECT min(send_at) FROM scheduled_messages WHERE NOT failed), \
                   (SELECT min(remind_at) FROM reminders)), now() + interval '1 day') \
         WHERE workspace_id = $1 AND kind = 'later'",
        workspace.as_uuid()
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    if let Some(writer) = writer {
        writer.publish(changes);
    }
    Ok(())
}

/// The messages whose time has come, in the order they were to go.
async fn due(pool: &PgPool, workspace: WorkspaceId) -> Result<Vec<(MessageId, UserId)>, DbError> {
    let mut tx = db::begin_read(pool, workspace).await?;
    let found = sqlx::query!(
        "SELECT id, user_id FROM scheduled_messages \
         WHERE send_at <= now() AND NOT failed ORDER BY send_at, id"
    )
    .fetch_all(&mut *tx)
    .await?;
    tx.commit().await?;
    let due = (found.into_iter())
        .map(|row| (MessageId::from_uuid(row.id), UserId::from_uuid(row.user_id)));
    Ok(due.collect())
}

/// The message as it waits now. `None` when its author has sent it, taken it back or put it off
/// since it was found due.
async fn still_due(
    pool: &PgPool,
    workspace: WorkspaceId,
    (id, user): (MessageId, UserId),
) -> Result<Option<ScheduledMessageRow>, DbError> {
    let mut tx = db::begin_read(pool, workspace).await?;
    let row = scheduled(&mut tx, user, Some(id)).await?.pop();
    let now_ms = calls::clock(&mut tx).await?;
    tx.commit().await?;
    Ok(row.filter(|row| !row.failed && row.send_ms <= now_ms))
}

/// Writes the message as its author would now, under every rule there is; the same write takes it
/// from those that wait. One that may not be written any more stays, marked.
async fn send(
    pool: &PgPool,
    hub: Option<&Hub>,
    workspace: WorkspaceId,
    (id, user): (MessageId, UserId),
) -> Result<(), DbError> {
    let writer = match hub {
        Some(hub) => Some(hub.writer_soon(workspace).await?),
        None => None,
    };
    // Read only now that nobody else writes.
    let Some(due) = still_due(pool, workspace, (id, user)).await? else {
        return Ok(());
    };
    let mutation = Mutation {
        id: Uuid::now_v7(),
        op: Op::PostMessage {
            id,
            channel: due.channel,
            thread: due.thread,
            text: due.text.clone(),
            mentions: due.mentions.clone(),
            files: Vec::new(),
            card: None,
            share: None,
            reply_to: None,
            quiet: false,
            shout: None,
        },
    };
    let changes = match mutate::apply(pool, workspace, user, None, mutation).await {
        Ok(applied) => applied.changes,
        Err(MutationError::Rejected(_)) => fail(pool, workspace, due).await?,
        Err(MutationError::Db(error)) => return Err(error),
    };
    if let Some(writer) = writer {
        writer.publish(changes);
    }
    Ok(())
}

async fn fail(
    pool: &PgPool,
    workspace: WorkspaceId,
    due: ScheduledMessageRow,
) -> Result<Vec<Change>, DbError> {
    let mut tx = db::begin_write(pool, workspace).await?;
    let id = due.id.as_uuid();
    sqlx::query!(
        "UPDATE scheduled_messages SET failed = true WHERE id = $1",
        id
    )
    .execute(&mut *tx)
    .await?;
    let row = Row::ScheduledMessage(ScheduledMessageRow {
        failed: true,
        ..due
    });
    let sync_id = db::log_change(&mut tx, workspace, None, None, &row, id, "update").await?;
    tx.commit().await?;
    Ok(vec![Change { sync_id, row }])
}

/// Puts the messages people asked to be told of in their Activity, unread, and drops those that
/// were deleted since.
async fn remind(tx: &mut Tx, workspace: WorkspaceId) -> Result<Vec<Change>, DbError> {
    let due = sqlx::query!(
        r#"WITH due AS (DELETE FROM reminders WHERE remind_at <= now()
                        RETURNING user_id, message_id,
                            (extract(epoch FROM remind_at) * 1000)::bigint AS at_ms)
           SELECT due.user_id, due.message_id, due.at_ms AS "at_ms!", m.channel_id, m.author_id,
               m.deleted_at IS NOT NULL AS "deleted!"
           FROM due JOIN messages m ON m.id = due.message_id ORDER BY due.at_ms"#
    )
    .fetch_all(&mut **tx)
    .await?;
    let mut changes = Vec::with_capacity(due.len() * 2);
    for row in due {
        let user = UserId::from_uuid(row.user_id);
        let mut rows = vec![(
            row.message_id,
            Row::Reminder(ReminderRow {
                message: MessageId::from_uuid(row.message_id),
                channel: ChannelId::from_uuid(row.channel_id),
                user,
                at_ms: row.at_ms,
                removed: true,
            }),
        )];
        if !row.deleted {
            // One entry for a message: an older one about it comes back as the reminder.
            let notice = sqlx::query_scalar!(
                "INSERT INTO notifications (id, workspace_id, user_id, kind, message_id, actor_id) \
                 VALUES ($1, $2, $3, 'reminder', $4, $5) \
                 ON CONFLICT (message_id, user_id) WHERE message_id IS NOT NULL DO UPDATE \
                     SET kind = 'reminder', read_at = NULL, created_at = now(), mail_at = NULL \
                 RETURNING id",
                Uuid::now_v7(),
                workspace.as_uuid(),
                row.user_id,
                row.message_id,
                row.author_id
            )
            .fetch_one(&mut **tx)
            .await?;
            let notices = notice_rows(tx, user, Some(&[notice])).await?.into_iter();
            rows.extend(notices.map(|row| (row.id.as_uuid(), Row::ChatNotice(row))));
        }
        for (id, row) in rows {
            let sync_id = db::log_change(tx, workspace, None, None, &row, id, "update").await?;
            changes.push(Change { sync_id, row });
        }
    }
    Ok(changes)
}
