use std::sync::{Arc, Mutex};

use axum::{
    Json, Router,
    extract::Path,
    http::{HeaderMap, StatusCode},
    routing::{get, patch, post},
};
use client::{Auth, GitHub, TokenStore};
use serde_json::{Value, json};
use sqlx::PgPool;
use tokio::{net::TcpListener, runtime::Handle};

use crate::{
    shell::Profile,
    tests::{Ui, World},
};

/// Every request a stand-in GitHub got, as "POST acme/web" or "PATCH 1 false".
type Seen = Arc<Mutex<Vec<String>>>;

/// A GitHub with two repos and the hooks added to them; only `good` is a valid token.
async fn fake(seen: Seen) -> String {
    let hooks: Arc<Mutex<Vec<Value>>> = Arc::default();
    let (added, listed) = (hooks.clone(), hooks);
    let (posts, patches, branches) = (seen.clone(), seen.clone(), seen);
    let app = Router::new()
        .route(
            "/login/device/code",
            post(|| async {
                Json(json!({
                    "device_code": "d", "user_code": "ABCD-1234", "interval": 60,
                    "verification_uri": "https://github.com/login/device", "expires_in": 900
                }))
            }),
        )
        .route(
            "/user/repos",
            get(|headers: HeaderMap| async move {
                if headers["authorization"] != "Bearer good" {
                    return Err(StatusCode::UNAUTHORIZED);
                }
                Ok(Json(json!([
                    { "full_name": "acme/web", "permissions": { "admin": true } },
                    { "full_name": "acme/theirs", "permissions": { "admin": false } },
                ])))
            }),
        )
        .route(
            "/repos/acme/web/hooks",
            post(move |Json(body): Json<Value>| async move {
                posts.lock().unwrap().push("POST acme/web".to_owned());
                added.lock().unwrap().push(body["config"].clone());
                StatusCode::CREATED
            })
            .get(move || async move {
                let hooks = listed.lock().unwrap();
                let rows: Vec<Value> = hooks
                    .iter()
                    .enumerate()
                    .map(|(at, config)| json!({ "id": at + 1, "config": config }))
                    .collect();
                Json(rows)
            }),
        )
        .route(
            "/repos/acme/web/hooks/{id}",
            patch(
                move |Path(id): Path<u64>, Json(body): Json<Value>| async move {
                    let line = format!("PATCH {id} {}", body["active"]);
                    patches.lock().unwrap().push(line);
                    StatusCode::OK
                },
            ),
        )
        .route(
            "/repos/acme/web",
            get(|| async { Json(json!({ "default_branch": "main" })) }),
        )
        .route(
            "/repos/acme/web/pulls",
            get(|| async {
                Json(json!([
                    { "number": 48, "title": "Add login", "state": "open" },
                    { "number": 47, "title": "Fix menu", "state": "closed", "merged_at": "2026-12-01" },
                ]))
            }),
        )
        .route(
            "/repos/acme/web/pulls/{number}",
            get(|Path(number): Path<u64>| async move {
                Json(json!({ "number": number, "title": "Trim the email", "state": "open", "draft": true }))
            }),
        )
        .route(
            "/repos/acme/web/branches",
            get(|| async { Json(json!([{ "name": "main" }])) }),
        )
        .route(
            "/repos/acme/web/git/ref/heads/main",
            get(|| async { Json(json!({ "object": { "sha": "abc" } })) }),
        )
        .route(
            "/repos/acme/web/git/refs",
            post(move |Json(body): Json<Value>| async move {
                let line = format!("BRANCH {}", body["ref"].as_str().unwrap());
                branches.lock().unwrap().push(line);
                StatusCode::CREATED
            }),
        );
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    base
}

/// Runs `test` on the GitHub page of a new project, on a device whose GitHub token is `token`.
async fn on_github(
    pool: PgPool,
    token: Option<&'static str>,
    test: impl FnOnce(&mut Ui, &Seen, &TokenStore) + Send + 'static,
) {
    let world = World::start(pool).await;
    let session = world.token(world.owner).await;
    let seen = Seen::default();
    let base = fake(seen.clone()).await;
    let runtime = Handle::current();
    tokio::task::spawn_blocking(move || {
        let creds: Arc<keyring_core::CredentialStore> = keyring_core::mock::Store::new().unwrap();
        let server = format!("http://{}", world.server);
        let store = TokenStore::new(&creds, "github").unwrap();
        if let Some(token) = token {
            store.save(token).unwrap();
        }
        let profile = Profile {
            name: "default".into(),
            store: Arc::clone(&creds),
            auth: Auth::new(&server).unwrap(),
            tokens: TokenStore::new(&creds, "default").unwrap(),
            github: TokenStore::new(&creds, "github").unwrap(),
            server,
            dir: std::env::temp_dir(),
            runtime,
        };
        let ui = &mut Ui::open(world.server, world.workspace, world.owner, &session);
        ui.until("online", Ui::online);
        ui.keys("ctrl-shift-n");
        ui.type_text("Website");
        ui.keys("enter");
        ui.until("saved", |ui| ui.pending() == 0);
        let github = GitHub::with_bases(&base, &base).unwrap();
        let root = ui.root;
        root.update(&mut ui.app, |workspace, window, cx| {
            workspace.attach_github_at(github, Arc::new(profile), window, cx);
        })
        .unwrap();
        ui.click("tree-Website-github");
        ui.click("git-tab-settings");
        test(ui, &seen, &store);
    })
    .await
    .unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_webhook_follows_connect_disconnect_and_undo(pool: PgPool) {
    on_github(pool, Some("good"), |ui, seen, _| {
        let saw = |seen: &Seen| seen.lock().unwrap().clone();
        ui.until("the repos", |ui| ui.shows("ListItem", "acme/web"));
        let root = ui.root;
        root.update(&mut ui.app, |workspace, _, cx| {
            let project = workspace.selected.unwrap();
            workspace.connect_and_hook(project, "acme/web", cx);
        })
        .unwrap();
        ui.until("the webhook", |ui| {
            ui.shows(
                "Alert",
                "Connected acme/web and added its webhook on GitHub.",
            )
        });
        assert_eq!(saw(seen), ["POST acme/web"]);

        ui.click("repo-disconnect");
        ui.confirm();
        ui.until("the disconnect", |ui| ui.pending() == 0);
        ui.keys("ctrl-z");
        ui.until("on again", |_| saw(seen).len() == 3);
        assert_eq!(saw(seen)[1..], ["PATCH 1 false", "PATCH 1 true"]);

        // An older webhook asks for fewer events. Opening the page asks for all, on or off as it is.
        ui.click("tree-Website-board");
        ui.click("tree-Website-github");
        ui.until("all events", |_| saw(seen).len() == 4);
        assert_eq!(saw(seen)[3], "PATCH 1 null");
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_server_only_this_computer_reaches_takes_no_repos(pool: PgPool) {
    on_github(pool, Some("good"), |ui, seen, _| {
        ui.until("the repos", |ui| ui.shows("ListItem", "acme/theirs"));
        assert!(
            ui.maybe_bounds("github-connect-acme/theirs").is_none(),
            "not an admin there"
        );
        ui.click("github-connect-acme/web");
        assert!(
            ui.shows("Alert", "GitHub cannot reach this Loomis server"),
            "{:#?}",
            ui.nodes()
        );
        assert!(!ui.shows("ListItem", "acme/web, connected"));
        assert!(seen.lock().unwrap().is_empty());
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_refused_github_sign_in_is_forgotten(pool: PgPool) {
    on_github(pool, Some("stale"), |ui, _, store| {
        ui.until("the refusal", |ui| {
            ui.shows("Alert", "Connect GitHub again")
        });
        assert_eq!(store.load().unwrap(), None);
        assert!(ui.maybe_bounds("github-sign-out").is_none());
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn waiting_for_the_code_can_be_cancelled(pool: PgPool) {
    on_github(pool, None, |ui, _, _| {
        let device = client::Device {
            device_code: "d".into(),
            user_code: "ABCD-1234".into(),
            verification_uri: "https://github.com/login/device".into(),
            interval: 60,
            expires_in: 900,
        };
        let root = ui.root;
        root.update(&mut ui.app, |workspace, _, cx| {
            workspace.set_link(super::Link::Waiting(device), cx);
        })
        .unwrap();
        ui.until("the code", |ui| ui.shows("Label", "Code ABCD-1234"));
        ui.click("github-cancel");
        assert!(
            ui.shows("Button", "Connect with GitHub"),
            "{:#?}",
            ui.nodes()
        );
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_webhook_job_left_without_a_sign_in_says_so(pool: PgPool) {
    on_github(pool, Some("good"), |ui, seen, _| {
        ui.until("the repos", |ui| ui.shows("ListItem", "acme/web"));
        let root = ui.root;
        root.update(&mut ui.app, |workspace, _, cx| {
            let project = workspace.selected.unwrap();
            workspace.connect_and_hook(project, "acme/web", cx);
            workspace.sign_out_of_github(cx);
        })
        .unwrap();
        ui.until("the reason", |ui| {
            ui.shows("Alert", "its webhook is missing")
        });
        let copied = ui.cx.read_from_clipboard().and_then(|item| item.text());
        assert!(copied.unwrap().contains("Payload URL"));
        assert!(seen.lock().unwrap().is_empty());
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_task_is_linked_by_hand_and_gets_a_branch(pool: PgPool) {
    on_github(pool, Some("good"), |ui, seen, _| {
        let root = ui.root;
        root.update(&mut ui.app, |workspace, _, cx| {
            let project = workspace.selected.unwrap();
            workspace.connect_named(project, "acme/web", cx);
        })
        .unwrap();
        ui.click("tree-Website-board");
        ui.click("layout-List");
        ui.until("the page", |ui| ui.shows("Button", "New task"));
        ui.keys("c");
        ui.type_text("Fix login");
        ui.press("enter");
        ui.until("the task", |ui| ui.shows("ListItem", "WEB-1 Fix login"));
        ui.keys("escape");
        ui.keys("j");
        ui.press("enter");
        ui.until("saved", |ui| ui.pending() == 0);

        // Found by a word of its title.
        ui.click("git-link");
        ui.until("the list", |ui| {
            ui.shows("ListBoxOption", "#48 Add login, Open")
        });
        assert!(ui.shows("ListBoxOption", "#47 Fix menu, Merged"));
        assert!(ui.shows("ListBoxOption", "main, Branch"));
        ui.type_text("login");
        ui.press("enter");
        assert!(
            ui.shows("Alert", "Linked #48 Add login."),
            "{:#?}",
            ui.nodes()
        );
        ui.until("saved", |ui| ui.pending() == 0);
        assert!(
            ui.shows("Link", "Pull request #48 Add login, Open"),
            "{:#?}",
            ui.nodes()
        );

        // By its address, with the title from GitHub. The popup hangs at the button, not at the
        // task's row behind the sheet.
        let button = ui.bounds("git-link");
        ui.click("git-link");
        let popup = ui.bounds("picker");
        assert!(
            popup.left() < button.right() && button.left() < popup.right(),
            "{popup:?} is not at {button:?}"
        );
        ui.type_text("https://github.com/acme/web/pull/50/files");
        ui.press("enter");
        ui.until("the draft", |ui| {
            ui.shows("Link", "Pull request #50 Trim the email, Draft")
        });
        ui.click("git-link");
        ui.type_text("https://github.com/acme/other/pull/1");
        ui.press("enter");
        assert!(
            ui.shows("Alert", "acme/other is not connected"),
            "{:#?}",
            ui.nodes()
        );

        ui.click("git-branch");
        ui.until("the branch", |ui| {
            ui.shows("Link", "Branch web-1-fix-login")
        });
        assert_eq!(*seen.lock().unwrap(), ["BRANCH refs/heads/web-1-fix-login"]);
        let copied = ui.cx.read_from_clipboard().and_then(|item| item.text());
        assert_eq!(copied.as_deref(), Some("web-1-fix-login"));
        ui.until("saved", |ui| ui.pending() == 0);

        // Unlinking asks first, and Undo brings it back.
        let unlink = |ui: &mut Ui| {
            let root = ui.root;
            let id = root
                .read_with(&ui.app, |workspace, _| {
                    let model = workspace.engine.model();
                    let task = model.issues().next().unwrap().id;
                    let links = model.git_links(task);
                    links.iter().find(|link| link.external == "48").unwrap().id
                })
                .unwrap();
            ui.click(&format!("git-unlink-{id}"));
        };
        // Tall, so that the row lies above the panel's foot.
        ui.cx
            .simulate_resize(gpui::size(gpui::px(1600.), gpui::px(1600.)));
        ui.cx.run_until_parked();
        unlink(ui);
        assert!(
            ui.shows("Dialog", "Unlink “#48 Add login”?"),
            "{:#?}",
            ui.nodes()
        );
        ui.confirm();
        ui.until("it to go", |ui| !ui.shows("Link", "Pull request #48"));
        ui.until("saved", |ui| ui.pending() == 0);
        ui.keys("ctrl-z");
        ui.until("it back", |ui| ui.shows("Link", "Pull request #48"));
    })
    .await;
}
