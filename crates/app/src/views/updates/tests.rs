use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
    time::{Duration, SystemTime},
};

use axum::{
    Router,
    http::{StatusCode, Uri},
    response::{IntoResponse as _, Redirect},
};
use client::Updates;
use sqlx::PgPool;
use tokio::{net::TcpListener, runtime::Handle};
use uuid::Uuid;

use super::*;
use crate::{
    shell::Profile,
    tests::{Ui, World},
};

/// `Loomis-update.txt` for the 13 bytes "not a program" as 99.0.0, made once by
/// `installer/sign-update.sh` with a key that was thrown away.
const KEY: &str = "MCowBQYDK2VwAyEAgCzIETpi3Hb0e99Z7+s/R6znWlnK+ue3juWFyGwA284=";
const SIGNED: &str = "loomis-update 1
version 99.0.0
server 0.2.0
size 13
sha256 677c93aa613cf4ca6ad3b1083a7bbec27e691668a5eecb02e08a93ff55049589
signature 48PbHGQrC1SFhI+rwg/AXdM2X0ZQdADXAnkMBt/xfT96Q18RRJMj8rhV8qW2jX7fHg2Yk6VBTeiaTf/q1WCNCA==
";

/// The newest release of a project; "down" is a page that fails, "slow" one that waits for the next, "fetching" 99.0.0 whose
/// installer waits for it.
type Tag = Arc<Mutex<&'static str>>;

async fn releases(tag: Tag, signed: &'static str) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/releases", listener.local_addr().unwrap());
    let fetched = Arc::clone(&tag);
    let latest = async move || loop {
        let tag = *tag.lock().unwrap();
        match tag {
            "slow" => tokio::time::sleep(Duration::from_millis(10)).await,
            "down" => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
            "fetching" => return Redirect::to("/releases/tag/v99.0.0").into_response(),
            _ => return Redirect::to(&format!("/releases/tag/{tag}")).into_response(),
        }
    };
    let answer = async move |uri: Uri| match uri.path() {
        "/releases/latest" => latest().await,
        path if path.ends_with("/Loomis-update.txt") => signed.into_response(),
        path if path.ends_with("/Loomis-Setup-99.0.0.exe") => {
            while *fetched.lock().unwrap() == "fetching" {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            "not a program".into_response()
        }
        _ => "a page".into_response(),
    };
    tokio::spawn(async move { axum::serve(listener, Router::new().fallback(answer)).await });
    base
}

struct Trial {
    ui: Ui,
    dir: PathBuf,
    tag: Tag,
}

/// Runs `test` on a blocking thread, in a Loomis 0.6.0 whose releases page has `tag` and `signed`
/// as its newest; `left` is a file from before a restart, and how old it is.
async fn with_trial(
    pool: PgPool,
    (tag, signed): (&'static str, &'static str),
    keys: &'static str,
    auto: bool,
    left: Option<(&'static str, &'static str, Duration)>,
    test: impl FnOnce(&mut Trial) + Send + 'static,
) {
    let world = World::start(pool).await;
    let user = world.member("admin").await;
    let token = world.token(user).await;
    let tag = Arc::new(Mutex::new(tag));
    let base = releases(Arc::clone(&tag), signed).await;
    let (address, workspace, runtime) = (world.server, world.workspace, Handle::current());
    tokio::task::spawn_blocking(move || {
        let updates = Updates::at(&base, keys, "0.6.0".parse().unwrap()).unwrap();
        let dir = std::env::temp_dir().join(format!("loomis-updates-{}", Uuid::now_v7()));
        std::fs::create_dir_all(&dir).unwrap();
        if let Some((file, text, ago)) = left {
            std::fs::write(dir.join(file), text).unwrap();
            let file = std::fs::File::options().write(true).open(dir.join(file));
            file.unwrap().set_modified(SystemTime::now() - ago).unwrap();
        }
        let server = format!("http://{address}");
        let store: Arc<keyring_core::CredentialStore> = keyring_core::mock::Store::new().unwrap();
        let profile = Profile::new("default".into(), dir.clone(), &server, store, runtime).unwrap();
        let mut ui = Ui::open(address, workspace, user, &token);
        ui.until("online", Ui::online);
        // The rights that pages need come with the first snapshot.
        ui.until("the members", |ui| {
            let members = |this: &Workspace, _: &gpui_kit::App| {
                this.engine().model().members().next().is_some()
            };
            ui.root.read_with(&ui.app, members).unwrap()
        });
        let root = ui.root;
        ui.app.update(|cx| {
            let made = cx.new(|_| Updater::new(updates, &profile));
            if !auto {
                made.read(cx).set_automatic(false).unwrap();
            }
            cx.set_global(Updating(made));
            root.update(cx, |this, window, cx| {
                this.follow_updates(server, window, cx);
            })
            .unwrap();
        });
        test(&mut Trial { ui, dir, tag });
    })
    .await
    .unwrap();
}

impl Trial {
    fn news(&self) -> News {
        self.ui
            .root
            .read_with(&self.ui.app, |this, cx| {
                this.updates.as_ref().unwrap().updater.read(cx).news()
            })
            .unwrap()
    }

    fn until_news(&mut self, what: &str, holds: impl Fn(&News) -> bool) -> News {
        for _ in 0..1000 {
            self.ui.cx.run_until_parked();
            let news = self.news();
            if holds(&news) {
                return news;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("timed out waiting for {what}: {:?}", self.news());
    }

    fn open_about(&mut self) {
        let open = |this: &mut Workspace, window: &mut Window, cx: &mut Context<_>| {
            this.open_people(window, cx);
            this.show_section(Section::About, window, cx);
        };
        self.ui.root.update(&mut self.ui.app, open).unwrap();
    }

    /// Loomis asks about the version by itself; this says Later.
    fn later(&mut self) {
        self.ui
            .until("the question", |ui| ui.shows("Button", "Later"));
        self.ui.click("confirm-no");
        assert!(!self.ui.shows("Button", "Later"));
    }

    fn look(&mut self) {
        let look = |this: &mut Workspace, _: &mut Window, cx: &mut Context<_>| {
            this.look_for_update(cx);
        };
        self.ui.root.update(&mut self.ui.app, look).unwrap();
    }
}

impl Drop for Trial {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.dir).ok();
    }
}

#[cfg(windows)]
#[sqlx::test(migrations = "../../migrations")]
async fn a_download_shows_how_far_it_is(pool: PgPool) {
    with_trial(pool, ("fetching", SIGNED), KEY, true, None, |trial| {
        let coming = "Downloading Loomis 99.0.0, 0%";
        trial
            .ui
            .until("the card", |ui| ui.shows("ProgressIndicator", coming));
        assert!(!trial.ui.shows("Button", "Restart"));
        trial.open_about();
        trial.ui.until("About", |ui| ui.shows("Status", coming));
        assert!(!trial.ui.shows("Button", "Check now"));
        *trial.tag.lock().unwrap() = "v99.0.0";
        trial
            .ui
            .until("the card", |ui| ui.shows("Group", "Loomis 99.0.0 is ready"));
        assert!(!trial.ui.shows("ProgressIndicator", "Downloading"));
    })
    .await;
}

#[cfg(windows)]
#[sqlx::test(migrations = "../../migrations")]
async fn a_signed_version_is_fetched_and_offered(pool: PgPool) {
    with_trial(pool, ("v99.0.0", SIGNED), KEY, true, None, |trial| {
        trial
            .ui
            .until("the card", |ui| ui.shows("Group", "Loomis 99.0.0 is ready"));
        assert!(trial.dir.join("update/Loomis-Setup-99.0.0.exe").exists());
        assert!(trial.ui.shows("Button", "What\u{2019}s new"));
        trial.later();
        // The same in the rail.
        trial.ui.keys("ctrl-\\");
        trial.ui.until("the rail's button", |ui| {
            ui.shows("Button", "Restart to update to Loomis 99.0.0")
        });
        trial.ui.keys("ctrl-\\");
        // What was fetched is changed before the click: nothing is started, and it is said.
        std::fs::write(trial.dir.join("update/Loomis-Setup-99.0.0.exe"), "harmful").unwrap();
        trial
            .ui
            .until("the card", |ui| ui.shows("Button", "Restart"));
        trial.ui.click("update-restart");
        trial.ui.until("why", |ui| {
            ui.cx.run_until_parked();
            ui.shows(
                "Alert",
                "Loomis could not update: the download is not the file",
            )
        });
        assert!(!trial.ui.shows("Group", "Loomis 99.0.0 is ready"));
        assert!(!trial.dir.join("page").exists());
        // Not lost for a day: the next hour brings a good one.
        trial.ui.wait(LOOK_EVERY.as_millis().try_into().unwrap());
        trial.until_news("it again", |news| matches!(news, News::Ready { .. }));
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn without_keys_the_card_only_leads_to_the_page(pool: PgPool) {
    with_trial(pool, ("v99.0.0", SIGNED), "", true, None, |trial| {
        trial
            .ui
            .until("the card", |ui| ui.shows("Group", "Loomis 99.0.0 is out"));
        assert!(trial.ui.shows("Button", "Get it"));
        assert!(!trial.ui.shows("Button", "Restart"));
        assert!(!trial.dir.join("update").exists());
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn about_looks_when_asked_and_not_by_itself_once_off(pool: PgPool) {
    with_trial(pool, ("v0.6.0", SIGNED), KEY, false, None, |trial| {
        trial.ui.wait(2 * 60 * 60 * 1000);
        assert_eq!(trial.news(), News::Unknown);
        let root = trial.ui.root;
        trial.open_about();
        assert!(trial.ui.shows("Status", "Loomis has not looked"));
        trial.ui.click("about-look");
        trial.ui.until("the answer", |ui| {
            ui.shows("Status", "This is the newest one")
        });
        assert!(!trial.ui.shows("Group", "Loomis 0.6.0"));
        // On again: the next look is a day away.
        trial.ui.click("about-auto");
        let on = |this: &Workspace, cx: &gpui_kit::App| {
            this.updates.as_ref().unwrap().updater.read(cx).automatic()
        };
        assert!(root.read_with(&trial.ui.app, on).unwrap());
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_forged_version_is_not_offered(pool: PgPool) {
    const FORGED: &str = "loomis-update 1\nversion 99.0.0\nserver 0.2.0\nsize 13\nsha256 0\n";
    with_trial(pool, ("v99.0.0", FORGED), KEY, true, None, |trial| {
        trial.until_news("the refusal", |news| matches!(news, News::Trouble(_)));
        assert!(!trial.ui.shows("Group", "Loomis 99.0.0"));
        trial.open_about();
        let said = "Loomis 99.0.0 is out, but it is not signed with a key this Loomis knows";
        assert!(trial.ui.shows("Status", said), "{:#?}", trial.ui.nodes());
        for link in ["Get it", "What\u{2019}s new", "Restart"] {
            assert!(!trial.ui.shows("Button", link), "{link}");
        }
    })
    .await;
}

/// The look under way must not bring back, or write over, what the restart uses.
#[cfg(windows)]
#[sqlx::test(migrations = "../../migrations")]
async fn a_restart_during_a_look_ends_the_look(pool: PgPool) {
    with_trial(pool, ("v99.0.0", SIGNED), KEY, true, None, |trial| {
        let ready = |news: &News| matches!(news, News::Ready { .. });
        trial.until_news("it", ready);
        trial.later();
        *trial.tag.lock().unwrap() = "slow";
        trial.look();
        trial.ui.click("update-restart");
        // It is as it was signed, but no program.
        trial.ui.until("why", |ui| {
            ui.cx.run_until_parked();
            ui.shows("Alert", "the update could not be saved or started")
        });
        *trial.tag.lock().unwrap() = "v99.0.0";
        std::thread::sleep(Duration::from_millis(500));
        trial.ui.cx.run_until_parked();
        let news = trial.news();
        assert!(matches!(news, News::Trouble(_)), "the old look: {news:?}");
        trial.look();
        trial.until_news("it again", ready);
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn about_says_that_a_look_failed_after_one_that_found_something(pool: PgPool) {
    with_trial(pool, ("v99.0.0", SIGNED), "", true, None, |trial| {
        trial.until_news("it", |news| matches!(news, News::Out { .. }));
        trial.open_about();
        *trial.tag.lock().unwrap() = "down";
        trial.look();
        trial.ui.until("the trouble", |ui| {
            ui.cx.run_until_parked();
            ui.shows("Status", "the answer was 503")
        });
        assert!(trial.ui.shows("Status", "Loomis 99.0.0 is out"));
    })
    .await;
}

/// An installer that died opens nothing, and the person may come back the next day.
#[sqlx::test(migrations = "../../migrations")]
async fn a_failed_update_is_said_later_too(pool: PgPool) {
    with_trial(pool, ("v0.6.0", SIGNED), "", false, None, |trial| {
        let page = trial.dir.join("page");
        std::fs::write(&page, "update 99.0.0\npage timesheet").unwrap();
        let file = std::fs::File::options().write(true).open(&page).unwrap();
        let yesterday = SystemTime::now() - Duration::from_hours(24);
        file.set_modified(yesterday).unwrap();
        drop(file);
        let take = |this: &Workspace, cx: &gpui_kit::App| {
            this.updates.as_ref().unwrap().updater.read(cx).take_page()
        };
        let left = trial.ui.root.read_with(&trial.ui.app, take).unwrap();
        assert_eq!(left.as_deref(), Some("update 99.0.0"));
        assert!(!page.exists());
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_page_from_before_the_restart_opens_again_once(pool: PgPool) {
    let page = "update 99.0.0\nproject nonsense\npage timesheet\nunknown thing\ntask nonsense";
    with_trial(
        pool,
        ("v0.6.0", SIGNED),
        "",
        true,
        Some(("page", page, Duration::ZERO)),
        |trial| {
            let root = trial.ui.root;
            let shown =
                |this: &Workspace, _: &gpui_kit::App| (this.timesheet.is_some(), this.page_now());
            let (timesheet, page) = root.read_with(&trial.ui.app, shown).unwrap();
            assert!(timesheet);
            assert!(
                trial.ui.shows("Alert", "Loomis could not update to 99.0.0"),
                "{:#?}",
                trial.ui.nodes()
            );
            assert!(page.contains("page timesheet"), "{page}");
            assert!(!trial.dir.join("page").exists());
        },
    )
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn every_page_finds_its_way_back(pool: PgPool) {
    with_trial(pool, ("v0.6.0", SIGNED), "", false, None, |trial| {
        let root = trial.ui.root;
        // A project first: some pages are one's.
        trial.ui.keys("ctrl-shift-n");
        trial.ui.type_text("Website");
        trial.ui.keys("enter");
        trial
            .ui
            .until("its board", |ui| ui.shows("TreeItem", "Website"));
        for (name, ..) in PAGES {
            let back = root
                .update(&mut trial.ui.app, |this, window, cx| {
                    this.return_to(&format!("page {name}"), window, cx);
                    let page = this.page_now();
                    this.close_screens(window, cx);
                    this.return_to(&page, window, cx);
                    (page, this.page_now())
                })
                .unwrap();
            assert!(back.0.contains(&format!("page {name}")), "{name}: {back:?}");
            assert_eq!(back.0, back.1);
        }
        let about = root
            .update(&mut trial.ui.app, |this, window, cx| {
                this.return_to("page settings\nsection settings-about", window, cx);
                this.page_now()
            })
            .unwrap();
        assert!(about.ends_with("section settings-about"), "{about}");
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_new_version_waits_while_someone_is_not_to_be_disturbed(pool: PgPool) {
    with_trial(pool, ("v99.0.0", SIGNED), "", true, None, |trial| {
        let card = |ui: &mut Ui| ui.shows("Group", "Loomis 99.0.0 is out");
        trial.ui.until("the card", card);
        trial.later();
        trial.ui.keys("q 1");
        trial.ui.until("no card", |ui| !card(ui));
        trial.open_about();
        assert!(
            trial.ui.shows("Status", "99.0.0"),
            "{:#?}",
            trial.ui.nodes()
        );
        trial.ui.keys("escape q a");
        trial.ui.until("the card again", card);
    })
    .await;
}

#[cfg(windows)]
#[sqlx::test(migrations = "../../migrations")]
async fn a_new_version_is_put_in_now_or_later(pool: PgPool) {
    with_trial(pool, ("v99.0.0", SIGNED), KEY, true, None, |trial| {
        let asks = |ui: &mut Ui| ui.shows("Dialog", "Loomis 99.0.0 is ready");
        trial.ui.until("the question", asks);
        assert!(trial.ui.shows("Label", "You have 0.6.0."));
        // Enter or a space by accident does not close Loomis.
        assert_eq!(trial.ui.focused(), "Later");
        trial.ui.keys("tab");
        assert_eq!(trial.ui.focused(), "Update now");
        trial.ui.keys("tab");
        assert_eq!(trial.ui.focused(), "What\u{2019}s new");
        // Esc puts it off like the button does. The card stays, and the next look does not ask.
        trial.ui.keys("escape");
        assert!(!asks(&mut trial.ui));
        let kept = std::fs::read_to_string(trial.dir.join("update-later")).unwrap();
        assert_eq!(kept, "99.0.0");
        assert!(trial.ui.shows("Button", "Restart"));
        trial.look();
        trial.until_news("it again", |news| matches!(news, News::Ready { .. }));
        assert!(!asks(&mut trial.ui));
        // Whoever asks is asked back at once, and Now starts nothing that was changed.
        trial.ui.keys("g u");
        trial.ui.until("the question again", asks);
        assert!(trial.ui.shows("Status", "Loomis 99.0.0 is ready"));
        let file = trial.dir.join("update/Loomis-Setup-99.0.0.exe");
        trial.ui.until("the file to be let go", |_| {
            std::fs::write(&file, "harmful").is_ok()
        });
        trial.ui.click("confirm-yes");
        trial.ui.until("why", |ui| {
            ui.cx.run_until_parked();
            ui.shows(
                "Alert",
                "Loomis could not update: the download is not the file",
            )
        });
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_version_put_off_before_a_restart_is_not_asked_about(pool: PgPool) {
    let left = Some(("update-later", "99.0.0", Duration::from_hours(23)));
    with_trial(pool, ("v99.0.0", SIGNED), "", true, left, |trial| {
        trial.until_news("it", |news| matches!(news, News::Out { .. }));
        assert!(trial.ui.shows("Group", "Loomis 99.0.0 is out"));
        assert!(!trial.ui.shows("Button", "Later"));
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_day_later_it_asks_again(pool: PgPool) {
    let left = Some(("update-later", "99.0.0", Duration::from_hours(25)));
    with_trial(pool, ("v99.0.0", SIGNED), "", true, left, |trial| {
        let asks = |ui: &mut Ui| ui.shows("Dialog", "Loomis 99.0.0 is out");
        trial.ui.until("the question", asks);
        assert!(trial.ui.shows("Button", "Get it"));
        trial.later();
        // The question is over for a day.
        trial.look();
        trial.until_news("it again", |news| matches!(news, News::Out { .. }));
        assert!(!asks(&mut trial.ui));
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_new_version_does_not_cut_in(pool: PgPool) {
    with_trial(pool, ("v0.6.0", SIGNED), "", false, None, |trial| {
        let asks = |ui: &mut Ui| ui.shows("Dialog", "Loomis 99.0.0 is out");
        trial.ui.keys("ctrl-k");
        *trial.tag.lock().unwrap() = "v99.0.0";
        trial.look();
        trial.until_news("it", |news| matches!(news, News::Out { .. }));
        assert!(!asks(&mut trial.ui));
        trial.ui.keys("escape");
        // The next hour asks.
        trial.ui.wait(LOOK_EVERY.as_millis().try_into().unwrap());
        trial.ui.until("the question", asks);
    })
    .await;
}

/// `left/<profile>` with 99.0.0 in it, as a fetch before the restart left it.
#[cfg(windows)]
#[test]
fn what_was_fetched_goes_in_at_the_next_start_and_only_then() {
    let all = std::env::temp_dir().join(format!("loomis-start-{}", Uuid::now_v7()));
    let at = |profile: &str| {
        let dir = all.join(profile);
        std::fs::create_dir_all(dir.join("update")).unwrap();
        std::fs::write(dir.join("update/Loomis-Setup-99.0.0.exe"), "not a program").unwrap();
        std::fs::write(dir.join("update/Loomis-Setup-99.0.0.txt"), SIGNED).unwrap();
        dir
    };
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let _inside = runtime.enter();
    let new = Updates::at("http://127.0.0.1:9", KEY, "0.6.0".parse().unwrap()).unwrap();
    let start = |dir: &PathBuf| crate::updates::at_start(&new, dir).map(|(it, _)| it.version());

    let dir = at("default");
    std::fs::write(dir.join("updates-off"), "").unwrap();
    assert_eq!(start(&dir), None, "a person turned it off");
    std::fs::remove_file(dir.join("updates-off")).unwrap();

    // Loomis runs with another profile: the installer would close it.
    let other = std::fs::File::create(at("other").join("lock")).unwrap();
    other.try_lock().unwrap();
    assert_eq!(start(&dir), None, "another one is open");
    drop(other);

    assert_eq!(start(&dir), Some("99.0.0".parse().unwrap()));
    assert_eq!(
        start(&dir),
        None,
        "one that failed is not tried at every start"
    );

    let forged = at("forged");
    std::fs::write(forged.join("update/Loomis-Setup-99.0.0.exe"), "harmful").unwrap();
    assert_eq!(start(&forged), None, "not what was signed");
    std::fs::remove_dir_all(all).unwrap();
}
