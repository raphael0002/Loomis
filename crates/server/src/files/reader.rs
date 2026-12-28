//! The helper's side: reads one job, opens the file, writes the results and answers. Nothing here
//! runs in the server's own process.
use std::{
    fs,
    io::{self, Read, Write},
    process::ExitCode,
};

use domain::FileKind;

use self::Trouble::Unreadable;
use super::{
    helper::{Answer, DISK, Job, Passage, UNREADABLE, WORDS, Words},
    pages, pictures, words,
};

/// Why there is no answer.
#[derive(Debug, thiserror::Error)]
pub(super) enum Trouble {
    /// The file is broken, too large to open, or not what it claims to be.
    #[error("the file cannot be read")]
    Unreadable,
    /// It is not there, or the results cannot be written: that says nothing about the file.
    #[error("the disk: {0}")]
    Disk(#[from] io::Error),
}
/// Largest document opened at once; no upload is larger.
const FILE_MAX: u64 = 100 * 1024 * 1024;

/// Runs this process as the server's helper: one job from standard input, its answer on standard
/// output.
pub fn help() -> ExitCode {
    // When memory runs out, this goes and the server stays.
    #[cfg(target_os = "linux")]
    fs::write("/proc/self/oom_score_adj", "1000").ok();
    let mut question = String::new();
    if io::stdin().read_to_string(&mut question).is_err() {
        return ExitCode::FAILURE;
    }
    let Ok(job) = serde_json::from_str::<Job>(&question) else {
        return ExitCode::FAILURE;
    };
    let answer = match work(&job) {
        Ok(answer) => answer,
        Err(Unreadable) => return ExitCode::from(UNREADABLE),
        Err(Trouble::Disk(_)) => return ExitCode::from(DISK),
    };
    let sent = serde_json::to_vec(&answer)
        .map_err(io::Error::other)
        .and_then(|answer| io::stdout().write_all(&answer));
    match sent {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) => ExitCode::FAILURE,
    }
}

pub(super) fn work(job: &Job) -> Result<Answer, Trouble> {
    match job.kind {
        FileKind::Picture => pictures::copies(job),
        FileKind::Pdf => pages::read(job),
        FileKind::Text | FileKind::Word | FileKind::Excel | FileKind::PowerPoint => {
            let found = words::read(job.kind, &job.file);
            Ok(Answer {
                words: Some(keep(job, found)?),
                ..Answer::default()
            })
        }
        FileKind::Video | FileKind::Sound | FileKind::Other => Err(Unreadable),
    }
}

/// Writes the words down, and says how that went.
pub(super) fn keep(
    job: &Job,
    found: Result<(Vec<Passage>, bool), Trouble>,
) -> Result<Words, Trouble> {
    let (passages, cut) = match found {
        Ok(found) => found,
        Err(Unreadable) => return Ok(Words::Unreadable),
        Err(disk) => return Err(disk),
    };
    if passages.is_empty() {
        return Ok(Words::Empty);
    }
    let text = serde_json::to_vec(&passages).map_err(|_| Unreadable)?;
    fs::write(job.out.join(WORDS), text)?;
    Ok(if cut { Words::Cut } else { Words::All })
}

/// A whole document, for a library that needs it in memory.
pub(super) fn load(job: &Job) -> Result<Vec<u8>, Trouble> {
    let mut bytes = Vec::new();
    fs::File::open(&job.file)?
        .take(FILE_MAX)
        .read_to_end(&mut bytes)?;
    Ok(bytes)
}
