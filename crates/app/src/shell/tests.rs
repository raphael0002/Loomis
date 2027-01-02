use std::sync::Arc;

use client::{Auth, Connection, TokenStore};
use sqlx::PgPool;
use tokio::runtime::Handle;
use uuid::Uuid;

use super::*;
use crate::tests::{Ui, World, app};

const NAME: &str = "default@test";

/// A profile in a fresh folder whose token store is shared with the test through `creds`.
fn profile(world: &World, runtime: Handle) -> (Profile, Arc<keyring_core::CredentialStore>) {
    let creds: Arc<keyring_core::CredentialStore> = keyring_core::mock::Store::new().unwrap();
    let dir = std::env::temp_dir().join(format!("loomis-shell-{}", Uuid::now_v7()));
    std::fs::create_dir_all(&dir).unwrap();
    let server = format!("http://{}", world.server);
    let profile = Profile {
        name: "default".into(),
        store: Arc::clone(&creds),
        auth: Auth::new(&server).unwrap(),
        tokens: TokenStore::new(&creds, NAME).unwrap(),
        github: TokenStore::new(&creds, "github").unwrap(),
        server,
        dir,
        runtime,
    };
    (profile, creds)
}

fn last(world: &World) -> LastSession {
    LastSession {
        workspace: world.workspace,
        user: world.owner,
        workspace_name: "Acme".into(),
        user_name: "Ada Lovelace".into(),
    }
}

fn open(profile: Profile) -> Ui<Shell> {
    let mut app = app();
    let root = app.add_window(|window, cx| Shell::new(profile, window, cx));
    Ui::wrap(app, root)
}

fn connection(ui: &mut Ui<Shell>) -> Option<Connection> {
    ui.root
        .read_with(&ui.app, |shell, cx| match &shell.screen {
            Screen::Ready { workspace, .. } => {
                Some(workspace.read(cx).engine().watch().borrow().connection)
            }
            Screen::SignIn { .. } => None,
        })
        .unwrap()
}

fn cache(ui: &mut Ui<Shell>) -> Option<PathBuf> {
    ui.root
        .read_with(&ui.app, |shell, _| match &shell.screen {
            Screen::Ready { cache, .. } => Some(cache.clone()),
            Screen::SignIn { .. } => None,
        })
        .unwrap()
}

#[sqlx::test(migrations = "../../migrations")]
async fn first_start_asks_to_sign_in(pool: PgPool) {
    let world = World::start(pool).await;
    let (profile, _) = profile(&world, Handle::current());
    tokio::task::spawn_blocking(move || {
        let ui = &mut open(profile);
        assert!(ui.shows("Heading", "Sign in to your workspace"));
        assert_eq!(ui.focused(), "Continue with Google");
        // `SignIn.dc.html:75-76, 139`: a 380 px form, and the panel beside it, 16 px from the edges.
        let (button, panel) = (ui.bounds("sign-in-google"), ui.bounds("showcase"));
        let window = ui.cx.update(|window, _| window.viewport_size());
        assert_eq!(button.size, gpui::size(px(380.), px(44.)));
        assert!(button.right() < panel.left(), "{button:?} {panel:?}");
        assert_eq!(panel.size.width, px(660.));
        assert_eq!(panel.right(), window.width - px(16.));
        assert_eq!(panel.top(), px(crate::chrome::HEIGHT + 16.));
        assert_eq!(panel.bottom(), window.height - px(16.));
        // Under the form in a narrow window, it leaves no empty strip beside it.
        for width in [820., 420.] {
            ui.cx
                .simulate_resize(gpui::size(gpui::px(width), window.height));
            let (button, panel) = (ui.bounds("sign-in-google"), ui.bounds("showcase"));
            assert!(panel.top() > button.bottom(), "{button:?} {panel:?}");
            assert_eq!(panel.left(), px(16.));
            assert_eq!(panel.right(), px(width - 16.));
        }
        ui.cx.simulate_resize(window);
        // The theme switches before sign-in too, by its button's shortcut.
        let dark = ui.shows("Button", "Switch to light theme");
        ui.switch_theme();
        let next = if dark {
            "Switch to dark theme"
        } else {
            "Switch to light theme"
        };
        assert!(ui.shows("Button", next), "{:#?}", ui.nodes());
        assert_eq!(ui.focused(), "Continue with Google");
        ui.keys("shift-tab");
        assert_eq!(ui.focused(), next, "the theme button takes Tab");
        ui.keys("tab");
        assert_eq!(ui.focused(), "Continue with Google");
    })
    .await
    .unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_returning_user_starts_from_the_cache_then_signs_in_quietly(pool: PgPool) {
    let world = World::start(pool).await;
    let access = world.token(world.owner).await;
    let (profile, creds) = profile(&world, Handle::current());
    last(&world).save(&profile.dir).unwrap();
    profile.tokens.save(&format!("{access}-refresh")).unwrap();
    tokio::task::spawn_blocking(move || {
        let ui = &mut open(profile);
        assert!(
            ui.shows("Button", "Acme settings"),
            "workspace before any network"
        );
        ui.until("the refreshed token to connect", |ui| {
            connection(ui) == Some(Connection::Online)
        });
        let stored = TokenStore::new(&creds, NAME).unwrap().load().unwrap();
        assert!(
            stored.is_some_and(|t| t != format!("{access}-refresh")),
            "rotated and kept"
        );
    })
    .await
    .unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn sign_out_leaves_nothing_behind(pool: PgPool) {
    let world = World::start(pool).await;
    let access = world.token(world.owner).await;
    let (profile, creds) = profile(&world, Handle::current());
    let dir = profile.dir.clone();
    last(&world).save(&dir).unwrap();
    profile.tokens.save(&format!("{access}-refresh")).unwrap();
    tokio::task::spawn_blocking(move || {
        let ui = &mut open(profile);
        ui.until("online", |ui| connection(ui) == Some(Connection::Online));
        let cache = cache(ui).unwrap();
        assert!(cache.exists());
        ui.root
            .update(&mut ui.app, |shell, window, cx| {
                shell.sign_out(None, window, cx);
            })
            .unwrap();
        ui.until("the cache to be deleted", |_| !cache.exists());
        assert!(
            TokenStore::new(&creds, NAME)
                .unwrap()
                .load()
                .unwrap()
                .is_none()
        );
        assert!(!dir.join("last").exists());
        assert_eq!(ui.focused(), "Continue with Google");
    })
    .await
    .unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_session_the_server_ended_returns_to_sign_in(pool: PgPool) {
    let world = World::start(pool).await;
    let (profile, creds) = profile(&world, Handle::current());
    last(&world).save(&profile.dir).unwrap();
    profile.tokens.save("revoked").unwrap();
    tokio::task::spawn_blocking(move || {
        let ui = &mut open(profile);
        ui.until("the refusal", |ui| ui.shows("Alert", "Your session ended"));
        assert_eq!(ui.focused(), "Continue with Google");
        assert!(
            TokenStore::new(&creds, NAME)
                .unwrap()
                .load()
                .unwrap()
                .is_none()
        );
    })
    .await
    .unwrap();
}

/// Changes made before the server ended the session go out when the same person signs in again.
#[sqlx::test(migrations = "../../migrations")]
async fn unsent_changes_wait_for_the_same_person(pool: PgPool) {
    let world = World::start(pool.clone()).await;
    let access = world.token(world.owner).await;
    let (first, creds) = profile(&world, Handle::current());
    let dir = first.dir.clone();
    last(&world).save(&dir).unwrap();
    first.tokens.save("revoked").unwrap();
    let workspace = world.workspace;
    let path = cache_path(&dir, &first.server, workspace, world.owner);
    let config = Config {
        server: first.server.clone(),
        workspace: world.workspace,
        user: world.owner,
        token: String::new(),
    };
    tokio::task::spawn_blocking(move || {
        let engine = Engine::start(config, Cache::open(&path).unwrap()).unwrap();
        engine
            .mutate(protocol::Op::CreateProject {
                id: domain::ProjectId::from_uuid(Uuid::now_v7()),
                key: "OFF".into(),
                name: "Offline".into(),
                color: "#5B5BD6".into(),
                visibility: domain::Visibility::Public,
                states: Vec::new(),
            })
            .unwrap();
        drop(engine);

        let again = Profile {
            name: first.name.clone(),
            store: Arc::clone(&creds),
            auth: Auth::new(&first.server).unwrap(),
            tokens: TokenStore::new(&creds, NAME).unwrap(),
            github: TokenStore::new(&creds, "github").unwrap(),
            server: first.server.clone(),
            dir: dir.clone(),
            runtime: first.runtime.clone(),
        };
        {
            let ui = &mut open(first);
            ui.until("the end of the session", |ui| {
                ui.shows("Alert", "Your session ended")
            });
            assert!(
                ui.shows("Alert", "1 change is kept on this computer"),
                "{:#?}",
                ui.nodes()
            );
            assert!(!ui.shows("Alert", "discarded"));
            ui.until("the sign-in to be forgotten", |_| {
                again.tokens.load().unwrap().is_none()
            });
        }
        assert!(path.exists());

        last(&world).save(&dir).unwrap();
        again.tokens.save(&format!("{access}-refresh")).unwrap();
        let ui = &mut open(again);
        ui.until("online", |ui| connection(ui) == Some(Connection::Online));
        ui.until("the change to arrive", |ui| {
            match &ui.root.read_with(&ui.app, |shell, cx| match &shell.screen {
                Screen::Ready { workspace, .. } => workspace.read(cx).engine().model().waiting(),
                Screen::SignIn { .. } => usize::MAX,
            }) {
                Ok(waiting) => *waiting == 0,
                Err(_) => false,
            }
        });
    })
    .await
    .unwrap();
    let mut tx = pool.begin().await.unwrap();
    sqlx::query("SELECT set_config('app.workspace_id', $1, true)")
        .bind(workspace.to_string())
        .execute(&mut *tx)
        .await
        .unwrap();
    let arrived: i64 = sqlx::query_scalar("SELECT count(*) FROM projects WHERE key = 'OFF'")
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    assert_eq!(arrived, 1);
}

/// A workspace that asks for another sign-in says so with the way to it, and what was not sent stays.
#[sqlx::test(migrations = "../../migrations")]
async fn a_workspace_that_asks_for_another_sign_in_keeps_what_was_not_sent(pool: PgPool) {
    let world = World::start(pool.clone()).await;
    let access = world.token(world.owner).await;
    let user = world.owner;
    let (profile, creds) = profile(&world, Handle::current());
    last(&world).save(&profile.dir).unwrap();
    profile.tokens.save(&format!("{access}-refresh")).unwrap();
    let path = left(&profile, world.workspace, world.owner, true);
    let workspace = world.workspace;
    let mut tx = pool.begin().await.unwrap();
    sqlx::query("SELECT set_config('app.workspace_id', $1, true)")
        .bind(workspace.to_string())
        .execute(&mut *tx)
        .await
        .unwrap();
    sqlx::query("UPDATE workspaces SET signed_out_at = clock_timestamp() WHERE id = $1")
        .bind(workspace.as_uuid())
        .execute(&mut *tx)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    tokio::task::spawn_blocking(move || {
        let ui = &mut open(profile);
        ui.until("the question", |ui| {
            ui.shows("Status", "This workspace asks you to sign in again.")
        });
        assert!(
            ui.shows("Status", "1 change waiting to sync"),
            "{:#?}",
            ui.nodes()
        );
        ui.click("strip-sign-in");
        ui.until("the sign-in", |ui| {
            ui.shows("Alert", "1 change is kept on this computer")
        });
        assert_eq!(ui.focused(), "Continue with Google");
        let tokens = TokenStore::new(&creds, NAME).unwrap();
        ui.until("the sign-in to be forgotten", |_| {
            tokens.load().unwrap().is_none()
        });
        let config = Config {
            server: "http://127.0.0.1:9".into(),
            workspace,
            user,
            token: String::new(),
        };
        let seal = Seal::of(&creds, "default").unwrap();
        let cache = Cache::open(&path).unwrap().sealed(seal).unwrap();
        let mut engine = Engine::start(config, cache).unwrap();
        assert_eq!(engine.model().waiting(), 1);
        assert!(!engine.take_lost());
    })
    .await
    .unwrap();
}

#[test]
fn only_https_or_this_machine_opens_in_the_browser() {
    assert!(browsable(
        "https://accounts.google.com/o/oauth2/v2/auth?x=1"
    ));
    assert!(browsable("http://127.0.0.1:8090/authorize"));
    assert!(browsable("http://[::1]:8090/authorize"));
    for url in [
        "http://example.com/",
        "http://127.0.0.1.evil.com/",
        "file:///C:/Windows/System32/calc.exe",
        "C:\\Windows\\System32\\calc.exe",
        "-n",
        "javascript:alert(1)",
        // Userinfo hides the real host: these go to evil.com, not this machine.
        "http://127.0.0.1:@evil.com/",
        "http://127.0.0.1:80@evil.com/",
        "https://accounts.google.com@evil.com/",
        "http://[::1]:x/",
        "http://127.0.0.1:8090/a b",
        "https://",
    ] {
        assert!(!browsable(url), "{url}");
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_sign_in_screen_offers_each_provider_the_server_has(pool: PgPool) {
    let (workspace, owner) = server::bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let providers = [
        server::OidcProvider::google("g".into(), "s".into()),
        server::OidcProvider::microsoft("m".into(), None, "common"),
    ];
    tokio::spawn(server::serve(
        listener,
        pool.clone(),
        providers,
        None,
        None,
        std::future::pending(),
    ));
    let world = World {
        server: address,
        workspace,
        owner,
        pool,
    };
    let (profile, _) = profile(&world, Handle::current());
    tokio::task::spawn_blocking(move || {
        let ui = &mut open(profile);
        ui.until("the Microsoft button", |ui| {
            ui.shows("Button", "Continue with Microsoft")
        });
        assert!(ui.shows("Button", "Continue with Google"));
        assert_eq!(
            ui.focused(),
            "Continue with Google",
            "the default stays first"
        );
    })
    .await
    .unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_server_address_is_changed_and_remembered(pool: PgPool) {
    let world = World::start(pool).await;
    let (mut profile, _) = profile(&world, Handle::current());
    let (live, dir) = (profile.server.clone(), profile.dir.clone());
    // A port nothing listens on.
    let spare = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let dead = format!("http://{}", spare.local_addr().unwrap());
    drop(spare);
    profile.auth = Auth::new(&dead).unwrap();
    profile.server.clone_from(&dead);
    tokio::task::spawn_blocking(move || {
        let ui = &mut open(profile);
        ui.until("the reason", |ui| {
            ui.shows("Alert", &format!("No answer from {dead}"))
        });
        ui.click("change-server");
        assert_eq!(ui.focused(), "Server address");
        ui.keys("escape");
        assert!(
            ui.shows("Label", &format!("Server: {dead}")),
            "Esc keeps it"
        );

        // The way back to the hosted server fills the field; nothing is asked before Save.
        ui.click("change-server");
        ui.click("hosted-server");
        assert_eq!(ui.focused(), "Server address");
        let typed = ui.root.read_with(&ui.app, |shell, cx| {
            let field = shell.server.as_ref().unwrap();
            field.input.read(cx).value().to_string()
        });
        assert_eq!(typed.unwrap(), client::HOSTED_SERVER);
        ui.keys("escape");

        // A sign-in under way belongs to the server it started on.
        ui.click("change-server");
        ui.click("sign-in-google");
        assert!(
            !ui.shows("TextInput", "Server address"),
            "{:#?}",
            ui.nodes()
        );
        ui.until("the attempt to fail", |ui| {
            ui.shows("Alert", "cannot reach")
        });
        assert!(ui.shows("Label", &format!("Server: {dead}")));

        ui.click("change-server");
        ui.keys("ctrl-a");
        ui.type_text("http://loomis.example.com");
        ui.keys("enter");
        assert!(
            ui.shows("Alert", "is not a server Loomis can use"),
            "{:#?}",
            ui.nodes()
        );
        assert_eq!(crate::paths::saved_server(&dir), None);

        ui.keys("ctrl-a");
        ui.type_text(live.trim_start_matches("http://"));
        ui.click("save-server");
        assert!(ui.shows("Label", &format!("Server: {live}")));
        assert!(!ui.shows("Alert", "No answer"), "{:#?}", ui.nodes());
        assert_eq!(crate::paths::saved_server(&dir), Some(live));
        std::fs::remove_dir_all(dir).unwrap();
    })
    .await
    .unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_sign_in_under_way_can_be_given_up(pool: PgPool) {
    let world = World::start(pool).await;
    let (mut profile, _) = profile(&world, Handle::current());
    // It takes the connection and never answers, as a person who never comes back.
    let silent = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", silent.local_addr().unwrap());
    profile.auth = Auth::new(&address).unwrap();
    profile.server = address;
    tokio::task::spawn_blocking(move || {
        let ui = &mut open(profile);
        ui.click("sign-in-google");
        assert!(
            ui.shows("Heading", "Finish in your browser"),
            "{:#?}",
            ui.nodes()
        );
        assert!(ui.shows("Status", "Waiting for Google…"));
        assert!(!ui.shows("Button", "Continue with"));
        assert_eq!(ui.focused(), "Use a different method");

        ui.press("enter");
        assert!(ui.shows("Heading", "Sign in to your workspace"));
        assert_eq!(ui.focused(), "Continue with Google");
        // The server hangs up: only the question about its providers is left to notice.
        drop(silent);
        ui.until("the other request to fail", |ui| {
            ui.shows("Alert", "No answer from")
        });
        assert!(
            !ui.shows("Alert", "cannot reach"),
            "the sign-in given up says nothing: {:#?}",
            ui.nodes()
        );

        ui.click("sign-in-google");
        ui.until("a new attempt to fail", |ui| {
            ui.shows("Alert", "cannot reach")
        });
        assert_eq!(ui.focused(), "Continue with Google");
    })
    .await
    .unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_new_workspace_opens_and_the_old_one_is_a_press_away(pool: PgPool) {
    let world = World::start(pool).await;
    let access = world.token(world.owner).await;
    let (profile, _creds) = profile(&world, Handle::current());
    let dir = profile.dir.clone();
    last(&world).save(&dir).unwrap();
    profile.tokens.save(&format!("{access}-refresh")).unwrap();
    let acme = world.workspace;
    tokio::task::spawn_blocking(move || {
        let ui = &mut open(profile);
        let online = |ui: &mut Ui<Shell>| connection(ui) == Some(Connection::Online);
        let dark = |ui: &mut Ui<Shell>| {
            ui.root
                .read_with(&ui.app, |shell, cx| match &shell.screen {
                    Screen::Ready { workspace, .. } => workspace.read(cx).prefs().dark(),
                    Screen::SignIn { .. } => None,
                })
                .unwrap()
        };
        ui.until("the first connection", online);
        ui.switch_theme();
        let look = dark(ui);
        assert!(look.is_some());

        ui.click("create-workspace");
        ui.type_text("  Client portal ");
        ui.keys("enter");
        ui.until("the new workspace", |ui| {
            ui.shows("Button", "Client portal settings")
        });
        // The list may still be on its way when the old workspace is left at once.
        ui.until("the old one in the list", |ui| {
            ui.shows("RadioButton", "Acme")
        });
        assert!(ui.shows("RadioButton", "Client portal"));
        assert_eq!(dark(ui), look, "the theme belongs to the computer");
        ui.until("the new workspace to connect", online);
        let kept = LastSession::load(&dir).unwrap();
        assert_eq!(kept.workspace_name, "Client portal");

        // Back by the title bar's menu.
        ui.click("workspace-switcher");
        assert_eq!(ui.focused(), "Client portal, current");
        ui.click(&format!("menu-workspace-{acme}"));
        ui.until("Acme again", |ui| ui.shows("Button", "Acme settings"));
        ui.until("Acme to connect", online);
        assert_eq!(LastSession::load(&dir).unwrap().workspace, acme);
        std::fs::remove_dir_all(&dir).ok();
    })
    .await
    .unwrap();
}

/// A task called WEB-1 "Fix login" in the world's workspace.
async fn one_task(world: &World) {
    let token = world.token(world.owner).await;
    let (server, workspace, owner) = (world.server, world.workspace, world.owner);
    tokio::task::spawn_blocking(move || {
        let ui = &mut Ui::open(server, workspace, owner, &token);
        ui.until("the members", |ui| {
            let some = |root: &crate::views::Workspace, _: &gpui::App| {
                root.engine().model().members().next().is_some()
            };
            ui.online() && ui.root.read_with(&ui.app, some).unwrap()
        });
        ui.keys("ctrl-shift-n");
        ui.type_text("Website");
        ui.keys("enter");
        ui.until("the project's states", |ui| ui.shows("Button", "New task"));
        ui.bulk_issues("Website", 1);
        ui.until("saved", |ui| ui.pending() == 0);
    })
    .await
    .unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_link_from_an_email_opens_its_page_in_its_workspace(pool: PgPool) {
    let world = World::start(pool).await;
    one_task(&world).await;
    let access = world.token(world.owner).await;
    let (profile, _creds) = profile(&world, Handle::current());
    let dir = profile.dir.clone();
    last(&world).save(&dir).unwrap();
    profile.tokens.save(&format!("{access}-refresh")).unwrap();
    let acme = world.workspace;
    tokio::task::spawn_blocking(move || {
        let mut app = app();
        let folder = dir.clone();
        let root = app.add_window(|window, cx| {
            Shell::watch_links(folder, window, cx);
            Shell::new(profile, window, cx)
        });
        let ui = &mut Ui::wrap(app, root);
        let follow = |ui: &mut Ui<Shell>, workspace: &str, what: &str| {
            links::leave(&dir, &format!("loomis://open/{workspace}/{what}")).unwrap();
            ui.cx.executor().advance_clock(links::EVERY * 2);
        };
        let acme = acme.to_string();
        // Before the app is connected the link waits for it.
        follow(ui, &acme, "WEB-1");
        ui.until("the task", |ui| ui.shows("Dialog", "WEB-1"));
        follow(ui, &acme, "chat");
        ui.until("the messages", |ui| ui.shows("Region", "Chat"));
        follow(ui, &acme, "timesheet");
        ui.until("the timesheet", |ui| ui.shows("Region", "Timesheet"));
        follow(ui, &acme, "WEB-99");
        let look = |ui: &mut Ui<Shell>| ui.cx.executor().advance_clock(links::EVERY);
        assert!(!ui.shows("Alert", "WEB-99"), "it may still be on its way");
        ui.until("the word", |ui| {
            look(ui);
            ui.shows("Alert", "WEB-99 is archived")
        });

        ui.click("create-workspace");
        ui.type_text("Client portal");
        ui.keys("enter");
        ui.until("the new workspace", |ui| {
            ui.shows("Button", "Client portal settings")
        });
        follow(ui, &acme, "WEB-1");
        ui.until("Acme again", |ui| ui.shows("Button", "Acme settings"));
        ui.until("its task", |ui| ui.shows("Dialog", "WEB-1"));
        follow(ui, &Uuid::now_v7().to_string(), "inbox");
        ui.until("the refusal", |ui| {
            look(ui);
            ui.shows("Alert", "a workspace you are not in")
        });
        std::fs::remove_dir_all(&dir).ok();
    })
    .await
    .unwrap();
}

#[test]
fn whoever_was_shut_out_is_told_from_where_and_why() {
    assert!(no_place(&[]).contains("not in a workspace yet"));
    let closed = |banned, until_ms, reason: &str| ClosedWorkspace {
        id: domain::WorkspaceId::from_uuid(Uuid::now_v7()),
        name: "Acme".to_owned(),
        banned,
        until_ms,
        reason: reason.to_owned(),
    };
    assert_eq!(
        no_place(&[closed(false, None, "")]),
        "You are suspended from Acme."
    );
    let until = client::now_ms() + domain::TIME_OUTS_MS[4];
    let why = no_place(&[closed(true, Some(until), "Spam")]);
    assert!(why.starts_with("You are banned from Acme until "), "{why}");
    assert!(why.ends_with(". \u{201c}Spam\u{201d}"), "{why}");
}

fn in_front(ui: &mut Ui<Shell>) -> bool {
    ui.cx.run_until_parked();
    ui.cx.update(|window, _| window.is_window_active())
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_finished_sign_in_brings_the_window_to_the_front(pool: PgPool) {
    let world = World::start(pool).await;
    let access = world.token(world.owner).await;
    let (profile, _creds) = profile(&world, Handle::current());
    let me = profile.auth.me(&access).await.unwrap();
    tokio::task::spawn_blocking(move || {
        let ui = &mut open(profile);
        ui.cx.deactivate_window();
        let ends = |ui: &mut Ui<Shell>, result| {
            ui.root
                .update(&mut ui.app, |shell, window, cx| {
                    shell.signed_in(result, window, cx);
                })
                .unwrap();
        };
        ends(ui, Err("Sign-in timed out. Try again.".into()));
        assert!(!in_front(ui), "nothing to see there yet");
        let tokens = Tokens {
            user: me.user,
            refresh_token: format!("{access}-refresh"),
            access_token: access,
            access_expires_in: 900,
        };
        ends(ui, Ok((tokens, me)));
        assert!(in_front(ui));
        ui.until("the first connection", |ui| {
            connection(ui) == Some(Connection::Online)
        });
    })
    .await
    .unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_pages_button_brings_the_window_to_the_front_and_nothing_else(pool: PgPool) {
    let world = World::start(pool).await;
    let (profile, _) = profile(&world, Handle::current());
    let dir = profile.dir.clone();
    tokio::task::spawn_blocking(move || {
        let mut app = app();
        let folder = dir.clone();
        let root = app.add_window(|window, cx| {
            Shell::watch_links(folder, window, cx);
            Shell::new(profile, window, cx)
        });
        let ui = &mut Ui::wrap(app, root);
        // Twice: looking for links goes on after the first.
        for _ in 0..2 {
            ui.cx.deactivate_window();
            assert!(!in_front(ui));
            links::leave(&dir, "loomis://open").unwrap();
            ui.until("the window", |ui| {
                ui.cx.executor().advance_clock(links::EVERY);
                in_front(ui)
            });
        }
        assert!(ui.shows("Heading", "Sign in to your workspace"));
        std::fs::remove_dir_all(&dir).ok();
    })
    .await
    .unwrap();
}

/// A bare name would be looked for beside Loomis first.
#[cfg(windows)]
#[test]
fn the_browser_is_opened_with_the_program_of_windows_itself() {
    let program = rundll32();
    assert!(program.is_absolute() && program.is_file(), "{program:?}");
    let folder = program.parent().unwrap();
    assert!(folder.join("kernel32.dll").is_file(), "{program:?}");
}

/// A cache of `workspace` as `user` leaves it, with a change that waits when `unsent`.
fn left(
    profile: &Profile,
    workspace: domain::WorkspaceId,
    user: domain::UserId,
    unsent: bool,
) -> PathBuf {
    let path = cache_path(&profile.dir, &profile.server, workspace, user);
    let config = Config {
        server: "http://127.0.0.1:9".into(),
        workspace,
        user,
        token: String::new(),
    };
    let engine = Engine::start(config, Cache::open(&path).unwrap()).unwrap();
    if unsent {
        engine
            .mutate(protocol::Op::CreateProject {
                id: domain::ProjectId::from_uuid(Uuid::now_v7()),
                key: "OFF".into(),
                name: "Offline".into(),
                color: "#5B5BD6".into(),
                visibility: domain::Visibility::Public,
                states: Vec::new(),
            })
            .unwrap();
    }
    drop(engine);
    drop(Prefs::open(&prefs_path(&path)).unwrap());
    assert!(path.exists() && prefs_path(&path).exists());
    path
}

fn sign_out(ui: &mut Ui<Shell>) {
    ui.root
        .update(&mut ui.app, |shell, window, cx| {
            shell.sign_out(None, window, cx);
        })
        .unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn sign_out_takes_every_workspace_and_the_github_sign_in_along(pool: PgPool) {
    let world = World::start(pool).await;
    let access = world.token(world.owner).await;
    let (profile, creds) = profile(&world, Handle::current());
    last(&world).save(&profile.dir).unwrap();
    profile.tokens.save(&format!("{access}-refresh")).unwrap();
    profile.github.save("gho_ada").unwrap();
    let owner = world.owner;
    tokio::task::spawn_blocking(move || {
        let other = || domain::WorkspaceId::from_uuid(Uuid::now_v7());
        let sent = left(&profile, other(), owner, false);
        let waiting = left(&profile, other(), owner, true);
        let somebody = domain::UserId::from_uuid(Uuid::now_v7());
        let theirs = left(&profile, other(), somebody, true);
        let before = std::fs::read(&theirs).unwrap();
        let ui = &mut open(profile);
        ui.until("online", |ui| connection(ui) == Some(Connection::Online));
        let cache = cache(ui).unwrap();
        sign_out(ui);
        ui.until("the caches to be deleted", |_| {
            !cache.exists() && !sent.exists()
        });
        let github = TokenStore::new(&creds, "github").unwrap();
        ui.until("GitHub to be forgotten", |_| {
            github.load().unwrap().is_none()
        });
        assert!(!prefs_path(&sent).exists());
        // What never reached the server stays, and what belongs to another person.
        assert!(waiting.exists());
        assert_eq!(std::fs::read(&theirs).unwrap(), before);
    })
    .await
    .unwrap();
}

/// Windows does not delete a file that is open.
#[cfg(windows)]
#[sqlx::test(migrations = "../../migrations")]
async fn a_sign_out_that_could_not_finish_says_so_and_goes_on_at_the_next_start(pool: PgPool) {
    let world = World::start(pool).await;
    let access = world.token(world.owner).await;
    let (first, creds) = profile(&world, Handle::current());
    let (dir, server, runtime) = (
        first.dir.clone(),
        first.server.clone(),
        first.runtime.clone(),
    );
    last(&world).save(&dir).unwrap();
    first.tokens.save(&format!("{access}-refresh")).unwrap();
    tokio::task::spawn_blocking(move || {
        let ui = &mut open(first);
        ui.until("online", |ui| connection(ui) == Some(Connection::Online));
        let cache = cache(ui).unwrap();
        let held = cache.with_extension("seen").join("opened");
        std::fs::create_dir_all(&held).unwrap();
        let held = held.join("offer.docx");
        std::fs::write(&held, "secret").unwrap();
        // As Word holds it.
        let word = {
            use std::os::windows::fs::OpenOptionsExt as _;
            std::fs::OpenOptions::new()
                .read(true)
                .share_mode(1)
                .open(&held)
                .unwrap()
        };
        sign_out(ui);
        for _ in 0..60 {
            ui.wait(50);
        }
        ui.until("the reason", |ui| ui.shows("Alert", "could not remove"));
        assert!(held.exists());
        drop(word);

        let again = Profile {
            name: "default".into(),
            store: Arc::clone(&creds),
            auth: Auth::new(&server).unwrap(),
            tokens: TokenStore::new(&creds, NAME).unwrap(),
            github: TokenStore::new(&creds, "github").unwrap(),
            server,
            dir: dir.clone(),
            runtime,
        };
        let ui = &mut open(again);
        ui.until("the rest to go", |_| !held.exists());
        assert!(!cache.exists());
        assert!(!ui.shows("Alert", "could not remove"));
    })
    .await
    .unwrap();
}

/// A token an older version left behind is not the next person's.
#[sqlx::test(migrations = "../../migrations")]
async fn the_next_person_does_not_get_the_github_sign_in_of_the_last(pool: PgPool) {
    let world = World::start(pool).await;
    let somebody = domain::UserId::from_uuid(Uuid::now_v7());
    for (before, kept) in [
        (Some(world.owner), true),
        (Some(somebody), false),
        (None, false),
    ] {
        let access = world.token(world.owner).await;
        let (profile, creds) = profile(&world, Handle::current());
        profile.github.save("gho_before").unwrap();
        if let Some(user) = before {
            LastSession {
                user,
                ..last(&world)
            }
            .save(&profile.dir)
            .unwrap();
        }
        let tokens = Tokens {
            user: world.owner,
            access_token: access.clone(),
            access_expires_in: 3_600,
            refresh_token: format!("{access}-refresh"),
        };
        let me = Auth::new(&profile.server)
            .unwrap()
            .me(&access)
            .await
            .unwrap();
        tokio::task::spawn_blocking(move || {
            let ui = &mut open(profile);
            ui.root
                .update(&mut ui.app, |shell, window, cx| {
                    shell.signed_in(Ok((tokens, me)), window, cx);
                })
                .unwrap();
            ui.until("the workspace", |ui| cache(ui).is_some());
            let github = TokenStore::new(&creds, "github").unwrap();
            assert_eq!(github.load().unwrap().is_some(), kept, "{before:?}");
        })
        .await
        .unwrap();
    }
}
