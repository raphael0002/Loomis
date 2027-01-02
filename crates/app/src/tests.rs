//! Shared by the view tests: a real server on PostgreSQL, a session, and a headless GPUI window
//! around a real `Engine`.
use std::{
    net::SocketAddr,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use client::{Cache, Config, Engine};
use domain::{UserId, WorkspaceId};
use gpui::{TestAppContext, VisualTestContext, WindowHandle};
use gpui_kit::Render;
use serde_json::Value;
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use tokio::net::TcpListener;
use uuid::Uuid;

use crate::views::{Workspace, bind_keys};

const WAIT: Duration = Duration::from_secs(30);

pub(crate) struct World {
    pub(crate) server: SocketAddr,
    pub(crate) workspace: WorkspaceId,
    pub(crate) owner: UserId,
    pub(crate) pool: PgPool,
}

impl World {
    pub(crate) async fn start(pool: PgPool) -> Self {
        Self::start_on(pool, None).await
    }

    /// On a server that offers calls, with an empty stand-in for `LiveKit`.
    pub(crate) async fn start_with_voice(pool: PgPool) -> Self {
        Self::start_with_people(pool, Arc::default()).await
    }

    /// The same with a stand-in that says that `people` are in every call.
    pub(crate) async fn start_with_people(pool: PgPool, people: Arc<Mutex<Vec<UserId>>>) -> Self {
        let nobody = axum::routing::post(async move || {
            let people = people.lock().unwrap().clone().into_iter();
            let people = people.map(|who| {
                let can = serde_json::json!({
                    "can_publish": true, "can_subscribe": true,
                    "can_publish_sources": ["MICROPHONE"],
                });
                serde_json::json!({ "identity": who.to_string(), "permission": can })
            });
            let people: Vec<_> = people.collect();
            axum::Json(serde_json::json!({ "participants": people }))
        });
        let app = axum::Router::new().fallback_service(nobody);
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let api = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await });
        let secret = "a secret of at least thirty-two characters";
        let livekit =
            server::LiveKit::new("wss://voice.example", &api, "test".into(), secret.into());
        Self::start_on(pool, livekit).await
    }

    async fn start_on(pool: PgPool, livekit: Option<server::LiveKit>) -> Self {
        let (workspace, owner) = server::bootstrap(&pool, "ada@example.com", "acme", "Acme")
            .await
            .unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let server = listener.local_addr().unwrap();
        tokio::spawn(server::serve(
            listener,
            pool.clone(),
            None,
            None,
            livekit,
            std::future::pending(),
        ));
        Self {
            server,
            workspace,
            owner,
            pool,
        }
    }

    /// A workspace member with `role`.
    pub(crate) async fn member(&self, role: &str) -> UserId {
        let user = Uuid::now_v7();
        sqlx::query("INSERT INTO users (id, email, name) VALUES ($1, $2, $3)")
            .bind(user)
            .bind(format!("{user}@example.com"))
            .bind(format!("{role} {user}"))
            .execute(&self.pool)
            .await
            .unwrap();
        let mut tx = self.pool.begin().await.unwrap();
        sqlx::query("SELECT set_config('app.workspace_id', $1, true)")
            .bind(self.workspace.to_string())
            .execute(&mut *tx)
            .await
            .unwrap();
        sqlx::query("INSERT INTO memberships (workspace_id, user_id, role) VALUES ($1, $2, $3)")
            .bind(self.workspace.as_uuid())
            .bind(user)
            .bind(role)
            .execute(&mut *tx)
            .await
            .unwrap();
        tx.commit().await.unwrap();
        UserId::from_uuid(user)
    }

    /// An access token for `user`, valid for an hour.
    pub(crate) async fn token(&self, user: UserId) -> String {
        let token = format!("token-{}", Uuid::now_v7());
        let hash = |t: &str| Sha256::digest(t.as_bytes()).to_vec();
        sqlx::query(
            "INSERT INTO sessions (id, user_id, access_hash, refresh_hash, access_expires_at, \
             refresh_expires_at) VALUES ($1, $2, $3, $4, now() + interval '1 hour', \
             now() + interval '1 day')",
        )
        .bind(Uuid::now_v7())
        .bind(user.as_uuid())
        .bind(hash(&token))
        .bind(hash(&format!("{token}-refresh")))
        .execute(&self.pool)
        .await
        .unwrap();
        token
    }
}

/// A headless window with `V` at its root, its accessibility tree switched on.
pub(crate) struct Ui<V: 'static = Workspace> {
    pub(crate) app: TestAppContext,
    pub(crate) cx: VisualTestContext,
    pub(crate) root: WindowHandle<V>,
    cache: Option<PathBuf>,
}

/// A headless app with the same setup as `main`.
pub(crate) fn app() -> TestAppContext {
    let app = TestAppContext::single();
    app.executor().allow_parking();
    app.update(|cx| {
        crate::theme::init(cx);
        bind_keys(cx);
        crate::theme::load_fonts(cx).unwrap();
    });
    app
}

impl<V: Render> Ui<V> {
    pub(crate) fn wrap(app: TestAppContext, root: WindowHandle<V>) -> Self {
        let mut cx = VisualTestContext::from_window(*root, &app);
        // Like a real window: focus-in and focus-out events only fire in an active one.
        cx.update(|window, _| window.activate_window());
        cx.simulate_accessibility_activation();
        cx.run_until_parked();
        Self {
            app,
            cx,
            root,
            cache: None,
        }
    }
}

impl Ui {
    /// Opens the workspace view against `server` (which may not be listening yet).
    pub(crate) fn open(
        server: SocketAddr,
        workspace: WorkspaceId,
        user: UserId,
        token: &str,
    ) -> Self {
        let cache = std::env::temp_dir().join(format!("loomis-app-{}.sqlite", Uuid::now_v7()));
        let engine = Engine::start(
            Config {
                server: format!("http://{server}"),
                workspace,
                user,
                token: token.to_owned(),
            },
            Cache::open(&cache).unwrap(),
        )
        .unwrap();
        let prefs = client::Prefs::open(&client::prefs_path(&cache)).unwrap();
        let mut app = app();
        let root = app.add_window(|window, cx| {
            Workspace::new(
                engine,
                prefs,
                "Acme".into(),
                "Ada Lovelace".into(),
                window,
                cx,
            )
        });
        let mut ui = Self::wrap(app, root);
        ui.cache = Some(cache);
        ui
    }
}

impl<V: 'static> Ui<V> {
    pub(crate) fn keys(&mut self, keys: &str) {
        self.cx.simulate_keystrokes(keys);
        self.cx.run_until_parked();
    }

    /// Switches the theme by its shortcut and lets the wave run to its end.
    pub(crate) fn switch_theme(&mut self) {
        self.keys("ctrl-shift-l");
        for _ in 0..4 {
            self.cx
                .executor()
                .advance_clock(std::time::Duration::from_millis(500));
            self.frame();
        }
    }

    /// Presses and releases `key`, as a real keyboard does: keyboard clicks fire on release.
    pub(crate) fn press(&mut self, key: &'static str) {
        self.cx.simulate_keystrokes(key);
        self.cx.simulate_event(gpui::KeyUpEvent {
            keystroke: gpui::Keystroke::parse(key).unwrap(),
        });
        self.cx.run_until_parked();
    }

    pub(crate) fn type_text(&mut self, text: &str) {
        self.cx.simulate_input(text);
        self.cx.run_until_parked();
    }

    /// The last frame's accessibility tree.
    pub(crate) fn tree(&mut self) -> Value {
        self.cx.run_until_parked();
        let json = self
            .cx
            .update(|window, _| window.debug_a11y_tree_json())
            .unwrap();
        serde_json::from_str(&json).unwrap()
    }

    /// (role, label) of every node.
    pub(crate) fn nodes(&mut self) -> Vec<(String, String)> {
        let tree = self.tree();
        tree["nodes"]
            .as_object()
            .unwrap()
            .values()
            .map(|node| {
                let aria = &node["aria"];
                (
                    aria["role"].as_str().unwrap_or_default().to_owned(),
                    aria["label"].as_str().unwrap_or_default().to_owned(),
                )
            })
            .collect()
    }

    /// True when a node with `role` has a label containing `text`.
    pub(crate) fn shows(&mut self, role: &str, text: &str) -> bool {
        self.nodes()
            .iter()
            .any(|(r, label)| r == role && label.contains(text))
    }

    /// Label of the focused node.
    pub(crate) fn focused(&mut self) -> String {
        let tree = self.tree();
        let Some(focus) = tree["gpui_focus"].as_str() else {
            return String::new();
        };
        tree["nodes"][focus]["aria"]["label"]
            .as_str()
            .unwrap_or_default()
            .to_owned()
    }

    /// Runs the UI until `done` holds; fails the test after `WAIT`.
    pub(crate) fn until(&mut self, what: &str, mut done: impl FnMut(&mut Self) -> bool) {
        let started = Instant::now();
        while !done(self) {
            assert!(
                started.elapsed() < WAIT,
                "timed out waiting for {what}: {:#?}",
                self.nodes()
            );
            std::thread::sleep(Duration::from_millis(20));
            self.cx.run_until_parked();
        }
    }

    /// As `until`, with the UI's own clock going on, for what waits a moment before it asks.
    pub(crate) fn until_later(&mut self, what: &str, mut done: impl FnMut(&mut Self) -> bool) {
        self.until(what, |ui| {
            ui.wait(20);
            done(ui)
        });
    }
}

impl Ui {
    pub(crate) fn online(&mut self) -> bool {
        self.root
            .read_with(&self.app, |root, _| {
                root.engine().watch().borrow().connection == client::Connection::Online
            })
            .unwrap()
    }

    pub(crate) fn pending(&mut self) -> usize {
        self.root
            .read_with(&self.app, |root, _| root.engine().model().pending())
            .unwrap()
    }
}

impl<V: 'static> Drop for Ui<V> {
    fn drop(&mut self) {
        self.app.update(gpui::App::shutdown);
        if let Some(cache) = &self.cache {
            Cache::remove(cache).ok();
            Cache::remove(&client::prefs_path(cache)).ok();
        }
    }
}

impl World {
    pub(crate) async fn rename(&self, user: UserId, name: &str) {
        self.scoped(
            "UPDATE users SET name = $2, email = $2 || '@example.com' WHERE id = $1",
            user,
            name,
        )
        .await;
    }

    /// Archives `user`'s membership behind the app's back, as an admin elsewhere would.
    pub(crate) async fn archive(&self, user: UserId) {
        let mut tx = self.pool.begin().await.unwrap();
        sqlx::query("SELECT set_config('app.workspace_id', $1, true)")
            .bind(self.workspace.to_string())
            .execute(&mut *tx)
            .await
            .unwrap();
        sqlx::query("UPDATE memberships SET status = 'archived' WHERE user_id = $1")
            .bind(user.as_uuid())
            .execute(&mut *tx)
            .await
            .unwrap();
        tx.commit().await.unwrap();
    }
}

impl Ui {
    /// The first issue in the model: (title, description).
    pub(crate) fn issue(&mut self) -> (String, String) {
        self.root
            .read_with(&self.app, |root, _| {
                let model = root.engine().model();
                let issue = model.issues().next().unwrap();
                (issue.title.clone(), issue.description_md.clone())
            })
            .unwrap()
    }

    /// The name of the state the issue titled `title` is in.
    pub(crate) fn state_of(&mut self, title: &str) -> String {
        self.root
            .read_with(&self.app, |root, _| {
                let model = root.engine().model();
                let issue = model.issues().find(|i| i.title == title).unwrap();
                let state = model.states().find(|s| s.id == issue.state).unwrap();
                state.name.clone()
            })
            .unwrap()
    }
}

impl<V: 'static> Ui<V> {
    /// Accessibility node ids whose role is `role` and label starts with `label`.
    fn find(tree: &Value, role: &str, label: &str) -> Vec<String> {
        tree["nodes"]
            .as_object()
            .unwrap()
            .iter()
            .filter(|(_, node)| {
                node["aria"]["role"] == role
                    && node["aria"]["label"]
                        .as_str()
                        .is_some_and(|l| l.starts_with(label))
            })
            .map(|(id, _)| id.clone())
            .collect()
    }

    /// Labels of the `ListItem`s inside the `List` whose label starts with `list`, in order.
    pub(crate) fn items_in(&mut self, list: &str) -> Vec<String> {
        let tree = self.tree();
        // Lists, and groups in the sidebar tree.
        let mut roots = Self::find(&tree, "List", list);
        roots.extend(Self::find(&tree, "Group", list));
        assert_eq!(roots.len(), 1, "lists named {list}: {:#?}", self.nodes());
        let mut found = Vec::new();
        let mut stack = vec![roots[0].clone()];
        while let Some(id) = stack.pop() {
            let node = &tree["nodes"][&id];
            if node["aria"]["role"] == "ListItem" || node["aria"]["role"] == "TreeItem" {
                found.push(
                    node["aria"]["label"]
                        .as_str()
                        .unwrap_or_default()
                        .to_owned(),
                );
            }
            if let Some(children) = node["children"].as_array() {
                stack.extend(
                    children
                        .iter()
                        .rev()
                        .filter_map(|c| c.as_str().map(str::to_owned)),
                );
            }
        }
        found
    }

    /// Label of the `List` that holds the card whose label starts with `card`.
    pub(crate) fn list_of(&mut self, card: &str) -> String {
        let tree = self.tree();
        let lists = Self::find(&tree, "List", "");
        lists
            .into_iter()
            .map(|id| {
                tree["nodes"][&id]["aria"]["label"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned()
            })
            .find(|list| {
                self.items_in(list)
                    .iter()
                    .any(|item| item.starts_with(card))
            })
            .unwrap_or_default()
    }
}

impl<V: 'static> Ui<V> {
    /// Clicks the middle of the element tagged `selector` (debug builds only).
    pub(crate) fn click(&mut self, selector: &str) {
        let at = self.bounds(selector).center();
        self.cx.simulate_click(at, gpui::Modifiers::none());
        self.cx.run_until_parked();
    }

    /// Clicks twice, as one opens a file.
    pub(crate) fn double_click(&mut self, selector: &str) {
        let position = self.bounds(selector).center();
        self.click(selector);
        let (button, modifiers) = (gpui::MouseButton::Left, gpui::Modifiers::none());
        self.cx.simulate_event(gpui::MouseDownEvent {
            position,
            modifiers,
            button,
            click_count: 2,
            first_mouse: false,
        });
        self.cx.simulate_event(gpui::MouseUpEvent {
            position,
            modifiers,
            button,
            click_count: 2,
        });
        self.cx.run_until_parked();
    }

    /// Answers the open question with its button.
    pub(crate) fn confirm(&mut self) {
        self.click("confirm-yes");
    }

    /// Right-clicks the middle of the element tagged `selector` (debug builds only).
    pub(crate) fn right_click(&mut self, selector: &str) {
        let at = self.bounds(selector).center();
        let none = gpui::Modifiers::none();
        self.cx
            .simulate_mouse_down(at, gpui::MouseButton::Right, none);
        self.cx
            .simulate_mouse_up(at, gpui::MouseButton::Right, none);
        self.cx.run_until_parked();
    }

    /// Presses and releases the mouse on `selector` as a hand does: the app settles between the
    /// two, so whatever pressing does (a focus change, a field saving on blur) happens first.
    pub(crate) fn slow_click(&mut self, selector: &str) {
        let at = self.bounds(selector).center();
        let none = gpui::Modifiers::none();
        self.cx
            .simulate_mouse_down(at, gpui::MouseButton::Left, none);
        self.cx.run_until_parked();
        self.cx.simulate_mouse_up(at, gpui::MouseButton::Left, none);
        self.cx.run_until_parked();
    }

    /// Where the element tagged `selector` with `debug_selector` was drawn (debug builds only).
    pub(crate) fn bounds(&mut self, selector: &str) -> gpui::Bounds<gpui::Pixels> {
        let selector: &'static str = Box::leak(selector.to_owned().into_boxed_str());
        self.cx.run_until_parked();
        self.cx
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("nothing drawn as {selector}"))
    }

    /// Where the element tagged `selector` was drawn, if it was (debug builds only).
    pub(crate) fn maybe_bounds(&mut self, selector: &str) -> Option<gpui::Bounds<gpui::Pixels>> {
        let selector: &'static str = Box::leak(selector.to_owned().into_boxed_str());
        self.cx.run_until_parked();
        self.cx.debug_bounds(selector)
    }

    /// Delivers one frame, as the window's animation loop would, so animations step.
    pub(crate) fn frame(&mut self) {
        self.cx.update(gpui_kit::Window::simulate_next_frame);
        self.cx.run_until_parked();
    }

    /// Moves the mouse to `at` with no button pressed.
    pub(crate) fn hover(&mut self, at: gpui::Point<gpui::Pixels>) {
        self.cx
            .simulate_mouse_move(at, None, gpui::Modifiers::default());
        self.cx.run_until_parked();
    }

    /// Presses the mouse at `from`, moves past the drag threshold to `to`, and releases there.
    pub(crate) fn drag(&mut self, from: gpui::Point<gpui::Pixels>, to: gpui::Point<gpui::Pixels>) {
        self.drag_through(from, &[], to);
    }

    /// Like `drag`, with a frame at each point of `path` on the way.
    pub(crate) fn drag_through(
        &mut self,
        from: gpui::Point<gpui::Pixels>,
        path: &[gpui::Point<gpui::Pixels>],
        to: gpui::Point<gpui::Pixels>,
    ) {
        use gpui::{Modifiers, MouseButton, point, px};
        let none = Modifiers::default();
        self.cx.simulate_mouse_down(from, MouseButton::Left, none);
        let nudge = point(from.x + px(6.), from.y + px(6.));
        self.cx.simulate_mouse_move(nudge, MouseButton::Left, none);
        self.cx.run_until_parked();
        for point in path {
            self.cx.simulate_mouse_move(*point, MouseButton::Left, none);
            self.cx.run_until_parked();
        }
        self.cx.simulate_mouse_move(to, MouseButton::Left, none);
        self.cx.run_until_parked();
        self.cx.simulate_mouse_up(to, MouseButton::Left, none);
        self.cx.run_until_parked();
    }

    /// Presses at `from` and drags to `to` without letting go, so a test can look mid-drag.
    pub(crate) fn hold(&mut self, from: gpui::Point<gpui::Pixels>, to: gpui::Point<gpui::Pixels>) {
        use gpui::{Modifiers, MouseButton, point, px};
        let none = Modifiers::default();
        self.cx.simulate_mouse_down(from, MouseButton::Left, none);
        let nudge = point(from.x + px(6.), from.y);
        self.cx.simulate_mouse_move(nudge, MouseButton::Left, none);
        self.cx.run_until_parked();
        self.cx.simulate_mouse_move(to, MouseButton::Left, none);
        self.cx.run_until_parked();
    }

    /// Lets `ms` of clock pass, so timers fire, then settles.
    pub(crate) fn wait(&mut self, ms: u64) {
        self.cx
            .executor()
            .advance_clock(std::time::Duration::from_millis(ms));
        self.cx.run_until_parked();
    }

    /// Moves a held drag to `to`.
    pub(crate) fn drag_to(&mut self, to: gpui::Point<gpui::Pixels>) {
        let none = gpui::Modifiers::default();
        self.cx
            .simulate_mouse_move(to, gpui::MouseButton::Left, none);
        self.cx.run_until_parked();
    }

    /// Lets go of a `hold` at `at`.
    pub(crate) fn release(&mut self, at: gpui::Point<gpui::Pixels>) {
        let none = gpui::Modifiers::default();
        self.cx
            .simulate_mouse_move(at, gpui::MouseButton::Left, none);
        self.cx.simulate_mouse_up(at, gpui::MouseButton::Left, none);
        self.cx.run_until_parked();
    }
}

impl Ui {
    /// Creates `n` issues in the selected project straight through the engine, spread over its
    /// states, and waits until the server has them all.
    pub(crate) fn bulk_issues(&mut self, project: &str, n: usize) {
        use domain::{IssueId, IssueType, Priority, SortKey};
        use protocol::Op;
        // The outbox holds 1,000 changes: send some, wait, send more.
        let mut keys = SortKey::spread(n).unwrap().into_iter().enumerate();
        loop {
            let batch: Vec<_> = keys.by_ref().take(500).collect();
            if batch.is_empty() {
                break;
            }
            self.root
                .read_with(&self.app, |root, _| {
                    let engine = root.engine();
                    let (project, states) = {
                        let model = engine.model();
                        let project = model.projects().find(|p| p.name == project).unwrap().id;
                        let mut states: Vec<_> = model
                            .states()
                            .filter(|s| s.project == project)
                            .map(|s| (s.sort_key.clone(), s.id))
                            .collect();
                        states.sort();
                        (project, states)
                    };
                    for (n, sort_key) in batch {
                        engine
                            .mutate(Op::CreateIssue {
                                id: IssueId::from_uuid(Uuid::now_v7()),
                                project,
                                title: format!("Card {n}"),
                                description_md: String::new(),
                                state: states[n % states.len()].1,
                                issue_type: IssueType::Task,
                                priority: [
                                    Priority::None,
                                    Priority::Urgent,
                                    Priority::High,
                                    Priority::Medium,
                                    Priority::Low,
                                ][n % 5],
                                assignee: None,
                                sort_key,
                            })
                            .unwrap();
                    }
                })
                .unwrap();
            let started = Instant::now();
            while self.pending() > 0 {
                assert!(
                    started.elapsed() < Duration::from_secs(120),
                    "bulk create stuck"
                );
                std::thread::sleep(Duration::from_millis(50));
                self.cx.run_until_parked();
            }
        }
    }
}

impl World {
    /// Rows in the change log: one per accepted write.
    /// Stores what GitHub's webhook would for the workspace's only issue and repo: an open and a
    /// merged pull request, a commit and a branch.
    pub(crate) async fn seed_git_links(&self) {
        let mut tx = self.pool.begin().await.unwrap();
        sqlx::query("SELECT set_config('app.workspace_id', $1, true)")
            .bind(self.workspace.to_string())
            .execute(&mut *tx)
            .await
            .unwrap();
        let links = [
            ("pull", "7", "Fix the login form", "open"),
            ("pull", "5", "Add sign-in page", "merged"),
            ("commit", "a1b2c3d4e5", "WEB-1 trim the email", "open"),
            ("branch", "web-1-fix-login", "web-1-fix-login", "open"),
        ];
        for (kind, external, title, state) in links {
            sqlx::query(
                "INSERT INTO git_links (id, workspace_id, project_id, issue_id, repo_id, kind, \
                 external, title, url, state) \
                 SELECT $1, $2, i.project_id, i.id, r.id, $3, $4, $5, \
                 'https://github.com/acme/web/' || $4, $6 \
                 FROM issues i, github_repos r LIMIT 1",
            )
            .bind(uuid::Uuid::now_v7())
            .bind(self.workspace.as_uuid())
            .bind(kind)
            .bind(external)
            .bind(title)
            .bind(state)
            .execute(&mut *tx)
            .await
            .unwrap();
        }
        tx.commit().await.unwrap();
    }

    pub(crate) async fn writes(&self) -> i64 {
        let mut tx = self.pool.begin().await.unwrap();
        sqlx::query("SELECT set_config('app.workspace_id', $1, true)")
            .bind(self.workspace.to_string())
            .execute(&mut *tx)
            .await
            .unwrap();
        let writes = sqlx::query_scalar("SELECT count(*) FROM change_log")
            .fetch_one(&mut *tx)
            .await
            .unwrap();
        tx.commit().await.unwrap();
        writes
    }
}

impl World {
    /// Puts `n` issues straight into the project keyed `key`, spread over its states, priorities
    /// and two assignees. A window opened afterwards loads them in its first snapshot.
    pub(crate) async fn seed_issues(&self, key: &str, n: usize) {
        let mut tx = self.pool.begin().await.unwrap();
        sqlx::query("SELECT set_config('app.workspace_id', $1, true)")
            .bind(self.workspace.to_string())
            .execute(&mut *tx)
            .await
            .unwrap();
        let keys: Vec<String> = domain::SortKey::spread(n)
            .unwrap()
            .iter()
            .map(|k| k.as_str().to_owned())
            .collect();
        sqlx::query(
            "WITH p AS (SELECT id FROM projects WHERE key = $1),
                  s AS (SELECT id, row_number() OVER (ORDER BY sort_key) - 1 AS at,
                               count(*) OVER () AS total
                        FROM workflow_states WHERE project_id = (SELECT id FROM p))
             INSERT INTO issues (id, workspace_id, project_id, number, title, state_id, priority,
                                 assignee_id, creator_id, sort_key)
             SELECT gen_random_uuid(), $2, (SELECT id FROM p), k.n, 'Card ' || k.n, s.id,
                    k.n % 5, CASE WHEN k.n % 3 = 0 THEN $3 END, $3, k.key
             FROM unnest($4::text[]) WITH ORDINALITY AS k(key, n)
             JOIN s ON s.at = k.n % s.total",
        )
        .bind(key)
        .bind(self.workspace.as_uuid())
        .bind(self.owner.as_uuid())
        .bind(&keys)
        .execute(&mut *tx)
        .await
        .unwrap();
        sqlx::query("UPDATE projects SET issue_counter = $2 WHERE key = $1")
            .bind(key)
            .bind(i32::try_from(n).unwrap())
            .execute(&mut *tx)
            .await
            .unwrap();
        tx.commit().await.unwrap();
    }
}

impl World {
    /// Puts `user` in every project with `role`, straight in the database (no change row), so
    /// only clients that connect afterwards know.
    pub(crate) async fn join_projects(&self, user: UserId, role: &str) {
        self.scoped(
            "INSERT INTO project_members (project_id, workspace_id, user_id, role) \
             SELECT id, workspace_id, $1, $2 FROM projects",
            user,
            role,
        )
        .await;
    }

    /// Assigns the issues titled `title` to `user`, straight in the database.
    pub(crate) async fn assign(&self, title: &str, user: UserId) {
        self.scoped(
            "UPDATE issues SET assignee_id = $1 WHERE title = $2",
            user,
            title,
        )
        .await;
    }

    /// One "assigned" notification for `user` per issue, straight in the database.
    pub(crate) async fn notify(&self, user: UserId) {
        self.scoped(
            "INSERT INTO notifications (id, workspace_id, user_id, kind, issue_id) \
             SELECT gen_random_uuid(), workspace_id, $1, $2, id FROM issues",
            user,
            "assigned",
        )
        .await;
    }

    /// Makes half of the notifications of `user` two days old, straight in the database.
    pub(crate) async fn age_half(&self, user: UserId) {
        self.scoped(
            "UPDATE notifications SET created_at = now() - $2::interval \
             WHERE user_id = $1 AND id IN (SELECT id FROM notifications WHERE user_id = $1 \
                 ORDER BY id LIMIT (SELECT count(*) / 2 FROM notifications WHERE user_id = $1))",
            user,
            "2 days",
        )
        .await;
    }

    /// `n` comments by `user` on every issue, a second apart: "Remark 1." is the oldest.
    pub(crate) async fn remark(&self, user: UserId, n: usize) {
        self.scoped(
            "INSERT INTO comments (id, workspace_id, project_id, issue_id, author_id, body_md, \
                                   created_at) \
             SELECT gen_random_uuid(), workspace_id, project_id, id, $1, 'Remark ' || n || '.', \
                    now() - make_interval(secs => $2::int - n) \
             FROM issues, generate_series(1, $2::int) AS n",
            user,
            &n.to_string(),
        )
        .await;
    }

    async fn scoped(&self, sql: &'static str, user: UserId, text: &str) {
        let mut tx = self.pool.begin().await.unwrap();
        sqlx::query("SELECT set_config('app.workspace_id', $1, true)")
            .bind(self.workspace.to_string())
            .execute(&mut *tx)
            .await
            .unwrap();
        sqlx::query(sql)
            .bind(user.as_uuid())
            .bind(text)
            .execute(&mut *tx)
            .await
            .unwrap();
        tx.commit().await.unwrap();
    }
}

/// A call's card closes when the call is answered, and Loomis must not go with it.
#[test]
fn only_the_main_window_ends_the_app() {
    use std::{cell::Cell, rc::Rc};

    let cx = &mut app();
    let ended = Rc::new(Cell::new(0));
    let small = gpui::size(gpui::px(100.), gpui::px(100.));
    let main = cx.open_window(small, {
        let ended = ended.clone();
        move |window, cx| {
            crate::when_closed(window, cx, move |_| ended.set(ended.get() + 1));
            crate::Failure("main".into())
        }
    });
    let card = cx.open_window(small, |_, _| crate::Failure("card".into()));
    let mut close = |window: gpui::WindowHandle<crate::Failure>| {
        window
            .update(cx, |_, window, _| window.remove_window())
            .unwrap();
        cx.run_until_parked();
        ended.get()
    };
    assert_eq!(close(card), 0);
    assert_eq!(close(main), 1);
}
