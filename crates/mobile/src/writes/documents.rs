//! Making, naming, moving and removing the folders and files of a project's documents.
use client::{Engine, Model};
use domain::{Action, AttachmentId, FolderId, ProjectId, can_purge, folder_name, free_file_name};
use protocol::{FolderRow, Op};
use uuid::Uuid;

use super::{GONE, NOT_ALLOWED, UNEXPECTED, files::change, sentence};
use crate::{
    message::{Call, Same, Taken, Thing},
    screens::View,
};

fn permit(view: &View, project: ProjectId) -> Result<(), &'static str> {
    if view.may(project, None, Action::EditIssue) {
        Ok(())
    } else {
        Err(NOT_ALLOWED)
    }
}

fn folder<'a>(model: &'a Model, view: &View, id: FolderId) -> Result<&'a FolderRow, &'static str> {
    let row = model.folder(id).ok_or(GONE)?;
    permit(view, row.project).map(|()| row)
}

/// Whether this person may put a file into `folder`, or at the top of the project.
pub(super) fn may_add(
    model: &Model,
    project: ProjectId,
    folder: Option<FolderId>,
) -> Result<(), &'static str> {
    permit(&View::new(model), project)?;
    let there = model.folders(project).is_there(folder);
    there.map_err(|_| "The folder is in the trash.")
}

pub(super) fn ops(model: &Model, view: &View, call: Call) -> Result<Vec<Op>, String> {
    Ok(match call {
        Call::MakeFolder {
            project,
            parent,
            name,
        } => {
            permit(view, project)?;
            let name = folder_name(&name).map_err(sentence)?;
            let folders = model.folders(project);
            folders.may_put(None, parent).map_err(sentence)?;
            vec![Op::CreateFolder {
                id: FolderId::from_uuid(Uuid::now_v7()),
                project,
                parent,
                name,
            }]
        }
        Call::RenameFolder { id, name } => {
            let row = folder(model, view, id)?;
            let name = folder_name(&name).map_err(sentence)?;
            if name == row.name {
                return Ok(Vec::new());
            }
            vec![Op::RenameFolder { id, name }]
        }
        Call::MoveDocuments { things, folder } => {
            let moves = things.into_iter();
            let moves = moves.map(|thing| moved(model, view, thing, folder));
            let moves: Result<Vec<_>, String> = moves.collect();
            moves?.into_iter().flatten().collect()
        }
        Call::TrashDocuments { things, on } => {
            let things = things.into_iter();
            let things = things.map(|thing| {
                Ok(match thing {
                    Thing::Folder { id } => (folder(model, view, id)?.archived != on)
                        .then_some(Op::ArchiveFolder { id, archived: on }),
                    Thing::File { id } => (change(model, view, id)?.archived != on)
                        .then_some(Op::ArchiveAttachment { id, archived: on }),
                })
            });
            let things: Result<Vec<_>, String> = things.collect();
            things?.into_iter().flatten().collect()
        }
        _ => return Err(UNEXPECTED.into()),
    })
}

/// The write that puts `thing` into the folder `to`; none when it lies there already.
fn moved(
    model: &Model,
    view: &View,
    thing: Thing,
    to: Option<FolderId>,
) -> Result<Option<Op>, String> {
    Ok(match thing {
        Thing::Folder { id } => {
            let row = folder(model, view, id)?;
            let folders = model.folders(row.project);
            folders.may_put(Some(id), to).map_err(sentence)?;
            (row.parent != to).then_some(Op::MoveFolder { id, parent: to })
        }
        Thing::File { id } => {
            let row = change(model, view, id)?;
            if row.issue.is_some() {
                return Err(UNEXPECTED.into());
            }
            let folders = model.folders(row.project);
            folders.is_there(to).map_err(sentence)?;
            (row.folder != to).then_some(Op::MoveAttachment { id, folder: to })
        }
    })
}

/// The writes that erase what lies in the trash, for good.
pub(crate) fn erase(engine: &Engine, things: Vec<Thing>) -> Result<Vec<Op>, String> {
    let model = engine.model();
    if !model.actor(None).is_some_and(|me| can_purge(&me)) {
        return Err("Only owners and admins erase files for good.".into());
    }
    let ops = things.into_iter().map(|thing| {
        let (archived, op) = match thing {
            Thing::Folder { id } => (
                model.folder(id).ok_or(GONE)?.archived,
                Op::EraseFolder { id },
            ),
            Thing::File { id } => (
                model.attachment(id).ok_or(GONE)?.archived,
                Op::EraseAttachment { id },
            ),
        };
        if archived { Ok(op) } else { Err(UNEXPECTED) }
    });
    let ops: Result<_, &str> = ops.collect();
    Ok(ops?)
}

/// What a file that is to be added as `name` is called there, and the file it takes the place of.
/// `Err` when the name is taken and nobody said what then. `coming` are the names of files on
/// their way there.
pub(crate) fn clash(
    model: &Model,
    (project, folder): (ProjectId, Option<FolderId>),
    name: String,
    same: Option<Same>,
    coming: &[&str],
) -> Result<(String, Option<AttachmentId>), Taken> {
    let low = name.to_lowercase();
    let there = model.documents(project).into_iter();
    let there: Vec<_> = there.filter(|file| file.folder == folder).collect();
    let Some(old) = there.iter().find(|file| file.name.to_lowercase() == low) else {
        return Ok((name, None));
    };
    match same {
        None => Err(Taken {
            name,
            folder: folder.and_then(|id| Some(model.folder(id)?.name.clone())),
        }),
        Some(Same::Replace) => Ok((name, Some(old.id))),
        Some(Same::KeepBoth) => {
            let there = there.iter().map(|file| file.name.as_str());
            let taken = there.chain(coming.iter().copied());
            let taken: Vec<_> = taken.map(str::to_lowercase).collect();
            let free = free_file_name(&name, |name| taken.contains(&name.to_lowercase()));
            Ok((free, None))
        }
    }
}
