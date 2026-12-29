//! The documents of a project, and files found by the words in them.
use std::cmp::Ordering;

use domain::{Action, FileKind, Folder, FolderId, Folders, ProjectId, UserId, can_purge};
use protocol::{AttachmentRow, FileEntry, FileHit, FolderRow};

use super::{View, file, issue_key, project_ref};
use crate::message::{
    Document, DocumentsBy, DocumentsData, FolderPlace, FolderRef, FoundFile, Looking, Person,
    Piece, TaskFile, Thing,
};

/// One line of the page with what it is sorted by.
struct Line {
    shown: Document,
    name: String,
    kind: String,
    owner: String,
    size: u64,
    added_ms: i64,
}

impl View<'_> {
    pub(super) fn documents(&self, project: ProjectId) -> Option<DocumentsData> {
        let row = self.model.project(project)?;
        let folders = self.model.folders(project);
        let mut looking = self.lookings.get(&project).cloned().unwrap_or_default();
        if folders.is_there(looking.folder).is_err() {
            looking.folder = None;
        }
        let documents = self.model.documents(project);
        let mut people: Vec<Person> = Vec::new();
        for file in &documents {
            if !people.iter().any(|one| one.id == file.uploader) {
                people.extend(self.person(file.uploader));
            }
        }
        people.sort_by(|a, b| (&a.name, a.id).cmp(&(&b.name, b.id)));
        let trashed = self.model.trashed(project, None);
        let path = looking.folder.map_or_else(Vec::new, |id| folders.path(id));
        let path = path.into_iter().filter_map(|id| {
            let name = folders.get(id)?.name.to_owned();
            Some(FolderRef { id, name })
        });
        Some(DocumentsData {
            project: project_ref(row),
            path: path.collect(),
            people,
            files: documents.len(),
            bare: documents.is_empty() && trashed.is_empty() && folders.iter().next().is_none(),
            can_edit: self.may(project, None, Action::EditIssue),
            can_erase: self.model.actor(None).is_some_and(|me| can_purge(&me)),
            going: Vec::new(),
            items: self.lines(project, &folders, &looking, (documents, trashed)),
            looking,
        })
    }

    fn lines(
        &self,
        project: ProjectId,
        folders: &Folders,
        looking: &Looking,
        (documents, trashed): (Vec<&AttachmentRow>, Vec<&AttachmentRow>),
    ) -> Vec<Document> {
        let query = looking.query.trim().to_lowercase();
        let filtered = looking.kind.is_some() || looking.person.is_some();
        let searches = !looking.trash && (filtered || !query.is_empty());
        let matches = |name: &str| name.to_lowercase().contains(&query);
        // What lies in a folder this phone does not know shows at the top.
        let known = |folder: Option<FolderId>| folder.filter(|id| folders.get(*id).is_some());
        let within = |folder: Option<FolderId>| {
            (searches || looking.trash).then(|| {
                let path = folder.map_or_else(Vec::new, |id| folders.path(id));
                let names = path.into_iter().filter_map(|id| folders.get(id));
                let names: Vec<_> = names.map(|folder| folder.name).collect();
                names.join(" / ")
            })
        };

        let shows = |folder: &Folder| {
            if looking.trash {
                folder.archived
            } else if searches {
                !filtered && matches(folder.name) && !folders.in_trash(Some(folder.id))
            } else {
                !folder.archived && known(folder.parent) == looking.folder
            }
        };
        let counts = self.model.folder_items(project);
        let above = folders.iter().filter(shows);
        let above = above.filter_map(|folder| self.model.folder(folder.id));
        let mut above: Vec<_> = above
            .map(|row| {
                let items = counts.get(&row.id).copied().unwrap_or(0);
                folder_line(row, items, within(row.parent))
            })
            .collect();

        let shows = |file: &&AttachmentRow| {
            if searches {
                let kind = FileKind::of_type(&file.mime);
                looking.person.is_none_or(|person| person == file.uploader)
                    && looking.kind.is_none_or(|wanted| wanted == kind)
                    && matches(&file.name)
            } else {
                looking.trash || known(file.folder) == looking.folder
            }
        };
        let files = if looking.trash { trashed } else { documents };
        let files = files.into_iter().filter(shows);
        let mut below: Vec<_> = files
            .map(|row| self.file_line(row, within(row.folder)))
            .collect();

        above.sort_by(|a, b| order(looking, a, b));
        below.sort_by(|a, b| order(looking, a, b));
        let lines = above.into_iter().chain(below);
        lines.map(|line| line.shown).collect()
    }

    fn file_line(&self, row: &AttachmentRow, within: Option<String>) -> Line {
        let file = self.task_file(row);
        let owner = file.by.as_ref().map(|person| person.name.to_lowercase());
        Line {
            name: row.name.to_lowercase(),
            kind: ending(&row.name),
            owner: owner.unwrap_or_default(),
            size: row.size,
            added_ms: row.created_ms,
            shown: Document::File { file, within },
        }
    }

    /// The tree of folders, with where all of `things` can go. Where they lie now is no way to go,
    /// and what lies in a folder that is moved is left out.
    pub(crate) fn places_for(&self, things: &[Thing]) -> Vec<FolderPlace> {
        let mut moved = Vec::new();
        let mut homes = Vec::new();
        for thing in things {
            match *thing {
                Thing::Folder { id } => {
                    moved.push(id);
                    let row = self.model.folder(id);
                    homes.extend(row.map(|row| (row.project, row.parent)));
                }
                Thing::File { id } => {
                    let row = self.model.attachment(id);
                    homes.extend(row.map(|row| (row.project, row.folder)));
                }
            }
        }
        let Some(&(project, home)) = homes.first() else {
            return Vec::new();
        };
        let Some(row) = self.model.project(project) else {
            return Vec::new();
        };
        let shared = homes.iter().all(|one| *one == (project, home));
        let folders = self.model.folders(project);
        let can = |into: Option<FolderId>| {
            let fits = |&id: &FolderId| folders.may_put(Some(id), into).is_ok();
            !(shared && into == home) && moved.iter().all(fits)
        };
        let below = folders.iter().filter_map(|folder| {
            let path = folders.path(folder.id);
            if folders.in_trash(Some(folder.id)) || path.iter().any(|id| moved.contains(id)) {
                return None;
            }
            let names = path.iter().filter_map(|&id| folders.get(id));
            let names: Vec<_> = names.map(|one| (one.name.to_lowercase(), one.id)).collect();
            Some((names, folder))
        });
        let mut below: Vec<_> = below.collect();
        below.sort_by(|a, b| a.0.cmp(&b.0));
        let top = FolderPlace {
            folder: None,
            name: format!("{} (top)", row.name),
            depth: 0,
            can: can(None),
        };
        let below = below.into_iter().map(|(path, folder)| FolderPlace {
            folder: Some(folder.id),
            name: folder.name.to_owned(),
            depth: path.len(),
            can: can(Some(folder.id)),
        });
        std::iter::once(top).chain(below).collect()
    }

    pub(crate) fn found_file(&self, hit: FileHit) -> FoundFile {
        let line = hit.line.into_iter().map(|piece| Piece {
            // A line of a file may break; it is shown as one.
            text: piece.text.replace(char::is_control, " "),
            found: piece.found,
        });
        FoundFile {
            place: self.file_place(&hit.file),
            file: self.listed_file(&hit.file),
            page: hit.page,
            line: line.collect(),
        }
    }

    /// A file as the server lists it. This phone may not have its row.
    pub(super) fn listed_file(&self, entry: &FileEntry) -> TaskFile {
        let row = self.model.attachment(entry.id);
        TaskFile {
            file: file(entry.id, &entry.name, entry.size, &entry.mime),
            by: self.person(entry.uploader),
            created_ms: entry.created_ms,
            can_change: row.is_some_and(|row| self.may_change(row)),
        }
    }

    /// The task, documents or chat a file belongs to.
    pub(super) fn file_place(&self, entry: &FileEntry) -> String {
        let project = |id| self.model.project(id);
        if let Some(task) = entry.issue.and_then(|id| self.model.issue(id))
            && let Some(project) = project(task.project)
        {
            return format!("{} {}", issue_key(project, task), task.title);
        }
        if let Some(project) = entry.project.and_then(project) {
            return if entry.issue.is_some() {
                project.name.clone()
            } else {
                format!("Documents · {}", project.name)
            };
        }
        let channel = entry.channel.and_then(|id| self.model.channel(id));
        channel.map_or_else(|| "A chat".to_owned(), |row| self.chat_name(row))
    }
}

fn folder_line(row: &FolderRow, items: u64, within: Option<String>) -> Line {
    let created_ms = row.id.made_ms().unwrap_or_default();
    Line {
        name: row.name.to_lowercase(),
        kind: String::new(),
        owner: String::new(),
        size: items,
        added_ms: created_ms,
        shown: Document::Folder {
            id: row.id,
            name: row.name.clone(),
            items,
            created_ms,
            within,
        },
    }
}

/// What a file's kind is called: the ending of its name, when that is a short one.
fn ending(name: &str) -> String {
    let ending = name.rsplit_once('.').map_or("", |(_, ending)| ending);
    let short = (1..=4).contains(&ending.chars().count());
    if short { ending } else { "file" }.to_uppercase()
}

fn order(looking: &Looking, a: &Line, b: &Line) -> Ordering {
    let by = match looking.by {
        DocumentsBy::Name => a.name.cmp(&b.name),
        DocumentsBy::Kind => a.kind.cmp(&b.kind),
        DocumentsBy::Owner => a.owner.cmp(&b.owner),
        DocumentsBy::Size => a.size.cmp(&b.size),
        DocumentsBy::Added => a.added_ms.cmp(&b.added_ms),
    };
    let by = if looking.down { by.reverse() } else { by };
    by.then_with(|| a.name.cmp(&b.name))
}

/// Whether a found file passes the filters of the page that asked.
pub(crate) fn passes(entry: &FileEntry, kind: Option<FileKind>, person: Option<UserId>) -> bool {
    kind.is_none_or(|kind| kind == entry.kind) && person.is_none_or(|one| one == entry.uploader)
}
