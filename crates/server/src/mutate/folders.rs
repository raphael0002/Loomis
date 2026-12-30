//! Folders of a project's documents. The rules of the tree come from `domain`; writers of one
//! workspace take turns, so what is checked here still holds when it is written.
use domain::{
    Action, AttachmentId, DomainError, FOLDERS_MAX, FolderId, Folders, ProjectId, can, can_purge,
    folder_name,
};
use protocol::{AttachmentRow, FolderRow, RejectCode, Row};

use super::{MutationError, Write, reject, visibility_only};
use crate::{
    db::{AttachmentRecord, FolderRecord},
    files,
};

impl Write {
    pub(super) async fn folder_op(&mut self, op: protocol::Op) -> Result<(), MutationError> {
        use protocol::Op;
        match op {
            Op::MoveAttachment { id, folder } => self.move_attachment(id, folder).await,
            Op::CreateFolder {
                id,
                project,
                parent,
                name,
            } => self.create_folder(id, project, parent, &name).await,
            Op::RenameFolder { id, name } => {
                self.change_folder(id, |folder| folder.name = name).await
            }
            Op::MoveFolder { id, parent } => {
                self.change_folder(id, |folder| folder.parent = parent)
                    .await
            }
            Op::ArchiveFolder { id, archived } => self.archive_folder(id, archived).await,
            Op::EraseFolder { id } => self.erase_folder(id).await,
            _ => Err(reject(RejectCode::Invalid)),
        }
    }

    /// Every folder of the project, those in the trash too.
    pub(super) async fn folders_of(
        &mut self,
        project: ProjectId,
    ) -> Result<Vec<FolderRow>, MutationError> {
        let folders = sqlx::query_as!(
            FolderRecord,
            r#"SELECT id, project_id, parent_id, name, archived_at IS NOT NULL AS "archived!"
               FROM folders WHERE project_id = $1"#,
            project.as_uuid()
        )
        .fetch_all(&mut *self.tx)
        .await?;
        Ok(folders.into_iter().map(FolderRow::from).collect())
    }

    pub(super) async fn folder_project(
        &mut self,
        id: FolderId,
    ) -> Result<ProjectId, MutationError> {
        let project =
            sqlx::query_scalar!("SELECT project_id FROM folders WHERE id = $1", id.as_uuid())
                .fetch_optional(&mut *self.tx)
                .await?;
        project
            .map(ProjectId::from_uuid)
            .ok_or(reject(RejectCode::NotFound))
    }

    /// Folders are for whoever may add documents.
    async fn may_sort(&mut self, project: ProjectId) -> Result<(), MutationError> {
        let (actor, visibility) = self.in_project(project).await?;
        if can(&actor, Action::EditIssue, &visibility_only(visibility)) {
            Ok(())
        } else {
            Err(reject(RejectCode::Forbidden))
        }
    }

    /// The folder, if this person may change it, and all folders of its project.
    async fn folder(&mut self, id: FolderId) -> Result<(FolderRow, Vec<FolderRow>), MutationError> {
        let project = self.folder_project(id).await?;
        self.may_sort(project).await?;
        let all = self.folders_of(project).await?;
        let folder = all.iter().find(|folder| folder.id == id).cloned();
        Ok((folder.ok_or(reject(RejectCode::NotFound))?, all))
    }

    /// Renames a folder or moves it, unless it is in the trash.
    async fn change_folder(
        &mut self,
        id: FolderId,
        change: impl FnOnce(&mut FolderRow),
    ) -> Result<(), MutationError> {
        let (mut folder, all) = self.folder(id).await?;
        tree(&all).is_there(Some(id)).map_err(refused)?;
        change(&mut folder);
        self.put_folder(folder, &all).await
    }

    async fn create_folder(
        &mut self,
        id: FolderId,
        project: ProjectId,
        parent: Option<FolderId>,
        name: &str,
    ) -> Result<(), MutationError> {
        let name = folder_name(name).map_err(refused)?;
        self.may_sort(project).await?;
        let folders = self.folders_of(project).await?;
        if folders.len() >= FOLDERS_MAX {
            return Err(reject(RejectCode::Invalid));
        }
        let tree = tree(&folders);
        tree.may_put(None, parent).map_err(refused)?;
        let folder = FolderRow {
            id,
            project,
            parent,
            name: tree.free_name(None, parent, &name),
            archived: false,
        };
        sqlx::query!(
            "INSERT INTO folders (id, workspace_id, project_id, parent_id, name) \
             VALUES ($1, $2, $3, $4, $5)",
            id.as_uuid(),
            self.workspace.as_uuid(),
            project.as_uuid(),
            parent.map(FolderId::as_uuid),
            folder.name
        )
        .execute(&mut *self.tx)
        .await?;
        self.log(project, Row::Folder(folder), id.as_uuid(), "insert")
            .await
    }

    /// Gives a folder its place and name, which may get a number there, and takes it out of the
    /// trash.
    async fn put_folder(
        &mut self,
        mut folder: FolderRow,
        all: &[FolderRow],
    ) -> Result<(), MutationError> {
        let (id, tree) = (folder.id, tree(all));
        let name = folder_name(&folder.name).map_err(refused)?;
        tree.may_put(Some(id), folder.parent).map_err(refused)?;
        folder.name = tree.free_name(Some(id), folder.parent, &name);
        folder.archived = false;
        sqlx::query!(
            "UPDATE folders SET parent_id = $2, name = $3, archived_at = NULL WHERE id = $1",
            id.as_uuid(),
            folder.parent.map(FolderId::as_uuid),
            folder.name
        )
        .execute(&mut *self.tx)
        .await?;
        self.log(folder.project, Row::Folder(folder), id.as_uuid(), "update")
            .await
    }

    /// Moves a folder with all that lies in it to the trash, or back to its place. It comes back
    /// at the top if that place is itself in the trash.
    async fn archive_folder(&mut self, id: FolderId, archived: bool) -> Result<(), MutationError> {
        let (mut folder, all) = self.folder(id).await?;
        if !archived {
            folder.parent = folder
                .parent
                .filter(|_| !tree(&all).in_trash(folder.parent));
            return self.put_folder(folder, &all).await;
        }
        sqlx::query!(
            "UPDATE folders SET archived_at = COALESCE(archived_at, now()) WHERE id = $1",
            id.as_uuid()
        )
        .execute(&mut *self.tx)
        .await?;
        folder.archived = true;
        self.log(folder.project, Row::Folder(folder), id.as_uuid(), "update")
            .await
    }

    async fn erase_folder(&mut self, id: FolderId) -> Result<(), MutationError> {
        if !can_purge(&self.actor) {
            return Err(reject(RejectCode::Forbidden));
        }
        if !self.folder(id).await?.0.archived {
            return Err(reject(RejectCode::Invalid));
        }
        let gone = files::Gone::with_folder(&mut self.tx, id, None).await?;
        self.erase(&gone).await
    }

    async fn move_attachment(
        &mut self,
        id: AttachmentId,
        folder: Option<FolderId>,
    ) -> Result<(), MutationError> {
        let (project, archived) = self.changeable_file(id).await?;
        if archived {
            return Err(reject(RejectCode::Conflict));
        }
        let folders = self.folders_of(project).await?;
        tree(&folders).is_there(folder).map_err(refused)?;
        let record = sqlx::query_as!(
            AttachmentRecord,
            r#"UPDATE attachments SET folder_id = $2 WHERE id = $1 AND issue_id IS NULL
               RETURNING id, issue_id, project_id AS "project_id!", filename, size, mime, uploader_id,
                   (extract(epoch FROM created_at) * 1000)::bigint AS "created_ms!",
                   archived_at IS NOT NULL AS "archived!", folder_id"#,
            id.as_uuid(),
            folder.map(FolderId::as_uuid)
        )
        .fetch_optional(&mut *self.tx)
        .await?
        // A file on a task lies in no folder.
        .ok_or(reject(RejectCode::Invalid))?;
        let row = Row::Attachment(AttachmentRow::try_from(record)?);
        self.log(project, row, id.as_uuid(), "update").await
    }
}

pub(super) fn tree(folders: &[FolderRow]) -> Folders<'_> {
    folders.iter().map(FolderRow::folder).collect()
}

/// A folder that is gone meanwhile is a conflict; anything else no app asks for.
fn refused(error: DomainError) -> MutationError {
    reject(match error {
        DomainError::FolderGone => RejectCode::Conflict,
        _ => RejectCode::Invalid,
    })
}
