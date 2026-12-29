//! Folders of a project's documents as the UI reads them, and the optimistic effect of writing them.
use std::collections::{HashMap, HashSet};

use domain::{FolderId, Folders, ProjectId};
use protocol::{AttachmentRow, FolderRow, Op, Row};

use super::{Entity, Model, Rows, keep};

impl Model {
    /// A folder, removed or not.
    pub fn folder(&self, id: FolderId) -> Option<&FolderRow> {
        self.shown.folders.get(&id)
    }

    /// All folders of the project, for the rules of the tree.
    pub fn folders(&self, project: ProjectId) -> Folders<'_> {
        tree(&self.shown, project)
    }

    /// The folders removed on their own, by name. One in a removed folder is not among them.
    pub fn trashed_folders(&self, project: ProjectId) -> Vec<&FolderRow> {
        let folders = self.shown.folders.values();
        let mut folders: Vec<_> = folders
            .filter(|folder| folder.project == project && folder.archived)
            .collect();
        folders.sort_by(|a, b| (&a.name, a.id).cmp(&(&b.name, b.id)));
        folders
    }

    /// Whether the server has the folder, so that files can be sent to it.
    pub fn folder_arrived(&self, id: FolderId) -> bool {
        self.confirmed.folders.contains_key(&id)
    }

    /// Whether a file is in the trash, on its own or with a folder it lies in.
    pub fn file_trashed(&self, file: &AttachmentRow) -> bool {
        file.archived || self.folders(file.project).in_trash(file.folder)
    }

    /// How many files and folders lie right in each folder, also in one that was removed, without
    /// those that were removed on their own.
    pub fn folder_items(&self, project: ProjectId) -> HashMap<FolderId, u64> {
        let folders = self.shown.folders.values();
        let folders = folders.filter(|row| row.project == project && !row.archived);
        let files = self.shown.attachments.values();
        let files = files.filter(|row| row.project == project && !row.archived);
        let within = folders.map(|row| row.parent);
        let mut items = HashMap::new();
        for id in within.chain(files.map(|row| row.folder)).flatten() {
            *items.entry(id).or_default() += 1;
        }
        items
    }

    /// The project's own documents that are not removed, newest first.
    pub fn documents(&self, project: ProjectId) -> Vec<&AttachmentRow> {
        let folders = self.folders(project);
        let hidden: HashSet<FolderId> = self
            .shown
            .folders
            .keys()
            .copied()
            .filter(|&id| folders.in_trash(Some(id)))
            .collect();
        let files = self.shown.attachments.values();
        let mut files: Vec<_> = files
            .filter(|a| a.project == project && a.issue.is_none() && !a.archived)
            .filter(|a| a.folder.is_none_or(|folder| !hidden.contains(&folder)))
            .collect();
        files.sort_by_key(|a| std::cmp::Reverse((a.created_ms, a.id)));
        files
    }

    /// `inverse` for a write to a file or a folder.
    pub(super) fn file_inverse(&self, op: &Op) -> Option<Op> {
        Some(match op {
            Op::RenameAttachment { id, .. } => Op::RenameAttachment {
                id: *id,
                name: self.attachment(*id)?.name.clone(),
            },
            Op::MoveAttachment { id, .. } => Op::MoveAttachment {
                id: *id,
                folder: self.attachment(*id)?.folder,
            },
            Op::ArchiveAttachment { id, .. } => Op::ArchiveAttachment {
                id: *id,
                archived: self.attachment(*id)?.archived,
            },
            Op::CreateFolder { id, .. } => Op::ArchiveFolder {
                id: *id,
                archived: true,
            },
            Op::RenameFolder { id, .. } => Op::RenameFolder {
                id: *id,
                name: self.folder(*id)?.name.clone(),
            },
            Op::MoveFolder { id, .. } => Op::MoveFolder {
                id: *id,
                parent: self.folder(*id)?.parent,
            },
            Op::ArchiveFolder { id, .. } => Op::ArchiveFolder {
                id: *id,
                archived: self.folder(*id)?.archived,
            },
            _ => return None,
        })
    }
}

impl Rows {
    /// Takes a file or a folder from the server, or what it erased.
    pub(super) fn put_file(&mut self, row: Row) -> Option<Entity> {
        Some(match row {
            Row::Attachment(file) => Entity::Attachment(keep(&mut self.attachments, file.id, file)),
            Row::FilePurged(file) => {
                self.attachments.remove(&file.id);
                Entity::Attachment(file.id)
            }
            Row::Folder(folder) => Entity::Folder(keep(&mut self.folders, folder.id, folder)),
            Row::FolderPurged(folder) => {
                self.folders.remove(&folder.id);
                Entity::Folder(folder.id)
            }
            _ => return None,
        })
    }
}

/// The file or folder that `op` writes to.
pub(super) const fn entity(op: &Op) -> Option<Entity> {
    match op {
        Op::ArchiveAttachment { id, .. }
        | Op::RenameAttachment { id, .. }
        | Op::MoveAttachment { id, .. }
        | Op::EraseAttachment { id } => Some(Entity::Attachment(*id)),
        Op::CreateFolder { id, .. }
        | Op::RenameFolder { id, .. }
        | Op::MoveFolder { id, .. }
        | Op::ArchiveFolder { id, .. }
        | Op::EraseFolder { id } => Some(Entity::Folder(*id)),
        _ => None,
    }
}

fn tree(rows: &Rows, project: ProjectId) -> Folders<'_> {
    let folders = rows.folders.values();
    folders
        .filter(|folder| folder.project == project)
        .map(FolderRow::folder)
        .collect()
}

/// As the server will store it, but for what others change at the same moment.
pub(super) fn apply(rows: &mut Rows, op: &Op) {
    match op {
        Op::ArchiveAttachment { id, archived } => {
            if let Some(file) = rows.attachments.get_mut(id) {
                file.archived = *archived;
            }
        }
        Op::RenameAttachment { id, name } => {
            if let Some(file) = rows.attachments.get_mut(id) {
                file.name.clone_from(name);
            }
        }
        Op::MoveAttachment { id, folder } => {
            if let Some(file) = rows.attachments.get_mut(id) {
                file.folder = *folder;
            }
        }
        Op::EraseAttachment { id } => {
            rows.attachments.remove(id);
        }
        Op::CreateFolder {
            id,
            project,
            parent,
            name,
        } => {
            let folder = FolderRow {
                id: *id,
                project: *project,
                parent: *parent,
                name: name.clone(),
                archived: false,
            };
            put(rows, folder);
        }
        Op::RenameFolder { id, name } => change(rows, *id, |folder| folder.name.clone_from(name)),
        Op::MoveFolder { id, parent } => change(rows, *id, |folder| folder.parent = *parent),
        Op::ArchiveFolder { id, archived: true } => {
            if let Some(folder) = rows.folders.get_mut(id) {
                folder.archived = true;
            }
        }
        Op::ArchiveFolder { id, .. } => {
            let Some(folder) = rows.folders.get(id) else {
                return;
            };
            let parent = folder.parent;
            let gone = tree(rows, folder.project).in_trash(parent);
            change(rows, *id, |folder| {
                folder.parent = parent.filter(|_| !gone);
            });
        }
        // `EraseFolder` shows once the server has done it: what lies in the folder goes with it.
        _ => {}
    }
}

fn change(rows: &mut Rows, id: FolderId, change: impl FnOnce(&mut FolderRow)) {
    if let Some(mut folder) = rows.folders.get(&id).cloned() {
        change(&mut folder);
        put(rows, folder);
    }
}

/// Puts the folder in its place, under a name that is free there. A move that is not allowed
/// changes nothing: the server refuses it too.
fn put(rows: &mut Rows, mut folder: FolderRow) {
    let tree = tree(rows, folder.project);
    let what = tree.get(folder.id).map(|folder| folder.id);
    if tree.may_put(what, folder.parent).is_err() {
        return;
    }
    folder.name = tree.free_name(what, folder.parent, folder.name.trim());
    folder.archived = false;
    rows.folders.insert(folder.id, folder);
}
