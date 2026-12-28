//! Who is online, who is typing, who is in which call and how, and who has which issue open, per
//! workspace. In memory only: never written to PostgreSQL, gone when the server restarts, rebuilt
//! as clients reconnect.
use std::{
    collections::{HashMap, HashSet},
    sync::{Mutex, PoisonError},
    time::{Duration, Instant},
};

use domain::{ChannelId, IssueId, MessageId, Online, ProjectId, UserId};
use protocol::{CallNow, InCall};
use tokio::sync::broadcast;

use crate::mail::now_ms;

/// Moves are small and frequent; a receiver that falls behind just misses some.
const BUFFER: usize = 256;
/// Whoever is back in a call this soon after their connection was lost was there all the time.
pub(crate) const AGAIN: Duration = Duration::from_secs(60);

/// Where a person is looking, on any of their devices.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Seen {
    pub(crate) user: UserId,
    pub(crate) viewing: Option<(IssueId, ProjectId)>,
}

impl Seen {
    /// What a member who sees projects by `sees` may learn: the issue only if they can see its
    /// project, else that this person looks at nothing they share.
    pub(crate) fn told(&self, sees: impl Fn(ProjectId) -> bool) -> Option<IssueId> {
        self.viewing
            .filter(|&(_, project)| sees(project))
            .map(|(issue, _)| issue)
    }
}

/// What a workspace's sockets are told as it happens; each passes on what its member may know.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Move {
    Looks(Seen),
    Online(UserId, Online),
    Types {
        user: UserId,
        channel: ChannelId,
        thread: Option<MessageId>,
    },
    /// In this voice channel now, or in none.
    Talks(UserId, Option<ChannelId>),
    /// Something about how this person is in their call is new; the board says what.
    How(UserId),
    /// This channel's call began, ended or is about something else.
    Call(ChannelId),
    /// What rings for this person, or whom they ring, is new; the database says what.
    Rings(UserId),
    /// Whoever talks from this socket is to go to another call.
    Moved {
        socket: u64,
        from: ChannelId,
        to: ChannelId,
        by: UserId,
    },
}

/// What moderators took from someone in a call, and who did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Limits {
    pub(crate) muted_by: Option<UserId>,
    pub(crate) sound_off_by: Option<UserId>,
}

#[derive(Clone, Copy)]
struct Talker {
    /// The one that said so last: a person is in one call, on one device.
    socket: u64,
    channel: ChannelId,
    since_ms: i64,
    /// Their own microphone and sound; empty until their app says, which an older one never does.
    own: Option<(bool, bool)>,
    limits: Limits,
}

struct Going {
    began_ms: i64,
    about: String,
    /// Since when nobody is in it, because the last connection was lost.
    lost: Option<Instant>,
}

#[derive(Default)]
struct Calls {
    talkers: HashMap<UserId, Talker>,
    going: HashMap<ChannelId, Going>,
    /// Whose connection was lost in a call, when, and since when they were in it.
    lost: HashMap<UserId, (Instant, ChannelId, i64)>,
}

impl Calls {
    fn has(&self, channel: ChannelId) -> bool {
        self.talkers.values().any(|other| other.channel == channel)
    }

    /// Someone came into `channel`: its call goes on, or a new one begins.
    fn begin(&mut self, channel: ChannelId) {
        let going = self.going.get_mut(&channel);
        match going.filter(|call| call.lost.is_none_or(|at| at.elapsed() < AGAIN)) {
            Some(call) => call.lost = None,
            None => {
                self.going.insert(
                    channel,
                    Going {
                        began_ms: now_ms(),
                        about: String::new(),
                        lost: None,
                    },
                );
            }
        }
    }

    /// Someone left `channel`: with the last one its call is over, unless one may still return.
    fn leave(&mut self, channel: ChannelId) {
        if self.has(channel) {
            return;
        }
        let returns =
            |&(at, place, _): &(Instant, ChannelId, i64)| place == channel && at.elapsed() < AGAIN;
        if self.lost.values().any(returns) {
            if let Some(call) = self.going.get_mut(&channel) {
                call.lost = Some(Instant::now());
            }
        } else {
            self.going.remove(&channel);
        }
    }
}

pub(crate) struct Board {
    moves: broadcast::Sender<Move>,
    /// By socket: one person may have the app open on two devices.
    now: Mutex<HashMap<u64, Seen>>,
    /// Also by socket; a person is as present as on the device where they are most.
    here: Mutex<HashMap<u64, (UserId, Online)>>,
    calls: Mutex<Calls>,
}

impl Board {
    pub(crate) fn new() -> Self {
        Self {
            moves: broadcast::channel(BUFFER).0,
            now: Mutex::new(HashMap::new()),
            here: Mutex::new(HashMap::new()),
            calls: Mutex::new(Calls::default()),
        }
    }

    pub(crate) fn subscribe(&self) -> broadcast::Receiver<Move> {
        self.moves.subscribe()
    }

    /// Records where `socket` looks now and tells every socket where its person looks: at
    /// this issue, or, when this device closed one, at whatever their other device shows.
    pub(crate) fn set(&self, socket: u64, seen: Seen) {
        let mut now = self.now.lock().unwrap_or_else(PoisonError::into_inner);
        if seen.viewing.is_some() {
            now.insert(socket, seen);
        } else {
            now.remove(&socket);
        }
        let told = if seen.viewing.is_some() {
            seen
        } else {
            now.values()
                .find(|other| other.user == seen.user)
                .copied()
                .unwrap_or(seen)
        };
        // Sent under the lock, so a newcomer's `current` and its subscription agree.
        // No receivers means no one to tell.
        self.moves.send(Move::Looks(told)).ok();
    }

    /// Records whether the person at `socket` is at their computer; everyone hears when that
    /// changes how present they are over all their devices.
    pub(crate) fn set_online(&self, socket: u64, user: UserId, online: Online) {
        let mut here = self.here.lock().unwrap_or_else(PoisonError::into_inner);
        let before = most(&here, user);
        if online == Online::Offline {
            here.remove(&socket);
        } else {
            here.insert(socket, (user, online));
        }
        let after = most(&here, user);
        if before != after {
            // Under the lock, and maybe to no one, as in `set`.
            self.moves.send(Move::Online(user, after)).ok();
        }
    }

    /// How present each person is who is online at all.
    pub(crate) fn online(&self) -> HashMap<UserId, Online> {
        let here = self.here.lock().unwrap_or_else(PoisonError::into_inner);
        let people = here.values();
        people.map(|&(user, _)| (user, most(&here, user))).collect()
    }

    /// Tells the others that `user` is typing.
    pub(crate) fn types(&self, user: UserId, channel: ChannelId, thread: Option<MessageId>) {
        let typing = Move::Types {
            user,
            channel,
            thread,
        };
        self.moves.send(typing).ok();
    }

    /// Records the voice channel the person at `socket` is in and what moderators took from them
    /// there, or that they left it; what another of their devices said since stays. Returns the
    /// other channel another device was in.
    pub(crate) fn talk(
        &self,
        socket: u64,
        user: UserId,
        place: Option<(ChannelId, Limits)>,
    ) -> Option<ChannelId> {
        let mut calls = self.calls.lock().unwrap_or_else(PoisonError::into_inner);
        let was = calls.talkers.get(&user).copied();
        let Some((channel, limits)) = place else {
            let was = was.filter(|was| was.socket == socket)?;
            self.hang_up(&mut calls, user, was.channel);
            return None;
        };
        let lost = calls.lost.remove(&user);
        let same = was.filter(|was| was.channel == channel);
        let returned = lost
            .filter(|&(at, place, _)| place == channel && at.elapsed() < AGAIN)
            .map(|(_, _, since_ms)| since_ms);
        let talker = Talker {
            socket,
            channel,
            since_ms: same
                .map(|was| was.since_ms)
                .or(returned)
                .unwrap_or_else(now_ms),
            own: same
                .filter(|was| was.socket == socket)
                .and_then(|was| was.own),
            limits,
        };
        calls.talkers.insert(user, talker);
        calls.begin(channel);
        // Under the lock, and maybe to no one, as in `set`.
        if same.is_none() {
            self.moves.send(Move::Talks(user, Some(channel))).ok();
        }
        self.moves.send(Move::How(user)).ok();
        self.moves.send(Move::Call(channel)).ok();
        let before = was.filter(|was| was.channel != channel)?;
        calls.leave(before.channel);
        self.moves.send(Move::Call(before.channel)).ok();
        (before.socket != socket).then_some(before.channel)
    }

    fn hang_up(&self, calls: &mut Calls, user: UserId, channel: ChannelId) {
        calls.talkers.remove(&user);
        calls.leave(channel);
        self.moves.send(Move::Talks(user, None)).ok();
        self.moves.send(Move::Call(channel)).ok();
    }

    /// Takes `user` off the list of `channel`'s call; with `since_ms` only if they were there all
    /// the time since. Whether they were.
    pub(crate) fn take_out(&self, user: UserId, channel: ChannelId, since_ms: Option<i64>) -> bool {
        let mut calls = self.calls.lock().unwrap_or_else(PoisonError::into_inner);
        let there = calls.talkers.get(&user).is_some_and(|talker| {
            talker.channel == channel && since_ms.is_none_or(|since| since == talker.since_ms)
        });
        if there {
            self.hang_up(&mut calls, user, channel);
        }
        there
    }

    /// Records whether the person at `socket` has their own microphone and sound off.
    pub(crate) fn tell(&self, socket: u64, user: UserId, muted: bool, sound_off: bool) {
        let mut calls = self.calls.lock().unwrap_or_else(PoisonError::into_inner);
        let own = Some((muted, sound_off));
        if let Some(talker) = calls.talkers.get_mut(&user)
            && talker.socket == socket
            && talker.own != own
        {
            talker.own = own;
            self.moves.send(Move::How(user)).ok();
        }
    }

    /// Records what moderators took from `user` in `channel`'s call.
    pub(crate) fn limit(&self, user: UserId, channel: ChannelId, limits: Limits) {
        let mut calls = self.calls.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(talker) = calls.talkers.get_mut(&user)
            && talker.channel == channel
            && talker.limits != limits
        {
            talker.limits = limits;
            self.moves.send(Move::How(user)).ok();
        }
    }

    /// Says what `channel`'s call is about, if there is one.
    pub(crate) fn set_about(&self, channel: ChannelId, about: &str) {
        let mut calls = self.calls.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(call) = calls.going.get_mut(&channel)
            && call.lost.is_none()
            && call.about != about
        {
            about.clone_into(&mut call.about);
            self.moves.send(Move::Call(channel)).ok();
        }
    }

    /// Asks the app of `user`, who is in the call of `from`, to go to that of `to`. Returns since
    /// when they are there; `None` when their app would not understand.
    pub(crate) fn send_on(
        &self,
        user: UserId,
        (from, to): (ChannelId, ChannelId),
        by: UserId,
    ) -> Option<i64> {
        let calls = self.calls.lock().unwrap_or_else(PoisonError::into_inner);
        let talker = calls.talkers.get(&user)?;
        if talker.channel != from || talker.own.is_none() {
            return None;
        }
        let moved = Move::Moved {
            socket: talker.socket,
            from,
            to,
            by,
        };
        self.moves.send(moved).ok()?;
        Some(talker.since_ms)
    }

    /// The voice channel `user` is in from `socket`.
    pub(crate) fn talks_at(&self, socket: u64, user: UserId) -> Option<ChannelId> {
        let calls = self.calls.lock().unwrap_or_else(PoisonError::into_inner);
        let talker = calls.talkers.get(&user)?;
        (talker.socket == socket).then_some(talker.channel)
    }

    /// The voice channel of each person who is in one.
    pub(crate) fn talking(&self) -> HashMap<UserId, ChannelId> {
        let calls = self.calls.lock().unwrap_or_else(PoisonError::into_inner);
        let talkers = calls.talkers.iter();
        talkers
            .map(|(&user, talker)| (user, talker.channel))
            .collect()
    }

    /// How everyone is who is in a call.
    pub(crate) fn everyone_in_calls(&self) -> HashMap<UserId, InCall> {
        let users = self.talking().into_keys();
        users
            .filter_map(|user| Some((user, self.in_call(user)?)))
            .collect()
    }

    /// The channels to whose call someone may still return who lost the connection.
    pub(crate) fn awaited(&self) -> HashSet<ChannelId> {
        let calls = self.calls.lock().unwrap_or_else(PoisonError::into_inner);
        let lost = calls.lost.values().filter(|(at, ..)| at.elapsed() < AGAIN);
        lost.map(|&(_, channel, _)| channel).collect()
    }

    /// Tells every device of `user` how the rings stand.
    pub(crate) fn ring(&self, user: UserId) {
        self.moves.send(Move::Rings(user)).ok();
    }

    /// How `user` is in their call, if they are in one.
    pub(crate) fn in_call(&self, user: UserId) -> Option<InCall> {
        let calls = self.calls.lock().unwrap_or_else(PoisonError::into_inner);
        let talker = calls.talkers.get(&user)?;
        let (muted, sound_off) = talker.own.unwrap_or_default();
        Some(InCall {
            user,
            channel: talker.channel,
            since_ms: talker.since_ms,
            muted,
            sound_off,
            muted_by: talker.limits.muted_by,
            sound_off_by: talker.limits.sound_off_by,
        })
    }

    /// The calls that go on now, or `only` one channel's.
    pub(crate) fn calls(&self, only: Option<ChannelId>) -> Vec<CallNow> {
        let calls = self.calls.lock().unwrap_or_else(PoisonError::into_inner);
        let going = calls.going.iter();
        going
            .filter(|&(&channel, call)| {
                call.lost.is_none() && only.is_none_or(|only| only == channel)
            })
            .map(|(&channel, call)| CallNow {
                channel,
                began_ms: Some(call.began_ms),
                about: call.about.clone(),
            })
            .collect()
    }

    /// A closed socket stops looking and talking, and its person is no longer there.
    pub(crate) fn leave(&self, socket: u64, user: UserId) {
        self.set_online(socket, user, Online::Offline);
        self.lose(socket, user);
        let was = self
            .now
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .contains_key(&socket);
        if was {
            self.set(
                socket,
                Seen {
                    user,
                    viewing: None,
                },
            );
        }
    }

    /// The connection of someone in a call is gone; for a while they count as there when they return.
    fn lose(&self, socket: u64, user: UserId) {
        let mut calls = self.calls.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(talker) = calls.talkers.get(&user).copied()
            && talker.socket == socket
        {
            let lost = (Instant::now(), talker.channel, talker.since_ms);
            calls.lost.insert(user, lost);
            self.hang_up(&mut calls, user, talker.channel);
        }
    }

    /// Where each person looking at something looks now, one entry per person.
    pub(crate) fn current(&self) -> HashMap<UserId, Seen> {
        self.now
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .values()
            .map(|seen| (seen.user, *seen))
            .collect()
    }
}

fn most(here: &HashMap<u64, (UserId, Online)>, user: UserId) -> Online {
    let devices = here.values().filter(|&&(of, _)| of == user);
    devices.map(|&(_, online)| online).max().unwrap_or_default()
}

#[cfg(test)]
mod tests;
