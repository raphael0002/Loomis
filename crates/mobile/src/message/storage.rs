//! What a workspace keeps, for its owners and admins.
use domain::{ChannelId, FileKind, FileRules, IssueId, MessageId, ProjectId, UserId};
use serde::{Deserialize, Serialize};

use super::{Person, ProjectRef, TaskFile};

/// Some files and the room they take together.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sum {
    pub files: u32,
    /// "4.2 GB".
    pub room: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Storage {
    /// How much is really kept, in words: what is in several files counts once.
    pub used: String,
    /// How much there may be, and how many percent of it are used.
    pub limit: Option<String>,
    pub percent: Option<u8>,
    /// There is little room left, in words.
    pub warning: Option<String>,
    /// All but the trash.
    pub files: Sum,
    pub trash: Sum,
    /// In projects and chats this person is not in: counted, never listed.
    pub hidden: Option<Sum>,
    pub kinds: Vec<Part>,
    pub projects: Vec<Part>,
    pub people: Vec<Part>,
    /// The last twelve, the oldest first.
    pub months: Vec<Month>,
    /// What is still being done about the files, in words.
    pub health: Vec<String>,
}

/// One kind, project or person, and its files. Asked for as `ListFiles`, one of the ids is set.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Part {
    pub name: String,
    #[serde(flatten)]
    pub sum: Sum,
    /// How many percent of what the largest part takes.
    pub percent: u8,
    pub kind: Option<FileKind>,
    pub project: Option<ProjectId>,
    pub person: Option<UserId>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Month {
    /// From 1.
    pub month: u32,
    pub year: i32,
    pub room: String,
    /// How many percent of what the fullest month added.
    pub percent: u8,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredFiles {
    pub files: Vec<StoredFile>,
    pub more: bool,
    /// Whose files the list can be narrowed to, and those of which projects.
    pub everyone: Vec<Person>,
    pub everywhere: Vec<ProjectRef>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredFile {
    pub file: TaskFile,
    /// What it belongs to, in words.
    pub place: String,
    /// Where that is: a task, a project's documents or a chat.
    pub task: Option<IssueId>,
    pub project: Option<ProjectId>,
    pub channel: Option<ChannelId>,
    pub message: Option<MessageId>,
    /// Since when it is in the trash.
    pub archived_ms: Option<i64>,
    /// Whether it can be moved to the trash and erased by itself. A file of a chat goes with its
    /// message.
    pub alone: bool,
}

/// The rules for files, each with its choices. A choice is taken by sending its `rules` back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StorageRules {
    /// None when the server makes no previews.
    pub quality: Option<Vec<RuleChoice>>,
    pub largest: Vec<RuleChoice>,
    /// Each switched on or off by itself.
    pub kinds: Vec<RuleChoice>,
    pub trash: Vec<RuleChoice>,
    pub space: Vec<RuleChoice>,
    /// What holds for the largest file and for the kinds, in words.
    #[serde(rename = "largestNow")]
    pub largest_now: String,
    #[serde(rename = "kindsNow")]
    pub kinds_now: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuleChoice {
    pub name: String,
    pub detail: Option<String>,
    pub on: bool,
    pub rules: FileRules,
}
