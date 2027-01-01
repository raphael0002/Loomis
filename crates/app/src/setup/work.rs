//! What the installer window knows and does, without drawing: the installer's own words about this
//! computer, where Loomis may go, and the quiet installer that does the work.
use std::{
    fs, io,
    path::{Component, Path, PathBuf, Prefix},
    process::Command,
    time::{Duration, Instant},
};

/// Between two looks at how far it is.
const LOOK: Duration = Duration::from_millis(80);
/// How long the old one may take to be gone, before the new one goes to another folder.
const LEAVES: Duration = Duration::from_secs(60);
/// Seconds for an open Loomis to save and end, before the window offers to end it.
const WAITS: u8 = 8;

/// What is on this computer, next to what the installer brings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    New,
    Older,
    Same,
    Newer,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Disk {
    pub(super) letter: char,
    pub(super) free: u64,
    pub(super) all: u64,
}

/// What the installer says when it opens this window (`installer/loomis.iss`, `Facts`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Facts {
    /// "Loomis", or the name of a trial beside it.
    pub(super) name: String,
    pub(super) version: String,
    pub(super) kind: Kind,
    /// The version that is installed.
    pub(super) had: String,
    /// Where it is installed, or `usual`.
    pub(super) folder: PathBuf,
    /// Where it goes without a choice.
    pub(super) usual: PathBuf,
    /// Bytes.
    pub(super) needs: u64,
    /// The installer itself.
    pub(super) setup: PathBuf,
    /// Where the one that works says how far it is.
    pub(super) state: PathBuf,
    /// It works already, and this window only shows it: an update that the app started.
    pub(super) watch: bool,
    /// The installer's still picture of this window, to be closed once this one is there.
    pub(super) start: isize,
    /// Words that Loomis is opened with.
    pub(super) open: Vec<String>,
    pub(super) disks: Vec<Disk>,
}

impl Facts {
    /// `None` for anything but what the installer writes.
    pub(super) fn read(text: &str) -> Option<Self> {
        let lines = || text.trim_start_matches('\u{feff}').lines();
        let of = |name: &str| {
            let mut pairs = lines().filter_map(|line| line.split_once('='));
            pairs
                .find(|(key, _)| *key == name)
                .map(|(_, value)| value.to_owned())
        };
        let disk = |line: &str| {
            let mut parts = line.strip_prefix("disk=")?.split('|');
            let (letter, free, all) = (parts.next()?, parts.next()?, parts.next()?);
            Some(Disk {
                letter: letter.chars().next().filter(char::is_ascii_uppercase)?,
                free: free.parse().ok()?,
                all: all.parse().ok()?,
            })
        };
        let folder = PathBuf::from(of("folder")?);
        Some(Self {
            name: of("name").filter(|name| !name.is_empty())?,
            version: of("version")?,
            kind: match of("kind")?.as_str() {
                "new" => Kind::New,
                "older" => Kind::Older,
                "same" => Kind::Same,
                "newer" => Kind::Newer,
                _ => return None,
            },
            had: of("had")?,
            folder: folder.is_absolute().then_some(folder)?,
            usual: of("usual")?.into(),
            needs: of("needs")?.parse().ok()?,
            setup: of("setup")?.into(),
            state: of("state")?.into(),
            watch: of("watch")? == "1",
            start: of("start")?.parse().ok()?,
            open: of("open")?.split_whitespace().map(str::to_owned).collect(),
            disks: lines().filter_map(disk).collect(),
        })
    }

    /// Where it goes on `disk`: where it is, its usual place, or a folder at the top.
    pub(super) fn on(&self, disk: char) -> PathBuf {
        let known = [&self.folder, &self.usual];
        if let Some(there) = known
            .into_iter()
            .find(|folder| letter(folder) == Some(disk))
        {
            there.clone()
        } else {
            PathBuf::from(format!("{disk}:\\{}", self.name))
        }
    }

    /// The folder for the program in `picked`: one of its own, as it is removed with the program.
    pub(super) fn within(&self, picked: &Path) -> PathBuf {
        let own = picked
            .file_name()
            .is_some_and(|last| last.eq_ignore_ascii_case(&self.name));
        if own || same(picked, &self.folder) {
            picked.to_owned()
        } else {
            picked.join(&self.name)
        }
    }

    /// Why it cannot go to `folder`, if that shows before anything is changed.
    pub(super) fn against(&self, folder: &Path) -> Option<String> {
        let disk = letter(folder).and_then(|at| self.disks.iter().find(|disk| disk.letter == at));
        if let Some(disk) = disk.filter(|disk| disk.free < self.needs) {
            let (letter, free) = (disk.letter, size(disk.free));
            let needs = size(self.needs);
            return Some(format!(
                "{letter}: has {free} free, and {} needs {needs}.",
                self.name
            ));
        }
        let moves = !same(folder, &self.folder) || self.kind == Kind::New;
        if moves && !empty(folder) {
            return Some("That folder has files in it. Choose another one.".to_owned());
        }
        match writable(folder) {
            Ok(()) => None,
            Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {
                Some("Windows keeps that folder for administrators. Choose another one.".to_owned())
            }
            Err(_) => Some("That folder cannot be used. Choose another one.".to_owned()),
        }
    }
}

pub(super) fn letter(path: &Path) -> Option<char> {
    match path.components().next()? {
        Component::Prefix(prefix) => match prefix.kind() {
            Prefix::Disk(letter) => Some(char::from(letter).to_ascii_uppercase()),
            _ => None,
        },
        _ => None,
    }
}

/// Windows takes names in capitals for the same.
pub(super) fn same(one: &Path, other: &Path) -> bool {
    let parts = |path: &Path| -> Vec<String> {
        let parts = path.components();
        parts
            .map(|part| part.as_os_str().to_string_lossy().to_lowercase())
            .collect()
    };
    parts(one) == parts(other)
}

/// Whether nothing else lives in `folder`; what an interrupted install left does not count.
fn empty(folder: &Path) -> bool {
    let Ok(files) = fs::read_dir(folder) else {
        return true;
    };
    files.flatten().all(|file| {
        let name = file.file_name();
        let name = name.to_string_lossy();
        name.starts_with("is-") && name.ends_with(".tmp")
    })
}

/// Tries to write where `folder` is, or would be made, and leaves nothing there.
fn writable(folder: &Path) -> io::Result<()> {
    let there = folder.ancestors().find(|at| at.is_dir());
    let there = there.ok_or(io::ErrorKind::NotFound)?;
    let name = format!("loomis-setup-{}.tmp", std::process::id());
    // A file may be allowed where a folder is not, and the other way round: at the top of a disk.
    let trial = there.join(name);
    fs::create_dir(&trial)?;
    fs::remove_dir(&trial)
}

/// "143 MB", "1.2 TB".
pub(super) fn size(bytes: u64) -> String {
    const UNITS: [&str; 3] = ["MB", "GB", "TB"];
    let mut unit = 0;
    while bytes >> (30 + 10 * unit) > 0 && unit + 1 < UNITS.len() {
        unit += 1;
    }
    let tenths = bytes.saturating_mul(10) >> (20 + 10 * unit);
    if tenths < 100 && unit > 0 {
        format!("{}.{} {}", tenths / 10, tenths % 10, UNITS[unit])
    } else {
        format!("{} {}", tenths / 10, UNITS[unit])
    }
}

/// How far the installer that works is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Step {
    Closing,
    /// The one in another folder goes first.
    Leaving,
    Copying(u8),
}

/// Why it ended without an install.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Trouble {
    /// Loomis is open and does not end when it is asked to.
    Open,
    Other(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Told {
    Step(Step),
    Done,
    Trouble(Trouble),
}

impl Told {
    /// `None` while the line is being written.
    pub(super) fn read(text: &str) -> Option<Self> {
        let text = text.trim_start_matches('\u{feff}').trim_end();
        let (word, rest) = text.split_once(' ').unwrap_or((text, ""));
        Some(match word {
            "closing" => Self::Step(Step::Closing),
            "copying" => Self::Step(Step::Copying(rest.parse().ok().filter(|at| *at <= 100)?)),
            "done" => Self::Done,
            "open" => Self::Trouble(Trouble::Open),
            "trouble" => Self::Trouble(Trouble::Other(rest.to_owned())),
            _ => return None,
        })
    }
}

/// What was chosen in the window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Choice {
    pub(super) folder: PathBuf,
    pub(super) icon: bool,
    /// Ends a Loomis that does not answer.
    pub(super) close: bool,
}

/// The words for the quiet installer.
pub(super) fn words(facts: &Facts, choice: &Choice) -> Vec<String> {
    let mut words: Vec<String> = ["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART"]
        .map(str::to_owned)
        .into();
    words.push(format!("/DIR={}", choice.folder.display()));
    words.push(format!("/STATE={}", facts.state.display()));
    // The one that is ended now was waited for already.
    words.push(format!("/WAIT={}", if choice.close { 1 } else { WAITS }));
    if choice.icon {
        words.push("/TASKS=desktop".to_owned());
    }
    if choice.close {
        words.push("/CLOSE".to_owned());
    }
    words
}

/// Installs, and says how far it is until it is over. It holds up its thread.
pub(super) fn install(facts: &Facts, choice: &Choice, tell: &impl Fn(Step)) -> Result<(), Trouble> {
    let other = |error: io::Error| Trouble::Other(format!("The installer did not start: {error}"));
    fs::remove_file(&facts.state).ok();
    let moves = facts.kind != Kind::New && !same(&choice.folder, &facts.folder);
    if moves {
        tell(Step::Leaving);
        leave(&facts.folder, choice.close)?;
    }
    let mut works = Command::new(&facts.setup)
        .args(words(facts, choice))
        .spawn()
        .map_err(other)?;
    let mut last = None;
    loop {
        let over = works.try_wait().map_err(other)?;
        let told = fs::read_to_string(&facts.state).ok();
        let told = told.and_then(|text| Told::read(&text));
        if told != last {
            if let Some(Told::Step(step)) = &told {
                tell(*step);
            }
            last.clone_from(&told);
        }
        match (over, told) {
            (Some(code), _) if code.success() => return Ok(()),
            (Some(_), Some(Told::Trouble(trouble))) => return Err(trouble),
            (Some(_), _) => {
                let why = "The installer stopped before it was done. Try again.";
                return Err(Trouble::Other(why.to_owned()));
            }
            (None, _) => std::thread::sleep(LOOK),
        }
    }
}

/// Removes the program from `folder`; the person's data stays. Nothing there is as good.
fn leave(folder: &Path, close: bool) -> Result<(), Trouble> {
    let (removes, program) = (folder.join("unins000.exe"), folder.join("Loomis.exe"));
    if !removes.exists() {
        return Ok(());
    }
    let mut asks = Command::new(&removes);
    asks.args(["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART"]);
    asks.arg(format!("/WAIT={WAITS}"));
    if close {
        asks.arg("/CLOSE");
    }
    let ended = asks.status();
    // It works on from a copy of itself, which this one does not wait for.
    let until = Instant::now() + LEAVES;
    while ended.as_ref().is_ok_and(std::process::ExitStatus::success) && Instant::now() < until {
        if !removes.exists() && !program.exists() {
            return Ok(());
        }
        std::thread::sleep(LOOK);
    }
    Err(Trouble::Open)
}

/// Follows an installer that works already; `None` when nothing was heard of it for too long.
pub(super) fn watch(state: &Path, silent: Duration, tell: &impl Fn(Step)) -> Option<Told> {
    let (mut last, mut heard) = (None, Instant::now());
    while heard.elapsed() < silent {
        let told = fs::read_to_string(state).ok();
        let told = told.and_then(|text| Told::read(&text));
        if told.is_some() && told != last {
            heard = Instant::now();
            match &told {
                Some(Told::Step(step)) => tell(*step),
                _ => return told,
            }
            last = told;
        }
        std::thread::sleep(LOOK);
    }
    None
}

/// Opens the installed Loomis.
pub(super) fn open(facts: &Facts, folder: &Path) -> io::Result<()> {
    Command::new(folder.join("Loomis.exe"))
        .args(&facts.open)
        .current_dir(folder)
        .spawn()
        .map(drop)
}
