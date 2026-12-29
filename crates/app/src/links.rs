//! `loomis://open/<workspace>/<what>`, the link behind an email's button. Any page or program can
//! open one, so it only ever shows a page, and only what it names in this exact form. `loomis://open`
//! alone, from the page a sign-in ends on, only brings the window to the front.
use std::{
    fs, io,
    path::{Path, PathBuf},
    time::Duration,
};

use domain::{AttachmentId, ChannelId, FolderId, WorkspaceId};
use gpui_kit::Global;

pub(crate) const FRONT: &str = "loomis://open";
const OPEN: &str = "loomis://open/";
const FILE: &str = "file-";
const FOLDER: &str = "folder-";
const CHANNEL: &str = "channel-";
/// How often the open window looks whether a link came.
pub(crate) const EVERY: Duration = Duration::from_millis(400);
/// How long a link is worth following.
const KEEPS: Duration = Duration::from_secs(60);
/// The longest file worth reading: a link is about 100 letters.
const LINK_MAX: u64 = 256;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Link {
    pub(crate) workspace: WorkspaceId,
    pub(crate) to: To,
}

/// What was left for the open window.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Left {
    /// Come to the front, and nothing else.
    Front,
    Page(Link),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum To {
    Inbox,
    Chat,
    Timesheet,
    /// The weeks this person decides.
    Approvals,
    /// A file of a task or a project.
    File(AttachmentId),
    /// A folder of a project's documents.
    Folder(FolderId),
    /// A channel, for whoever can read it.
    Channel(ChannelId),
    /// A task by its key: `WEB-12`.
    Task(String),
}

/// The link the window still has to follow.
pub(crate) struct Waiting {
    pub(crate) link: Option<Link>,
    /// How often it was looked for while connected.
    pub(crate) looks: u8,
}

impl Waiting {
    /// What came from the server since connecting may still hold the place: no word at once.
    pub(crate) const LOOKS: u8 = 12;
}

impl Global for Waiting {}

/// The link to a file, for whoever may see it.
pub(crate) fn file(workspace: WorkspaceId, id: AttachmentId) -> String {
    format!("{OPEN}{workspace}/{FILE}{id}")
}

/// The link to a folder, for whoever may see its project.
pub(crate) fn folder(workspace: WorkspaceId, id: FolderId) -> String {
    format!("{OPEN}{workspace}/{FOLDER}{id}")
}

/// The link to a channel, for whoever can read it.
pub(crate) fn channel(workspace: WorkspaceId, id: ChannelId) -> String {
    format!("{OPEN}{workspace}/{CHANNEL}{id}")
}

/// The link to a task by its key, for whoever may see it.
pub(crate) fn task(workspace: WorkspaceId, key: &str) -> String {
    format!("{OPEN}{workspace}/{key}")
}

fn parse(url: &str) -> Option<Link> {
    let (workspace, what) = url.strip_prefix(OPEN)?.split_once('/')?;
    let to = match what.trim_end_matches('/') {
        "inbox" => To::Inbox,
        "chat" => To::Chat,
        "timesheet" => To::Timesheet,
        "approvals" => To::Approvals,
        file if file.starts_with(FILE) => To::File(file.strip_prefix(FILE)?.parse().ok()?),
        folder if folder.starts_with(FOLDER) => {
            To::Folder(folder.strip_prefix(FOLDER)?.parse().ok()?)
        }
        channel if channel.starts_with(CHANNEL) => {
            To::Channel(channel.strip_prefix(CHANNEL)?.parse().ok()?)
        }
        task => {
            let (key, number) = task.split_once('-')?;
            let fits = !key.is_empty()
                && key
                    .bytes()
                    .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
                && number.parse::<u32>().is_ok();
            if !fits {
                return None;
            }
            To::Task(task.to_owned())
        }
    };
    Some(Link {
        workspace: workspace.parse().ok()?,
        to,
    })
}

fn place(profile: &Path) -> PathBuf {
    profile.join("open")
}

/// Leaves `url` for the window that has the profile `profile` open.
pub(crate) fn leave(profile: &Path, url: &str) -> io::Result<()> {
    // Under its name only once it is whole.
    let half = profile.join("open.new");
    fs::write(&half, url)?;
    fs::rename(half, place(profile))
}

/// The link left for this window, if one was; it is taken once. An old one was left for a window
/// that closed.
pub(crate) fn take(profile: &Path) -> Option<Left> {
    let taken = profile.join("open.taken");
    fs::rename(place(profile), &taken).ok()?;
    let file = fs::metadata(&taken).ok()?;
    let old = file.modified().ok()?.elapsed().is_ok_and(|age| age > KEEPS);
    if old || file.len() > LINK_MAX {
        return None;
    }
    match fs::read_to_string(&taken).ok()?.trim() {
        FRONT | OPEN => Some(Left::Front),
        url => parse(url).map(Left::Page),
    }
}

#[cfg(test)]
mod tests;
