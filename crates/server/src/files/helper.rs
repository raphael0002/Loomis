//! The process that opens people's pictures and documents. It is this same program, started with
//! `file-helper` for one file, with little time, little memory, low priority and none of the
//! server's settings: a hostile file can stop only it.
use std::{io, path::PathBuf, process::Stdio, time::Duration};

use domain::{FileKind, Quality};
use protocol::FileCopy;
use serde::{Deserialize, Serialize};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    process::Command,
    sync::{Notify, Semaphore},
};

/// The argument that makes this program the helper.
pub(super) const ARGUMENT: &str = "file-helper";
/// How long one file may take. Reading the text of a long document stops by itself before that.
pub(super) const LIMIT: Duration = Duration::from_secs(60);
/// How long a copy may take that somebody waits for: others wait for the same helper.
pub(super) const COPY_LIMIT: Duration = Duration::from_secs(15);
/// How long someone waits for their turn before they are told to ask again.
const TURN: Duration = Duration::from_secs(20);
/// Most address space, in kilobytes: room for the largest picture allowed and its copies.
#[cfg(target_os = "linux")]
const MEMORY_KB: u32 = 512 * 1024;
/// Largest answer; pictures and texts are files.
const ANSWER_MAX: u64 = 64 * 1024;

/// What the helper is asked, as JSON on its standard input.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct Job {
    pub(super) file: PathBuf,
    /// An empty folder for the results.
    pub(super) out: PathBuf,
    pub(super) kind: FileKind,
    pub(super) quality: Quality,
    /// Each is written to `out` under [`copy_name`].
    pub(super) copies: Vec<FileCopy>,
    /// Whether to read its words into [`WORDS`].
    pub(super) words: bool,
}

/// What it answers, as JSON on its standard output.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub(super) struct Answer {
    pub(super) width: Option<u32>,
    pub(super) height: Option<u32>,
    pub(super) pages: Option<u32>,
    pub(super) located: bool,
    pub(super) words: Option<Words>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum Words {
    All,
    /// There was more than is kept.
    Cut,
    Empty,
    Unreadable,
}

/// The file with the words: a JSON list of [`Passage`].
pub(super) const WORDS: &str = "words.json";

/// Text of one page, or a part of a long one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Passage {
    /// From 1; a sheet or a slide where there are no pages.
    pub(super) page: i32,
    pub(super) part: i32,
    pub(super) text: String,
}

#[derive(Debug, thiserror::Error)]
pub(super) enum HelperError {
    /// It opened the file and says it is broken, or not to be opened.
    #[error("the file cannot be read")]
    Unreadable,
    /// It stopped before it could answer.
    #[error("the helper stopped at the file")]
    Broken,
    /// It is with other files, or ends together with the server.
    #[error("the helper is busy")]
    Busy,
    #[error("helper: {0}")]
    Io(#[from] io::Error),
}

/// What a copy is called in its content's folder. The quality is part of it, so a copy made
/// before a workspace changed it is never taken for a new one.
pub(super) fn copy_name(copy: FileCopy, quality: Quality) -> String {
    let page = copy
        .page
        .map_or_else(String::new, |page| format!("p{page}-"));
    let square = if copy.square { "s" } else { "" };
    format!(
        "{page}{}{square}-{}.webp",
        copy.size.pixels(),
        quality.name()
    )
}

/// Starts helpers, one at a time.
pub(super) struct Helper {
    program: PathBuf,
    turn: Semaphore,
    /// Rung when a file waits to be read.
    pub(super) news: Notify,
}

impl Helper {
    pub(super) fn new(program: PathBuf) -> Self {
        Self {
            program,
            turn: Semaphore::new(1),
            news: Notify::new(),
        }
    }

    /// Waits for a turn; hold on to it while a helper runs.
    pub(super) async fn turn(&self) -> Result<tokio::sync::SemaphorePermit<'_>, HelperError> {
        match tokio::time::timeout(TURN, self.turn.acquire()).await {
            Ok(Ok(turn)) => Ok(turn),
            _ => Err(HelperError::Busy),
        }
    }

    /// Runs one job. Dropping this ends the helper too.
    pub(super) async fn run(
        &self,
        _turn: &tokio::sync::SemaphorePermit<'_>,
        job: &Job,
        limit: Duration,
    ) -> Result<Answer, HelperError> {
        let question = serde_json::to_vec(job).map_err(io::Error::other)?;
        let mut child = self
            .command()
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()?;
        let (input, output) = (child.stdin.take(), child.stdout.take());
        let talk = async {
            if let Some(mut input) = input {
                input.write_all(&question).await?;
            }
            let mut answer = Vec::new();
            if let Some(output) = output {
                output.take(ANSWER_MAX).read_to_end(&mut answer).await?;
            }
            Ok::<_, io::Error>((child.wait().await?, answer))
        };
        // A helper that dies early breaks the pipe: that is about the file, not about this server.
        let Ok(Ok((ended, answer))) = tokio::time::timeout(limit, talk).await else {
            return Err(HelperError::Broken);
        };
        #[cfg(unix)]
        if told_to_stop(ended) {
            return Err(HelperError::Busy);
        }
        match ended.code() {
            Some(0) => serde_json::from_slice(&answer).map_err(|_| HelperError::Broken),
            Some(code) if code == i32::from(UNREADABLE) => Err(HelperError::Unreadable),
            Some(code) if code == i32::from(DISK) => {
                Err(io::Error::other("a file could not be opened, or a result not written").into())
            }
            _ => Err(HelperError::Broken),
        }
    }

    /// The shell sets the limit, as doing it from here needs unsafe code, and then becomes the
    /// helper, so ending that process ends the helper.
    #[cfg(target_os = "linux")]
    fn command(&self) -> Command {
        let mut command = Command::new("/bin/sh");
        command
            .arg("-c")
            .arg(format!(
                "ulimit -v {MEMORY_KB} && exec nice -n 19 \"$0\" {ARGUMENT}"
            ))
            .arg(&self.program)
            .env_clear()
            .env("PATH", "/usr/bin:/bin");
        command
    }

    /// Elsewhere only developers run a server: there the helper bounds what it opens, not more.
    #[cfg(not(target_os = "linux"))]
    fn command(&self) -> Command {
        let mut command = Command::new(&self.program);
        command.arg(ARGUMENT).env_clear();
        #[cfg(windows)]
        {
            const BELOW_NORMAL_PRIORITY: u32 = 0x4000;
            const NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(BELOW_NORMAL_PRIORITY | NO_WINDOW);
        }
        command
    }
}

/// The helper's exit code for a file it could not read.
pub(super) const UNREADABLE: u8 = 3;
/// And for a disk that did not let it.
pub(super) const DISK: u8 = 4;

/// Whether someone ended the helper on purpose: stopping the service ends it with the server. When
/// memory runs out the signal is another one, and that is about the file.
#[cfg(unix)]
pub(super) fn told_to_stop(ended: std::process::ExitStatus) -> bool {
    use std::os::unix::process::ExitStatusExt;

    const INTERRUPT: i32 = 2;
    const TERMINATE: i32 = 15;
    matches!(ended.signal(), Some(INTERRUPT | TERMINATE))
}
