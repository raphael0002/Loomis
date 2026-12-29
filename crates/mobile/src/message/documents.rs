//! The documents of a project in their folders, and words found inside files.
use domain::{AttachmentId, FileKind, FolderId, UserId};
use serde::{Deserialize, Serialize};

use super::{Going, Person, ProjectRef, TaskFile};

/// A folder or a file of a project's documents.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "t")]
pub enum Thing {
    Folder { id: FolderId },
    File { id: AttachmentId },
}

/// What documents are sorted by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DocumentsBy {
    Name,
    Kind,
    Owner,
    Size,
    Added,
}

/// Which documents of a project show, and how.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Looking {
    /// The open folder; none is the top.
    pub folder: Option<FolderId>,
    /// The trash, in place of a folder.
    pub trash: bool,
    /// This and the filters go over all folders.
    pub query: String,
    pub kind: Option<FileKind>,
    pub person: Option<UserId>,
    pub by: DocumentsBy,
    /// From the high end.
    pub down: bool,
    /// Cards in place of a list.
    pub grid: bool,
}

impl Default for Looking {
    fn default() -> Self {
        Self {
            folder: None,
            trash: false,
            query: String::new(),
            kind: None,
            person: None,
            by: DocumentsBy::Added,
            down: true,
            grid: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DocumentsData {
    pub project: ProjectRef,
    /// As it was asked for; a folder that is gone gives way to the top.
    pub looking: Looking,
    /// From the top down to the open folder.
    pub path: Vec<FolderRef>,
    /// Folders first.
    pub items: Vec<Document>,
    /// Who added documents here, by name.
    pub people: Vec<Person>,
    /// How many files the project has, in all its folders.
    pub files: usize,
    /// Nothing is here, not even in the trash.
    pub bare: bool,
    /// Whether this person may add documents and make folders.
    pub can_edit: bool,
    /// Whether this person may erase files for good.
    pub can_erase: bool,
    /// Files on their way here from this phone.
    pub going: Vec<Going>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderRef {
    pub id: FolderId,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all_fields = "camelCase")]
pub enum Document {
    Folder {
        id: FolderId,
        name: String,
        /// How many files and folders lie right in it.
        items: u64,
        created_ms: i64,
        /// The folders it lies in, where things of several are listed; empty at the top.
        within: Option<String>,
    },
    File {
        file: TaskFile,
        within: Option<String>,
    },
}

/// A place in the tree of folders that things can be moved to, or not.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderPlace {
    /// None is the top.
    pub folder: Option<FolderId>,
    pub name: String,
    /// How many folders it lies in.
    pub depth: usize,
    pub can: bool,
}

/// What to do with a file whose name is taken in its folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Same {
    KeepBoth,
    /// The old one goes to the trash once the new one is there.
    Replace,
}

/// A name that is taken, and where.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Taken {
    pub name: String,
    /// The folder's name; none is the top.
    pub folder: Option<String>,
}

/// The files with the searched words in them, the best matches first.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FoundFiles {
    pub hits: Vec<FoundFile>,
    /// There are more than these.
    pub more: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FoundFile {
    pub file: TaskFile,
    /// The page the words stand on, from 1.
    pub page: u32,
    /// The line round the words.
    pub line: Vec<Piece>,
    /// What it belongs to: "WEB-12 Fix login", "Documents · Website", "design".
    pub place: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Piece {
    pub text: String,
    pub found: bool,
}
