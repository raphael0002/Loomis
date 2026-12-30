//! Finding messages by their words, their writer, their files and their day. Only the channels
//! whoever asks may read are searched at all.
use axum::{
    Json,
    extract::{Path, State},
};
use domain::{ChannelId, UserId, WorkspaceId};
use protocol::{MessageSearch, MessagesFound, Row};
use uuid::Uuid;

use super::message_rows;
use crate::{
    api::ApiError,
    db::{self, DbError, Tx},
    files::question,
    http::{AppState, Authenticated},
    limit::SEARCHES,
    view::View,
};

/// Messages in an answer.
const FOUND: usize = 30;

/// `POST /workspaces/{workspace}/message-search`. The words come in the body: addresses are
/// logged.
pub(crate) async fn search(
    State(state): State<AppState>,
    session: Authenticated,
    Path(workspace): Path<WorkspaceId>,
    Json(asked): Json<MessageSearch>,
) -> Result<Json<MessagesFound>, ApiError> {
    let _turn = SEARCHES.take(session.user).await.ok_or(ApiError::Busy)?;
    let mut tx = db::begin_read(&state.pool, workspace).await?;
    let view = View::load(&mut tx, session.user, Some(session.id))
        .await?
        .ok_or(ApiError::NotMember)?;
    Ok(Json(find(&mut tx, workspace, &view, &asked).await?))
}

async fn find(
    tx: &mut Tx,
    workspace: WorkspaceId,
    view: &View,
    asked: &MessageSearch,
) -> Result<MessagesFound, DbError> {
    let question = question(tx, &asked.text).await?;
    // Words that say nothing yet find nothing, unless something else narrows it down.
    let narrowed = asked.from.is_some() || asked.files;
    if question.is_none() && !(asked.text.trim().is_empty() && narrowed) {
        return Ok(MessagesFound::default());
    }
    let channels: Vec<Uuid> = (view.channel_reach().into_iter())
        .filter(|channel| asked.channel.is_none_or(|only| only == *channel))
        .map(ChannelId::as_uuid)
        .collect();
    let mut ids = ids(tx, workspace, question.as_deref(), &channels, asked).await?;
    let more = ids.len() > FOUND;
    ids.truncate(FOUND);
    let mut rows: Vec<_> = (message_rows(tx, &ids).await?.into_iter())
        .filter_map(|row| view.shown(Row::Message(row)))
        .filter_map(|row| match row {
            Row::Message(message) => Some(message),
            _ => None,
        })
        .collect();
    rows.sort_by_key(|row| std::cmp::Reverse((row.created_ms, row.number)));
    Ok(MessagesFound {
        messages: rows,
        more,
    })
}

/// The newest first, one more than an answer takes when there are others.
async fn ids(
    tx: &mut Tx,
    workspace: WorkspaceId,
    question: Option<&str>,
    channels: &[Uuid],
    asked: &MessageSearch,
) -> Result<Vec<Uuid>, DbError> {
    // One question for searches with and without words: only a plan made for these values uses
    // the index of words.
    sqlx::query("SET LOCAL plan_cache_mode = force_custom_plan")
        .execute(&mut **tx)
        .await?;
    let found = sqlx::query_scalar!(
        "SELECT m.id FROM messages m \
         WHERE m.channel_id = ANY($2) AND m.deleted_at IS NULL AND m.event IS NULL \
           AND ($1::text IS NULL OR m.id IN \
                (SELECT w.message_id FROM message_words w \
                 WHERE w.workspace_id = $8 AND w.words @@ $1::text::tsquery) \
                -- A forward of what was deleted since has only its own words left.
                AND (m.shared_id IS NULL \
                     OR EXISTS (SELECT FROM messages s \
                                WHERE s.id = m.shared_id AND s.deleted_at IS NULL) \
                     OR (to_tsvector('simple', m.body) || to_tsvector('english', m.body)) \
                        @@ $1::text::tsquery)) \
           AND ($3::uuid IS NULL OR m.author_id = $3) \
           AND (NOT $4 OR EXISTS (SELECT FROM attachments a \
                                  WHERE a.message_id = m.id AND a.archived_at IS NULL)) \
           AND ($5::bigint IS NULL OR m.created_at < to_timestamp($5::bigint / 1000.0)) \
         ORDER BY m.created_at DESC, m.id DESC LIMIT $6 OFFSET $7",
        question,
        channels,
        asked.from.map(UserId::as_uuid),
        asked.files,
        asked.before_ms,
        i64::try_from(FOUND + 1).unwrap_or(i64::MAX),
        i64::from(asked.skip),
        workspace.as_uuid()
    )
    .fetch_all(&mut **tx)
    .await?;
    Ok(found)
}
