//! Files on their way from this phone, and those that people look at on it.
use std::{
    fs::{self, File},
    io::Read as _,
    path::{Path, PathBuf},
    time::Duration,
};

use client::{Connection, UploadError};
use client::{
    FileError, FilePart, FileSource, Going, Job, NewFile, Seen, SoFar, TEXT_SHOWN_BYTES, saved_name,
};
use domain::{
    AttachmentId, CopySize, FILE_HEAD, FILE_MAX_BYTES, MessageId, disk_name, file_text, is_program,
    opens_outside,
};
use protocol::FileCopy;
use tokio::sync::mpsc;
use uuid::Uuid;

use super::{Answer, DONE, Desk, Live, Mail, SIGN_IN, done};
use crate::{
    message::{Call, Draft, FileFacts, FileWords, Screen},
    parcels::{Parcel, State, To},
    writes::{UNEXPECTED, file_message, may_upload},
};

const FILE_SENT: &str = "That file is already sent.";
pub(super) const TOO_BIG: &str = "files can be at most 100 MB";
/// How often a page is told how far a file is.
const STEP: Duration = Duration::from_millis(250);

impl Desk {
    /// `None` when the answer comes later.
    pub(super) fn of_files(&mut self, id: i64, call: Call) -> Option<Answer> {
        match call {
            Call::SendFile {
                channel,
                thread,
                name,
                path,
                reply_to,
                quiet,
            } => {
                let to = To::Chat {
                    channel,
                    thread,
                    reply_to,
                    quiet,
                };
                self.check_file(id, Parcel::new(to, name), path.into())
            }
            Call::AddFile { task, name, path } => {
                self.check_file(id, Parcel::new(To::Task { task }, name), path.into())
            }
            Call::RetryFile { id } => return Some(self.retry_file(id)),
            Call::CancelFile { id } => return Some(self.cancel_file(id)),
            Call::ShowFile {
                id: file,
                page,
                small,
                itself,
            } => self.show_file(id, file, page, small, itself),
            Call::ReadFile { id: file } => self.await_file(
                id,
                |live| live.engine.file(file, FilePart::Start),
                |seen| {
                    done(FileWords {
                        text: file_text(&seen.bytes),
                        cut: u64::try_from(seen.bytes.len()).unwrap_or(u64::MAX)
                            >= TEXT_SHOWN_BYTES,
                    })
                },
            ),
            Call::AboutFile { id: file } => self.await_file(
                id,
                |live| live.engine.file_details(file),
                |facts| done(FileFacts { pages: facts.pages }),
            ),
            Call::SaveFile {
                id: file,
                name,
                folder,
                outside,
            } => self.save_file(id, file, &name, Path::new(&folder), outside),
            _ => Err(UNEXPECTED.into()),
        }
        .err()
        .map(Err)
    }

    /// Checks a file beside this thread; `add_file` takes it from there.
    pub(super) fn check_file(&self, id: i64, parcel: Parcel, path: PathBuf) -> Result<(), String> {
        may_upload(&self.live.as_ref().ok_or(SIGN_IN)?.engine, &parcel.to)?;
        let mail = self.mail.clone();
        self.runtime.spawn_blocking(move || {
            let _ = mail.send(match look(&parcel.name, &path) {
                Ok(()) => Mail::File(id, Box::new(parcel), path),
                Err(why) => Mail::Answer(id, Err(not_added(&parcel.name, why))),
            });
        });
        Ok(())
    }

    pub(super) fn add_file(&mut self, parcel: Parcel, path: &Path) -> Answer {
        let live = self.live.as_mut().ok_or(SIGN_IN)?;
        // Another workspace may be open by now.
        may_upload(&live.engine, &parcel.to)?;
        let name = parcel.name.clone();
        live.parcels
            .add(parcel, path)
            .map_err(|_| not_added(&name, "this phone could not keep it"))?;
        Ok(DONE)
    }

    fn retry_file(&mut self, id: Uuid) -> Answer {
        let live = self.live.as_mut().ok_or(SIGN_IN)?;
        if live.parcels.retry(id) {
            Ok(DONE)
        } else {
            Err(FILE_SENT.into())
        }
    }

    fn cancel_file(&mut self, id: Uuid) -> Answer {
        let live = self.live.as_mut().ok_or(SIGN_IN)?;
        let parcel = live.parcels.take(id).ok_or(FILE_SENT)?;
        if matches!(parcel.state, State::Sending { .. })
            && let Some(sending) = live.sending.take()
        {
            sending.abort();
        }
        done(match parcel.to {
            To::Chat {
                reply_to, quiet, ..
            } => Draft {
                reply_to,
                quiet,
                ..Draft::default()
            },
            To::Task { .. } | To::Document { .. } => Draft::default(),
        })
    }

    /// Starts on the next file once there is a connection.
    pub(super) fn next_file(&mut self) {
        self.replace_old();
        let Some(live) = &mut self.live else {
            return;
        };
        let behind = {
            let model = live.engine.model();
            // A file stays among those on their way until its place has it, or its message is out.
            live.parcels.arrived(|one| match one.to {
                To::Task { .. } | To::Document { .. } => {
                    model.attachment(AttachmentId::from_uuid(one.id)).is_some()
                }
                To::Chat { .. } => model.message(MessageId::from_uuid(one.id)).is_some(),
            });
            model.waiting() > 0
        };
        if live.engine.watch().borrow().connection != Connection::Online {
            live.parcels.reconnect();
            return;
        }
        // The task, folder or channel it goes to may be among what the server has not heard of yet.
        if behind {
            return;
        }
        let Some(parcel) = live.parcels.next() else {
            return;
        };
        let (id, to, name) = (parcel.id, parcel.to.place(), parcel.name.clone());
        let file = NewFile {
            // Sent twice, the server keeps it once.
            id: AttachmentId::from_uuid(id),
            name,
            source: FileSource::Disk(live.parcels.path(id)),
        };
        let going = live.engine.send_file(to, file);
        let task = self.runtime.spawn(follow(id, going, self.mail.clone()));
        live.sending = Some(task.abort_handle());
    }

    pub(super) fn so_far(&mut self, id: Uuid, percent: u8) {
        if let Some(live) = &mut self.live {
            live.parcels.so_far(id, percent);
        }
    }

    /// The file is on the server. Into a chat goes its message, with what it replies to.
    pub(super) fn uploaded(&mut self, id: Uuid, sent: Result<(), UploadError>) {
        let Some((live, parcel)) = self.parcel(id) else {
            return;
        };
        if let Err(error) = sent {
            let network = matches!(error, UploadError::Unreachable | UploadError::SignedOut);
            return self.not_sent(id, &not_sent(&parcel.name, &error.to_string()), network);
        }
        if !matches!(parcel.to, To::Chat { .. }) {
            return self.landed(id);
        }
        let posted = file_message(&live.engine, &parcel).and_then(|ops| self.mutate(ops));
        match posted {
            Ok(()) => self.landed(id),
            Err(why) => self.not_sent(id, &why, false),
        }
    }

    fn parcel(&self, id: Uuid) -> Option<(&Live, Parcel)> {
        let live = self.live.as_ref()?;
        Some((live, live.parcels.get(id)?.clone()))
    }

    fn landed(&mut self, id: Uuid) {
        if let Some(live) = &mut self.live {
            live.parcels.land(id);
        }
    }

    /// Keeps the file for another try. Its page says why; elsewhere a notice does.
    fn not_sent(&mut self, id: Uuid, why: &str, network: bool) {
        let open = self.open_chat();
        let Some(live) = &mut self.live else {
            return;
        };
        let shown = live.parcels.get(id).is_some_and(|one| match one.to {
            To::Chat {
                channel, thread, ..
            } => open == Some((channel, thread)),
            To::Task { task } => self.screens.contains(&Screen::Task { id: task }),
            To::Document { project, .. } => {
                self.screens.contains(&Screen::Documents { id: project })
            }
        });
        live.parcels.fail(id, why.to_owned(), network);
        if !shown {
            self.notice(why);
        }
    }

    /// Where the pictures of files lie that were looked at. They go with the sign-in.
    pub(super) fn shown(&self) -> PathBuf {
        self.dir.join("shown")
    }

    fn show_file(
        &self,
        id: i64,
        file: AttachmentId,
        page: Option<u32>,
        small: bool,
        itself: bool,
    ) -> Result<(), String> {
        let size = if small {
            CopySize::Small
        } else {
            CopySize::Screen
        };
        let name = format!("{file}-{}-{}", size.pixels(), page.unwrap_or(1));
        let path = self.shown().join(name);
        if path.exists() {
            let _ = self.mail.send(Mail::Answer(id, done(path)));
            return Ok(());
        }
        let copy = FileCopy {
            size,
            square: false,
            page,
        };
        let asked = &self.live.as_ref().ok_or(SIGN_IN)?.engine;
        let asked = asked.file(file, FilePart::Copy(copy));
        let mail = self.mail.clone();
        self.runtime.spawn(async move {
            let _ = mail.send(match asked.await.unwrap_or(Err(FileError::NotHere)) {
                Err(FileError::NoPreview) if itself => Mail::Uncopied(id, file, path),
                got => Mail::Answer(id, keep(got, &path)),
            });
        });
        Ok(())
    }

    /// The server makes no smaller copies of its pictures: the picture itself will do.
    pub(super) fn show_whole(&self, id: i64, file: AttachmentId, path: PathBuf) -> Option<Answer> {
        self.await_file(
            id,
            |live| live.engine.file(file, FilePart::Whole),
            move |seen| keep(Ok(seen), &path),
        )
        .err()
        .map(Err)
    }

    /// Writes a file into `folder`, to keep there or for the app that opens its kind.
    fn save_file(
        &self,
        id: i64,
        file: AttachmentId,
        name: &str,
        folder: &Path,
        outside: bool,
    ) -> Result<(), String> {
        // The name the phone goes by is the one that is checked.
        let name = if outside {
            disk_name(name)
        } else {
            saved_name(name)
        };
        if outside && !opens_outside(&name, &[]) {
            return Err(not_opened(&FileError::Program));
        }
        fs::create_dir_all(folder).map_err(|error| not_opened(&error.into()))?;
        let path = folder.join(&name);
        let to = path.clone();
        self.await_file(
            id,
            |live| live.engine.save_file(file, to),
            move |()| {
                let refused = outside && !head(&path).is_ok_and(|head| opens_outside(&name, &head));
                if refused {
                    // What it is not opened for does not stay either.
                    let _ = fs::remove_file(&path);
                    return Err(not_opened(&FileError::Program));
                }
                done(path)
            },
        )
    }

    pub(super) fn await_file<T: Send + 'static>(
        &self,
        id: i64,
        ask: impl FnOnce(&Live) -> Job<Result<T, FileError>>,
        answer: impl FnOnce(T) -> Answer + Send + 'static,
    ) -> Result<(), String> {
        let asked = ask(self.live.as_ref().ok_or(SIGN_IN)?);
        let mail = self.mail.clone();
        self.runtime.spawn(async move {
            let got = asked.await.unwrap_or(Err(FileError::NotHere));
            let answer = got.map_err(|error| not_opened(&error)).and_then(answer);
            let _ = mail.send(Mail::Answer(id, answer));
        });
        Ok(())
    }
}

/// Writes what is to be seen to `path` and answers with it.
pub(super) fn keep(got: Result<Seen, FileError>, path: &Path) -> Answer {
    let written = got.and_then(|seen| {
        // Asked for twice at once, neither reads what the other has half written.
        let part = path.with_file_name(Uuid::now_v7().to_string());
        fs::create_dir_all(path.with_file_name(""))?;
        fs::write(&part, seen.bytes)?;
        Ok(fs::rename(&part, path)?)
    });
    written.map_err(|error| not_opened(&error))?;
    done(path)
}

/// Tells how far a file is, now and then, and at last what came of it.
async fn follow(id: Uuid, going: Going, mail: mpsc::UnboundedSender<Mail>) {
    let Going { mut sent, done } = going;
    let telling = mail.clone();
    let progress = async move {
        let mut told = 0;
        while sent.changed().await.is_ok() {
            let now = percent(*sent.borrow_and_update());
            if now != told {
                told = now;
                let _ = telling.send(Mail::SoFar(id, now));
            }
            tokio::time::sleep(STEP).await;
        }
        std::future::pending::<()>().await;
    };
    let came = tokio::select! {
        came = done => came,
        () = progress => None,
    };
    let came = came.unwrap_or(Err(UploadError::Unreachable));
    let _ = mail.send(Mail::Uploaded(id, came));
}

fn percent(so_far: SoFar) -> u8 {
    let of = so_far.of.filter(|of| *of > 0);
    let percent = of.map_or(0, |of| so_far.bytes.min(of) * 100 / of);
    u8::try_from(percent).unwrap_or(100)
}

/// The start of the file at `path`, which says what it is.
fn head(path: &Path) -> std::io::Result<Vec<u8>> {
    let mut head = Vec::with_capacity(FILE_HEAD);
    let most = u64::try_from(FILE_HEAD).unwrap_or(u64::MAX);
    File::open(path)?.take(most).read_to_end(&mut head)?;
    Ok(head)
}

/// Whether the file at `path` can be sent, or why not. The workspace may allow less.
pub(super) fn look(name: &str, path: &Path) -> Result<(), &'static str> {
    const UNREAD: &str = "it could not be read";
    let size = fs::metadata(path).map_err(|_| UNREAD)?.len();
    if i64::try_from(size).map_or(true, |size| size > FILE_MAX_BYTES) {
        return Err(TOO_BIG);
    }
    if size == 0 {
        return Err("it is empty");
    }
    if is_program(name, &head(path).map_err(|_| UNREAD)?) {
        return Err("programs cannot be sent");
    }
    Ok(())
}

pub(super) fn not_added(name: &str, why: &str) -> String {
    format!("“{name}” was not added: {why}.")
}

fn not_sent(name: &str, why: &str) -> String {
    format!("“{name}” was not sent: {why}.")
}

fn not_opened(error: &FileError) -> String {
    format!("The file did not open: {error}.")
}
