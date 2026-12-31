//! Finding files by the words in them. Who may open a file is part of the question itself, so an
//! answer holds no file, count or line of another.
use axum::{
    Json,
    extract::{Path, State},
};
use domain::{AttachmentId, ChannelId, ProjectId, WorkspaceId, file_words};
use protocol::{FileEntry, FileHit, FileHits, FileSearch, HitPiece};
use uuid::Uuid;

use super::{manage::Kept, work};
use crate::{
    api::ApiError,
    db::{self, DbError, Tx},
    http::{AppState, Authenticated},
    limit::SEARCHES,
    view::View,
};

/// How long PostgreSQL may look for something.
pub(super) const SEARCH_TIME: &str = "5s";

/// Files in an answer, and pages when one file was asked about.
const FILES: usize = 30;
const PAGES: usize = 100;

/// Marks the words found in a line. Taken out of the text first, so none can stand in it.
const FROM: char = '\u{2}';
const TO: char = '\u{3}';

/// `POST /workspaces/{workspace}/file-search`. The words come in the body: addresses are logged.
pub(crate) async fn search(
    State(state): State<AppState>,
    session: Authenticated,
    Path(workspace): Path<WorkspaceId>,
    Json(asked): Json<FileSearch>,
) -> Result<Json<FileHits>, ApiError> {
    let _turn = SEARCHES.take(session.user).await.ok_or(ApiError::Busy)?;
    let mut tx = db::begin_read(&state.pool, workspace).await?;
    let view = View::load(&mut tx, session.user, Some(session.id))
        .await?
        .ok_or(ApiError::NotMember)?;
    Ok(Json(find(&mut tx, workspace, &view, &asked).await?))
}

/// What the typed words ask of PostgreSQL; `None` when there is nothing to look for, or only what
/// must not be there, which nearly everything answers. The search in `tx` then has `SEARCH_TIME`.
pub(crate) async fn question(tx: &mut Tx, typed: &str) -> Result<Option<String>, DbError> {
    let Some(words) = file_words(typed) else {
        return Ok(None);
    };
    // Otherwise each word that is too common to look for is a line in the log.
    sqlx::query(
        "SELECT set_config('client_min_messages', 'warning', true), \
                set_config('statement_timeout', $1, true)",
    )
    .bind(SEARCH_TIME)
    .execute(&mut **tx)
    .await?;
    let question = sqlx::query_scalar!(
        r#"WITH typed AS (
               SELECT websearch_to_tsquery('simple', $1) AS plain,
                      websearch_to_tsquery('english', $1) AS forms,
                      CASE WHEN $2::text IS NULL THEN websearch_to_tsquery('simple', '')
                      ELSE to_tsquery('simple', $2 || ':*') || plainto_tsquery('english', $2)
                      END AS last
           )
           -- `T` stands for all there is. A word too common for its forms may leave that.
           SELECT CASE WHEN querytree((plain || forms) && last) <> 'T'
                           THEN ((plain || forms) && last)::text
                       WHEN querytree(plain && last) <> 'T' THEN (plain && last)::text
                       ELSE '' END AS "question!"
           FROM typed"#,
        words.whole,
        words.last
    )
    .fetch_one(&mut **tx)
    .await?;
    Ok(Some(question).filter(|question| !question.is_empty()))
}

async fn find(
    tx: &mut Tx,
    workspace: WorkspaceId,
    view: &View,
    asked: &FileSearch,
) -> Result<FileHits, DbError> {
    let Some(question) = question(tx, &asked.text).await? else {
        return Ok(FileHits::default());
    };
    let projects: Vec<Uuid> = (view.reach().into_iter())
        .filter(|project| asked.project.is_none_or(|only| only == *project))
        .map(ProjectId::as_uuid)
        .collect();
    // A chat belongs to no project.
    let channels: Vec<Uuid> = (view.channel_reach().into_iter())
        .filter(|_| asked.project.is_none())
        .map(ChannelId::as_uuid)
        .collect();
    // They can neither be opened nor found where they lie.
    let trashed = work::trashed_folders(tx).await?;
    let file = asked.file.map(AttachmentId::as_uuid);
    let most = if file.is_some() { PAGES } else { FILES };
    let reach = Reach {
        projects,
        channels,
        trashed,
    };
    let mut hits = passages(tx, workspace, &question, &reach, file, most).await?;
    let more = hits.len() > most;
    hits.truncate(most);
    let unread = unread(tx, &reach, file).await?;
    Ok(FileHits { hits, more, unread })
}

/// Where whoever asks may look.
struct Reach {
    projects: Vec<Uuid>,
    channels: Vec<Uuid>,
    /// Folders that hold nothing for them.
    trashed: Vec<Uuid>,
}

/// The best place in each file, best file first, or every page of `file` that has the words.
async fn passages(
    tx: &mut Tx,
    workspace: WorkspaceId,
    question: &str,
    reach: &Reach,
    file: Option<Uuid>,
    most: usize,
) -> Result<Vec<FileHit>, DbError> {
    let found = sqlx::query!(
        r#"WITH mine AS (
               SELECT a.id, a.content, a.created_at
               FROM attachments a
               LEFT JOIN projects p ON p.id = a.project_id
               LEFT JOIN issues i ON i.id = a.issue_id
               LEFT JOIN messages m ON m.id = a.message_id
               WHERE a.archived_at IS NULL AND a.content IS NOT NULL
                 AND NOT COALESCE(a.folder_id = ANY($8), false)
                 AND ($5::uuid IS NULL OR a.id = $5)
                 AND ((a.project_id = ANY($3) AND p.archived_at IS NULL
                       AND i.archived_at IS NULL)
                      OR (a.channel_id = ANY($4) AND m.id IS NOT NULL AND m.deleted_at IS NULL))
           ), found AS (
               SELECT mine.id, mine.content, mine.created_at, w.page, w.part,
                      CASE WHEN $5::uuid IS NULL THEN 0 ELSE w.page END AS place,
                      ts_rank(w.words, $2::text::tsquery) AS fit
               FROM file_words w JOIN mine ON mine.content = w.sha256
               WHERE w.workspace_id = $1 AND w.words @@ $2::text::tsquery
           ), best AS (
               SELECT DISTINCT ON (id, place) * FROM found
               ORDER BY id, place, fit DESC, page, part
           ), top AS (
               SELECT * FROM best ORDER BY place, fit DESC, created_at DESC, id LIMIT $6
           )
           SELECT a.id AS "id!", a.filename AS "filename!", a.size AS "size!", a.mime AS "mime!",
                  c.kind AS "kind?", a.project_id, a.issue_id, a.channel_id, a.message_id,
                  a.uploader_id AS "uploader_id!",
                  (extract(epoch FROM a.created_at) * 1000)::bigint AS "created_ms!",
                  top.page AS "page!",
                  CASE WHEN strpos(plain.line, chr(2)) > 0 THEN plain.line
                       ELSE ts_headline('english', t.clean, $2::text::tsquery, $7) END AS "line!"
           FROM top
           JOIN attachments a ON a.id = top.id
           LEFT JOIN file_contents c ON c.sha256 = top.content
           JOIN LATERAL (
               SELECT translate(body, chr(2) || chr(3), '') AS clean FROM file_texts
               WHERE sha256 = top.content AND page = top.page AND part = top.part
           ) t ON true
           CROSS JOIN LATERAL (
               SELECT ts_headline('simple', t.clean, $2::text::tsquery, $7) AS line
           ) plain
           ORDER BY top.place, top.fit DESC, top.created_at DESC, top.id"#,
        workspace.as_uuid(),
        question,
        &reach.projects,
        &reach.channels,
        file,
        i64::try_from(most + 1).unwrap_or(i64::MAX),
        format!("StartSel={FROM}, StopSel={TO}, MaxFragments=1, MaxWords=26, MinWords=12"),
        &reach.trashed,
    )
    .fetch_all(&mut **tx)
    .await?;
    let hits = found.into_iter().map(|row| FileHit {
        file: FileEntry::from(Kept {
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
            archived_ms: None,
            archived_by: None,
        }),
        page: u32::try_from(row.page).unwrap_or(1),
        line: pieces(&row.line),
    });
    Ok(hits.collect())
}

/// How many of the files that could be in the answer the server has not read yet.
async fn unread(tx: &mut Tx, reach: &Reach, file: Option<Uuid>) -> Result<u32, DbError> {
    let unread = sqlx::query_scalar!(
        r#"SELECT count(*) AS "unread!"
           FROM attachments a
           LEFT JOIN projects p ON p.id = a.project_id
           LEFT JOIN issues i ON i.id = a.issue_id
           LEFT JOIN messages m ON m.id = a.message_id
           LEFT JOIN file_contents c ON c.sha256 = a.content
           WHERE a.archived_at IS NULL AND ($3::uuid IS NULL OR a.id = $3)
             AND NOT COALESCE(a.folder_id = ANY($4), false)
             AND (a.content IS NULL OR c.words = 'waiting')
             AND ((a.project_id = ANY($1) AND p.archived_at IS NULL AND i.archived_at IS NULL)
                  OR (a.channel_id = ANY($2) AND m.id IS NOT NULL AND m.deleted_at IS NULL))"#,
        &reach.projects,
        &reach.channels,
        file,
        &reach.trashed
    )
    .fetch_one(&mut **tx)
    .await?;
    Ok(u32::try_from(unread).unwrap_or(u32::MAX))
}

/// A line of text, cut where the found words begin and end, each gap in it one space. The gap
/// beside a found word is not part of it.
fn pieces(line: &str) -> Vec<HitPiece> {
    let mut pieces: Vec<HitPiece> = Vec::new();
    let (mut found, mut gap) = (false, false);
    for c in line.trim().chars() {
        match c {
            FROM => found = true,
            TO => found = false,
            c if c.is_whitespace() || c.is_control() => gap = true,
            c => {
                let mut text = String::new();
                if std::mem::take(&mut gap) && !pieces.is_empty() {
                    text.push(' ');
                }
                match pieces.last_mut() {
                    Some(last) if last.found == found => last.text.push_str(&text),
                    Some(last) if found => {
                        last.text.push_str(&text);
                        pieces.push(HitPiece {
                            text: String::new(),
                            found,
                        });
                    }
                    _ => pieces.push(HitPiece { text, found }),
                }
                if let Some(last) = pieces.last_mut() {
                    last.text.push(c);
                }
            }
        }
    }
    pieces
}

#[cfg(test)]
mod tests;
