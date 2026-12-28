//! The folder that holds what is in files, `LOOMIS_FILES_DIR` (ADR 0013):
//!
//! - `loomis-files.id`: a mark, the same as in the database;
//! - `files/<workspace>/<2 letters>/<sha-256>`: each content once per workspace;
//! - `copies/<workspace>/<2 letters>/<sha-256>/`: smaller copies, which can be made again;
//! - `incoming/`: what is still arriving.
//!
//! No name on this disk comes from a person.
use std::{
    collections::HashSet,
    io,
    path::{Path, PathBuf},
    process::Stdio,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant, SystemTime},
};

use axum::body::Bytes;
use domain::{DATABASE_FILE_MAX_BYTES, FILE_HEAD, FILE_MAX_BYTES, WorkspaceId, disk_has_room};
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use tokio::{
    fs::File,
    io::{AsyncReadExt, AsyncWriteExt},
};
use uuid::Uuid;

use super::helper::Helper;
use crate::db::DbError;

const MARK: &str = "loomis-files.id";
/// How long the free space of the disk is believed.
const ROOM_KNOWN: Duration = Duration::from_secs(5);
/// How much of a file is read at once.
pub(super) const PIECE: usize = 256 * 1024;

/// The SHA-256 of a content.
pub(crate) type Sha = [u8; 32];

/// Where this server keeps the contents of files.
#[derive(Clone)]
pub struct FileStore {
    /// `None` keeps them in the database.
    pub(super) folder: Option<Arc<Folder>>,
}

#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum StoreError {
    #[error("files folder: {0}")]
    Disk(#[from] io::Error),
    #[error(transparent)]
    Db(#[from] DbError),
    #[error(
        "this database keeps files in a folder with the mark {0}, but LOOMIS_FILES_DIR is not set: \
         set it to that folder, or every file would be missing"
    )]
    NoFolder(Uuid),
    #[error(
        "{} is not the folder with this database's files: the database expects the mark {expected}, \
         the folder has {}. Is the right volume mounted? See docs/HOSTING.md", dir.display(),
        found.map_or_else(|| "none".to_owned(), |mark| mark.to_string())
    )]
    OtherFolder {
        dir: PathBuf,
        expected: Uuid,
        found: Option<Uuid>,
    },
    #[error(
        "{} holds the files of another database (mark {found}): give this one an empty folder, or \
         connect to that database. See docs/HOSTING.md", dir.display()
    )]
    OtherDatabase { dir: PathBuf, found: Uuid },
}

impl From<sqlx::Error> for StoreError {
    fn from(error: sqlx::Error) -> Self {
        Self::Db(error.into())
    }
}

/// How much of the disk is free, in bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Room {
    pub(super) free: u64,
    pub(super) total: u64,
}

pub(super) struct Folder {
    root: PathBuf,
    pub(super) helper: Helper,
    /// What was free last, and until when that is believed; `None` where it cannot be known.
    pub(super) room: Mutex<Option<(Instant, Option<Room>)>>,
    /// Files that are not whole in the database, found since the server started. They stay there.
    damaged: Mutex<HashSet<Uuid>>,
}

impl FileStore {
    /// Every file stays in the database.
    pub const fn database() -> Self {
        Self { folder: None }
    }

    /// The store in `dir`, or in the database without one. Refuses a folder that is not the one
    /// this database's files are in. `helper` is this server's program, which opens pictures and
    /// documents in a process of its own.
    pub async fn open(
        pool: &PgPool,
        dir: Option<PathBuf>,
        helper: PathBuf,
    ) -> Result<Self, StoreError> {
        let mut tx = pool.begin().await?;
        // Two servers that start at once must not each make a mark.
        sqlx::query!("LOCK TABLE file_store IN SHARE ROW EXCLUSIVE MODE")
            .execute(&mut *tx)
            .await?;
        let expected = sqlx::query_scalar!("SELECT mark FROM file_store")
            .fetch_optional(&mut *tx)
            .await?;
        let Some(dir) = dir else {
            return expected.map_or(Ok(Self::database()), |mark| Err(StoreError::NoFolder(mark)));
        };
        let found = read_mark(&dir).await?;
        match (expected, found) {
            (Some(expected), found) if found != Some(expected) => {
                return Err(StoreError::OtherFolder {
                    dir,
                    expected,
                    found,
                });
            }
            (None, Some(found)) if !is_empty(&dir.join("files")).await? => {
                return Err(StoreError::OtherDatabase { dir, found });
            }
            _ => {}
        }
        for part in ["files", "copies", "incoming"] {
            tokio::fs::create_dir_all(dir.join(part)).await?;
        }
        if expected.is_none() {
            // The folder first: a stop in between leaves a mark on an empty folder, which the next
            // start takes.
            let mark = found.unwrap_or_else(Uuid::now_v7);
            write_mark(&dir, mark).await?;
            sqlx::query!("INSERT INTO file_store (mark) VALUES ($1)", mark)
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        Ok(Self {
            folder: Some(Arc::new(Folder {
                root: dir,
                helper: Helper::new(helper),
                room: Mutex::new(None),
                damaged: Mutex::default(),
            })),
        })
    }

    /// The largest file this server takes, whatever a workspace allows.
    pub(crate) const fn largest(&self) -> i64 {
        match self.folder {
            Some(_) => FILE_MAX_BYTES,
            None => DATABASE_FILE_MAX_BYTES,
        }
    }

    /// Whether `size` more bytes may be stored.
    pub(super) async fn has_room(&self, size: i64) -> bool {
        match &self.folder {
            Some(folder) => folder.has_room(size).await,
            None => true,
        }
    }

    /// Begins to take a file.
    pub(super) async fn receive(&self) -> io::Result<Incoming> {
        match &self.folder {
            None => Ok(Incoming::new(To::Memory(Vec::new()))),
            Some(folder) => folder.receive().await,
        }
    }
}

/// How long a copy that could not be made is not tried again.
const REFUSED_FOR: Duration = Duration::from_hours(24);

impl Folder {
    pub(super) fn damaged(&self) -> MutexGuard<'_, HashSet<Uuid>> {
        self.damaged.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) async fn receive(self: &Arc<Self>) -> io::Result<Incoming> {
        let part = self.temporary();
        let mut file = File::create_new(&part.0).await?;
        // It would hold as much as arrives at once, for every upload.
        file.set_max_buf_size(PIECE);
        Ok(Incoming::new(To::Disk {
            file,
            part,
            hash: Box::new(Sha256::new()),
            folder: Arc::clone(self),
        }))
    }

    pub(super) fn file(&self, workspace: WorkspaceId, sha: &Sha) -> PathBuf {
        self.place("files", workspace, sha)
    }

    /// The folder of a content's copies.
    pub(super) fn copies(&self, workspace: WorkspaceId, sha: &Sha) -> PathBuf {
        self.place("copies", workspace, sha)
    }

    fn place(&self, part: &str, workspace: WorkspaceId, sha: &Sha) -> PathBuf {
        let name = hex(sha);
        let mut path = self.of(part, workspace);
        path.push(&name[..2]);
        path.push(name);
        path
    }

    /// Says since when the database has not known a file, by its own age.
    pub(super) fn unknown(&self, workspace: WorkspaceId, sha: &Sha) -> PathBuf {
        self.place("unknown", workspace, sha)
    }

    /// Everything of one workspace in `files`, `copies` or `unknown`.
    pub(super) fn of(&self, part: &str, workspace: WorkspaceId) -> PathBuf {
        self.root.join(part).join(workspace.to_string())
    }

    pub(super) fn incoming(&self) -> PathBuf {
        self.root.join("incoming")
    }

    /// A new name for something that is still being made.
    pub(super) fn temporary(&self) -> Part {
        Part(self.incoming().join(Uuid::now_v7().to_string()))
    }

    /// Whether `size` more bytes leave enough of the disk free. Yes where nobody can say.
    pub(super) async fn has_room(&self, size: i64) -> bool {
        let known = (self.room.lock().unwrap_or_else(PoisonError::into_inner))
            .filter(|(until, _)| Instant::now() < *until);
        let room = if let Some((_, room)) = known {
            room
        } else {
            let room = measure(&self.root).await;
            *self.room.lock().unwrap_or_else(PoisonError::into_inner) =
                Some((Instant::now() + ROOM_KNOWN, room));
            room
        };
        let size = u64::try_from(size).unwrap_or(0);
        room.is_none_or(|room| disk_has_room(room.free, room.total, size))
    }
}

/// Asks `df`, as neither Rust nor a library here can: only where there is one, so not on Windows,
/// where no server runs but a developer's.
async fn measure(root: &Path) -> Option<Room> {
    let df = tokio::process::Command::new("df")
        .args(["-P", "-k"])
        .arg(root)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .output();
    let answer = tokio::time::timeout(Duration::from_secs(5), df).await;
    let space = answer
        .ok()
        .and_then(Result::ok)
        .and_then(|answer| free_space(&String::from_utf8_lossy(&answer.stdout)));
    if space.is_none() {
        tracing::debug!("the free space of the files folder is not known");
    }
    space
}

/// Reads `df -P -k`: size, used and free in kilobytes stand before the percentage, whatever spaces
/// the names around them have.
pub(super) fn free_space(answer: &str) -> Option<Room> {
    let words: Vec<&str> = answer.lines().nth(1)?.split_whitespace().collect();
    let percent = words.iter().position(|word| word.ends_with('%'))?;
    let kilobytes = |back: usize| -> Option<u64> {
        let word = words.get(percent.checked_sub(back)?)?;
        word.parse::<u64>().ok()?.checked_mul(1024)
    };
    Some(Room {
        free: kilobytes(1)?,
        total: kilobytes(3)?,
    })
}

/// Something in `incoming`, removed unless it was put in its place.
#[derive(Debug)]
pub(super) struct Part(pub(super) PathBuf);

impl Drop for Part {
    fn drop(&mut self) {
        // Gone already when it was put in its place; what stays is swept away later.
        if std::fs::remove_file(&self.0).is_err() {
            std::fs::remove_dir_all(&self.0).ok();
        }
    }
}

/// A file as it arrives, held in memory only for the database.
pub(super) struct Incoming {
    pub(super) size: i64,
    head: Vec<u8>,
    to: To,
}

enum To {
    Memory(Vec<u8>),
    Disk {
        file: File,
        part: Part,
        hash: Box<Sha256>,
        folder: Arc<Folder>,
    },
}

impl Incoming {
    const fn new(to: To) -> Self {
        Self {
            size: 0,
            head: Vec::new(),
            to,
        }
    }

    pub(super) async fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        let more = FILE_HEAD.saturating_sub(self.head.len()).min(bytes.len());
        self.head.extend_from_slice(&bytes[..more]);
        self.size = self
            .size
            .saturating_add(i64::try_from(bytes.len()).unwrap_or(i64::MAX));
        match &mut self.to {
            To::Memory(all) => all.extend_from_slice(bytes),
            To::Disk { file, hash, .. } => {
                hash.update(bytes);
                file.write_all(bytes).await?;
            }
        }
        Ok(())
    }

    /// Ends it: what is on disk stays there even if the power goes now.
    pub(super) async fn finish(self) -> io::Result<Received> {
        let held = match self.to {
            To::Memory(all) => Held::Memory(Bytes::from(all)),
            To::Disk {
                mut file,
                part,
                hash,
                folder,
            } => {
                file.flush().await?;
                file.sync_all().await?;
                Held::Disk(Arrived {
                    sha: hash.finalize().into(),
                    part,
                    folder,
                })
            }
        };
        Ok(Received {
            size: self.size,
            head: self.head,
            held,
        })
    }
}

/// A file that arrived whole and is not yet anyone's.
pub(crate) struct Received {
    pub(crate) size: i64,
    /// Its first bytes, at most `FILE_HEAD`.
    pub(crate) head: Vec<u8>,
    pub(crate) held: Held,
}

pub(crate) enum Held {
    Memory(Bytes),
    Disk(Arrived),
}

pub(crate) struct Arrived {
    pub(crate) sha: Sha,
    pub(super) part: Part,
    folder: Arc<Folder>,
}

impl Arrived {
    /// Puts the content in its place in one step, if it is not there already. Call this while the
    /// transaction holds the content's row: whoever erases it waits for that row.
    pub(crate) async fn settle(&self, workspace: WorkspaceId, size: i64) -> io::Result<()> {
        let place = self.folder.file(workspace, &self.sha);
        let there = tokio::fs::metadata(&place).await;
        if there.is_ok_and(|there| i64::try_from(there.len()) == Ok(size)) {
            return Ok(());
        }
        move_to(&self.part.0, &place).await
    }
}

/// Renames within the store, and makes sure the new name outlives a power cut.
pub(super) async fn move_to(from: &Path, to: &Path) -> io::Result<()> {
    let parent = to.parent().unwrap_or(to);
    tokio::fs::create_dir_all(parent).await?;
    tokio::fs::rename(from, to).await?;
    #[cfg(unix)]
    File::open(parent).await?.sync_all().await?;
    Ok(())
}

/// The SHA-256 of a file, read again from the disk.
pub(super) async fn hash_of(path: &Path) -> io::Result<Sha> {
    let mut file = File::open(path).await?;
    let (mut hash, mut piece) = (Sha256::new(), vec![0; PIECE]);
    loop {
        match file.read(&mut piece).await? {
            0 => return Ok(hash.finalize().into()),
            read => hash.update(&piece[..read]),
        }
    }
}

pub(super) fn hex(sha: &Sha) -> String {
    use std::fmt::Write;
    sha.iter().fold(String::with_capacity(64), |mut name, b| {
        // Writing to a string cannot fail.
        write!(name, "{b:02x}").ok();
        name
    })
}

/// The reverse of [`hex`], for names found on the disk.
pub(super) fn unhex(name: &str) -> Option<Sha> {
    let mut sha = [0; 32];
    if name.len() != 64 || !name.is_ascii() {
        return None;
    }
    for (at, byte) in sha.iter_mut().enumerate() {
        *byte = u8::from_str_radix(name.get(at * 2..at * 2 + 2)?, 16).ok()?;
    }
    (hex(&sha) == name).then_some(sha)
}

async fn read_mark(dir: &Path) -> Result<Option<Uuid>, StoreError> {
    match tokio::fs::read_to_string(dir.join(MARK)).await {
        // One that cannot be read is no mark of ours, and must not be written over.
        Ok(text) => Uuid::try_parse(text.trim())
            .map(Some)
            .map_err(|_| io::Error::other(format!("{MARK} does not hold a mark")).into()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

async fn write_mark(dir: &Path, mark: Uuid) -> io::Result<()> {
    let new = Part(dir.join("incoming").join(MARK));
    let mut file = File::create(&new.0).await?;
    file.write_all(mark.to_string().as_bytes()).await?;
    file.sync_all().await?;
    drop(file);
    move_to(&new.0, &dir.join(MARK)).await
}

async fn is_empty(dir: &Path) -> io::Result<bool> {
    match tokio::fs::read_dir(dir).await {
        Ok(mut entries) => Ok(entries.next_entry().await?.is_none()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(true),
        Err(error) => Err(error),
    }
}

/// Whether a copy could not be made within the last day. It may have been the server's fault, so
/// it is tried again after that.
pub(super) async fn is_refused(path: &Path) -> bool {
    (tokio::fs::metadata(path).await).is_ok_and(|mark| age(&mark) < REFUSED_FOR)
}

/// How long ago something was last written.
pub(super) fn age(file: &std::fs::Metadata) -> Duration {
    (file.modified().ok())
        .and_then(|at| SystemTime::now().duration_since(at).ok())
        .unwrap_or_default()
}

/// Remembers something about a content, such as that a copy cannot be made: an empty file at
/// `path`, whose age counts.
pub(super) async fn mark(path: &Path) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    tokio::fs::write(path, []).await
}

/// Removes a folder that can be made again.
pub(super) async fn remove_folder(dir: &Path) {
    match tokio::fs::remove_dir_all(dir).await {
        Err(error) if error.kind() != io::ErrorKind::NotFound => {
            tracing::warn!(%error, "could not remove copies of files");
        }
        _ => {}
    }
}
