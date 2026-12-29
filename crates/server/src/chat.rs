//! Reading chat: messages as they stream, pages of older ones, and what a snapshot holds.
use std::collections::HashMap;

use domain::{
    AttachmentId, ChannelId, ChannelKind, DECISIONS_SHOWN, DELETED_MESSAGE_DAYS, INBOX_MAX,
    IssueId, MESSAGE_PAGE, MessageId, NotificationId, Notify, PINS_MAX, RECENT_MESSAGES, Room,
    Shout, UNSENT_FILE_DAYS, UserId, Writers,
};
use protocol::{
    ChannelMemberRow, ChannelNotifyRow, ChannelReadRow, ChannelRow, ChatNoticeKind, ChatNoticeRow,
    Mark, MessageEvent, MessageFile, MessageReaction, MessageRow, MessageScope, Row,
    SavedMessageRow, ServerMessage, SharedMessage, VoiceNote, encode_row,
};
use uuid::Uuid;

use crate::{
    calls,
    db::{DbError, Tx},
    view::View,
};

pub(crate) mod later;
mod search;

pub(crate) use search::search;

/// Encoded bytes of messages per reply, safely under the 1 MiB frame limit.
const BUDGET: usize = 768 * 1024;
/// Most decisions and messages with a file or a task sent when a channel is opened, besides its
/// pinned messages.
// ponytail: the newest ones; page them too once a channel has more worth listing.
const DETAILS_MAX: i64 = 200;
/// Most messages asked for by id at once.
const EXACTLY_MAX: usize = 50;
/// The newest saved messages a snapshot holds.
const SAVED_MAX: i64 = 500;

pub(crate) fn channel_kind(stored: &str) -> Result<ChannelKind, DbError> {
    match stored {
        "public" => Ok(ChannelKind::Public),
        "private" => Ok(ChannelKind::Private),
        "client" => Ok(ChannelKind::Client),
        "direct" => Ok(ChannelKind::Direct),
        _ => Err(DbError::Stored("channel kind")),
    }
}

pub(crate) const fn channel_kind_sql(kind: ChannelKind) -> &'static str {
    match kind {
        ChannelKind::Public => "public",
        ChannelKind::Private => "private",
        ChannelKind::Client => "client",
        ChannelKind::Direct => "direct",
    }
}

pub(crate) fn notify(stored: &str) -> Result<Notify, DbError> {
    match stored {
        "all" => Ok(Notify::All),
        "mentions" => Ok(Notify::Mentions),
        "nothing" => Ok(Notify::Nothing),
        _ => Err(DbError::Stored("channel notifications")),
    }
}

pub(crate) const fn notify_sql(notify: Notify) -> &'static str {
    match notify {
        Notify::All => "all",
        Notify::Mentions => "mentions",
        Notify::Nothing => "nothing",
    }
}

/// What someone hears about a channel by what is stored: nothing while they `muted` it.
pub(crate) fn hears(stored: &str, muted: bool) -> Result<Notify, DbError> {
    let chosen = notify(stored)?;
    Ok(if muted { Notify::Nothing } else { chosen })
}

pub(crate) fn writers(stored: &str) -> Result<Writers, DbError> {
    match stored {
        "everyone" => Ok(Writers::Everyone),
        "chosen" => Ok(Writers::Chosen),
        _ => Err(DbError::Stored("channel writers")),
    }
}

pub(crate) const fn writers_sql(writers: Writers) -> &'static str {
    match writers {
        Writers::Everyone => "everyone",
        Writers::Chosen => "chosen",
    }
}

fn shout(stored: &str) -> Result<Shout, DbError> {
    match stored {
        "everyone" => Ok(Shout::Everyone),
        "here" => Ok(Shout::Here),
        _ => Err(DbError::Stored("message shout")),
    }
}

pub(crate) const fn shout_sql(shout: Shout) -> &'static str {
    match shout {
        Shout::Everyone => "everyone",
        Shout::Here => "here",
    }
}

pub(crate) fn event(stored: &str) -> MessageEvent {
    match stored {
        "pin" => MessageEvent::Pin,
        "call" => MessageEvent::Call,
        _ => MessageEvent::Unknown,
    }
}

fn mark(by: Option<Uuid>, at_ms: Option<i64>) -> Option<Mark> {
    let by = UserId::from_uuid(by?);
    at_ms.map(|at_ms| Mark { by, at_ms })
}

fn user_ids(ids: Vec<Uuid>) -> Vec<UserId> {
    ids.into_iter().map(UserId::from_uuid).collect()
}

/// A channel as one person stands to it.
pub(crate) struct Standing {
    pub(crate) room: Room,
    pub(crate) creator: UserId,
    pub(crate) archived: bool,
    pub(crate) voice: bool,
    pub(crate) name: String,
    /// Most people in its call, if someone limited that.
    pub(crate) call_places: Option<u8>,
}

/// How `user` stands to `channel`, whether they may read it or not; `None` when there is none.
pub(crate) async fn standing(
    tx: &mut Tx,
    channel: ChannelId,
    user: UserId,
) -> Result<Option<Standing>, DbError> {
    let found = sqlx::query!(
        r#"SELECT c.kind, c.creator_id, c.writers, c.voice, c.name, c.call_places,
               c.archived_at IS NOT NULL AS "archived!", cm.user_id IS NOT NULL AS "member!",
               coalesce(cm.writes, false) AS "chosen!", coalesce(cm.manager, false) AS "manager!",
               EXISTS (SELECT 1 FROM channel_bans b
                       WHERE b.channel_id = c.id AND b.user_id = $2) AS "banned!"
           FROM channels c
           LEFT JOIN channel_members cm ON cm.channel_id = c.id AND cm.user_id = $2
           WHERE c.id = $1"#,
        channel.as_uuid(),
        user.as_uuid()
    )
    .fetch_optional(&mut **tx)
    .await?;
    let Some(found) = found else {
        return Ok(None);
    };
    let creator = UserId::from_uuid(found.creator_id);
    let made = creator == user;
    let room = Room::new(channel_kind(&found.kind)?, found.member)
        .written_by(writers(&found.writers)?, found.chosen || made)
        .managed(found.manager || made)
        .banned(found.banned);
    Ok(Some(Standing {
        room,
        creator,
        archived: found.archived,
        voice: found.voice,
        name: found.name,
        call_places: call_places(found.call_places)?,
    }))
}

/// A channel's name where anyone who may read the audit log sees it.
pub(crate) fn called(kind: ChannelKind, name: &str) -> String {
    match kind {
        ChannelKind::Public => format!("#{name}"),
        ChannelKind::Private => "a private channel".to_owned(),
        ChannelKind::Client => "a client channel".to_owned(),
        ChannelKind::Direct => "a direct message".to_owned(),
    }
}

fn call_places(stored: Option<i16>) -> Result<Option<u8>, DbError> {
    let places = stored.map(u8::try_from).transpose();
    places.map_err(|_| DbError::Stored("call places"))
}

/// These messages as they stream, by number: a deleted one, and what passes on a deleted one,
/// without what it said. Lines about what happened are not counted as answers.
pub(crate) async fn message_rows(tx: &mut Tx, ids: &[Uuid]) -> Result<Vec<MessageRow>, DbError> {
    let found = sqlx::query!(
        r#"SELECT m.id, m.channel_id, m.author_id, m.number, m.thread_id, m.body, m.card_id,
               (extract(epoch FROM m.created_at) * 1000)::bigint AS "created_ms!",
               (extract(epoch FROM m.edited_at) * 1000)::bigint AS edited_ms,
               m.deleted_at IS NOT NULL AS "deleted!",
               m.pinned_by, (extract(epoch FROM m.pinned_at) * 1000)::bigint AS pinned_ms,
               m.decided_by, (extract(epoch FROM m.decided_at) * 1000)::bigint AS decided_ms,
               s.id AS "shared_id?", s.channel_id AS "shared_channel?",
               s.author_id AS "shared_author?", m.shared_body,
               (extract(epoch FROM s.created_at) * 1000)::bigint AS shared_ms,
               m.reply_to, m.shout, m.event,
               ARRAY(SELECT user_id FROM message_mentions WHERE message_id = m.id
                     ORDER BY user_id) AS "mentions!",
               (SELECT count(*) FROM messages a
                WHERE a.thread_id = m.id AND a.deleted_at IS NULL
                  AND a.event IS NULL) AS "replies!",
               (SELECT (extract(epoch FROM max(a.created_at)) * 1000)::bigint FROM messages a
                WHERE a.thread_id = m.id AND a.deleted_at IS NULL
                  AND a.event IS NULL) AS last_reply_ms,
               ARRAY(SELECT a.author_id FROM messages a
                     WHERE a.thread_id = m.id AND a.deleted_at IS NULL AND a.event IS NULL
                     GROUP BY a.author_id ORDER BY min(a.number) LIMIT 5) AS "repliers!"
           FROM messages m
           LEFT JOIN messages s ON s.id = m.shared_id AND s.deleted_at IS NULL
           WHERE m.id = ANY($1) ORDER BY m.number"#,
        ids
    )
    .fetch_all(&mut **tx)
    .await?;
    let shown: Vec<Uuid> = (ids.iter().copied())
        .chain(found.iter().filter_map(|m| m.shared_id))
        .collect();
    // Of a message and of those that pass it on, so nobody's are taken out of the map.
    let files = files(tx, &shown).await?;
    let files = |message: &Uuid| files.get(message).cloned().unwrap_or_default();
    let mut reactions = reactions(tx, ids).await?;
    let mut calls = calls::records(tx, ids).await?;
    let mut polls = later::polls(tx, ids).await?;
    let rows = found.into_iter().map(|m| {
        let shared = m.shared_id.zip(m.shared_channel).zip(m.shared_author);
        let row = MessageRow {
            id: MessageId::from_uuid(m.id),
            channel: ChannelId::from_uuid(m.channel_id),
            author: UserId::from_uuid(m.author_id),
            number: m.number,
            text: m.body,
            thread: m.thread_id.map(MessageId::from_uuid),
            reply_to: m.reply_to.map(MessageId::from_uuid),
            shout: m.shout.as_deref().map(shout).transpose()?,
            event: m.event.as_deref().map(event),
            call: calls.remove(&m.id).map(Box::new),
            poll: polls.remove(&m.id).map(Box::new),
            created_ms: m.created_ms,
            edited_ms: m.edited_ms,
            deleted: m.deleted,
            mentions: user_ids(m.mentions),
            files: files(&m.id),
            card: m.card_id.map(IssueId::from_uuid),
            shared: shared.map(|((id, channel), author)| SharedMessage {
                files: files(&id),
                created_ms: m.shared_ms,
                id: MessageId::from_uuid(id),
                channel: ChannelId::from_uuid(channel),
                author: UserId::from_uuid(author),
                text: m.shared_body.unwrap_or_default(),
            }),
            pinned: mark(m.pinned_by, m.pinned_ms),
            decided: mark(m.decided_by, m.decided_ms),
            reactions: reactions.remove(&m.id).unwrap_or_default(),
            replies: u32::try_from(m.replies).unwrap_or(u32::MAX),
            repliers: user_ids(m.repliers),
            last_reply_ms: m.last_reply_ms,
        };
        Ok(if row.deleted { row.emptied() } else { row })
    });
    rows.collect()
}

async fn files(tx: &mut Tx, ids: &[Uuid]) -> Result<HashMap<Uuid, Vec<MessageFile>>, DbError> {
    let found = sqlx::query!(
        r#"SELECT id, message_id AS "message_id!", filename, size, mime,
                  voice_ms, voice_bars FROM attachments
           WHERE message_id = ANY($1) ORDER BY message_id, place"#,
        ids
    )
    .fetch_all(&mut **tx)
    .await?;
    let mut files: HashMap<Uuid, Vec<MessageFile>> = HashMap::new();
    for file in found {
        files.entry(file.message_id).or_default().push(MessageFile {
            id: AttachmentId::from_uuid(file.id),
            name: file.filename,
            size: u64::try_from(file.size).map_err(|_| DbError::Stored("attachment size"))?,
            mime: file.mime,
            voice: (file.voice_ms.zip(file.voice_bars))
                .map(|(ms, bars)| -> Result<_, DbError> {
                    let ms = u32::try_from(ms).map_err(|_| DbError::Stored("voice message"))?;
                    Ok(VoiceNote { ms, bars })
                })
                .transpose()?,
        });
    }
    Ok(files)
}

async fn reactions(
    tx: &mut Tx,
    ids: &[Uuid],
) -> Result<HashMap<Uuid, Vec<MessageReaction>>, DbError> {
    let found = sqlx::query!(
        r#"SELECT message_id, emoji, array_agg(user_id ORDER BY created_at) AS "users!"
           FROM message_reactions WHERE message_id = ANY($1)
           GROUP BY message_id, emoji ORDER BY message_id, min(created_at)"#,
        ids
    )
    .fetch_all(&mut **tx)
    .await?;
    let mut reactions: HashMap<Uuid, Vec<MessageReaction>> = HashMap::new();
    for reaction in found {
        let on = reactions.entry(reaction.message_id).or_default();
        on.push(MessageReaction {
            emoji: reaction.emoji,
            users: user_ids(reaction.users),
        });
    }
    Ok(reactions)
}

/// `user`'s Activity about messages, the newest first, or `only` some of it. What is about a
/// deleted message has left it.
pub(crate) async fn notice_rows(
    tx: &mut Tx,
    user: UserId,
    only: Option<&[Uuid]>,
) -> Result<Vec<ChatNoticeRow>, DbError> {
    let found = sqlx::query!(
        r#"SELECT n.id, n.kind, n.actor_id AS "actor_id!", m.id AS message_id, m.channel_id,
               m.number, m.thread_id, n.read_at IS NOT NULL AS "read!",
               (extract(epoch FROM n.created_at) * 1000)::bigint AS "created_ms!"
           FROM notifications n JOIN messages m ON m.id = n.message_id
           WHERE n.user_id = $1 AND m.deleted_at IS NULL
             AND ($2::uuid[] IS NULL OR n.id = ANY($2))
           ORDER BY n.created_at DESC LIMIT $3"#,
        user.as_uuid(),
        only,
        i64::try_from(INBOX_MAX).unwrap_or(i64::MAX)
    )
    .fetch_all(&mut **tx)
    .await?;
    let rows = found.into_iter().map(|notice| ChatNoticeRow {
        id: NotificationId::from_uuid(notice.id),
        user,
        kind: match notice.kind.as_str() {
            "mention" => ChatNoticeKind::Mention,
            "reply" => ChatNoticeKind::Reply,
            "shout" => ChatNoticeKind::Shout,
            "missed_call" => ChatNoticeKind::MissedCall,
            "reminder" => ChatNoticeKind::Reminder,
            _ => ChatNoticeKind::Unknown,
        },
        channel: ChannelId::from_uuid(notice.channel_id),
        message: MessageId::from_uuid(notice.message_id),
        number: notice.number,
        thread: notice.thread_id.map(MessageId::from_uuid),
        actor: UserId::from_uuid(notice.actor_id),
        created_ms: notice.created_ms,
        read: notice.read,
    });
    Ok(rows.collect())
}

/// Every channel, or `only` one, as they stream; the caller passes each through a view.
pub(crate) async fn channel_rows(
    tx: &mut Tx,
    only: Option<ChannelId>,
) -> Result<Vec<ChannelRow>, DbError> {
    let found = sqlx::query!(
        r#"SELECT id, kind, name, topic, creator_id, writers, voice, call_places,
               archived_at IS NOT NULL AS "archived!",
               (extract(epoch FROM created_at) * 1000)::bigint AS "created_ms!"
           FROM channels WHERE $1::uuid IS NULL OR id = $1 ORDER BY created_at"#,
        only.map(ChannelId::as_uuid)
    )
    .fetch_all(&mut **tx)
    .await?;
    let rows = found.into_iter().map(|channel| {
        Ok(ChannelRow {
            id: ChannelId::from_uuid(channel.id),
            kind: channel_kind(&channel.kind)?,
            name: channel.name,
            topic: channel.topic,
            creator: Some(UserId::from_uuid(channel.creator_id)),
            created_ms: channel.created_ms,
            archived: channel.archived,
            writers: writers(&channel.writers)?,
            voice: channel.voice,
            call_places: call_places(channel.call_places)?,
        })
    });
    rows.collect()
}

/// What `user` hears about `channel`, as it streams to them; `None` when they are not in it.
pub(crate) async fn notify_row(
    tx: &mut Tx,
    channel: ChannelId,
    user: UserId,
) -> Result<Option<ChannelNotifyRow>, DbError> {
    let found = sqlx::query!(
        "SELECT notify, rings_off, \
             (extract(epoch FROM muted_until) * 1000)::bigint AS muted_until_ms \
         FROM channel_members WHERE channel_id = $1 AND user_id = $2",
        channel.as_uuid(),
        user.as_uuid()
    )
    .fetch_optional(&mut **tx)
    .await?;
    let row = found.map(|found| {
        Ok(ChannelNotifyRow {
            channel,
            user,
            notify: notify(&found.notify)?,
            muted_until_ms: found.muted_until_ms,
            rings_off: found.rings_off,
        })
    });
    row.transpose()
}

/// How far others were told that someone read a channel, where that is less than they read: they
/// appeared offline.
pub(crate) async fn untold(
    tx: &mut Tx,
    me: UserId,
) -> Result<HashMap<(ChannelId, UserId), i64>, DbError> {
    let rows = sqlx::query!(
        r#"SELECT channel_id, user_id, told_up_to AS "told_up_to!"
           FROM channel_members WHERE told_up_to IS NOT NULL AND user_id <> $1"#,
        me.as_uuid()
    )
    .fetch_all(&mut **tx)
    .await?;
    let told = rows.into_iter().map(|row| {
        let of = (
            ChannelId::from_uuid(row.channel_id),
            UserId::from_uuid(row.user_id),
        );
        (of, row.told_up_to)
    });
    Ok(told.collect())
}

/// Chat in a snapshot: every channel with its people, the newest messages of those the member is
/// in, and their own reading, settings, saved messages and Activity. The caller passes each row
/// through the view.
pub(crate) async fn snapshot(tx: &mut Tx, view: &View) -> Result<Vec<Row>, DbError> {
    let channels = channel_rows(tx, None).await?;
    let mut rows: Vec<Row> = channels.into_iter().map(Row::Channel).collect();
    let me = view.user();
    // Others see how far someone has read, not that they marked it unread nor what they read while
    // they appeared offline.
    let people = sqlx::query!(
        r#"SELECT channel_id, user_id, notify, rings_off, writes, manager,
               CASE WHEN user_id = $1 THEN read_up_to
                    ELSE coalesce(told_up_to, greatest(read_up_to, seen_up_to))
               END AS "read_up_to!",
               (extract(epoch FROM muted_until) * 1000)::bigint AS muted_until_ms
           FROM channel_members ORDER BY channel_id, user_id"#,
        me.as_uuid()
    )
    .fetch_all(&mut **tx)
    .await?;
    for person in people {
        let channel = ChannelId::from_uuid(person.channel_id);
        let user = UserId::from_uuid(person.user_id);
        rows.push(Row::ChannelMember(ChannelMemberRow {
            channel,
            user,
            removed: false,
            writes: person.writes,
            manager: person.manager,
        }));
        rows.push(Row::ChannelRead(ChannelReadRow {
            channel,
            user,
            up_to: person.read_up_to,
            back: false,
        }));
        rows.push(Row::ChannelNotify(ChannelNotifyRow {
            channel,
            user,
            notify: notify(&person.notify)?,
            muted_until_ms: person.muted_until_ms,
            rings_off: person.rings_off,
        }));
    }
    let recent = sqlx::query_scalar!(
        r#"SELECT recent.id AS "id!" FROM channel_members cm
           JOIN channels c ON c.workspace_id = cm.workspace_id AND c.id = cm.channel_id
           CROSS JOIN LATERAL (
               SELECT m.id FROM messages m
               WHERE m.workspace_id = c.workspace_id AND m.channel_id = c.id
                 AND m.thread_id IS NULL
               ORDER BY m.number DESC LIMIT $2) recent
           WHERE cm.user_id = $1 AND c.archived_at IS NULL"#,
        me.as_uuid(),
        RECENT_MESSAGES
    )
    .fetch_all(&mut **tx)
    .await?;
    let messages = message_rows(tx, &recent).await?;
    rows.extend(messages.into_iter().map(Row::Message));
    let saved = sqlx::query!(
        r#"SELECT s.message_id, m.channel_id,
               (extract(epoch FROM s.saved_at) * 1000)::bigint AS "saved_ms!"
           FROM saved_messages s JOIN messages m ON m.id = s.message_id
           WHERE s.user_id = $1 AND m.deleted_at IS NULL ORDER BY s.saved_at DESC LIMIT $2"#,
        me.as_uuid(),
        SAVED_MAX
    )
    .fetch_all(&mut **tx)
    .await?;
    rows.extend(saved.into_iter().map(|saved| {
        Row::SavedMessage(SavedMessageRow {
            message: MessageId::from_uuid(saved.message_id),
            channel: ChannelId::from_uuid(saved.channel_id),
            user: me,
            saved_ms: saved.saved_ms,
            removed: false,
        })
    }));
    let notices = notice_rows(tx, me, None).await?;
    rows.extend(notices.into_iter().map(Row::ChatNotice));
    rows.push(Row::RingsFrom(calls::rings_from_row(tx, me).await?));
    rows.extend(later::own_rows(tx, me).await?);
    Ok(rows)
}

/// The messages `scope` asks for, as far as `view`'s member may read them; `None` for a scope
/// this server does not know.
pub(crate) async fn load(
    tx: &mut Tx,
    view: &View,
    scope: MessageScope,
    before: Option<i64>,
) -> Result<Option<ServerMessage>, DbError> {
    let Some((ids, most)) = asked(tx, view, &scope, before.unwrap_or(i64::MAX)).await? else {
        return Ok(None);
    };
    // Every row, whatever was asked for: a channel or a message they cannot read has no messages.
    let mut found = message_rows(tx, &ids).await?;
    if scope == MessageScope::Decisions {
        // Numbers only order one channel's messages.
        found.sort_by_key(|message| message.decided.map(|mark| mark.at_ms));
    }
    let found: Vec<Row> = found
        .into_iter()
        .filter_map(|message| view.shown(Row::Message(message)))
        .collect();
    let mut rows = Vec::with_capacity(found.len());
    let mut left = BUDGET;
    let mut cut = false;
    for row in found.into_iter().rev() {
        let size = encode_row(&row)?.len();
        if rows.len() == most || (size > left && !rows.is_empty()) {
            cut = true;
            break;
        }
        left = left.saturating_sub(size);
        if let Row::Message(message) = row {
            rows.push(message);
        }
    }
    rows.reverse();
    let older = rows.first().filter(|_| cut).map(|message| message.number);
    Ok(Some(ServerMessage::Messages {
        scope,
        before,
        rows,
        older,
    }))
}

/// The messages in `scope` numbered below `before`, and how many of them fit a page. Pages get
/// one more than that, which tells whether there are older ones.
async fn asked(
    tx: &mut Tx,
    view: &View,
    scope: &MessageScope,
    before: i64,
) -> Result<Option<(Vec<Uuid>, usize)>, DbError> {
    let page = i64::try_from(MESSAGE_PAGE).unwrap_or(i64::MAX);
    let found = match scope {
        MessageScope::Channel { channel } => {
            let ids = sqlx::query_scalar!(
                "SELECT m.id FROM messages m \
                 WHERE m.channel_id = $1 AND m.thread_id IS NULL AND m.number < $2 \
                   AND (m.deleted_at IS NULL OR EXISTS (SELECT 1 FROM messages a \
                        WHERE a.thread_id = m.id AND a.deleted_at IS NULL AND a.event IS NULL)) \
                 ORDER BY m.number DESC LIMIT $3",
                channel.as_uuid(),
                before,
                page + 1
            )
            .fetch_all(&mut **tx)
            .await?;
            (ids, MESSAGE_PAGE)
        }
        MessageScope::Thread { root } => {
            let ids = sqlx::query_scalar!(
                "SELECT id FROM messages \
                 WHERE thread_id = $1 AND number < $2 AND deleted_at IS NULL \
                 ORDER BY number DESC LIMIT $3",
                root.as_uuid(),
                before,
                page + 1
            )
            .fetch_all(&mut **tx)
            .await?;
            (ids, MESSAGE_PAGE)
        }
        MessageScope::Details { channel } => {
            let ids = sqlx::query_scalar!(
                r#"SELECT id AS "id!" FROM (
                       (SELECT id, number FROM messages
                        WHERE channel_id = $1 AND deleted_at IS NULL AND pinned_at IS NOT NULL
                        ORDER BY number DESC LIMIT $3)
                       UNION
                       (SELECT id, number FROM (
                            SELECT id, number FROM messages
                            WHERE channel_id = $1 AND deleted_at IS NULL
                              AND (decided_at IS NOT NULL OR card_id IS NOT NULL)
                            UNION
                            SELECT m.id, m.number FROM attachments f
                            JOIN messages m ON m.id = f.message_id
                            WHERE f.channel_id = $1 AND m.deleted_at IS NULL) others
                        ORDER BY number DESC LIMIT $2)) listed
                   ORDER BY number DESC"#,
                channel.as_uuid(),
                DETAILS_MAX,
                PINS_MAX
            )
            .fetch_all(&mut **tx)
            .await?;
            (ids, usize::MAX)
        }
        MessageScope::Decisions => {
            let reach = view.channel_reach();
            let reach: Vec<Uuid> = reach.into_iter().map(ChannelId::as_uuid).collect();
            let ids = sqlx::query_scalar!(
                "SELECT id FROM messages \
                 WHERE channel_id = ANY($1) AND deleted_at IS NULL AND decided_at IS NOT NULL \
                 ORDER BY decided_at DESC LIMIT $2",
                &reach,
                i64::from(DECISIONS_SHOWN)
            )
            .fetch_all(&mut **tx)
            .await?;
            (ids, usize::MAX)
        }
        MessageScope::Exactly { ids } => {
            let ids = ids.iter().take(EXACTLY_MAX).map(|id| id.as_uuid());
            (ids.collect(), usize::MAX)
        }
        MessageScope::Unknown => return Ok(None),
    };
    Ok(Some(found))
}

/// Whether `view`'s member may have the bytes of a chat file: one on a message in a channel they
/// read, or on one that a message there passes on, or their own that waits for its message.
pub(crate) async fn may_have_file(
    tx: &mut Tx,
    view: &View,
    file: AttachmentId,
) -> Result<bool, DbError> {
    let found = sqlx::query!(
        r#"SELECT f.channel_id AS "channel_id!", f.uploader_id, f.message_id,
               m.deleted_at IS NOT NULL AS "deleted!",
               ARRAY(SELECT DISTINCT p.channel_id FROM messages p
                     WHERE p.shared_id = m.id AND p.deleted_at IS NULL) AS "passed_to!"
           FROM attachments f LEFT JOIN messages m ON m.id = f.message_id
           WHERE f.id = $1 AND f.channel_id IS NOT NULL"#,
        file.as_uuid()
    )
    .fetch_optional(&mut **tx)
    .await?;
    Ok(found.is_some_and(|file| {
        let sees = |channel: &Uuid| view.sees_channel(ChannelId::from_uuid(*channel));
        let sent = file.message_id.is_some();
        !file.deleted
            && ((sees(&file.channel_id) && (sent || file.uploader_id == view.user().as_uuid()))
                || file.passed_to.iter().any(sees))
    }))
}

/// Removes for good what was deleted `DELETED_MESSAGE_DAYS` ago, and files whose message was never
/// sent. A message that still has answers stays as an empty place for them.
pub(crate) async fn purge(tx: &mut Tx) -> Result<(), DbError> {
    let gone = sqlx::query_scalar!(
        "SELECT id FROM messages WHERE deleted_at < now() - make_interval(days => $1)",
        DELETED_MESSAGE_DAYS
    )
    .fetch_all(&mut **tx)
    .await?;
    let files = sqlx::query_scalar!(
        "SELECT id FROM attachments WHERE message_id = ANY($1) \
         OR (channel_id IS NOT NULL AND message_id IS NULL \
             AND created_at < now() - make_interval(days => $2))",
        &gone,
        UNSENT_FILE_DAYS
    )
    .fetch_all(&mut **tx)
    .await?;
    sqlx::query!(
        "DELETE FROM attachment_blobs WHERE attachment_id = ANY($1)",
        &files
    )
    .execute(&mut **tx)
    .await?;
    sqlx::query!("DELETE FROM attachments WHERE id = ANY($1)", &files)
        .execute(&mut **tx)
        .await?;
    sqlx::query!(
        "DELETE FROM notifications WHERE message_id = ANY($1)",
        &gone
    )
    .execute(&mut **tx)
    .await?;
    sqlx::query!(
        "DELETE FROM saved_messages WHERE message_id = ANY($1)",
        &gone
    )
    .execute(&mut **tx)
    .await?;
    sqlx::query!(
        "DELETE FROM message_reactions WHERE message_id = ANY($1)",
        &gone
    )
    .execute(&mut **tx)
    .await?;
    sqlx::query!(
        "DELETE FROM message_mentions WHERE message_id = ANY($1)",
        &gone
    )
    .execute(&mut **tx)
    .await?;
    sqlx::query!(
        "UPDATE messages SET shared_body = NULL WHERE shared_id = ANY($1)",
        &gone
    )
    .execute(&mut **tx)
    .await?;
    sqlx::query!(
        "DELETE FROM messages m WHERE m.id = ANY($1) AND NOT EXISTS \
         (SELECT 1 FROM messages a WHERE a.thread_id = m.id AND a.id <> ALL($1))",
        &gone
    )
    .execute(&mut **tx)
    .await?;
    sqlx::query!(
        "UPDATE messages SET body = '', card_id = NULL, shared_id = NULL, shared_body = NULL \
         WHERE id = ANY($1)",
        &gone
    )
    .execute(&mut **tx)
    .await?;
    Ok(())
}
