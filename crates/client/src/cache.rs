//! Local SQLite copy of the rows this user may read, plus the sync cursor. It lets the app open
//! with data before the network answers. The server stays the source of truth: a cache from an
//! unknown schema is dropped and refilled by a snapshot.
use sha2::{Digest, Sha256};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use domain::{ChannelId, IssueId, MessageId, PlanItem, UserId};
use protocol::{
    BudgetKind, Change, Mutation, ProtocolError, Row, decode_mutation, decode_row, encode_mutation,
    encode_row,
};
use rusqlite::{Connection, ErrorCode, OpenFlags, OptionalExtension, Transaction, params};
use uuid::Uuid;

use crate::{
    StoreError,
    device::{Changed, Device, Draft, Used},
    emoji::Tone,
    seal::{Seal, Unreadable},
};

/// Bump when the tables change or `Row` gains a kind or field this build stores. Older caches are
/// dropped and refilled, so what an older build skipped as unknown is fetched again.
const SCHEMA_VERSION: i64 = 20;
/// Another app instance may hold the write lock briefly.
const BUSY_TIMEOUT: Duration = Duration::from_secs(5);
/// Stands for the channel itself where a draft names its thread.
const NO_THREAD: [u8; 16] = [0; 16];
/// What the key of a sealed cache is tried on.
const KNOWN: &[u8] = b"loomis";

#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum CacheError {
    #[error("local cache: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("local cache row: {0}")]
    Row(#[from] ProtocolError),
    #[error("local cache file: {0}")]
    File(#[from] std::io::Error),
    #[error("local cache: {0}")]
    Sealed(#[from] Unreadable),
    /// The place of the key did not answer.
    #[error(transparent)]
    Key(#[from] StoreError),
}

pub struct Cache {
    conn: Connection,
    seal: Option<Seal>,
}

impl Cache {
    pub fn open(path: &Path) -> Result<Self, CacheError> {
        let conn = Connection::open(path)?;
        conn.busy_timeout(BUSY_TIMEOUT)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        // What is deleted is overwritten with zeros, so its words do not stay in the file.
        conn.pragma_update(None, "secure_delete", "ON")?;
        let version: i64 = conn.pragma_query_value(None, "user_version", |row| row.get(0))?;
        if version != SCHEMA_VERSION {
            conn.execute_batch(
                "DROP TABLE IF EXISTS rows;
                 CREATE TABLE rows (kind TEXT NOT NULL, id BLOB NOT NULL, payload BLOB NOT NULL,
                                    PRIMARY KEY (kind, id)) WITHOUT ROWID;
                 CREATE TABLE IF NOT EXISTS meta (key TEXT PRIMARY KEY, value NOT NULL);
                 DELETE FROM meta WHERE key NOT IN ('user', 'sealed');",
            )?;
            conn.pragma_update(None, "user_version", SCHEMA_VERSION)?;
        }
        // Kept, like the owner, when the rows are dropped: rows can be fetched again, writes made
        // offline and what this person began to write cannot.
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS outbox (seq INTEGER PRIMARY KEY, id BLOB NOT NULL UNIQUE,
                                                payload BLOB NOT NULL);
             CREATE TABLE IF NOT EXISTS drafts (channel BLOB NOT NULL, thread BLOB NOT NULL,
                 text TEXT NOT NULL, reply_to BLOB, quiet INTEGER NOT NULL,
                 PRIMARY KEY (channel, thread)) WITHOUT ROWID;
             CREATE TABLE IF NOT EXISTS emoji_used (glyph TEXT PRIMARY KEY, uses INTEGER NOT NULL,
                 last_ms INTEGER NOT NULL) WITHOUT ROWID;
             CREATE TABLE IF NOT EXISTS emoji_tone (one INTEGER PRIMARY KEY CHECK (one = 1),
                 tone INTEGER NOT NULL);",
        )?;
        Ok(Self { conn, seal: None })
    }

    /// Has only `seal` read what this person wrote, reads and is told. What lies there open, from an
    /// older Loomis, is sealed now; what another key sealed is lost, and the rows are fetched again.
    pub fn sealed(mut self, seal: Seal) -> Result<Self, CacheError> {
        let check: Option<Vec<u8>> = self
            .conn
            .query_row("SELECT value FROM meta WHERE key = 'sealed'", [], |row| {
                row.get(0)
            })
            .optional()?;
        let ours = check.map(|check| seal.open(check).is_ok_and(|plain| plain == KNOWN));
        if ours == Some(true) {
            self.seal = Some(seal);
            return Ok(self);
        }
        let tx = self.conn.transaction()?;
        tx.execute_batch("DELETE FROM rows; DELETE FROM meta WHERE key = 'cursor';")?;
        if ours.is_some() {
            // Writes that nobody can read any more are told about when they are looked for.
            tx.execute_batch("DELETE FROM drafts;")?;
        } else {
            seal_column(&tx, &seal, "outbox", "seq", "payload")?;
            seal_column(&tx, &seal, "drafts", "hex(channel) || hex(thread)", "text")?;
        }
        tx.execute(
            "INSERT OR REPLACE INTO meta (key, value) VALUES ('sealed', ?1)",
            [seal.close(KNOWN.to_vec())?],
        )?;
        tx.commit()?;
        // Neither the file nor its log keeps the words as they were.
        self.conn.execute_batch("VACUUM;")?;
        self.conn
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))?;
        self.seal = Some(seal);
        Ok(self)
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

    /// A session the server ended: only the writes it never got stay at `path`, for the same
    /// person's next sign-in; with none waiting, or none readable, the cache goes. Fails while the
    /// cache is open.
    pub fn keep_unsent(path: &Path) -> Result<(), CacheError> {
        if !path.exists() {
            return Ok(());
        }
        match Self::trim(path) {
            Ok(true) => Ok(()),
            Ok(false) => Ok(Self::remove(path)?),
            Err(CacheError::Sqlite(rusqlite::Error::SqliteFailure(error, _)))
                if matches!(
                    error.code,
                    ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase
                ) =>
            {
                Ok(Self::remove(path)?)
            }
            Err(error) => Err(error),
        }
    }

    /// Leaves only the outbox and its owner; false when nothing waits in it.
    fn trim(path: &Path) -> Result<bool, CacheError> {
        let cache = Self::open(path)?;
        cache.conn.busy_timeout(Duration::ZERO)?;
        // Only the last connection may leave WAL mode, which also deletes the WAL files.
        cache.conn.pragma_update(None, "journal_mode", "DELETE")?;
        let unsent: bool =
            cache
                .conn
                .query_row("SELECT EXISTS (SELECT 1 FROM outbox)", [], |row| row.get(0))?;
        if unsent {
            // The new file has nothing of what an older Loomis deleted without overwriting it.
            cache.conn.execute_batch(
                "DELETE FROM rows; DELETE FROM drafts; DELETE FROM emoji_used;
                 DELETE FROM emoji_tone; DELETE FROM meta WHERE key NOT IN ('user', 'sealed');
                 VACUUM;",
            )?;
        }
        Ok(unsent)
    }

    /// Whose cache lies at `path`; `None` when that is not a cache or nobody's yet.
    pub(crate) fn owner(path: &Path) -> Option<UserId> {
        let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE).ok()?;
        let owner: Vec<u8> = conn
            .query_row("SELECT value FROM meta WHERE key = 'user'", [], |row| {
                row.get(0)
            })
            .ok()?;
        Some(UserId::from_uuid(Uuid::from_slice(&owner).ok()?))
    }

    /// Where it lies; `None` in memory.
    pub(crate) fn path(&self) -> Option<PathBuf> {
        let path = self.conn.path().filter(|path| !path.is_empty())?;
        Some(PathBuf::from(path))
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
        self.conn.execute_batch(
            "DELETE FROM outbox; DELETE FROM drafts; DELETE FROM emoji_used;
             DELETE FROM emoji_tone;",
        )?;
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
            match decode_row(&open(self.seal.as_ref(), payload?)?)? {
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
    pub(crate) fn apply<'a>(
        &mut self,
        changes: impl IntoIterator<Item = &'a Change>,
        up_to: i64,
    ) -> Result<(), CacheError> {
        let (seal, tx) = (self.seal.as_ref(), self.conn.transaction()?);
        for change in changes {
            upsert(&tx, seal, &change.row)?;
        }
        tx.execute(
            "INSERT INTO meta (key, value) VALUES ('cursor', ?1)
             ON CONFLICT (key) DO UPDATE SET value = max(value, excluded.value)",
            [up_to],
        )?;
        Ok(tx.commit()?)
    }

    /// Keeps `mutation` until the server answers it; keeping it twice keeps its first place.
    pub(crate) fn queue(&mut self, mutation: &Mutation) -> Result<(), CacheError> {
        enqueue(&self.conn, self.seal.as_ref(), mutation)
    }

    /// Makes the outbox hold exactly `waiting`, in that order.
    pub(crate) fn requeue<'a>(
        &mut self,
        waiting: impl Iterator<Item = &'a Mutation>,
    ) -> Result<(), CacheError> {
        let (seal, tx) = (self.seal.as_ref(), self.conn.transaction()?);
        tx.execute("DELETE FROM outbox", [])?;
        for mutation in waiting {
            enqueue(&tx, seal, mutation)?;
        }
        Ok(tx.commit()?)
    }

    /// Forgets an answered write.
    pub(crate) fn unqueue(&mut self, mutation: Uuid) -> Result<(), CacheError> {
        self.conn
            .prepare_cached("DELETE FROM outbox WHERE id = ?1")?
            .execute([mutation.as_bytes().as_slice()])?;
        Ok(())
    }

    /// Writes still waiting for an answer, oldest first, and whether any were lost: one this
    /// build cannot read is dropped, as the server would refuse it anyway.
    pub(crate) fn queued(&mut self) -> Result<(Vec<Mutation>, bool), CacheError> {
        let mut queued = Vec::new();
        let mut unreadable = Vec::new();
        {
            let mut statement = self
                .conn
                .prepare("SELECT seq, payload FROM outbox ORDER BY seq")?;
            let mut rows = statement.query([])?;
            while let Some(row) = rows.next()? {
                let payload = open(self.seal.as_ref(), row.get(1)?);
                match payload.map(|payload| decode_mutation(&payload)) {
                    Ok(Ok(mutation)) => queued.push(mutation),
                    _ => unreadable.push(row.get::<_, i64>(0)?),
                }
            }
        }
        let lost = !unreadable.is_empty();
        for seq in unreadable {
            // One that stays is only reported again; the readable writes must not go with it.
            let _ = self
                .conn
                .execute("DELETE FROM outbox WHERE seq = ?1", [seq]);
        }
        Ok((queued, lost))
    }

    /// What this person began to write here, and their emoji.
    pub(crate) fn device(&self) -> Result<Device, CacheError> {
        let mut device = Device::default();
        let mut drafts = self
            .conn
            .prepare("SELECT channel, thread, text, reply_to, quiet FROM drafts")?;
        let mut rows = drafts.query([])?;
        while let Some(row) = rows.next()? {
            let message = |id| MessageId::from_uuid(Uuid::from_bytes(id));
            let channel = ChannelId::from_uuid(Uuid::from_bytes(row.get(0)?));
            let thread = Some(row.get(1)?).filter(|id| *id != NO_THREAD);
            // Text where an older Loomis wrote it, bytes since.
            let text = row.get_ref(2)?.as_bytes().map_err(rusqlite::Error::from)?;
            // One that cannot be read is a draft less, not no start.
            let Ok(text) = open(self.seal.as_ref(), text.to_vec()) else {
                continue;
            };
            let draft = Draft {
                text: String::from_utf8_lossy(&text).into_owned(),
                reply_to: row.get::<_, Option<_>>(3)?.map(message),
                quiet: row.get(4)?,
            };
            device.load_draft((channel, thread.map(message)), draft);
        }
        let mut emoji = self
            .conn
            .prepare("SELECT glyph, uses, last_ms FROM emoji_used")?;
        let mut rows = emoji.query([])?;
        while let Some(row) = rows.next()? {
            let (uses, last_ms) = (row.get(1)?, row.get(2)?);
            device.load_used(&row.get::<_, String>(0)?, Used { uses, last_ms });
        }
        let tone = self
            .conn
            .query_row("SELECT tone FROM emoji_tone", [], |row| row.get(0))
            .optional()?;
        device.load_tone(Tone::from_number(tone.unwrap_or(0)));
        Ok(device)
    }

    /// Writes what changed on this device, all or nothing.
    pub(crate) fn keep_device(&mut self, changes: &[Changed]) -> Result<(), CacheError> {
        let (seal, tx) = (self.seal.as_ref(), self.conn.transaction()?);
        for change in changes {
            keep_change(&tx, seal, change)?;
        }
        Ok(tx.commit()?)
    }

    /// Replaces everything with a snapshot taken at `up_to`.
    pub(crate) fn replace(&mut self, rows: &[Row], up_to: i64) -> Result<(), CacheError> {
        let (seal, tx) = (self.seal.as_ref(), self.conn.transaction()?);
        tx.execute("DELETE FROM rows", [])?;
        for row in rows {
            upsert(&tx, seal, row)?;
        }
        tx.execute(
            "INSERT INTO meta (key, value) VALUES ('cursor', ?1)
             ON CONFLICT (key) DO UPDATE SET value = excluded.value",
            [up_to],
        )?;
        Ok(tx.commit()?)
    }
}

/// Seals `column` of every row of `table`, which `key` tells apart.
fn seal_column(
    tx: &Transaction<'_>,
    seal: &Seal,
    table: &'static str,
    key: &'static str,
    column: &'static str,
) -> Result<(), CacheError> {
    let mut stored = tx.prepare(&format!("SELECT {key}, {column} FROM {table}"))?;
    let mut rows = stored.query([])?;
    let mut sealed = Vec::new();
    while let Some(row) = rows.next()? {
        let key: rusqlite::types::Value = row.get(0)?;
        let plain = row.get_ref(1)?.as_bytes().map_err(rusqlite::Error::from)?;
        sealed.push((key, seal.close(plain.to_vec())?));
    }
    for (at, sealed) in sealed {
        tx.execute(
            &format!("UPDATE {table} SET {column} = ?2 WHERE {key} = ?1"),
            params![at, sealed],
        )?;
    }
    Ok(())
}

/// What is written to the file for `plain`.
fn close(seal: Option<&Seal>, plain: Vec<u8>) -> Result<Vec<u8>, Unreadable> {
    match seal {
        Some(seal) => seal.close(plain),
        None => Ok(plain),
    }
}

fn open(seal: Option<&Seal>, kept: Vec<u8>) -> Result<Vec<u8>, Unreadable> {
    match seal {
        Some(seal) => seal.open(kept),
        None => Ok(kept),
    }
}

fn keep_change(
    tx: &Transaction<'_>,
    seal: Option<&Seal>,
    change: &Changed,
) -> Result<(), CacheError> {
    match change {
        Changed::Draft((channel, thread), draft) => {
            let channel = channel.as_uuid().into_bytes();
            let thread = thread.map_or(NO_THREAD, |id| id.as_uuid().into_bytes());
            match draft {
                Some(draft) => tx.execute(
                    "INSERT OR REPLACE INTO drafts (channel, thread, text, reply_to, quiet)
                     VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![
                        channel,
                        thread,
                        close(seal, draft.text.clone().into_bytes())?,
                        draft.reply_to.map(|id| id.as_uuid().into_bytes()),
                        draft.quiet
                    ],
                )?,
                None => tx.execute(
                    "DELETE FROM drafts WHERE channel = ?1 AND thread = ?2",
                    params![channel, thread],
                )?,
            }
        }
        Changed::Used(glyph, used) => tx.execute(
            "INSERT OR REPLACE INTO emoji_used (glyph, uses, last_ms) VALUES (?1, ?2, ?3)",
            params![glyph, used.uses, used.last_ms],
        )?,
        Changed::Tone(tone) => tx.execute(
            "INSERT OR REPLACE INTO emoji_tone (one, tone) VALUES (1, ?1)",
            [tone.number()],
        )?,
    };
    Ok(())
}

fn upsert(tx: &Transaction<'_>, seal: Option<&Seal>, row: &Row) -> Result<(), CacheError> {
    if let Row::Purged(purged) = row {
        return forget(tx, seal, purged.issue);
    }
    if let Row::Comment(comment) = row
        && comment.archived
    {
        // Its mention goes with it.
        return drop_rows(
            tx,
            seal,
            "'notification'",
            |row| matches!(row, Row::Notification(n) if n.comment == Some(comment.id)),
        );
    }
    let purged = match row {
        Row::FilePurged(file) => Some(("attachment", file.id.as_uuid())),
        Row::FolderPurged(folder) => Some(("folder", folder.id.as_uuid())),
        _ => None,
    };
    if let Some((kind, id)) = purged {
        tx.prepare_cached("DELETE FROM rows WHERE kind = ?1 AND id = ?2")?
            .execute((kind, id.as_bytes().as_slice()))?;
        return Ok(());
    }
    let Some((kind, id)) = key(row) else {
        return Ok(());
    };
    if let Row::ChannelRead(read) = row
        && !read.back
    {
        // As the model has it: reading goes back only when someone marked a message unread.
        let kept: Option<Vec<u8>> = tx
            .prepare_cached("SELECT payload FROM rows WHERE kind = ?1 AND id = ?2")?
            .query_row(params![kind, id.as_bytes().as_slice()], |row| row.get(0))
            .optional()?;
        if let Some(Ok(Ok(Row::ChannelRead(kept)))) =
            kept.map(|kept| open(seal, kept).map(|kept| decode_row(&kept)))
            && kept.up_to > read.up_to
        {
            return Ok(());
        }
    }
    tx.prepare_cached("INSERT OR REPLACE INTO rows (kind, id, payload) VALUES (?1, ?2, ?3)")?
        .execute(params![
            kind,
            id.as_bytes().as_slice(),
            close(seal, encode_row(row)?)?
        ])?;
    Ok(())
}

/// Drops a purged issue and the stored rows about it.
fn forget(tx: &Transaction<'_>, seal: Option<&Seal>, issue: IssueId) -> Result<(), CacheError> {
    tx.execute(
        "DELETE FROM rows WHERE kind = 'issue' AND id = ?1",
        [issue.as_uuid().as_bytes().as_slice()],
    )?;
    let kinds = "'notification', 'attachment', 'time_entry', 'git_link'";
    drop_rows(tx, seal, kinds, |row| match row {
        Row::Notification(notification) => notification.issue == issue,
        Row::Attachment(attachment) => attachment.issue == Some(issue),
        Row::TimeEntry(entry) => entry.issue == issue,
        Row::GitLink(link) => link.issue == issue,
        _ => false,
    })
}

/// Drops the stored rows of `kinds`, an SQL list, that `gone` picks.
fn drop_rows(
    tx: &Transaction<'_>,
    seal: Option<&Seal>,
    kinds: &'static str,
    gone: impl Fn(&Row) -> bool,
) -> Result<(), CacheError> {
    let mut about = Vec::new();
    let mut stored = tx.prepare_cached(&format!(
        "SELECT kind, id, payload FROM rows WHERE kind IN ({kinds})"
    ))?;
    let mut rows = stored.query([])?;
    while let Some(row) = rows.next()? {
        let payload = open(seal, row.get(2)?)?;
        if gone(&decode_row(&payload)?) {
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
        Row::Role(role) => Some(("role", role.id.as_uuid())),
        Row::Invitation(row) => Some(("invitation", row.id.as_uuid())),
        Row::View(view) => Some(("view", view.id.as_uuid())),
        Row::ProjectMember(member) => {
            let id = pair(member.project.as_uuid(), member.user.as_uuid());
            Some(("project_member", id))
        }
        // Threads load when an issue is opened, never from the cache.
        Row::Comment(_)
        | Row::Reaction(_)
        | Row::Purged(_)
        | Row::FilePurged(_)
        | Row::FolderPurged(_)
        | Row::Unknown => None,
        Row::Notification(notification) => Some(("notification", notification.id.as_uuid())),
        Row::Label(label) => Some(("label", label.id.as_uuid())),
        Row::Milestone(milestone) => Some(("milestone", milestone.id.as_uuid())),
        Row::Cycle(cycle) => Some(("cycle", cycle.id.as_uuid())),
        Row::Attachment(attachment) => Some(("attachment", attachment.id.as_uuid())),
        Row::Folder(folder) => Some(("folder", folder.id.as_uuid())),
        Row::TimeEntry(entry) => Some(("time_entry", entry.id.as_uuid())),
        Row::Repo(repo) => Some(("repo", repo.id.as_uuid())),
        Row::GitLink(link) => Some(("git_link", link.id.as_uuid())),
        Row::Rate(rate) => Some(("rate", rate.id.as_uuid())),
        Row::Budget(budget) => Some(match budget.kind {
            BudgetKind::Hours => ("budget_hours", budget.project.as_uuid()),
            BudgetKind::Money | BudgetKind::Unknown => ("budget_money", budget.project.as_uuid()),
        }),
        Row::ProjectCost(cost) => Some(("project_cost", cost.project.as_uuid())),
        Row::Expense(expense) => Some(("expense", expense.id.as_uuid())),
        Row::Subscription(paid) => Some(("subscription", paid.id.as_uuid())),
        Row::Billing(billing) => Some(("billing", billing.project.as_uuid())),
        Row::ProjectProfit(profit) => Some(("project_profit", profit.project.as_uuid())),
        Row::Template(template) => Some(("template", template.id.as_uuid())),
        Row::Webhook(hook) => Some(("webhook", hook.id.as_uuid())),
        Row::Dependency(edge) => {
            let id = pair(edge.blocker.as_uuid(), edge.blocked.as_uuid());
            Some(("dependency", id))
        }
        Row::MilestoneLink(row) => {
            let mut pair = Sha256::new();
            for end in [row.link.before, row.link.after] {
                if let PlanItem::Milestone(id) = end {
                    pair.update(id.as_uuid().as_bytes());
                }
            }
            for end in [row.link.before, row.link.after] {
                if let PlanItem::Issue(id) = end {
                    pair.update(id.as_uuid().as_bytes());
                }
            }
            let mut id = [0; 16];
            id.copy_from_slice(&pair.finalize()[..16]);
            Some(("milestone_link", Uuid::from_bytes(id)))
        }
        Row::Recurring(repeat) => Some(("recurring", repeat.id.as_uuid())),
        Row::WeekApproval(week) => {
            let pair = Sha256::new()
                .chain_update(week.user.as_uuid().as_bytes())
                .chain_update(week.week_start.days().to_be_bytes())
                .finalize();
            let mut id = [0; 16];
            id.copy_from_slice(&pair[..16]);
            Some(("week_approval", Uuid::from_bytes(id)))
        }
        Row::Channel(channel) => Some(("channel", channel.id.as_uuid())),
        Row::ChannelMember(row) => {
            let id = pair(row.channel.as_uuid(), row.user.as_uuid());
            Some(("channel_member", id))
        }
        Row::ChannelRead(row) => {
            let id = pair(row.channel.as_uuid(), row.user.as_uuid());
            Some(("channel_read", id))
        }
        Row::ChannelNotify(row) => Some(("channel_notify", row.channel.as_uuid())),
        Row::Message(message) => Some(("message", message.id.as_uuid())),
        Row::SavedMessage(saved) => Some(("saved_message", saved.message.as_uuid())),
        Row::ChatNotice(notice) => Some(("chat_notice", notice.id.as_uuid())),
        Row::WeekNotice(notice) => Some(("week_notice", notice.id.as_uuid())),
        Row::RenewalNotice(notice) => Some(("renewal_notice", notice.id.as_uuid())),
        Row::TimeOut(row) => Some(("time_out", row.user.as_uuid())),
        Row::ChannelBan(row) => {
            let id = pair(row.channel.as_uuid(), row.user.as_uuid());
            Some(("channel_ban", id))
        }
        Row::WorkspaceBan(row) => Some(("workspace_ban", row.user.as_uuid())),
        Row::RingsFrom(row) => Some(("rings_from", row.user.as_uuid())),
        Row::ScheduledMessage(row) => Some(("scheduled_message", row.id.as_uuid())),
        Row::Reminder(row) => Some(("reminder", row.message.as_uuid())),
        Row::ChannelLayout(row) => Some(("channel_layout", row.user.as_uuid())),
        // One per workspace, and each workspace has its own cache.
        Row::Currency(_) => Some(("currency", Uuid::nil())),
        Row::TimeZone(_) => Some(("time_zone", Uuid::nil())),
        Row::Calendar(_) => Some(("calendar", Uuid::nil())),
        Row::Workspace(_) => Some(("workspace", Uuid::nil())),
    }
}

/// One id for a row that has two.
fn pair(first: Uuid, second: Uuid) -> Uuid {
    let hash = Sha256::new()
        .chain_update(first.as_bytes())
        .chain_update(second.as_bytes())
        .finalize();
    let mut id = [0; 16];
    id.copy_from_slice(&hash[..16]);
    Uuid::from_bytes(id)
}

fn enqueue(conn: &Connection, seal: Option<&Seal>, mutation: &Mutation) -> Result<(), CacheError> {
    conn.prepare_cached("INSERT OR IGNORE INTO outbox (id, payload) VALUES (?1, ?2)")?
        .execute(params![
            mutation.id.as_bytes().as_slice(),
            close(seal, encode_mutation(mutation)?)?
        ])?;
    Ok(())
}

#[cfg(test)]
mod tests;
