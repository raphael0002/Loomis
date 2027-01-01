//! The newer Loomis this app knows of, and how far it has come (ADR 0014). One for the whole app:
//! it stays when another workspace opens. Nothing here restarts Loomis by itself; a start
//! may put in place what was fetched before.
use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::{
        Arc, OnceLock,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, SystemTime},
};

use client::{
    Installer, Update, UpdateError, Updates, Way, asks_now, clear_updates, first_try, keep_put_off,
    put_off, start_update, was_tried,
};
use domain::{UPDATE_LOOK_EVERY, Version};
use gpui_kit::{App, AppContext as _, AsyncApp, Context, Entity, Global, SharedString, Task};
use tokio::{runtime::Handle, sync::Mutex, task::AbortHandle};

use crate::shell::Profile;

/// How often it is asked whether a day went by: a timer of a day would stand still while the
/// computer sleeps.
pub(crate) const LOOK_EVERY: Duration = Duration::from_hours(1);
/// How long the installer may take until it asks Loomis to close.
const ASKS_WITHIN: Duration = Duration::from_secs(30);
/// How often a download under way is drawn anew.
const SHOW_EVERY: Duration = Duration::from_millis(100);
/// How long the page left at a restart is worth returning to.
const PAGE_KEEPS: Duration = Duration::from_mins(15);

/// The app's [`Updater`]; none in a build whose version no release has.
pub(crate) struct Updating(pub(crate) Entity<Updater>);

impl Global for Updating {}

pub(crate) struct Updater {
    updates: Updates,
    /// The profile's folder.
    dir: PathBuf,
    profile: String,
    runtime: Handle,
    /// When it last got an answer.
    looked: Option<SystemTime>,
    /// The look under way, and what waits for its answer.
    look: Option<(AbortHandle, Task<()>)>,
    /// What that look fetches.
    fetching: Arc<Fetching>,
    /// Held by a look until it has really ended, so that two never write to one file.
    writes: Arc<Mutex<()>>,
    restarting: bool,
    trouble: Option<SharedString>,
    found: Option<Update>,
    /// The installer of `found`, once it is here.
    file: Option<(Installer, PathBuf)>,
    /// The version someone chose Later for, and when.
    put_off: Option<(Version, SystemTime)>,
}

/// An installer on its way here, and how much of it is.
#[derive(Default)]
struct Fetching {
    what: OnceLock<Update>,
    size: AtomicU64,
    done: AtomicU64,
}

/// What there is to say, and to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum News {
    /// Never looked.
    Unknown,
    /// Looking, or starting the installer.
    Busy,
    /// On its way here; `percent` of it is.
    Fetching {
        version: Version,
        percent: u8,
    },
    Newest,
    Trouble(SharedString),
    /// `needs` is the server it cannot do without.
    ServerFirst {
        version: Version,
        needs: Version,
    },
    /// On its page.
    Out {
        version: Version,
        page: String,
    },
    /// Here; a restart installs it.
    Ready {
        version: Version,
        page: String,
    },
}

pub(crate) fn install(updates: Updates, profile: &Profile, cx: &mut App) {
    let updating = Updating(cx.new(|_| Updater::new(updates, profile)));
    cx.set_global(updating);
}

/// The version that this start puts in place before anything opens: one that was fetched, where
/// nobody turned that off. Each is tried once, and never while another window of Loomis is open,
/// which the installer would close.
pub(crate) fn at_start(updates: &Updates, dir: &Path) -> Option<(Installer, PathBuf)> {
    if switched_off(dir).exists() || others_open(dir) {
        return None;
    }
    let (installer, file) = updates.waiting(&fetched_to(dir), was_tried(dir))?;
    first_try(dir, installer.version()).then_some((installer, file))
}

/// Starts the installer `file`, which opens `profile` again on `page`. Its first line names the
/// update, so that the next start can say whether it is in.
pub(crate) fn put_in(
    dir: &Path,
    page: &str,
    (installer, file): (&Installer, &Path),
    profile: &str,
) -> Result<(), UpdateError> {
    let kept = dir.join("page");
    // Without it the restart only ends on another page.
    fs::write(&kept, page).ok();
    start_update(file, installer, profile).inspect_err(|_| {
        fs::remove_file(&kept).ok();
    })
}

/// Closes Loomis for an installer that was started. That asks for it once its own window is there,
/// so that there is always something to see; this is for one that never does.
pub(crate) async fn closes(cx: &mut AsyncApp) {
    cx.background_executor().timer(ASKS_WITHIN).await;
    cx.update(|cx| cx.quit());
}

/// Whether Loomis is open with another profile than the one in `dir`.
fn others_open(dir: &Path) -> bool {
    let Some(profiles) = dir.parent().and_then(|all| fs::read_dir(all).ok()) else {
        return false;
    };
    profiles.flatten().any(|other| {
        let lock = (other.path() != dir).then(|| fs::File::open(other.path().join("lock")).ok());
        let held = |lock: fs::File| matches!(lock.try_lock(), Err(fs::TryLockError::WouldBlock));
        lock.flatten().is_some_and(held)
    })
}

/// Where a person's wish to be left alone with updates is kept.
fn switched_off(dir: &Path) -> PathBuf {
    dir.join("updates-off")
}

/// Where installers are fetched to.
fn fetched_to(dir: &Path) -> PathBuf {
    dir.join("update")
}

impl Updater {
    pub(crate) fn new(updates: Updates, profile: &Profile) -> Self {
        let kept = put_off(&profile.dir);
        Self {
            updates,
            dir: profile.dir.clone(),
            profile: profile.name.clone(),
            runtime: profile.runtime.clone(),
            looked: None,
            look: None,
            fetching: Arc::default(),
            writes: Arc::default(),
            restarting: false,
            trouble: None,
            found: None,
            file: None,
            put_off: kept,
        }
    }

    pub(crate) fn running(&self) -> Version {
        self.updates.running()
    }

    /// Whether it looks by itself: until a person turns that off, for every workspace and also
    /// after a sign-out.
    pub(crate) fn automatic(&self) -> bool {
        !switched_off(&self.dir).exists()
    }

    pub(crate) fn set_automatic(&self, on: bool) -> io::Result<()> {
        if on {
            fs::remove_file(switched_off(&self.dir))
        } else {
            fs::write(switched_off(&self.dir), "")
        }
    }

    /// Whether to ask about `version` now, or it was put off not long ago.
    pub(crate) fn asks_about(&self, version: Version) -> bool {
        asks_now(version, self.put_off)
    }

    /// Someone chose Later. A restart of Loomis does not ask again either.
    pub(crate) fn put_off(&mut self, version: Version) {
        self.put_off = Some((version, SystemTime::now()));
        // Without the file the next start only asks sooner.
        keep_put_off(&self.dir, version).ok();
    }

    /// What is new in the running version.
    pub(crate) fn page(&self) -> String {
        self.updates.page()
    }

    pub(crate) fn news(&self) -> News {
        if let Some(Update { version, page, way }) = self.found.clone() {
            if self.file.is_some() {
                return News::Ready { version, page };
            }
            match way {
                Way::Page => return News::Out { version, page },
                Way::ServerFirst(needs) => return News::ServerFirst { version, needs },
                Way::Install(_) => {}
            }
        }
        if let (Some(Update { version, .. }), Some(_)) = (self.fetching.what.get(), &self.look) {
            let of = |count: &AtomicU64| count.load(Ordering::Relaxed);
            let percent = of(&self.fetching.done) * 100 / of(&self.fetching.size).max(1);
            News::Fetching {
                version: *version,
                percent: u8::try_from(percent.min(100)).unwrap_or(100),
            }
        } else if self.look.is_some() || self.restarting {
            News::Busy
        } else if let Some(trouble) = &self.trouble {
            News::Trouble(trouble.clone())
        } else if self.looked.is_some() {
            News::Newest
        } else {
            News::Unknown
        }
    }

    /// Why the last look or restart failed.
    pub(crate) fn trouble(&self) -> Option<&SharedString> {
        self.trouble.as_ref()
    }

    /// Whether a day went by. After a failure it is due at once: the caller asks once an hour.
    pub(crate) fn due(&self) -> bool {
        self.looked.is_none_or(|looked| {
            // A clock that was put back says nothing: look again.
            looked
                .elapsed()
                .map_or(true, |ago| ago >= UPDATE_LOOK_EVERY)
        })
    }

    /// Looks for a newer version that works with `server`, and fetches it where it can.
    pub(crate) fn look(&mut self, server: String, cx: &mut Context<Self>) {
        if self.look.is_some() || self.restarting {
            return;
        }
        self.trouble = None;
        cx.notify();
        let (updates, folder) = (self.updates.clone(), fetched_to(&self.dir));
        let writes = Arc::clone(&self.writes);
        let fetching = Arc::new(Fetching::default());
        self.fetching = Arc::clone(&fetching);
        let work = self.runtime.spawn(async move {
            let _writes = writes.lock().await;
            let found = updates.look(&server).await?;
            let file = match &found {
                Some(
                    update @ Update {
                        way: Way::Install(installer),
                        ..
                    },
                ) => {
                    fetching.size.store(installer.size(), Ordering::Relaxed);
                    fetching.what.set(update.clone()).ok();
                    let done = |here| fetching.done.store(here, Ordering::Relaxed);
                    let file = updates.fetch(installer, &folder, done).await?;
                    Some((installer.clone(), file))
                }
                _ => None,
            };
            Ok::<_, UpdateError>((found, file))
        });
        let stop = work.abort_handle();
        let answer = cx.spawn(async move |this, cx| {
            let done = work.await;
            this.update(cx, |this, cx| {
                this.look = None;
                match done {
                    Ok(Ok((found, file))) => {
                        this.looked = Some(SystemTime::now());
                        (this.found, this.file) = (found, file);
                        // Only now does nobody start an older one any more. What an installer that
                        // still ends holds on to, the next look clears.
                        let kept = this.file.as_ref().map(|(_, file)| &**file);
                        clear_updates(&fetched_to(&this.dir), kept).ok();
                    }
                    Ok(Err(error)) => {
                        if matches!(error, UpdateError::Signature(_)) {
                            this.looked = Some(SystemTime::now());
                        }
                        this.trouble = Some(trouble(&error));
                        // What was found before stays, unless something else deleted it.
                        if this.file.as_ref().is_some_and(|(_, file)| !file.exists()) {
                            (this.found, this.file) = (None, None);
                        }
                    }
                    // The runtime ends with the app.
                    Err(_) => {}
                }
                cx.notify();
            })
            .ok();
        });
        self.look = Some((stop, answer));
        self.show_progress(cx);
    }

    /// Draws the download anew while it grows.
    fn show_progress(&self, cx: &mut Context<Self>) {
        let fetching = Arc::downgrade(&self.fetching);
        cx.spawn(async move |this, cx| {
            let mut shown = 0;
            loop {
                cx.background_executor().timer(SHOW_EVERY).await;
                let Some(fetching) = fetching.upgrade() else {
                    break;
                };
                let here = fetching.done.load(Ordering::Relaxed);
                let goes_on = this.update(cx, |this, cx| {
                    if here != shown {
                        cx.notify();
                    }
                    this.look.is_some()
                });
                shown = here;
                if !goes_on.is_ok_and(|goes_on| goes_on) {
                    break;
                }
            }
        })
        .detach();
    }

    /// What was kept before a restart; it is taken once. After a while only its first line, which
    /// names the update: an installer that died opened nothing and said nothing.
    pub(crate) fn take_page(&self) -> Option<String> {
        let file = self.dir.join("page");
        let kept = fs::metadata(&file).ok()?.modified().ok()?.elapsed();
        let mut page = fs::read_to_string(&file).ok()?;
        fs::remove_file(&file).ok()?;
        if kept.is_ok_and(|ago| ago >= PAGE_KEEPS) {
            page.truncate(page.find('\n').unwrap_or(page.len()));
        }
        Some(page)
    }

    /// Starts the installer that is here and closes Loomis, which the installer opens again on
    /// `page`. When that fails, says why, and the next look finds the update again.
    pub(crate) fn restart(
        &mut self,
        page: &str,
        cx: &mut Context<Self>,
    ) -> Task<Option<SharedString>> {
        let Some((installer, file)) = self.file.take() else {
            return Task::ready(None);
        };
        // If it fails, the next start does not try it again by itself.
        first_try(&self.dir, installer.version());
        if let Some((look, _)) = self.look.take() {
            look.abort();
        }
        self.restarting = true;
        cx.notify();
        let (dir, page) = (self.dir.clone(), page.to_owned());
        let profile = self.profile.clone();
        let started =
            cx.background_spawn(async move { put_in(&dir, &page, (&installer, &file), &profile) });
        cx.spawn(async move |this, cx| {
            let Err(error) = started.await else {
                closes(cx).await;
                return None;
            };
            this.update(cx, |this, cx| {
                this.restarting = false;
                cx.notify();
                (this.found, this.looked) = (None, None);
                this.trouble = Some(trouble(&error));
                this.trouble.clone()
            })
            .ok()
            .flatten()
        })
    }
}

pub(crate) fn trouble(error: &UpdateError) -> SharedString {
    match error {
        UpdateError::Signature(_) => format!("{error}.").into(),
        _ => format!("Loomis could not update: {error}.").into(),
    }
}
