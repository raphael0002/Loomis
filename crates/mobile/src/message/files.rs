//! Files of tasks and chats.
use domain::{AttachmentId, FileKind};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{Person, Voice};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct File {
    pub id: AttachmentId,
    pub name: String,
    pub size: u64,
    pub kind: FileKind,
    /// Whether `ShowFile` has a picture of it.
    pub pictured: bool,
    /// Whether another app may be asked to open it.
    pub opens: bool,
    /// It is a spoken message.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voice: Option<Voice>,
}

/// A file of a task.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskFile {
    #[serde(flatten)]
    pub file: File,
    /// Who put it there.
    pub by: Option<Person>,
    pub created_ms: i64,
    /// Whether this person can rename it, move it to the trash and bring it back.
    pub can_change: bool,
}

/// A file on its way into a chat or onto a task.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Going {
    pub id: Uuid,
    pub name: String,
    /// How much of it is sent, once it is its turn.
    pub percent: Option<u8>,
    /// Why it was not sent, until it is tried again.
    pub error: Option<String>,
    /// How long it is, when it is a spoken message.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voice: Option<u32>,
}

/// What stands in a text file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileWords {
    pub text: String,
    /// There is more than this.
    pub cut: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileFacts {
    /// Of a PDF, once the server has counted them.
    pub pages: Option<u32>,
}
