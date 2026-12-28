//! Sending a file to the server from where it lies, piece by piece, so a large one never fills the
//! memory and how far it is can be shown.
use std::{io, path::PathBuf, pin::Pin, sync::Arc, time::Duration};

use domain::{
    AttachmentId, DATABASE_FILE_MAX_BYTES, FILE_HEAD, FileRefusal, FileUse, file_type, is_program,
    may_store,
};
use futures_util::stream;
use protocol::{AttachTo, FileSettings};
use tokio::{
    io::{AsyncRead, AsyncReadExt},
    sync::watch,
    time::timeout,
};

use super::{Files, Job, SILENCE};
use crate::{AuthError, auth::mime_for};

/// Sends of one file when the network fails: the same id each time, so the server keeps one copy.
const TRIES: u32 = 3;
const PAUSE: Duration = Duration::from_secs(1);
const PIECE: usize = 64 * 1024;

/// Where the bytes of a file to send are.
#[derive(Debug, Clone)]
pub enum FileSource {
    Disk(PathBuf),
    /// Such as a pasted screenshot.
    Memory(Arc<[u8]>),
}

/// A file to send. Sent again under the same `id`, the server keeps it once.
#[derive(Debug, Clone)]
pub struct NewFile {
    pub id: AttachmentId,
    pub name: String,
    pub source: FileSource,
}

/// How far a file is on its way.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SoFar {
    pub bytes: u64,
    /// Its size, once it was looked at.
    pub of: Option<u64>,
}

/// A file on its way. Dropping `done` stops it.
#[derive(Debug)]
pub struct Going {
    pub sent: watch::Receiver<SoFar>,
    pub done: Job<Result<(), UploadError>>,
}

/// Why a file was not sent, to follow "Could not send it:".
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum UploadError {
    #[error("it could not be read")]
    Unreadable,
    #[error("it is empty")]
    Empty,
    #[error("programs cannot be sent")]
    Program,
    #[error("files here can be at most {} MB", .largest / (1024 * 1024))]
    TooLarge { largest: i64 },
    #[error("this workspace does not take this kind of file")]
    Kind,
    #[error("there is no room left for it")]
    NoRoom,
    #[error("you have sent a lot in the last hour, try again later")]
    TooMuch,
    #[error("you cannot add files here")]
    NotAllowed,
    #[error("the server could not be reached")]
    Unreachable,
    #[error("your session is being renewed, try again")]
    SignedOut,
    #[error("the server answered {0}")]
    Server(u16),
}

impl UploadError {
    /// `largest` is what the server said it takes.
    const fn from_server(error: &AuthError, largest: i64) -> Self {
        match error {
            AuthError::Server(400) => Self::Program,
            AuthError::Server(401) => Self::SignedOut,
            AuthError::Server(403 | 404) => Self::NotAllowed,
            AuthError::Server(413) => Self::TooLarge { largest },
            AuthError::Server(415) => Self::Kind,
            AuthError::Server(429) => Self::TooMuch,
            AuthError::Server(507) => Self::NoRoom,
            AuthError::Server(status) => Self::Server(*status),
            _ => Self::Unreachable,
        }
    }
}

type Bytes = Pin<Box<dyn AsyncRead + Send>>;

impl FileSource {
    /// The bytes from the start, and how many there are.
    async fn open(&self) -> io::Result<(Bytes, u64)> {
        Ok(match self {
            Self::Disk(path) => {
                let file = tokio::fs::File::open(path).await?;
                let about = file.metadata().await?;
                if !about.is_file() {
                    return Err(io::ErrorKind::InvalidInput.into());
                }
                (Box::pin(file), about.len())
            }
            Self::Memory(bytes) => {
                let size = bytes.len() as u64;
                (Box::pin(io::Cursor::new(Arc::clone(bytes))), size)
            }
        })
    }
}

impl NewFile {
    /// Its first bytes and how many it has.
    async fn look(&self) -> io::Result<(Vec<u8>, u64)> {
        let (bytes, size) = self.source.open().await?;
        let mut head = Vec::new();
        bytes.take(FILE_HEAD as u64).read_to_end(&mut head).await?;
        Ok((head, size))
    }

    /// Refuses at once what the server would refuse after minutes of sending. Returns its size.
    async fn check(&self, settings: Option<&FileSettings>) -> Result<u64, UploadError> {
        let (head, size) = self.look().await.map_err(|_| UploadError::Unreadable)?;
        if size == 0 {
            return Err(UploadError::Empty);
        }
        if is_program(&self.name, &head) {
            return Err(UploadError::Program);
        }
        if let Some(FileSettings { rules, largest, .. }) = settings {
            let kind = file_type(&self.name, &head, Some(mime_for(&self.name))).kind;
            let bytes = i64::try_from(size).unwrap_or(i64::MAX);
            // Only the server knows how much is used.
            let used = FileUse { space: 0, hour: 0 };
            may_store(rules, *largest, kind, bytes, used).map_err(|refusal| match refusal {
                FileRefusal::TooLarge => UploadError::TooLarge { largest: *largest },
                FileRefusal::Kind => UploadError::Kind,
                FileRefusal::Space => UploadError::NoRoom,
                FileRefusal::Hour => UploadError::TooMuch,
            })?;
        }
        Ok(size)
    }
}

impl Files {
    /// Sends `file`; `sent` counts its bytes on their way. Returns its size.
    pub(crate) async fn send(
        &self,
        to: AttachTo,
        file: &NewFile,
        sent: &watch::Sender<SoFar>,
    ) -> Result<u64, UploadError> {
        // It is never closed, so this only waits its turn.
        let _turn = self.sends.acquire().await;
        let settings = match self.settings().await {
            Ok(settings) => Some(settings),
            // A server from before it had any.
            Err(AuthError::Server(404)) => None,
            Err(error) => return Err(UploadError::from_server(&error, 0)),
        };
        let size = file.check(settings.as_ref()).await?;
        let largest = settings.map_or(DATABASE_FILE_MAX_BYTES, |settings| settings.largest);
        let mut tries = 1;
        loop {
            sent.send_replace(SoFar {
                bytes: 0,
                of: Some(size),
            });
            let Err(error) = self.send_once(to, file, size, sent).await? else {
                return Ok(size);
            };
            match error {
                // An earlier try may have landed, and only its answer was lost.
                AuthError::Server(409) if self.details(file.id).await.is_ok() => return Ok(size),
                // No answer, or the session is being renewed.
                AuthError::Http(_) | AuthError::Io(_) | AuthError::Server(401) if tries < TRIES => {
                    tries += 1;
                    tokio::time::sleep(PAUSE).await;
                }
                error => return Err(UploadError::from_server(&error, largest)),
            }
        }
    }

    async fn settings(&self) -> Result<FileSettings, AuthError> {
        let ask = async || {
            let token = self.token();
            self.auth.file_settings(&token, self.workspace).await
        };
        match ask().await {
            Err(AuthError::Server(401) | AuthError::Http(_)) => {
                tokio::time::sleep(PAUSE).await;
                ask().await
            }
            settled => settled,
        }
    }

    async fn send_once(
        &self,
        to: AttachTo,
        file: &NewFile,
        size: u64,
        sent: &watch::Sender<SoFar>,
    ) -> Result<Result<(), AuthError>, UploadError> {
        let opened = file.source.open().await;
        let (bytes, _) = opened.map_err(|_| UploadError::Unreadable)?;
        let count = sent.clone();
        let pieces = stream::try_unfold(bytes, move |mut bytes| {
            let count = count.clone();
            async move {
                let mut piece = vec![0; PIECE];
                let read = bytes.read(&mut piece).await?;
                piece.truncate(read);
                count.send_modify(|sent| sent.bytes += read as u64);
                io::Result::Ok((read > 0).then_some((piece, bytes)))
            }
        });
        let body = (reqwest::Body::wrap_stream(pieces), size);
        let token = self.token();
        let sending = self.auth.attach(&token, self.workspace, to, file, body);
        let mut moves = sent.subscribe();
        // Ends once nothing moved for so long.
        let stands_still =
            async { while let Ok(Ok(())) = timeout(SILENCE, moves.changed()).await {} };
        Ok(tokio::select! {
            done = sending => done,
            () = stands_still => Err(io::Error::from(io::ErrorKind::TimedOut).into()),
        })
    }
}
