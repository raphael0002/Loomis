//! Writes of spoken messages, polls, messages sent later, reminders and channel groups.
use std::collections::HashSet;

use domain::{
    AttachmentId, CHANNEL_GROUPS_MAX, ChannelId, MENTIONS_MAX, MessageId, REMINDERS_MAX,
    SCHEDULED_MAX, SORTED_CHANNELS_MAX, can_close_poll, can_post, can_vote, can_wait_until,
    channel_group_name, is_voice_note, is_vote, message_text, poll_open, poll_options,
    poll_question,
};
use protocol::{
    ChannelLayout, ChannelLayoutRow, Op, RejectCode, ReminderRow, Row, ScheduledMessageRow,
    VoiceNote,
};

use super::{MutationError, Write, reject};
use crate::{calls, chat::later};

/// What makes a message a poll.
pub(super) struct Asks {
    options: Vec<String>,
    many: bool,
    secret: bool,
    ends_ms: Option<i64>,
}

/// A poll as a vote needs it.
pub(super) struct Asked {
    options: usize,
    many: bool,
    closed: bool,
    ends_ms: Option<i64>,
}

impl Write {
    pub(super) async fn later_op(&mut self, op: Op) -> Result<(), MutationError> {
        match op {
            Op::PostVoice {
                id,
                channel,
                thread,
                file,
                voice,
                reply_to,
                quiet,
            } => {
                let reply = (reply_to, quiet);
                self.post_voice(id, (channel, thread), (file, &voice), reply)
                    .await
            }
            Op::PostPoll { .. } => self.post_poll(op).await,
            Op::Vote { id, chosen } => self.vote(id, &chosen).await,
            Op::ClosePoll { id } => self.close_poll(id).await,
            Op::ScheduleMessage { .. } => self.schedule_message(op).await,
            Op::UnscheduleMessage { id } => self.unschedule_message(id).await,
            Op::RemindOfMessage { id, at_ms } => self.remind_of_message(id, at_ms).await,
            Op::SortChannels { layout } => self.sort_channels(layout).await,
            _ => Err(reject(RejectCode::Invalid)),
        }
    }

    async fn post_voice(
        &mut self,
        id: MessageId,
        (channel, thread): (ChannelId, Option<MessageId>),
        (file, voice): (AttachmentId, &VoiceNote),
        (reply_to, quiet): (Option<MessageId>, bool),
    ) -> Result<(), MutationError> {
        if !is_voice_note(voice.ms, &voice.bars) {
            return Err(reject(RejectCode::Invalid));
        }
        self.open_channel(channel).await?;
        // Before the message takes the file, so that its row says so from the start.
        let spoken = sqlx::query!(
            "UPDATE attachments SET voice_ms = $1, voice_bars = $2 \
             WHERE id = $3 AND channel_id = $4 AND uploader_id = $5 AND message_id IS NULL \
               AND mime = 'audio/wav'",
            i32::try_from(voice.ms).map_err(|_| reject(RejectCode::Invalid))?,
            &voice.bars,
            file.as_uuid(),
            channel.as_uuid(),
            self.actor.user.as_uuid()
        )
        .execute(&mut *self.tx)
        .await?;
        if spoken.rows_affected() != 1 {
            return Err(reject(RejectCode::Invalid));
        }
        let message = Op::PostMessage {
            id,
            channel,
            thread,
            text: String::new(),
            mentions: Vec::new(),
            files: vec![file],
            card: None,
            share: None,
            reply_to,
            quiet,
            shout: None,
        };
        self.post_message(message, None).await
    }

    async fn post_poll(&mut self, op: Op) -> Result<(), MutationError> {
        let Op::PostPoll {
            id,
            channel,
            thread,
            question,
            options,
            many,
            secret,
            ends_ms,
        } = op
        else {
            return Err(reject(RejectCode::Invalid));
        };
        let invalid = |_| reject(RejectCode::Invalid);
        let text = poll_question(&question).map_err(invalid)?.to_owned();
        let options = poll_options(&options).map_err(invalid)?;
        let now_ms = calls::clock(&mut self.tx).await?;
        if ends_ms.is_some_and(|ends| !can_wait_until(ends, now_ms)) {
            return Err(reject(RejectCode::Invalid));
        }
        let message = Op::PostMessage {
            id,
            channel,
            thread,
            text,
            mentions: Vec::new(),
            files: Vec::new(),
            card: None,
            share: None,
            reply_to: None,
            quiet: false,
            shout: None,
        };
        let asks = Asks {
            options,
            many,
            secret,
            ends_ms,
        };
        self.post_message(message, Some(asks)).await
    }

    pub(super) async fn store_poll(
        &mut self,
        id: MessageId,
        asks: Asks,
    ) -> Result<(), MutationError> {
        sqlx::query!(
            "INSERT INTO polls (message_id, workspace_id, options, many, secret, ends_at) \
             VALUES ($1, $2, $3, $4, $5, to_timestamp($6::bigint::float8 / 1000))",
            id.as_uuid(),
            self.workspace.as_uuid(),
            &asks.options,
            asks.many,
            asks.secret,
            asks.ends_ms
        )
        .execute(&mut *self.tx)
        .await?;
        Ok(())
    }

    pub(super) async fn poll(&mut self, id: MessageId) -> Result<Option<Asked>, MutationError> {
        let found = sqlx::query!(
            r#"SELECT cardinality(options) AS "options!", many,
                   closed_at IS NOT NULL AS "closed!",
                   (extract(epoch FROM ends_at) * 1000)::bigint AS ends_ms
               FROM polls WHERE message_id = $1"#,
            id.as_uuid()
        )
        .fetch_optional(&mut *self.tx)
        .await?;
        Ok(found.map(|poll| Asked {
            options: usize::try_from(poll.options).unwrap_or_default(),
            many: poll.many,
            closed: poll.closed,
            ends_ms: poll.ends_ms,
        }))
    }

    async fn vote(&mut self, id: MessageId, chosen: &[u8]) -> Result<(), MutationError> {
        let said = self.live_message(id).await?;
        if !can_vote(&self.actor, said.place.room) {
            return Err(reject(RejectCode::Forbidden));
        }
        let poll = self.poll(id).await?.ok_or(reject(RejectCode::Invalid))?;
        if !is_vote(chosen, poll.options, poll.many) {
            return Err(reject(RejectCode::Invalid));
        }
        let now_ms = calls::clock(&mut self.tx).await?;
        if !poll_open(poll.closed, poll.ends_ms, now_ms) {
            return Err(reject(RejectCode::Conflict));
        }
        let user = self.actor.user.as_uuid();
        let chosen: Vec<i16> = chosen.iter().map(|at| i16::from(*at)).collect();
        sqlx::query!(
            "DELETE FROM poll_votes WHERE message_id = $1 AND user_id = $2 AND option <> ALL($3)",
            id.as_uuid(),
            user,
            &chosen
        )
        .execute(&mut *self.tx)
        .await?;
        sqlx::query!(
            "INSERT INTO poll_votes (message_id, workspace_id, user_id, option) \
             SELECT $1, $2, $3, unnest($4::smallint[]) ON CONFLICT DO NOTHING",
            id.as_uuid(),
            self.workspace.as_uuid(),
            user,
            &chosen
        )
        .execute(&mut *self.tx)
        .await?;
        self.log_messages(&[id.as_uuid()]).await
    }

    async fn close_poll(&mut self, id: MessageId) -> Result<(), MutationError> {
        let said = self.live_message(id).await?;
        if !can_close_poll(&self.actor, said.place.room, said.author) {
            return Err(reject(RejectCode::Forbidden));
        }
        if self.poll(id).await?.is_none() {
            return Err(reject(RejectCode::Invalid));
        }
        sqlx::query!(
            "UPDATE polls SET closed_at = COALESCE(closed_at, now()) WHERE message_id = $1",
            id.as_uuid()
        )
        .execute(&mut *self.tx)
        .await?;
        self.log_messages(&[id.as_uuid()]).await
    }

    async fn schedule_message(&mut self, op: Op) -> Result<(), MutationError> {
        let Op::ScheduleMessage {
            id,
            channel,
            thread,
            text,
            mentions,
            send_ms,
        } = op
        else {
            return Err(reject(RejectCode::Invalid));
        };
        let place = self.open_channel(channel).await?;
        if !can_post(&self.actor, place.room) {
            return Err(reject(RejectCode::Forbidden));
        }
        let text = message_text(&text, false).map_err(|_| reject(RejectCode::Invalid))?;
        let now_ms = calls::clock(&mut self.tx).await?;
        if mentions.len() > MENTIONS_MAX || !can_wait_until(send_ms, now_ms) {
            return Err(reject(RejectCode::Invalid));
        }
        let user = self.actor.user;
        // An id that is taken belongs to a message sent already, or to someone else's.
        let standing = sqlx::query!(
            r#"SELECT (SELECT count(*) FROM scheduled_messages
                       WHERE user_id = $2 AND id <> $1) AS "waiting!",
                   EXISTS (SELECT FROM messages WHERE id = $1)
                       OR EXISTS (SELECT FROM scheduled_messages
                                  WHERE id = $1 AND user_id <> $2) AS "taken!""#,
            id.as_uuid(),
            user.as_uuid()
        )
        .fetch_one(&mut *self.tx)
        .await?;
        if standing.taken || standing.waiting >= SCHEDULED_MAX {
            return Err(reject(RejectCode::Conflict));
        }
        let people: Vec<_> = mentions.iter().map(|user| user.as_uuid()).collect();
        sqlx::query!(
            "INSERT INTO scheduled_messages \
                 (id, workspace_id, user_id, channel_id, thread_id, body, mentions, send_at) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, to_timestamp($8::bigint::float8 / 1000)) \
             ON CONFLICT (id) DO UPDATE SET channel_id = EXCLUDED.channel_id, \
                 thread_id = EXCLUDED.thread_id, body = EXCLUDED.body, \
                 mentions = EXCLUDED.mentions, send_at = EXCLUDED.send_at, failed = false",
            id.as_uuid(),
            self.workspace.as_uuid(),
            user.as_uuid(),
            channel.as_uuid(),
            thread.map(MessageId::as_uuid),
            text,
            &people,
            send_ms
        )
        .execute(&mut *self.tx)
        .await?;
        later::look_at(&mut self.tx, self.workspace, send_ms).await?;
        for row in later::scheduled(&mut self.tx, user, Some(id)).await? {
            self.log_in(None, Row::ScheduledMessage(row), id.as_uuid())
                .await?;
        }
        Ok(())
    }

    /// The caller's message with this id waits no longer. False when none did.
    async fn stop_waiting(&mut self, id: MessageId) -> Result<bool, MutationError> {
        let user = self.actor.user;
        let Some(row) = later::scheduled(&mut self.tx, user, Some(id)).await?.pop() else {
            return Ok(false);
        };
        sqlx::query!("DELETE FROM scheduled_messages WHERE id = $1", id.as_uuid())
            .execute(&mut *self.tx)
            .await?;
        let row = Row::ScheduledMessage(ScheduledMessageRow {
            removed: true,
            ..row
        });
        self.log_in(None, row, id.as_uuid()).await?;
        Ok(true)
    }

    /// A message that was written: if it waited to be, it does no more.
    pub(super) async fn sent_now(&mut self, id: MessageId) -> Result<(), MutationError> {
        self.stop_waiting(id).await.map(drop)
    }

    async fn unschedule_message(&mut self, id: MessageId) -> Result<(), MutationError> {
        if self.stop_waiting(id).await? {
            Ok(())
        } else {
            Err(reject(RejectCode::NotFound))
        }
    }

    async fn remind_of_message(
        &mut self,
        id: MessageId,
        at_ms: Option<i64>,
    ) -> Result<(), MutationError> {
        // A reminder can also be taken back once the channel is archived.
        let said = match at_ms {
            Some(_) => self.live_message(id).await?,
            None => self.message(id).await?,
        };
        let user = self.actor.user;
        let now_ms = calls::clock(&mut self.tx).await?;
        if let Some(at_ms) = at_ms {
            if !can_wait_until(at_ms, now_ms) {
                return Err(reject(RejectCode::Invalid));
            }
            let others = sqlx::query_scalar!(
                r#"SELECT count(*) AS "others!" FROM reminders
                   WHERE user_id = $1 AND message_id <> $2"#,
                user.as_uuid(),
                id.as_uuid()
            )
            .fetch_one(&mut *self.tx)
            .await?;
            if others >= REMINDERS_MAX {
                return Err(reject(RejectCode::Conflict));
            }
            sqlx::query!(
                "INSERT INTO reminders (workspace_id, user_id, message_id, remind_at) \
                 VALUES ($1, $2, $3, to_timestamp($4::bigint::float8 / 1000)) \
                 ON CONFLICT (workspace_id, user_id, message_id) \
                     DO UPDATE SET remind_at = EXCLUDED.remind_at",
                self.workspace.as_uuid(),
                user.as_uuid(),
                id.as_uuid(),
                at_ms
            )
            .execute(&mut *self.tx)
            .await?;
            later::look_at(&mut self.tx, self.workspace, at_ms).await?;
        } else {
            sqlx::query!(
                "DELETE FROM reminders WHERE user_id = $1 AND message_id = $2",
                user.as_uuid(),
                id.as_uuid()
            )
            .execute(&mut *self.tx)
            .await?;
        }
        let row = Row::Reminder(ReminderRow {
            message: id,
            channel: said.channel,
            user,
            at_ms: at_ms.unwrap_or(now_ms),
            removed: at_ms.is_none(),
        });
        self.log_in(None, row, id.as_uuid()).await
    }

    async fn sort_channels(&mut self, layout: ChannelLayout) -> Result<(), MutationError> {
        let mut groups = Vec::with_capacity(layout.groups.len());
        for mut group in layout.groups {
            let name = channel_group_name(&group.name).map(str::to_owned);
            group.name = name.map_err(|_| reject(RejectCode::Invalid))?;
            groups.push(group);
        }
        // Each channel stands in one place.
        let mut seen = HashSet::new();
        let sorted = groups.iter().flat_map(|group| &group.channels);
        let once = (layout.favourites.iter().chain(sorted)).all(|channel| seen.insert(*channel));
        let mut ids = HashSet::new();
        if !once
            || seen.len() > SORTED_CHANNELS_MAX
            || groups.len() > CHANNEL_GROUPS_MAX
            || !groups.iter().all(|group| ids.insert(group.id))
        {
            return Err(reject(RejectCode::Invalid));
        }
        let layout = ChannelLayout { groups, ..layout };
        let user = self.actor.user;
        let kept = serde_json::to_value(&layout).map_err(|_| reject(RejectCode::Invalid))?;
        sqlx::query!(
            "INSERT INTO channel_layouts (workspace_id, user_id, layout) VALUES ($1, $2, $3) \
             ON CONFLICT (workspace_id, user_id) DO UPDATE SET layout = EXCLUDED.layout",
            self.workspace.as_uuid(),
            user.as_uuid(),
            kept
        )
        .execute(&mut *self.tx)
        .await?;
        let row = Row::ChannelLayout(ChannelLayoutRow { user, layout });
        self.log_in(None, row, user.as_uuid()).await
    }
}
