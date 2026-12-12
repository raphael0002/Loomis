//! Local SQLite copy of the rows this user may read, plus the sync cursor. It lets the app open
//! with data before the network answers. The server stays the source of truth: a cache from an
//! unknown schema is dropped and refilled by a snapshot.
use sha2::{Digest, Sha256};
use std::{path::Path, time::Duration};

use domain::{IssueId, UserId};
use protocol::{BudgetKind, Change, ProtocolError, Row, decode_row, encode_row};
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use uuid::Uuid;

/// Bump when the tables change or `Row` gains a kind this build stores. Older caches are dropped
/// and refilled, so rows an older build skipped as unknown are fetched again.
const SCHEMA_VERSION: i64 = 6;
/// Another app instance may hold the write lock briefly.
const BUSY_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum CacheError {
    #[error("local cache: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("local cache row: {0}")]
    Row(#[from] ProtocolError),
}

pub struct Cache {
    conn: Connection,
}

impl Cache {
    pub fn open(path: &Path) -> Result<Self, CacheError> {
        let conn = Connection::open(path)?;
        conn.busy_timeout(BUSY_TIMEOUT)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        let version: i64 = conn.pragma_query_value(None, "user_version", |row| row.get(0))?;
        if version != SCHEMA_VERSION {
            conn.execute_batch(
                "DROP TABLE IF EXISTS rows;
                 DROP TABLE IF EXISTS meta;
                 CREATE TABLE rows (kind TEXT NOT NULL, id BLOB NOT NULL, payload BLOB NOT NULL,
                                    PRIMARY KEY (kind, id)) WITHOUT ROWID;
                 CREATE TABLE meta (key TEXT PRIMARY KEY, value NOT NULL);",
            )?;
            conn.pragma_update(None, "user_version", SCHEMA_VERSION)?;
        }
        Ok(Self { conn })
    }

    /// Deletes the cache at `path` with its WAL files (sign-out). Close it first. A missing file
    /// is not an error.
    pub fn remove(path: &Path) -> std::io::Result<()> {
        for suffix in ["", "-wal", "-shm"] {
            let mut file = path.as_os_str().to_owned();
            file.push(suffix);
            match std::fs::remove_file(file) {
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(error),
                _ => {}
            }
        }
        Ok(())
    }

    /// Rows belong to one user: a cache last used by someone else is emptied first.
    pub(crate) fn claim(&mut self, user: UserId) -> Result<(), CacheError> {
        let owner: Option<Vec<u8>> = self
            .conn
            .query_row("SELECT value FROM meta WHERE key = 'user'", [], |row| {
                row.get(0)
            })
            .optional()?;
        if owner.as_deref() == Some(user.as_uuid().as_bytes().as_slice()) {
            return Ok(());
        }
        self.replace(&[], 0)?;
        self.conn.execute(
            "INSERT OR REPLACE INTO meta (key, value) VALUES ('user', ?1)",
            [user.as_uuid().as_bytes().as_slice()],
        )?;
        Ok(())
    }

    /// Every cached row this version understands, and the cursor they are current to.
    pub(crate) fn load(&self) -> Result<(Vec<Row>, i64), CacheError> {
        let mut statement = self.conn.prepare("SELECT payload FROM rows")?;
        let mut rows = Vec::new();
        for payload in statement.query_map([], |row| row.get::<_, Vec<u8>>(0))? {
            match decode_row(&payload?)? {
                Row::Unknown => {}
                row => rows.push(row),
            }
        }
        let cursor = self.conn.query_row(
            "SELECT coalesce(max(value), 0) FROM meta WHERE key = 'cursor'",
            [],
            |row| row.get(0),
        )?;
        Ok((rows, cursor))
    }

    /// Writes `changes` and moves the cursor forward to `up_to`, all or nothing.
    pub(crate) fn apply(&mut self, changes: &[Change], up_to: i64) -> Result<(), CacheError> {
        let tx = self.conn.transaction()?;
        for change in changes {
            upsert(&tx, &change.row)?;
        }
        tx.execute(
            "INSERT INTO meta (key, value) VALUES ('cursor', ?1)
             ON CONFLICT (key) DO UPDATE SET value = max(value, excluded.value)",
            [up_to],
        )?;
        Ok(tx.commit()?)
    }

    /// Replaces everything with a snapshot taken at `up_to`.
    pub(crate) fn replace(&mut self, rows: &[Row], up_to: i64) -> Result<(), CacheError> {
        let tx = self.conn.transaction()?;
        tx.execute("DELETE FROM rows", [])?;
        for row in rows {
            upsert(&tx, row)?;
        }
        tx.execute(
            "INSERT INTO meta (key, value) VALUES ('cursor', ?1)
             ON CONFLICT (key) DO UPDATE SET value = excluded.value",
            [up_to],
        )?;
        Ok(tx.commit()?)
    }
}

fn upsert(tx: &Transaction<'_>, row: &Row) -> Result<(), CacheError> {
    if let Row::Purged(purged) = row {
        return forget(tx, purged.issue);
    }
    let Some((kind, id)) = key(row) else {
        return Ok(());
    };
    tx.prepare_cached("INSERT OR REPLACE INTO rows (kind, id, payload) VALUES (?1, ?2, ?3)")?
        .execute(params![kind, id.as_bytes().as_slice(), encode_row(row)?])?;
    Ok(())
}

/// Drops a purged issue and the stored rows about it.
fn forget(tx: &Transaction<'_>, issue: IssueId) -> Result<(), CacheError> {
    tx.execute(
        "DELETE FROM rows WHERE kind = 'issue' AND id = ?1",
        [issue.as_uuid().as_bytes().as_slice()],
    )?;
    let mut about = Vec::new();
    let mut stored = tx.prepare(
        "SELECT kind, id, payload FROM rows WHERE kind IN ('notification', 'attachment', 'time_entry', 'git_link')",
    )?;
    let mut rows = stored.query([])?;
    while let Some(row) = rows.next()? {
        let payload: Vec<u8> = row.get(2)?;
        let on_issue = match decode_row(&payload)? {
            Row::Notification(notification) => notification.issue == issue,
            Row::Attachment(attachment) => attachment.issue == issue,
            Row::TimeEntry(entry) => entry.issue == issue,
            Row::GitLink(link) => link.issue == issue,
            _ => false,
        };
        if on_issue {
            about.push((row.get::<_, String>(0)?, row.get::<_, Vec<u8>>(1)?));
        }
    }
    drop(rows);
    drop(stored);
    for (kind, id) in about {
        tx.execute(
            "DELETE FROM rows WHERE kind = ?1 AND id = ?2",
            params![kind, id],
        )?;
    }
    Ok(())
}

fn key(row: &Row) -> Option<(&'static str, Uuid)> {
    match row {
        Row::Project(project) => Some(("project", project.id.as_uuid())),
        Row::State(state) => Some(("state", state.id.as_uuid())),
        Row::Issue(issue) => Some(("issue", issue.id.as_uuid())),
        Row::Member(member) => Some(("member", member.user.as_uuid())),
        Row::View(view) => Some(("view", view.id.as_uuid())),
        Row::ProjectMember(member) => {
            let pair = Sha256::new()
                .chain_update(member.project.as_uuid().as_bytes())
                .chain_update(member.user.as_uuid().as_bytes())
                .finalize();
            let mut id = [0; 16];
            id.copy_from_slice(&pair[..16]);
            Some(("project_member", Uuid::from_bytes(id)))
        }
        // Threads load when an issue is opened, never from the cache.
        Row::Comment(_) | Row::Reaction(_) | Row::Purged(_) | Row::Unknown => None,
        Row::Notification(notification) => Some(("notification", notification.id.as_uuid())),
        Row::Label(label) => Some(("label", label.id.as_uuid())),
        Row::Milestone(milestone) => Some(("milestone", milestone.id.as_uuid())),
        Row::Attachment(attachment) => Some(("attachment", attachment.id.as_uuid())),
        Row::TimeEntry(entry) => Some(("time_entry", entry.id.as_uuid())),
        Row::Repo(repo) => Some(("repo", repo.id.as_uuid())),
        Row::GitLink(link) => Some(("git_link", link.id.as_uuid())),
        Row::Rate(rate) => Some(("rate", rate.id.as_uuid())),
        Row::Budget(budget) => Some(match budget.kind {
            BudgetKind::Hours => ("budget_hours", budget.project.as_uuid()),
            BudgetKind::Money | BudgetKind::Unknown => ("budget_money", budget.project.as_uuid()),
        }),
        Row::ProjectCost(cost) => Some(("project_cost", cost.project.as_uuid())),
        // One per workspace, and each workspace has its own cache.
        Row::Currency(_) => Some(("currency", Uuid::nil())),
    }
}

#[cfg(test)]
mod tests;
