//! Chat writes: channels, who is in them, messages and what people do with them. Who may do what
//! is decided by `domain`.
use domain::{
    AttachmentId, ChannelId, ChannelKind, DELETED_MESSAGE_DAYS, FILES_PER_MESSAGE_MAX, IssueId,
    MAIL_AFTER_MINUTES, MENTIONS_MAX, MessageId, NotificationId, Notify, Room, UserId,
    can_add_to_channel, can_create_channel, can_delete_message, can_edit_message, can_have_voice,
    can_manage_channel, can_mark_message, can_open_direct, can_post, can_read_channel,
    can_remove_from_channel, can_restore_message, channel_name, channel_topic, direct_channel,
    is_direct, message_emoji, message_text,
};
use protocol::{
    Change, ChannelMemberRow, ChannelNotifyRow, ChannelReadRow, Op, RejectCode, Row,
    SavedMessageRow,
};
use uuid::Uuid;

use super::{MutationError, Write, planning::NewAttachment, reject};
use crate::{
    chat,
    db::{self, DbError},
    notices,
};

/// A channel the actor reads.
struct Place {
    room: Room,
    creator: UserId,
    archived: bool,
}

/// A message in a channel the actor reads.
struct Said {
    channel: ChannelId,
    place: Place,
    author: UserId,
    thread: Option<MessageId>,
    /// It holds a file, a task or another message.
    carries: bool,
    /// Who deleted it, if someone did.
    deleter: Option<UserId>,
    /// It was deleted recently enough to come back.
    returns: bool,
}

impl Write {
    pub(super) async fn chat_op(&mut self, op: Op) -> Result<(), MutationError> {
        match op {
            Op::CreateChannel {
                id,
                kind,
                name,
                topic,
                members,
                voice,
            } => {
                self.create_channel(id, (kind, voice), (&name, &topic), &members)
                    .await
            }
            Op::UpdateChannel {
                id,
                name,
                topic,
                archived,
            } => self.update_channel(id, name, topic, archived).await,
            Op::OpenDirect { user } => self.open_direct(user).await,
            Op::SetChannelMember { channel, user, on } => {
                if on {
                    self.add_to_channel(channel, user).await
                } else {
                    self.remove_from_channel(channel, user).await
                }
            }
            Op::ReadChannel { channel, up_to } => self.read_channel(channel, up_to).await,
            Op::SetChannelNotify { channel, notify } => {
                self.set_channel_notify(channel, notify).await
            }
            Op::PostMessage { .. } => self.post_message(op).await,
            Op::EditMessage { id, text, mentions } => self.edit_message(id, &text, &mentions).await,
            Op::DeleteMessage { id, deleted: true } => self.delete_message(id).await,
            Op::DeleteMessage { id, deleted: false } => self.restore_message(id).await,
            Op::PinMessage { id, on } => self.pin_message(id, on).await,
            Op::DecideMessage { id, on } => self.decide_message(id, on).await,
            Op::SetMessageCard { id, card } => self.set_message_card(id, card).await,
            Op::ReactToMessage { id, emoji, on } => self.react_to_message(id, &emoji, on).await,
            Op::SaveMessage { id, on } => self.save_message(id, on).await,
            _ => Err(reject(RejectCode::Invalid)),
        }
    }

    /// A channel the actor reads; any other does not exist for them.
    async fn channel(&mut self, id: ChannelId) -> Result<Place, MutationError> {
        let found = sqlx::query!(
            r#"SELECT c.kind, c.creator_id, c.archived_at IS NOT NULL AS "archived!",
                   EXISTS (SELECT 1 FROM channel_members cm
                           WHERE cm.channel_id = c.id AND cm.user_id = $2) AS "member!"
               FROM channels c WHERE c.id = $1"#,
            id.as_uuid(),
            self.actor.user.as_uuid()
        )
        .fetch_optional(&mut *self.tx)
        .await?
        .ok_or(reject(RejectCode::NotFound))?;
        let room = Room {
            kind: chat::channel_kind(&found.kind)?,
            member: found.member,
        };
        if !can_read_channel(&self.actor, room) {
            return Err(reject(RejectCode::NotFound));
        }
        Ok(Place {
            room,
            creator: UserId::from_uuid(found.creator_id),
            archived: found.archived,
        })
    }

    /// The same for one that is not archived: an archived channel can only be read.
    async fn open_channel(&mut self, id: ChannelId) -> Result<Place, MutationError> {
        let place = self.channel(id).await?;
        if place.archived {
            return Err(reject(RejectCode::NotFound));
        }
        Ok(place)
    }

    async fn message(&mut self, id: MessageId) -> Result<Said, MutationError> {
        let found = sqlx::query!(
            r#"SELECT channel_id, author_id, thread_id, deleted_by,
                   COALESCE(deleted_at > now() - make_interval(days => $2), false) AS "returns!",
                   (card_id IS NOT NULL OR shared_id IS NOT NULL OR EXISTS
                       (SELECT 1 FROM attachments WHERE message_id = messages.id)) AS "carries!"
               FROM messages WHERE id = $1"#,
            id.as_uuid(),
            DELETED_MESSAGE_DAYS
        )
        .fetch_optional(&mut *self.tx)
        .await?
        .ok_or(reject(RejectCode::NotFound))?;
        let channel = ChannelId::from_uuid(found.channel_id);
        Ok(Said {
            channel,
            place: self.channel(channel).await?,
            author: UserId::from_uuid(found.author_id),
            thread: found.thread_id.map(MessageId::from_uuid),
            carries: found.carries,
            deleter: found.deleted_by.map(UserId::from_uuid),
            returns: found.returns,
        })
    }

    /// One that can still be changed: not deleted, in an open channel.
    async fn live_message(&mut self, id: MessageId) -> Result<Said, MutationError> {
        let said = self.message(id).await?;
        if said.deleter.is_some() || said.place.archived {
            return Err(reject(RejectCode::NotFound));
        }
        Ok(said)
    }

    async fn create_channel(
        &mut self,
        id: ChannelId,
        (kind, voice): (ChannelKind, bool),
        (name, topic): (&str, &str),
        members: &[UserId],
    ) -> Result<(), MutationError> {
        if !can_create_channel(&self.actor, kind) {
            return Err(reject(RejectCode::Forbidden));
        }
        let name = channel_name(name).map_err(|_| reject(RejectCode::Invalid))?;
        let topic = channel_topic(topic).map_err(|_| reject(RejectCode::Invalid))?;
        // A direct channel's id is worked out from its people: taking it would lock them out.
        if is_direct(id)
            || members.len() > domain::CHANNEL_START_MAX
            || (voice && !can_have_voice(kind))
        {
            return Err(reject(RejectCode::Invalid));
        }
        let mut people = members.to_vec();
        people.push(self.actor.user);
        people.sort_unstable();
        people.dedup();
        let room = Room { kind, member: true };
        for &user in &people {
            if !self.may_add(room, user).await? {
                return Err(reject(RejectCode::Forbidden));
            }
        }
        sqlx::query!(
            "INSERT INTO channels (workspace_id, id, kind, name, topic, creator_id, voice) \
             VALUES ($1, $2, $3, $4, $5, $6, $7)",
            self.workspace.as_uuid(),
            id.as_uuid(),
            chat::channel_kind_sql(kind),
            name,
            topic,
            self.actor.user.as_uuid(),
            voice
        )
        .execute(&mut *self.tx)
        .await?;
        self.start_channel(id, &people).await
    }

    /// Puts the first people in a new channel and logs both. The `insert` tells a device that was
    /// away that nothing in the channel is older than what it is sent.
    async fn start_channel(
        &mut self,
        id: ChannelId,
        people: &[UserId],
    ) -> Result<(), MutationError> {
        let row = self.channel_row(id).await?;
        let sync_id = db::log_change(
            &mut self.tx,
            self.workspace,
            None,
            Some(self.actor.user),
            &row,
            id.as_uuid(),
            "insert",
        )
        .await?;
        self.changes.push(Change { sync_id, row });
        let ids: Vec<Uuid> = people.iter().map(|user| user.as_uuid()).collect();
        sqlx::query!(
            "INSERT INTO channel_members (workspace_id, channel_id, user_id) \
             SELECT $1, $2, unnest($3::uuid[])",
            self.workspace.as_uuid(),
            id.as_uuid(),
            &ids
        )
        .execute(&mut *self.tx)
        .await?;
        for &user in people {
            self.log_channel_member(id, user, false).await?;
        }
        Ok(())
    }

    async fn channel_row(&mut self, id: ChannelId) -> Result<Row, MutationError> {
        let row = chat::channel_rows(&mut self.tx, Some(id)).await?.pop();
        Ok(Row::Channel(row.ok_or(DbError::Stored("channel"))?))
    }

    async fn log_channel(&mut self, id: ChannelId) -> Result<(), MutationError> {
        let row = self.channel_row(id).await?;
        self.log_in(None, row, id.as_uuid()).await
    }

    async fn log_channel_member(
        &mut self,
        channel: ChannelId,
        user: UserId,
        removed: bool,
    ) -> Result<(), MutationError> {
        let row = Row::ChannelMember(ChannelMemberRow {
            channel,
            user,
            removed,
        });
        self.log_in(None, row, channel.as_uuid()).await
    }

    /// Nothing to write about a channel or message: the answer names the change that made it so.
    async fn already_so(&mut self, id: Uuid) -> Result<(), MutationError> {
        let last = sqlx::query_scalar!(
            r#"SELECT COALESCE(max(sync_id), 0) AS "last!" FROM change_log
               WHERE entity IN ('channel', 'message') AND entity_id = $1"#,
            id
        )
        .fetch_one(&mut *self.tx)
        .await?;
        self.already = Some(last);
        Ok(())
    }

    async fn update_channel(
        &mut self,
        id: ChannelId,
        name: Option<String>,
        topic: Option<String>,
        archived: Option<bool>,
    ) -> Result<(), MutationError> {
        let place = self.channel(id).await?;
        if !can_manage_channel(&self.actor, place.room, Some(place.creator)) {
            return Err(reject(RejectCode::Forbidden));
        }
        let name = name.map(|name| channel_name(&name)).transpose();
        let name = name.map_err(|_| reject(RejectCode::Invalid))?;
        let topic = topic.as_deref().map(channel_topic).transpose();
        let topic = topic.map_err(|_| reject(RejectCode::Invalid))?;
        sqlx::query!(
            "UPDATE channels SET name = COALESCE($2, name), topic = COALESCE($3, topic), \
                 archived_at = CASE WHEN $4::boolean IS NULL THEN archived_at \
                                    WHEN $4 THEN COALESCE(archived_at, now()) END \
             WHERE id = $1",
            id.as_uuid(),
            name,
            topic,
            archived
        )
        .execute(&mut *self.tx)
        .await?;
        self.log_channel(id).await
    }

    async fn open_direct(&mut self, user: UserId) -> Result<(), MutationError> {
        let me = self.actor.user;
        let id = direct_channel(me, user);
        let there = sqlx::query_scalar!(
            r#"SELECT EXISTS (SELECT 1 FROM channels WHERE id = $1) AS "there!""#,
            id.as_uuid()
        )
        .fetch_one(&mut *self.tx)
        .await?;
        if there {
            self.channel(id).await?;
            return self.already_so(id.as_uuid()).await;
        }
        let (other, _) = db::actor(&mut self.tx, user)
            .await?
            .ok_or(reject(RejectCode::NotFound))?;
        if !can_open_direct(&self.actor, user, other.status) {
            return Err(reject(RejectCode::Forbidden));
        }
        let mut people = [me, user];
        people.sort_unstable();
        sqlx::query!(
            "INSERT INTO channels (workspace_id, id, kind, name, creator_id, first_id, second_id) \
             VALUES ($1, $2, 'direct', '', $3, $4, $5)",
            self.workspace.as_uuid(),
            id.as_uuid(),
            me.as_uuid(),
            people[0].as_uuid(),
            people[1].as_uuid()
        )
        .execute(&mut *self.tx)
        .await?;
        self.start_channel(id, &people).await
    }

    async fn may_add(&mut self, room: Room, user: UserId) -> Result<bool, MutationError> {
        let (person, _) = db::actor(&mut self.tx, user)
            .await?
            .ok_or(reject(RejectCode::NotFound))?;
        Ok(can_add_to_channel(
            &self.actor,
            room,
            person.kind,
            person.status,
        ))
    }

    async fn add_to_channel(
        &mut self,
        channel: ChannelId,
        user: UserId,
    ) -> Result<(), MutationError> {
        let place = self.open_channel(channel).await?;
        if !self.may_add(place.room, user).await? {
            return Err(reject(RejectCode::Forbidden));
        }
        self.join(channel, user).await
    }

    /// Puts someone in a channel, with everything in it so far read.
    async fn join(&mut self, channel: ChannelId, user: UserId) -> Result<(), MutationError> {
        let read = sqlx::query_scalar!(
            "INSERT INTO channel_members (workspace_id, channel_id, user_id, read_up_to) \
             SELECT workspace_id, id, $2, message_counter FROM channels WHERE id = $1 \
             ON CONFLICT DO NOTHING RETURNING read_up_to",
            channel.as_uuid(),
            user.as_uuid()
        )
        .fetch_optional(&mut *self.tx)
        .await?;
        let Some(up_to) = read else {
            return self.already_so(channel.as_uuid()).await;
        };
        self.log_channel_member(channel, user, false).await?;
        self.log_read(channel, user, up_to).await?;
        self.log_notify(channel, user, Notify::default()).await
    }

    async fn remove_from_channel(
        &mut self,
        channel: ChannelId,
        user: UserId,
    ) -> Result<(), MutationError> {
        let place = self.channel(channel).await?;
        if !can_remove_from_channel(&self.actor, place.room, Some(place.creator), user) {
            return Err(reject(RejectCode::Forbidden));
        }
        sqlx::query!(
            "DELETE FROM channel_members WHERE channel_id = $1 AND user_id = $2",
            channel.as_uuid(),
            user.as_uuid()
        )
        .execute(&mut *self.tx)
        .await?;
        self.log_channel_member(channel, user, true).await
    }

    async fn log_read(
        &mut self,
        channel: ChannelId,
        user: UserId,
        up_to: i64,
    ) -> Result<(), MutationError> {
        let row = Row::ChannelRead(ChannelReadRow {
            channel,
            user,
            up_to,
        });
        self.log_in(None, row, channel.as_uuid()).await
    }

    async fn log_notify(
        &mut self,
        channel: ChannelId,
        user: UserId,
        notify: Notify,
    ) -> Result<(), MutationError> {
        let row = Row::ChannelNotify(ChannelNotifyRow {
            channel,
            user,
            notify,
        });
        self.log_in(None, row, channel.as_uuid()).await
    }

    async fn read_channel(&mut self, channel: ChannelId, up_to: i64) -> Result<(), MutationError> {
        self.channel(channel).await?;
        let user = self.actor.user;
        let read = sqlx::query_scalar!(
            "UPDATE channel_members cm \
             SET read_up_to = GREATEST(cm.read_up_to, LEAST($3, c.message_counter)) \
             FROM channels c \
             WHERE c.id = cm.channel_id AND cm.channel_id = $1 AND cm.user_id = $2 \
             RETURNING cm.read_up_to",
            channel.as_uuid(),
            user.as_uuid(),
            up_to
        )
        .fetch_optional(&mut *self.tx)
        .await?
        .ok_or(reject(RejectCode::NotFound))?;
        self.log_read(channel, user, read).await
    }

    async fn set_channel_notify(
        &mut self,
        channel: ChannelId,
        notify: Notify,
    ) -> Result<(), MutationError> {
        self.channel(channel).await?;
        let user = self.actor.user;
        let changed = sqlx::query!(
            "UPDATE channel_members SET notify = $3 WHERE channel_id = $1 AND user_id = $2",
            channel.as_uuid(),
            user.as_uuid(),
            chat::notify_sql(notify)
        )
        .execute(&mut *self.tx)
        .await?;
        if changed.rows_affected() == 0 {
            return Err(reject(RejectCode::NotFound));
        }
        self.log_notify(channel, user, notify).await
    }

    async fn post_message(&mut self, op: Op) -> Result<(), MutationError> {
        let Op::PostMessage {
            id,
            channel,
            thread,
            text,
            mentions,
            files,
            card,
            share,
        } = op
        else {
            return Err(reject(RejectCode::Invalid));
        };
        let place = self.open_channel(channel).await?;
        if !can_post(&self.actor, place.room) {
            return Err(reject(RejectCode::Forbidden));
        }
        let carries = !files.is_empty() || card.is_some() || share.is_some();
        let text = message_text(&text, carries).map_err(|_| reject(RejectCode::Invalid))?;
        let asked = match thread {
            Some(root) => Some(self.thread_starter(channel, root).await?),
            None => None,
        };
        if let Some(card) = card {
            self.sees_issue(card).await?;
        }
        if let Some(share) = share
            && self.message(share).await?.deleter.is_some()
        {
            return Err(reject(RejectCode::NotFound));
        }
        if place.room.kind == ChannelKind::Public && !place.room.member {
            self.join(channel, self.actor.user).await?;
        }
        sqlx::query!(
            "WITH numbered AS ( \
                 UPDATE channels SET message_counter = message_counter + 1 \
                 WHERE id = $2 RETURNING message_counter) \
             INSERT INTO messages (id, workspace_id, channel_id, author_id, number, thread_id, \
                 body, card_id, shared_id, shared_body) \
             SELECT $1, $3, $2, $4, message_counter, $5, $6, $7, $8, \
                 (SELECT body FROM messages WHERE id = $8) FROM numbered",
            id.as_uuid(),
            channel.as_uuid(),
            self.workspace.as_uuid(),
            self.actor.user.as_uuid(),
            thread.map(MessageId::as_uuid),
            text,
            card.map(IssueId::as_uuid),
            share.map(MessageId::as_uuid)
        )
        .execute(&mut *self.tx)
        .await?;
        self.take_files(id, channel, &files).await?;
        let mentioned = self.set_mentions(id, channel, &mentions).await?;
        let ids: Vec<Uuid> = [Some(id), thread]
            .into_iter()
            .flatten()
            .map(MessageId::as_uuid)
            .collect();
        self.log_messages(&ids).await?;
        // Every message may be one somebody misses: a direct one, or one that names them.
        notices::mail_later(&mut self.tx, self.workspace).await?;
        self.notify_mentioned(id, &mentioned).await?;
        if let Some(asked) = asked
            && !mentioned.iter().any(|&(user, _)| user == asked)
            && let Some(notify) = self.hears(channel, asked).await?
        {
            self.notify_about(id, asked, "reply", notify).await?;
        }
        Ok(())
    }

    /// Who wrote `root`, a message of `channel` that is not itself an answer. It may be deleted:
    /// its thread goes on.
    async fn thread_starter(
        &mut self,
        channel: ChannelId,
        root: MessageId,
    ) -> Result<UserId, MutationError> {
        let author = sqlx::query_scalar!(
            "SELECT author_id FROM messages \
             WHERE id = $1 AND channel_id = $2 AND thread_id IS NULL",
            root.as_uuid(),
            channel.as_uuid()
        )
        .fetch_optional(&mut *self.tx)
        .await?;
        author
            .map(UserId::from_uuid)
            .ok_or(reject(RejectCode::NotFound))
    }

    /// Refuses a task the actor cannot see.
    async fn sees_issue(&mut self, issue: IssueId) -> Result<(), MutationError> {
        let (project, _) = self.issue_owner(issue).await?;
        self.in_any_project(project, true).await.map(|_| ())
    }

    /// Puts the actor's waiting uploads to `channel` on the message, in this order.
    async fn take_files(
        &mut self,
        message: MessageId,
        channel: ChannelId,
        files: &[AttachmentId],
    ) -> Result<(), MutationError> {
        if files.is_empty() {
            return Ok(());
        }
        if files.len() > FILES_PER_MESSAGE_MAX {
            return Err(reject(RejectCode::Invalid));
        }
        let ids: Vec<Uuid> = files.iter().map(|id| id.as_uuid()).collect();
        let taken = sqlx::query!(
            "UPDATE attachments a SET message_id = $1, place = f.place::smallint \
             FROM unnest($2::uuid[]) WITH ORDINALITY AS f (id, place) \
             WHERE a.id = f.id AND a.channel_id = $3 AND a.uploader_id = $4 \
               AND a.message_id IS NULL",
            message.as_uuid(),
            &ids,
            channel.as_uuid(),
            self.actor.user.as_uuid()
        )
        .execute(&mut *self.tx)
        .await?;
        if usize::try_from(taken.rows_affected()) != Ok(files.len()) {
            return Err(reject(RejectCode::Invalid));
        }
        Ok(())
    }

    /// What `user` hears about `channel`; `None` when they cannot read it.
    async fn hears(
        &mut self,
        channel: ChannelId,
        user: UserId,
    ) -> Result<Option<Notify>, MutationError> {
        let Some((person, _)) = db::actor(&mut self.tx, user).await? else {
            return Ok(None);
        };
        let found = sqlx::query!(
            r#"SELECT c.kind, cm.notify AS "notify?" FROM channels c
               LEFT JOIN channel_members cm ON cm.channel_id = c.id AND cm.user_id = $2
               WHERE c.id = $1"#,
            channel.as_uuid(),
            user.as_uuid()
        )
        .fetch_one(&mut *self.tx)
        .await?;
        let room = Room {
            kind: chat::channel_kind(&found.kind)?,
            member: found.notify.is_some(),
        };
        if !can_read_channel(&person, room) {
            return Ok(None);
        }
        let notify = found.notify.as_deref().map(chat::notify).transpose()?;
        Ok(Some(notify.unwrap_or_default()))
    }

    /// Stores whom a message mentions, and returns those it did not before. Someone who cannot
    /// read the channel is left out: they may have left while the message waited to be sent.
    async fn set_mentions(
        &mut self,
        message: MessageId,
        channel: ChannelId,
        mentions: &[UserId],
    ) -> Result<Vec<(UserId, Notify)>, MutationError> {
        let mut people = mentions.to_vec();
        people.sort_unstable();
        people.dedup();
        if people.len() > MENTIONS_MAX {
            return Err(reject(RejectCode::Invalid));
        }
        let mut kept = Vec::with_capacity(people.len());
        for user in people {
            if let Some(notify) = self.hears(channel, user).await? {
                kept.push((user, notify));
            }
        }
        let ids: Vec<Uuid> = kept.iter().map(|(user, _)| user.as_uuid()).collect();
        sqlx::query!(
            "DELETE FROM message_mentions WHERE message_id = $1 AND user_id <> ALL($2)",
            message.as_uuid(),
            &ids
        )
        .execute(&mut *self.tx)
        .await?;
        let new = sqlx::query_scalar!(
            "INSERT INTO message_mentions (workspace_id, message_id, user_id) \
             SELECT $1, $2, unnest($3::uuid[]) ON CONFLICT DO NOTHING RETURNING user_id",
            self.workspace.as_uuid(),
            message.as_uuid(),
            &ids
        )
        .fetch_all(&mut *self.tx)
        .await?;
        kept.retain(|(user, _)| new.contains(&user.as_uuid()));
        Ok(kept)
    }

    async fn notify_mentioned(
        &mut self,
        message: MessageId,
        people: &[(UserId, Notify)],
    ) -> Result<(), MutationError> {
        for &(user, notify) in people {
            self.notify_about(message, user, "mention", notify).await?;
        }
        Ok(())
    }

    /// Puts a message in someone's Activity, once, unless they muted its channel.
    async fn notify_about(
        &mut self,
        message: MessageId,
        user: UserId,
        kind: &str,
        notify: Notify,
    ) -> Result<(), MutationError> {
        if user == self.actor.user || !notify.rings(true) {
            return Ok(());
        }
        let id = sqlx::query_scalar!(
            "INSERT INTO notifications (id, workspace_id, user_id, kind, message_id, actor_id, \
                 mail_at) \
             VALUES ($1, $2, $3, $4, $5, $6, now() + make_interval(mins => $7)) \
             ON CONFLICT DO NOTHING RETURNING id",
            Uuid::now_v7(),
            self.workspace.as_uuid(),
            user.as_uuid(),
            kind,
            message.as_uuid(),
            self.actor.user.as_uuid(),
            MAIL_AFTER_MINUTES
        )
        .fetch_optional(&mut *self.tx)
        .await?;
        match id {
            Some(id) => self.log_notices(user, &[id]).await,
            None => Ok(()),
        }
    }

    async fn log_notices(&mut self, user: UserId, ids: &[Uuid]) -> Result<(), MutationError> {
        for notice in chat::notice_rows(&mut self.tx, user, Some(ids)).await? {
            let id = notice.id.as_uuid();
            self.log_in(None, Row::ChatNotice(notice), id).await?;
        }
        Ok(())
    }

    /// Marks the caller's own Activity about messages, and logs it. With nothing to change, one of
    /// them is logged all the same when there is nothing else to acknowledge the write with.
    pub(super) async fn read_chat_notices(
        &mut self,
        ids: &[NotificationId],
        read: bool,
    ) -> Result<(), MutationError> {
        let user = self.actor.user;
        let ids: Vec<Uuid> = ids.iter().map(|id| id.as_uuid()).collect();
        let changed = sqlx::query_scalar!(
            "UPDATE notifications SET read_at = CASE WHEN $3 THEN now() END \
             WHERE id = ANY($1) AND user_id = $2 AND message_id IS NOT NULL \
               AND (read_at IS NOT NULL) <> $3 \
             RETURNING id",
            &ids,
            user.as_uuid(),
            read
        )
        .fetch_all(&mut *self.tx)
        .await?;
        self.log_notices(user, &changed).await?;
        if self.changes.is_empty() {
            let mine = chat::notice_rows(&mut self.tx, user, Some(&ids)).await?;
            if let Some(notice) = mine.into_iter().next() {
                let id = notice.id.as_uuid();
                self.log_in(None, Row::ChatNotice(notice), id).await?;
            }
        }
        Ok(())
    }

    /// Logs these messages as they are now, and takes away what was logged about them before: a
    /// device that was away must not be sent what a message said before it was edited or deleted.
    async fn log_messages(&mut self, ids: &[Uuid]) -> Result<(), MutationError> {
        sqlx::query!(
            "DELETE FROM change_log WHERE entity = 'message' AND entity_id = ANY($1)",
            ids
        )
        .execute(&mut *self.tx)
        .await?;
        for message in chat::message_rows(&mut self.tx, ids).await? {
            let id = message.id.as_uuid();
            self.log_in(None, Row::Message(message), id).await?;
        }
        Ok(())
    }

    /// Logs a message that was deleted or came back, with every message that shows it: those that
    /// pass it on, and the one it answers, which counts it.
    async fn log_said(&mut self, id: MessageId, said: &Said) -> Result<(), MutationError> {
        let mut ids =
            sqlx::query_scalar!("SELECT id FROM messages WHERE shared_id = $1", id.as_uuid())
                .fetch_all(&mut *self.tx)
                .await?;
        ids.push(id.as_uuid());
        ids.extend(said.thread.map(MessageId::as_uuid));
        self.log_messages(&ids).await
    }

    async fn edit_message(
        &mut self,
        id: MessageId,
        text: &str,
        mentions: &[UserId],
    ) -> Result<(), MutationError> {
        let said = self.live_message(id).await?;
        if !can_edit_message(&self.actor, said.place.room, said.author) {
            return Err(reject(RejectCode::Forbidden));
        }
        let text = message_text(text, said.carries).map_err(|_| reject(RejectCode::Invalid))?;
        sqlx::query!(
            "UPDATE messages SET body = $2, edited_at = now() WHERE id = $1",
            id.as_uuid(),
            text
        )
        .execute(&mut *self.tx)
        .await?;
        let mentioned = self.set_mentions(id, said.channel, mentions).await?;
        // Those that pass it on keep what it said then.
        self.log_messages(&[id.as_uuid()]).await?;
        self.notify_mentioned(id, &mentioned).await
    }

    async fn delete_message(&mut self, id: MessageId) -> Result<(), MutationError> {
        let said = self.message(id).await?;
        if !can_delete_message(&self.actor, said.place.room, said.author) {
            return Err(reject(RejectCode::Forbidden));
        }
        sqlx::query!(
            "UPDATE messages SET deleted_at = now(), deleted_by = $2 \
             WHERE id = $1 AND deleted_at IS NULL",
            id.as_uuid(),
            self.actor.user.as_uuid()
        )
        .execute(&mut *self.tx)
        .await?;
        self.log_said(id, &said).await
    }

    async fn restore_message(&mut self, id: MessageId) -> Result<(), MutationError> {
        let said = self.message(id).await?;
        let Some(deleter) = said.deleter else {
            return self.already_so(id.as_uuid()).await;
        };
        if !can_restore_message(&self.actor, said.place.room, deleter) {
            return Err(reject(RejectCode::Forbidden));
        }
        if !said.returns {
            return Err(reject(RejectCode::NotFound));
        }
        sqlx::query!(
            "UPDATE messages SET deleted_at = NULL, deleted_by = NULL WHERE id = $1",
            id.as_uuid()
        )
        .execute(&mut *self.tx)
        .await?;
        self.log_said(id, &said).await
    }

    /// A message the actor may pin, mark as a decision or put a task on.
    async fn markable(&mut self, id: MessageId) -> Result<(), MutationError> {
        let said = self.live_message(id).await?;
        if !can_mark_message(&self.actor, said.place.room) {
            return Err(reject(RejectCode::Forbidden));
        }
        Ok(())
    }

    async fn pin_message(&mut self, id: MessageId, on: bool) -> Result<(), MutationError> {
        self.markable(id).await?;
        sqlx::query!(
            "UPDATE messages SET pinned_at = CASE WHEN $2 THEN COALESCE(pinned_at, now()) END, \
                 pinned_by = CASE WHEN $2 THEN COALESCE(pinned_by, $3) END \
             WHERE id = $1",
            id.as_uuid(),
            on,
            self.actor.user.as_uuid()
        )
        .execute(&mut *self.tx)
        .await?;
        self.log_messages(&[id.as_uuid()]).await
    }

    async fn decide_message(&mut self, id: MessageId, on: bool) -> Result<(), MutationError> {
        self.markable(id).await?;
        sqlx::query!(
            "UPDATE messages SET decided_at = CASE WHEN $2 THEN COALESCE(decided_at, now()) END, \
                 decided_by = CASE WHEN $2 THEN COALESCE(decided_by, $3) END \
             WHERE id = $1",
            id.as_uuid(),
            on,
            self.actor.user.as_uuid()
        )
        .execute(&mut *self.tx)
        .await?;
        self.log_messages(&[id.as_uuid()]).await
    }

    async fn set_message_card(
        &mut self,
        id: MessageId,
        card: Option<IssueId>,
    ) -> Result<(), MutationError> {
        self.markable(id).await?;
        if let Some(card) = card {
            self.sees_issue(card).await?;
        }
        sqlx::query!(
            "UPDATE messages SET card_id = $2 WHERE id = $1",
            id.as_uuid(),
            card.map(IssueId::as_uuid)
        )
        .execute(&mut *self.tx)
        .await?;
        self.log_messages(&[id.as_uuid()]).await
    }

    async fn react_to_message(
        &mut self,
        id: MessageId,
        emoji: &str,
        on: bool,
    ) -> Result<(), MutationError> {
        let said = self.live_message(id).await?;
        if !can_post(&self.actor, said.place.room) {
            return Err(reject(RejectCode::Forbidden));
        }
        let emoji = message_emoji(emoji).ok_or(reject(RejectCode::Invalid))?;
        let user = self.actor.user.as_uuid();
        if on {
            sqlx::query!(
                "INSERT INTO message_reactions (workspace_id, message_id, user_id, emoji) \
                 VALUES ($1, $2, $3, $4) ON CONFLICT DO NOTHING",
                self.workspace.as_uuid(),
                id.as_uuid(),
                user,
                emoji
            )
            .execute(&mut *self.tx)
            .await?;
        } else {
            sqlx::query!(
                "DELETE FROM message_reactions \
                 WHERE message_id = $1 AND user_id = $2 AND emoji = $3",
                id.as_uuid(),
                user,
                emoji
            )
            .execute(&mut *self.tx)
            .await?;
        }
        self.log_messages(&[id.as_uuid()]).await
    }

    async fn save_message(&mut self, id: MessageId, on: bool) -> Result<(), MutationError> {
        let said = self.message(id).await?;
        let user = self.actor.user;
        let mut saved_ms = 0;
        if on {
            if said.deleter.is_some() {
                return Err(reject(RejectCode::NotFound));
            }
            saved_ms = sqlx::query_scalar!(
                r#"INSERT INTO saved_messages (workspace_id, user_id, message_id)
                   VALUES ($1, $2, $3)
                   ON CONFLICT (workspace_id, user_id, message_id)
                       DO UPDATE SET saved_at = saved_messages.saved_at
                   RETURNING (extract(epoch FROM saved_at) * 1000)::bigint AS "saved_ms!""#,
                self.workspace.as_uuid(),
                user.as_uuid(),
                id.as_uuid()
            )
            .fetch_one(&mut *self.tx)
            .await?;
        } else {
            sqlx::query!(
                "DELETE FROM saved_messages WHERE user_id = $1 AND message_id = $2",
                user.as_uuid(),
                id.as_uuid()
            )
            .execute(&mut *self.tx)
            .await?;
        }
        let row = Row::SavedMessage(SavedMessageRow {
            message: id,
            channel: said.channel,
            user,
            saved_ms,
            removed: !on,
        });
        self.log_in(None, row, id.as_uuid()).await
    }

    /// Stores a file for a message the actor is about to send to `channel`.
    pub(super) async fn attach_to_channel(
        &mut self,
        channel: ChannelId,
        file: &NewAttachment,
    ) -> Result<(), MutationError> {
        let place = self.open_channel(channel).await?;
        if !can_post(&self.actor, place.room) {
            return Err(reject(RejectCode::Forbidden));
        }
        let name = domain::attachment_name(&file.name);
        if domain::is_program(&name, &file.bytes) {
            return Err(reject(RejectCode::Invalid));
        }
        let size = i64::try_from(file.bytes.len()).map_err(|_| reject(RejectCode::Invalid))?;
        // ponytail: uploads at the same moment may pass it by a few; lock per person if that matters.
        let waiting = sqlx::query!(
            r#"SELECT count(*) AS "files!", COALESCE(sum(size), 0)::bigint AS "bytes!"
               FROM attachments
               WHERE uploader_id = $1 AND channel_id IS NOT NULL AND message_id IS NULL"#,
            self.actor.user.as_uuid()
        )
        .fetch_one(&mut *self.tx)
        .await?;
        if !domain::may_wait(waiting.files, waiting.bytes, size) {
            return Err(reject(RejectCode::Invalid));
        }
        sqlx::query!(
            "INSERT INTO attachments (id, workspace_id, channel_id, filename, size, mime, \
                 uploader_id) \
             VALUES ($1, $2, $3, $4, $5, $6, $7)",
            file.id.as_uuid(),
            self.workspace.as_uuid(),
            channel.as_uuid(),
            name,
            size,
            file.mime,
            self.actor.user.as_uuid()
        )
        .execute(&mut *self.tx)
        .await?;
        self.store_bytes(file).await
    }
}
