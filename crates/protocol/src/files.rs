//! What the apps ask and hear about files over HTTP.
use domain::{
    AttachmentId, ChannelId, CopySize, FileKind, FileRules, IssueId, MessageId, ProjectId, UserId,
};
use serde::{Deserialize, Serialize};

/// `GET /attachments/{id}/copy`: which picture of a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileCopy {
    pub size: CopySize,
    /// Cut to a square: a picture from its middle, a page from its top.
    #[serde(default)]
    pub square: bool,
    /// Which page of a PDF, from 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page: Option<u32>,
}

/// How far the server is with a file's copies or its words.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileState {
    Waiting,
    Ready,
    /// Only the beginning of its text can be found.
    Cut,
    /// It holds no text, such as a scan.
    Empty,
    /// This kind of file has none, or this server makes none.
    Never,
    /// The file could not be read. Also a state from a newer server.
    #[serde(other)]
    Failed,
}

/// `GET /attachments/{id}/details`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileDetails {
    pub kind: FileKind,
    pub size: u64,
    /// The smaller copies of a picture, or the pages of a PDF; until they are ready they are made
    /// when asked for.
    pub copies: FileState,
    /// Whether its text can be found by searching.
    pub words: FileState,
    /// Of the picture as it is shown, or of a PDF's first page.
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub pages: Option<u32>,
    /// The original says where the picture was taken; its copies never do.
    pub located: bool,
}

/// `GET /workspaces/{id}/file-settings`; `PUT` takes the rules alone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileSettings {
    pub rules: FileRules,
    /// The largest file this workspace takes, in bytes.
    pub largest: i64,
    /// Whether this server makes smaller copies and reads text.
    pub copies: bool,
}

/// `POST /workspaces/{id}/file-search`: which files have these words in them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileSearch {
    pub text: String,
    /// Only in this project; everywhere the person may look without it.
    #[serde(default)]
    pub project: Option<ProjectId>,
    /// Every page of this one file that has them.
    #[serde(default)]
    pub file: Option<AttachmentId>,
}

/// Best first; of one file, in the order of its pages.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileHits {
    pub hits: Vec<FileHit>,
    /// Others were found too.
    pub more: bool,
    /// Files among those searched that the server has not read yet.
    pub unread: u32,
}

/// A file with the words in it, and the place where they fit best.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileHit {
    pub file: FileEntry,
    /// From 1. A text without pages is one.
    pub page: u32,
    pub line: Vec<HitPiece>,
}

/// A piece of the line round the words; plain text whatever is in it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HitPiece {
    pub text: String,
    /// One of the words looked for.
    pub found: bool,
}

/// Some files and their sizes added up.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileShare {
    pub files: u32,
    pub bytes: u64,
}

/// `GET /workspaces/{id}/file-totals`: what the workspace keeps, for its owners and admins.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileTotals {
    /// Bytes that are really kept: what is in several files counts once.
    pub space: u64,
    pub limit: Option<u64>,
    /// All but the trash.
    pub files: FileShare,
    pub trash: FileShare,
    /// In projects and chats whoever asks is not in: counted, never named.
    pub hidden: FileShare,
    /// These add up all files, with the trash, the biggest first.
    pub kinds: Vec<(FileKind, FileShare)>,
    /// Only projects whoever asks can see.
    pub projects: Vec<(ProjectId, FileShare)>,
    pub people: Vec<(UserId, FileShare)>,
    /// Bytes added in each month, as `2026-12`, the oldest first.
    pub months: Vec<(String, u64)>,
    /// Files whose previews or text are not made yet, and those where that failed.
    pub waiting: u32,
    pub failed: u32,
    /// Files still in the database.
    pub unmoved: u32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileSort {
    #[default]
    Newest,
    Largest,
    Trash,
    /// Put into a chat and never sent.
    Unsent,
    /// No preview or text could be made of them.
    Failed,
}

impl FileSort {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Newest => "newest",
            Self::Largest => "largest",
            Self::Trash => "trash",
            Self::Unsent => "unsent",
            Self::Failed => "failed",
        }
    }
}

/// `POST /workspaces/{id}/file-list`: which files to list, for owners and admins.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileListing {
    pub list: FileSort,
    /// In the name.
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub kind: Option<FileKind>,
    #[serde(default)]
    pub project: Option<ProjectId>,
    /// Who added it.
    #[serde(default)]
    pub person: Option<UserId>,
    /// Added in the last so many days.
    #[serde(default)]
    pub days: Option<u16>,
    /// Files that were listed already.
    #[serde(default)]
    pub skip: u32,
    /// How many files a page holds: 100, which is also the most.
    #[serde(default)]
    pub limit: Option<u16>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListedFiles {
    pub files: Vec<FileEntry>,
    pub more: bool,
    /// How many there are on all pages. `None` from an older server.
    #[serde(default)]
    pub total: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileEntry {
    pub id: AttachmentId,
    pub name: String,
    pub size: u64,
    pub mime: String,
    pub kind: FileKind,
    /// Where it belongs: a project's documents, one of its tasks, or a chat, with the message it
    /// was sent on.
    pub project: Option<ProjectId>,
    pub issue: Option<IssueId>,
    pub channel: Option<ChannelId>,
    pub message: Option<MessageId>,
    pub uploader: UserId,
    pub created_ms: i64,
    /// Since when it is in the trash, and who put it there.
    pub archived_ms: Option<i64>,
    pub archived_by: Option<UserId>,
}
