//! The newer Loomis this app knows of, and how far it has come (ADR 0014). One for the whole app:
//! it stays when another workspace opens. Nothing here restarts Loomis by itself.
use std::{
    fs, io,
    path::PathBuf,
    time::{Duration, SystemTime},
};

use client::{Installer, Update, Updates, Way, clear_updates, start_update};
use domain::{UPDATE_LOOK_EVERY, Version};
use gpui_kit::{App, AppContext as _, Context, Entity, Global, SharedString};
use tokio::runtime::Handle;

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
    busy: bool,
    trouble: Option<SharedString>,
    found: Option<Update>,
    /// The installer of `found`, once it is here.
    file: Option<(Installer, PathBuf)>,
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
        Self {
            updates,
            dir: profile.dir.clone(),
            profile: profile.name.clone(),
            runtime: profile.runtime.clone(),
            looked: None,
            busy: false,
            trouble: None,
            found: None,
            file: None,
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
        if self.busy {
            News::Busy
        } else if let Some(trouble) = &self.trouble {
            News::Trouble(trouble.clone())
        } else if self.looked.is_some() {
            News::Newest
        } else {
            News::Unknown
        }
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
        if self.busy {
            return;
        }
        self.busy = true;
        self.trouble = None;
        cx.notify();
        let (updates, folder) = (self.updates.clone(), self.dir.join("update"));
        let work = self.runtime.spawn(async move {
            let found = updates.look(&server).await?;
            let file = match &found {
                Some(Update {
                    way: Way::Install(installer),
                    ..
                }) => Some((installer.clone(), updates.fetch(installer, &folder).await?)),
                Some(_) => None,
                None => {
                    // What an update left behind. While its installer still ends, the next look
                    // clears it.
                    clear_updates(&folder).ok();
                    None
                }
            };
            Ok::<_, client::UpdateError>((found, file))
        });
        cx.spawn(async move |this, cx| {
            let done = work.await;
            this.update(cx, |this, cx| {
                this.busy = false;
                match done {
                    Ok(Ok((found, file))) => {
                        this.looked = Some(SystemTime::now());
                        (this.found, this.file) = (found, file);
                    }
                    Ok(Err(error)) => {
                        this.trouble = Some(trouble(&error));
                        // What was found before stays, unless this look cleared it away.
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
        })
        .detach();
    }

    /// Keeps `page`, for the Loomis that opens after the restart.
    pub(crate) fn keep_page(&self, page: &str) -> io::Result<()> {
        fs::write(self.dir.join("page"), page)
    }

    /// The page kept before a restart; it is taken once.
    pub(crate) fn take_page(&self) -> Option<String> {
        let file = self.dir.join("page");
        let kept = fs::metadata(&file).ok()?.modified().ok()?.elapsed();
        let page = fs::read_to_string(&file).ok();
        fs::remove_file(&file).ok()?;
        page.filter(|_| kept.is_ok_and(|ago| ago < PAGE_KEEPS))
    }

    /// Starts the installer that is here and closes Loomis, which the installer opens again.
    pub(crate) fn restart(&mut self, cx: &mut Context<Self>) {
        let Some((installer, file)) = self.file.take() else {
            return;
        };
        self.busy = true;
        cx.notify();
        let profile = self.profile.clone();
        let started = cx.background_spawn(async move { start_update(&file, &installer, &profile) });
        cx.spawn(async move |this, cx| {
            let started = started.await;
            this.update(cx, |this, cx| {
                this.busy = false;
                match started {
                    Ok(()) => cx.quit(),
                    Err(error) => {
                        this.found = None;
                        this.trouble = Some(trouble(&error));
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
}

fn trouble(error: &client::UpdateError) -> SharedString {
    format!("Loomis could not update: {error}.").into()
}
