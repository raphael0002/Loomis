//! Files on this device: sending one from where it lies on the disk, and keeping up to 200 MB of
//! what was looked at, so nothing is fetched twice and what was seen shows without a connection.
//! What is kept is shown only after the server said that this person may still have it, unless it
//! cannot be asked. It goes at sign-out with the rest.
use std::{
    fs, io,
    path::{Path, PathBuf},
    pin::Pin,
    sync::{Arc, Mutex, PoisonError},
    task::{Context, Poll},
    time::{Duration, SystemTime},
};

use domain::{
    AttachmentId, FILE_HEAD, PictureId, WorkspaceId, disk_name, is_program, opens_outside,
};
use protocol::{FileCopy, FileDetails};
use reqwest::{
    Response, StatusCode, Url,
    header::{CONTENT_TYPE, ETAG, HeaderMap, HeaderValue, IF_NONE_MATCH, RANGE, RETRY_AFTER},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    sync::{Semaphore, SemaphorePermit, oneshot, watch},
    task::AbortHandle,
    time::timeout,
};
use uuid::Uuid;

use crate::{Auth, AuthError, Connection, Status, now_ms};

mod sending;

pub use sending::{FileSource, Going, NewFile, SoFar, UploadError};

/// How much the apps keep of what was looked at, in bytes.
const SEEN_MAX_BYTES: u64 = 200 * 1024 * 1024;
/// Larger originals are fetched again each time.
const KEPT_MAX_BYTES: usize = 50 * 1024 * 1024;
/// How much of a text is shown, in bytes.
pub const TEXT_SHOWN_BYTES: u64 = 1024 * 1024;
/// How often a file is asked for that is still being prepared, or while a new token is on its way.
const TRIES: u32 = 20;
const LONGEST_PAUSE: u64 = 5;
/// Room for the largest file on a slow line; a line that says nothing is given up sooner.
pub(crate) const FILE_TIMEOUT: Duration = Duration::from_hours(1);
const SILENCE: Duration = Duration::from_secs(90);
/// How many files are fetched to look at, and sent, at the same time.
const FETCHES: usize = 6;
const SENDS: usize = 3;
/// The folder of what is kept, beside the cache it belongs to.
const SEEN: &str = "seen";
/// In it, the files that other programs have open.
const OPENED: &str = "opened";
/// In it, the pictures of people and workspaces.
const PICTURES: &str = "pictures";

/// Which part of a file to show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FilePart {
    /// The picture made smaller, or a page of a PDF.
    Copy(FileCopy),
    /// The first [`TEXT_SHOWN_BYTES`].
    Start,
    Whole,
}

impl FilePart {
    fn key(self) -> String {
        match self {
            Self::Copy(copy) => {
                let page = copy
                    .page
                    .map_or_else(String::new, |page| format!("-{page}"));
                let shape = if copy.square { "-square" } else { "" };
                format!("{}{shape}{page}", copy.size.pixels())
            }
            Self::Start => "start".to_owned(),
            Self::Whole => "whole".to_owned(),
        }
    }
}

/// A part of a file, as the server sent it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seen {
    pub mime: String,
    pub bytes: Vec<u8>,
    /// Names this very content; empty when the server gave it no name.
    tag: String,
}

#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum FileError {
    #[error("there is no preview of this file")]
    NoPreview,
    #[error("the server is still preparing it")]
    NotReady,
    #[error("it is not on this device yet, and the server could not be reached")]
    NotHere,
    #[error("it was deleted, or you may no longer see it")]
    Gone,
    #[error("Loomis does not open programs or web pages")]
    Program,
    #[error("it could not be written: {0}")]
    Disk(#[from] io::Error),
    #[error(transparent)]
    Server(#[from] AuthError),
}

/// Work on the engine's thread. Dropping it stops the work.
#[derive(Debug)]
pub struct Job<T> {
    done: oneshot::Receiver<T>,
    stop: AbortHandle,
}

impl<T> Future for Job<T> {
    /// `None` when the engine stopped first.
    type Output = Option<T>;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        Pin::new(&mut self.done).poll(cx).map(Result::ok)
    }
}

impl<T> Drop for Job<T> {
    fn drop(&mut self) {
        self.stop.abort();
    }
}

/// The folder where one account's seen files are kept; none when its cache is only in memory.
#[derive(Debug, Clone, Default)]
pub(crate) struct Shelf {
    dir: Option<PathBuf>,
}

impl Shelf {
    /// Beside `cache`. What other programs were given in an earlier run is cleared away, and what
    /// a sign-out had to leave because another program held it.
    pub(crate) fn beside(cache: Option<&Path>) -> Self {
        let dir = cache.map(|cache| cache.with_extension(SEEN));
        if let Some((cache, dir)) = cache.zip(dir.as_ref()) {
            // One that is still open elsewhere goes the next time.
            let _ = clear(&dir.join(OPENED));
            for folder in shelves(cache.parent().unwrap_or(cache)) {
                let whose = folder.with_extension(cache.extension().unwrap_or_default());
                if folder != *dir && !whose.exists() {
                    let _ = clear(&folder);
                }
            }
        }
        Self { dir }
    }

    fn place(&self, id: AttachmentId, key: &str) -> Option<PathBuf> {
        Some(self.dir.as_ref()?.join(format!("{id}.{key}")))
    }

    /// A file that is kept, marked as used just now.
    fn take(&self, id: AttachmentId, key: &str) -> Option<Seen> {
        let place = self.place(id, key)?;
        let kept = fs::read(&place).ok()?;
        let mut parts = kept.splitn(3, |&b| b == b'\n');
        let tag = String::from_utf8(parts.next()?.to_vec()).ok()?;
        let mime = String::from_utf8(parts.next()?.to_vec()).ok()?;
        let bytes = parts.next()?.to_vec();
        if let Ok(file) = fs::File::options().write(true).open(&place) {
            // Without it, the file only looks older than it is.
            let _ = file.set_modified(SystemTime::now());
        }
        Some(Seen { mime, bytes, tag })
    }

    /// Keeps `seen`, and lets go of what was not looked at for longest.
    fn keep(&self, id: AttachmentId, key: &str, seen: &Seen) -> io::Result<()> {
        let Some((dir, place)) = self.dir.as_ref().zip(self.place(id, key)) else {
            return Ok(());
        };
        if seen.bytes.len() > KEPT_MAX_BYTES {
            return Ok(());
        }
        fs::create_dir_all(dir)?;
        let part = Unfinished(dir.join(format!("{}.part", Uuid::now_v7())));
        let head = format!("{}\n{}\n", seen.tag, seen.mime);
        fs::write(&part.0, [head.as_bytes(), &seen.bytes].concat())?;
        fs::rename(&part.0, place)?;
        tidy(dir.parent().unwrap_or(dir), SEEN_MAX_BYTES);
        Ok(())
    }

    /// Lets go of everything of one file.
    pub(crate) fn erase(&self, id: AttachmentId) {
        let Some(dir) = &self.dir else { return };
        // What cannot be erased now, being open, goes with the next start or sign-out.
        let _ = clear(&dir.join(OPENED).join(id.to_string()));
        let start = format!("{id}.");
        for file in fs::read_dir(dir).into_iter().flatten().flatten() {
            if file.file_name().to_string_lossy().starts_with(&start) {
                let _ = fs::remove_file(file.path());
            }
        }
    }
}

/// Erases `folder` and all in it. What another program holds stays, and the rest goes all the same.
fn clear(folder: &Path) -> io::Result<()> {
    let mut left = Ok(());
    for entry in fs::read_dir(folder)? {
        let gone = entry.and_then(|entry| {
            if entry.file_type()?.is_dir() {
                clear(&entry.path())
            } else {
                fs::remove_file(entry.path())
            }
        });
        left = left.and(gone);
    }
    left.and_then(|()| fs::remove_dir(folder))
}

/// Every folder of seen files in `dir`: one for each workspace this person opened here.
fn shelves(dir: &Path) -> impl Iterator<Item = PathBuf> {
    let found = fs::read_dir(dir).into_iter().flatten().flatten();
    found
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ending| ending == SEEN) && path.is_dir())
}

/// Erases what was not looked at for longest until all shelves in `dir` hold less than `most`.
// ponytail: reads the folders on each new file, some thousand names at most; keep a running sum
// if that ever shows.
fn tidy(dir: &Path, most: u64) {
    let mut kept: Vec<(SystemTime, u64, PathBuf)> = shelves(dir)
        .filter_map(|folder| fs::read_dir(folder).ok())
        .flatten()
        .flatten()
        .filter_map(|file| {
            let about = file.metadata().ok().filter(fs::Metadata::is_file)?;
            Some((about.modified().ok()?, about.len(), file.path()))
        })
        .collect();
    let mut sum: u64 = kept.iter().map(|(_, size, _)| size).sum();
    if sum <= most {
        return;
    }
    kept.sort();
    // A little more than needed, so the next file does not start this again.
    let enough = most / 10 * 9;
    for (_, size, path) in kept {
        if sum <= enough {
            break;
        }
        // One that is being read stays; the next one goes in its place.
        if fs::remove_file(path).is_ok() {
            sum -= size;
        }
    }
}

/// Erases every seen file beside `cache`, whichever workspace it was seen in.
pub(crate) fn forget_seen(cache: &Path) -> io::Result<()> {
    let mut left = Ok(());
    for folder in shelves(cache.parent().unwrap_or(cache)) {
        left = left.and(clear(&folder));
    }
    left
}

/// What calls outside the sync socket need, on the engine's runtime.
#[derive(Clone)]
pub(crate) struct Files {
    pub(crate) auth: Arc<Auth>,
    pub(crate) workspace: WorkspaceId,
    /// The newest access token.
    pub(crate) token: Arc<Mutex<String>>,
    pub(crate) runtime: tokio::runtime::Handle,
    status: watch::Receiver<Status>,
    books: Shelf,
    fetches: Arc<Semaphore>,
    sends: Arc<Semaphore>,
}

/// What came of one request.
enum Answer {
    Sent(Response),
    /// What is kept is still right, or all there is.
    Kept,
}

impl Files {
    pub(crate) fn new(
        auth: Auth,
        workspace: WorkspaceId,
        token: String,
        runtime: tokio::runtime::Handle,
        (status, books): (watch::Receiver<Status>, Shelf),
    ) -> Self {
        Self {
            auth: Arc::new(auth),
            workspace,
            token: Arc::new(Mutex::new(token)),
            runtime,
            status,
            books,
            fetches: Arc::new(Semaphore::new(FETCHES)),
            sends: Arc::new(Semaphore::new(SENDS)),
        }
    }

    /// Read anew for each request: it may have been renewed since the last one.
    pub(crate) fn token(&self) -> String {
        let token = self.token.lock().unwrap_or_else(PoisonError::into_inner);
        token.clone()
    }

    /// Whether asking the server makes sense at all.
    fn online(&self) -> bool {
        let connection = self.status.borrow().connection;
        matches!(connection, Connection::Online | Connection::Connecting)
    }

    pub(crate) fn job<T: Send + 'static, F: Future<Output = T> + Send + 'static>(
        &self,
        work: impl FnOnce(Self) -> F,
    ) -> Job<T> {
        let (tell, done) = oneshot::channel();
        let work = work(self.clone());
        let task = self.runtime.spawn(async move {
            // An error means that nobody waits any more.
            let _ = tell.send(work.await);
        });
        Job {
            done,
            stop: task.abort_handle(),
        }
    }

    pub(crate) async fn part(&self, id: AttachmentId, part: FilePart) -> Result<Seen, FileError> {
        let url = match part {
            FilePart::Copy(copy) => self.url(id, "copy", Some(copy))?,
            FilePart::Start | FilePart::Whole => self.url(id, "file", None)?,
        };
        let start = part == FilePart::Start;
        self.kept_or_sent(id, &part.key(), url, start).await
    }

    pub(crate) async fn details(&self, id: AttachmentId) -> Result<FileDetails, FileError> {
        let url = self.url(id, "details", None)?;
        let seen = self.kept_or_sent(id, "about", url, false).await?;
        serde_json::from_slice(&seen.bytes).map_err(|error| FileError::Disk(error.into()))
    }

    fn url(&self, id: AttachmentId, what: &str, copy: Option<FileCopy>) -> Result<Url, AuthError> {
        let mut url = self.auth.url(&format!("attachments/{id}/{what}"))?;
        url.query_pairs_mut()
            .append_pair("workspace", &self.workspace.to_string());
        if let Some(copy) = copy {
            let size = match copy.size {
                domain::CopySize::Small => "small",
                domain::CopySize::Screen => "screen",
                domain::CopySize::Large => "large",
            };
            url.query_pairs_mut().append_pair("size", size);
            if copy.square {
                url.query_pairs_mut().append_pair("square", "true");
            }
            if let Some(page) = copy.page {
                url.query_pairs_mut().append_pair("page", &page.to_string());
            }
        }
        Ok(url)
    }

    async fn kept_or_sent(
        &self,
        id: AttachmentId,
        key: &str,
        url: Url,
        start: bool,
    ) -> Result<Seen, FileError> {
        // It is never closed, so this only waits its turn.
        let mut turn = self.fetches.acquire().await.ok();
        let kept = {
            let (books, key) = (self.books.clone(), key.to_owned());
            blocking(move || Ok(books.take(id, &key))).await?
        };
        let mut headers = HeaderMap::new();
        let tag = kept.as_ref().map(|kept| kept.tag.as_str());
        let tag = tag.filter(|tag| !tag.is_empty());
        if let Some(Ok(tag)) = tag.map(HeaderValue::from_str) {
            headers.insert(IF_NONE_MATCH, tag);
        }
        if start && let Ok(range) = format!("bytes=0-{}", TEXT_SHOWN_BYTES - 1).parse() {
            headers.insert(RANGE, range);
        }
        let answer = self.ask(id, url, headers, (kept.is_some(), &mut turn));
        let Answer::Sent(mut response) = answer.await? else {
            return kept.ok_or(FileError::NotHere);
        };
        let text = |name| {
            let value = response.headers().get(name)?.to_str().ok()?;
            Some(value.to_owned())
        };
        let mime = text(CONTENT_TYPE).unwrap_or_default();
        let tag = text(ETAG).unwrap_or_default();
        let mut bytes = Vec::new();
        // The start of an empty file is out of its range.
        if response.status() != StatusCode::RANGE_NOT_SATISFIABLE {
            loop {
                match timeout(SILENCE, response.chunk()).await {
                    Ok(Ok(Some(piece))) => bytes.extend_from_slice(&piece),
                    Ok(Ok(None)) => break,
                    // It broke off.
                    Ok(Err(_)) | Err(_) => return kept.ok_or(FileError::NotHere),
                }
            }
        }
        let seen = Seen { mime, bytes, tag };
        let (books, key) = (self.books.clone(), key.to_owned());
        blocking(move || {
            // A full disk keeps nothing from being shown.
            let _ = books.keep(id, &key, &seen);
            Ok(seen)
        })
        .await
    }

    /// Asks until the server has the file ready. `kept` says that an old one could be shown, and
    /// `turn` is lent to others while the server prepares this one.
    async fn ask<'a>(
        &'a self,
        id: AttachmentId,
        url: Url,
        headers: HeaderMap,
        (kept, turn): (bool, &mut Option<SemaphorePermit<'a>>),
    ) -> Result<Answer, FileError> {
        let mut busy = false;
        for _ in 0..TRIES {
            if !self.online() {
                return Ok(Answer::Kept);
            }
            let request = self.auth.http.get(url.clone()).headers(headers.clone());
            let request = request.bearer_auth(self.token()).timeout(FILE_TIMEOUT);
            let Ok(Ok(response)) = timeout(SILENCE, request.send()).await else {
                return Ok(Answer::Kept);
            };
            busy = response.status() == StatusCode::SERVICE_UNAVAILABLE;
            let pause = match response.status() {
                StatusCode::NOT_MODIFIED => return Ok(Answer::Kept),
                status if status.is_success() || status == StatusCode::RANGE_NOT_SATISFIABLE => {
                    return Ok(Answer::Sent(response));
                }
                // The session is being renewed.
                StatusCode::UNAUTHORIZED => 1,
                StatusCode::SERVICE_UNAVAILABLE => {
                    let after = response.headers().get(RETRY_AFTER);
                    let after = after.and_then(|after| after.to_str().ok()?.parse().ok());
                    after.unwrap_or(1).clamp(1, LONGEST_PAUSE)
                }
                StatusCode::FORBIDDEN | StatusCode::NOT_FOUND | StatusCode::GONE => {
                    let books = self.books.clone();
                    blocking(move || {
                        books.erase(id);
                        Ok(())
                    })
                    .await?;
                    return Err(FileError::Gone);
                }
                StatusCode::UNSUPPORTED_MEDIA_TYPE => return Err(FileError::NoPreview),
                _ if kept => return Ok(Answer::Kept),
                status => return Err(AuthError::Server(status.as_u16()).into()),
            };
            let had = turn.take().is_some();
            tokio::time::sleep(Duration::from_secs(pause)).await;
            if had {
                *turn = self.fetches.acquire().await.ok();
            }
        }
        if busy && kept {
            return Ok(Answer::Kept);
        }
        Err(FileError::NotReady)
    }

    /// Writes the file to `to`. It appears there only once it is whole. The system is told that
    /// it came from elsewhere, as a browser does.
    pub(crate) async fn save(&self, id: AttachmentId, to: &Path) -> Result<(), FileError> {
        let folder = to.parent().ok_or(io::ErrorKind::InvalidInput);
        let folder = folder.map_err(io::Error::from)?;
        let part = Unfinished(folder.join(format!(".loomis-{}.part", Uuid::now_v7())));
        let mut file = tokio::fs::File::create(&part.0).await?;
        let url = self.url(id, "file", None)?;
        let ask = (false, &mut None);
        if let Answer::Sent(mut response) = self.ask(id, url, HeaderMap::new(), ask).await? {
            loop {
                let piece = timeout(SILENCE, response.chunk()).await;
                match piece.map_err(|_| io::Error::from(io::ErrorKind::TimedOut))? {
                    Ok(Some(piece)) => file.write_all(&piece).await?,
                    Ok(None) => break,
                    Err(error) => return Err(AuthError::from(error).into()),
                }
            }
        } else {
            let (books, key) = (self.books.clone(), FilePart::Whole.key());
            let kept = blocking(move || Ok(books.take(id, &key))).await?;
            let kept = kept.ok_or(FileError::NotHere)?;
            file.write_all(&kept.bytes).await?;
        }
        file.flush().await?;
        file.sync_all().await?;
        drop(file);
        came_from_elsewhere(&part.0).await;
        tokio::fs::rename(&part.0, to).await?;
        Ok(())
    }

    /// The picture of someone or of a workspace. It never changes, so what is kept is not asked
    /// for again.
    pub(crate) async fn picture(&self, id: PictureId) -> Result<Vec<u8>, AuthError> {
        let kept = (self.books.dir.as_ref()).map(|dir| dir.join(PICTURES).join(id.to_string()));
        if let Some(place) = &kept
            && let Ok(bytes) = tokio::fs::read(place).await
        {
            return Ok(bytes);
        }
        let bytes = self.auth.picture(&self.token(), id).await?;
        if let Some(place) = kept {
            let written = blocking({
                let bytes = bytes.clone();
                move || {
                    fs::create_dir_all(place.parent().unwrap_or(&place))?;
                    let part = Unfinished(place.with_extension("part"));
                    fs::write(&part.0, bytes)?;
                    fs::rename(&part.0, &place)
                }
            });
            // Then it is fetched again the next time.
            let _ = written.await;
        }
        Ok(bytes)
    }

    /// Where that picture lies on this device.
    pub(crate) async fn picture_file(&self, id: PictureId) -> Result<PathBuf, AuthError> {
        self.picture(id).await?;
        let kept = (self.books.dir.as_ref()).map(|dir| dir.join(PICTURES).join(id.to_string()));
        let here = kept.filter(|place| place.is_file());
        here.ok_or_else(|| AuthError::Io(io::ErrorKind::NotFound.into()))
    }

    /// The file under its own name in a folder of Loomis, for another program to open. Never one
    /// that could do anything by itself. It can only be read: the folder is cleared, so work saved
    /// there would be lost, and like this the program asks for another place.
    pub(crate) async fn for_program(
        &self,
        id: AttachmentId,
        name: &str,
    ) -> Result<PathBuf, FileError> {
        let name = disk_name(name);
        if !opens_outside(&name, &[]) {
            return Err(FileError::Program);
        }
        let kept = self.books.dir.as_ref().ok_or(FileError::NotHere)?;
        let folder = kept.join(OPENED).join(id.to_string());
        let earlier = folder.clone();
        blocking(move || {
            // The program may still hold an earlier one; the new one has a folder of its own.
            let _ = clear(&earlier);
            Ok(())
        })
        .await?;
        let folder = folder.join(Uuid::now_v7().simple().to_string());
        tokio::fs::create_dir_all(&folder).await?;
        let place = folder.join(&name);
        self.save(id, &place).await?;
        let mut head = Vec::new();
        let file = tokio::fs::File::open(&place).await?;
        file.take(FILE_HEAD as u64).read_to_end(&mut head).await?;
        if !opens_outside(&name, &head) {
            tokio::fs::remove_dir_all(&folder).await?;
            return Err(FileError::Program);
        }
        let mut rights = tokio::fs::metadata(&place).await?.permissions();
        rights.set_readonly(true);
        tokio::fs::set_permissions(&place, rights).await?;
        Ok(place)
    }
}

/// What a file is called when a person keeps it on their device. What would be a program there
/// gets an ending that opens as text.
pub fn saved_name(name: &str) -> String {
    let name = disk_name(name);
    if is_program(&name, &[]) {
        format!("{name}.txt")
    } else {
        name
    }
}

/// A file being written, taken away again unless it was finished and moved.
struct Unfinished(PathBuf);

impl Drop for Unfinished {
    fn drop(&mut self) {
        // It is gone already once it was moved.
        let _ = fs::remove_file(&self.0);
    }
}

/// Windows then asks before a program opens it, and Word opens it protected. A Mac checks a
/// program in it before it runs.
async fn came_from_elsewhere(path: &Path) {
    if cfg!(windows) {
        let mut stream = path.as_os_str().to_owned();
        stream.push(":Zone.Identifier");
        // Not every disk has room for the mark.
        let _ = tokio::fs::write(stream, "[ZoneTransfer]\r\nZoneId=3\r\n").await;
    } else if cfg!(target_os = "macos") {
        // As a browser marks it: downloaded, not looked at yet, when (in seconds) and by whom.
        let mark = format!("0081;{:x};Loomis;", now_ms() / 1_000);
        let mut tool = std::process::Command::new("/usr/bin/xattr");
        tool.args(["-w", "com.apple.quarantine", &mark]).arg(path);
        // Not every disk has room for the mark.
        let _ = blocking(move || tool.status()).await;
    }
}

/// Runs what waits for the disk beside the engine's one thread.
async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> io::Result<T> + Send + 'static,
) -> Result<T, FileError> {
    let done = tokio::task::spawn_blocking(work).await;
    Ok(done.map_err(io::Error::other)??)
}

#[cfg(test)]
mod tests;
