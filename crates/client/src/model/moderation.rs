//! Time outs, bans and calls as the UI reads them, and what this person may do to others.
use std::{cmp::Reverse, collections::HashMap};

use domain::{ChannelId, MembershipStatus, Powers, UserId, can_moderate_channel, powers_over};
use protocol::{CallNow, ChannelBanRow, InCall, Op, Row, TimeOutRow, WorkspaceBanRow};

use super::{Entity, Model, Rows, keep, restore_map};

/// How someone in a channel stands there beside being in it.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Stands {
    pub(super) writes: bool,
    pub(super) manager: bool,
}

/// Someone moved this person from one call to another.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Moved {
    pub from: ChannelId,
    pub to: ChannelId,
    pub by: UserId,
}

/// The calls of the workspace as the server tells them; none of it is stored.
#[derive(Debug, Default)]
pub(super) struct Calls {
    people: HashMap<UserId, InCall>,
    going: HashMap<ChannelId, CallNow>,
    moved: Option<Moved>,
}

impl Calls {
    /// `user` left whatever call they were in, or is in `channel` now.
    pub(super) fn placed(&mut self, me: UserId, user: UserId, channel: Option<ChannelId>) {
        if self
            .people
            .get(&user)
            .is_some_and(|call| Some(call.channel) != channel)
        {
            self.people.remove(&user);
        }
        // Moved or not, that is settled.
        if user == me && self.moved.is_some_and(|moved| Some(moved.from) != channel) {
            self.moved = None;
        }
    }
}

impl Model {
    /// What this person may do to `person`: in `channel` and its call if given, and in the
    /// workspace. Nothing before their rows arrive.
    pub fn powers(&self, channel: Option<ChannelId>, person: UserId) -> Powers {
        let Some((actor, member)) = self.actor(None).zip(self.member(person)) else {
            return Powers::default();
        };
        let place = channel
            .and_then(|channel| self.channel(channel))
            .map(|row| (self.room_of(row, self.me), row.creator));
        powers_over(&actor, place, person, &self.held(member))
    }

    /// The time out `user` is in now, with its reason and end. This person's own always comes;
    /// others' only for whoever may time people out.
    pub fn time_out(&self, user: UserId) -> Option<&TimeOutRow> {
        let now = crate::now_ms();
        let row = self.shown.time_outs.get(&user)?;
        row.until_ms.filter(|&until| until > now).map(|_| row)
    }

    /// Everyone who is timed out now, the first to end first.
    pub fn time_outs(&self) -> Vec<&TimeOutRow> {
        let users = self.shown.time_outs.keys();
        let mut rows: Vec<_> = users.filter_map(|&user| self.time_out(user)).collect();
        rows.sort_by_key(|row| (row.until_ms, row.user));
        rows
    }

    /// Who is banned from a channel, the last banned first; only for whoever moderates it.
    pub fn channel_bans(&self, channel: ChannelId) -> Vec<&ChannelBanRow> {
        // Who moderated it before may still hold the rows.
        let moderates = (self.actor(None).zip(self.channel(channel)))
            .is_some_and(|(actor, row)| can_moderate_channel(&actor, self.room_of(row, self.me)));
        self.bans(|ban| moderates && ban.channel == channel)
    }

    /// Whether someone is banned from a channel, as far as this person may know.
    pub fn is_banned(&self, channel: ChannelId, user: UserId) -> bool {
        self.channel_bans(channel)
            .iter()
            .any(|ban| ban.user == user)
    }

    /// The channels this person is banned from, the last first.
    pub fn banned_from(&self) -> Vec<&ChannelBanRow> {
        self.bans(|ban| ban.user == self.me)
    }

    fn bans(&self, pick: impl Fn(&ChannelBanRow) -> bool) -> Vec<&ChannelBanRow> {
        let bans = self.shown.channel_bans.values();
        let mut bans: Vec<_> = bans.filter(|ban| !ban.lifted && pick(ban)).collect();
        bans.sort_by_key(|ban| (Reverse(ban.at_ms), ban.channel, ban.user));
        bans
    }

    /// Who is banned from the workspace, the last banned first; only for whoever manages members.
    pub fn workspace_bans(&self) -> Vec<&WorkspaceBanRow> {
        let bans = self.shown.workspace_bans.values();
        let mut bans: Vec<_> = bans.filter(|ban| !ban.lifted).collect();
        bans.sort_by_key(|ban| (Reverse(ban.at_ms), ban.user));
        bans
    }

    /// The ban that keeps `email` from being invited, if any.
    pub fn banned_email(&self, email: &str) -> Option<&WorkspaceBanRow> {
        let email = email.trim().to_lowercase();
        let mut bans = self.shown.workspace_bans.values();
        bans.find(|ban| !ban.lifted && ban.email == email)
    }

    /// Who was named to moderate a channel, in a stable order; whoever made it does so too.
    pub fn channel_managers(&self, channel: ChannelId) -> Vec<UserId> {
        self.people_of(channel, |stands| stands.manager)
    }

    /// How `user` is in the call they are in; `None` when in none this person may see, or from a
    /// server that does not say.
    pub fn in_call(&self, user: UserId) -> Option<&InCall> {
        self.chat.calls.people.get(&user)
    }

    /// The call going on in a channel: since when, and what it is about.
    pub fn call(&self, channel: ChannelId) -> Option<&CallNow> {
        self.chat.calls.going.get(&channel)
    }

    /// The call this person was moved to, until they are in it or out of the one they were in:
    /// ask for a pass into `to`, join it and say so with `Engine::set_voice`.
    pub const fn moved(&self) -> Option<Moved> {
        self.chat.calls.moved
    }

    pub(crate) fn see_in_call(&mut self, call: InCall) {
        self.chat.calls.people.insert(call.user, call);
    }

    pub(crate) fn see_call(&mut self, call: CallNow) {
        if call.began_ms.is_some() {
            self.chat.calls.going.insert(call.channel, call);
        } else {
            self.chat.calls.going.remove(&call.channel);
        }
    }

    pub(crate) const fn see_moved(&mut self, moved: Moved) {
        self.chat.calls.moved = Some(moved);
    }

    /// Shows the ban of a member, or a time out, as confirmed.
    pub(super) fn restore_moderation(&mut self, entity: Entity) {
        let (shown, confirmed) = (&mut self.shown, &self.confirmed);
        match entity {
            Entity::TimeOut(id) => restore_map(&mut shown.time_outs, &confirmed.time_outs, id),
            Entity::Member(id) => {
                restore_map(&mut shown.workspace_bans, &confirmed.workspace_bans, id);
            }
            Entity::Channel(id) => {
                shown.channel_bans.retain(|&(of, _), _| of != id);
                let bans = confirmed.channel_bans.iter();
                let bans = bans.filter(|&(&(of, _), _)| of == id);
                shown
                    .channel_bans
                    .extend(bans.map(|(key, ban)| (*key, ban.clone())));
            }
            _ => {}
        }
    }

    /// `inverse` for moderation: how it was before, so undoing a lifted ban sets it again.
    pub(super) fn moderation_inverse(&self, op: &Op) -> Option<Op> {
        match op {
            Op::TimeOut { user, .. } => {
                let was = self.time_out(*user);
                Some(Op::TimeOut {
                    user: *user,
                    until_ms: was.and_then(|row| row.until_ms),
                    reason: was.map_or_else(String::new, |row| row.reason.clone()),
                })
            }
            Op::BanFromChannel { channel, user, .. } => {
                let was = self.shown.channel_bans.get(&(*channel, *user));
                let was = was.filter(|ban| !ban.lifted);
                Some(Op::BanFromChannel {
                    channel: *channel,
                    user: *user,
                    on: was.is_some(),
                    reason: was.map_or_else(String::new, |ban| ban.reason.clone()),
                })
            }
            Op::BanFromWorkspace { user, .. } => {
                let was = self.shown.workspace_bans.get(user);
                let was = was.filter(|ban| !ban.lifted);
                Some(Op::BanFromWorkspace {
                    user: *user,
                    on: was.is_some(),
                    until_ms: was.and_then(|ban| ban.until_ms),
                    reason: was.map_or_else(String::new, |ban| ban.reason.clone()),
                })
            }
            Op::SetChannelManager { channel, user, .. } => Some(Op::SetChannelManager {
                channel: *channel,
                user: *user,
                on: self.channel_managers(*channel).contains(user),
            }),
            Op::SetRingsFrom { .. } => Some(Op::SetRingsFrom {
                from: self.rings_from(),
            }),
            // What was brought back is not deleted again by an undo.
            Op::WipeMessages {
                user,
                channel,
                days,
            } => days.map(|_| Op::WipeMessages {
                user: *user,
                channel: *channel,
                days: None,
            }),
            Op::SetCallPlaces { channel, .. } => Some(Op::SetCallPlaces {
                channel: *channel,
                most: self.channel(*channel)?.call_places,
            }),
            _ => None,
        }
    }
}

impl Rows {
    /// `put` for time outs and bans.
    pub(super) fn put_moderation(&mut self, row: Row) -> Option<Entity> {
        match row {
            Row::TimeOut(row) => Some(Entity::TimeOut(keep(&mut self.time_outs, row.user, row))),
            Row::ChannelBan(row) => {
                let channel = row.channel;
                self.channel_bans.insert((channel, row.user), row);
                Some(Entity::Channel(channel))
            }
            Row::WorkspaceBan(row) => Some(Entity::Member(keep(
                &mut self.workspace_bans,
                row.user,
                row,
            ))),
            _ => None,
        }
    }

    pub(super) fn is_banned(&self, channel: ChannelId, user: UserId) -> bool {
        let ban = self.channel_bans.get(&(channel, user));
        ban.is_some_and(|ban| !ban.lifted)
    }
}

/// The optimistic effect of moderation.
pub(super) fn apply_op(me: UserId, rows: &mut Rows, op: &Op) {
    match op {
        Op::TimeOut {
            user,
            until_ms,
            reason,
        } => {
            let row = TimeOutRow {
                user: *user,
                until_ms: *until_ms,
                by: me,
                reason: reason.trim().to_owned(),
            };
            rows.time_outs.insert(*user, row);
        }
        Op::BanFromChannel {
            channel,
            user,
            on,
            reason,
        } => {
            let name = rows.channels.get(channel).map(|row| row.name.clone());
            let row = ChannelBanRow {
                channel: *channel,
                user: *user,
                name: name.unwrap_or_default(),
                by: me,
                at_ms: crate::now_ms(),
                reason: reason.trim().to_owned(),
                lifted: !on,
            };
            rows.channel_bans.insert((*channel, *user), row);
            if *on {
                rows.channel_members.remove(&(*channel, *user));
            }
        }
        Op::BanFromWorkspace {
            user,
            on,
            until_ms,
            reason,
        } => {
            let Some(member) = rows.members.get_mut(user) else {
                return;
            };
            member.status = if *on {
                MembershipStatus::Archived
            } else {
                MembershipStatus::Active
            };
            let row = WorkspaceBanRow {
                user: *user,
                email: member.email.clone(),
                by: me,
                at_ms: crate::now_ms(),
                until_ms: *until_ms,
                reason: reason.trim().to_owned(),
                lifted: !on,
            };
            rows.workspace_bans.insert(*user, row);
        }
        Op::SetChannelManager { channel, user, on } => {
            if let Some(stands) = rows.channel_members.get_mut(&(*channel, *user)) {
                stands.manager = *on;
            }
        }
        Op::SetCallPlaces { channel, most } => {
            if let Some(row) = rows.channels.get_mut(channel) {
                row.call_places = *most;
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests;
