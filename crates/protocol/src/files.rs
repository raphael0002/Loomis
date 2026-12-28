//! What the apps ask and hear about files over HTTP.
use domain::{CopySize, FileKind, FileRules};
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
