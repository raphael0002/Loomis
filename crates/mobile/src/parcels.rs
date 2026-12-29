//! Files on their way into a chat, onto a task or among a project's documents. Each waits on this
//! phone with where it goes, also while the app is closed, until it is there.
use std::{
    fs, io,
    path::{Path, PathBuf},
};

use domain::{AttachmentId, ChannelId, FolderId, IssueId, MessageId, ProjectId};
use protocol::{AttachTo, VoiceNote};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::message::Going;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Parcel {
    /// What the file, and its message if it has one, are called: it goes out once however often it
    /// is tried.
    pub(crate) id: Uuid,
    #[serde(flatten)]
    pub(crate) to: To,
    pub(crate) name: String,
    /// It is a spoken message.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) voice: Option<VoiceNote>,
    #[serde(skip)]
    pub(crate) state: State,
}

impl Parcel {
    pub(crate) fn new(to: To, name: String) -> Self {
        Self {
            id: Uuid::now_v7(),
            to,
            name,
            voice: None,
            state: State::Waiting,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub(crate) enum To {
    Task {
        task: IssueId,
    },
    Chat {
        channel: ChannelId,
        thread: Option<MessageId>,
        reply_to: Option<MessageId>,
        quiet: bool,
    },
    Document {
        project: ProjectId,
        folder: Option<FolderId>,
        /// The file whose place it takes.
        replaces: Option<AttachmentId>,
    },
}

impl To {
    pub(crate) const fn place(self) -> AttachTo {
        match self {
            Self::Task { task } => AttachTo::Issue(task),
            Self::Chat { channel, .. } => AttachTo::Channel(channel),
            Self::Document {
                folder: Some(folder),
                ..
            } => AttachTo::Folder(folder),
            Self::Document { project, .. } => AttachTo::Project(project),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) enum State {
    #[default]
    Waiting,
    Sending {
        percent: u8,
    },
    /// The server has it; its row or its message is still to come.
    Landed,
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

    /// The next file to send, unless one is on its way already: they arrive in the order they were
    /// chosen.
    pub(crate) fn next(&mut self) -> Option<&Parcel> {
        let busy = |one: &Parcel| matches!(one.state, State::Sending { .. });
        if self.all.iter().any(busy) {
            return None;
        }
        let next = self
            .all
            .iter_mut()
            .find(|one| one.state == State::Waiting)?;
        next.state = State::Sending { percent: 0 };
        Some(next)
    }

    pub(crate) fn get(&self, id: Uuid) -> Option<&Parcel> {
        self.all.iter().find(|one| one.id == id)
    }

    pub(crate) fn fail(&mut self, id: Uuid, why: String, network: bool) {
        self.set(id, State::Failed { why, network });
    }

    pub(crate) fn so_far(&mut self, id: Uuid, percent: u8) {
        self.set(id, State::Sending { percent });
    }

    pub(crate) fn land(&mut self, id: Uuid) {
        self.set(id, State::Landed);
    }

    /// Lets go of those that are where they were to go.
    pub(crate) fn arrived(&mut self, there: impl Fn(&Parcel) -> bool) {
        let gone: Vec<_> = self.all.iter().filter(|one| there(one)).collect();
        let gone: Vec<_> = gone.into_iter().map(|one| one.id).collect();
        for id in gone {
            self.take(id);
        }
    }

    /// Whether `id` was still here to be tried again.
    pub(crate) fn retry(&mut self, id: Uuid) -> bool {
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
    pub(crate) fn take(&mut self, id: Uuid) -> Option<Parcel> {
        let at = self.all.iter().position(|one| one.id == id)?;
        // The note first: without it the file is cleared away at the next start.
        let _ = fs::remove_file(self.note(id));
        let _ = fs::remove_file(self.path(id));
        Some(self.all.remove(at))
    }

    pub(crate) fn to_chat(&self, chat: ChannelId, below: Option<MessageId>) -> Vec<Going> {
        self.going(
            |to| matches!(to, To::Chat { channel, thread, .. } if channel == chat && thread == below),
        )
    }

    pub(crate) fn to_task(&self, id: IssueId) -> Vec<Going> {
        self.going(|to| matches!(to, To::Task { task } if task == id))
    }

    pub(crate) fn among_documents(&self, of: ProjectId) -> Vec<Going> {
        self.going(|to| matches!(to, To::Document { project, .. } if project == of))
    }

    /// The names of the files on their way into one folder of a project.
    pub(crate) fn names_into(&self, of: ProjectId, into: Option<FolderId>) -> Vec<&str> {
        let here = |to| matches!(to, To::Document { project, folder, .. } if project == of && folder == into);
        let going = self.all.iter().filter(|one| here(one.to));
        going.map(|one| one.name.as_str()).collect()
    }

    /// The files that take the place of another, each with that one.
    pub(crate) fn replaced(&self) -> impl Iterator<Item = (Uuid, AttachmentId)> {
        self.all.iter().filter_map(|one| match one.to {
            To::Document { replaces, .. } => Some((one.id, replaces?)),
            To::Task { .. } | To::Chat { .. } => None,
        })
    }

    fn going(&self, here: impl Fn(To) -> bool) -> Vec<Going> {
        let going = self.all.iter().filter(|one| here(one.to)).map(|one| Going {
            id: one.id,
            name: one.name.clone(),
            percent: match one.state {
                State::Sending { percent } => Some(percent),
                State::Landed => Some(100),
                State::Waiting | State::Failed { .. } => None,
            },
            error: match &one.state {
                State::Failed { why, .. } => Some(why.clone()),
                State::Waiting | State::Sending { .. } | State::Landed => None,
            },
            voice: one.voice.as_ref().map(|voice| voice.ms),
        });
        going.collect()
    }

    pub(crate) fn len(&self) -> usize {
        self.all.len()
    }

    pub(crate) fn path(&self, id: Uuid) -> PathBuf {
        self.dir.join(format!("{id}.data"))
    }

    fn note(&self, id: Uuid) -> PathBuf {
        self.dir.join(format!("{id}.json"))
    }

    fn set(&mut self, id: Uuid, state: State) -> bool {
        let one = self.all.iter_mut().find(|one| one.id == id);
        one.map(|one| one.state = state).is_some()
    }
}

#[cfg(test)]
mod tests;
