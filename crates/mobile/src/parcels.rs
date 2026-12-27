//! Files on their way into a chat. Each waits on this phone with what it replies to, also while
//! the app is closed, until its message is handed to the engine, which keeps that by itself.
use std::{
    fs, io,
    path::{Path, PathBuf},
};

use domain::{ChannelId, MessageId};
use serde::{Deserialize, Serialize};

use crate::message::Going;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Parcel {
    /// The id its message gets, so it goes out once however often it is tried.
    pub(crate) id: MessageId,
    pub(crate) channel: ChannelId,
    pub(crate) thread: Option<MessageId>,
    pub(crate) reply_to: Option<MessageId>,
    pub(crate) quiet: bool,
    pub(crate) name: String,
    #[serde(skip)]
    pub(crate) state: State,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) enum State {
    #[default]
    Waiting,
    Sending,
    Failed {
        why: String,
        /// The connection was at fault, so a new one tries again.
        network: bool,
    },
}

/// The files of one workspace, in the order they were chosen.
pub(crate) struct Parcels {
    dir: PathBuf,
    all: Vec<Parcel>,
}

impl Parcels {
    /// Where they lie for the workspace whose cache is `cache`.
    pub(crate) fn beside(cache: &Path) -> PathBuf {
        cache.with_extension("files")
    }

    /// Those left from last time. Whatever belongs to none of them goes.
    pub(crate) fn open(dir: PathBuf) -> Self {
        let found = fs::read_dir(&dir).into_iter().flatten().flatten();
        let paths: Vec<_> = found.map(|entry| entry.path()).collect();
        let notes = paths
            .iter()
            .filter(|path| path.extension() == Some("json".as_ref()));
        let mut all: Vec<Parcel> = notes
            .filter_map(|note| serde_json::from_slice(&fs::read(note).ok()?).ok())
            .collect();
        // The ids hold when they were chosen.
        all.sort_by_key(|parcel| parcel.id);
        let mut parcels = Self { dir, all };
        let whole = |one: &Parcel| paths.contains(&parcels.path(one.id));
        let whole: Vec<_> = parcels
            .all
            .iter()
            .filter(|one| whole(one))
            .cloned()
            .collect();
        parcels.all = whole;
        for path in paths {
            let known = |one: &Parcel| path == parcels.path(one.id) || path == parcels.note(one.id);
            if !parcels.all.iter().any(known) {
                // Tried again at the next start.
                let _ = fs::remove_file(path);
            }
        }
        parcels
    }

    /// Takes the file at `from` over. Its note comes last: a file without one does not count.
    pub(crate) fn add(&mut self, parcel: Parcel, from: &Path) -> io::Result<()> {
        fs::create_dir_all(&self.dir)?;
        let to = self.path(parcel.id);
        if fs::rename(from, &to).is_err() {
            fs::copy(from, &to)?;
            let _ = fs::remove_file(from);
        }
        fs::write(self.note(parcel.id), serde_json::to_vec(&parcel)?)?;
        self.all.push(parcel);
        Ok(())
    }

    /// The next file to send, unless one is on its way already: together they could take more
    /// memory than a phone has.
    pub(crate) fn next(&mut self) -> Option<&Parcel> {
        if self.all.iter().any(|one| one.state == State::Sending) {
            return None;
        }
        let next = self
            .all
            .iter_mut()
            .find(|one| one.state == State::Waiting)?;
        next.state = State::Sending;
        Some(next)
    }

    pub(crate) fn get(&self, id: MessageId) -> Option<&Parcel> {
        self.all.iter().find(|one| one.id == id)
    }

    pub(crate) fn fail(&mut self, id: MessageId, why: String, network: bool) {
        self.set(id, State::Failed { why, network });
    }

    /// Whether `id` was still here to be tried again.
    pub(crate) fn retry(&mut self, id: MessageId) -> bool {
        self.set(id, State::Waiting)
    }

    /// The connection is gone: what it stopped goes again with the next one.
    pub(crate) fn reconnect(&mut self) {
        for one in &mut self.all {
            if matches!(one.state, State::Failed { network: true, .. }) {
                one.state = State::Waiting;
            }
        }
    }

    /// Lets go of a file, sent or canceled.
    pub(crate) fn take(&mut self, id: MessageId) -> Option<Parcel> {
        let at = self.all.iter().position(|one| one.id == id)?;
        // The note first: without it the file is cleared away at the next start.
        let _ = fs::remove_file(self.note(id));
        let _ = fs::remove_file(self.path(id));
        Some(self.all.remove(at))
    }

    pub(crate) fn going(&self, channel: ChannelId, thread: Option<MessageId>) -> Vec<Going> {
        let here = |one: &&Parcel| one.channel == channel && one.thread == thread;
        let going = self.all.iter().filter(here).map(|one| Going {
            id: one.id,
            name: one.name.clone(),
            error: match &one.state {
                State::Failed { why, .. } => Some(why.clone()),
                State::Waiting | State::Sending => None,
            },
        });
        going.collect()
    }

    pub(crate) fn len(&self) -> usize {
        self.all.len()
    }

    pub(crate) fn path(&self, id: MessageId) -> PathBuf {
        self.dir.join(format!("{id}.data"))
    }

    fn note(&self, id: MessageId) -> PathBuf {
        self.dir.join(format!("{id}.json"))
    }

    fn set(&mut self, id: MessageId, state: State) -> bool {
        let one = self.all.iter_mut().find(|one| one.id == id);
        one.map(|one| one.state = state).is_some()
    }
}

#[cfg(test)]
mod tests;
