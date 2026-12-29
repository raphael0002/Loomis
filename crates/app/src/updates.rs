//! The newer Loomis this app knows of, and how far it has come (ADR 0014). One for the whole app:
//! it stays when another workspace opens. Nothing here restarts Loomis by itself.
use std::{
    fs, io,
    path::PathBuf,
    sync::Arc,
    time::{Duration, SystemTime},
};

use client::{
    Installer, Update, UpdateError, Updates, Way, asks_now, clear_updates, keep_put_off, put_off,
    start_update,
};
use domain::{UPDATE_LOOK_EVERY, Version};
use gpui_kit::{App, AppContext as _, Context, Entity, Global, SharedString, Task};
use tokio::{runtime::Handle, sync::Mutex, task::AbortHandle};

use crate::shell::Profile;

/// How often it is asked whether a day went by: a timer of a day would stand still while the
/// computer sleeps.
pub(crate) const LOOK_EVERY: Duration = Duration::from_hours(1);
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

/// What there is to say, and to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum News {
    /// Never looked.
    Unknown,
    /// Looking, or fetching what was found.
    Busy,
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

pub(crate) fn install(profile: &Profile, cx: &mut App) {
    if let Some(updates) = Updates::new() {
        let updater = cx.new(|_| Updater::new(updates, profile));
        cx.set_global(Updating(updater));
    }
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
        !self.switched_off().exists()
    }

    pub(crate) fn set_automatic(&self, on: bool) -> io::Result<()> {
        if on {
            fs::remove_file(self.switched_off())
        } else {
            fs::write(self.switched_off(), "")
        }
    }

    fn switched_off(&self) -> PathBuf {
        self.dir.join("updates-off")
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
        if self.look.is_some() || self.restarting {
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
        let (updates, folder) = (self.updates.clone(), self.folder());
        let writes = Arc::clone(&self.writes);
        let work = self.runtime.spawn(async move {
            let _writes = writes.lock().await;
            let found = updates.look(&server).await?;
            let file = match &found {
                Some(Update {
                    way: Way::Install(installer),
                    ..
                }) => Some((installer.clone(), updates.fetch(installer, &folder).await?)),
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
                        clear_updates(&this.folder(), kept).ok();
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
    }

    /// Where installers are fetched to.
    fn folder(&self) -> PathBuf {
        self.dir.join("update")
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
        if let Some((look, _)) = self.look.take() {
            look.abort();
        }
        self.restarting = true;
        cx.notify();
        let kept = self.dir.join("page");
        // Without it the restart only ends on another page.
        fs::write(&kept, page).ok();
        let profile = self.profile.clone();
        let started = cx.background_spawn(async move { start_update(&file, &installer, &profile) });
        cx.spawn(async move |this, cx| {
            let started = started.await;
            this.update(cx, |this, cx| {
                this.restarting = false;
                cx.notify();
                let Err(error) = started else {
                    cx.quit();
                    return None;
                };
                fs::remove_file(&kept).ok();
                (this.found, this.looked) = (None, None);
                this.trouble = Some(trouble(&error));
                this.trouble.clone()
            })
            .ok()
            .flatten()
        })
    }
}

fn trouble(error: &UpdateError) -> SharedString {
    match error {
        UpdateError::Signature(_) => format!("{error}.").into(),
        _ => format!("Loomis could not update: {error}.").into(),
    }
}
