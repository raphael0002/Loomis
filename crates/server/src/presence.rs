//! Who has which issue open, per workspace. In memory only: never written to PostgreSQL, gone
//! when the server restarts, rebuilt as clients reconnect.
use std::{
    collections::HashMap,
    sync::{Mutex, PoisonError},
};

use domain::{IssueId, ProjectId, UserId};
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

pub(crate) struct Board {
    moves: broadcast::Sender<Seen>,
    /// By socket: one person may have the app open on two devices.
    now: Mutex<HashMap<u64, Seen>>,
}

impl Board {
    pub(crate) fn new() -> Self {
        Self {
            moves: broadcast::channel(BUFFER).0,
            now: Mutex::new(HashMap::new()),
        }
    }

    pub(crate) fn subscribe(&self) -> broadcast::Receiver<Seen> {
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
        self.moves.send(told).ok();
    }

    /// A closed socket stops looking.
    pub(crate) fn leave(&self, socket: u64, user: UserId) {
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
