//! Time outs, bans, channel managers and how many people a call holds. Who may do what to whom is
//! decided by `domain`; each is written to the audit log with it.
use domain::{
    ChannelId, DELETED_MESSAGE_DAYS, MembershipStatus, Permission, Powers, UserId, WIPE_DAYS,
    allowed, can_ban_until, can_limit_call, can_manage_channel, can_moderate_channel,
    can_name_manager, can_time_out_until, moderation_reason, powers_over,
};
use protocol::{ChannelBanRow, ChannelMemberRow, MemberRow, Op, RejectCode, Row, TimeOutRow};

use super::{
    MutationError, Write,
    chat::{Place, joined},
    people::held,
    reject,
};
use uuid::Uuid;

use crate::{audit::Kind, chat, mail, moderation};

impl Write {
    pub(super) async fn moderation_op(&mut self, op: Op) -> Result<(), MutationError> {
        match op {
            Op::TimeOut {
                user,
                until_ms,
                reason,
            } => self.time_out(user, until_ms, &reason).await,
            Op::BanFromChannel {
                channel,
                user,
                on: true,
                reason,
            } => self.ban_from_channel(channel, user, &reason).await,
            Op::BanFromChannel {
                channel,
                user,
                on: false,
                ..
            } => self.lift_channel_ban(channel, user).await,
            Op::BanFromWorkspace {
                user,
                on: true,
                until_ms,
                reason,
            } => self.ban_from_workspace(user, until_ms, &reason).await,
            Op::BanFromWorkspace {
                user, on: false, ..
            } => {
                let (_, powers) = self.over(None, user).await?;
                if !powers.ban_workspace {
                    return Err(reject(RejectCode::Forbidden));
                }
                if self.lift_workspace_ban(user).await? {
                    Ok(())
                } else {
                    Err(reject(RejectCode::NotFound))
                }
            }
            Op::SetChannelManager { channel, user, on } => {
                self.set_channel_manager(channel, user, on).await
            }
            Op::SetCallPlaces { channel, most } => self.set_call_places(channel, most).await,
            Op::WipeMessages {
                user,
                channel,
                days,
            } => self.wipe_messages(user, channel, days).await,
            _ => Err(reject(RejectCode::Invalid)),
        }
    }

    /// Who `user` is, and what the actor may do to them, in `place` if there is one.
    pub(super) async fn over(
        &mut self,
        place: Option<&Place>,
        user: UserId,
    ) -> Result<(MemberRow, Powers), MutationError> {
        let (member, role) = self.member(user).await?;
        let place = place.map(|place| (place.room, Some(place.creator)));
        let powers = powers_over(&self.actor, place, user, &held(&role));
        Ok((member, powers))
    }

    /// Deletes what `user` wrote in the last `days`, in `channel` or wherever the actor moderates,
    /// or brings back what this deleted before.
    async fn wipe_messages(
        &mut self,
        user: UserId,
        channel: Option<ChannelId>,
        days: Option<u8>,
    ) -> Result<(), MutationError> {
        if days.is_some_and(|days| !WIPE_DAYS.contains(&days)) {
            return Err(reject(RejectCode::Invalid));
        }
        let (channels, place, name) = if let Some(channel) = channel {
            let place = self.channel(channel).await?;
            let (member, powers) = self.over(Some(&place), user).await?;
            if !powers.ban {
                return Err(reject(RejectCode::Forbidden));
            }
            (vec![channel.as_uuid()], place.called(), member.name)
        } else {
            let (member, powers) = self.over(None, user).await?;
            if !powers.ban_workspace {
                return Err(reject(RejectCode::Forbidden));
            }
            let moderated = self.moderated_channels().await?;
            (moderated, "all channels".to_owned(), member.name)
        };
        let changed = if let Some(days) = days {
            self.wipe(user, &channels, days).await?
        } else {
            self.unwipe(user, &channels).await?
        };
        let many = changed.len();
        if many > 0 {
            let messages = if many == 1 { "message" } else { "messages" };
            let line = match days {
                Some(1) => {
                    format!("Deleted {many} {messages} of {name} from the last day in {place}")
                }
                Some(days) => {
                    format!(
                        "Deleted {many} {messages} of {name} from the last {days} days in {place}"
                    )
                }
                None => format!("Brought back {many} deleted {messages} of {name} in {place}"),
            };
            self.audit(Kind::Member, &line).await?;
        }
        self.log_wiped(&changed).await?;
        if self.changes.is_empty() {
            // Nothing to delete: an acknowledged write still names a change.
            self.log_member(user, "update").await?;
        }
        Ok(())
    }

    /// The channels whose messages the actor may delete.
    async fn moderated_channels(&mut self) -> Result<Vec<Uuid>, MutationError> {
        let ids = sqlx::query_scalar!("SELECT id FROM channels WHERE kind <> 'direct'")
            .fetch_all(&mut *self.tx)
            .await?;
        let mut moderated = Vec::new();
        for id in ids {
            let me = self.actor.user;
            let found = chat::standing(&mut self.tx, ChannelId::from_uuid(id), me).await?;
            if found.is_some_and(|found| can_moderate_channel(&self.actor, found.room)) {
                moderated.push(id);
            }
        }
        Ok(moderated)
    }

    /// Lines about what happened stay: they are about others too.
    async fn wipe(
        &mut self,
        user: UserId,
        channels: &[Uuid],
        days: u8,
    ) -> Result<Vec<Uuid>, MutationError> {
        let ids = sqlx::query_scalar!(
            "UPDATE messages SET deleted_at = now(), deleted_by = $3, wiped = true \
             WHERE author_id = $1 AND channel_id = ANY($2) AND deleted_at IS NULL \
               AND event IS NULL AND created_at > now() - make_interval(days => $4) \
             RETURNING id",
            user.as_uuid(),
            channels,
            self.actor.user.as_uuid(),
            i32::from(days)
        )
        .fetch_all(&mut *self.tx)
        .await?;
        Ok(ids)
    }

    /// Only what this actor may bring back one by one too: see `can_restore_message`.
    async fn unwipe(
        &mut self,
        user: UserId,
        channels: &[Uuid],
    ) -> Result<Vec<Uuid>, MutationError> {
        let anyones = allowed(&self.actor, Permission::ModeratePeople);
        let ids = sqlx::query_scalar!(
            "UPDATE messages SET deleted_at = NULL, deleted_by = NULL, wiped = false \
             WHERE author_id = $1 AND channel_id = ANY($2) AND wiped \
               AND (deleted_by = $3 OR $4) \
               AND deleted_at > now() - make_interval(days => $5) \
             RETURNING id",
            user.as_uuid(),
            channels,
            self.actor.user.as_uuid(),
            anyones,
            DELETED_MESSAGE_DAYS
        )
        .fetch_all(&mut *self.tx)
        .await?;
        Ok(ids)
    }

    /// Logs these messages with every message that shows them: those that pass one on, and those
    /// they answer.
    async fn log_wiped(&mut self, ids: &[Uuid]) -> Result<(), MutationError> {
        let shown = sqlx::query_scalar!(
            r#"SELECT id AS "id!" FROM messages WHERE id = ANY($1) OR shared_id = ANY($1)
               UNION SELECT thread_id FROM messages
                     WHERE id = ANY($1) AND thread_id IS NOT NULL"#,
            ids
        )
        .fetch_all(&mut *self.tx)
        .await?;
        self.log_messages(&shown).await
    }

    async fn time_out(
        &mut self,
        user: UserId,
        until_ms: Option<i64>,
        reason: &str,
    ) -> Result<(), MutationError> {
        let (member, powers) = self.over(None, user).await?;
        if !powers.time_out {
            return Err(reject(RejectCode::Forbidden));
        }
        let reason = moderation_reason(reason).map_err(|_| reject(RejectCode::Invalid))?;
        let now = mail::now_ms();
        let what = if let Some(until) = until_ms {
            if !can_time_out_until(until, now) {
                return Err(reject(RejectCode::Invalid));
            }
            sqlx::query!(
                "INSERT INTO time_outs (workspace_id, user_id, until, by_id, reason) \
                 VALUES ($1, $2, to_timestamp($3::bigint::float8 / 1000), $4, $5) \
                 ON CONFLICT (workspace_id, user_id) DO UPDATE \
                     SET until = EXCLUDED.until, by_id = EXCLUDED.by_id, reason = EXCLUDED.reason",
                self.workspace.as_uuid(),
                user.as_uuid(),
                until,
                self.actor.user.as_uuid(),
                reason
            )
            .execute(&mut *self.tx)
            .await?;
            let what = format!("Timed {} out for {}", member.name, long(until, now));
            because(what, reason)
        } else {
            sqlx::query!("DELETE FROM time_outs WHERE user_id = $1", user.as_uuid())
                .execute(&mut *self.tx)
                .await?;
            format!("Ended the time out of {}", member.name)
        };
        self.audit(Kind::Member, &what).await?;
        let row = Row::TimeOut(TimeOutRow {
            user,
            until_ms,
            by: self.actor.user,
            reason: reason.to_owned(),
        });
        self.log_in(None, row, user.as_uuid()).await
    }

    async fn ban_from_channel(
        &mut self,
        channel: ChannelId,
        user: UserId,
        reason: &str,
    ) -> Result<(), MutationError> {
        let place = self.channel(channel).await?;
        let (member, powers) = self.over(Some(&place), user).await?;
        if !powers.ban {
            return Err(reject(RejectCode::Forbidden));
        }
        let reason = moderation_reason(reason).map_err(|_| reject(RejectCode::Invalid))?;
        // Someone who does not know a private channel must not learn of it by being banned.
        if !self.is_banned(channel, user).await? && self.hears(channel, user).await?.is_none() {
            return Err(reject(RejectCode::Invalid));
        }
        sqlx::query!(
            "INSERT INTO channel_bans (workspace_id, channel_id, user_id, by_id, name, reason) \
             VALUES ($1, $2, $3, $4, $5, $6) \
             ON CONFLICT (workspace_id, channel_id, user_id) DO UPDATE \
                 SET by_id = EXCLUDED.by_id, at = now(), \
                     reason = EXCLUDED.reason",
            self.workspace.as_uuid(),
            channel.as_uuid(),
            user.as_uuid(),
            self.actor.user.as_uuid(),
            place.name,
            reason
        )
        .execute(&mut *self.tx)
        .await?;
        self.end_membership(channel, user).await?;
        let what = format!("Banned {} from {}", member.name, place.called());
        self.audit(Kind::Member, &because(what, reason)).await?;
        let ban = moderation::channel_bans(&mut self.tx, Some((channel, user))).await?;
        self.log_ban(ban, false).await
    }

    async fn lift_channel_ban(
        &mut self,
        channel: ChannelId,
        user: UserId,
    ) -> Result<(), MutationError> {
        let place = self.channel(channel).await?;
        let (member, powers) = self.over(Some(&place), user).await?;
        if !powers.ban {
            return Err(reject(RejectCode::Forbidden));
        }
        let ban = moderation::channel_bans(&mut self.tx, Some((channel, user))).await?;
        if ban.is_empty() {
            return self.already_so(channel.as_uuid()).await;
        }
        sqlx::query!(
            "DELETE FROM channel_bans WHERE channel_id = $1 AND user_id = $2",
            channel.as_uuid(),
            user.as_uuid()
        )
        .execute(&mut *self.tx)
        .await?;
        let what = format!("Lifted the ban of {} from {}", member.name, place.called());
        self.audit(Kind::Member, &what).await?;
        self.log_ban(ban, true).await
    }

    async fn is_banned(&mut self, channel: ChannelId, user: UserId) -> Result<bool, MutationError> {
        let bans = moderation::channel_bans(&mut self.tx, Some((channel, user))).await?;
        Ok(!bans.is_empty())
    }

    async fn log_ban(
        &mut self,
        bans: Vec<ChannelBanRow>,
        lifted: bool,
    ) -> Result<(), MutationError> {
        for ban in bans {
            let channel = ban.channel.as_uuid();
            let row = Row::ChannelBan(ChannelBanRow { lifted, ..ban });
            self.log_in(None, row, channel).await?;
        }
        Ok(())
    }

    /// Suspends someone and refuses invitations to their address, until then if it says when.
    async fn ban_from_workspace(
        &mut self,
        user: UserId,
        until_ms: Option<i64>,
        reason: &str,
    ) -> Result<(), MutationError> {
        let (member, powers) = self.over(None, user).await?;
        if !powers.ban_workspace {
            return Err(reject(RejectCode::Forbidden));
        }
        let reason = moderation_reason(reason).map_err(|_| reject(RejectCode::Invalid))?;
        let now = mail::now_ms();
        if !can_ban_until(until_ms, now) {
            return Err(reject(RejectCode::Invalid));
        }
        // Changing a ban keeps who was suspended before it.
        sqlx::query!(
            "INSERT INTO workspace_bans (workspace_id, user_id, email, by_id, until, reason, \
                 suspended) \
             VALUES ($1, $2, lower($3::text), $4, to_timestamp($5::bigint::float8 / 1000), $6, $7) \
             ON CONFLICT (workspace_id, user_id) DO UPDATE \
                 SET by_id = EXCLUDED.by_id, at = now(), until = EXCLUDED.until, \
                     reason = EXCLUDED.reason",
            self.workspace.as_uuid(),
            user.as_uuid(),
            member.email,
            self.actor.user.as_uuid(),
            until_ms,
            reason,
            member.status == MembershipStatus::Active
        )
        .execute(&mut *self.tx)
        .await?;
        if let Some(until) = until_ms {
            moderation::look_at(&mut self.tx, self.workspace, until).await?;
        }
        // Someone suspended before keeps the reason they were given.
        if member.status == MembershipStatus::Active {
            self.end_access(user, "").await?;
        }
        self.cancel_invitations_of(&member.email).await?;
        let mut what = format!("Banned {} from the workspace", member.name);
        if let Some(until) = until_ms {
            what = format!("{what} for {}", long(until, now));
        }
        self.audit(Kind::Member, &because(what, reason)).await?;
        self.log_member(user, "update").await?;
        for ban in moderation::workspace_bans(&mut self.tx, Some(user)).await? {
            self.log_in(None, Row::WorkspaceBan(ban), user.as_uuid())
                .await?;
        }
        Ok(())
    }

    /// Lets someone back in whom a ban suspended; whether they were banned.
    pub(super) async fn lift_workspace_ban(&mut self, user: UserId) -> Result<bool, MutationError> {
        let by = self.by();
        let changes = moderation::lift(&mut self.tx, self.workspace, Some(by), user).await?;
        let was = !changes.is_empty();
        self.changes.extend(changes);
        Ok(was)
    }

    async fn set_channel_manager(
        &mut self,
        channel: ChannelId,
        user: UserId,
        on: bool,
    ) -> Result<(), MutationError> {
        let place = self.open_channel(channel).await?;
        let (member, role) = self.member(user).await?;
        // Taking it away is always possible, also from someone who became a guest.
        let may = if on {
            can_name_manager(&self.actor, place.room, Some(place.creator), role.kind)
        } else {
            can_manage_channel(&self.actor, place.room, Some(place.creator))
        };
        if !may {
            return Err(reject(RejectCode::Forbidden));
        }
        let named = sqlx::query!(
            "UPDATE channel_members SET manager = $3 WHERE channel_id = $1 AND user_id = $2 \
             RETURNING writes",
            channel.as_uuid(),
            user.as_uuid(),
            on
        )
        .fetch_optional(&mut *self.tx)
        .await?
        .ok_or(reject(RejectCode::Invalid))?;
        let (name, called) = (member.name, place.called());
        let what = if on {
            format!("Made {name} a manager of {called}")
        } else {
            format!("{name} no longer manages {called}")
        };
        self.audit(Kind::Member, &what).await?;
        self.log_channel_member(ChannelMemberRow {
            writes: named.writes,
            manager: on,
            ..joined(channel, user)
        })
        .await
    }

    async fn set_call_places(
        &mut self,
        channel: ChannelId,
        most: Option<u8>,
    ) -> Result<(), MutationError> {
        let place = self.open_channel(channel).await?;
        if !can_manage_channel(&self.actor, place.room, Some(place.creator)) {
            return Err(reject(RejectCode::Forbidden));
        }
        if !place.voice || !most.is_none_or(can_limit_call) {
            return Err(reject(RejectCode::Invalid));
        }
        sqlx::query!(
            "UPDATE channels SET call_places = $2 WHERE id = $1",
            channel.as_uuid(),
            most.map(i16::from)
        )
        .execute(&mut *self.tx)
        .await?;
        self.log_channel(channel).await
    }
}

fn long(until_ms: i64, now_ms: i64) -> String {
    let minutes = until_ms.abs_diff(now_ms).div_ceil(60_000);
    domain::duration_text(u32::try_from(minutes).unwrap_or(u32::MAX))
}

/// An entry of the audit log with the reason that was given.
fn because(what: String, reason: &str) -> String {
    if reason.is_empty() {
        what
    } else {
        format!("{what}: {reason}")
    }
}
