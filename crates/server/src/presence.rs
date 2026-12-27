//! Who is online, who is typing, who is in which voice channel and who has which issue open, per workspace. In memory only: never
//! written to PostgreSQL, gone when the server restarts, rebuilt as clients reconnect.
use std::{
    collections::HashMap,
    sync::{Mutex, PoisonError},
};

use domain::{ChannelId, IssueId, MessageId, Online, ProjectId, UserId};
use tokio::sync::broadcast;

/// Moves are small and frequent; a receiver that falls behind just misses some.
const BUFFER: usize = 256;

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
}

pub(crate) struct Board {
    moves: broadcast::Sender<Move>,
    /// By socket: one person may have the app open on two devices.
    now: Mutex<HashMap<u64, Seen>>,
    /// Also by socket; a person is as present as on the device where they are most.
    here: Mutex<HashMap<u64, (UserId, Online)>>,
    /// The voice channel each person is in and the socket that said so last: a person is in one
    /// call, on one device.
    talks: Mutex<HashMap<UserId, (u64, ChannelId)>>,
}

impl Board {
    pub(crate) fn new() -> Self {
        Self {
            moves: broadcast::channel(BUFFER).0,
            now: Mutex::new(HashMap::new()),
            here: Mutex::new(HashMap::new()),
            talks: Mutex::new(HashMap::new()),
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

    /// Records the voice channel the person at `socket` is in, or that they left it; what another
    /// of their devices said since stays. Returns the other channel another device was in.
    pub(crate) fn talk(
        &self,
        socket: u64,
        user: UserId,
        channel: Option<ChannelId>,
    ) -> Option<ChannelId> {
        let mut talks = self.talks.lock().unwrap_or_else(PoisonError::into_inner);
        let was = talks.get(&user).copied();
        match channel {
            Some(channel) => {
                talks.insert(user, (socket, channel));
            }
            None if was.is_some_and(|(of, _)| of == socket) => {
                talks.remove(&user);
            }
            None => return None,
        }
        if was.map(|(_, channel)| channel) != channel {
            // Under the lock, and maybe to no one, as in `set`.
            self.moves.send(Move::Talks(user, channel)).ok();
        }
        was.filter(|&(of, before)| of != socket && Some(before) != channel)
            .map(|(_, before)| before)
    }

    /// The voice channel `user` is in from `socket`.
    pub(crate) fn talks_at(&self, socket: u64, user: UserId) -> Option<ChannelId> {
        let talks = self.talks.lock().unwrap_or_else(PoisonError::into_inner);
        let &(of, channel) = talks.get(&user)?;
        (of == socket).then_some(channel)
    }

    /// The voice channel of each person who is in one.
    pub(crate) fn talking(&self) -> HashMap<UserId, ChannelId> {
        let talks = self.talks.lock().unwrap_or_else(PoisonError::into_inner);
        let people = talks.iter();
        people
            .map(|(&user, &(_, channel))| (user, channel))
            .collect()
    }

    /// A closed socket stops looking and talking, and its person is no longer there.
    pub(crate) fn leave(&self, socket: u64, user: UserId) {
        self.set_online(socket, user, Online::Offline);
        self.talk(socket, user, None);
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
