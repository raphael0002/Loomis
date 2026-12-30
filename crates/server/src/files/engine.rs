//! Copies and words of the files in the folder: asks the helper, and keeps what it made.
use std::{io, time::Duration};

use domain::{FileKind, FileType, Quality, WorkspaceId, has_copies, has_words, text_room};
use protocol::FileCopy;
use sqlx::PgPool;
use tokio::sync::SemaphorePermit;

use super::{
    helper::{Answer, HelperError, Job, LIMIT, Passage, WORDS, Words, copy_name},
    rules,
    store::{Folder, Sha, move_to, remove_folder},
};
use crate::db::{self, DbError, Tx};

/// How often a file that stops the helper is tried.
const TRIES: i16 = 3;
/// How often in a row the server may stop while it works on a file: once may be an update.
const UNANSWERED: i16 = 5;
/// What the results of one file may need on the disk.
const RESULTS: i64 = 64 * 1024 * 1024;
/// Longest list of words believed: with every letter escaped, the most text there can be.
const WORDS_FILE_MAX: u64 = 64 * 1024 * 1024;

/// What to get out of one content.
pub(super) struct Wish {
    pub(super) kind: FileKind,
    pub(super) quality: Quality,
    pub(super) copies: Vec<FileCopy>,
    pub(super) words: bool,
    pub(super) limit: Duration,
}

/// Enters a content. The attachment that needs it follows in the same transaction, and then the
/// file is settled in its place: the transaction holds the content's row, so nobody erases it in
/// between.
pub(crate) async fn enter(
    tx: &mut Tx,
    workspace: WorkspaceId,
    is: &FileType,
    size: i64,
    sha: &Sha,
) -> Result<(), DbError> {
    let state = |has: bool| if has { "waiting" } else { "none" };
    sqlx::query!(
        // The same archive may come back under a name that says which program it is for.
        "INSERT INTO file_contents AS old (workspace_id, sha256, size, kind, picture, words) \
         VALUES ($1, $2, $3, $4, $5, $6) \
         ON CONFLICT (workspace_id, sha256) DO UPDATE SET \
             kind = CASE WHEN old.kind = 'other' THEN EXCLUDED.kind ELSE old.kind END, \
             words = CASE WHEN old.kind = 'other' THEN EXCLUDED.words ELSE old.words END",
        workspace.as_uuid(),
        &sha[..],
        size,
        is.kind.name(),
        state(has_copies(is.kind, &is.mime)),
        state(has_words(is.kind))
    )
    .execute(&mut **tx)
    .await?;
    Ok(())
}

impl Folder {
    /// Runs the helper on one content and puts the copies it makes in their place.
    pub(super) async fn make(
        &self,
        turn: &SemaphorePermit<'_>,
        workspace: WorkspaceId,
        sha: &Sha,
        wish: Wish,
    ) -> Result<(Answer, Vec<Passage>), HelperError> {
        let out = self.temporary();
        tokio::fs::create_dir(&out.0).await?;
        let job = Job {
            file: self.file(workspace, sha),
            out: out.0.clone(),
            kind: wish.kind,
            quality: wish.quality,
            copies: wish.copies,
            words: wish.words,
        };
        let answer = self.helper.run(turn, &job, wish.limit).await?;
        let place = self.copies(workspace, sha);
        let mut bytes = 0;
        for &copy in &job.copies {
            let name = copy_name(copy, job.quality);
            let made = out.0.join(&name);
            bytes += tokio::fs::metadata(&made).await?.len();
            move_to(&made, &place.join(&name)).await?;
        }
        if bytes > 0 {
            self.count_copies(workspace, bytes).await;
        }
        let passages = if matches!(answer.words, Some(Words::All | Words::Cut)) {
            let words = out.0.join(WORDS);
            if tokio::fs::metadata(&words).await?.len() > WORDS_FILE_MAX {
                return Err(HelperError::Broken);
            }
            let words = tokio::fs::read(&words).await?;
            serde_json::from_slice(&words).map_err(|_| HelperError::Broken)?
        } else {
            Vec::new()
        };
        Ok((answer, passages))
    }

    /// Prepares the newest content of `workspace` that waits: the two smaller copies of a picture,
    /// which nearly everyone looks at, and the words of a document. Returns whether there was one.
    pub(super) async fn prepare_one(
        &self,
        pool: &PgPool,
        workspace: WorkspaceId,
    ) -> Result<bool, DbError> {
        if !self.has_room(RESULTS).await {
            tracing::warn!("the disk is too full to prepare files");
            return Ok(false);
        }
        // If people are looking at pages, this can wait.
        let Ok(turn) = self.helper.turn().await else {
            return Ok(false);
        };
        // Noted before it runs, so a file that stops the whole server is not tried forever.
        let mut tx = db::begin_files(pool, workspace).await?;
        let found = sqlx::query!(
            r#"UPDATE file_contents
               SET unanswered = LEAST(unanswered + 1, 100), tried_at = now()
               WHERE (workspace_id, sha256) = (
                   SELECT workspace_id, sha256 FROM file_contents
                   WHERE picture = 'waiting' OR words = 'waiting'
                   ORDER BY tried_at NULLS FIRST, created_at DESC LIMIT 1
               )
               RETURNING sha256, kind, picture = 'waiting' AS "picture!",
                   words = 'waiting' AS "words!", tries, unanswered"#
        )
        .fetch_optional(&mut *tx)
        .await?;
        let quality = rules::rules(&mut tx).await?.quality;
        tx.commit().await?;
        let Some(found) = found else {
            return Ok(false);
        };
        let sha = sha(&found.sha256)?;
        let kind = FileKind::parse(&found.kind).ok_or(DbError::Stored("file kind"))?;
        if found.unanswered > UNANSWERED {
            tracing::error!(%workspace, "a file is given up: the server stopped each time");
            store_failure(pool, workspace, &sha).await?;
            return Ok(true);
        }
        let last = found.tries + 1 >= TRIES;
        let copies = if kind == FileKind::Picture && found.picture {
            use domain::CopySize::{Screen, Small};
            [Small, Screen]
                .map(|size| FileCopy {
                    size,
                    square: false,
                    page: None,
                })
                .to_vec()
        } else {
            Vec::new()
        };
        let wish = Wish {
            kind,
            quality,
            copies,
            // A PDF whose text cannot be read may still have pages to look at.
            words: found.words && !(last && kind == FileKind::Pdf),
            limit: LIMIT,
        };
        let made = self.make(&turn, workspace, &sha, wish).await;
        drop(turn);
        match made {
            Ok((answer, passages)) => {
                let stored = store(pool, workspace, &sha, answer, passages).await;
                if let Err(error) = &stored {
                    // A lost connection says nothing about the file; words refused for what they
                    // are would be refused again.
                    let refused = error.permanent() || !matches!(error, DbError::Sql(_));
                    if refused && last {
                        store_failure(pool, workspace, &sha).await?;
                    } else {
                        answered(pool, workspace, &sha, refused).await?;
                    }
                }
                stored?;
            }
            Err(HelperError::Broken) if !last => answered(pool, workspace, &sha, true).await?,
            Err(HelperError::Broken | HelperError::Unreadable) => {
                store_failure(pool, workspace, &sha).await?;
            }
            Err(error @ (HelperError::Io(_) | HelperError::Busy)) => {
                // Not the file's fault, so it is not held against it, but the others come first.
                tracing::warn!(%error, %workspace, "a file is not prepared");
                answered(pool, workspace, &sha, false).await?;
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Erases a content that no attachment holds, with everything made of it.
    pub(super) async fn erase(
        &self,
        pool: &PgPool,
        workspace: WorkspaceId,
        sha: &Sha,
    ) -> Result<bool, DbError> {
        let mut tx = db::begin_files(pool, workspace).await?;
        // The reference from `attachments` refuses this if a file with it was just uploaded.
        let gone = sqlx::query!("DELETE FROM file_contents WHERE sha256 = $1", &sha[..])
            .execute(&mut *tx)
            .await;
        match gone.map_err(DbError::from) {
            Ok(gone) if gone.rows_affected() == 1 => {}
            Ok(_) | Err(DbError::InvalidReference) => return Ok(false),
            Err(error) => return Err(error),
        }
        // While the row is held nobody can upload the same content into the gap. If this stops
        // here, the row stays and the next night does it again.
        remove_file(&self.file(workspace, sha))
            .await
            .map_err(DbError::Files)?;
        tx.commit().await?;
        remove_folder(&self.copies(workspace, sha)).await;
        Ok(true)
    }
}

/// Removes a file that may be gone already.
pub(super) async fn remove_file(path: &std::path::Path) -> io::Result<()> {
    match tokio::fs::remove_file(path).await {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

pub(super) fn sha(stored: &[u8]) -> Result<Sha, DbError> {
    stored
        .try_into()
        .map_err(|_| DbError::Stored("file content"))
}

fn side(pixels: Option<u32>) -> Option<i32> {
    pixels.and_then(|pixels| i32::try_from(pixels).ok())
}

/// The first of `passages` that fit in `room` bytes, and whether some did not.
fn within(mut passages: Vec<Passage>, room: usize) -> (Vec<Passage>, bool) {
    let mut taken = 0_usize;
    let fit = (passages.iter())
        .take_while(|passage| {
            taken = taken.saturating_add(passage.text.len());
            taken <= room
        })
        .count();
    let cut = fit < passages.len();
    passages.truncate(fit);
    (passages, cut)
}

async fn store(
    pool: &PgPool,
    workspace: WorkspaceId,
    sha: &Sha,
    answer: Answer,
    passages: Vec<Passage>,
) -> Result<(), DbError> {
    let mut tx = db::begin_files(pool, workspace).await?;
    let sizes = sqlx::query!(
        r#"SELECT size,
               (SELECT COALESCE(sum(pg_column_size(body)), 0) FROM file_texts)::bigint AS "texts!"
           FROM file_contents WHERE sha256 = $1"#,
        &sha[..]
    )
    .fetch_optional(&mut *tx)
    .await?;
    // Erased meanwhile.
    let Some(sizes) = sizes else {
        return Ok(());
    };
    let (passages, cut) = within(passages, text_room(sizes.size, sizes.texts));
    let words = match answer.words {
        Some(Words::All) if cut => "cut",
        Some(Words::All) => "ready",
        Some(Words::Cut) => "cut",
        Some(Words::Empty) => "empty",
        Some(Words::Unreadable) | None => "failed",
    };
    let there = sqlx::query!(
        "UPDATE file_contents SET \
             picture = CASE WHEN picture = 'waiting' THEN 'ready' ELSE picture END, \
             words = CASE WHEN words = 'waiting' THEN $2 ELSE words END, \
             width = $3, height = $4, pages = $5, located = $6 \
         WHERE sha256 = $1",
        &sha[..],
        words,
        side(answer.width),
        side(answer.height),
        side(answer.pages),
        answer.located
    )
    .execute(&mut *tx)
    .await?;
    // Erased meanwhile.
    if there.rows_affected() == 0 {
        return Ok(());
    }
    sqlx::query!("DELETE FROM file_texts WHERE sha256 = $1", &sha[..])
        .execute(&mut *tx)
        .await?;
    let (mut pages, mut parts, mut bodies) = (Vec::new(), Vec::new(), Vec::new());
    for passage in passages {
        pages.push(passage.page);
        parts.push(passage.part);
        bodies.push(passage.text);
    }
    sqlx::query!(
        "INSERT INTO file_texts (workspace_id, sha256, page, part, body) \
         SELECT $1, $2, page, part, body \
         FROM UNNEST($3::integer[], $4::integer[], $5::text[]) AS t (page, part, body)",
        workspace.as_uuid(),
        &sha[..],
        &pages,
        &parts,
        &bodies
    )
    .execute(&mut *tx)
    .await?;
    sqlx::query!(
        "INSERT INTO file_words (workspace_id, sha256, page, part, words) \
         SELECT workspace_id, sha256, page, part, \
                to_tsvector('simple', body) || to_tsvector('english', body) \
         FROM file_texts WHERE sha256 = $1",
        &sha[..]
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

/// Notes that a run came to an end without a result, and whether that was `broken` by the file.
async fn answered(
    pool: &PgPool,
    workspace: WorkspaceId,
    sha: &Sha,
    broken: bool,
) -> Result<(), DbError> {
    let mut tx = db::begin_files(pool, workspace).await?;
    sqlx::query!(
        "UPDATE file_contents SET unanswered = 0, tries = tries + $2 WHERE sha256 = $1",
        &sha[..],
        i16::from(broken)
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

/// Gives a content up: it is shown as a file to download, and never tried again.
pub(super) async fn store_failure(
    pool: &PgPool,
    workspace: WorkspaceId,
    sha: &Sha,
) -> Result<(), DbError> {
    let mut tx = db::begin_files(pool, workspace).await?;
    sqlx::query!(
        "UPDATE file_contents SET \
             picture = CASE WHEN picture = 'none' THEN picture ELSE 'failed' END, \
             words = CASE WHEN words = 'waiting' THEN 'failed' ELSE words END \
         WHERE sha256 = $1",
        &sha[..]
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}
