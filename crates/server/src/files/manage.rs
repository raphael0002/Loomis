//! Settings' Files page: what the workspace keeps, for its owners and admins. Files in projects and
//! chats they are not in count in the totals and are never listed or named.
use std::cmp::Reverse;

use axum::{
    Json,
    extract::{Path, State},
};
use domain::{
    Action, AttachmentId, ChannelId, FileKind, FolderId, IssueId, MessageId, ProjectId, UserId,
    WorkspaceId, can_change_file_rules,
};
use protocol::{FileEntry, FileListing, FileShare, FileTotals, ListedFiles};
use uuid::Uuid;

use super::{
    rules::rules,
    work::{self, Gone},
};
use crate::{
    api::ApiError,
    audit::{self, Kind},
    db::{self, DbError, Tx},
    http::{AppState, Authenticated},
    view::View,
};

/// Files in one answer.
const PAGE: u16 = 100;

/// The projects whose files whoever looks after them may erase for good; refuses everyone else.
async fn eraser(tx: &mut Tx, session: &Authenticated) -> Result<Vec<Uuid>, ApiError> {
    let view = keeper(tx, session).await?;
    if !view.may_purge() {
        return Err(ApiError::Forbidden);
    }
    let projects = view.reach().into_iter();
    let projects = projects.filter(|&project| view.may(project, Action::EditIssue));
    Ok(projects.map(ProjectId::as_uuid).collect())
}

/// What whoever looks after the files may see; refuses everyone else.
async fn keeper(tx: &mut Tx, session: &Authenticated) -> Result<View, ApiError> {
    let (actor, _) = db::acting(tx, session.user, Some(session.id))
        .await?
        .ok_or(ApiError::NotMember)?;
    if !can_change_file_rules(&actor) {
        return Err(ApiError::Forbidden);
    }
    View::load(tx, session.user, Some(session.id))
        .await?
        .ok_or(ApiError::NotMember)
}

fn reach(view: &View) -> (Vec<Uuid>, Vec<Uuid>) {
    let projects = view.reach().into_iter().map(ProjectId::as_uuid);
    let channels = view.channel_reach().into_iter().map(ChannelId::as_uuid);
    (projects.collect(), channels.collect())
}

fn share(files: i64, bytes: i64) -> FileShare {
    FileShare {
        files: u32::try_from(files).unwrap_or(u32::MAX),
        bytes: u64::try_from(bytes).unwrap_or(0),
    }
}

/// A row of `attachments` as the lists show it.
pub(super) struct Kept {
    pub(super) id: Uuid,
    pub(super) filename: String,
    pub(super) size: i64,
    pub(super) mime: String,
    pub(super) kind: Option<String>,
    pub(super) project_id: Option<Uuid>,
    pub(super) issue_id: Option<Uuid>,
    pub(super) channel_id: Option<Uuid>,
    pub(super) message_id: Option<Uuid>,
    pub(super) uploader_id: Uuid,
    pub(super) created_ms: i64,
    pub(super) archived_ms: Option<i64>,
    pub(super) archived_by: Option<Uuid>,
}

impl From<Kept> for FileEntry {
    fn from(row: Kept) -> Self {
        Self {
            id: AttachmentId::from_uuid(row.id),
            name: row.filename,
            size: u64::try_from(row.size).unwrap_or(0),
            kind: (row.kind.as_deref().and_then(FileKind::parse))
                .unwrap_or_else(|| FileKind::of_type(&row.mime)),
            mime: row.mime,
            project: row.project_id.map(ProjectId::from_uuid),
            issue: row.issue_id.map(IssueId::from_uuid),
            channel: row.channel_id.map(ChannelId::from_uuid),
            message: row.message_id.map(MessageId::from_uuid),
            uploader: UserId::from_uuid(row.uploader_id),
            created_ms: row.created_ms,
            archived_ms: row.archived_ms,
            archived_by: row.archived_by.map(UserId::from_uuid),
        }
    }
}

/// `GET /workspaces/{workspace}/file-totals`.
pub(crate) async fn totals(
    State(state): State<AppState>,
    session: Authenticated,
    Path(workspace): Path<WorkspaceId>,
) -> Result<Json<FileTotals>, ApiError> {
    let mut tx = db::begin_read(&state.pool, workspace).await?;
    let view = keeper(&mut tx, &session).await?;
    let limit = rules(&mut tx).await?.space_bytes;
    let mut totals = add_up(&mut tx, &view).await?;
    totals.limit = limit.map(|limit| share(0, limit).bytes);
    Ok(Json(totals))
}

/// One pass over the files, added up in each way the page shows.
async fn add_up(tx: &mut Tx, view: &View) -> Result<FileTotals, DbError> {
    let (projects, channels) = reach(view);
    let trashed = work::trashed_folders(tx).await?;
    let rows = sqlx::query!(
        r#"WITH kept AS (
               SELECT a.size, a.project_id, a.uploader_id,
                      a.archived_at IS NOT NULL
                          OR COALESCE(a.folder_id = ANY($3), false) AS trash,
                      COALESCE(c.kind, a.mime) AS kind,
                      to_char(a.created_at, 'YYYY-MM') AS month,
                      NOT COALESCE(a.project_id = ANY($1) OR a.channel_id = ANY($2), false)
                          AS hidden
               FROM attachments a LEFT JOIN file_contents c ON c.sha256 = a.content
           )
           SELECT GROUPING(kind, project_id, uploader_id, month, hidden, trash) AS "way!",
                  kind AS "kind?", project_id AS "project_id?", uploader_id AS "uploader_id?",
                  month AS "month?", hidden AS "hidden?", trash AS "trash?",
                  count(*) AS "files!", COALESCE(sum(size), 0)::bigint AS "bytes!"
           FROM kept
           GROUP BY GROUPING SETS ((kind), (project_id), (uploader_id), (month), (hidden), (trash))"#,
        &projects,
        &channels,
        &trashed
    )
    .fetch_all(&mut **tx)
    .await?;
    let mut totals = FileTotals::default();
    for row in rows {
        let share = share(row.files, row.bytes);
        // One bit for each column that a row does not add up by, the first the highest.
        match row.way {
            0b01_1111 => {
                let name = row.kind.unwrap_or_default();
                let kind = FileKind::parse(&name).unwrap_or_else(|| FileKind::of_type(&name));
                match totals.kinds.iter_mut().find(|(is, _)| *is == kind) {
                    Some((_, sum)) => {
                        sum.files = sum.files.saturating_add(share.files);
                        sum.bytes = sum.bytes.saturating_add(share.bytes);
                    }
                    None => totals.kinds.push((kind, share)),
                }
            }
            0b10_1111 => {
                let project = row.project_id.map(ProjectId::from_uuid);
                let project = project.filter(|project| view.sees_project(*project));
                totals
                    .projects
                    .extend(project.map(|project| (project, share)));
            }
            0b11_0111 => {
                let person = row.uploader_id.map(UserId::from_uuid);
                totals.people.extend(person.map(|person| (person, share)));
            }
            0b11_1011 => totals
                .months
                .extend(row.month.map(|month| (month, share.bytes))),
            0b11_1101 if row.hidden == Some(true) => totals.hidden = share,
            0b11_1110 if row.trash == Some(true) => totals.trash = share,
            0b11_1110 => totals.files = share,
            _ => {}
        }
    }
    totals.kinds.sort_by_key(|(_, share)| Reverse(share.bytes));
    totals
        .projects
        .sort_by_key(|(_, share)| Reverse(share.bytes));
    totals.people.sort_by_key(|(_, share)| Reverse(share.bytes));
    totals.months.sort();
    let health = sqlx::query!(
        r#"SELECT ((SELECT COALESCE(sum(size), 0) FROM file_contents)
                   + (SELECT COALESCE(sum(size), 0) FROM attachments WHERE content IS NULL)
                  )::bigint AS "space!",
                  (SELECT count(*) FROM file_contents
                   WHERE picture = 'waiting' OR words = 'waiting') AS "waiting!",
                  (SELECT count(*) FROM file_contents
                   WHERE picture = 'failed' OR words = 'failed') AS "failed!",
                  (SELECT count(*) FROM attachments WHERE content IS NULL) AS "unmoved!""#
    )
    .fetch_one(&mut **tx)
    .await?;
    totals.space = share(0, health.space).bytes;
    totals.waiting = share(health.waiting, 0).files;
    totals.failed = share(health.failed, 0).files;
    totals.unmoved = share(health.unmoved, 0).files;
    Ok(totals)
}

/// `POST /workspaces/{workspace}/file-list`. Asked for in the body: addresses are logged, and
/// what is looked for is a file's name.
pub(crate) async fn list(
    State(state): State<AppState>,
    session: Authenticated,
    Path(workspace): Path<WorkspaceId>,
    Json(asked): Json<FileListing>,
) -> Result<Json<ListedFiles>, ApiError> {
    let mut tx = db::begin_read(&state.pool, workspace).await?;
    let view = keeper(&mut tx, &session).await?;
    let (files, mut total) = page(&mut tx, &view, &asked).await?;
    if files.is_empty() && asked.skip > 0 {
        // Past the end, no file is there to say how many there are.
        let first = FileListing {
            skip: 0,
            limit: Some(1),
            ..asked.clone()
        };
        (_, total) = page(&mut tx, &view, &first).await?;
    }
    let shown = asked.skip.saturating_add(count(files.len()));
    Ok(Json(ListedFiles {
        more: !files.is_empty() && shown < total,
        files,
        total: Some(total),
    }))
}

fn count(files: usize) -> u32 {
    u32::try_from(files).unwrap_or(u32::MAX)
}

/// The files of one page, and how many there are on all of them.
async fn page(
    tx: &mut Tx,
    view: &View,
    asked: &FileListing,
) -> Result<(Vec<FileEntry>, u32), DbError> {
    let (projects, channels) = reach(view);
    let trashed = work::trashed_folders(tx).await?;
    let name: String = asked.text.trim().to_lowercase().chars().take(200).collect();
    let rows = sqlx::query!(
        r#"SELECT a.id, a.filename, a.size, a.mime, c.kind AS "kind?", a.project_id, a.issue_id,
                  a.channel_id, a.message_id, a.uploader_id, a.archived_by,
                  (extract(epoch FROM a.created_at) * 1000)::bigint AS "created_ms!",
                  -- One that is in the trash with its folder has no time of its own.
                  (extract(epoch FROM CASE WHEN $3 = 'trash'
                       THEN COALESCE(a.archived_at, a.created_at) END) * 1000)::bigint
                      AS archived_ms,
                  count(*) OVER () AS "total!"
           FROM attachments a LEFT JOIN file_contents c ON c.sha256 = a.content
           WHERE (a.project_id = ANY($1) OR a.channel_id = ANY($2))
             AND (a.archived_at IS NOT NULL OR COALESCE(a.folder_id = ANY($11), false))
                 = ($3 = 'trash')
             AND ($3 <> 'unsent' OR (a.channel_id IS NOT NULL AND a.message_id IS NULL))
             AND ($3 <> 'failed' OR c.picture = 'failed' OR c.words = 'failed')
             AND ($4 = '' OR strpos(lower(a.filename), $4) > 0)
             AND ($5::text IS NULL OR c.kind = $5)
             AND ($6::uuid IS NULL OR a.project_id = $6)
             AND ($7::uuid IS NULL OR a.uploader_id = $7)
             AND ($8::integer IS NULL OR a.created_at > now() - make_interval(days => $8))
           ORDER BY CASE WHEN $3 = 'largest' THEN a.size END DESC,
                    COALESCE(a.archived_at, a.created_at) DESC, a.id DESC
           LIMIT $9 OFFSET $10"#,
        &projects,
        &channels,
        asked.list.name(),
        name,
        asked.kind.map(FileKind::name),
        asked.project.map(ProjectId::as_uuid),
        asked.person.map(UserId::as_uuid),
        asked.days.map(i32::from),
        i64::from(asked.limit.unwrap_or(PAGE).clamp(1, PAGE)),
        i64::from(asked.skip),
        &trashed
    )
    .fetch_all(&mut **tx)
    .await?;
    let total = rows.first().map_or(0, |row| row.total);
    let files = rows.into_iter().map(|row| {
        FileEntry::from(Kept {
            id: row.id,
            filename: row.filename,
            size: row.size,
            mime: row.mime,
            kind: row.kind,
            project_id: row.project_id,
            issue_id: row.issue_id,
            channel_id: row.channel_id,
            message_id: row.message_id,
            uploader_id: row.uploader_id,
            created_ms: row.created_ms,
            archived_ms: row.archived_ms,
            archived_by: row.archived_by,
        })
    });
    Ok((files.collect(), u32::try_from(total).unwrap_or(u32::MAX)))
}

/// `DELETE /workspaces/{workspace}/file-trash`: erases for good what is in the trash of the
/// projects whoever asks can see. Answers how many files that were.
pub(crate) async fn empty_trash(
    State(state): State<AppState>,
    session: Authenticated,
    Path(workspace): Path<WorkspaceId>,
) -> Result<Json<u32>, ApiError> {
    let mut tx = db::begin_read(&state.pool, workspace).await?;
    eraser(&mut tx, &session).await?;
    tx.commit().await?;
    let mut erased: u32 = 0;
    loop {
        let writer = state.hub.writer(workspace).await;
        let mut tx = db::begin_write(&state.pool, workspace).await?;
        let projects = eraser(&mut tx, &session).await?;
        let trash = next_in_trash(&mut tx, &projects).await?;
        if trash.files.is_empty() && trash.folders.is_empty() {
            return Ok(Json(erased));
        }
        let changes = work::erase(&mut tx, workspace, Some(session.user), &trash).await?;
        let gone = u32::try_from(trash.files.len()).unwrap_or(u32::MAX);
        let files = match (trash.folders.is_empty(), gone) {
            (true, 1) => "file",
            (true, _) => "files",
            (false, 1) => "file in a folder",
            (false, _) => "files in a folder",
        };
        // Without names: whoever reads the log may not be in the project.
        let what = format!("emptied the trash of files: {gone} {files} erased for good");
        audit::record(&mut tx, workspace, session.by(), Kind::Security, &what).await?;
        let committed = tx.commit().await;
        if committed.is_ok() {
            writer.publish_in_parts(changes);
        } else {
            writer.resync();
        }
        committed?;
        erased = erased.saturating_add(gone);
    }
}

/// The next files in the trash of `projects`, or else a folder with all that lies in it.
async fn next_in_trash(tx: &mut Tx, projects: &[Uuid]) -> Result<Gone, ApiError> {
    let files = sqlx::query!(
        r#"SELECT id, project_id AS "project_id!" FROM attachments
           WHERE archived_at IS NOT NULL AND project_id = ANY($1)
           ORDER BY archived_at LIMIT $2 FOR UPDATE"#,
        projects,
        work::BATCH
    )
    .fetch_all(&mut **tx)
    .await?;
    if !files.is_empty() {
        return Ok(Gone {
            files: (files.iter())
                .map(|file| (file.id, ProjectId::from_uuid(file.project_id)))
                .collect(),
            ..Gone::default()
        });
    }
    let folder = sqlx::query_scalar!(
        "SELECT id FROM folders WHERE archived_at IS NOT NULL AND project_id = ANY($1) \
         ORDER BY archived_at LIMIT 1",
        projects
    )
    .fetch_optional(&mut **tx)
    .await?;
    Ok(match folder {
        Some(folder) => {
            Gone::with_folder(tx, FolderId::from_uuid(folder), Some(work::BATCH)).await?
        }
        None => Gone::default(),
    })
}
