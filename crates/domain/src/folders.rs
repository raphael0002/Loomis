//! Folders of a project's documents: their names, how deep they go, and what lies where. A folder
//! in the trash takes along what is in it, so only the folder itself is marked, and bringing it
//! back brings back everything to its place.
use std::collections::{HashMap, HashSet};

use crate::{DomainError, FolderId};

/// Longest name of a folder, in letters.
pub const FOLDER_NAME_MAX: usize = 80;
/// Most folders of one project, those in the trash too.
pub const FOLDERS_MAX: usize = 5_000;
/// How many folders can lie in one another.
pub const FOLDER_DEPTH_MAX: usize = 8;

/// A folder's name as it is kept: no path, so a folder can also be saved to a disk.
pub fn folder_name(raw: &str) -> Result<String, DomainError> {
    let name = raw.trim();
    let wrong = name.is_empty()
        || name.chars().count() > FOLDER_NAME_MAX
        || name.chars().all(|c| c == '.')
        || name.contains(not_in_names);
    if wrong {
        Err(DomainError::InvalidFolderName)
    } else {
        Ok(name.to_owned())
    }
}

/// The name for a folder that comes from a disk, where more is allowed.
pub fn folder_name_from_disk(raw: &str) -> String {
    let name: String = raw.chars().filter(|&c| !not_in_names(c)).collect();
    let name: String = name.trim().chars().take(FOLDER_NAME_MAX).collect();
    folder_name(&name).unwrap_or_else(|_| "Folder".to_owned())
}

fn not_in_names(c: char) -> bool {
    c.is_control() || matches!(c, '/' | '\\')
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Folder<'a> {
    pub id: FolderId,
    /// `None` at the top.
    pub parent: Option<FolderId>,
    pub name: &'a str,
    /// In the trash itself, not only in a folder that is.
    pub archived: bool,
}

/// All folders of one project, those in the trash too.
#[derive(Debug, Clone, Default)]
pub struct Folders<'a>(HashMap<FolderId, Folder<'a>>);

impl<'a> FromIterator<Folder<'a>> for Folders<'a> {
    fn from_iter<T: IntoIterator<Item = Folder<'a>>>(folders: T) -> Self {
        Self(
            folders
                .into_iter()
                .map(|folder| (folder.id, folder))
                .collect(),
        )
    }
}

impl<'a> Folders<'a> {
    pub fn get(&self, id: FolderId) -> Option<Folder<'a>> {
        self.0.get(&id).copied()
    }

    pub fn iter(&self) -> impl Iterator<Item = Folder<'a>> {
        self.0.values().copied()
    }

    /// The folders from the top down to `id`, itself the last. One whose parent is not known
    /// stands at the top.
    pub fn path(&self, id: FolderId) -> Vec<FolderId> {
        let mut path = Vec::new();
        let mut at = Some(id);
        while let Some(folder) = at.and_then(|id| self.0.get(&id)) {
            if path.contains(&folder.id) {
                break;
            }
            path.push(folder.id);
            at = folder.parent;
        }
        path.reverse();
        path
    }

    /// Whether what lies in `folder` is in the trash: it, or one it lies in, was put there.
    pub fn in_trash(&self, folder: Option<FolderId>) -> bool {
        let path = folder.map_or_default(|id| self.path(id));
        path.iter().any(|id| self.0[id].archived)
    }

    /// Whether `what`, or something new, may be put in `into`; `None` is the top.
    pub fn may_put(
        &self,
        what: Option<FolderId>,
        into: Option<FolderId>,
    ) -> Result<(), DomainError> {
        self.is_there(into)?;
        let path = into.map_or_default(|id| self.path(id));
        if what.is_some_and(|what| path.contains(&what)) {
            return Err(DomainError::FolderInItself);
        }
        if path.len() + what.map_or(1, |what| self.height(what)) > FOLDER_DEPTH_MAX {
            return Err(DomainError::FolderTooDeep);
        }
        Ok(())
    }

    /// Whether a file can be put in `folder`: it is known, and not in the trash.
    pub fn is_there(&self, folder: Option<FolderId>) -> Result<(), DomainError> {
        let known = folder.is_none_or(|id| self.0.contains_key(&id));
        if known && !self.in_trash(folder) {
            Ok(())
        } else {
            Err(DomainError::FolderGone)
        }
    }

    /// How many folders lie in one another from `id` down. Those in the trash count, as they can
    /// come back.
    fn height(&self, id: FolderId) -> usize {
        let paths = self.0.keys().map(|&folder| self.path(folder));
        let below = paths.filter_map(|path| {
            let at = path.iter().position(|&folder| folder == id)?;
            Some(path.len() - at)
        });
        below.max().unwrap_or(1)
    }

    /// The folder of this name in `parent`, large and small letters alike.
    pub fn named(&self, parent: Option<FolderId>, name: &str) -> Option<FolderId> {
        let name = name.to_lowercase();
        let same = self.0.values().find(|folder| {
            !folder.archived && folder.parent == parent && folder.name.to_lowercase() == name
        });
        same.map(|folder| folder.id)
    }

    /// `wanted`, or with a number behind it if another folder in `parent` has that name. Two
    /// people who make the same folder at once then have both.
    pub fn free_name(
        &self,
        what: Option<FolderId>,
        parent: Option<FolderId>,
        wanted: &str,
    ) -> String {
        let names: HashSet<String> = (self.0.values())
            .filter(|folder| !folder.archived && folder.parent == parent && Some(folder.id) != what)
            .map(|folder| folder.name.to_lowercase())
            .collect();
        let taken = |name: &str| names.contains(&name.to_lowercase());
        if !taken(wanted) {
            return wanted.to_owned();
        }
        let numbered = (2_usize..).map(|n| {
            let number = format!(" ({n})");
            let room = FOLDER_NAME_MAX - number.len();
            let start: String = wanted.chars().take(room).collect();
            format!("{}{number}", start.trim_end())
        });
        let mut numbered = numbered.skip_while(|name| taken(name));
        numbered.next().unwrap_or_else(|| wanted.to_owned())
    }
}

#[cfg(test)]
mod tests;
