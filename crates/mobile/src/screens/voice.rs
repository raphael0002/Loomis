//! The call of a channel, and what this person can do with someone.
use std::cmp::Reverse;

use domain::{
    ALONE_ASKS_MS, ALONE_MAX_MS, Actor, ChannelId, ChannelKind, MembershipStatus, REASON_MAX,
    Shows, TIME_OUTS_MS, UserId, WAITS_ASKS_MS, WAITS_MAX_MS, WIPE_DAYS, call_places,
    can_add_to_channel, can_name_manager, can_open_direct, can_post, can_share_screen,
    direct_channel,
};
use protocol::ChannelRow;

use super::View;
use crate::message::{InCallNow, Invitee, MoveTo, MovedTo, PersonData, Seat, VoiceData};

impl View<'_> {
    pub(super) fn voice(&self, channel: ChannelId) -> Option<VoiceData> {
        let row = self.model.channel(channel)?;
        if !self.model.has_calls(channel) {
            return None;
        }
        let me = self.model.actor(None)?;
        let room = self.model.room(channel)?;
        let direct = row.kind == ChannelKind::Direct;
        let call = self.model.call(channel);
        let moved = self.model.moved().filter(|moved| moved.from == channel);
        let (alone_asks_ms, alone_leaves_ms) = if direct {
            (ALONE_ASKS_MS, ALONE_MAX_MS)
        } else {
            (WAITS_ASKS_MS, WAITS_MAX_MS)
        };
        Some(VoiceData {
            channel,
            name: self.chat_name(row),
            direct,
            began_ms: call.and_then(|call| call.began_ms),
            about: call.map_or_default(|call| call.about.clone()),
            places: call_places(row.call_places),
            seats: self.seats(channel),
            may_speak: !row.archived && can_post(&me, room),
            may_show: !row.archived && can_share_screen(&me, room),
            invite: if direct || row.archived {
                Vec::new()
            } else {
                self.invitees(&me, row)
            },
            moved: moved.and_then(|moved| {
                Some(MovedTo {
                    channel: moved.to,
                    name: self.chat_name(self.model.channel(moved.to)?),
                    by: self.first(moved.by),
                })
            }),
            alone_asks_ms,
            alone_leaves_ms,
        })
    }

    pub(super) fn seats(&self, channel: ChannelId) -> Vec<Seat> {
        let mut users = self.model.in_voice(channel);
        users.sort_by_key(|&user| {
            // Whose arrival is not told yet is the newest.
            let call = self.model.in_call(user);
            (call.map_or(i64::MAX, |call| call.since_ms), user)
        });
        let seat = |user: UserId| {
            let call = self.model.in_call(user);
            Some(Seat {
                person: self.person(user)?,
                me: user == self.model.me(),
                muted: call.is_some_and(|call| call.muted),
                sound_off: call.is_some_and(|call| call.sound_off),
                muted_by: call.and_then(|call| call.muted_by).map(|by| self.first(by)),
                sound_off_by: call
                    .and_then(|call| call.sound_off_by)
                    .map(|by| self.first(by)),
                shows: call.map_or_else(Shows::default, |call| call.shows),
            })
        };
        users.into_iter().filter_map(seat).collect()
    }

    /// Who can be rung into the call and is not in it.
    fn invitees(&self, me: &Actor, row: &ChannelRow) -> Vec<Invitee> {
        let Some(room) = self.model.room(row.id) else {
            return Vec::new();
        };
        let inside = self.model.in_voice(row.id);
        let members = self.model.channel_members(row.id);
        let mut people: Vec<_> = self
            .model
            .members()
            .filter(|member| member.user != me.user && !inside.contains(&member.user))
            .filter_map(|member| {
                let rings = self.model.may_ring(row.id, member.user);
                let kind = self.model.held(member).kind;
                let joins = !rings
                    && !members.contains(&member.user)
                    && !self.model.is_banned(row.id, member.user)
                    && can_add_to_channel(me, room, kind, member.status);
                (rings || joins).then_some((member.user, joins))
            })
            .filter_map(|(user, joins)| {
                Some(Invitee {
                    person: self.person(user)?,
                    status: self.model.status(user).into(),
                    joins,
                })
            })
            .collect();
        people.sort_by(|a, b| {
            let key = |one: &Invitee| (one.joins, one.person.name.to_lowercase(), one.person.id);
            key(a).cmp(&key(b))
        });
        people
    }

    /// `user`, in `channel` if the sheet was opened there.
    pub(super) fn person_data(
        &self,
        user: UserId,
        channel: Option<ChannelId>,
    ) -> Option<PersonData> {
        let member = self.model.member(user)?;
        let me = self.model.actor(None)?;
        let role = self.model.role_of(member).map(|role| role.name.as_str());
        let title = Some(member.title.as_str()).filter(|title| !title.is_empty());
        let direct = direct_channel(me.user, user);
        let active = member.status == MembershipStatus::Active;
        let powers = self.model.powers(channel, user);
        let row = channel.and_then(|channel| self.model.channel(channel));
        let inside = channel.is_some_and(|channel| {
            let members = self.model.channel_members(channel);
            members.contains(&user)
        });
        let timed_out = self.model.time_out(user).filter(|_| powers.time_out);
        Some(PersonData {
            person: self.person(user)?,
            me: user == me.user,
            role: title.or(role).unwrap_or_default().to_owned(),
            status: self.model.status(user).into(),
            direct,
            may_message: user != me.user
                && active
                && (self.model.channel(direct).is_some()
                    || can_open_direct(&me, user, member.status)),
            may_call: user != me.user
                && self.model.voice_offered()
                && self.model.may_ring(direct, user),
            call_runs: !self.model.in_voice(direct).is_empty(),
            channel,
            in_call: channel
                .filter(|&channel| powers.call && self.model.in_voice(channel).contains(&user))
                .map(|channel| self.in_call_now(user, channel)),
            manager: row
                .filter(|row| inside && self.names_manager(&me, row, user))
                .map(|row| self.model.channel_managers(row.id).contains(&user)),
            may_remove: powers.remove && inside,
            may_ban: powers.ban,
            may_time_out: powers.time_out,
            may_suspend: powers.suspend,
            may_ban_workspace: powers.ban_workspace,
            timed_out_until: timed_out.and_then(|row| row.until_ms),
            time_outs_ms: TIME_OUTS_MS.to_vec(),
            wipe_days: WIPE_DAYS.to_vec(),
            reason_max: REASON_MAX,
        })
    }

    fn in_call_now(&self, user: UserId, channel: ChannelId) -> InCallNow {
        let call = self.model.in_call(user);
        InCallNow {
            muted: call.is_some_and(|call| call.muted_by.is_some()),
            sound_off: call.is_some_and(|call| call.sound_off_by.is_some()),
            moves: self.moves(user, channel),
        }
    }

    /// The calls `user` can be moved to from `channel`, the ones with people first.
    fn moves(&self, user: UserId, channel: ChannelId) -> Vec<MoveTo> {
        let member = self.model.member(user);
        let guest = member.is_none_or(|member| self.model.held(member).kind.guest());
        let channels = self.model.channels().into_iter();
        let mut moves: Vec<_> = channels
            .filter(|row| row.voice && row.id != channel)
            .filter(|row| {
                let open = row.kind == ChannelKind::Public && !guest;
                open || self.model.channel_members(row.id).contains(&user)
            })
            .map(|row| MoveTo {
                channel: row.id,
                name: row.name.clone(),
                people: self.model.in_voice(row.id).len(),
            })
            .collect();
        moves.sort_by(|a, b| (Reverse(a.people), &a.name).cmp(&(Reverse(b.people), &b.name)));
        moves
    }

    /// Whether this person may let `user` moderate a channel. Whoever made it does so anyway.
    pub(crate) fn names_manager(&self, me: &Actor, row: &ChannelRow, user: UserId) -> bool {
        let place = self.model.room(row.id).zip(self.model.member(user));
        place.is_some_and(|(room, member)| {
            user != me.user
                && row.creator != Some(user)
                && can_name_manager(me, room, row.creator, self.model.held(member).kind)
        })
    }
}
