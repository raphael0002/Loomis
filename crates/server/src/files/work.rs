//! Work on files that nobody waits for: preparing new ones, moving the old ones out of the
//! database, and erasing what no file refers to any more.
use std::{
    collections::{HashMap, HashSet},
    convert::Infallible,
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};

use domain::{AttachmentId, FolderId, ProjectId, UserId, WorkspaceId, file_type};
use protocol::{Change, FilePurgedRow, FolderPurgedRow, Row};
use sqlx::PgPool;
use uuid::Uuid;

use super::{
    engine::{self, remove_file},
    rules,
    store::{FileStore, Folder, Held, Sha, StoreError, age, hash_of, mark, remove_folder, unhex},
};
use crate::{
    db::{self, DbError, Tx},
    sync::Hub,
};

/// How often to look for work that nobody rang for, such as after a restart.
const POLL: Duration = Duration::from_secs(60);
const DAY: Duration = Duration::from_hours(24);
/// How many files of one workspace are prepared, or moved, before the next one has its turn.
const TURN: usize = 5;
/// How much of an old file is taken out of the database at once.
const CHUNK: i32 = 1024 * 1024;
/// A file on the disk that the database does not know is kept this long from when that was first
/// seen: it may belong to a newer copy of the database, still to be restored.
const UNKNOWN_KEPT: Duration = Duration::from_hours(7 * 24);
/// Most rows one transaction erases.
pub(super) const BATCH: i64 = 500;

/// Works on the folder for as long as the server runs.
pub(crate) async fn work(store: FileStore, pool: PgPool) -> Infallible {
    let Some(folder) = store.folder else {
        match std::future::pending::<Infallible>().await {}
    };
    let mut skipped = HashSet::new();
    let mut tidied: Option<Instant> = None;
    loop {
        let more = match pass(&pool, &folder, &mut skipped).await {
            Ok(more) => more,
            Err(error) => {
                tracing::warn!(%error, "files are not prepared");
                false
            }
        };
        if tidied.is_none_or(|at| at.elapsed() > DAY) {
            match tidy(&pool, &folder).await {
                Ok(()) => tidied = Some(Instant::now()),
                Err(error) => tracing::warn!(%error, "the files folder is not tidied"),
            }
        }
        if !more {
            // Whatever went wrong with these may have passed by the next look.
            skipped.clear();
            tokio::time::timeout(POLL, folder.helper.news.notified())
                .await
                .ok();
        }
    }
}

/// Everything that waits, until nothing does, and then the daily tidying. For tests, which do
/// not wait for [`work`].
pub async fn run_due_file_work(pool: &PgPool, store: &FileStore) -> Result<(), StoreError> {
    let Some(folder) = &store.folder else {
        return Ok(());
    };
    let mut skipped = HashSet::new();
    while pass(pool, folder, &mut skipped).await? {}
    tidy(pool, folder).await?;
    Ok(())
}

async fn workspaces(pool: &PgPool) -> Result<Vec<WorkspaceId>, DbError> {
    // Each has this job, and unlike `workspaces` it can be read without being in one.
    let all = sqlx::query_scalar!("SELECT workspace_id FROM jobs WHERE kind = 'nightly'")
        .fetch_all(pool)
        .await?;
    Ok(all.into_iter().map(WorkspaceId::from_uuid).collect())
}

/// A few files of every workspace; returns whether there may be more.
async fn pass(
    pool: &PgPool,
    folder: &Arc<Folder>,
    skipped: &mut HashSet<Uuid>,
) -> Result<bool, DbError> {
    let mut more = false;
    for workspace in workspaces(pool).await? {
        let mut prepared = 0;
        while prepared < TURN {
            match folder.prepare_one(pool, workspace).await {
                Ok(true) => prepared += 1,
                Ok(false) => break,
                // The other workspaces have their turn all the same.
                Err(error) => {
                    tracing::warn!(%error, %workspace, "files are not prepared");
                    break;
                }
            }
        }
        more |= prepared == TURN;
        match move_old(pool, folder, workspace, skipped).await {
            Ok(again) => more |= again,
            Err(error) => tracing::warn!(%error, %workspace, "old files are not moved"),
        }
    }
    Ok(more)
}

/// Moves a few files out of the database: copies one, reads the copy again from the disk, and only
/// when both are the same says that it is there. The one in the database stays for now, so this
/// can stop at any point. Returns whether there may be more.
async fn move_old(
    pool: &PgPool,
    folder: &Arc<Folder>,
    workspace: WorkspaceId,
    skipped: &mut HashSet<Uuid>,
) -> Result<bool, DbError> {
    let skip: Vec<Uuid> = (folder.damaged().iter())
        .chain(skipped.iter())
        .copied()
        .collect();
    let mut tx = db::begin_read(pool, workspace).await?;
    let old = sqlx::query!(
        "SELECT id, filename, mime, size FROM attachments \
         WHERE content IS NULL AND id <> ALL($1) ORDER BY created_at DESC LIMIT $2",
        &skip,
        i64::try_from(TURN).unwrap_or(1)
    )
    .fetch_all(&mut *tx)
    .await?;
    tx.commit().await?;
    // Each of them is moved or skipped, so this ends.
    let more = !old.is_empty();
    for file in old {
        if !folder.has_room(file.size).await {
            tracing::warn!("the disk is too full to move files out of the database");
            return Ok(false);
        }
        let id = AttachmentId::from_uuid(file.id);
        match move_one(
            pool,
            folder,
            workspace,
            id,
            &file.filename,
            &file.mime,
            file.size,
        )
        .await
        {
            Ok(true) => {}
            Ok(false) => {
                tracing::error!(%id, "a file in the database is damaged and stays there");
                folder.damaged().insert(file.id);
            }
            Err(error) => {
                tracing::warn!(%error, %id, "a file is not moved out of the database");
                skipped.insert(file.id);
            }
        }
    }
    Ok(more)
}

/// Returns false for one that is damaged where it is.
async fn move_one(
    pool: &PgPool,
    folder: &Arc<Folder>,
    workspace: WorkspaceId,
    id: AttachmentId,
    name: &str,
    mime: &str,
    size: i64,
) -> Result<bool, StoreError> {
    let mut incoming = folder.receive().await?;
    let mut tx = db::begin_read(pool, workspace).await?;
    let mut from = 1_i32;
    loop {
        let chunk = sqlx::query_scalar!(
            r#"SELECT substring(bytes FROM $2 FOR $3) AS "chunk!" FROM attachment_blobs
               WHERE attachment_id = $1"#,
            id.as_uuid(),
            from,
            CHUNK
        )
        .fetch_optional(&mut *tx)
        .await?;
        let Some(chunk) = chunk.filter(|chunk| !chunk.is_empty()) else {
            break;
        };
        incoming.write(&chunk).await?;
        from = from.saturating_add(CHUNK);
    }
    let expected = sqlx::query_scalar!(
        r#"SELECT sha256(bytes) AS "sha!" FROM attachment_blobs WHERE attachment_id = $1"#,
        id.as_uuid()
    )
    .fetch_optional(&mut *tx)
    .await?;
    tx.commit().await?;
    let received = incoming.finish().await?;
    let Held::Disk(arrived) = &received.held else {
        return Ok(false);
    };
    let copied = hash_of(&arrived.part.0).await?;
    if expected.as_deref() != Some(&arrived.sha[..]) || received.size != size {
        return Ok(false);
    }
    if copied != arrived.sha {
        return Err(std::io::Error::other("the disk does not give back what was written").into());
    }
    let is = file_type(name, &received.head, Some(mime));
    let mut tx = db::begin_files(pool, workspace).await?;
    engine::enter(&mut tx, workspace, &is, size, &copied).await?;
    // Nothing the apps know changes, so there is nothing to tell them.
    sqlx::query!(
        "UPDATE attachments SET content = $2 WHERE id = $1 AND content IS NULL",
        id.as_uuid(),
        &copied[..]
    )
    .execute(&mut *tx)
    .await?;
    arrived.settle(workspace, size).await?;
    tx.commit().await?;
    Ok(true)
}

/// Erases what no file refers to, each workspace on its own: trouble in one is told in the log and
/// leaves the others tidy.
async fn tidy(pool: &PgPool, folder: &Arc<Folder>) -> Result<(), DbError> {
    if let Err(error) = tidy_incoming(folder).await {
        tracing::warn!(%error, "what never finished arriving is not erased");
    }
    for workspace in workspaces(pool).await? {
        if let Err(error) = tidy_workspace(pool, folder, workspace).await {
            tracing::warn!(%error, %workspace, "the files folder is not tidied");
        }
    }
    Ok(())
}

/// Erases contents without a file, and what is on the disk without being in the database.
async fn tidy_workspace(
    pool: &PgPool,
    folder: &Arc<Folder>,
    workspace: WorkspaceId,
) -> Result<(), StoreError> {
    let mut tx = db::begin_read(pool, workspace).await?;
    let known = sqlx::query!(
        r#"SELECT sha256, EXISTS (
               SELECT 1 FROM attachments a
               WHERE a.workspace_id = c.workspace_id AND a.content = c.sha256
           ) AS "used!"
           FROM file_contents c"#
    )
    .fetch_all(&mut *tx)
    .await?;
    tx.commit().await?;
    let (mut kept, mut missing) = (HashSet::new(), 0_u32);
    for content in known {
        let sha = engine::sha(&content.sha256)?;
        if !content.used && folder.erase(pool, workspace, &sha).await? {
            continue;
        }
        if !tokio::fs::try_exists(folder.file(workspace, &sha)).await? {
            missing += 1;
        }
        kept.insert(sha);
    }
    if missing > 0 {
        tracing::error!(%workspace, missing, "files are missing from the files folder");
    }
    let mut unknown: HashMap<Sha, Duration> = (contents(&folder.of("unknown", workspace)).await?)
        .into_iter()
        .collect();
    for (sha, _) in contents(&folder.of("files", workspace)).await? {
        if kept.contains(&sha) {
            continue;
        }
        match unknown.remove(&sha) {
            None => mark(&folder.unknown(workspace, &sha)).await?,
            Some(since) if since > UNKNOWN_KEPT => {
                erase_unknown(pool, folder, workspace, &sha).await?;
                remove_file(&folder.unknown(workspace, &sha)).await?;
            }
            Some(_) => {}
        }
    }
    // Known again, or gone.
    for sha in unknown.keys() {
        remove_file(&folder.unknown(workspace, sha)).await?;
    }
    for (sha, _) in contents(&folder.of("copies", workspace)).await? {
        if !kept.contains(&sha) {
            // At worst this was of a file that came just now, and is made again.
            remove_folder(&folder.copies(workspace, &sha)).await;
        }
    }
    Ok(())
}

async fn tidy_incoming(folder: &Folder) -> std::io::Result<()> {
    let mut arriving = tokio::fs::read_dir(folder.incoming()).await?;
    while let Some(part) = arriving.next_entry().await? {
        if part.metadata().await.is_ok_and(|part| age(&part) > DAY) {
            if part.file_type().await?.is_dir() {
                remove_folder(&part.path()).await;
            } else if let Err(error) = remove_file(&part.path()).await {
                tracing::warn!(%error, "a file that never finished arriving is not erased");
            }
        }
    }
    Ok(())
}

/// Erases a file the database does not know. Entering it first, and taking that back, makes an
/// upload of the same content wait until it is gone.
async fn erase_unknown(
    pool: &PgPool,
    folder: &Arc<Folder>,
    workspace: WorkspaceId,
    sha: &Sha,
) -> Result<(), StoreError> {
    let mut tx = db::begin_files(pool, workspace).await?;
    let entered = sqlx::query!(
        "INSERT INTO file_contents (workspace_id, sha256, size, kind, picture, words) \
         VALUES ($1, $2, 0, 'other', 'none', 'none') ON CONFLICT DO NOTHING",
        workspace.as_uuid(),
        &sha[..]
    )
    .execute(&mut *tx)
    .await?;
    if entered.rows_affected() == 1 {
        remove_file(&folder.file(workspace, sha)).await?;
    }
    tx.rollback().await?;
    Ok(())
}

/// The contents under a workspace's folder, with how old each is.
async fn contents(dir: &Path) -> std::io::Result<Vec<(Sha, Duration)>> {
    let mut found = Vec::new();
    let mut parts = match tokio::fs::read_dir(dir).await {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(found),
        parts => parts?,
    };
    while let Some(part) = parts.next_entry().await? {
        // Not one of ours.
        if !part.file_type().await?.is_dir() {
            continue;
        }
        let mut files = tokio::fs::read_dir(part.path()).await?;
        while let Some(file) = files.next_entry().await? {
            if let Some(sha) = file.file_name().to_str().and_then(unhex)
                && let Ok(about) = file.metadata().await
            {
                found.push((sha, age(&about)));
            }
        }
    }
    Ok(found)
}

/// Erases for good the files and folders that were removed longer ago than the workspace keeps
/// them, and tells the apps.
pub(crate) async fn erase_trash(
    pool: &PgPool,
    workspace: WorkspaceId,
    hub: Option<&Hub>,
) -> Result<(), DbError> {
    loop {
        let writer = match hub {
            Some(hub) => Some(hub.writer_soon(workspace).await?),
            None => None,
        };
        let mut tx = db::begin_write(pool, workspace).await?;
        let days = rules::rules(&mut tx).await?.trash_days;
        let old = old_trash(&mut tx, days).await?;
        if old.files.is_empty() && old.folders.is_empty() {
            return Ok(());
        }
        let changes = erase(&mut tx, workspace, None, &old).await?;
        let committed = tx.commit().await;
        if let Some(writer) = writer {
            if committed.is_ok() {
                writer.publish_in_parts(changes);
            } else {
                writer.resync();
            }
        }
        committed?;
    }
}

/// The next files whose time in the trash is over, or else a folder with all that lies in it.
async fn old_trash(tx: &mut Tx, days: i32) -> Result<Gone, DbError> {
    let old = sqlx::query!(
        r#"SELECT id, project_id AS "project_id!" FROM attachments
           WHERE archived_at < now() - make_interval(days => $1)
             AND kept_from < now() - make_interval(days => $1) AND project_id IS NOT NULL
           ORDER BY archived_at LIMIT $2"#,
        days,
        BATCH
    )
    .fetch_all(&mut **tx)
    .await?;
    if !old.is_empty() {
        return Ok(Gone {
            files: old
                .iter()
                .map(|file| (file.id, ProjectId::from_uuid(file.project_id)))
                .collect(),
            ..Gone::default()
        });
    }
    let folder = sqlx::query_scalar!(
        "SELECT id FROM folders WHERE archived_at < now() - make_interval(days => $1) \
         ORDER BY archived_at LIMIT 1",
        days
    )
    .fetch_optional(&mut **tx)
    .await?;
    match folder {
        Some(folder) => Gone::with_folder(tx, FolderId::from_uuid(folder), Some(BATCH)).await,
        None => Ok(Gone::default()),
    }
}

/// The folders in the trash and those inside them: what lies in one is in the trash too, though
/// it is not marked.
pub(crate) async fn trashed_folders(tx: &mut Tx) -> Result<Vec<Uuid>, DbError> {
    let folders = sqlx::query_scalar!(
        r#"WITH RECURSIVE trashed AS (
               SELECT id FROM folders WHERE archived_at IS NOT NULL
               UNION
               SELECT f.id FROM folders f JOIN trashed t ON f.parent_id = t.id
           )
           SELECT id AS "id!" FROM trashed"#
    )
    .fetch_all(&mut **tx)
    .await?;
    Ok(folders)
}

/// What is to be erased for good.
#[derive(Default)]
pub(crate) struct Gone {
    pub(crate) files: Vec<(Uuid, ProjectId)>,
    pub(crate) folders: Vec<(Uuid, ProjectId)>,
}

impl Gone {
    /// A folder and everything in it, at any depth. When it holds `most` files or more, only that
    /// many of them: the folder goes once the others have.
    pub(crate) async fn with_folder(
        tx: &mut Tx,
        folder: FolderId,
        most: Option<i64>,
    ) -> Result<Self, DbError> {
        let folders = sqlx::query!(
            r#"WITH RECURSIVE inside AS (
                   SELECT id, project_id FROM folders WHERE id = $1
                   UNION
                   SELECT f.id, f.project_id FROM folders f JOIN inside i ON f.parent_id = i.id
               )
               SELECT id AS "id!", project_id AS "project_id!" FROM inside"#,
            folder.as_uuid()
        )
        .fetch_all(&mut **tx)
        .await?;
        let ids: Vec<Uuid> = folders.iter().map(|folder| folder.id).collect();
        let files = sqlx::query!(
            r#"SELECT id, project_id AS "project_id!" FROM attachments
               WHERE folder_id = ANY($1) LIMIT $2"#,
            &ids,
            most
        )
        .fetch_all(&mut **tx)
        .await?;
        let of = ProjectId::from_uuid;
        let files: Vec<_> = files.iter().map(|f| (f.id, of(f.project_id))).collect();
        let others = most.is_some_and(|most| i64::try_from(files.len()).is_ok_and(|n| n >= most));
        let folders = folders.iter().filter(|_| !others);
        Ok(Self {
            folders: folders.map(|f| (f.id, of(f.project_id))).collect(),
            files,
        })
    }
}

/// Erases files and folders. The contents go with the next tidying, unless another file has the
/// same.
pub(crate) async fn erase(
    tx: &mut Tx,
    workspace: WorkspaceId,
    actor: Option<UserId>,
    gone: &Gone,
) -> Result<Vec<Change>, DbError> {
    let ids = |of: &[(Uuid, ProjectId)]| of.iter().map(|(id, _)| *id).collect::<Vec<_>>();
    let (files, folders) = (ids(&gone.files), ids(&gone.folders));
    sqlx::query!(
        "DELETE FROM attachment_blobs WHERE attachment_id = ANY($1)",
        &files
    )
    .execute(&mut **tx)
    .await?;
    sqlx::query!("DELETE FROM attachments WHERE id = ANY($1)", &files)
        .execute(&mut **tx)
        .await?;
    sqlx::query!("DELETE FROM folders WHERE id = ANY($1)", &folders)
        .execute(&mut **tx)
        .await?;
    let files = gone.files.iter().map(|&(id, project)| {
        let file = AttachmentId::from_uuid(id);
        (
            id,
            project,
            Row::FilePurged(FilePurgedRow { id: file, project }),
        )
    });
    let folders = gone.folders.iter().map(|&(id, project)| {
        let folder = FolderId::from_uuid(id);
        let row = FolderPurgedRow {
            id: folder,
            project,
        };
        (id, project, Row::FolderPurged(row))
    });
    let mut changes = Vec::with_capacity(gone.files.len() + gone.folders.len());
    for (id, project, row) in files.chain(folders) {
        let sync_id =
            db::log_change(tx, workspace, Some(project), actor, &row, id, "insert").await?;
        changes.push(Change { sync_id, row });
    }
    Ok(changes)
}
