use std::{
    net::SocketAddr,
    time::{Duration, Instant},
};

use sqlx::PgPool;
use tokio::net::TcpListener;

use super::picker::Value;
use crate::tests::{Ui, World};

/// Runs `test` on a blocking thread with a window for the workspace owner; the server keeps
/// running on the test runtime meanwhile.
pub(in crate::views) async fn with_owner(
    pool: PgPool,
    test: impl FnOnce(&mut Ui) + Send + 'static,
) {
    let world = World::start(pool).await;
    let token = world.token(world.owner).await;
    let (server, workspace, owner) = (world.server, world.workspace, world.owner);
    tokio::task::spawn_blocking(move || test(&mut Ui::open(server, workspace, owner, &token)))
        .await
        .unwrap();
}

/// New work starts only once connected, so this waits for the first connection.
fn new_project(ui: &mut Ui, name: &str) {
    ui.until("online", Ui::online);
    // A project shows at once; the people and rights its pages need come with the first snapshot.
    ui.until("the members", |ui| {
        ui.root
            .read_with(&ui.app, |root, _| {
                root.engine().model().members().next().is_some()
            })
            .unwrap()
    });
    ui.keys("ctrl-shift-n");
    let focused = ui.focused();
    assert_eq!(focused, "Project name", "{:#}", ui.tree());
    ui.type_text(name);
    ui.keys("enter");
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_new_project_shows_at_once_and_is_saved(pool: PgPool) {
    let world = World::start(pool).await;
    let token = world.token(world.owner).await;
    let (server, workspace, owner) = (world.server, world.workspace, world.owner);
    tokio::task::spawn_blocking(move || {
        let ui = &mut Ui::open(server, workspace, owner, &token);
        new_project(ui, "Website");
        assert!(ui.shows("TreeItem", "Website"), "{:#?}", ui.nodes());
        ui.until("the server to confirm", |ui| ui.pending() == 0);
        assert!(ui.shows("TreeItem", "Website"));
        assert!(!ui.shows("Dialog", "New project"));
    })
    .await
    .unwrap();
    let mut tx = world.pool.begin().await.unwrap();
    sqlx::query("SELECT set_config('app.workspace_id', $1, true)")
        .bind(world.workspace.to_string())
        .execute(&mut *tx)
        .await
        .unwrap();
    let key: String = sqlx::query_scalar("SELECT key FROM projects")
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    assert_eq!(key, "WEB");
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_new_issue_shows_at_once_and_gets_its_number(pool: PgPool) {
    with_owner(pool, |ui| {
        new_project(ui, "Website");
        ui.until("the project to be stored", |ui| {
            ui.shows("Button", "New task") && ui.pending() == 0
        });
        ui.keys("c");
        assert_eq!(ui.focused(), "Task title");
        ui.type_text("Fix login redirect");
        ui.keys("enter");
        assert!(
            ui.shows("ListItem", "Fix login redirect"),
            "{:#?}",
            ui.nodes()
        );
        ui.until("the task number", |ui| {
            ui.shows("ListItem", "WEB-1 Fix login redirect")
        });
        assert!(!ui.shows("Dialog", "New task"), "the dialog closes");
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn offline_work_is_kept_counted_and_sent_on_reconnect(pool: PgPool) {
    let world = World::start(pool).await;
    let token = world.token(world.owner).await;
    let (workspace, owner) = (world.workspace, world.owner);
    // A port nothing listens on yet; the server comes up there later.
    let spare = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address: SocketAddr = spare.local_addr().unwrap();
    drop(spare);
    let (runtime, pool) = (tokio::runtime::Handle::current(), world.pool.clone());
    tokio::task::spawn_blocking(move || {
        let mut ui = Ui::open(address, workspace, owner, &token);
        ui.until("the offline banner", |ui| ui.shows("Status", "Offline"));
        assert!(ui.shows("Button", "Account menu for Ada Lovelace, Offline"));
        assert!(
            ui.shows("Status", "Changes you make now are kept"),
            "{:#?}",
            ui.nodes()
        );
        ui.keys("ctrl-shift-n");
        assert_eq!(ui.focused(), "Project name", "new work starts offline");
        ui.type_text("Website");
        ui.keys("enter");
        ui.until("the project, shown at once", |ui| {
            ui.shows("Heading", "Website")
        });
        assert!(
            ui.shows(
                "Status",
                &format!("Offline. 1 change waiting to sync. No answer from http://{address}.")
            ),
            "{:#?}",
            ui.nodes()
        );
        assert!(ui.shows("Button", "New task"), "its statuses are here");
        new_task(&mut ui, "Buy a domain");
        ui.keys("escape");
        assert_eq!(
            (ui.state_of("Buy a domain"), ui.pending()),
            ("Todo".into(), 2)
        );

        let listener = runtime.block_on(TcpListener::bind(address)).unwrap();
        runtime.spawn(server::serve(
            listener,
            pool,
            None,
            None,
            None,
            std::future::pending(),
        ));
        ui.click("strip-sync-now");
        ui.until("the banner to go", |ui| !ui.shows("Status", "Offline"));
        ui.until("the server to confirm", |ui| ui.pending() == 0);
        assert_eq!(ui.state_of("Buy a domain"), "Todo");
        ui.until("the task's number", |ui| {
            ui.shows("Button", "WEB-1 ") || ui.shows("ListItem", "WEB-1 ")
        });
    })
    .await
    .unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_refused_write_rolls_back_with_a_reason(pool: PgPool) {
    let world = World::start(pool).await;
    let guest = world.member("guest").await;
    let token = world.token(guest).await;
    let (server, workspace) = (world.server, world.workspace);
    tokio::task::spawn_blocking(move || {
        let mut ui = Ui::open(server, workspace, guest, &token);
        ui.until("online", |ui| ui.shows("Label", "No projects"));
        ui.until("the members", |ui| !ui.shows("Button", "New project"));
        ui.keys("ctrl-shift-n");
        assert!(!ui.shows("Dialog", "New project"), "guests get no form");
        ui.keys("g a");
        assert!(ui.shows("Alert", "Ask an admin to add you to one"));
        ui.keys("ctrl-k");
        ui.type_text("create project");
        assert!(
            !results(&mut ui)
                .iter()
                .any(|row| row.starts_with("Create project"))
        );
        ui.keys("escape escape");
        // As if the right went away while the form was open.
        let op = protocol::Op::CreateProject {
            id: domain::ProjectId::from_uuid(uuid::Uuid::now_v7()),
            key: "WEB".to_owned(),
            name: "Website".to_owned(),
            color: "#5e6ad2".to_owned(),
            visibility: domain::Visibility::Public,
            states: domain::DEFAULT_STATES
                .iter()
                .map(|_| domain::WorkflowStateId::from_uuid(uuid::Uuid::now_v7()))
                .collect(),
        };
        ui.root
            .update(&mut ui.cx, |this, _, cx| this.mutate(op, cx))
            .unwrap();
        ui.until("the refusal", |ui| ui.shows("Alert", "not allowed"));
        assert!(!ui.shows("TreeItem", "Website"));
        assert_eq!(ui.pending(), 0);
    })
    .await
    .unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn works_from_the_keyboard(pool: PgPool) {
    with_owner(pool, |ui| {
        new_project(ui, "Website");
        ui.until("the project to be stored", |ui| {
            ui.shows("Button", "New task") && ui.pending() == 0
        });
        for title in ["First", "Second", "Third"] {
            ui.keys("c");
            ui.type_text(title);
            ui.keys("enter escape");
        }
        ui.until("three tasks", |ui| ui.shows("ListItem", "WEB-3"));

        ui.keys("j");
        let first = ui.focused();
        ui.keys("j");
        let second = ui.focused();
        assert_ne!(first, second);
        assert!(second.contains("WEB-"), "{second}");
        ui.keys("k");
        assert_eq!(ui.focused(), first);

        ui.keys("ctrl-shift-n");
        assert!(ui.shows("Dialog", "New project"));
        ui.keys("escape");
        assert!(!ui.shows("Dialog", "New project"));

        let mut order = Vec::new();
        for _ in 0..40 {
            ui.keys("tab");
            order.push(ui.focused());
        }
        let sidebar = order.iter().position(|l| l == "New project");
        let list = order.iter().position(|l| l == "New task");
        assert!(
            matches!((sidebar, list), (Some(s), Some(l)) if s < l),
            "{order:#?}"
        );
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn empty_states_offer_the_action(pool: PgPool) {
    // UX-04: an empty state is one sentence beside the button that fills it; the key is in the
    // button's tooltip and in Ctrl+K.
    with_owner(pool, |ui| {
        ui.until("the empty workspace", |ui| {
            ui.shows("Label", "No projects yet")
        });
        assert!(ui.shows("Button", "New project"));
        ui.until("the way to a first project", |ui| {
            ui.shows("Heading", "Create your first project")
        });
        ui.click("first-project");
        assert!(ui.shows("Dialog", "New project"), "{:#?}", ui.nodes());
        ui.keys("escape");
        new_project(ui, "Website");
        assert!(!ui.shows("Heading", "Create your first project"));
        ui.until("the empty project", |ui| ui.shows("Label", "No tasks yet"));
        assert!(ui.shows("Button", "New task"));
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn every_control_has_a_role_and_a_label(pool: PgPool) {
    with_owner(pool, |ui| {
        new_project(ui, "Website");
        ui.until("the project to be stored", |ui| {
            ui.shows("Button", "New task") && ui.pending() == 0
        });
        ui.keys("c");
        ui.type_text("Fix login");
        ui.keys("enter");
        ui.keys("ctrl-shift-n");
        let tree = ui.tree();
        let mut controls = 0;
        for node in tree["nodes"].as_object().unwrap().values() {
            let aria = &node["aria"];
            let actions = aria["on_action"].to_string();
            if !(actions.contains("Focus") || actions.contains("Click")) {
                continue;
            }
            controls += 1;
            let role = aria["role"].as_str().unwrap_or_default();
            let label = aria["label"].as_str().unwrap_or_default();
            assert!(
                !matches!(role, "" | "Unknown" | "GenericContainer"),
                "control without a role: {node:#}"
            );
            assert!(
                !label.trim().is_empty(),
                "control without a label: {node:#}"
            );
        }
        assert!(controls >= 5, "{controls} controls found");
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_issue_list_is_one_tab_stop(pool: PgPool) {
    with_owner(pool, |ui| {
        new_project(ui, "Website");
        ui.until("the project to be stored", |ui| {
            ui.shows("Button", "New task") && ui.pending() == 0
        });
        for title in ["First", "Second", "Third"] {
            ui.keys("c");
            ui.type_text(title);
            ui.keys("enter escape");
        }
        ui.until("three tasks", |ui| ui.shows("ListItem", "WEB-3"));
        let mut order = Vec::new();
        for _ in 0..40 {
            ui.keys("tab");
            order.push(ui.focused());
        }
        let rows: Vec<_> = order.iter().filter(|l| l.starts_with("WEB-")).collect();
        assert!(!rows.is_empty(), "the list is reachable: {order:#?}");
        assert!(
            rows.iter().all(|l| *l == rows[0]),
            "one row per lap: {order:#?}"
        );
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_private_project_from_the_keyboard(pool: PgPool) {
    let world = World::start(pool).await;
    let token = world.token(world.owner).await;
    let (server, workspace, owner) = (world.server, world.workspace, world.owner);
    tokio::task::spawn_blocking(move || {
        let ui = &mut Ui::open(server, workspace, owner, &token);
        ui.until("online", Ui::online);
        ui.keys("ctrl-shift-n");
        ui.type_text("Payroll");
        ui.keys("tab tab");
        assert!(
            ui.focused().starts_with("Private project"),
            "{}",
            ui.focused()
        );
        ui.press("space");
        ui.keys("tab");
        assert_eq!(ui.focused(), "Cancel", "Tab stays in the dialog");
        ui.keys("tab");
        assert_eq!(ui.focused(), "Create project");
        ui.keys("tab");
        assert_eq!(ui.focused(), "Project name");
        ui.keys("enter");
        ui.until("the server to confirm", |ui| ui.pending() == 0);
    })
    .await
    .unwrap();
    let mut tx = world.pool.begin().await.unwrap();
    sqlx::query("SELECT set_config('app.workspace_id', $1, true)")
        .bind(world.workspace.to_string())
        .execute(&mut *tx)
        .await
        .unwrap();
    let visibility: String = sqlx::query_scalar("SELECT visibility::text FROM projects")
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    assert_eq!(visibility, "private");
}

#[sqlx::test(migrations = "../../migrations")]
async fn ctrl_enter_creates_the_project_from_its_switch(pool: PgPool) {
    with_owner(pool, |ui| {
        ui.until("online", Ui::online);
        ui.keys("ctrl-shift-n");
        ui.type_text("Payroll");
        ui.keys("tab tab");
        assert!(
            ui.focused().starts_with("Private project"),
            "{}",
            ui.focused()
        );
        ui.press("enter");
        assert!(
            ui.shows("Dialog", "New project"),
            "Enter on a switch toggles it"
        );
        ui.keys("ctrl-enter");
        assert!(!ui.shows("Dialog", "New project"));
        assert!(ui.shows("TreeItem", "Payroll"));
    })
    .await;
}

#[test]
fn a_new_toast_replaces_the_last_and_it_expires_as_in_the_design() {
    // No server: the engine stays offline, which is fine for toasts.
    let mut ui = Ui::open(
        "127.0.0.1:9".parse().unwrap(),
        domain::WorkspaceId::from_uuid(uuid::Uuid::now_v7()),
        domain::UserId::from_uuid(uuid::Uuid::now_v7()),
        "token",
    );
    let words = ["one", "two", "three", "four"];
    let shown = |ui: &mut Ui| -> Vec<String> {
        let mut shown: Vec<String> = ui
            .nodes()
            .into_iter()
            .filter(|(role, label)| role == "Alert" && words.contains(&label.as_str()))
            .map(|(_, label)| label)
            .collect();
        shown.sort();
        shown
    };
    let root = ui.root;
    let toast = |ui: &mut Ui, text: &'static str| {
        root.update(&mut ui.cx, |workspace, _, cx| {
            workspace.show_toast(text, cx);
        })
        .unwrap();
    };
    for word in words {
        toast(&mut ui, word);
    }
    assert_eq!(shown(&mut ui), ["four"], "the design shows one toast");
    toast(&mut ui, "three");
    assert_eq!(shown(&mut ui), ["three"]);
    ui.cx
        .executor()
        .advance_clock(std::time::Duration::from_millis(2399));
    assert_eq!(shown(&mut ui), ["three"], "it stays 2400 ms");
    ui.cx
        .executor()
        .advance_clock(std::time::Duration::from_millis(2));
    assert!(shown(&mut ui).is_empty(), "{:?}", shown(&mut ui));
}

#[test]
fn a_long_toast_stays_long_enough_to_be_read() {
    let ms = |letters: usize| super::toast_time(&"न".repeat(letters)).as_millis();
    assert_eq!(
        (ms(0), ms(40)),
        (2400, 2400),
        "short ones stay as in the design"
    );
    assert_eq!(ms(41), 2460);
    assert_eq!(ms(110), 6600);
    assert_eq!((ms(134), ms(5_000)), (8000, 8000));
}

/// A project with one confirmed issue, its row focused.
/// Makes `title` with C, unassigned as the tests expect: the modal gives it to you unless your
/// chip is picked again.
fn new_task(ui: &mut Ui, title: &str) {
    ui.keys("c");
    ui.type_text(title);
    let mine = ui
        .nodes()
        .into_iter()
        .filter(|(role, label)| role == "Button" && label.starts_with("Assign to "))
        .map(|(_, label)| label)
        .find(|label| toggled(ui, "Button", label).as_deref() == Some("True"));
    // Release builds record no bounds to click; there the task stays yours.
    if let Some(label) = mine.filter(|_| cfg!(debug_assertions)) {
        let first = label["Assign to ".len()..]
            .split_whitespace()
            .next()
            .unwrap_or_default();
        ui.click(&format!("assign-{first}"));
    }
    ui.keys("ctrl-enter");
}

/// Puts `users` in the open window's first project: only its people see it.
fn give_project(ui: &mut Ui, users: &[domain::UserId]) {
    ui.root
        .read_with(&ui.app, |root, _| {
            let project = root.engine().model().projects().next().unwrap().id;
            for &user in users {
                let role = Some(domain::ProjectRole::Member);
                let op = protocol::Op::SetProjectRole {
                    project,
                    user,
                    role,
                };
                root.engine().mutate(op).unwrap();
            }
        })
        .unwrap();
    ui.until("the people", |ui| ui.pending() == 0);
}

fn one_issue(ui: &mut Ui) {
    new_project(ui, "Website");
    ui.until("the project to be stored", |ui| {
        ui.shows("Button", "New task") && ui.pending() == 0
    });
    new_task(ui, "Fix login");
    ui.keys("escape");
    ui.until("the task number", |ui| {
        ui.shows("ListItem", "WEB-1 Fix login")
    });
    ui.keys("j");
    assert_eq!(ui.focused(), "WEB-1 Fix login");
}

#[sqlx::test(migrations = "../../migrations")]
async fn enter_opens_the_panel_and_esc_returns_focus(pool: PgPool) {
    with_owner(pool, |ui| {
        one_issue(ui);
        ui.press("enter");
        assert!(ui.shows("Dialog", "WEB-1"), "{:#?}", ui.nodes());
        assert!(ui.shows("TextInput", "Title"));
        assert_eq!(
            toggled(ui, "Button", "Status Todo").as_deref(),
            Some("True")
        );
        for property in ["Priority: No priority", "Assignee: Nobody"] {
            assert!(
                ui.shows("Button", property),
                "{property}: {:#?}",
                ui.nodes()
            );
        }
        assert!(ui.shows("Button", "Description"));
        assert_eq!(ui.focused(), "WEB-1 Fix login", "the row keeps focus");
        ui.keys("escape");
        assert!(!ui.shows("Dialog", "WEB-1"));
        assert_eq!(ui.focused(), "WEB-1 Fix login");
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn status_by_keyboard(pool: PgPool) {
    with_owner(pool, |ui| {
        one_issue(ui);
        ui.press("enter");
        ui.keys("s");
        assert!(ui.shows("ListBox", "Status"), "{:#?}", ui.nodes());
        assert_eq!(ui.focused(), "Filter");
        ui.type_text("do");
        // "Done" starts with the query, so it outranks "Todo".
        ui.keys("enter");
        assert!(!ui.shows("ListBox", "Status"));
        assert_eq!(
            toggled(ui, "Button", "Status Done").as_deref(),
            Some("True")
        );
        assert!(ui.shows("Heading", "Done, 1"));
        assert_eq!(ui.focused(), "WEB-1 Fix login");
        ui.until("the server to confirm", |ui| ui.pending() == 0);
        assert_eq!(
            toggled(ui, "Button", "Status Done").as_deref(),
            Some("True")
        );
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn priority_by_keyboard(pool: PgPool) {
    with_owner(pool, |ui| {
        one_issue(ui);
        // Escape leaves the issue as it was.
        ui.keys("p down escape");
        assert!(!ui.shows("ListBox", "Priority"));
        ui.press("enter");
        assert!(ui.shows("Button", "Priority: No priority"));
        // The current value starts highlighted: No priority, then Urgent, High.
        ui.keys("p down down enter");
        assert!(ui.shows("Button", "Priority: High"), "{:#?}", ui.nodes());
        ui.until("the server to confirm", |ui| ui.pending() == 0);
        assert!(ui.shows("Button", "Priority: High"));
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_task_shows_how_much_it_presses(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix sign-in"]);
        assert!(ui.maybe_bounds("edge-Urgent-pressing").is_none());
        ui.keys("j p down enter");
        ui.until("the edge", |ui| {
            ui.maybe_bounds("edge-Urgent-pressing").is_some()
        });
        // From Urgent on: High, Medium, Low.
        ui.keys("p down down down enter");
        ui.until("a calm one", |ui| {
            ui.maybe_bounds("edge-Low-calm").is_some()
        });
        assert!(ui.maybe_bounds("edge-Urgent-pressing").is_none());
        assert!(ui.maybe_bounds("priority-bar").is_some());
        // The board shows the same, without the bar.
        ui.keys("ctrl-b");
        assert!(ui.maybe_bounds("edge-Low-calm").is_some());
        assert!(ui.maybe_bounds("priority-bar").is_none());
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn assignee_by_keyboard_with_filter(pool: PgPool) {
    let world = World::start(pool).await;
    let grace = world.member("member").await;
    let gone = world.member("admin").await;
    world.archive(gone).await;
    let token = world.token(world.owner).await;
    let (server, workspace, owner) = (world.server, world.workspace, world.owner);
    tokio::task::spawn_blocking(move || {
        let ui = &mut Ui::open(server, workspace, owner, &token);
        one_issue(ui);
        ui.keys("a");
        assert!(
            !ui.shows("ListBoxOption", "member"),
            "who cannot open the project cannot get its tasks"
        );
        ui.keys("escape");
        give_project(ui, &[grace, gone]);
        ui.press("enter");
        ui.keys("a");
        assert!(ui.shows("ListBox", "Assignee"), "{:#?}", ui.nodes());
        assert!(ui.shows("ListBoxOption", "Nobody"));
        assert!(
            !ui.shows("ListBoxOption", "admin"),
            "archived members are not offered"
        );
        ui.type_text("memb");
        assert!(!ui.shows("ListBoxOption", "Nobody"));
        ui.keys("enter");
        assert!(
            ui.shows("Button", &format!("Assignee: member {grace}")),
            "{:#?}",
            ui.nodes()
        );
        ui.until("the server to confirm", |ui| ui.pending() == 0);
        assert!(ui.shows("Button", "Assignee: member"));
    })
    .await
    .unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_refused_pick_rolls_back(pool: PgPool) {
    let world = World::start(pool).await;
    let grace = world.member("member").await;
    let token = world.token(world.owner).await;
    let (server, workspace, owner) = (world.server, world.workspace, world.owner);
    let runtime = tokio::runtime::Handle::current();
    tokio::task::spawn_blocking(move || {
        let ui = &mut Ui::open(server, workspace, owner, &token);
        one_issue(ui);
        give_project(ui, &[grace]);
        ui.press("enter");
        ui.keys("a");
        ui.type_text("memb");
        // Archived elsewhere after the picker listed them: the server refuses the pick.
        runtime.block_on(world.archive(grace));
        ui.keys("enter");
        ui.until("the refusal", |ui| ui.shows("Alert", "could not accept"));
        assert!(ui.shows("Button", "Assignee: Nobody"), "{:#?}", ui.nodes());
        assert_eq!(ui.pending(), 0);
    })
    .await
    .unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn title_saves_on_enter_and_refuses_empty(pool: PgPool) {
    with_owner(pool, |ui| {
        one_issue(ui);
        ui.press("enter");
        ui.keys("tab");
        assert_eq!(ui.focused(), "Title");
        ui.keys("ctrl-a");
        ui.type_text("Fix login redirect");
        ui.keys("enter");
        assert!(
            ui.shows("ListItem", "WEB-1 Fix login redirect"),
            "{:#?}",
            ui.nodes()
        );

        ui.keys("ctrl-a backspace enter");
        assert!(ui.shows("Alert", "needs a title"), "{:#?}", ui.nodes());
        assert!(ui.shows("ListItem", "WEB-1 Fix login redirect"));

        // Leaving the field saves too.
        ui.keys("ctrl-a");
        ui.type_text("Fix the login redirect");
        ui.keys("tab");
        // Focus-out reaches the field after the next frame.
        ui.until("the title to save on leaving", |ui| {
            ui.shows("ListItem", "WEB-1 Fix the login redirect")
        });
        ui.until("the server to confirm", |ui| ui.pending() == 0);
        assert_eq!(ui.issue().0, "Fix the login redirect");
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn description_edit_save_and_cancel(pool: PgPool) {
    with_owner(pool, |ui| {
        one_issue(ui);
        ui.press("enter");
        ui.keys("e");
        assert_eq!(ui.focused(), "Description");
        ui.type_text("Steps: open **login**");
        ui.keys("ctrl-enter");
        assert!(
            !ui.shows("MultilineTextInput", "Description"),
            "{:#?}",
            ui.nodes()
        );
        assert_eq!(ui.issue().1, "Steps: open **login**");
        assert_eq!(ui.focused(), "WEB-1 Fix login");

        ui.keys("e");
        ui.keys("escape");
        assert!(
            !ui.shows("MultilineTextInput", "Description"),
            "nothing to lose"
        );
        ui.keys("e");
        ui.type_text(" and more");
        ui.keys("escape");
        assert!(ui.shows("Dialog", "Discard your changes to the description?"));
        ui.keys("escape");
        assert_eq!(ui.focused(), "Description", "it is still being written");
        assert_eq!(ui.issue().1, "Steps: open **login**", "and not saved yet");
        ui.keys("escape");
        ui.confirm();
        assert!(!ui.shows("MultilineTextInput", "Description"));
        assert_eq!(
            ui.issue().1,
            "Steps: open **login**",
            "Esc throws the edit away"
        );
        assert_eq!(ui.focused(), "WEB-1 Fix login");
        ui.until("the server to confirm", |ui| ui.pending() == 0);
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
#[cfg_attr(debug_assertions, ignore = "budget is for release builds")]
async fn local_edits_fit_in_a_frame(pool: PgPool) {
    with_owner(pool, |ui| {
        one_issue(ui);
        ui.press("enter");
        let mut took = Vec::new();
        for round in 0..200 {
            let keys = if round % 2 == 0 {
                "p down enter"
            } else {
                "p up enter"
            };
            let started = Instant::now();
            ui.keys(keys);
            took.push(started.elapsed());
        }
        took.sort();
        let (median, p95) = (took[100], took[190]);
        // The rounds really edited: one more step lands on Urgent.
        ui.keys("p down enter");
        assert!(ui.shows("Button", "Priority: Urgent"), "{:#?}", ui.nodes());
        println!("picker edit to frame: median {median:?}, p95 {p95:?}");
        assert!(
            p95 < Duration::from_millis(16),
            "median {median:?}, p95 {p95:?}"
        );
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_moved_issue_stays_in_view_and_keeps_the_keyboard(pool: PgPool) {
    with_owner(pool, |ui| {
        new_project(ui, "Website");
        ui.until("the project to be stored", |ui| {
            ui.shows("Button", "New task") && ui.pending() == 0
        });
        // More rows than the window shows, so Done is below the fold.
        for n in 1..=40 {
            ui.keys("c");
            ui.type_text(&format!("Task {n}"));
            ui.keys("enter");
        }
        ui.keys("escape");
        ui.until("the task numbers", |ui| {
            ui.shows("ListItem", "WEB-1 Task 1")
        });
        ui.keys("j");
        ui.press("enter");
        ui.keys("s");
        ui.type_text("done");
        ui.keys("enter");
        assert_eq!(
            toggled(ui, "Button", "Status Done").as_deref(),
            Some("True")
        );
        assert_eq!(ui.focused(), "WEB-1 Task 1", "the row scrolled into view");
        ui.keys("e");
        assert_eq!(ui.focused(), "Description");
        ui.keys("escape");
        ui.until("the server to confirm", |ui| ui.pending() == 0);
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_title_over_500_characters_is_refused(pool: PgPool) {
    with_owner(pool, |ui| {
        one_issue(ui);
        ui.press("enter");
        ui.keys("tab ctrl-a");
        ui.type_text(&"x".repeat(501));
        ui.keys("enter");
        assert!(ui.shows("Alert", "at most 500"), "{:#?}", ui.nodes());
        assert!(ui.shows("ListItem", "WEB-1 Fix login"));
        ui.until("the server to confirm", |ui| ui.pending() == 0);
        assert_eq!(ui.issue().0, "Fix login");
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn switching_projects_closes_the_panel(pool: PgPool) {
    with_owner(pool, |ui| {
        one_issue(ui);
        ui.press("enter");
        assert!(ui.shows("Dialog", "WEB-1"));
        new_project(ui, "Docs");
        assert!(!ui.shows("Dialog", "WEB-1"), "{:#?}", ui.nodes());
        // S must not reach the hidden issue of the other project.
        ui.keys("escape s");
        assert!(!ui.shows("ListBox", "Status"), "{:#?}", ui.nodes());
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_rename_elsewhere_is_not_undone_by_leaving_the_field(pool: PgPool) {
    let world = World::start(pool).await;
    let token = world.token(world.owner).await;
    let (server, workspace, owner) = (world.server, world.workspace, world.owner);
    tokio::task::spawn_blocking(move || {
        let ada = &mut Ui::open(server, workspace, owner, &token);
        one_issue(ada);
        ada.press("enter");
        ada.keys("tab");
        assert_eq!(ada.focused(), "Title");

        let other = &mut Ui::open(server, workspace, owner, &token);
        other.until("the task to arrive", |ui| {
            ui.shows("ListItem", "WEB-1 Fix login")
        });
        other.keys("j");
        other.press("enter");
        other.keys("tab ctrl-a");
        other.type_text("Fix login on Safari");
        other.keys("enter");
        other.until("the rename to be saved", |ui| ui.pending() == 0);

        ada.until("the rename to arrive", |ui| {
            ui.shows("ListItem", "WEB-1 Fix login on Safari")
        });
        // Ada never typed, so leaving the field must not save the old title back.
        ada.keys("tab");
        ada.until("the server to confirm", |ui| ui.pending() == 0);
        other.until("the server to confirm", |ui| ui.pending() == 0);
        assert_eq!(ada.issue().0, "Fix login on Safari");
        assert_eq!(other.issue().0, "Fix login on Safari");
    })
    .await
    .unwrap();
}

/// "Website" with `titles` in Todo, shown as a board, nothing selected.
fn board_with(ui: &mut Ui, titles: &[&str]) {
    new_project(ui, "Website");
    ui.until("the project to be stored", |ui| {
        ui.shows("Button", "New task") && ui.pending() == 0
    });
    for title in titles {
        new_task(ui, title);
    }
    ui.keys("escape");
    // Long lists run past the fold; the first row and an empty outbox mean every number is in.
    ui.until("the task numbers", |ui| ui.shows("ListItem", "WEB-1 "));
    ui.until("the server to confirm", |ui| ui.pending() == 0);
    ui.keys("ctrl-b");
}

/// Runs `test` with an owner window and a handle on the world, for counting writes.
async fn with_world(pool: PgPool, test: impl FnOnce(&mut Ui, &dyn Fn() -> i64) + Send + 'static) {
    let world = World::start(pool).await;
    let token = world.token(world.owner).await;
    let (server, workspace, owner) = (world.server, world.workspace, world.owner);
    let runtime = tokio::runtime::Handle::current();
    tokio::task::spawn_blocking(move || {
        let writes = || runtime.block_on(world.writes());
        test(&mut Ui::open(server, workspace, owner, &token), &writes);
    })
    .await
    .unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_board_shows_a_column_per_state(pool: PgPool) {
    with_owner(pool, |ui| {
        board_with(ui, &["Fix login", "Write docs", "Ship it"]);
        assert!(ui.shows("TabList", "Layout"), "{:#?}", ui.nodes());
        assert!(ui.shows("Tab", "Board"));
        let lists: Vec<String> = ui
            .nodes()
            .into_iter()
            .filter(|(role, _)| role == "List")
            .map(|(_, label)| label)
            .collect();
        for column in [
            "Backlog, 0",
            "Todo, 3",
            "In progress, 0",
            "In review, 0",
            "Done, 0",
            "Canceled, 0",
        ] {
            assert!(lists.iter().any(|l| l == column), "{column} in {lists:?}");
        }
        assert_eq!(
            ui.items_in("Todo"),
            ["WEB-1 Fix login", "WEB-2 Write docs", "WEB-3 Ship it"]
        );
        assert!(ui.shows("Label", "Drop a task here"));

        // Priority shows as an icon, assignee as initials.
        ui.keys("j p");
        ui.type_text("high");
        ui.keys("enter a");
        ui.type_text("ada");
        ui.keys("enter");
        assert!(ui.shows("Image", "High priority"), "{:#?}", ui.nodes());
        assert!(ui.shows("Image", "Assigned to ada"), "{:#?}", ui.nodes());
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn ctrl_b_toggles_layout_and_keeps_the_selection(pool: PgPool) {
    with_owner(pool, |ui| {
        board_with(ui, &["Fix login", "Write docs"]);
        ui.keys("ctrl-b j j");
        assert_eq!(ui.focused(), "WEB-2 Write docs");
        ui.keys("ctrl-b");
        assert!(ui.shows("Tab", "Board"));
        assert_eq!(ui.list_of("WEB-2"), "Todo, 2");
        assert_eq!(ui.focused(), "WEB-2 Write docs");
        ui.keys("ctrl-b");
        assert!(ui.shows("List", "Tasks"), "{:#?}", ui.nodes());
        assert_eq!(ui.focused(), "WEB-2 Write docs");
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_board_works_from_the_keyboard(pool: PgPool) {
    with_owner(pool, |ui| {
        board_with(ui, &["Fix login", "Write docs", "Ship it"]);
        ui.keys("j");
        assert_eq!(ui.focused(), "WEB-1 Fix login");
        ui.keys("j down");
        assert_eq!(ui.focused(), "WEB-3 Ship it");
        ui.keys("k up");
        assert_eq!(ui.focused(), "WEB-1 Fix login");

        ui.keys("ctrl-right");
        assert_eq!(ui.list_of("WEB-1"), "In progress, 1");
        assert_eq!(ui.focused(), "WEB-1 Fix login");
        // Across columns, empty ones are skipped and the row is kept where it can be.
        ui.keys("left");
        assert_eq!(ui.focused(), "WEB-2 Write docs");
        ui.keys("right");
        assert_eq!(ui.focused(), "WEB-1 Fix login");

        ui.press("enter");
        assert!(ui.shows("Dialog", "WEB-1"), "{:#?}", ui.nodes());
        ui.keys("escape");
        assert_eq!(ui.focused(), "WEB-1 Fix login");
        ui.keys("s");
        assert!(ui.shows("ListBox", "Status"));
        ui.keys("escape");
        assert_eq!(ui.focused(), "WEB-1 Fix login");
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn ctrl_arrows_move_a_card_with_one_write(pool: PgPool) {
    with_world(pool, |ui, writes| {
        board_with(ui, &["Fix login", "Write docs", "Ship it"]);
        ui.keys("j");
        let before = writes();
        ui.keys("ctrl-down");
        assert_eq!(
            ui.items_in("Todo"),
            ["WEB-2 Write docs", "WEB-1 Fix login", "WEB-3 Ship it"]
        );
        assert_eq!(ui.focused(), "WEB-1 Fix login");
        ui.until("the server to confirm", |ui| ui.pending() == 0);
        assert_eq!(writes(), before + 1);

        ui.keys("ctrl-up");
        assert_eq!(ui.items_in("Todo")[0], "WEB-1 Fix login");
        // The top card cannot go higher: nothing is written.
        ui.keys("ctrl-up");
        ui.keys("ctrl-left");
        assert_eq!(ui.list_of("WEB-1"), "Backlog, 1");
        // Alone in its column, it cannot go lower either.
        ui.keys("ctrl-down");
        ui.until("the server to confirm", |ui| ui.pending() == 0);
        assert_eq!(writes(), before + 3);
        assert_eq!(ui.focused(), "WEB-1 Fix login");
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
#[cfg_attr(
    not(debug_assertions),
    ignore = "element bounds are recorded in debug builds only"
)]
async fn a_drag_between_columns_is_one_write_and_syncs(pool: PgPool) {
    let world = World::start(pool).await;
    let token = world.token(world.owner).await;
    let (server, workspace, owner) = (world.server, world.workspace, world.owner);
    let runtime = tokio::runtime::Handle::current();
    tokio::task::spawn_blocking(move || {
        let ada = &mut Ui::open(server, workspace, owner, &token);
        board_with(ada, &["Fix login", "Write docs"]);
        let other = &mut Ui::open(server, workspace, owner, &token);
        other.until("the tasks to arrive", |ui| ui.shows("ListItem", "WEB-2"));
        other.keys("ctrl-b");
        let before = runtime.block_on(world.writes());

        let card = ada.bounds("card-WEB-1");
        let column = ada.bounds("column-In progress");
        let top = gpui::point(column.center().x, column.top() + gpui::px(10.));
        ada.drag(card.center(), top);
        assert_eq!(ada.list_of("WEB-1"), "In progress, 1");
        assert!(!ada.shows("Dialog", "WEB-1"), "a drop is not a click");
        ada.until("the server to confirm", |ui| ui.pending() == 0);
        assert_eq!(runtime.block_on(world.writes()), before + 1);
        other.until("the move to arrive", |ui| {
            ui.list_of("WEB-1") == "In progress, 1"
        });
    })
    .await
    .unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
#[cfg_attr(
    not(debug_assertions),
    ignore = "element bounds are recorded in debug builds only"
)]
async fn a_drag_within_a_column_reorders_and_same_place_writes_nothing(pool: PgPool) {
    with_world(pool, |ui, writes| {
        board_with(ui, &["Fix login", "Write docs", "Ship it"]);
        let before = writes();
        let first = ui.bounds("card-WEB-1");
        let last = ui.bounds("card-WEB-3");
        let below_last = gpui::point(last.center().x, last.bottom() - gpui::px(2.));
        ui.drag(first.center(), below_last);
        assert_eq!(
            ui.items_in("Todo"),
            ["WEB-2 Write docs", "WEB-3 Ship it", "WEB-1 Fix login"]
        );
        ui.until("the server to confirm", |ui| ui.pending() == 0);
        assert_eq!(writes(), before + 1);

        let card = ui.bounds("card-WEB-2");
        let a_bit_lower = gpui::point(card.center().x, card.center().y + gpui::px(4.));
        ui.drag(card.center(), a_bit_lower);
        ui.until("the server to confirm", |ui| ui.pending() == 0);
        assert_eq!(writes(), before + 1);
        assert_eq!(ui.items_in("Todo")[0], "WEB-2 Write docs");
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
#[cfg_attr(
    not(debug_assertions),
    ignore = "element bounds are recorded in debug builds only"
)]
async fn a_drag_released_outside_changes_nothing(pool: PgPool) {
    with_world(pool, |ui, writes| {
        board_with(ui, &["Fix login", "Write docs"]);
        let before = writes();
        let card = ui.bounds("card-WEB-1");
        let sidebar = ui.bounds("column-Todo");
        // Far left of the board: over the sidebar.
        let outside = gpui::point(gpui::px(20.), sidebar.center().y);
        ui.drag(card.center(), outside);
        ui.until("the server to confirm", |ui| ui.pending() == 0);
        assert_eq!(writes(), before);
        assert_eq!(ui.items_in("Todo"), ["WEB-1 Fix login", "WEB-2 Write docs"]);
        assert_eq!(ui.list_of("WEB-1"), "Todo, 2");
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
#[cfg_attr(
    not(debug_assertions),
    ignore = "element bounds are recorded in debug builds only"
)]
async fn an_empty_column_says_so_and_takes_a_drop(pool: PgPool) {
    with_owner(pool, |ui| {
        board_with(ui, &["Fix login"]);
        assert!(ui.shows("Label", "Drop a task here"));
        let card = ui.bounds("card-WEB-1");
        let done = ui.bounds("column-In review");
        ui.drag(card.center(), done.center());
        assert_eq!(ui.list_of("WEB-1"), "In review, 1");
        // The whole column takes a drop, its head included (`Main.dc.html:111`).
        let card = ui.bounds("card-WEB-1");
        let body = ui.bounds("column-Done");
        let head = gpui::point(body.center().x, body.top() - gpui::px(25.));
        ui.drag(card.center(), head);
        assert_eq!(ui.list_of("WEB-1"), "Done, 1");
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn every_board_control_has_a_role_and_a_label(pool: PgPool) {
    with_owner(pool, |ui| {
        board_with(ui, &["Fix login", "Write docs"]);
        let tree = ui.tree();
        let mut controls = 0;
        for node in tree["nodes"].as_object().unwrap().values() {
            let aria = &node["aria"];
            let actions = aria["on_action"].to_string();
            if !(actions.contains("Focus") || actions.contains("Click")) {
                continue;
            }
            controls += 1;
            let role = aria["role"].as_str().unwrap_or_default();
            let label = aria["label"].as_str().unwrap_or_default();
            assert!(
                !matches!(role, "" | "Unknown" | "GenericContainer"),
                "control without a role: {node:#}"
            );
            assert!(
                !label.trim().is_empty(),
                "control without a label: {node:#}"
            );
        }
        // Two cards, two layout tabs, New issue, the sidebar's controls.
        assert!(controls >= 7, "{controls} controls found");
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
#[cfg_attr(debug_assertions, ignore = "frame budgets are for release builds")]
async fn a_2000_card_board_keeps_frames_under_budget(pool: PgPool) {
    with_owner(pool, |ui| {
        new_project(ui, "Website");
        ui.until("the project to be stored", |ui| {
            ui.shows("Button", "New task") && ui.pending() == 0
        });
        ui.bulk_issues("Website", 2_000);
        let started = Instant::now();
        ui.keys("ctrl-b");
        println!(
            "first board frame with 2,000 cards: {:?}",
            started.elapsed()
        );
        ui.keys("j");

        let mut took = Vec::new();
        let mut time = |ui: &mut Ui, keys: &str| {
            let started = Instant::now();
            ui.keys(keys);
            took.push(started.elapsed());
        };
        for round in 0..300 {
            let keys = match round % 6 {
                0 | 1 => "j",
                2 => "right",
                3 => "left",
                4 => "ctrl-down",
                _ => "ctrl-up",
            };
            time(ui, keys);
        }
        let center = ui.cx.update(|window, _| {
            let size = window.viewport_size();
            gpui::point(size.width / 2., size.height / 2.)
        });
        for round in 0..200 {
            let delta = if round < 100 { -40. } else { 40. };
            let started = Instant::now();
            ui.cx.simulate_event(gpui::ScrollEvent {
                position: center,
                delta: gpui::ScrollDelta::Pixels(gpui::point(gpui::px(0.), gpui::px(delta))),
                ..Default::default()
            });
            ui.cx.run_until_parked();
            took.push(started.elapsed());
        }
        took.sort();
        let p99 = took[took.len() * 99 / 100];
        let median = took[took.len() / 2];
        println!("2,000-card board frames: median {median:?}, p99 {p99:?}");
        assert!(
            p99 <= Duration::from_micros(16_700),
            "median {median:?}, p99 {p99:?}"
        );
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
#[cfg_attr(
    not(debug_assertions),
    ignore = "element bounds are recorded in debug builds only"
)]
async fn a_wide_board_scrolls_inside_the_window(pool: PgPool) {
    with_owner(pool, |ui| {
        board_with(ui, &["Fix login"]);
        let width = ui.cx.update(|window, _| window.viewport_size().width);
        let button = ui.bounds("new-issue");
        assert!(
            button.right() <= width,
            "New task at {button:?}, window {width:?}"
        );
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
#[cfg_attr(
    not(debug_assertions),
    ignore = "element bounds are recorded in debug builds only"
)]
async fn the_board_keeps_its_height_beside_an_open_panel_in_a_small_window(pool: PgPool) {
    with_owner(pool, |ui| {
        board_with(ui, &["Fix login", "Write docs", "Ship it"]);
        ui.cx
            .simulate_resize(gpui::size(gpui::px(1280.), gpui::px(800.)));
        ui.click("card-WEB-1");
        ui.until("the panel", |ui| ui.shows("Dialog", "WEB-1"));
        let window = ui.cx.update(|window, _| window.viewport_size());
        let column = ui.bounds("column-Todo");
        assert!(
            column.size.height >= gpui::px(240.),
            "the board has no height beside the panel: {column:?}"
        );
        // The header is taller than this window, so the page scrolls: wheel over the header
        // and the board comes up into view with room to scroll itself.
        let over_header = gpui::point(window.width / 3., gpui::px(120.));
        for _ in 0..20 {
            ui.cx.simulate_event(gpui::ScrollEvent {
                position: over_header,
                delta: gpui::ScrollDelta::Pixels(gpui::point(gpui::px(0.), gpui::px(-60.))),
                ..Default::default()
            });
            ui.cx.run_until_parked();
        }
        let column = ui.bounds("column-Todo");
        assert!(
            column.top() < window.height && column.bottom() <= window.height,
            "the board is not in view after scrolling the page: {column:?} in {window:?}"
        );
        let card = ui.bounds("card-WEB-1");
        assert!(card.size.height > gpui::px(0.), "{card:?}");
    })
    .await;
}

/// The wheel turned over `at` by `x` and `y` pixels.
fn wheel_at(ui: &mut Ui, at: gpui::Point<gpui::Pixels>, x: f32, y: f32) {
    ui.cx.simulate_event(gpui::ScrollEvent {
        position: at,
        delta: gpui::ScrollDelta::Pixels(gpui::point(gpui::px(x), gpui::px(y))),
        ..Default::default()
    });
    ui.cx.run_until_parked();
    // The next turn is a scroll of its own.
    std::thread::sleep(Duration::from_millis(300));
}

#[sqlx::test(migrations = "../../migrations")]
#[cfg_attr(
    any(not(debug_assertions), target_os = "macos"),
    ignore = "element bounds are recorded in debug builds only"
)]
async fn a_wheel_never_moves_the_board_sideways_unless_it_turns_that_way(pool: PgPool) {
    with_owner(pool, |ui| {
        let titles: Vec<String> = (1..=16).map(|n| format!("Card {n}")).collect();
        let titles: Vec<&str> = titles.iter().map(String::as_str).collect();
        board_with(ui, &titles);
        ui.cx
            .simulate_resize(gpui::size(gpui::px(1000.), gpui::px(900.)));
        let (todo, backlog) = (ui.bounds("column-Todo"), ui.bounds("column-Backlog"));
        let left = |ui: &mut Ui| ui.bounds("column-Backlog").left();
        let top = |ui: &mut Ui| ui.maybe_bounds("card-WEB-3").map(|card| card.top());
        let (still, before) = (left(ui), top(ui).unwrap());

        // An empty column, and the ground under it.
        for y in [backlog.center().y, todo.bottom() - gpui::px(40.)] {
            wheel_at(ui, gpui::point(backlog.center().x, y), 0., -120.);
            assert_eq!(left(ui), still, "the board went sideways");
        }
        assert_eq!(top(ui), Some(before), "the other column moved");

        // A long column: its cards, its head and the gap beside it.
        let head = gpui::point(todo.center().x, todo.top() - gpui::px(20.));
        let gap = gpui::point(todo.right() + gpui::px(7.), todo.center().y);
        for at in [todo.center(), head, gap] {
            let was = top(ui).unwrap();
            wheel_at(ui, at, 0., -40.);
            assert_eq!(top(ui), Some(was - gpui::px(40.)), "at {at:?}");
            assert_eq!(left(ui), still);
        }

        // Sideways, and with Shift.
        wheel_at(ui, backlog.center(), -50., 0.);
        assert_eq!(left(ui), still - gpui::px(50.));
        ui.cx.simulate_event(gpui::ScrollEvent {
            position: backlog.center(),
            delta: gpui::ScrollDelta::Pixels(gpui::point(gpui::px(0.), gpui::px(50.))),
            modifiers: gpui::Modifiers::shift(),
            ..Default::default()
        });
        assert_eq!(left(ui), still);
    })
    .await;
}

/// A board of which the first four columns have more tasks than fit. Returns where each column is
/// and the name of its second card.
fn four_long_columns(ui: &mut Ui) -> Vec<(gpui::Bounds<gpui::Pixels>, String)> {
    board_with(ui, &["First"]);
    let (project, states) = ui
        .root
        .read_with(&ui.app, |root, _| {
            let model = root.engine().model();
            let project = model.issues().next().unwrap().project;
            let mut states: Vec<_> = (model.states().filter(|s| s.project == project))
                .map(|s| (s.sort_key.clone(), s.id, s.name.clone()))
                .collect();
            states.sort();
            (project, states)
        })
        .unwrap();
    let states: Vec<_> = states.into_iter().take(4).collect();
    for (at, (_, state, name)) in states.iter().enumerate() {
        for row in 0..14 {
            let op = protocol::Op::CreateIssue {
                id: domain::IssueId::from_uuid(uuid::Uuid::now_v7()),
                project,
                title: format!("{name} {row}"),
                description_md: String::new(),
                state: *state,
                issue_type: domain::IssueType::Task,
                priority: domain::Priority::Medium,
                assignee: None,
                sort_key: serde_json::from_value(format!("b{}{at}", (b'a' + row) as char).into())
                    .unwrap(),
            };
            tell(ui, op);
        }
    }
    ui.until("the server to confirm", |ui| ui.pending() == 0);
    ui.cx
        .simulate_resize(gpui::size(gpui::px(1600.), gpui::px(900.)));
    states
        .iter()
        .map(|(_, state, name)| {
            let card = ui.root.read_with(&ui.app, |root, _| {
                let model = root.engine().model();
                let title = format!("{name} 1");
                let issue = (model.issues()).find(|i| i.state == *state && i.title == title);
                format!("card-WEB-{}", issue.unwrap().number)
            });
            (ui.bounds(&format!("column-{name}")), card.unwrap())
        })
        .collect()
}

#[sqlx::test(migrations = "../../migrations")]
#[cfg_attr(
    not(debug_assertions),
    ignore = "element bounds are recorded in debug builds only"
)]
async fn every_long_column_scrolls_whichever_was_scrolled_before(pool: PgPool) {
    with_owner(pool, |ui| {
        let columns = four_long_columns(ui);
        let tops = |ui: &mut Ui| -> Vec<f32> {
            (columns.iter())
                .map(|(_, card)| {
                    ui.maybe_bounds(card)
                        .map_or(f32::MIN, |card| card.top().into())
                })
                .collect()
        };
        let turn = |ui: &mut Ui, at: usize, steps: usize, way: f32| {
            let center = columns[at].0.center();
            let before = tops(ui);
            ui.hover(center);
            fingers_at(ui, center, steps, way);
            for (other, (was, now)) in before.iter().zip(tops(ui)).enumerate() {
                let right = if other == at {
                    (now - was) * way > 1.
                } else {
                    (now - was).abs() < 0.01
                };
                assert!(
                    right,
                    "turned {at} by {steps} times {way}: {other} went from {was} to {now}"
                );
            }
        };
        // One after another without a pause, down and back up.
        for at in [0, 1, 2, 3, 1, 0, 3, 2] {
            turn(ui, at, 2, -20.);
        }
        for at in [2, 3, 0, 1, 3, 1, 2, 0] {
            turn(ui, at, 2, 20.);
        }
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
#[cfg_attr(
    not(debug_assertions),
    ignore = "element bounds are recorded in debug builds only"
)]
async fn a_scroll_that_moved_the_page_moves_the_column_it_is_taken_to(pool: PgPool) {
    with_owner(pool, |ui| {
        let columns = four_long_columns(ui);
        // The page has a little to go as well.
        ui.cx
            .simulate_resize(gpui::size(gpui::px(1600.), gpui::px(520.)));
        let names = ["Backlog", "Todo"];
        // The first card of each: the one before the second.
        let cards = ["card-WEB-2", "card-WEB-16"];
        let at = |ui: &mut Ui, column: usize| {
            let list = ui.bounds(&format!("column-{}", names[column]));
            gpui::point(columns[column].0.center().x, list.top() + gpui::px(40.))
        };
        let top = |ui: &mut Ui, column: usize| {
            ui.bounds(cards[column]).top() - ui.bounds(&format!("column-{}", names[column])).top()
        };
        let page = |ui: &mut Ui| ui.bounds("board").top();
        // A column without cards: down is for the page, as far as it goes.
        let (top_of_page, empty) = (page(ui), ui.bounds("column-Done").center());
        ui.hover(empty);
        fingers_at(ui, empty, 40, -20.);
        assert!(page(ui) < top_of_page, "the page has nowhere to go");
        // At once on to each column, and on the way back up past its first card, which is for the
        // page again.
        for column in [1, 0, 1] {
            let (place, before) = (at(ui, column), top(ui, column));
            ui.hover(place);
            fingers_at(ui, place, 4, -10.);
            assert_ne!(top(ui, column), before, "column {column} stands still");
            fingers_at(ui, place, 4, 10.);
            std::thread::sleep(Duration::from_millis(300));
            fingers_at(ui, place, 1, 5.);
        }
    })
    .await;
}

/// Fingers on a touchpad: many small steps, one right after the other.
fn fingers_at(ui: &mut Ui, at: gpui::Point<gpui::Pixels>, steps: usize, y: f32) {
    for _ in 0..steps {
        ui.cx.simulate_event(gpui::ScrollEvent {
            position: at,
            delta: gpui::ScrollDelta::Pixels(gpui::point(gpui::px(0.), gpui::px(y))),
            ..Default::default()
        });
    }
    ui.cx.run_until_parked();
}

#[sqlx::test(migrations = "../../migrations")]
#[cfg_attr(
    not(debug_assertions),
    ignore = "element bounds are recorded in debug builds only"
)]
async fn a_column_follows_fingers_however_slowly_they_go_and_turns_back_with_them(pool: PgPool) {
    with_owner(pool, |ui| {
        let titles: Vec<String> = (1..=16).map(|n| format!("Card {n}")).collect();
        let titles: Vec<&str> = titles.iter().map(String::as_str).collect();
        board_with(ui, &titles);
        ui.cx
            .simulate_resize(gpui::size(gpui::px(1000.), gpui::px(900.)));
        let at = ui.bounds("column-Todo").center();
        let top = |ui: &mut Ui| ui.bounds("card-WEB-3").top();
        let start = top(ui);
        let gone = |ui: &mut Ui| f32::from(start - top(ui));

        // Slowly: each step is less than half a pixel.
        fingers_at(ui, at, 200, -0.3);
        assert!((gone(ui) - 60.).abs() < 1., "{} of 60", gone(ui));
        fingers_at(ui, at, 100, 0.2);
        assert!((gone(ui) - 40.).abs() < 1., "{} of 40", gone(ui));

        // Past the top and at once down again, without a pause between.
        fingers_at(ui, at, 10, 20.);
        assert_eq!(top(ui), start, "it stops at its first card");
        fingers_at(ui, at, 3, -10.);
        assert!((gone(ui) - 30.).abs() < 1., "{} of 30", gone(ui));

        // A new turn that begins at the top goes nowhere, and the way back still works.
        wheel_at(ui, at, 0., 60.);
        fingers_at(ui, at, 5, 10.);
        fingers_at(ui, at, 4, -10.);
        assert!((gone(ui) - 40.).abs() < 1., "{} of 40", gone(ui));
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
#[cfg_attr(
    not(debug_assertions),
    ignore = "element bounds are recorded in debug builds only"
)]
async fn dragging_an_empty_place_moves_the_column_or_the_board(pool: PgPool) {
    with_world(pool, |ui, writes| {
        let titles: Vec<String> = (1..=16).map(|n| format!("Card {n}")).collect();
        let titles: Vec<&str> = titles.iter().map(String::as_str).collect();
        board_with(ui, &titles);
        ui.cx
            .simulate_resize(gpui::size(gpui::px(1000.), gpui::px(900.)));
        let before = writes();
        let todo = ui.bounds("column-Todo");
        let left = ui.bounds("column-Backlog").left();
        let top = ui.bounds("card-WEB-3").top();
        let by = |x: f32, y: f32| gpui::point(gpui::px(x), gpui::px(y));

        // Beside the cards, up: the cards follow the pointer, the board stays.
        let edge = gpui::point(todo.left() + gpui::px(3.), todo.center().y);
        ui.cx
            .simulate_mouse_down(edge, gpui::MouseButton::Left, gpui::Modifiers::default());
        ui.drag_to(edge + by(2., -60.));
        assert_eq!(ui.bounds("card-WEB-3").top(), top - gpui::px(60.));
        ui.drag_to(edge + by(30., -10.));
        assert_eq!(ui.bounds("card-WEB-3").top(), top - gpui::px(10.));
        ui.drag_to(edge + by(30., -90.));
        assert_eq!(ui.bounds("card-WEB-3").top(), top - gpui::px(90.));
        assert_eq!(ui.bounds("column-Backlog").left(), left);
        ui.release(edge + by(30., -90.));
        // Let go: the pointer moves nothing any more.
        ui.hover(edge);
        assert_eq!(ui.bounds("card-WEB-3").top(), top - gpui::px(90.));

        // An empty column, sideways.
        let from = ui.bounds("column-Backlog").center() + by(0., 200.);
        ui.cx
            .simulate_mouse_down(from, gpui::MouseButton::Left, gpui::Modifiers::default());
        ui.drag_to(from + by(-90., 4.));
        assert_eq!(ui.bounds("column-Backlog").left(), left - gpui::px(90.));
        ui.drag_to(from + by(-70., 4.));
        assert_eq!(ui.bounds("column-Backlog").left(), left - gpui::px(70.));
        ui.release(from + by(-70., 4.));
        assert_eq!(ui.bounds("card-WEB-3").top(), top - gpui::px(90.));

        // A card in hand is dragged itself, and a press on one still opens it.
        let (card, todo) = (ui.bounds("card-WEB-3"), ui.bounds("column-Todo"));
        ui.hold(card.center(), card.center() + by(0., 60.));
        assert_eq!(ui.bounds("column-Todo").left(), todo.left());
        ui.release(card.center());
        ui.until("the server to confirm", |ui| ui.pending() == 0);
        assert_eq!(writes(), before);
        ui.click("card-WEB-3");
        ui.until("the panel", |ui| ui.shows("Dialog", "WEB-3"));
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
#[cfg_attr(
    not(debug_assertions),
    ignore = "element bounds are recorded in debug builds only"
)]
async fn the_bar_under_the_board_is_in_reach_in_a_low_window_and_follows_the_mouse(pool: PgPool) {
    with_owner(pool, |ui| {
        board_with(ui, &["Fix login"]);
        // Less than the header and the board together need: the page scrolls.
        let window = gpui::size(gpui::px(1000.), gpui::px(480.));
        ui.cx.simulate_resize(window);
        let board = ui.bounds("board");
        assert!(board.bottom() > window.height, "the page fits: {board:?}");
        let left = ui.bounds("column-Backlog").left();
        let shift = |ui: &mut Ui| left - ui.bounds("column-Backlog").left();
        // The column's own edge, then the board's.
        let last = ui.bounds("column-Canceled").right() + gpui::px(1. + 28.);
        let most = last - board.right();
        assert!(most > gpui::px(100.), "the board fits: {most:?}");

        // The bar is short and in the middle. A press beside the thumb goes there.
        let bar = ui.bounds("board-bar");
        assert_eq!(bar.size.width, gpui::px(220.));
        assert!((bar.center().x - board.center().x).abs() < gpui::px(1.));
        let y = bar.center().y;
        assert!(y < window.height, "out of reach: {bar:?}");
        let end = gpui::point(bar.right() - gpui::px(3.), y);
        ui.cx
            .simulate_mouse_down(end, gpui::MouseButton::Left, gpui::Modifiers::default());
        ui.cx
            .simulate_mouse_up(end, gpui::MouseButton::Left, gpui::Modifiers::default());
        ui.cx.run_until_parked();
        assert!(
            (shift(ui) - most).abs() < gpui::px(1.),
            "{:?} of {most:?}",
            shift(ui)
        );
        assert!(ui.bounds("column-Canceled").right() < board.right());

        // The thumb goes along with the mouse, also when it leaves the bar.
        let share = board.size.width / (board.size.width + most);
        let travel = bar.size.width * (1. - share);
        let grab = gpui::point(bar.right() - gpui::px(20.), y);
        ui.hover(grab);
        ui.cx
            .simulate_mouse_down(grab, gpui::MouseButton::Left, gpui::Modifiers::default());
        ui.drag_to(gpui::point(grab.x - travel / 2., y - gpui::px(90.)));
        // It is drawn at most 120 times a second.
        ui.wait(20);
        assert!(
            (shift(ui) - most / 2.).abs() < gpui::px(6.),
            "{:?} of {most:?}",
            shift(ui)
        );
        ui.release(gpui::point(board.left(), y));
        ui.wait(20);
        assert!(shift(ui).abs() < gpui::px(1.), "{:?}", shift(ui));
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
#[cfg_attr(
    not(debug_assertions),
    ignore = "element bounds are recorded in debug builds only"
)]
async fn a_card_held_at_a_column_edge_scrolls_the_column(pool: PgPool) {
    with_owner(pool, |ui| {
        let titles: Vec<String> = (1..=16).map(|n| format!("Card {n}")).collect();
        let titles: Vec<&str> = titles.iter().map(String::as_str).collect();
        board_with(ui, &titles);
        let column = ui.bounds("column-Todo");
        // A tall column stops at the board's height and scrolls inside.
        let board = ui.bounds("board");
        assert!(column.bottom() <= board.bottom(), "{column:?} in {board:?}");
        let card = ui.bounds("card-WEB-1");
        let top = |ui: &mut Ui| ui.bounds("card-WEB-2").top();
        let before = top(ui);

        // Held in the middle, nothing scrolls however long.
        ui.hold(card.center(), column.center());
        ui.wait(500);
        assert_eq!(top(ui), before, "no scroll away from the edges");

        // Held near the bottom edge, the column scrolls on its own.
        let edge = gpui::point(column.center().x, column.bottom() - gpui::px(12.));
        ui.drag_to(edge);
        ui.wait(500);
        let scrolled = ui.maybe_bounds("card-WEB-2").map(|b| b.top());
        assert!(
            scrolled.is_none_or(|now| now < before),
            "the column scrolled: {before:?} -> {scrolled:?}"
        );

        // Back in the middle, it stops.
        ui.drag_to(column.center());
        ui.wait(50);
        let first_shown = |ui: &mut Ui| {
            (2..=16).find_map(|n| {
                ui.maybe_bounds(&format!("card-WEB-{n}"))
                    .map(|b| (n, b.top()))
            })
        };
        let stopped = first_shown(ui);
        ui.wait(500);
        assert_eq!(first_shown(ui), stopped, "it stops off the edge");
        ui.release(column.center());
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
#[cfg_attr(
    not(debug_assertions),
    ignore = "element bounds are recorded in debug builds only"
)]
async fn a_drag_in_a_scrolled_column_lands_under_the_pointer(pool: PgPool) {
    with_owner(pool, |ui| {
        let titles: Vec<String> = (1..=16).map(|n| format!("Card {n}")).collect();
        let titles: Vec<&str> = titles.iter().map(String::as_str).collect();
        board_with(ui, &titles);
        let column = ui.bounds("column-Todo");
        ui.cx.simulate_event(gpui::ScrollEvent {
            position: column.center(),
            delta: gpui::ScrollDelta::Pixels(gpui::point(gpui::px(0.), gpui::px(-2250.))),
            ..Default::default()
        });
        ui.cx.run_until_parked();
        let card = ui.bounds("card-WEB-12");
        let target = ui.bounds("card-WEB-13");
        // Lower half of WEB-13: the slot after it.
        let below = gpui::point(target.center().x, target.bottom() - gpui::px(4.));
        ui.drag(card.center(), below);
        let order = ui.items_in("Todo");
        let at = |label: &str| order.iter().position(|item| item.starts_with(label));
        assert!(
            at("WEB-13 ") < at("WEB-12 ") && at("WEB-12 ") < at("WEB-14 "),
            "{order:?}"
        );
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
#[cfg_attr(
    not(debug_assertions),
    ignore = "element bounds are recorded in debug builds only"
)]
async fn a_slow_drag_past_the_gap_lands_where_released(pool: PgPool) {
    with_owner(pool, |ui| {
        board_with(ui, &["Fix login", "Write docs", "Ship it", "Plan v2"]);
        let first = ui.bounds("card-WEB-1");
        let third = ui.bounds("card-WEB-3");
        let x = first.center().x;
        // Down the column a few pixels at a time, so the gap opens and moves along.
        let path: Vec<_> =
            std::iter::successors(Some(first.center().y), |y| Some(*y + gpui::px(6.)))
                .skip(1)
                .take(39)
                .map(|y| gpui::point(x, y))
                .collect();
        // While dragging, the dimmed card keeps its place and the gap pushes the cards below it
        // down a slot: the gap now sits where WEB-3 was drawn before the drag, and the drop
        // lands in the gap the user sees, between WEB-2 and WEB-3.
        let release = gpui::point(x, third.bottom() - gpui::px(4.));
        ui.drag_through(first.center(), &path, release);
        assert_eq!(
            ui.items_in("Todo"),
            [
                "WEB-2 Write docs",
                "WEB-1 Fix login",
                "WEB-3 Ship it",
                "WEB-4 Plan v2"
            ]
        );
    })
    .await;
}

/// "Website" with `titles` in Todo, as a list, nothing selected and everything confirmed.
pub(in crate::views) fn list_with(ui: &mut Ui, titles: &[&str]) {
    board_with(ui, titles);
    ui.keys("ctrl-b");
}

/// The `toggled` state ("True"/"False") of the node with `role` whose label starts with `label`.
fn expanded(ui: &mut Ui, role: &str, label: &str) -> Option<bool> {
    let tree = ui.tree();
    tree["nodes"]
        .as_object()
        .unwrap()
        .values()
        .find(|node| node["aria"]["role"] == role && node["aria"]["label"].as_str() == Some(label))
        .and_then(|node| node["aria"]["expanded"].as_bool())
}

fn toggled(ui: &mut Ui, role: &str, label: &str) -> Option<String> {
    let tree = ui.tree();
    tree["nodes"]
        .as_object()
        .unwrap()
        .values()
        .find(|node| {
            node["aria"]["role"] == role
                && node["aria"]["label"]
                    .as_str()
                    .is_some_and(|l| l.starts_with(label))
        })
        .and_then(|node| node["aria"]["toggled"].as_str().map(str::to_owned))
}

/// Gives the `row`th issue (1-based, list order) the priority typed as `query`.
fn prioritise(ui: &mut Ui, row: usize, query: &str) {
    ui.keys("escape");
    for _ in 0..row {
        ui.keys("j");
    }
    ui.keys("p");
    ui.type_text(query);
    ui.keys("enter");
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_filter_button_opens_the_assignee_menu(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login", "Write docs"]);
        ui.keys("j a");
        ui.type_text("ada");
        ui.keys("enter");
        assert!(ui.shows("Image", "Assigned to ada"), "{:#?}", ui.nodes());
        ui.click("filter");
        assert!(ui.shows("Menu", "Filter by assignee"), "{:#?}", ui.nodes());
        assert!(ui.focused().starts_with("ada"), "{}", ui.focused());
        assert_eq!(
            toggled(ui, "MenuItemCheckBox", "ada").as_deref(),
            Some("False")
        );

        ui.click("filter-ada");
        assert_eq!(
            toggled(ui, "MenuItemCheckBox", "ada").as_deref(),
            Some("True")
        );
        assert!(
            ui.shows("Menu", "Filter by assignee"),
            "a tick keeps the menu open"
        );
        assert_eq!(ui.items_in("Tasks"), ["WEB-1 Fix login"]);
        assert!(ui.shows("Button", "Filter · 1"), "{:#?}", ui.nodes());

        // Esc closes it, back on the button; the button opens it again and closes it too.
        ui.keys("escape");
        assert!(!ui.shows("Menu", "Filter by assignee"));
        assert!(ui.focused().starts_with("Filter"), "{}", ui.focused());
        ui.click("filter");
        assert!(
            ui.focused().starts_with("ada"),
            "reopened: {}",
            ui.focused()
        );
        ui.press("space");
        assert!(
            ui.shows("Button", "Filter"),
            "Space unticks, as a click does"
        );
        assert_eq!(ui.items_in("Tasks").len(), 2);
        ui.click("filter");
        assert!(!ui.shows("Menu", "Filter by assignee"), "{:#?}", ui.nodes());

        // Down walks the rows round the end; a press outside closes the menu.
        ui.click("filter");
        ui.keys("down");
        assert!(ui.focused().starts_with("Status, milestone"));
        ui.keys("down");
        assert!(
            ui.focused().starts_with("ada"),
            "one person and the last row, so Down comes round: {}",
            ui.focused()
        );
        ui.click("search-tasks");
        assert!(!ui.shows("Menu", "Filter by assignee"), "{:#?}", ui.nodes());

        // F from the menu swaps it for the full filter.
        ui.click("filter");
        ui.keys("escape");
        ui.click("filter");
        ui.keys("f");
        assert!(ui.shows("ListBox", "Filter"), "{:#?}", ui.nodes());
        assert!(!ui.shows("Menu", "Filter by assignee"));
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn filter_by_keyboard_with_a_count(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login", "Write docs", "Ship it"]);
        prioritise(ui, 1, "urgent");
        ui.keys("f");
        assert!(ui.shows("ListBox", "Filter"), "{:#?}", ui.nodes());
        assert_eq!(
            toggled(ui, "ListBoxOption", "Urgent, Priority").as_deref(),
            Some("False")
        );
        ui.type_text("urgent");
        ui.keys("enter");
        assert!(ui.shows("ListBox", "Filter"), "Enter keeps the filter open");
        assert_eq!(
            toggled(ui, "ListBoxOption", "Urgent, Priority").as_deref(),
            Some("True")
        );
        ui.keys("escape");
        assert!(!ui.shows("ListBox", "Filter"));
        assert_eq!(ui.items_in("Tasks"), ["WEB-1 Fix login"]);
        assert!(ui.shows("Button", "Filter · 1"), "{:#?}", ui.nodes());

        // A second facet narrows further; a facet with two options widens it.
        ui.keys("f");
        ui.type_text("high");
        ui.keys("enter escape");
        assert_eq!(ui.items_in("Tasks"), ["WEB-1 Fix login"]);
        ui.keys("f");
        ui.type_text("urgent");
        ui.keys("enter escape");
        assert!(
            ui.shows("Label", "No tasks match these filters. Press Shift+F"),
            "{:#?}",
            ui.nodes()
        );
        ui.keys("shift-f");
        assert_eq!(ui.items_in("Tasks").len(), 3);
        assert!(
            !ui.shows("Button", "Filter ·"),
            "the count goes with the filters"
        );
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_filter_applies_to_the_board_too(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login", "Write docs", "Ship it"]);
        prioritise(ui, 2, "high");
        ui.keys("escape f");
        ui.type_text("high");
        ui.keys("enter escape ctrl-b");
        assert_eq!(ui.items_in("Todo"), ["WEB-2 Write docs"]);
        assert!(ui.shows("List", "Todo, 1"), "{:#?}", ui.nodes());
    })
    .await;
}

/// Milestone and release show in the list and on cards once a project has them, open their picker
/// from the row, and narrow and group the list.
#[sqlx::test(migrations = "../../migrations")]
#[cfg_attr(
    not(debug_assertions),
    ignore = "element bounds are recorded in debug builds only"
)]
async fn milestone_and_release_show_filter_and_group_where_the_tasks_are(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login", "Write docs"]);
        assert!(!ui.shows("ColumnHeader", "Milestone"), "none yet");
        ui.keys("escape j shift-m");
        ui.type_text("Beta");
        ui.keys("enter");
        ui.until("saved", |ui| ui.pending() == 0);
        assert!(ui.shows("ColumnHeader", "Milestone"), "{:#?}", ui.nodes());
        assert!(!ui.shows("ColumnHeader", "Release"), "still none");
        assert!(ui.shows("Button", "Change milestone, Beta"));

        // The row's own cell opens the picker for that row.
        ui.click("milestone-WEB-2");
        ui.type_text("Beta");
        ui.press("enter");
        ui.until("saved", |ui| ui.pending() == 0);
        assert!(!ui.shows("Button", "Change milestone, none"));

        let (project, task) = ui
            .root
            .read_with(&ui.app, |root, _| {
                let model = root.engine().model();
                let task = model.issues().find(|i| i.title == "Write docs").unwrap();
                (task.project, task.id)
            })
            .unwrap();
        let version = domain::MilestoneId::from_uuid(uuid::Uuid::now_v7());
        tell(
            ui,
            protocol::Op::CreateMilestone {
                id: version,
                project,
                name: "2.0".to_owned(),
                target: None,
                sort_key: domain::SortKey::between(None, None).unwrap(),
                description: String::new(),
                kind: domain::MilestoneKind::Release,
            },
        );
        tell(
            ui,
            protocol::Op::UpdateIssue {
                id: task,
                patch: protocol::IssuePatch {
                    release: Some(protocol::Set::To(version)),
                    ..protocol::IssuePatch::default()
                },
            },
        );
        assert!(
            ui.shows("Button", "Change release, 2.0"),
            "{:#?}",
            ui.nodes()
        );

        // The Filter button's menu leads to every filter.
        ui.click("filter");
        ui.click("filter-more");
        assert!(ui.shows("ListBox", "Filter"), "{:#?}", ui.nodes());
        ui.type_text("2.0");
        ui.keys("enter escape");
        assert!(ui.shows("Button", "Filter · 1"), "{:#?}", ui.nodes());
        assert_eq!(ui.items_in("Tasks"), ["WEB-2 Write docs"]);
        ui.keys("shift-f");

        ui.click("group");
        ui.type_text("release");
        ui.press("enter");
        assert!(ui.shows("Button", "Group: Release"));
        for heading in ["2.0, 1", "No release, 1"] {
            assert!(ui.shows("Heading", heading), "{heading}: {:#?}", ui.nodes());
        }

        ui.keys("ctrl-b");
        assert!(ui.shows("Label", "In milestone Beta"), "{:#?}", ui.nodes());
        assert!(ui.shows("Label", "In release 2.0"));
        assert!(!ui.shows("Button", "Group: "), "a board has its columns");
    })
    .await;
}

/// The list groups by milestone in sort order, then "No milestone" (UX-06 D11). The choice is
/// view state only: a saved view keeps its own grouping (D13).
#[sqlx::test(migrations = "../../migrations")]
async fn the_list_groups_by_milestone_without_saving_it(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login", "Write docs", "Ship it"]);
        for (row, milestone) in [(1, "Beta"), (3, "Alpha")] {
            ui.keys("escape");
            for _ in 0..row {
                ui.keys("j");
            }
            ui.keys("shift-m");
            ui.type_text(milestone);
            ui.keys("enter");
            ui.until("saved", |ui| ui.pending() == 0);
        }

        ui.keys("escape shift-g");
        assert!(ui.shows("ListBox", "Group by"), "{:#?}", ui.nodes());
        ui.type_text("milest");
        ui.keys("enter");
        for heading in ["Beta, 1", "Alpha, 1", "No milestone, 1"] {
            assert!(ui.shows("Heading", heading), "{heading}: {:#?}", ui.nodes());
        }
        assert_eq!(
            ui.items_in("Tasks"),
            ["WEB-1 Fix login", "WEB-3 Ship it", "WEB-2 Write docs"]
        );

        // A saved view keeps the grouping below, and says so.
        ui.keys("escape ctrl-shift-v");
        ui.type_text("Plan");
        ui.keys("enter");
        assert!(
            ui.shows(
                "Alert",
                "Saved view “Plan”. Milestone grouping is not saved; it opens as Group: Status."
            ),
            "{:#?}",
            ui.nodes()
        );

        // Any other grouping takes over again.
        ui.keys("escape shift-g");
        ui.type_text("prio");
        ui.keys("enter");
        assert!(!ui.shows("Heading", "Beta"));
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
#[cfg_attr(
    not(debug_assertions),
    ignore = "element bounds are recorded in debug builds only"
)]
async fn group_and_order_pickers(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login", "Write docs", "Ship it"]);
        prioritise(ui, 1, "low");
        prioritise(ui, 3, "urgent");
        ui.until("the server to confirm", |ui| ui.pending() == 0);

        ui.keys("shift-g");
        assert!(ui.shows("ListBox", "Group by"), "{:#?}", ui.nodes());
        ui.type_text("prio");
        ui.keys("enter");
        for heading in ["Urgent, 1", "Low, 1", "No priority, 1"] {
            assert!(ui.shows("Heading", heading), "{heading}: {:#?}", ui.nodes());
        }
        assert_eq!(
            ui.items_in("Tasks"),
            ["WEB-3 Ship it", "WEB-1 Fix login", "WEB-2 Write docs"]
        );

        ui.keys("shift-g");
        ui.type_text("no gr");
        ui.keys("enter");
        assert!(!ui.shows("Heading", "Todo"));
        ui.keys("shift-o");
        assert!(ui.shows("ListBox", "Order by"));
        ui.type_text("newest");
        ui.keys("enter");
        assert_eq!(
            ui.items_in("Tasks"),
            ["WEB-3 Ship it", "WEB-2 Write docs", "WEB-1 Fix login"]
        );
        ui.keys("shift-o");
        ui.type_text("prio");
        ui.keys("enter");
        assert_eq!(
            ui.items_in("Tasks"),
            ["WEB-3 Ship it", "WEB-1 Fix login", "WEB-2 Write docs"]
        );
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
#[cfg_attr(
    not(debug_assertions),
    ignore = "element bounds are recorded in debug builds only"
)]
async fn save_open_and_delete_a_view_with_undo(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login", "Write docs", "Ship it"]);
        prioritise(ui, 2, "high");
        ui.keys("escape f");
        ui.type_text("high");
        ui.keys("enter escape");
        ui.keys("ctrl-shift-v");
        assert_eq!(ui.focused(), "View name");
        ui.type_text("  Hot  ");
        ui.keys("enter");
        assert!(ui.shows("Alert", "Saved view “Hot”."), "{:#?}", ui.nodes());
        assert!(palette_finds_view(ui, "Hot"));
        ui.until("the server to confirm", |ui| ui.pending() == 0);

        // Somewhere else, then back through Ctrl+K: filter and layout come back.
        ui.keys("shift-f ctrl-b");
        open_view_from_palette(ui, "Hot");
        assert_eq!(ui.items_in("Tasks"), ["WEB-2 Write docs"]);
        assert!(ui.shows("Button", "Filter · 1"));
        assert!(ui.shows("Toolbar", "View Hot"));

        ui.keys("ctrl-shift-delete");
        ui.confirm();
        assert!(ui.shows("Alert", "Deleted view “Hot”."));
        assert!(ui.shows("Button", "Undo"));
        assert!(!palette_finds_view(ui, "Hot"));
        ui.keys("ctrl-z");
        ui.until("the view to come back", |ui| palette_finds_view(ui, "Hot"));
        ui.until("the server to confirm", |ui| ui.pending() == 0);

        // A name is required.
        ui.keys("ctrl-shift-v");
        ui.type_text("   ");
        ui.keys("enter");
        assert!(ui.shows("Alert", "Give the view a name first."));
        ui.keys("escape");
        assert!(!ui.shows("TextInput", "View name"));
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
#[cfg_attr(
    not(debug_assertions),
    ignore = "element bounds are recorded in debug builds only"
)]
async fn a_saved_view_reaches_the_owners_other_window_only(pool: PgPool) {
    let world = World::start(pool).await;
    let bob = world.member("member").await;
    let (laptop, desktop, bobs) = (
        world.token(world.owner).await,
        world.token(world.owner).await,
        world.token(bob).await,
    );
    let (server, workspace, owner) = (world.server, world.workspace, world.owner);
    tokio::task::spawn_blocking(move || {
        let a = &mut Ui::open(server, workspace, owner, &laptop);
        list_with(a, &["Fix login"]);
        give_project(a, &[bob]);
        let b = &mut Ui::open(server, workspace, owner, &desktop);
        let c = &mut Ui::open(server, workspace, bob, &bobs);
        b.until("the project", |ui| ui.shows("TreeItem", "Website"));
        c.until("the task", |ui| ui.shows("ListItem", "WEB-1 Fix login"));
        a.keys("ctrl-shift-v");
        a.type_text("Mine");
        a.keys("enter");
        a.until("the server to confirm", |ui| ui.pending() == 0);
        b.until("the view on the owner's other window", |ui| {
            palette_finds_view(ui, "Mine")
        });
        // Bob has caught up past the save once a later issue reaches him.
        a.keys("c");
        a.type_text("Later");
        a.keys("enter escape");
        c.until("a later change", |ui| ui.shows("ListItem", "WEB-2 Later"));
        assert!(!palette_finds_view(c, "Mine"), "{:#?}", c.nodes());
    })
    .await
    .unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
#[cfg_attr(
    not(debug_assertions),
    ignore = "element bounds are recorded in debug builds only"
)]
async fn a_row_dragged_onto_another_lands_above_it_in_its_group(pool: PgPool) {
    with_world(pool, |ui, writes| {
        list_with(ui, &["Fix login", "Write docs", "Ship it"]);
        let before = writes();
        let from = ui.bounds("row-WEB-3").center();
        ui.drag(from, from);
        ui.until("saved", |ui| ui.pending() == 0);
        assert_eq!(writes(), before, "a drop on itself writes nothing");

        let onto = ui.bounds("row-WEB-1").center();
        ui.drag(from, onto);
        assert_eq!(
            ui.items_in("Tasks"),
            ["WEB-3 Ship it", "WEB-1 Fix login", "WEB-2 Write docs"]
        );
        assert!(ui.shows("Alert", "WEB-3 moved."), "{:#?}", ui.nodes());

        // Onto a row in another status: it takes that status too.
        ui.click("status-WEB-2");
        ui.type_text("in progress");
        ui.keys("enter");
        assert!(ui.shows("Heading", "In progress, 1"), "{:#?}", ui.nodes());
        let from = ui.bounds("row-WEB-1").center();
        let onto = ui.bounds("row-WEB-2").center();
        ui.drag(from, onto);
        assert!(ui.shows("Heading", "In progress, 2"), "{:#?}", ui.nodes());
        assert!(ui.shows("Heading", "Todo, 1"));
        ui.until("saved", |ui| ui.pending() == 0);
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn ctrl_a_picks_every_task_and_z_folds_every_group(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login", "Write docs"]);
        ui.keys("j ctrl-a");
        assert!(ui.shows("Status", "2 tasks selected"), "{:#?}", ui.nodes());
        ui.keys("ctrl-a");
        assert!(
            !ui.shows("Toolbar", "Bulk actions"),
            "a second Ctrl+A clears the pick"
        );

        ui.keys("z");
        assert!(
            ui.items_in("Tasks")
                .iter()
                .all(|row| !row.starts_with("WEB-")),
            "{:?}",
            ui.items_in("Tasks")
        );
        // Keys still work with the rows folded away.
        ui.keys("z");
        assert_eq!(
            ui.items_in("Tasks")
                .iter()
                .filter(|row| row.starts_with("WEB-"))
                .count(),
            2
        );
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_bulk_bar_marks_picked_tasks_done_or_in_review(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login", "Write docs", "Ship it"]);
        assert!(!ui.shows("Toolbar", "Bulk actions"));
        ui.keys("j x j x");
        assert!(ui.shows("Toolbar", "Bulk actions"), "{:#?}", ui.nodes());
        assert!(ui.shows("Status", "2 tasks selected"));
        ui.click("bulk-review");
        assert!(ui.shows("Heading", "In review, 2"), "{:#?}", ui.nodes());
        assert!(ui.shows("Alert", "2 tasks moved to In review."));
        assert!(!ui.shows("Toolbar", "Bulk actions"), "the picks clear");

        ui.click("check-WEB-3");
        ui.click("bulk-done");
        assert!(ui.shows("Heading", "Done, 1"), "{:#?}", ui.nodes());
        assert!(ui.shows("Alert", "1 task marked done."));
        // Focus leaves the bar with it, so keys keep working.
        assert!(!ui.focused().starts_with("Mark done"), "{}", ui.focused());
        // The done one again: nothing to change, and the picks clear.
        ui.click("check-WEB-3");
        ui.click("bulk-done");
        assert!(
            ui.shows("Alert", "They are already done."),
            "{:#?}",
            ui.nodes()
        );
        assert!(!ui.shows("Toolbar", "Bulk actions"));

        ui.keys("x");
        assert!(ui.shows("Toolbar", "Bulk actions"));
        ui.click("bulk-clear");
        assert!(!ui.shows("Toolbar", "Bulk actions"));
        assert!(
            !ui.focused().starts_with("Clear selection"),
            "{}",
            ui.focused()
        );
        ui.until("saved", |ui| ui.pending() == 0);
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn x_selects_rows_and_s_changes_them_all(pool: PgPool) {
    with_world(pool, |ui, writes| {
        list_with(ui, &["Fix login", "Write docs", "Ship it"]);
        ui.keys("j x j j x");
        assert!(ui.shows("Status", "2 tasks selected"), "{:#?}", ui.nodes());
        assert_eq!(toggled(ui, "ListItem", "WEB-1").as_deref(), Some("True"));
        assert_eq!(toggled(ui, "ListItem", "WEB-2").as_deref(), Some("False"));
        let before = writes();
        ui.keys("s");
        ui.type_text("done");
        ui.keys("enter");
        assert!(ui.shows("Heading", "Done, 2"), "{:#?}", ui.nodes());
        assert!(ui.shows("Heading", "Todo, 1"));
        ui.until("the server to confirm", |ui| ui.pending() == 0);
        assert_eq!(writes() - before, 2, "one write per selected task");
        // X again takes a row out; Esc clears the rest.
        ui.keys("x");
        assert!(ui.shows("Status", "1 task selected"));
        ui.keys("escape");
        assert!(!ui.shows("Status", "selected"));
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
#[cfg_attr(
    not(debug_assertions),
    ignore = "element bounds are recorded in debug builds only"
)]
async fn row_cells_open_their_pickers(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login"]);
        ui.click("priority-WEB-1");
        assert!(ui.shows("ListBox", "Priority"), "{:#?}", ui.nodes());
        assert!(
            !ui.shows("Dialog", "WEB-1"),
            "a cell does not open the panel"
        );
        ui.type_text("high");
        ui.keys("enter");
        assert!(ui.shows("Image", "High priority"), "{:#?}", ui.nodes());
        ui.click("status-WEB-1");
        assert!(ui.shows("ListBox", "Status"));
        ui.keys("escape");
        ui.click("assignee-WEB-1");
        assert!(ui.shows("ListBox", "Assignee"));
        ui.type_text("ada");
        ui.keys("enter");
        assert!(ui.shows("Image", "Assigned to ada"), "{:#?}", ui.nodes());
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn every_view_bar_control_has_a_role_and_a_label(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login"]);
        ui.keys("f");
        ui.type_text("todo");
        ui.keys("enter escape j x");
        let nodes = ui.nodes();
        for (role, label) in [
            ("Toolbar", "View"),
            ("TextInput", "Search tasks"),
            ("Button", "Filter · 1"),
            ("Tab", "List"),
            ("Button", "Change priority"),
            ("Button", "Change status"),
            ("Button", "Change assignee"),
            ("Status", "1 task selected"),
        ] {
            assert!(
                nodes.iter().any(|(r, l)| r == role && l.starts_with(label)),
                "{role} {label}: {nodes:#?}"
            );
        }
        assert!(
            nodes
                .iter()
                .all(|(role, label)| role != "Button" || !label.is_empty()),
            "{nodes:#?}"
        );
        ui.keys("escape f");
        let tree = ui.tree();
        let options: Vec<_> = tree["nodes"]
            .as_object()
            .unwrap()
            .values()
            .filter(|node| node["aria"]["role"] == "ListBoxOption")
            .collect();
        assert!(options.len() > 10, "{options:#?}");
        assert!(
            options.iter().all(|o| o["aria"]["toggled"].is_string()),
            "every filter option says whether it is on"
        );
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
#[cfg_attr(debug_assertions, ignore = "budget is for release builds")]
async fn filtering_10k_issues_fits_a_frame(pool: PgPool) {
    let world = World::start(pool).await;
    let (first, second) = (
        world.token(world.owner).await,
        world.token(world.owner).await,
    );
    let (server, workspace, owner) = (world.server, world.workspace, world.owner);
    tokio::task::spawn_blocking(move || {
        let ui = &mut Ui::open(server, workspace, owner, &first);
        new_project(ui, "Website");
        ui.until("the project to be stored", |ui| {
            ui.shows("Button", "New task") && ui.pending() == 0
        });
    })
    .await
    .unwrap();
    world.seed_issues("WEB", 10_000).await;
    tokio::task::spawn_blocking(move || {
        let ui = &mut Ui::open(server, workspace, owner, &second);
        ui.until("10,000 tasks", |ui| {
            ui.root
                .read_with(&ui.app, |root, _| root.engine().model().issues().count())
                .unwrap()
                == 10_000
        });
        ui.until("the window to show them", |ui| {
            ui.shows("Heading", "Website")
        });
        let mut took = Vec::new();
        for round in 0..40 {
            let started = Instant::now();
            ui.root
                .update(&mut ui.app, |this, _, cx| {
                    let value = match round % 4 {
                        0 => Value::Priority(domain::Priority::Urgent),
                        1 => Value::Grouping(domain::Grouping::Assignee),
                        2 => Value::Order(domain::Order::Priority),
                        _ => Value::Grouping(domain::Grouping::Status),
                    };
                    match value {
                        Value::Priority(_) => this.toggle_filter(value, cx),
                        _ => this.set_arrangement(value, cx),
                    }
                    let project = this.selected.unwrap();
                    this.list.refresh(&this.engine, project, "WEB", &this.view);
                })
                .unwrap();
            took.push(started.elapsed());
        }
        took.sort();
        let worst = took[took.len() - 1];
        println!(
            "10k tasks, filter/group/order rebuild: median {:?}, worst {worst:?}",
            took[took.len() / 2]
        );
        assert!(worst < Duration::from_millis(16), "{worst:?}");
    })
    .await
    .unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_panel_edits_its_own_issue_even_with_rows_picked(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login", "Write docs", "Ship it"]);
        ui.keys("j x j x j");
        ui.press("enter");
        ui.until("the panel", |ui| ui.shows("Dialog", "WEB-3"));
        ui.keys("p");
        ui.type_text("high");
        ui.keys("enter");
        let high: Vec<u32> = ui
            .root
            .read_with(&ui.app, |root, _| {
                root.engine()
                    .model()
                    .issues()
                    .filter(|i| i.priority == domain::Priority::High)
                    .map(|i| i.number)
                    .collect()
            })
            .unwrap();
        assert_eq!(high, [3], "only the open task changes");
    })
    .await;
}

/// The palette's result labels, top to bottom.
fn results(ui: &mut Ui) -> Vec<String> {
    let tree = ui.tree();
    let nodes = tree["nodes"].as_object().unwrap();
    let Some((root, _)) = nodes
        .iter()
        .find(|(_, n)| n["aria"]["role"] == "ListBox" && n["aria"]["label"] == "Results")
    else {
        return Vec::new();
    };
    let mut found = Vec::new();
    let mut stack = vec![root.clone()];
    while let Some(id) = stack.pop() {
        let node = &tree["nodes"][&id];
        if node["aria"]["role"] == "ListBoxOption" {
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

/// The active result, read from the accessibility tree.
/// Whether Ctrl+K finds the saved view `name`; the palette closes again.
fn palette_finds_view(ui: &mut Ui, name: &str) -> bool {
    ui.keys("ctrl-k");
    ui.type_text(name);
    let found = ui.shows("ListBoxOption", &format!("{name}, Saved view"));
    ui.keys("escape");
    found
}

/// Opens the saved view `name` from Ctrl+K.
fn open_view_from_palette(ui: &mut Ui, name: &str) {
    ui.keys("ctrl-k");
    ui.type_text(name);
    let target = format!("{name}, Saved view");
    for _ in 0..20 {
        if selected(ui, "ListBoxOption", "").as_deref() == Some(target.as_str()) {
            break;
        }
        ui.keys("down");
    }
    assert_eq!(
        selected(ui, "ListBoxOption", "").as_deref(),
        Some(target.as_str())
    );
    ui.keys("enter");
}

/// The label of the selected node with `role` whose label starts with `prefix`.
fn selected(ui: &mut Ui, role: &str, prefix: &str) -> Option<String> {
    let tree = ui.tree();
    tree["nodes"]
        .as_object()
        .unwrap()
        .values()
        .find(|n| {
            n["aria"]["role"] == role
                && n["aria"]["selected"] == true
                && n["aria"]["label"]
                    .as_str()
                    .is_some_and(|l| l.starts_with(prefix))
        })
        .and_then(|n| n["aria"]["label"].as_str().map(str::to_owned))
}

#[sqlx::test(migrations = "../../migrations")]
async fn undo_of_an_issue_archived_since_says_so(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login"]);
        ui.keys("escape j p");
        ui.type_text("urgent");
        ui.keys("enter");
        assert!(ui.shows("Image", "Urgent"));
        ui.root
            .update(&mut ui.app, |this, _, cx| {
                let id = this.engine.model().issues().next().unwrap().id;
                let patch = protocol::IssuePatch {
                    archived: Some(true),
                    ..Default::default()
                };
                this.mutate(protocol::Op::UpdateIssue { id, patch }, cx);
            })
            .unwrap();
        ui.keys("ctrl-z");
        assert!(
            ui.shows(
                "Alert",
                "That item is no longer available, so there is nothing to undo."
            ),
            "{:#?}",
            ui.nodes()
        );
        ui.keys("ctrl-z");
        assert!(ui.shows("Alert", "Nothing to undo."), "the step is used up");
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn at_100_views_saving_and_restoring_say_why_not(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login"]);
        let full = "You keep 100 saved views in this project, the most allowed. Delete one first.";
        let save = |ui: &mut Ui, name: &str| {
            ui.keys("ctrl-shift-v");
            ui.type_text(name);
            ui.keys("enter");
        };
        let add = |ui: &mut Ui, names: std::ops::Range<u8>| {
            ui.root
                .update(&mut ui.app, |this, _, cx| {
                    let project = this.selected.unwrap();
                    for n in names {
                        let op = protocol::Op::SaveView {
                            id: domain::ViewId::from_uuid(uuid::Uuid::now_v7()),
                            project,
                            name: format!("V{n}"),
                            filter: domain::Filter::default(),
                            grouping: domain::Grouping::Status,
                            order: domain::Order::Manual,
                            layout: domain::Layout::List,
                        };
                        this.mutate(op, cx);
                    }
                })
                .unwrap();
        };
        add(ui, 0..99);
        save(ui, "Keep");
        assert!(ui.shows("Alert", "Saved view “Keep”."), "{:#?}", ui.nodes());
        ui.keys("ctrl-shift-delete");
        ui.confirm();
        assert!(ui.shows("Alert", "Deleted view “Keep”."));
        add(ui, 99..100);

        let newest = |ui: &mut Ui| {
            ui.nodes()
                .into_iter()
                .filter(|(role, _)| role == "Alert")
                .map(|(_, label)| label)
                .next_back()
        };
        save(ui, "Extra");
        assert_eq!(newest(ui).as_deref(), Some(full), "{:#?}", ui.nodes());
        assert!(!ui.shows("ListItem", "Extra"));

        ui.keys("escape ctrl-z");
        assert_eq!(newest(ui).as_deref(), Some(full), "{:#?}", ui.nodes());
        assert!(
            !ui.shows("ListItem", "Keep"),
            "the deleted view stays deleted"
        );
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn tab_steps_through_the_palette_and_stays_in_it(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login"]);
        ui.keys("ctrl-k");
        assert_eq!(
            selected(ui, "ListBoxOption", "").as_deref(),
            Some("Home, G then H")
        );
        ui.keys("tab tab tab");
        assert_eq!(
            selected(ui, "ListBoxOption", "").as_deref(),
            Some("Decision log, G then L")
        );
        ui.keys("shift-tab");
        assert_eq!(
            selected(ui, "ListBoxOption", "").as_deref(),
            Some("Chat, G then C")
        );
        assert!(ui.shows("Dialog", "Command palette"));
        ui.type_text("x");
        assert!(
            ui.shows("ListBox", "Results"),
            "typing still reaches the field"
        );
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn ctrl_k_lists_every_command_with_its_shortcut(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login"]);
        let before = ui.focused();
        ui.keys("ctrl-k");
        assert_eq!(ui.focused(), "Command palette");
        let shown = results(ui);
        for command in super::commands::COMMANDS.iter().filter(|c| c.listed) {
            let label = format!("{}, {}", command.name, crate::keys::label(command.keys[0]));
            assert!(shown.contains(&label), "{label}: {shown:#?}");
        }
        ui.type_text("filter");
        assert_eq!(results(ui)[0], "Filter tasks, F");
        ui.keys("escape");
        assert!(!ui.shows("ListBox", "Results"));
        assert_eq!(ui.focused(), before, "focus goes back");
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_palette_command_runs_where_the_key_would(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login"]);
        ui.keys("escape j ctrl-k");
        ui.type_text("change prio");
        ui.keys("enter");
        ui.until("the priority picker", |ui| ui.shows("ListBox", "Priority"));
        ui.type_text("urgent");
        ui.keys("enter");
        assert!(ui.shows("Image", "Urgent"), "{:#?}", ui.nodes());
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn ctrl_k_finds_issues_projects_and_views(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login", "Write docs"]);
        new_project(ui, "Mobile");
        ui.until("Mobile", |ui| ui.shows("Heading", "Mobile"));
        ui.keys("ctrl-k");
        ui.type_text("web-2");
        assert_eq!(results(ui)[0], "WEB-2 Write docs, Task");
        ui.keys("enter");
        ui.until("the panel", |ui| ui.shows("Dialog", "WEB-2"));
        assert!(ui.shows("Heading", "Website"), "the task's project opens");

        ui.keys("escape ctrl-k");
        ui.type_text("mobi");
        assert_eq!(results(ui)[0], "Mobile, Project");
        ui.keys("enter");
        ui.until("Mobile", |ui| ui.shows("Heading", "Mobile"));

        ui.keys("ctrl-k");
        ui.type_text("web");
        ui.keys("enter");
        ui.until("Website", |ui| ui.shows("Heading", "Website"));
        ui.keys("shift-f");
        ui.keys("ctrl-shift-v");
        ui.type_text("Everything");
        ui.keys("enter");
        ui.keys("ctrl-b ctrl-k");
        ui.type_text("everyth");
        assert_eq!(results(ui)[0], "Everything, Saved view");
        ui.keys("enter");
        assert!(ui.shows("Toolbar", "View Everything"));
        assert!(ui.shows("List", "Tasks"), "the view's layout comes back");

        ui.keys("ctrl-k");
        ui.type_text("zzzz");
        assert!(ui.shows("Label", "Nothing matches"), "{:#?}", ui.nodes());
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn move_web_1_to_done_from_the_palette(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login", "Write docs"]);
        ui.keys("ctrl-k");
        ui.type_text("move WEB-1 to done");
        assert_eq!(results(ui)[0], "Move WEB-1 to Done, Enter");
        ui.keys("enter");
        assert!(ui.shows("Heading", "Done, 1"), "{:#?}", ui.nodes());
        assert!(ui.shows("Alert", "Moved WEB-1 to Done."));
        ui.until("the server to confirm", |ui| ui.pending() == 0);
        ui.keys("ctrl-z");
        assert!(!ui.shows("Heading", "Done"), "{:#?}", ui.nodes());
        ui.until("the server to confirm", |ui| ui.pending() == 0);
        ui.keys("ctrl-k");
        ui.type_text("web-1 todo");
        ui.keys("enter");
        assert!(ui.shows("Alert", "WEB-1 is already in Todo."));
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn ctrl_z_takes_back_single_and_batch_edits(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login", "Write docs", "Ship it"]);
        prioritise(ui, 3, "urgent");
        ui.keys("escape k k x j x s");
        ui.type_text("done");
        ui.keys("enter");
        assert!(ui.shows("Heading", "Done, 2"));
        assert!(ui.shows("Alert", "Changed 2 tasks."), "{:#?}", ui.nodes());
        assert!(ui.shows("Button", "Undo"));
        ui.until("the server to confirm", |ui| ui.pending() == 0);
        ui.keys("escape ctrl-z");
        assert!(ui.shows("Heading", "Todo, 3"), "{:#?}", ui.nodes());
        assert!(
            !ui.shows("Alert", "Changed 2 tasks."),
            "its toast goes with it"
        );
        ui.until("the server to confirm", |ui| ui.pending() == 0);
        // Next newest: the priority.
        ui.keys("ctrl-z");
        assert!(!ui.shows("Image", "Urgent"), "{:#?}", ui.nodes());
        ui.until("the server to confirm", |ui| ui.pending() == 0);
        ui.keys("ctrl-z");
        assert!(ui.shows("Alert", "Nothing to undo."));
    })
    .await;
}

/// A board card shows how much is done and its linked pull requests, and "In review" draws
/// its own glyph (`Main.dc.html:120-136, 330`; UX-06 D9).
#[sqlx::test(migrations = "../../migrations")]
async fn a_board_card_shows_done_work_and_pull_requests(pool: PgPool) {
    with_owner(pool, |ui| {
        board_with(ui, &["Fix login"]);
        assert!(ui.shows("Label", "0% done"), "{:#?}", ui.nodes());
        assert!(!ui.shows("Label", "Pull request"), "none is linked");
        assert!(ui.shows("Image", "In review"), "the review column's glyph");
        ui.keys("j s");
        ui.type_text("done");
        ui.keys("enter escape");
        ui.until("the card in Done", |ui| ui.items_in("Done").len() == 1);
        assert!(ui.shows("Label", "100% done"), "{:#?}", ui.nodes());
    })
    .await;
}

/// A rebuild keeps the row at the top of the list where it was; a new search starts at the top.
#[sqlx::test(migrations = "../../migrations")]
#[cfg_attr(
    not(debug_assertions),
    ignore = "element bounds are recorded in debug builds only"
)]
async fn the_list_keeps_its_place_until_the_view_changes(pool: PgPool) {
    with_owner(pool, |ui| {
        let titles: Vec<String> = (1..=30).map(|n| format!("Task {n}")).collect();
        let titles: Vec<&str> = titles.iter().map(String::as_str).collect();
        list_with(ui, &titles);
        let list = ui.bounds("issue-list");
        ui.cx.simulate_event(gpui::ScrollEvent {
            position: list.center(),
            delta: gpui::ScrollDelta::Pixels(gpui::point(gpui::px(0.), gpui::px(-600.))),
            ..Default::default()
        });
        ui.cx.run_until_parked();
        assert!(
            ui.maybe_bounds("row-WEB-1").is_none(),
            "scrolled past the first row"
        );
        let top = ui.bounds("row-WEB-20").top();

        ui.keys("c");
        ui.type_text("Task 31");
        ui.keys("enter escape");
        ui.until("saved", |ui| ui.pending() == 0);
        assert_eq!(
            ui.bounds("row-WEB-20").top(),
            top,
            "the rebuild kept the place"
        );

        ui.click("search-tasks");
        ui.type_text("Task");
        assert!(
            ui.maybe_bounds("row-WEB-1").is_some(),
            "a new search starts at the top"
        );
    })
    .await;
}

/// The list is the design's grouped table: a group row sums its issues, folds away and picks
/// them all; the head picks every issue; rows show status pills and long due dates
/// (`Main.dc.html:153-196, 400-410`).
#[sqlx::test(migrations = "../../migrations")]
#[cfg_attr(
    not(debug_assertions),
    ignore = "element bounds are recorded in debug builds only"
)]
async fn the_list_groups_sum_fold_and_pick(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login", "Write docs"]);
        for header in [
            "Task",
            "Status",
            "Description",
            "Assignees",
            "Due date",
            "Priority",
        ] {
            assert!(
                ui.shows("ColumnHeader", header),
                "{header}: {:#?}",
                ui.nodes()
            );
        }
        assert!(ui.shows("Heading", "Todo, 2"), "{:#?}", ui.nodes());
        assert_eq!(
            toggled(ui, "CheckBox", "Select all tasks").as_deref(),
            Some("False")
        );

        // One row picked: its group and the head are partly ticked.
        ui.click("check-WEB-1");
        assert_eq!(
            toggled(ui, "CheckBox", "Select Fix login").as_deref(),
            Some("True")
        );
        assert_eq!(
            toggled(ui, "CheckBox", "Select Todo").as_deref(),
            Some("Mixed")
        );
        assert_eq!(
            toggled(ui, "CheckBox", "Select all tasks").as_deref(),
            Some("Mixed")
        );
        assert!(ui.shows("Status", "1 task selected"), "{:#?}", ui.nodes());
        ui.click("check-Todo");
        assert!(ui.shows("Status", "2 tasks selected"));
        ui.click("check-all");
        assert_eq!(
            toggled(ui, "CheckBox", "Select all tasks").as_deref(),
            Some("False")
        );

        // Folding hides the rows, not the group; unfolding brings them back.
        ui.click("fold-Todo");
        assert!(ui.shows("Button", "Expand Todo"));
        assert_eq!(ui.items_in("Tasks"), Vec::<String>::new());
        assert!(ui.shows("Heading", "Todo, 2"));
        ui.click("fold-Todo");
        assert!(ui.shows("Button", "Collapse Todo"));
        assert_eq!(ui.items_in("Tasks").len(), 2);
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_empty_board_column_teaches_how_to_fill_it(pool: PgPool) {
    with_owner(pool, |ui| {
        board_with(ui, &["Fix login"]);
        assert!(ui.shows("Label", "Drop a task here"), "{:#?}", ui.nodes());
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
#[cfg_attr(debug_assertions, ignore = "budget is for release builds")]
async fn ctrl_k_over_10k_issues_answers_each_key_in_30_ms(pool: PgPool) {
    let world = World::start(pool).await;
    let (first, second) = (
        world.token(world.owner).await,
        world.token(world.owner).await,
    );
    let (server, workspace, owner) = (world.server, world.workspace, world.owner);
    tokio::task::spawn_blocking(move || {
        let ui = &mut Ui::open(server, workspace, owner, &first);
        new_project(ui, "Website");
        ui.until("the project to be stored", |ui| {
            ui.shows("Button", "New task") && ui.pending() == 0
        });
    })
    .await
    .unwrap();
    world.seed_issues("WEB", 10_000).await;
    tokio::task::spawn_blocking(move || {
        let ui = &mut Ui::open(server, workspace, owner, &second);
        ui.until("10,000 tasks", |ui| {
            ui.root
                .read_with(&ui.app, |root, _| root.engine().model().issues().count())
                .unwrap()
                == 10_000
        });
        let mut took = Vec::new();
        for query in [
            "card 9",
            "web-5000",
            "move web-12 to done",
            "c",
            "zzzz",
            "card 1234",
        ] {
            ui.keys("ctrl-k");
            for ch in query.chars() {
                let started = Instant::now();
                ui.type_text(&ch.to_string());
                took.push(started.elapsed());
            }
            ui.keys("escape");
        }
        took.sort();
        let worst = took[took.len() - 1];
        println!(
            "Ctrl+K over 10k tasks, per key: median {:?}, worst {worst:?}",
            took[took.len() / 2]
        );
        assert!(worst < Duration::from_millis(30), "{worst:?}");
    })
    .await
    .unwrap();
}

/// Website (from `list_with`) and Mobile: Mobile sorts first in the sidebar.
fn two_projects(ui: &mut Ui) {
    list_with(ui, &["Fix login", "Write docs"]);
    new_project(ui, "Mobile");
    ui.until("Mobile", |ui| ui.shows("Heading", "Mobile"));
}

#[sqlx::test(migrations = "../../migrations")]
async fn ctrl_digits_and_ctrl_alt_arrows_switch_projects(pool: PgPool) {
    with_owner(pool, |ui| {
        two_projects(ui);
        ui.keys("ctrl-2");
        assert!(ui.shows("Heading", "Website"));
        ui.keys("ctrl-9");
        assert!(
            ui.shows("Heading", "Website"),
            "no ninth project: nothing happens"
        );
        ui.keys("ctrl-alt-left");
        assert!(ui.shows("Heading", "Mobile"));
        ui.keys("ctrl-alt-left");
        assert!(ui.shows("Heading", "Website"), "steps wrap around");
        ui.keys("ctrl-alt-right");
        assert!(ui.shows("Heading", "Mobile"));
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_workspace_switcher_holds_the_workspace_and_a_create_link(pool: PgPool) {
    with_owner(pool, |ui| {
        two_projects(ui);
        assert!(
            !ui.shows("TabList", "Projects by shortcut"),
            "the project dots are gone"
        );
        assert!(
            ui.shows("RadioGroup", "Switch workspace"),
            "{:#?}",
            ui.nodes()
        );
        assert!(ui.shows("RadioButton", "Acme"));
        ui.click("create-workspace");
        assert!(
            ui.shows("Dialog", "Create a workspace"),
            "{:#?}",
            ui.nodes()
        );
        // Nothing typed: Enter says what is missing, and a press outside closes it.
        ui.keys("enter");
        assert!(ui.shows("Alert", "Give it a name"), "{:#?}", ui.nodes());
        press_corner(ui);
        assert!(!ui.shows("Dialog", "Create a workspace"));
        ui.click("create-workspace");
        ui.type_text("Clients");
        press_corner(ui);
        assert!(
            ui.shows("Dialog", "Create a workspace"),
            "what is typed stays"
        );
        ui.keys("escape");
        assert!(!ui.shows("Dialog", "Create a workspace"));

        ui.keys("ctrl-\\");
        ui.until("the rail", |ui| {
            ui.wait(16);
            ui.frame();
            ui.shows("Navigation", "Sidebar, collapsed")
        });
        assert!(
            ui.shows("RadioGroup", "Switch workspace"),
            "{:#?}",
            ui.nodes()
        );
        assert!(ui.shows("RadioButton", "Acme"));
        // The rail's avatar opens the same account menu.
        ui.click("rail-account");
        assert!(ui.shows("Menu", "Account"), "{:#?}", ui.nodes());
        assert!(ui.focused().starts_with("Automatic"), "{}", ui.focused());
        ui.keys("escape");
        assert!(!ui.shows("Menu", "Account"));
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_workspace_menu_leads_to_its_settings_where_it_is_renamed(pool: PgPool) {
    with_owner(pool, |ui| {
        one_issue(ui);
        ui.click("workspace-switcher");
        assert_eq!(ui.focused(), "Acme, current");
        let offered = ["Invite people", "Members and roles", "Rates and budgets"];
        for row in offered.into_iter().chain(["Create a workspace", "Log out"]) {
            ui.keys("down");
            assert_eq!(ui.focused(), row);
        }
        ui.click("menu-workspace-settings");
        assert!(ui.shows("Heading", "General"), "{:#?}", ui.nodes());
        ui.click("workspace-name");
        ui.keys("ctrl-a");
        ui.type_text("Acme Studio");
        ui.keys("enter");
        assert!(
            ui.shows("Button", "Acme Studio settings"),
            "{:#?}",
            ui.nodes()
        );
        assert!(ui.shows("RadioButton", "Acme Studio"));
        // An empty name is refused and the field shows the real one again.
        ui.keys("ctrl-a backspace enter");
        assert!(ui.shows("Button", "Acme Studio settings"));
        assert!(ui.shows("Status", "1 to 100 characters") || ui.shows("Alert", "1 to 100"));
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn members_see_the_workspace_name_and_no_field(pool: PgPool) {
    let world = World::start(pool).await;
    let member = world.member("member").await;
    let token = world.token(member).await;
    tokio::task::spawn_blocking(move || {
        let ui = &mut Ui::open(world.server, world.workspace, member, &token);
        ui.until("sync", |ui| {
            ui.shows("Button", "Account menu for Ada Lovelace")
        });
        ui.click("workspace-switcher");
        ui.until("the roles", |ui| ui.shows("MenuItem", "Members and roles"));
        assert!(!ui.shows("MenuItem", "Rates and budgets"));
        ui.click("menu-workspace-settings");
        // General is for those who run the workspace; everyone else gets their own pages.
        ui.until("my settings", |ui| ui.shows("Heading", "Profile"));
        assert!(!ui.shows("RadioButton", "General"), "{:#?}", ui.nodes());
        assert!(!ui.shows("TextInput", "Workspace name"));
    })
    .await
    .unwrap();
}

/// The pins Ctrl+K lists while its field is empty; the palette closes again.
fn palette_pins(ui: &mut Ui) -> Vec<String> {
    ui.keys("ctrl-k");
    let pins = ui
        .nodes()
        .into_iter()
        .filter(|(role, _)| role == "ListBoxOption")
        .filter_map(|(_, label)| label.strip_suffix(", Pinned").map(str::to_owned))
        .collect();
    ui.keys("escape");
    pins
}

#[sqlx::test(migrations = "../../migrations")]
async fn shift_p_pins_the_selected_issue_and_unpins_it(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login", "Write docs"]);
        assert!(!ui.shows("List", "Pinned"), "pins left the sidebar");
        assert_eq!(palette_pins(ui), Vec::<String>::new());
        ui.keys("escape j shift-p");
        assert!(ui.shows("Alert", "Pinned WEB-1. Ctrl+K lists it."));
        assert_eq!(palette_pins(ui), ["WEB-1 Fix login"]);
        ui.keys("j shift-p");
        assert_eq!(palette_pins(ui), ["WEB-1 Fix login", "WEB-2 Write docs"]);
        ui.keys("shift-p");
        assert!(ui.shows("Alert", "Unpinned WEB-2."));
        assert_eq!(palette_pins(ui), ["WEB-1 Fix login"]);
        assert!(!ui.shows("List", "Pinned"));

        // Pins belong to their project; the first one is Ctrl+K's first row.
        new_project(ui, "Mobile");
        ui.until("Mobile", |ui| ui.shows("Heading", "Mobile"));
        assert_eq!(
            palette_pins(ui),
            Vec::<String>::new(),
            "pins belong to their project"
        );
        ui.keys("ctrl-2");
        ui.keys("ctrl-k");
        assert_eq!(
            selected(ui, "ListBoxOption", "").as_deref(),
            Some("WEB-1 Fix login, Pinned")
        );
        ui.type_text("fix");
        assert!(
            !ui.shows("ListBoxOption", "WEB-1 Fix login, Pinned"),
            "a query searches instead"
        );
        ui.keys("escape ctrl-k enter");
        assert!(ui.shows("Dialog", "WEB-1"), "{:#?}", ui.nodes());
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_pinned_saved_view_opens_from_the_palette(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login"]);
        ui.keys("ctrl-shift-v");
        ui.type_text("Mine");
        ui.keys("enter");
        assert!(ui.shows("Toolbar", "View Mine"));
        ui.keys("escape shift-p");
        assert_eq!(palette_pins(ui), ["Mine"]);
        ui.keys("shift-f ctrl-b ctrl-k enter");
        assert!(ui.shows("Toolbar", "View Mine"));
        assert!(ui.shows("List", "Tasks"), "the view's layout comes back");
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_folder_and_reorder_pin_commands_are_gone(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login"]);
        ui.keys("ctrl-k");
        ui.type_text("pin");
        assert!(
            ui.shows("ListBoxOption", "Pin or unpin, Shift+P"),
            "{:#?}",
            ui.nodes()
        );
        for gone in ["Move pin to a folder", "Move pin up", "Move pin down"] {
            assert!(
                !ui.nodes().iter().any(|(_, label)| label.starts_with(gone)),
                "{gone}"
            );
        }
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_archived_pin_leaves_ctrl_k_and_comes_back_and_nothing_lists_recent(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login", "Write docs"]);
        ui.keys("escape j");
        ui.press("enter");
        assert!(ui.shows("Dialog", "WEB-1"));
        assert!(
            !ui.shows("List", "Recent"),
            "opening a task keeps no Recent list"
        );
        // An archived issue leaves Pinned; unarchived, it comes back.
        ui.keys("shift-p");
        assert_eq!(palette_pins(ui), ["WEB-1 Fix login"]);
        let archive = |ui: &mut Ui, archived: bool| {
            ui.root
                .update(&mut ui.app, |this, _, cx| {
                    let model = this.engine.model();
                    let id = model.issues().find(|i| i.number == 1).unwrap().id;
                    drop(model);
                    let patch = protocol::IssuePatch {
                        archived: Some(archived),
                        ..Default::default()
                    };
                    this.mutate(protocol::Op::UpdateIssue { id, patch }, cx);
                })
                .unwrap();
        };
        archive(ui, true);
        assert!(!ui.shows("List", "Recent"));
        assert_eq!(palette_pins(ui), Vec::<String>::new());
        archive(ui, false);
        assert_eq!(palette_pins(ui), ["WEB-1 Fix login"]);
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn ctrl_backslash_hides_the_sidebar_and_the_edge_peeks(pool: PgPool) {
    use gpui::{point, px};
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login"]);
        ui.keys("ctrl-\\");
        assert!(!ui.shows("Tree", "Projects"), "{:#?}", ui.nodes());
        assert!(ui.shows("List", "Tasks"), "the list keeps working");
        ui.hover(point(px(2.), px(300.)));
        assert!(ui.shows("Tree", "Projects"), "the edge peeks");
        ui.hover(point(px(700.), px(300.)));
        assert!(!ui.shows("Tree", "Projects"), "leaving hides it again");
        ui.keys("ctrl-\\");
        assert!(ui.shows("Tree", "Projects"));
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_sidebar_and_rail_use_the_designs_words(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login"]);
        assert!(ui.shows("Button", "Create task, C"), "{:#?}", ui.nodes());
        assert!(ui.shows("Button", "My tasks, G then M"));
        ui.keys("ctrl-\\");
        ui.until("the rail", |ui| {
            ui.wait(16);
            ui.frame();
            ui.shows("Navigation", "Sidebar, collapsed")
        });
        assert!(ui.shows("Button", "Create task, C"), "{:#?}", ui.nodes());
        assert!(ui.shows("Button", "My tasks, G then M"));
        assert!(ui.shows("Button", "Insights, Ctrl+Shift+I"));
        ui.click("rail-insights");
        assert!(ui.shows("Heading", "Insights"), "{:#?}", ui.nodes());
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_sidebar_insights_row_opens_insights(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login"]);
        assert!(
            ui.shows("Button", "Insights, Ctrl+Shift+I"),
            "{:#?}",
            ui.nodes()
        );
        ui.click("insights-entry");
        assert!(ui.shows("Heading", "Insights"), "{:#?}", ui.nodes());
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_sidebar_folds_between_its_rail_and_full_width(pool: PgPool) {
    use gpui::px;
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login"]);
        // Collapsing narrows frame by frame instead of jumping to the rail.
        ui.keys("ctrl-\\");
        let mut widths = Vec::new();
        for _ in 0..60 {
            std::thread::sleep(Duration::from_millis(8));
            ui.frame();
            let Some(bounds) = ui.maybe_bounds("sidebar-fold") else {
                break;
            };
            widths.push(bounds.size.width);
        }
        assert!(!widths.is_empty(), "the fold drew");
        assert!(
            widths.windows(2).all(|pair| pair[1] <= pair[0]),
            "narrows every frame: {widths:?}"
        );
        assert!(
            widths.iter().any(|w| *w > px(68.) && *w < px(264.)),
            "in between: {widths:?}"
        );
        assert!(ui.maybe_bounds("sidebar-fold").is_none(), "landed");
        assert!(ui.shows("Navigation", "Sidebar, collapsed"));

        // Expanding widens it back, frame by frame.
        ui.keys("ctrl-\\");
        let mut widths = Vec::new();
        for _ in 0..60 {
            std::thread::sleep(Duration::from_millis(8));
            ui.frame();
            let Some(bounds) = ui.maybe_bounds("sidebar-fold") else {
                break;
            };
            widths.push(bounds.size.width);
        }
        assert!(!widths.is_empty(), "the fold drew");
        assert!(
            widths.windows(2).all(|pair| pair[1] >= pair[0]),
            "widens every frame: {widths:?}"
        );
        assert!(ui.maybe_bounds("sidebar-fold").is_none(), "landed");
        assert!(ui.shows("Tree", "Projects"));
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_sidebar_edge_drags_between_210_and_320(pool: PgPool) {
    use gpui::{point, px};
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login"]);
        assert_eq!(ui.bounds("sidebar").size.width, px(264.));
        let drag_to = |ui: &mut Ui, x: f32| {
            let edge = ui.bounds("sidebar-resize").center();
            ui.drag(edge, point(px(x), edge.y));
            ui.bounds("sidebar").size.width
        };
        assert_eq!(drag_to(ui, 300.), px(300.));
        assert_eq!(drag_to(ui, 600.), px(320.));
        assert_eq!(drag_to(ui, 20.), px(210.));
        assert!(ui.shows("Splitter", "Resize sidebar"));
        // Focused, the edge resizes with the arrow keys too.
        let mut pressed = 0;
        while ui.focused() != "Resize sidebar" && pressed < 80 {
            ui.keys("tab");
            pressed += 1;
        }
        assert_eq!(
            ui.focused(),
            "Resize sidebar",
            "reached after {pressed} tabs"
        );
        ui.keys("right");
        assert_eq!(ui.bounds("sidebar").size.width, px(218.));
        ui.keys("left left");
        assert_eq!(ui.bounds("sidebar").size.width, px(210.));
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_search_field_is_the_palette_and_finds_people(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login"]);
        assert!(ui.shows("Button", "Search tasks, projects and people, Ctrl+K"));
        ui.click("search");
        assert!(ui.shows("ListBox", "Results"));
        assert_eq!(ui.focused(), "Command palette");
        let first: Vec<_> = results(ui).into_iter().take(4).collect();
        assert!(first.iter().all(|row| row.contains("G then")), "{first:?}");
        ui.type_text("login");
        assert_eq!(results(ui)[0], "WEB-1 Fix login, Task");
        ui.keys("escape");
        assert!(ui.focused().starts_with("Search tasks"), "{}", ui.focused());
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn following_the_selection_with_the_panel_open_moves_the_panel(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login", "Write docs"]);
        ui.keys("escape j");
        ui.press("enter");
        ui.keys("escape j");
        assert!(!ui.shows("Dialog", "WEB-2"), "{:#?}", ui.nodes());
        ui.keys("k");
        ui.press("enter");
        ui.keys("j");
        assert!(ui.shows("Dialog", "WEB-2"), "the panel follows");
        assert!(!ui.shows("List", "Recent"), "no Recent list");
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_resize_released_outside_the_window_ends(pool: PgPool) {
    use gpui::{Modifiers, MouseButton, point, px};
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login"]);
        let edge = ui.bounds("sidebar-resize").center();
        let none = Modifiers::default();
        ui.cx.simulate_mouse_down(edge, MouseButton::Left, none);
        ui.cx
            .simulate_mouse_move(point(px(300.), edge.y), MouseButton::Left, none);
        ui.hover(point(px(500.), edge.y));
        assert_eq!(ui.bounds("sidebar").size.width, px(300.));
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn ctrl_digit_closes_ctrl_k_before_switching(pool: PgPool) {
    with_owner(pool, |ui| {
        two_projects(ui);
        ui.keys("ctrl-k ctrl-2");
        assert!(!ui.shows("ListBox", "Results"));
        assert!(ui.shows("Heading", "Website"));
    })
    .await;
}

/// The owner's window in a workspace where dana is a member, too.
async fn with_dana(pool: PgPool, test: impl FnOnce(&mut Ui, domain::UserId) + Send + 'static) {
    let world = World::start(pool).await;
    let dana = world.member("member").await;
    world.rename(dana, "dana").await;
    let token = world.token(world.owner).await;
    let (server, workspace, owner) = (world.server, world.workspace, world.owner);
    tokio::task::spawn_blocking(move || {
        test(&mut Ui::open(server, workspace, owner, &token), dana);
    })
    .await
    .unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn people_are_invited_and_changed_by_keyboard(pool: PgPool) {
    with_dana(pool, |ui, _| {
        new_project(ui, "Website");
        ui.keys("ctrl-shift-m");
        ui.until("dana", |ui| ui.shows("ListItem", "dana"));
        assert!(ui.shows("Region", "Settings"), "{:#?}", ui.nodes());
        ui.keys("i");
        assert_eq!(ui.focused(), "Email addresses");
        ui.type_text("Sam@Example.com, kim@example.com");
        ui.keys("enter");
        assert!(ui.shows("Button", "Remove sam@example.com"));
        assert!(ui.shows("Button", "Remove kim@example.com"));
        ui.click("invite-send");
        let sam = "sam@example.com, Invited by ada, Member";
        ui.until("the invitations", |ui| ui.shows("ListItem", sam));
        assert!(ui.shows("Alert", "Invited 2 people"), "{:#?}", ui.nodes());
        ui.until("saved", |ui| ui.pending() == 0);
        assert!(ui.focused().starts_with(sam), "{}", ui.focused());
        ui.keys("shift-c");
        let copied = ui.cx.read_from_clipboard().and_then(|item| item.text());
        assert!(copied.is_some_and(|text| text.contains("sam@example.com")));

        ui.click("members-active");
        ui.keys("j j r");
        assert!(ui.shows("Menu", "Role of dana"), "{:#?}", ui.nodes());
        assert_eq!(ui.focused(), "Member", "it opens on the role in force");
        ui.keys("down");
        ui.press("enter");
        ui.confirm();
        ui.until("the new role", |ui| {
            ui.shows("ListItem", "dana, dana@example.com, Guest, No projects")
        });
        assert!(ui.focused().starts_with("dana"), "{}", ui.focused());

        ui.keys("shift-r");
        assert!(ui.shows("ListBox", "Role in Website"));
        assert!(!ui.shows("ListBoxOption", "Lead"), "guests never lead");
        ui.type_text("viewer");
        ui.keys("enter");
        ui.until("the project", |ui| {
            ui.shows("ListItem", "dana, dana@example.com, Guest, Website")
        });

        ui.keys("shift-delete");
        assert!(ui.shows("Dialog", "Suspend dana?"), "{:#?}", ui.nodes());
        assert_eq!(ui.focused(), "Close", "Enter must not suspend by accident");
        ui.press("escape");
        assert!(!ui.shows("Dialog", "Suspend dana?"));
        assert!(
            ui.shows("Region", "Settings"),
            "Esc closes the dialog alone"
        );
        assert!(ui.focused().starts_with("dana"), "{}", ui.focused());
        ui.keys("shift-delete");
        ui.keys("tab");
        ui.type_text("Left the company");
        ui.keys("enter");
        ui.until("suspended", |ui| !ui.shows("ListItem", "dana"));
        ui.click("members-suspended");

        assert!(ui.shows("ListItem", "dana"), "{:#?}", ui.nodes());
        ui.until("saved", |ui| ui.pending() == 0);
        ui.keys("ctrl-z");
        ui.until("back", |ui| !ui.shows("ListItem", "dana"));

        ui.keys("escape");
        assert!(!ui.shows("Region", "Settings"));
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn shift_z_on_people_sets_the_workspace_time_zone(pool: PgPool) {
    with_owner(pool, |ui| {
        ui.keys("ctrl-shift-m");
        // Shift+Z checks the owner's role, so wait for their row to arrive.
        ui.until("the owner", |ui| ui.shows("ListItem", "Owner"));
        ui.click("settings-general");
        assert!(ui.shows("Button", "Time zone, UTC"), "{:#?}", ui.nodes());
        ui.keys("shift-z");
        assert!(ui.shows("ListBox", "Time zone"), "{:#?}", ui.nodes());
        ui.type_text("karachi");
        ui.keys("enter");
        assert!(
            ui.shows("Alert", "Days now count in Asia/Karachi."),
            "{:#?}",
            ui.nodes()
        );
        ui.until("the zone", |ui| {
            ui.shows("Button", "Time zone, Asia/Karachi")
        });
        ui.until("saved", |ui| ui.pending() == 0);
        ui.keys("ctrl-z");
        ui.until("undone", |ui| ui.shows("Button", "Time zone, UTC"));
        assert!(ui.shows("Region", "Settings"), "{:#?}", ui.nodes());
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_member_has_their_own_settings_and_changes_nobodys(pool: PgPool) {
    let world = World::start(pool).await;
    let bob = world.member("member").await;
    let token = world.token(bob).await;
    let (server, workspace) = (world.server, world.workspace);
    tokio::task::spawn_blocking(move || {
        let ui = &mut Ui::open(server, workspace, bob, &token);
        ui.until("their rights", |ui| {
            ui.root
                .read_with(&ui.app, |root, _| {
                    root.engine().model().actor(None).is_some()
                })
                .unwrap()
        });
        ui.keys("ctrl-shift-m");
        ui.until("their profile", |ui| ui.shows("TextInput", "Job title"));
        assert_eq!(ui.focused(), "Profile", "the keyboard starts in the list");
        ui.keys("i");
        assert!(ui.shows("Alert", "Your role can't invite people."));
        assert!(!ui.shows("List", "Members"), "{:#?}", ui.nodes());
        assert!(!ui.shows("Button", "Time zone"), "{:#?}", ui.nodes());
        ui.keys("shift-z");
        assert!(!ui.shows("ListBox", "Time zone"));
        assert!(ui.shows("Alert", "Only owners and admins change the time zone."));
        assert_eq!(ui.pending(), 0);
    })
    .await
    .unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_guest_edits_only_issues_assigned_to_them(pool: PgPool) {
    let world = World::start(pool).await;
    let guest = world.member("guest").await;
    let (owners, guests) = (world.token(world.owner).await, world.token(guest).await);
    let (server, workspace, owner) = (world.server, world.workspace, world.owner);
    let runtime = tokio::runtime::Handle::current();
    tokio::task::spawn_blocking(move || {
        {
            let ui = &mut Ui::open(server, workspace, owner, &owners);
            list_with(ui, &["Theirs", "Mine"]);
            ui.until("saved", |ui| ui.pending() == 0);
        }
        runtime.block_on(async {
            world.join_projects(guest, "member").await;
            world.assign("Mine", guest).await;
        });
        let ui = &mut Ui::open(server, workspace, guest, &guests);
        ui.until("the tasks", |ui| ui.shows("ListItem", "Mine"));
        // Created in this order: Theirs is WEB-1, Mine is WEB-2.
        for row in ["row-WEB-1", "row-WEB-2"] {
            ui.click(row);
            ui.keys("p");
            ui.type_text("urgent");
            ui.keys("enter");
            // The sheet opened by the click covers the list until it closes.
            ui.click("panel-close");
        }
        assert!(ui.shows("Alert", "You can edit only tasks assigned to you"));
        ui.until("saved", |ui| ui.pending() == 0);
        let urgent: Vec<String> = ui
            .root
            .read_with(&ui.app, |root, _| {
                root.engine()
                    .model()
                    .issues()
                    .filter(|i| i.priority == domain::Priority::Urgent)
                    .map(|i| i.title.clone())
                    .collect()
            })
            .unwrap();
        assert_eq!(urgent, ["Mine"]);
    })
    .await
    .unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn issue_keys_leave_the_hidden_issues_alone_while_people_is_open(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login"]);
        ui.keys("ctrl-shift-m");
        ui.keys("i");
        ui.keys("escape");
        assert!(ui.focused().starts_with("ada"), "{}", ui.focused());
        ui.root
            .update(&mut ui.app, |root, window, cx| root.focus.focus(window, cx))
            .unwrap();
        for keys in ["e", "shift-p", "x", "s"] {
            ui.keys(keys);
        }
        assert!(ui.shows("Region", "Settings"));
        assert_eq!(palette_pins(ui), Vec::<String>::new());
        assert!(!ui.shows("ListBox", "Status"));
        assert!(!ui.shows("TextInput", "Description"), "{:#?}", ui.nodes());
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_thread_is_written_answered_reacted_to_edited_and_deleted_by_keyboard(pool: PgPool) {
    with_owner(pool, |ui| {
        one_issue(ui);
        ui.press("enter");
        ui.until("the history", |ui| {
            ui.shows("Tab", "Activity, ") && !ui.shows("Tab", ", loading")
        });
        assert_eq!(
            selected(ui, "Tab", "Comments").as_deref(),
            Some("Comments, 0")
        );
        scroll_sheet(ui);
        ui.click("sheet-tab-activity");
        assert!(
            ui.shows("ListItem", "created this task"),
            "{:#?}",
            ui.nodes()
        );
        assert_eq!(
            selected(ui, "Tab", "Activity").as_deref(),
            Some("Activity, 1")
        );
        ui.keys("m");
        assert_eq!(ui.focused(), "Comment");
        assert!(
            ui.shows("Label", "No comments yet"),
            "M goes back to Comments: {:#?}",
            ui.nodes()
        );
        ui.type_text("First @ada");
        ui.keys("ctrl-enter");
        ui.until("the comment", |ui| ui.shows("ListItem", ": First @ada"));
        assert_eq!(ui.focused(), "Comment", "ready for the next one");
        assert!(!ui.shows("Label", "No comments yet"));
        ui.until("saved", |ui| ui.pending() == 0);

        ui.keys("shift-tab");
        assert!(ui.focused().ends_with(": First @ada"), "{}", ui.focused());
        ui.keys("r");
        assert!(ui.focused().starts_with("Reply to"), "{}", ui.focused());
        ui.type_text("Second");
        ui.keys("ctrl-enter");
        ui.until("the reply", |ui| ui.shows("ListItem", "replied, "));
        assert!(ui.shows("ListItem", ": Second"));

        ui.keys("shift-tab shift-tab");
        assert!(ui.focused().ends_with(": First @ada"), "{}", ui.focused());
        ui.keys("shift-r");
        assert!(ui.shows("ListBox", "React"), "{:#?}", ui.nodes());
        ui.type_text("party");
        ui.keys("enter");
        ui.until("the reaction", |ui| ui.shows("Button", "Party, 1, yours"));
        assert!(ui.focused().ends_with(": First @ada"), "{}", ui.focused());

        ui.keys("e");
        assert_eq!(ui.focused(), "Edit comment");
        ui.keys("ctrl-a");
        ui.type_text("First, edited");
        // Closed without Esc, the task keeps the edit for when it is opened again.
        ui.root
            .update(&mut ui.cx, super::Workspace::close_sheet)
            .unwrap();
        ui.press("enter");
        scroll_sheet(ui);
        ui.keys("m");
        assert_eq!(ui.focused(), "Edit comment", "{:#?}", ui.nodes());
        ui.until("the comments", |ui| ui.shows("ListItem", ": First @ada"));
        ui.keys("ctrl-enter");
        ui.until("the edit", |ui| {
            ui.shows("ListItem", ": First, edited (edited)")
        });

        ui.keys("shift-tab shift-tab");
        ui.keys("shift-delete");
        ui.confirm();
        ui.until("deleted", |ui| ui.shows("ListItem", "Comment deleted"));
        assert!(ui.shows("Alert", "Comment deleted"));
        ui.keys("ctrl-z");
        ui.until("restored", |ui| ui.shows("ListItem", ": First, edited"));
        ui.until("saved", |ui| ui.pending() == 0);
        assert!(ui.shows("ListItem", ": First, edited"));
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_comment_reaches_another_open_client_live(pool: PgPool) {
    let world = World::start(pool).await;
    let bob = world.member("member").await;
    let (owners, bobs) = (world.token(world.owner).await, world.token(bob).await);
    let (server, workspace, owner) = (world.server, world.workspace, world.owner);
    let runtime = tokio::runtime::Handle::current();
    tokio::task::spawn_blocking(move || {
        let ada = &mut Ui::open(server, workspace, owner, &owners);
        one_issue(ada);
        ada.press("enter");
        ada.until("saved", |ui| ui.pending() == 0);
        runtime.block_on(world.join_projects(bob, "member"));
        let bob = &mut Ui::open(server, workspace, bob, &bobs);
        bob.until("the task", |ui| ui.shows("ListItem", "WEB-1 Fix login"));
        bob.keys("j");
        bob.keys("m");
        assert_eq!(
            bob.focused(),
            "Comment",
            "M opens the task and its composer"
        );
        bob.until("the history", |ui| {
            ui.shows("Tab", "Activity, ") && !ui.shows("Tab", ", loading")
        });
        bob.type_text("Looks good");
        bob.keys("ctrl-enter");
        ada.until("Bob's comment", |ui| ui.shows("ListItem", ": Looks good"));
    })
    .await
    .unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_empty_inbox_says_so_and_has_nothing_to_mark(pool: PgPool) {
    with_owner(pool, |ui| {
        assert!(
            ui.shows("Button", "Notifications, G then I"),
            "{:#?}",
            ui.nodes()
        );
        ui.keys("g i");
        assert!(ui.shows("Region", "Notifications"), "{:#?}", ui.nodes());
        assert!(ui.shows("Label", "You're all caught up."));
        ui.keys("shift-u");
        assert!(ui.shows("Alert", "Everything is marked read"));
        ui.keys("escape");
        assert!(!ui.shows("Region", "Notifications"));
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn home_lists_who_is_waiting_and_replies_or_settles_from_there(pool: PgPool) {
    let world = World::start(pool).await;
    let bob = world.member("member").await;
    let (owners, bobs) = (world.token(world.owner).await, world.token(bob).await);
    let (server, workspace, owner) = (world.server, world.workspace, world.owner);
    let runtime = tokio::runtime::Handle::current();
    tokio::task::spawn_blocking(move || {
        let ada = &mut Ui::open(server, workspace, owner, &owners);
        ada.keys("g h");
        assert!(ada.shows("Group", "Waiting on you"), "{:#?}", ada.nodes());
        assert!(
            ada.shows(
                "Label",
                "Nobody is waiting. New mentions, reviews and alerts show up here."
            ),
            "{:#?}",
            ada.nodes()
        );
        ada.keys("escape");
        one_issue(ada);
        ada.press("enter");
        ada.until("saved", |ui| ui.pending() == 0);
        runtime.block_on(world.join_projects(bob, "member"));
        let bob = &mut Ui::open(server, workspace, bob, &bobs);
        bob.until("the task", |ui| ui.shows("ListItem", "WEB-1 Fix login"));
        bob.keys("j m");
        bob.type_text("Can you check this @ada");
        bob.keys("ctrl-enter");
        ada.until("the toast", |ui| {
            ui.shows("Alert", "mentioned you on WEB-1")
        });
        ada.keys("escape g h");
        // `Dashboard.dc.html:128-135`: who, what and when, with ways to answer or put it away.
        assert!(
            ada.shows("Group", "Waiting on you, 1"),
            "{:#?}",
            ada.nodes()
        );
        let row = |ui: &mut Ui| {
            ui.nodes().into_iter().any(|(role, name)| {
                role == "ListItem"
                    && name.contains("mentioned you on WEB-1")
                    && name.ends_with(", just now")
            })
        };
        assert!(row(ada), "{:#?}", ada.nodes());
        assert!(ada.shows("Button", "Open notifications"));
        assert!(ada.shows("Button", "Open WEB-1"));

        // Mark as done reads it, and Undo brings it back.
        ada.click("waiting-done-0");
        assert!(
            ada.shows("Alert", "Moved out of your list"),
            "{:#?}",
            ada.nodes()
        );
        assert!(!row(ada), "{:#?}", ada.nodes());
        ada.until("saved", |ui| ui.pending() == 0);
        ada.keys("ctrl-z");
        assert!(row(ada), "{:#?}", ada.nodes());
        ada.until("saved", |ui| ui.pending() == 0);

        // Reply: Esc leaves the field and Home open; Enter sends and settles the row.
        ada.click("waiting-reply-0");
        assert!(ada.focused().starts_with("Reply to "), "{}", ada.focused());
        // Its text takes a second line once the comment is here, which moves the buttons.
        ada.until("the thread", |ui| {
            ui.shows("ListItem", "Can you check this")
        });
        ada.press("escape");
        assert!(ada.shows("Region", "Home"), "{:#?}", ada.nodes());
        assert!(ada.shows("Button", "Reply"), "{:#?}", ada.nodes());
        ada.click("waiting-reply-0");
        assert!(ada.focused().starts_with("Reply to "), "{}", ada.focused());
        ada.type_text("On it");
        ada.press("enter");
        assert!(ada.shows("Alert", "Reply sent to "), "{:#?}", ada.nodes());
        assert!(!row(ada), "{:#?}", ada.nodes());
        ada.until("saved", |ui| ui.pending() == 0);
        bob.until("Ada's reply", |ui| ui.shows("ListItem", ": On it"));
    })
    .await
    .unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_mention_toasts_lands_in_the_inbox_and_viewers_show(pool: PgPool) {
    let world = World::start(pool).await;
    let bob = world.member("member").await;
    let (owners, bobs) = (world.token(world.owner).await, world.token(bob).await);
    let (server, workspace, owner) = (world.server, world.workspace, world.owner);
    let runtime = tokio::runtime::Handle::current();
    tokio::task::spawn_blocking(move || {
        let ada = &mut Ui::open(server, workspace, owner, &owners);
        one_issue(ada);
        ada.press("enter");
        ada.until("saved", |ui| ui.pending() == 0);
        runtime.block_on(world.join_projects(bob, "member"));
        let bob = &mut Ui::open(server, workspace, bob, &bobs);
        bob.until("the task", |ui| ui.shows("ListItem", "WEB-1 Fix login"));
        bob.keys("j");
        bob.keys("m");
        ada.until("Bob viewing", |ui| ui.shows("Label", "is viewing"));

        bob.type_text("Can you check this @ada");
        bob.keys("ctrl-enter");
        ada.until("the toast", |ui| {
            ui.shows("Alert", "mentioned you on WEB-1 Fix login")
        });
        ada.until("the badge", |ui| {
            ui.shows("Button", "Notifications, 1 unread")
        });
        bob.keys("escape escape");
        ada.until("Bob gone", |ui| !ui.shows("Label", "is viewing"));

        ada.keys("g i");
        assert!(ada.shows("Region", "Notifications"), "{:#?}", ada.nodes());
        let row = ada.focused();
        assert!(
            row.contains("mentioned you on WEB-1 Fix login") && row.ends_with(", unread"),
            "{row}"
        );
        assert!(ada.shows("Tab", "All, 1"), "{:#?}", ada.nodes());
        assert!(ada.shows("Tab", "Mentions, 1"));
        assert!(ada.shows("Tab", "Assigned, 0"));
        // `Inbox.dc.html:43-72`: how many are new, the day heading, and a click that chooses.
        assert!(ada.shows("Tab", "Activity, 1 unread"), "{:#?}", ada.nodes());
        assert!(ada.shows("Heading", "Today"));
        ada.click("inbox-item-1");
        assert!(
            ada.shows("Region", "Notifications"),
            "a click chooses, it does not open"
        );
        ada.until("read", |ui| !ui.shows("Tab", "Activity, 1 unread"));
        assert!(!ada.focused().ends_with(", unread"), "{}", ada.focused());
        ada.keys("u");
        assert!(ada.focused().ends_with(", unread"), "{}", ada.focused());
        assert!(
            ada.shows("ListItem", "mentioned you on WEB-1 Fix login"),
            "{:#?}",
            ada.nodes()
        );
        // `Inbox.dc.html:79-165`: the chosen task as a conversation, its details beside it.
        assert!(
            ada.shows("Group", "Conversation, WEB-1 Fix login"),
            "{:#?}",
            ada.nodes()
        );
        ada.until("the comment", |ui| {
            ui.shows("Label", "Can you check this @ada")
        });
        assert!(ada.shows("Heading", "Today"));
        assert!(ada.shows("Button", "Open task, Enter"));
        assert!(
            ada.shows("Complementary", "Task details"),
            "{:#?}",
            ada.nodes()
        );
        ada.click("inbox-details");
        ada.wait(400);
        assert!(!ada.shows("Complementary", "Task details"));
        ada.click("inbox-details");
        assert!(ada.shows("Complementary", "Task details"));
        ada.click("inbox-filter-Assigned");
        assert!(
            ada.shows("Label", "You're all caught up."),
            "{:#?}",
            ada.nodes()
        );
        assert!(!ada.shows("ListItem", "Bob mentioned you"));
        ada.click("inbox-filter-All");
        // The search keeps what mentions it, from who acted to the issue's title.
        ada.click("inbox-search");
        ada.type_text("nothing like it");
        assert!(
            ada.shows("Label", "You're all caught up."),
            "{:#?}",
            ada.nodes()
        );
        assert!(!ada.shows("ListItem", "mentioned you on WEB-1"));
        ada.keys("ctrl-a backspace");
        ada.type_text("FIX LOGIN");
        assert!(ada.shows("ListItem", "mentioned you on WEB-1 Fix login"));
        ada.keys("ctrl-a backspace");
        ada.click("inbox-filter-All");
        ada.keys("j");
        assert!(
            ada.focused().contains("mentioned you on WEB-1"),
            "{}",
            ada.focused()
        );
        // With the preview's buttons focused, the keys still act on the previewed one.
        for _ in 0..15 {
            if ada.focused() == "Open task, Enter" {
                break;
            }
            ada.keys("tab");
        }
        assert_eq!(ada.focused(), "Open task, Enter");
        ada.keys("u");
        assert!(
            ada.shows("Button", "Notifications, G then I"),
            "{:#?}",
            ada.nodes()
        );
        ada.keys("u");
        assert!(ada.shows("Button", "Notifications, 1 unread"));
        ada.keys("j");
        assert!(
            ada.focused().contains("mentioned you on WEB-1"),
            "{}",
            ada.focused()
        );
        ada.press("enter");
        assert!(!ada.shows("Region", "Notifications"));
        assert!(ada.shows("Dialog", "WEB-1"), "{:#?}", ada.nodes());
        assert!(
            ada.shows("Button", "Notifications, G then I"),
            "read at once"
        );
        ada.until("saved", |ui| ui.pending() == 0);

        ada.keys("g i");
        assert!(!ada.focused().ends_with(", unread"), "{}", ada.focused());
        ada.keys("u");
        assert!(ada.focused().ends_with(", unread"), "{}", ada.focused());
        assert!(ada.shows("Button", "Notifications, 1 unread"));
        ada.keys("shift-u");
        assert!(ada.shows("Alert", "Everything is marked read"));
        assert!(ada.shows("Button", "Notifications, G then I"));
        ada.until("saved", |ui| ui.pending() == 0);
        // `Inbox.dc.html:122-137`: Mention starts a message, Enter sends it into the thread,
        // and Log time logs a quarter hour on the task.
        ada.click("inbox-mention");
        ada.type_text("bob on it");
        ada.keys("enter");
        ada.until("my reply", |ui| ui.shows("Label", "@bob on it"));
        ada.click("inbox-log-time");
        assert!(
            ada.shows("Alert", "Logged 15m on WEB-1."),
            "{:#?}",
            ada.nodes()
        );
        ada.until("saved", |ui| ui.pending() == 0);
    })
    .await
    .unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_inbox_details_change_the_task_in_place_and_fold_away_when_narrow(pool: PgPool) {
    let world = World::start(pool).await;
    let bob = world.member("member").await;
    let (owners, bobs) = (world.token(world.owner).await, world.token(bob).await);
    let (server, workspace, owner) = (world.server, world.workspace, world.owner);
    tokio::task::spawn_blocking(move || {
        let ada = &mut Ui::open(server, workspace, owner, &owners);
        one_issue(ada);
        ada.press("enter");
        ada.until("saved", |ui| ui.pending() == 0);
        give_project(ada, &[bob]);
        let bob = &mut Ui::open(server, workspace, bob, &bobs);
        bob.until("the task", |ui| ui.shows("ListItem", "WEB-1 Fix login"));
        bob.keys("j");
        bob.keys("m");
        bob.type_text("Can you check this @ada");
        bob.keys("ctrl-enter");
        ada.until("the badge", |ui| {
            ui.shows("Button", "Notifications, 1 unread")
        });
        ada.keys("g i");
        ada.until("who wrote", |ui| {
            ui.shows("Button", "In this thread, 1 person")
        });
        assert!(
            ada.shows("Label", "No time logged yet"),
            "{:#?}",
            ada.nodes()
        );

        // Each property opens the picker the task's sheet uses, and shows what was picked.
        for (row, picked, now) in [
            ("inbox-property-Priority", "high", "Priority: High"),
            ("inbox-property-Assignee", "member", "Assignee: member"),
            ("inbox-property-Estimate", "3", "Estimate: 3 points"),
        ] {
            ada.click(row);
            assert!(ada.shows("ListBox", ""), "{row}: {:#?}", ada.nodes());
            ada.type_text(picked);
            ada.keys("enter");
            assert!(!ada.shows("ListBox", ""), "{row}: {:#?}", ada.nodes());
            assert!(ada.shows("Button", now), "{now}: {:#?}", ada.nodes());
        }
        assert!(ada.shows("ListItem", "Assignee, "), "{:#?}", ada.nodes());
        ada.click("inbox-done");
        assert!(ada.shows("Button", "Status: Done"), "{:#?}", ada.nodes());
        ada.click("inbox-done");
        assert!(!ada.shows("Button", "Status: Done"));
        ada.click("inbox-copy");
        assert!(ada.shows("Alert", "WEB-1 copied"));
        ada.click("inbox-log-time");
        ada.until("the total", |ui| ui.shows("Button", "Time logged, 0h 15m"));
        assert!(ada.shows("Label", "All of it by you"));
        ada.until("saved", |ui| ui.pending() == 0);

        // Without room for three columns the details stay away until asked for, then lie over
        // the conversation: a press beside them, their button and Esc each put them away.
        ada.cx
            .simulate_resize(gpui::size(gpui::px(820.), gpui::px(800.)));
        ada.wait(400);
        assert!(!ada.shows("Complementary", "Task details"));
        for close in ["beside", "button", "escape"] {
            ada.click("inbox-details");
            settle(ada);
            let aside = ada.bounds("inbox-aside");
            assert!((f32::from(aside.right()) - 820.).abs() < 1., "{aside:?}");
            match close {
                "beside" => ada.click("inbox-search"),
                "button" => ada.click("inbox-aside-close"),
                _ => ada.press("escape"),
            }
            settle(ada);
            assert!(!ada.shows("Complementary", "Task details"), "{close}");
            assert!(ada.shows("Region", "Notifications"), "{close}");
        }
        assert_eq!(ada.focused(), "Task details");
    })
    .await
    .unwrap();
}

/// `who` is in the project and mentioned on WEB-1 by its owner, and reads that in their Inbox,
/// on its details.
fn mentioned(ada: &mut Ui, who: &mut Ui, name: &str) {
    ada.keys("m");
    ada.type_text(&format!("Can you check this @{name}"));
    // Their whole name comes from the list that opens.
    ada.press("enter");
    ada.keys("ctrl-enter");
    ada.until("saved", |ui| ui.pending() == 0);
    who.until("the badge", |ui| {
        ui.shows("Button", "Notifications, 1 unread")
    });
    who.keys("g i");
    who.until("the details", |ui| ui.shows("Button", "In this thread, "));
}

#[sqlx::test(migrations = "../../migrations")]
async fn who_may_not_change_the_task_reads_its_details_as_plain_rows(pool: PgPool) {
    let world = World::start(pool).await;
    let guest = world.member("guest").await;
    let (owners, guests) = (world.token(world.owner).await, world.token(guest).await);
    let (server, workspace, owner) = (world.server, world.workspace, world.owner);
    tokio::task::spawn_blocking(move || {
        let ada = &mut Ui::open(server, workspace, owner, &owners);
        one_issue(ada);
        ada.until("saved", |ui| ui.pending() == 0);
        give_project(ada, &[guest]);
        let ui = &mut Ui::open(server, workspace, guest, &guests);
        ui.until("the task", |ui| ui.shows("ListItem", "WEB-1 Fix login"));
        mentioned(ada, ui, "guest");
        for row in [
            "Status: ",
            "Assignee: ",
            "Priority: No priority",
            "Due date: No due date",
        ] {
            assert!(ui.shows("Label", row), "{row}: {:#?}", ui.nodes());
        }
        // Nothing offers what would be refused.
        for button in [
            "Status: ",
            "Set priority",
            "Add due date",
            "Mark done",
            "Add sub-task",
        ] {
            assert!(!ui.shows("Button", button), "{button}: {:#?}", ui.nodes());
        }
        assert!(ui.shows("Button", "Open task, Enter"));
        assert_eq!(ui.pending(), 0);
    })
    .await
    .unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_inbox_details_list_sub_tasks_and_keep_a_folded_part_folded(pool: PgPool) {
    let world = World::start(pool).await;
    let bob = world.member("member").await;
    let (owners, bobs) = (world.token(world.owner).await, world.token(bob).await);
    let (server, workspace, owner) = (world.server, world.workspace, world.owner);
    tokio::task::spawn_blocking(move || {
        let ada = &mut Ui::open(server, workspace, owner, &owners);
        one_issue(ada);
        ada.until("saved", |ui| ui.pending() == 0);
        give_project(ada, &[bob]);
        let ui = &mut Ui::open(server, workspace, bob, &bobs);
        ui.until("the task", |ui| ui.shows("ListItem", "WEB-1 Fix login"));
        ui.cx
            .simulate_resize(gpui::size(gpui::px(1500.), gpui::px(1600.)));
        mentioned(ada, ui, "member");

        // The keyboard goes back to the row its picker was opened from.
        ui.click("inbox-property-Priority");
        ui.press("escape");
        assert_eq!(ui.focused(), "Set priority");
        ui.press("tab");
        assert_eq!(ui.focused(), "Add due date");

        // Enter adds a sub-task and stays for the next; Esc leaves the field, not the Inbox.
        ui.click("inbox-sub-add");
        ui.type_text("Ask for a scope");
        ui.press("enter");
        ui.press("escape");
        assert_eq!(ui.focused(), "Add sub-task");
        ui.until("saved", |ui| ui.pending() == 0);
        assert!(
            ui.shows("Button", "Sub-tasks, 0 of 1 done"),
            "{:#?}",
            ui.nodes()
        );
        ui.click("inbox-sub-tick-WEB-2 Ask for a scope");
        assert!(
            ui.shows("Button", "Sub-tasks, 1 of 1 done"),
            "{:#?}",
            ui.nodes()
        );
        ui.click("inbox-sub-tick-WEB-2 Ask for a scope");
        assert!(ui.shows("Button", "Sub-tasks, 0 of 1 done"));

        ui.click("inbox-timer");
        assert!(ui.shows("Button", "Stop timer"), "{:#?}", ui.nodes());
        ui.click("inbox-timer");
        assert!(ui.shows("Button", "Start timer"));

        ui.click("inbox-part-Time logged");
        assert!(!ui.shows("Label", "No time logged yet"));
        ui.press("escape");
        assert!(!ui.shows("Region", "Notifications"));
        ui.keys("g i");
        ui.until("the details", |ui| ui.shows("Button", "Time logged"));
        assert!(!ui.shows("Label", "No time logged yet"), "it stays folded");
        ui.click("inbox-part-Time logged");
        assert!(ui.shows("Label", "No time logged yet"));

        ui.click("inbox-sub-WEB-2 Ask for a scope");
        assert!(ui.shows("Dialog", "WEB-2"), "{:#?}", ui.nodes());
        ui.until("saved", |ui| ui.pending() == 0);
    })
    .await
    .unwrap();
}

/// Lets a spring come to rest: it moves a step for each frame drawn.
fn settle(ui: &mut Ui) {
    for _ in 0..8 {
        ui.wait(60);
        ui.frame();
    }
}

/// The first issue's (label names, milestone name, due, estimate) as the model has them.
fn planning_of(
    ui: &mut Ui,
    number: u32,
) -> (Vec<String>, Option<String>, Option<String>, Option<u16>) {
    ui.root
        .read_with(&ui.app, |root, _| {
            let model = root.engine().model();
            let issue = model.issues().find(|i| i.number == number).unwrap();
            let labels = issue
                .labels
                .iter()
                .map(|id| model.label(*id).unwrap().name.clone())
                .collect();
            let milestone = issue
                .milestone
                .map(|id| model.milestone(id).unwrap().name.clone());
            (
                labels,
                milestone,
                issue.due.map(|d| d.to_string()),
                issue.estimate,
            )
        })
        .unwrap()
}

#[sqlx::test(migrations = "../../migrations")]
async fn labels_due_estimate_and_milestone_from_the_keyboard(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login"]);
        ui.keys("j l");
        assert!(ui.shows("ListBox", "Labels"), "{:#?}", ui.nodes());
        ui.type_text("frontend");
        assert!(ui.shows("ListBoxOption", "Create label “frontend”"));
        ui.keys("enter");
        assert!(
            !ui.shows("ListBox", "Labels"),
            "a new label closes the picker"
        );
        ui.until("saved", |ui| ui.pending() == 0);
        assert_eq!(planning_of(ui, 1).0, ["frontend"]);

        // An existing label toggles; the picker stays open for the next one.
        ui.keys("l");
        assert_eq!(
            toggled(ui, "ListBoxOption", "frontend").as_deref(),
            Some("True")
        );
        ui.type_text("Frontend");
        assert!(
            !ui.shows("ListBoxOption", "Create label"),
            "an exact match is not offered again"
        );
        ui.keys("enter");
        assert!(ui.shows("ListBox", "Labels"));
        ui.keys("escape");
        ui.until("saved", |ui| ui.pending() == 0);
        assert_eq!(planning_of(ui, 1).0, Vec::<String>::new());

        ui.keys("d");
        ui.type_text("2030-01-15");
        ui.keys("enter");
        ui.keys("shift-e");
        ui.type_text("13");
        ui.keys("enter");
        ui.keys("shift-m");
        ui.type_text("Beta");
        ui.keys("enter");
        ui.until("saved", |ui| ui.pending() == 0);
        let (_, milestone, due, points) = planning_of(ui, 1);
        assert_eq!(milestone.as_deref(), Some("Beta"));
        assert_eq!(due.as_deref(), Some("2030-01-15"));
        assert_eq!(points, Some(13));
        assert!(
            ui.shows("Label", "Due January 15, 2030"),
            "{:#?}",
            ui.nodes()
        );

        ui.press("enter");
        assert!(ui.shows("Button", "Milestone: Beta"), "{:#?}", ui.nodes());
        assert!(ui.shows("Button", "Due date: January 15, 2030"));
        assert!(ui.shows("Button", "Estimate: 13 points"));
        ui.keys("ctrl-z");
        ui.until("the undo to save", |ui| ui.pending() == 0);
        // Without one the row stays, so that people find it.
        assert!(
            ui.shows("Button", "Milestone: No milestone"),
            "{:#?}",
            ui.nodes()
        );
        assert!(ui.shows("Button", "Release: No release"));
        // Typed values that are not dates or points offer nothing.
        ui.keys("d");
        ui.type_text("someday");
        assert!(!ui.shows("ListBoxOption", ""), "{:#?}", ui.nodes());
        ui.keys("escape");
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_parent_lists_its_sub_issues_and_never_loops(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login", "Write docs"]);
        ui.keys("j j alt-p");
        assert!(ui.shows("ListBox", "Parent task"), "{:#?}", ui.nodes());
        assert!(!ui.shows("ListBoxOption", "WEB-2"), "never its own parent");
        ui.type_text("fix");
        ui.keys("enter");
        ui.until("saved", |ui| ui.pending() == 0);

        // The list now shows only the parent (UX-06 D12); it lists the sub-issue, and cannot
        // take its own sub-issue as parent.
        ui.keys("k");
        ui.press("enter");
        assert!(ui.shows("Dialog", "WEB-1"));
        assert!(ui.shows("Button", "WEB-2 Write docs"), "{:#?}", ui.nodes());
        ui.keys("alt-p");
        assert!(
            !ui.shows("ListBoxOption", "WEB-2"),
            "a sub-task cannot be the parent"
        );
        ui.keys("escape");

        // The sub-issue names its parent.
        ui.click("sub-WEB-2 Write docs");
        assert!(
            ui.shows("Button", "Parent: WEB-1 Fix login"),
            "{:#?}",
            ui.nodes()
        );
    })
    .await;
}

/// The tree lists dated milestones only (UX-06 D11); Ctrl+K dates one.
#[sqlx::test(migrations = "../../migrations")]
async fn a_milestone_joins_the_tree_once_ctrl_k_dates_it(pool: PgPool) {
    with_owner(pool, |ui| {
        board_with(ui, &["Ship it"]);
        ui.keys("j shift-m");
        ui.type_text("Beta");
        ui.keys("enter");
        ui.until("saved", |ui| ui.pending() == 0);
        assert!(!ui.shows("TreeItem", "Beta"), "undated: not in the tree");

        ui.keys("escape ctrl-k");
        ui.type_text("milestone's target");
        assert_eq!(
            selected(ui, "ListBoxOption", "").as_deref(),
            Some("Set a milestone's target date, Alt+M")
        );
        ui.keys("enter");
        assert!(
            ui.shows("ListBox", "Date which milestone?"),
            "{:#?}",
            ui.nodes()
        );
        ui.type_text("Beta");
        ui.keys("enter");
        assert!(
            ui.shows("ListBox", "Target date for Beta"),
            "{:#?}",
            ui.nodes()
        );
        ui.type_text("2027-03-31");
        ui.keys("enter");
        ui.until("the dated milestone", |ui| {
            ui.shows("TreeItem", "Beta, Mar 31")
        });
        assert!(ui.shows("Alert", "Beta is due Mar 31"), "{:#?}", ui.nodes());

        // Undo takes the date back, and the milestone leaves the tree.
        ui.keys("ctrl-z");
        ui.until("undone", |ui| !ui.shows("TreeItem", "Beta"));
    })
    .await;
}

/// Sub-issues live in their parent (UX-06 D12): the board and the list show top-level issues.
#[sqlx::test(migrations = "../../migrations")]
async fn sub_issues_show_only_inside_their_parent(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login", "Write docs"]);
        ui.keys("j j alt-p");
        ui.type_text("fix");
        ui.keys("enter");
        ui.until("saved", |ui| ui.pending() == 0);
        ui.keys("escape");
        let rows = |ui: &mut Ui| -> Vec<String> {
            ui.nodes()
                .into_iter()
                .filter(|(role, label)| role == "ListItem" && label.starts_with("WEB-"))
                .map(|(_, label)| label)
                .collect()
        };
        assert!(
            rows(ui).iter().all(|row| !row.starts_with("WEB-2 ")),
            "the list hides the sub-task: {:?}",
            rows(ui)
        );
        assert!(ui.shows("ListItem", "WEB-1 Fix login"));
        ui.keys("ctrl-b");
        assert_eq!(ui.items_in("Todo"), ["WEB-1 Fix login"], "the board too");
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn archive_hides_undo_and_show_archived_restore_and_purge(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login", "Write docs"]);
        ui.keys("j ctrl-delete");
        ui.confirm();
        assert!(ui.shows("Alert", "Deleted WEB-1."), "{:#?}", ui.nodes());
        assert_eq!(ui.items_in("Tasks"), ["WEB-2 Write docs"]);
        ui.keys("ctrl-z");
        assert_eq!(ui.items_in("Tasks").len(), 2);
        ui.until("saved", |ui| ui.pending() == 0);

        // Purge refuses an issue that is not archived.
        ui.keys("j shift-delete");
        assert!(
            ui.shows("Alert", "Delete the task first"),
            "{:#?}",
            ui.nodes()
        );

        ui.keys("ctrl-delete");
        ui.confirm();
        ui.until("saved", |ui| ui.pending() == 0);
        ui.keys("alt-a");
        assert_eq!(
            ui.items_in("Tasks"),
            ["WEB-1 Fix login, archived", "WEB-2 Write docs"]
        );
        ui.keys("j ctrl-delete");
        assert!(ui.shows("Alert", "Restored WEB-1."), "{:#?}", ui.nodes());
        ui.until("saved", |ui| ui.pending() == 0);
        assert_eq!(
            ui.items_in("Tasks"),
            ["WEB-1 Fix login", "WEB-2 Write docs"]
        );

        ui.keys("ctrl-delete");
        ui.confirm();
        ui.until("saved", |ui| ui.pending() == 0);
        ui.keys("shift-delete");
        assert!(
            ui.shows("Dialog", "Delete WEB-1 for good?"),
            "{:#?}",
            ui.nodes()
        );
        assert_eq!(ui.items_in("Tasks").len(), 2, "one press deletes nothing");
        ui.confirm();
        assert!(ui.shows("Alert", "Deleted WEB-1 for good."));
        ui.until("the purge to save", |ui| ui.pending() == 0);
        assert_eq!(ui.items_in("Tasks"), ["WEB-2 Write docs"]);
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn uploaded_files_list_in_the_panel(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login"]);
        ui.keys("j");
        ui.press("enter");
        assert!(ui.shows("Group", "Files, "), "{:#?}", ui.nodes());
        let issue = ui
            .root
            .read_with(&ui.app, |root, _| {
                root.engine().model().issues().next().unwrap().id
            })
            .unwrap();
        let sent = ui
            .root
            .read_with(&ui.app, |root, _| {
                root.engine().upload(
                    protocol::AttachTo::Issue(issue),
                    "notes.txt".into(),
                    b"hello\n".to_vec(),
                )
            })
            .unwrap();
        assert!(sent.blocking_recv().unwrap().is_ok());
        ui.until("the file to sync", |ui| {
            ui.shows("Button", "Open notes.txt, 6 B")
        });
        // It opens here, not in the browser.
        ui.click("file-notes.txt");
        ui.until("the text", |ui| ui.shows("Label", "hello"));
        assert!(ui.app.opened_url().is_none());
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn every_project_page_opens_from_every_other_and_issues_leaves_a_saved_view(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login"]);
        ui.keys("ctrl-shift-v");
        ui.type_text("Hot");
        ui.keys("enter");
        ui.until("the saved view", |ui| palette_finds_view(ui, "Hot"));
        // From the Timeline, the saved view opens from Ctrl+K.
        ui.click("tree-Website-timeline");
        assert!(ui.shows("Region", "Timeline"));
        open_view_from_palette(ui, "Hot");
        assert!(!ui.shows("Region", "Timeline"), "{:#?}", ui.nodes());
        assert!(ui.shows("Toolbar", "View Hot"), "{:#?}", ui.nodes());
        // Board leaves the saved view for every issue.
        ui.click("tree-Website-board");
        assert!(ui.shows("Toolbar", "View"));
        assert!(!ui.shows("Toolbar", "View Hot"), "{:#?}", ui.nodes());
        // Every page above another opens from it.
        for (from, to, shows) in [
            ("timeline", "sprints", "Sprints"),
            ("docs", "timeline", "Timeline"),
            ("github", "reports", "Reports"),
            ("reports", "docs", "Documents"),
        ] {
            ui.click(&format!("tree-Website-{from}"));
            ui.click(&format!("tree-Website-{to}"));
            assert!(
                ui.shows("Region", shows),
                "{from} -> {to}: {:#?}",
                ui.nodes()
            );
        }
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_board_column_adds_an_issue_in_its_own_status(pool: PgPool) {
    with_owner(pool, |ui| {
        board_with(ui, &["Fix login"]);
        assert!(
            ui.shows("Button", "Add a task to In progress"),
            "{:#?}",
            ui.nodes()
        );
        ui.click("column-add-2");
        assert!(ui.shows("Dialog", "New task"), "{:#?}", ui.nodes());
        ui.type_text("Ship the API");
        // The task goes to you unless you pick your chip again.
        assert_eq!(
            toggled(ui, "Button", "Assign to ada").as_deref(),
            Some("True")
        );
        ui.click("assign-ada");
        // The chip has the focus now, and Enter would pick it again.
        ui.keys("ctrl-enter");
        ui.until("the card", |ui| {
            ui.items_in("In progress")
                .iter()
                .any(|card| card.contains("Ship the API"))
        });
        // Cards stay the design's fixed height (two title and two description lines, the due
        // row, the footer): the assignee is a picture, nobody is a dashed ring.
        assert!(ui.shows("Image", "Unassigned"), "{:#?}", ui.nodes());
        // Layout snaps to whole pixels.
        let height = f32::from(ui.bounds("card-WEB-1").size.height);
        assert!((height - 197.25).abs() < 1., "{height}");
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_sheet_shows_the_designs_grid_and_status_chips(pool: PgPool) {
    with_owner(pool, |ui| {
        one_issue(ui);
        ui.press("enter");
        for shown in [
            "Assignee: Nobody",
            "Priority: No priority",
            "Due date: No due date",
            "Estimate: No estimate",
            "Sprint: Backlog",
            "Milestone: No milestone",
            "Release: No release",
            "Add label",
        ] {
            assert!(ui.shows("Button", shown), "{shown}: {:#?}", ui.nodes());
        }
        assert!(
            ui.shows("ProgressIndicator", "Progress, 0%"),
            "{:#?}",
            ui.nodes()
        );
        for hidden in ["Type:", "Parent:"] {
            assert!(!ui.shows("Button", hidden), "{hidden} hides while unset");
        }
        // Todo, In progress and Done as chips, the current one pressed.
        assert_eq!(
            toggled(ui, "Button", "Status Todo").as_deref(),
            Some("True")
        );
        assert_eq!(
            toggled(ui, "Button", "Status In progress").as_deref(),
            Some("False")
        );
        ui.click("quick-Done");
        ui.until("the move", |ui| {
            toggled(ui, "Button", "Status Done").as_deref() == Some("True")
        });
        assert!(
            ui.shows("ProgressIndicator", "Progress, 100%"),
            "{:#?}",
            ui.nodes()
        );
        // A field opens its picker; setting the estimate fills it.
        ui.click("property-Estimate");
        assert!(ui.shows("ListBox", "Estimate"), "{:#?}", ui.nodes());
        ui.type_text("3");
        ui.keys("enter");
        ui.until("the estimate", |ui| {
            ui.shows("Button", "Estimate: 3 points")
        });
        ui.until("saved", |ui| ui.pending() == 0);
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn sprints_plan_backlog_issues_into_a_sprint_and_back(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login", "Write docs"]);
        ui.until("saved", |ui| ui.pending() == 0);
        ui.click("tree-Website-backlog");
        assert!(ui.shows("Region", "Backlog"), "{:#?}", ui.nodes());
        assert!(ui.shows("List", "Backlog, 2 items"), "{:#?}", ui.nodes());
        assert!(ui.shows("Tab", "All, 2"), "{:#?}", ui.nodes());
        assert!(
            ui.shows("Label", "A sprint is two weeks of work"),
            "{:#?}",
            ui.nodes()
        );

        ui.click("sprint-new");
        ui.until("the sprint's number", |ui| ui.shows("Group", "Sprint 1"));
        assert!(ui.shows("List", "Sprint 1 items, 0"), "{:#?}", ui.nodes());
        ui.until("saved", |ui| ui.pending() == 0);

        let right = ui.bounds("plan-WEB-1").right();
        let edge = ui.bounds("group-Backlog").right();
        assert!(
            right > edge - gpui::px(80.) && right < edge,
            "rows fill the card: {right:?} of {edge:?}"
        );
        ui.click("plan-WEB-1");
        ui.until("the move", |ui| ui.shows("List", "Backlog, 1 item"));
        assert!(
            ui.shows("Alert", "WEB-1 planned in Sprint 1"),
            "{:#?}",
            ui.nodes()
        );
        assert!(ui.shows("List", "Sprint 1 items, 1"), "{:#?}", ui.nodes());
        assert!(
            ui.items_in("Sprint 1 items")
                .iter()
                .any(|item| item.starts_with("WEB-1"))
        );
        ui.until("saved", |ui| ui.pending() == 0);

        ui.click("unplan-WEB-1");
        ui.until("back in the backlog", |ui| {
            ui.shows("List", "Backlog, 2 items")
        });
        assert!(
            ui.shows("Alert", "WEB-1 moved back to the backlog"),
            "{:#?}",
            ui.nodes()
        );

        // The type tabs narrow both lists; new issues are tasks, which count as chores.
        ui.click("backlog-type-bugs");
        assert!(
            ui.shows("Label", "No task here matches."),
            "{:#?}",
            ui.nodes()
        );
        ui.click("backlog-type-chores");
        assert!(ui.shows("List", "Backlog, 2 items"), "{:#?}", ui.nodes());
        ui.click("backlog-type-all");

        // The search narrows the backlog and the sprints by key or title.
        ui.click("backlog-search");
        ui.type_text("docs");
        assert!(ui.shows("List", "Backlog, 1 item"), "{:#?}", ui.nodes());
        assert!(ui.items_in("Backlog, ")[0].starts_with("WEB-2 Write docs"));
        ui.keys("ctrl-a backspace");
        ui.type_text("web-1");
        assert!(ui.items_in("Backlog, ")[0].starts_with("WEB-1 "));
        ui.keys("ctrl-a backspace");

        // The field at the end of the backlog.
        ui.click("backlog-add");
        ui.type_text("Ship it");
        ui.press("enter");
        ui.until("the new item", |ui| ui.shows("ListItem", "WEB-3 Ship it"));
        assert!(ui.shows("Region", "Backlog"), "{:#?}", ui.nodes());
        assert!(ui.shows("List", "Backlog, 3 items"), "{:#?}", ui.nodes());
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn sprints_shows_the_running_sprint_its_tasks_and_the_other_tabs(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login", "Write docs"]);
        ui.until("saved", |ui| ui.pending() == 0);
        ui.keys("g s");
        assert!(ui.shows("Region", "Sprints"), "{:#?}", ui.nodes());
        assert!(
            ui.shows("Label", "No sprint is running."),
            "{:#?}",
            ui.nodes()
        );

        // Its button makes the first sprint where it is planned, and then starts it.
        ui.click("sprints-create");
        assert!(ui.shows("Region", "Backlog"), "{:#?}", ui.nodes());
        ui.keys("g s");
        ui.until("the server to number it", |ui| ui.pending() == 0);
        assert!(
            ui.shows("Label", "No sprint is running. Sprint 1 is planned for "),
            "{:#?}",
            ui.nodes()
        );
        ui.until("saved", |ui| ui.pending() == 0);
        ui.click("sprints-start");
        assert!(ui.shows("Dialog", "Start Sprint 1"), "{:#?}", ui.nodes());
        ui.click("start-confirm");
        ui.until("saved", |ui| ui.pending() == 0);
        assert!(ui.shows("Button", "Complete sprint"), "{:#?}", ui.nodes());
        ui.keys("g b");
        ui.click("plan-WEB-1");
        ui.until("the move", |ui| ui.shows("List", "Sprint 1 items, 1"));
        ui.until("saved", |ui| ui.pending() == 0);

        ui.keys("g s");
        assert!(ui.shows("Region", "Sprints"), "{:#?}", ui.nodes());
        assert!(ui.shows("Heading", "Sprint 1"), "{:#?}", ui.nodes());
        assert!(ui.shows("Group", "Sprint progress"));
        assert!(
            ui.shows("Group", "Progress, 0%, 0 of 1 task"),
            "{:#?}",
            ui.nodes()
        );
        assert!(ui.shows("Group", "Time, Day 1 of 14, 13 days left"));
        assert!(ui.shows("Row", "WEB-1 Fix login"), "{:#?}", ui.nodes());
        assert!(!ui.shows("Row", "WEB-2"), "only the sprint's tasks");
        // The work left from the server's report, in tasks while nothing is estimated.
        assert!(!ui.shows("Image", "Work left"), "folded until asked for");
        let above = ui.bounds("sprints-WEB-1").top();
        ui.click("sprints-insights");
        ui.until("the burndown", |ui| {
            ui.shows("Image", "Work left is 1 task.")
        });
        assert!(ui.shows("Label", "1 task left, ideal 1"));
        assert!(
            ui.shows("Group", "Pace, On pace, Ideal is 1 left"),
            "{:#?}",
            ui.nodes()
        );
        assert!(ui.shows("Group", "Scope, 1 task, No change"));

        let row = ui.bounds("sprints-WEB-1").top();
        assert_eq!(row, above, "the charts never push the work down");

        ui.click("sprints-tab-completed");
        assert!(ui.shows("Label", "No sprint has ended yet."));
        ui.click("sprints-tab-active");
        assert!(ui.shows("Row", "WEB-1 Fix login"));
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn esc_closes_the_task_over_a_page_before_the_page(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login", "Write docs"]);
        ui.until("saved", |ui| ui.pending() == 0);
        ui.click("tree-Website-backlog");
        let issue = ui.root.read_with(&ui.app, |root, _| {
            root.engine.model().issues().next().map(|issue| issue.id)
        });
        let root = ui.root;
        root.update(&mut ui.app, |root, window, cx| {
            root.open_panel(issue.unwrap().unwrap(), window, cx);
        })
        .unwrap();
        ui.until("the task", |ui| ui.shows("Dialog", "WEB-"));
        ui.keys("escape");
        assert!(!ui.shows("Dialog", "WEB-"), "the task goes first");
        assert!(ui.shows("Region", "Backlog"), "the page stays");
        ui.keys("j");
        assert!(ui.shows("Region", "Backlog"), "J has nothing to move here");
        ui.keys("escape");
        assert!(ui.shows("List", "Tasks"), "then the page");
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn project_docs_list_opens_and_removes_documents(pool: PgPool) {
    with_owner(pool, |ui| {
        one_issue(ui);
        for page in ["sprints", "backlog", "docs"] {
            ui.click(&format!("tree-Website-{page}"));
            assert!(!ui.shows("List", "Tasks"), "{page}");
            ui.keys("escape");
            assert!(ui.shows("List", "Tasks"), "Esc leaves {page}");
        }
        ui.click("tree-Website-docs");
        assert!(ui.shows("Region", "Documents"), "{:#?}", ui.nodes());
        assert!(ui.shows("Button", "Upload"), "{:#?}", ui.nodes());
        assert!(ui.shows("Label", "No documents yet"), "{:#?}", ui.nodes());
        let project = ui
            .root
            .read_with(&ui.app, |root, _| {
                root.engine().model().projects().next().unwrap().id
            })
            .unwrap();
        let sent = ui
            .root
            .read_with(&ui.app, |root, _| {
                root.engine().upload(
                    protocol::AttachTo::Project(project),
                    "Architecture.pdf".into(),
                    b"%PDF-1.7".to_vec(),
                )
            })
            .unwrap();
        assert!(sent.blocking_recv().unwrap().is_ok());
        ui.until("the document to sync", |ui| {
            ui.nodes().iter().any(|(role, label)| {
                role == "ListItem" && label.starts_with("Architecture.pdf, 8 B")
            })
        });
        assert!(!ui.shows("Label", "No documents yet"));
        ui.double_click("doc-open-Architecture.pdf");
        assert!(ui.shows("Heading", "Architecture.pdf"), "{:#?}", ui.nodes());
        ui.keys("escape");
        assert!(ui.app.opened_url().is_none());
        ui.right_click("doc-open-Architecture.pdf");
        ui.click("file-delete");
        ui.confirm();
        ui.until("gone", |ui| {
            !ui.nodes()
                .iter()
                .any(|(_, label)| label.starts_with("Architecture.pdf"))
        });
        assert!(
            ui.shows("Alert", "Moved Architecture.pdf to the trash."),
            "{:#?}",
            ui.nodes()
        );
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_archive_elsewhere_closes_the_panel_and_takes_the_card_off_the_board(pool: PgPool) {
    let world = World::start(pool).await;
    let token = world.token(world.owner).await;
    let (server, workspace, owner) = (world.server, world.workspace, world.owner);
    tokio::task::spawn_blocking(move || {
        let ada = &mut Ui::open(server, workspace, owner, &token);
        list_with(ada, &["Fix login", "Write docs"]);
        ada.keys("j");
        ada.press("enter");
        assert!(ada.shows("Group", "Files, "), "the panel is open");

        let other = &mut Ui::open(server, workspace, owner, &token);
        other.until("the tasks to arrive", |ui| {
            ui.shows("ListItem", "WEB-2 Write docs")
        });
        other.keys("j ctrl-delete");
        other.confirm();
        assert!(
            other.shows("Alert", "Deleted WEB-1."),
            "{:#?}",
            other.nodes()
        );
        other.until("the archive to save", |ui| ui.pending() == 0);

        ada.until("the archive to arrive", |ui| {
            ui.shows(
                "Alert",
                "That task was archived or deleted, so it was closed.",
            )
        });
        assert!(!ada.shows("Group", "Files, "), "the panel closed");
        assert_eq!(ada.items_in("Tasks"), ["WEB-2 Write docs"]);

        ada.keys("ctrl-b j");
        assert_eq!(ada.focused(), "WEB-2 Write docs");
        other.keys("escape j ctrl-delete");
        other.confirm();
        assert!(
            other.shows("Alert", "Deleted WEB-2."),
            "{:#?}",
            other.nodes()
        );
        other.until("the archive to save", |ui| ui.pending() == 0);
        ada.until("the card to leave the board", |ui| {
            !ui.shows("ListItem", "WEB-2 Write docs")
        });
        assert_ne!(
            ada.focused(),
            "WEB-2 Write docs",
            "focus left the gone card"
        );
    })
    .await
    .unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
#[cfg_attr(
    not(debug_assertions),
    ignore = "element bounds are recorded in debug builds only"
)]
async fn a_card_archived_elsewhere_while_it_is_dragged_drops_nowhere(pool: PgPool) {
    let world = World::start(pool).await;
    let token = world.token(world.owner).await;
    let (server, workspace, owner) = (world.server, world.workspace, world.owner);
    tokio::task::spawn_blocking(move || {
        let ada = &mut Ui::open(server, workspace, owner, &token);
        board_with(ada, &["Fix login", "Write docs", "Ship it"]);
        let other = &mut Ui::open(server, workspace, owner, &token);
        other.until("the tasks to arrive", |ui| {
            ui.shows("ListItem", "WEB-3 Ship it")
        });
        other.keys("ctrl-b");

        let (first, third) = (ada.bounds("card-WEB-1"), ada.bounds("card-WEB-3"));
        let below = gpui::point(third.center().x, third.bottom() - gpui::px(4.));
        ada.hold(first.center(), below);
        other.keys("j ctrl-delete");
        other.confirm();
        other.until("the archive to save", |ui| ui.pending() == 0);
        ada.until("the card to leave the board", |ui| {
            !ui.shows("ListItem", "WEB-1 Fix login")
        });
        ada.release(below);
        assert_eq!(ada.pending(), 0, "nothing to move");
        assert_eq!(ada.items_in("Todo"), ["WEB-2 Write docs", "WEB-3 Ship it"]);
    })
    .await
    .unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
#[cfg_attr(
    not(debug_assertions),
    ignore = "element bounds are recorded in debug builds only"
)]
async fn a_card_dropped_on_another_projects_board_stays_where_it_was(pool: PgPool) {
    with_owner(pool, |ui| {
        new_project(ui, "Mobile");
        ui.until("the server to confirm", |ui| ui.pending() == 0);
        board_with(ui, &["Fix login"]);
        let card = ui.bounds("card-WEB-1").center();
        ui.hold(card, gpui::point(card.x, card.y + gpui::px(20.)));
        ui.keys("ctrl-alt-right");
        assert!(!ui.shows("ListItem", "WEB-1 Fix login"), "Mobile is shown");
        let todo = ui.bounds("column-Todo").center();
        ui.drag_to(todo);
        ui.release(todo);
        assert_eq!(ui.pending(), 0, "nothing is written");
        assert!(!ui.shows("ListItem", "WEB-1 Fix login"));
        ui.keys("ctrl-alt-right");
        assert_eq!(ui.items_in("Todo"), ["WEB-1 Fix login"]);
    })
    .await;
}

/// The issue number your timer runs on, as the model has it.
fn timer_on(ui: &mut Ui) -> Option<u32> {
    ui.root
        .read_with(&ui.app, |root, _| {
            let model = root.engine().model();
            let running = model.running_timer()?;
            model.issue(running.issue).map(|issue| issue.number)
        })
        .unwrap()
}

/// Your live entries on issue `number`: minutes each, newest first.
fn entries_on(ui: &mut Ui, number: u32) -> Vec<u16> {
    ui.root
        .read_with(&ui.app, |root, _| {
            let model = root.engine().model();
            let issue = model.issues().find(|i| i.number == number).unwrap().id;
            model
                .time_entries(issue)
                .iter()
                .map(|entry| entry.minutes)
                .collect()
        })
        .unwrap()
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_account_menu_opens_settings_and_closes_on_escape(pool: PgPool) {
    with_owner(pool, |ui| {
        // The name everyone sees, not the one the last sign-in kept.
        ui.until("my name", |ui| ui.shows("Button", "Account menu for ada"));
        ui.click("account");
        assert!(ui.shows("Menu", "Account"), "{:#?}", ui.nodes());
        assert!(ui.shows("MenuItem", "Settings"));
        assert!(ui.shows("MenuItem", "Sign out"));
        let automatic = "Automatic, As your computer and phone say";
        assert_eq!(ui.focused(), automatic, "opening it moves focus in");
        // Past Away, Do not disturb and its four times, Appear offline and "last here".
        ui.keys("down down down down down down down down down");
        assert_eq!(ui.focused(), "Settings");
        ui.keys("down");
        assert!(ui.focused().ends_with(" theme"), "{}", ui.focused());
        ui.keys("down");
        assert_eq!(ui.focused(), "Check for updates");
        ui.keys("down");
        assert_eq!(ui.focused(), "Sign out");
        ui.keys("down");
        assert_eq!(
            ui.focused(),
            "What are you up to?",
            "the arrows go round the ends"
        );
        ui.keys("up");
        assert_eq!(ui.focused(), "Sign out");
        ui.keys("escape");
        assert!(!ui.shows("Menu", "Account"), "Esc closes it");
        assert_eq!(ui.focused(), "Account menu for ada, Online");

        ui.click("account");
        ui.click("account-settings");
        assert!(!ui.shows("Menu", "Account"), "choosing a row closes it");
        assert!(ui.shows("Region", "Settings"), "{:#?}", ui.nodes());
    })
    .await;
}

/// Points at the timer card and waits until it has opened, so its buttons hold still under a
/// click (the card grows upward under the pointer, as in the design).
fn open_timer_card(ui: &mut Ui) {
    let card = ui.bounds("timer-card").center();
    ui.hover(card);
    let mut last = ui.bounds("timer-card").size.height;
    ui.until("the timer card opens", |ui| {
        ui.wait(16);
        ui.frame();
        let now = ui.bounds("timer-card").size.height;
        let settled = now == last && now > gpui::px(42.);
        last = now;
        settled
    });
}

#[sqlx::test(migrations = "../../migrations")]
async fn t_starts_switches_and_stops_the_timer(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login", "Write docs"]);
        assert!(
            ui.shows("Button", "Start timer"),
            "the idle card offers Start"
        );
        assert!(ui.shows("Label", "No timer running"));
        ui.keys("j t");
        assert!(
            ui.shows("Alert", "Timer started on WEB-1."),
            "{:#?}",
            ui.nodes()
        );
        assert!(
            ui.shows("Button", "Stop timer and log time"),
            "{:#?}",
            ui.nodes()
        );
        assert!(ui.shows("Label", "WEB-1 Fix login"));
        ui.until("saved", |ui| ui.pending() == 0);
        assert_eq!(timer_on(ui), Some(1));

        ui.keys("j t");
        assert!(ui.shows("Alert", "Switched the timer from WEB-1 to WEB-2."));
        assert!(ui.shows("Label", "WEB-2 Write docs"));
        ui.until("saved", |ui| ui.pending() == 0);
        assert_eq!(timer_on(ui), Some(2));
        assert_eq!(
            entries_on(ui, 1),
            Vec::<u16>::new(),
            "under a minute logs nothing"
        );

        ui.keys("t");
        assert!(ui.shows(
            "Alert",
            "Stopped the timer on WEB-2. It ran under a minute, so nothing was logged."
        ));
        assert!(ui.shows("Button", "Start timer"));
        ui.until("saved", |ui| ui.pending() == 0);
        assert_eq!(timer_on(ui), None);

        // The sidebar card stops it too.
        ui.keys("t");
        ui.until("saved", |ui| ui.pending() == 0);
        open_timer_card(ui);
        ui.click("timer-chip");
        assert!(ui.shows("Button", "Start timer"), "{:#?}", ui.nodes());
        ui.until("saved", |ui| ui.pending() == 0);
        assert_eq!(timer_on(ui), None);
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_timer_card_pauses_resumes_stops_and_starts_again(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login", "Write docs"]);
        ui.keys("j t");
        ui.until("saved", |ui| ui.pending() == 0);
        // Hovering the card opens its details: the totals and Pause.
        open_timer_card(ui);
        assert!(ui.shows("Label", "Today, 0h 00m"), "{:#?}", ui.nodes());
        assert!(ui.shows("Label", "This week, 0h 00m"));
        assert!(ui.shows("Button", "Timesheet"));

        ui.click("timer-pause");
        ui.until("saved", |ui| ui.pending() == 0);
        assert_eq!(timer_on(ui), None, "Pause stops the timer and logs it");
        assert!(
            ui.shows("Label", "WEB-1 Fix login"),
            "the paused card keeps its task"
        );
        assert!(ui.shows("Button", "Stop timer and log time"));

        open_timer_card(ui);
        ui.click("timer-pause");
        ui.until("saved", |ui| ui.pending() == 0);
        assert_eq!(timer_on(ui), Some(1), "Resume starts on the same task");

        open_timer_card(ui);
        ui.click("timer-chip");
        ui.until("saved", |ui| ui.pending() == 0);
        assert_eq!(timer_on(ui), None);
        assert!(ui.shows("Label", "No timer running"));

        // Start times the selected task.
        ui.click("timer-chip");
        ui.until("saved", |ui| ui.pending() == 0);
        assert_eq!(timer_on(ui), Some(1));
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn shift_t_logs_time_and_the_panel_lists_it(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login"]);
        ui.keys("j shift-t");
        assert!(
            ui.shows("ListBox", "Log time on WEB-1"),
            "{:#?}",
            ui.nodes()
        );
        for preset in ["15m", "30m", "1h", "2h"] {
            assert!(
                ui.shows("ListBoxOption", preset),
                "{preset}: {:#?}",
                ui.nodes()
            );
        }
        ui.type_text("1h 30m fixed the redirect");
        assert!(
            ui.shows("ListBoxOption", "Log 1h 30m today: fixed the redirect"),
            "{:#?}",
            ui.nodes()
        );
        ui.keys("enter");
        assert!(ui.shows("Alert", "Logged 1h 30m on WEB-1."));
        ui.until("saved", |ui| ui.pending() == 0);
        assert_eq!(entries_on(ui, 1), [90]);

        ui.press("enter");
        assert!(
            ui.shows("Label", "1h 30m logged on this task"),
            "{:#?}",
            ui.nodes()
        );
        assert!(ui.shows("Button", "Start timer"));
        assert!(
            ui.shows("Button", "Today, 1h 30m, by hand"),
            "{:#?}",
            ui.nodes()
        );

        // Text that is not a duration offers nothing but the presets.
        ui.keys("shift-t");
        ui.type_text("soon");
        assert!(!ui.shows("ListBoxOption", "Log "), "{:#?}", ui.nodes());
        ui.keys("escape");
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_entry_changes_duration_then_goes(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login"]);
        ui.keys("j shift-t");
        ui.type_text("45m");
        ui.keys("enter");
        ui.until("saved", |ui| ui.pending() == 0);
        ui.press("enter");
        scroll_sheet(ui);
        ui.click("time-entry-0");
        assert!(ui.shows("ListBox", "Time entry"), "{:#?}", ui.nodes());
        ui.type_text("2h");
        assert!(
            ui.shows("ListBoxOption", "Change to 2h"),
            "{:#?}",
            ui.nodes()
        );
        ui.keys("enter");
        ui.until("saved", |ui| ui.pending() == 0);
        assert_eq!(entries_on(ui, 1), [120]);
        assert!(
            ui.shows("Label", "2h 00m logged on this task"),
            "{:#?}",
            ui.nodes()
        );

        scroll_sheet(ui);
        ui.click("time-entry-0");
        ui.type_text("delete");
        ui.keys("enter");
        assert!(
            ui.shows("Dialog", "Delete this entry?"),
            "{:#?}",
            ui.nodes()
        );
        ui.confirm();
        assert!(ui.shows("Alert", "Entry deleted"), "{:#?}", ui.nodes());
        ui.until("saved", |ui| ui.pending() == 0);
        assert_eq!(entries_on(ui, 1), Vec::<u16>::new());
        assert!(
            ui.shows("Label", "0h 00m logged on this task"),
            "{:#?}",
            ui.nodes()
        );
        ui.keys("ctrl-z");
        ui.until("the undo to save", |ui| ui.pending() == 0);
        assert_eq!(entries_on(ui, 1), [120], "Ctrl+Z brings the entry back");
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_day_past_24_hours_is_refused_at_once(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login"]);
        ui.keys("j shift-t");
        ui.type_text("23h");
        ui.keys("enter");
        ui.until("saved", |ui| ui.pending() == 0);
        ui.keys("shift-t");
        ui.type_text("2h");
        ui.keys("enter");
        let full = "A day holds at most 24 hours, so that time was not saved.";
        assert!(ui.shows("Alert", full), "{:#?}", ui.nodes());
        assert_eq!(ui.pending(), 0, "nothing was sent");
        assert_eq!(entries_on(ui, 1), [1380]);

        ui.press("enter");
        scroll_sheet(ui);
        ui.click("time-entry-0");
        ui.type_text("24h");
        ui.keys("enter");
        ui.until("saved", |ui| ui.pending() == 0);
        assert_eq!(entries_on(ui, 1), [1440], "exactly a day fits");

        // An Undo that no longer fits says so and gets out of the way of the ones before it.
        ui.click("time-entry-0");
        ui.type_text("1h");
        ui.keys("enter");
        ui.keys("escape escape shift-t");
        ui.type_text("20h");
        ui.keys("enter");
        ui.until("saved", |ui| ui.pending() == 0);
        assert_eq!(entries_on(ui, 1), [1200, 60]);
        ui.keys("ctrl-z");
        assert!(ui.shows("Alert", full), "{:#?}", ui.nodes());
        assert_eq!(entries_on(ui, 1), [1200, 60]);
        ui.keys("ctrl-z");
        ui.until("saved", |ui| ui.pending() == 0);
        assert_eq!(entries_on(ui, 1), [1200, 60], "24h back to 23h: also full");
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_auto_timer_follows_your_moves(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login"]);
        ui.keys("j s");
        ui.type_text("in progress");
        ui.keys("enter");
        ui.until("saved", |ui| ui.pending() == 0);
        assert_eq!(timer_on(ui), None, "off by default");
        ui.keys("s");
        ui.type_text("todo");
        ui.keys("enter");

        ui.keys("ctrl-k");
        ui.type_text("auto timer");
        ui.keys("enter");
        assert!(ui.shows("Alert", "Auto timer on."), "{:#?}", ui.nodes());
        ui.keys("s");
        ui.type_text("in progress");
        ui.keys("enter");
        assert!(
            ui.shows("Button", "Stop timer and log time"),
            "{:#?}",
            ui.nodes()
        );
        assert!(ui.shows("Label", "WEB-1 Fix login"));
        ui.until("saved", |ui| ui.pending() == 0);
        assert_eq!(timer_on(ui), Some(1));
        ui.keys("s");
        ui.type_text("done");
        ui.keys("enter");
        assert!(!ui.shows("Button", "Stop timer"), "{:#?}", ui.nodes());
        ui.until("saved", |ui| ui.pending() == 0);
        assert_eq!(timer_on(ui), None);

        ui.keys("ctrl-k");
        ui.type_text("auto timer");
        ui.keys("enter");
        assert!(ui.shows("Alert", "Auto timer off."));
    })
    .await;
}

/// A budget typed in the form that `key` opens on Time & budget, and saved.
fn set_budget(ui: &mut Ui, key: &str, text: &str) {
    ui.keys(key);
    assert!(ui.shows("Dialog", "Budget of"), "{:#?}", ui.nodes());
    ui.keys("ctrl-a");
    ui.type_text(text);
    ui.keys("enter");
    assert!(!ui.shows("Dialog", "Budget of"), "{:#?}", ui.nodes());
}

/// A rate for the first person, on every project from today.
fn add_rate(ui: &mut Ui, cost: &str) {
    ui.keys("r");
    assert!(ui.shows("Dialog", "Set a rate"), "{:#?}", ui.nodes());
    ui.click("form-person");
    ui.click("form-person-0");
    ui.keys("ctrl-a");
    ui.type_text(cost);
    ui.keys("enter");
    assert!(!ui.shows("Dialog", "Set a rate"), "{:#?}", ui.nodes());
}

#[sqlx::test(migrations = "../../migrations")]
async fn finance_sets_budgets_and_rates_and_sees_cost(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login"]);
        ui.until("saved", |ui| ui.pending() == 0);
        ui.keys("ctrl-shift-b");
        assert!(ui.shows("Region", "Time and budget"), "{:#?}", ui.nodes());
        assert!(ui.shows("Group", "Hours logged, 0 h, no budget"));
        assert!(ui.shows("Group", "Money spent, $0, no budget"));
        // What to do first stands where the figures would be empty.
        assert!(ui.shows("Button", "Set a budget"), "{:#?}", ui.nodes());
        assert!(ui.shows("Label", "No expenses yet"));

        ui.click("budget-start-set");
        assert!(ui.shows("Dialog", "Budget of Website"), "{:#?}", ui.nodes());
        assert_eq!(ui.focused(), "Hours budget");
        ui.type_text("40");
        ui.keys("tab");
        assert_eq!(ui.focused(), "Money budget");
        ui.type_text("5000");
        ui.keys("enter");
        assert!(
            ui.shows("Alert", "Budget of Website saved."),
            "{:#?}",
            ui.nodes()
        );
        assert!(!ui.shows("Button", "Set a budget"));
        ui.until("saved", |ui| ui.pending() == 0);
        assert!(ui.shows("Group", "Hours logged, 0 h, 0% of 40 h"));
        assert!(ui.shows("Group", "Money spent, $0, 0% of $5,000"));
        // Both were one step, so one Undo takes both back.
        ui.keys("ctrl-z");
        ui.until("both budgets gone", |ui| {
            ui.shows("Group", "Hours logged, 0 h, no budget")
                && ui.shows("Group", "Money spent, $0, no budget")
        });
        ui.until("saved", |ui| ui.pending() == 0);
        set_budget(ui, "h", "40");
        set_budget(ui, "m", "5,000");

        add_rate(ui, "75");
        assert!(
            ui.shows("Alert", "Ada Lovelace costs $75.00 an hour, from today.")
                || ui.shows("Alert", "costs $75.00 an hour"),
            "{:#?}",
            ui.nodes()
        );
        ui.until("saved", |ui| ui.pending() == 0);
        assert!(ui.shows("Button", "$75.00 an hour, not billed, Every project"));

        ui.keys("escape j shift-t");
        ui.type_text("2h");
        ui.keys("enter");
        ui.until("saved", |ui| ui.pending() == 0);
        ui.keys("ctrl-shift-b");
        ui.until("the cost", |ui| {
            ui.shows("Group", "Money spent, $150, 3% of $5,000")
        });
        assert!(
            ui.shows("Group", "Hours logged, 2 h, 5% of 40 h"),
            "{:#?}",
            ui.nodes()
        );
        ui.until("the weeks", |ui| {
            ui.shows("Group", "Hours to date, week by week")
        });
        ui.click("budget-tab-cost");
        assert!(ui.shows("Group", "Cost to date, week by week"));

        // Over the budget says so in words.
        set_budget(ui, "m", "100");
        ui.until("the warning", |ui| {
            ui.shows("Group", "Money spent, $150, Over budget, 150% of $100")
        });
        // An empty field takes the budget away.
        ui.keys("m ctrl-a backspace enter");
        assert!(
            ui.shows("Group", "Money spent, $150, Over budget"),
            "it asks first"
        );
        ui.confirm();
        assert!(!ui.shows("Dialog", "Budget of"), "{:#?}", ui.nodes());
        ui.until("no budget", |ui| {
            ui.shows("Group", "Money spent, $150, no budget")
        });
        ui.until("saved", |ui| ui.pending() == 0);

        // A currency in use cannot change.
        ui.keys("shift-c");
        ui.type_text("eur");
        ui.keys("enter");
        assert!(ui.shows(
            "Alert",
            "The currency changes only while no rate or money budget"
        ));
        assert_eq!(ui.pending(), 0);
    })
    .await;
}

/// What someone else set while the form was open stays, unless this person typed over it.
#[sqlx::test(migrations = "../../migrations")]
async fn a_budget_form_sends_only_what_was_changed_in_it(pool: PgPool) {
    let world = World::start(pool).await;
    let token = world.token(world.owner).await;
    let (server, workspace, owner) = (world.server, world.workspace, world.owner);
    tokio::task::spawn_blocking(move || {
        let budgets = |ui: &mut Ui| {
            let read = |root: &super::Workspace| {
                let model = root.engine().model();
                let project = model.projects().next().unwrap().id;
                [protocol::BudgetKind::Hours, protocol::BudgetKind::Money]
                    .map(|kind| model.budget(project, kind).map(|budget| budget.amount))
            };
            ui.root.read_with(&ui.app, |root, _| read(root)).unwrap()
        };
        let ada = &mut Ui::open(server, workspace, owner, &token);
        list_with(ada, &["Fix login"]);
        ada.until("saved", |ui| ui.pending() == 0);
        ada.keys("ctrl-shift-b m");
        ada.type_text("5000");

        let other = &mut Ui::open(server, workspace, owner, &token);
        other.until("the task", |ui| ui.shows("ListItem", "Fix login"));
        other.keys("ctrl-shift-b h");
        other.type_text("40");
        other.keys("enter");
        other.until("saved", |ui| ui.pending() == 0);

        ada.until("the hours", |ui| budgets(ui)[0].is_some());
        ada.keys("enter");
        ada.until("saved", |ui| ui.pending() == 0);
        assert!(!ada.shows("Dialog", "Budget of"), "{:#?}", ada.nodes());
        assert_eq!(budgets(ada), [Some(40 * 60), Some(500_000)]);
    })
    .await
    .unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_budget_form_refuses_and_sets_how_a_project_bills(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login"]);
        ui.until("saved", |ui| ui.pending() == 0);
        ui.keys("ctrl-shift-b h");
        ui.type_text("lots");
        ui.keys("tab");
        ui.type_text("-5");
        ui.keys("enter");
        assert!(ui.shows("Alert", "Type hours like 40"), "{:#?}", ui.nodes());
        assert!(ui.shows("Alert", "Type an amount over 0"));
        assert_eq!(ui.focused(), "Hours budget", "the first wrong one");
        assert_eq!(ui.pending(), 0, "nothing is sent");
        ui.type_text("x");
        assert!(!ui.shows("Alert", "Type hours like 40"), "typing clears it");
        ui.keys("escape");
        assert!(ui.shows("Dialog", "Discard this budget?"));
        ui.confirm();
        assert!(!ui.shows("Dialog", "Budget of"), "{:#?}", ui.nodes());
        assert!(
            ui.shows("Region", "Time and budget"),
            "only the form closes"
        );

        // A fixed fee needs its amount, and only then has a field for it.
        ui.keys("b");
        assert!(!ui.shows("TextInput", "Fee"), "{:#?}", ui.nodes());
        ui.click("form-fixed-fee");
        assert_eq!(ui.focused(), "Fee");
        ui.keys("enter");
        assert!(ui.shows("Alert", "Type the fee"), "{:#?}", ui.nodes());
        ui.type_text("1200");
        ui.keys("enter");
        ui.until("saved", |ui| ui.pending() == 0);
        assert!(
            ui.shows("Group", "How it bills: Fixed fee of $1,200"),
            "{:#?}",
            ui.nodes()
        );
        ui.click("budget-billing-edit");
        ui.click("form-time-materials");
        ui.click("form-save");
        ui.until("saved", |ui| ui.pending() == 0);
        assert!(ui.shows("Group", "How it bills: Time and materials"));
        ui.keys("ctrl-z");
        ui.until("the fee again", |ui| {
            ui.shows("Group", "How it bills: Fixed fee of $1,200")
        });
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_rate_is_added_replaced_and_removed_in_its_form(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login"]);
        ui.until("saved", |ui| ui.pending() == 0);
        ui.keys("ctrl-shift-b");
        add_rate(ui, "75");
        ui.until("saved", |ui| ui.pending() == 0);

        // A row opens the person's form, their amounts in it.
        ui.keys("j");
        ui.press("enter");
        assert_eq!(ui.focused(), "Cost an hour", "{:#?}", ui.nodes());
        assert!(ui.shows("Status", "Margin –."), "{:#?}", ui.nodes());
        ui.keys("tab");
        assert_eq!(ui.focused(), "Billed an hour");
        ui.type_text("100");
        assert!(
            ui.shows("Status", "Margin 25%. Every billed hour leaves $25.00."),
            "{:#?}",
            ui.nodes()
        );
        // The same day takes the old one's place.
        ui.keys("enter");
        ui.until("saved", |ui| ui.pending() == 0);
        assert!(ui.shows("Button", "$75.00 an hour, billed $100.00, 25% margin"));

        ui.keys("j");
        ui.press("enter");
        assert!(ui.maybe_bounds("form-rate-edit-0").is_some());
        assert!(ui.maybe_bounds("form-rate-edit-1").is_none(), "replaced");

        // Wrong amounts and days are said under their fields.
        ui.keys("ctrl-a");
        ui.type_text("lots");
        ui.keys("tab ctrl-a");
        ui.type_text("0");
        ui.keys("tab ctrl-a");
        ui.type_text("soon");
        ui.keys("enter");
        assert!(
            ui.shows("Alert", "Type what an hour costs"),
            "{:#?}",
            ui.nodes()
        );
        assert!(ui.shows("Alert", "Type an amount over 0, or leave it empty."));
        assert!(ui.shows("Alert", "Pick a day, or type one"));
        assert_eq!(ui.focused(), "Cost an hour");
        assert_eq!(ui.pending(), 0);

        // Another day, on one project, adds one beside it.
        ui.keys("ctrl-a");
        ui.type_text("80");
        ui.keys("tab ctrl-a backspace tab ctrl-a");
        ui.type_text("yesterday");
        ui.click("form-scope");
        ui.click("form-scope-1");
        ui.keys("enter");
        ui.until("saved", |ui| ui.pending() == 0);
        assert!(
            ui.shows("Button", "$80.00 an hour, not billed, This project"),
            "{:#?}",
            ui.nodes()
        );

        // Each earlier rate goes with Undo beside it, as a toast would be under the form.
        ui.keys("j");
        ui.press("enter");
        assert!(ui.shows("ListItem", "$80.00 an hour, not billed, Website only"));
        assert!(ui.shows(
            "ListItem",
            "$75.00 an hour, billed at $100.00, Every project"
        ));
        ui.click("form-rate-remove-1");
        ui.press("enter");
        assert!(
            ui.shows("ListItem", "Website only"),
            "Enter on the question cancels"
        );
        ui.click("form-rate-remove-1");
        ui.confirm();
        assert!(
            ui.shows("Status", "Removed $80.00 an hour"),
            "{:#?}",
            ui.nodes()
        );
        assert!(!ui.shows("ListItem", "Website only"));
        ui.click("form-removed-undo");
        ui.until("back", |ui| ui.shows("ListItem", "Website only"));
        ui.until("saved", |ui| ui.pending() == 0);
        // Escape closes the form, then the page.
        ui.keys("escape");
        assert!(!ui.shows("Dialog", "rate"), "{:#?}", ui.nodes());

        // Shift+Delete on a row removes the rate that counts, with Undo.
        ui.keys("j shift-delete");
        ui.confirm();
        ui.until("the other counts", |ui| {
            ui.shows("Button", "$75.00 an hour, billed $100.00")
        });
        ui.until("saved", |ui| ui.pending() == 0);
    })
    .await;
}

/// The day of an expense is picked on a month: by a click, by the arrow keys, or typed in words.
/// Days still to come are dimmed.
#[sqlx::test(migrations = "../../migrations")]
async fn an_expenses_day_is_picked_from_a_calendar(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login"]);
        let today = super::planning::today();
        let on = |ui: &mut Ui| {
            ui.root
                .read_with(&ui.app, |root, _| {
                    let model = root.engine().model();
                    let projects: Vec<_> = model.projects().map(|project| project.id).collect();
                    projects
                        .into_iter()
                        .flat_map(|project| model.expenses(project))
                        .map(|expense| expense.day)
                        .collect::<Vec<_>>()
                })
                .unwrap()
        };
        ui.keys("ctrl-shift-b e");
        ui.type_text("10");
        ui.click("form-category");
        ui.type_text("Software");
        ui.click("form-day");
        assert!(ui.shows("Button", "Month before"), "{:#?}", ui.nodes());
        // Tomorrow is not a day to have spent on: the month stays open.
        let tomorrow = today.plus(1);
        if tomorrow.ymd().1 != today.ymd().1 {
            ui.click("month-after");
        }
        ui.click(&format!("day-{tomorrow}"));
        assert!(ui.shows("Button", "Month before"), "{:#?}", ui.nodes());
        // Escape closes the month, not the form.
        ui.keys("escape");
        assert!(!ui.shows("Button", "Month before"), "{:#?}", ui.nodes());
        assert!(ui.shows("Dialog", "Add an expense"), "{:#?}", ui.nodes());
        // Down goes to the days, the arrows walk them, Enter takes one.
        ui.keys("down left left enter");
        assert!(!ui.shows("Button", "Month before"), "{:#?}", ui.nodes());
        ui.click("form-save");
        ui.until("saved", |ui| ui.pending() == 0);
        assert_eq!(on(ui), [today.plus(-2)]);
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_expense_is_added_changed_and_removed_in_its_form(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login"]);
        ui.until("saved", |ui| ui.pending() == 0);
        ui.keys("ctrl-shift-b e");
        assert!(ui.shows("Dialog", "Add an expense"), "{:#?}", ui.nodes());
        ui.keys("enter");
        assert!(ui.shows("Alert", "Type what it cost"), "{:#?}", ui.nodes());
        assert!(ui.shows("Alert", "Say what it was for"));
        assert_eq!(ui.pending(), 0);
        ui.type_text("125.50");
        ui.click("form-category");
        ui.type_text("Software");
        ui.click("form-note");
        ui.type_text("Adobe licence");
        ui.click("form-billable");
        // A press beside a form with something in it does not lose it.
        ui.click("workspace-switcher");
        assert!(ui.shows("Dialog", "Add an expense"), "{:#?}", ui.nodes());
        ui.click("form-save");
        assert!(
            ui.shows("Alert", "Expense added: $125.50 for Software."),
            "{:#?}",
            ui.nodes()
        );
        ui.until("saved", |ui| ui.pending() == 0);
        let shown = |ui: &mut Ui, text: &str| ui.shows("Button", text);
        assert!(shown(ui, "Software, $125.50, "), "{:#?}", ui.nodes());

        // The next one is offered the category; Enter on a row changes that one.
        ui.keys("e");
        assert!(ui.shows("Button", "Category Software"), "{:#?}", ui.nodes());
        ui.keys("escape j");
        ui.press("enter");
        assert!(ui.shows("Dialog", "Edit expense"), "{:#?}", ui.nodes());
        ui.keys("ctrl-a");
        ui.type_text("130");
        ui.click("form-day");
        ui.keys("ctrl-a");
        ui.type_text("yesterday");
        ui.keys("enter");
        ui.until("saved", |ui| ui.pending() == 0);
        assert!(shown(ui, "Software, $130.00"), "{:#?}", ui.nodes());
        assert!(!shown(ui, "$125.50"), "moved, not doubled");
        ui.keys("ctrl-z");
        ui.until("the old one", |ui| shown(ui, "Software, $125.50"));
        assert!(!shown(ui, "$130.00"));
        ui.until("saved", |ui| ui.pending() == 0);

        ui.keys("j");
        ui.press("enter");
        ui.click("form-remove");
        assert!(!ui.shows("Alert", "Expense removed."), "it asks first");
        ui.keys("escape");
        assert!(ui.shows("Dialog", "Edit expense"), "Cancel keeps the form");
        ui.click("form-remove");
        ui.confirm();
        assert!(!ui.shows("Dialog", "Edit expense"), "{:#?}", ui.nodes());
        assert!(ui.shows("Alert", "Expense removed."), "{:#?}", ui.nodes());
        assert!(ui.shows("Label", "No expenses yet"));
        ui.keys("ctrl-z");
        ui.until("back", |ui| shown(ui, "Software, $125.50"));
        ui.until("saved", |ui| ui.pending() == 0);
    })
    .await;
}

/// In a wide window the parts stand side by side and reach the page's right edge; with less room
/// they are under each other.
#[sqlx::test(migrations = "../../migrations")]
async fn settings_use_the_whole_width(pool: PgPool) {
    with_owner(pool, |ui| {
        ui.keys("ctrl-shift-m");
        let mut look = |width: f32| {
            ui.cx
                .simulate_resize(gpui::size(gpui::px(width), gpui::px(900.)));
            ui.click("settings-preferences");
            let (page, switch) = (ui.bounds("settings-page"), ui.bounds("reduce-motion"));
            assert!(
                page.right() - switch.right() < gpui::px(70.),
                "{width}: {page:?} {switch:?}"
            );
            f32::from(switch.top())
        };
        let (wide, medium) = (look(1800.), look(1280.));
        assert!(wide + 100. < medium, "{wide} beside, {medium} under");
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn rates_and_budgets_are_set_in_settings(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login"]);
        ui.until("saved", |ui| ui.pending() == 0);
        // From the palette, and from the page's own button.
        ui.keys("ctrl-k");
        ui.type_text("rates and budgets");
        ui.keys("enter");
        assert!(
            ui.shows("Heading", "Rates and budgets"),
            "{:#?}",
            ui.nodes()
        );
        assert!(ui.shows("ListItem", "no rate yet"));
        assert!(ui.shows("Button", "Set a rate: "), "{:#?}", ui.nodes());
        assert!(ui.shows(
            "ListItem",
            "Website, 0 h, no budget, $0, no budget, Not billed"
        ));
        let button = |ui: &mut Ui, starts: &str| {
            let nodes = ui.nodes().into_iter();
            let mut named = nodes
                .filter(|(role, _)| role == "Button")
                .map(|(_, label)| label);
            named.any(|label| label.starts_with(starts))
        };
        let owner = ui
            .root
            .read_with(&ui.app, |root, _| root.engine().model().me())
            .unwrap();
        ui.click(&format!("rate-row-{owner}"));
        assert_eq!(ui.focused(), "Cost an hour", "the row opens the form");
        ui.type_text("60");
        ui.keys("tab");
        ui.type_text("120");
        ui.click("form-save");
        ui.until("saved", |ui| ui.pending() == 0);
        assert!(
            ui.shows("ListItem", "$60.00 an hour, billed $120.00, 50% margin"),
            "{:#?}",
            ui.nodes()
        );
        assert!(button(ui, "Edit: "), "{:#?}", ui.nodes());
        // The button does what the row does, once.
        ui.click(&format!("rate-row-{owner}-edit"));
        assert!(ui.shows("Dialog", "rate"), "{:#?}", ui.nodes());
        ui.keys("escape");
        assert!(!ui.shows("Dialog", "rate"));
        assert!(ui.shows("Heading", "Rates and budgets"), "Settings stays");

        let project = ui.root.read_with(&ui.app, |root, _| {
            let model = root.engine().model();
            model.projects().next().map(|project| project.id)
        });
        ui.click(&format!("budget-row-{}", project.unwrap().unwrap()));
        ui.type_text("40");
        ui.keys("enter");
        ui.until("saved", |ui| ui.pending() == 0);
        assert!(
            ui.shows(
                "ListItem",
                "Website, 0 h of 40 h, $0, no budget, Not billed"
            ),
            "{:#?}",
            ui.nodes()
        );
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_member_sees_hours_but_no_money(pool: PgPool) {
    let world = World::start(pool).await;
    let bob = world.member("member").await;
    let (owners, bobs) = (world.token(world.owner).await, world.token(bob).await);
    let (server, workspace, owner) = (world.server, world.workspace, world.owner);
    let runtime = tokio::runtime::Handle::current();
    tokio::task::spawn_blocking(move || {
        {
            let ui = &mut Ui::open(server, workspace, owner, &owners);
            list_with(ui, &["Fix login"]);
            ui.keys("ctrl-shift-b");
            set_budget(ui, "h", "40");
            set_budget(ui, "m", "5000");
            add_rate(ui, "75");
            ui.until("saved", |ui| ui.pending() == 0);
        }
        runtime.block_on(world.join_projects(bob, "member"));
        let ui = &mut Ui::open(server, workspace, bob, &bobs);
        ui.until("the tasks", |ui| ui.shows("ListItem", "Fix login"));
        ui.keys("ctrl-shift-b");
        assert!(
            ui.shows("Group", "Hours logged, 0 h, everyone\u{2019}s time"),
            "{:#?}",
            ui.nodes()
        );
        let money: Vec<_> = ui
            .nodes()
            .into_iter()
            .filter(|(_, label)| {
                [
                    "$", "USD", "Money", "Cost", "Profit", "Rates", "Expense", "bills",
                ]
                .iter()
                .any(|word| label.contains(word))
            })
            .collect();
        assert!(money.is_empty(), "{money:#?}");
        assert!(!ui.shows("Button", "Edit budget"));
        for (keys, why) in [
            ("h", "Only admins and project leads who see budgets"),
            ("r", "Only admins with finance access set rates."),
            (
                "e",
                "Only admins and project leads with finance access log expenses.",
            ),
            ("g f", "Only people with access to budgets"),
        ] {
            ui.keys(keys);
            assert!(ui.shows("Alert", why), "{keys}: {:#?}", ui.nodes());
            assert!(!ui.shows("Dialog", ""), "{keys}: {:#?}", ui.nodes());
        }
        assert_eq!(ui.pending(), 0);
    })
    .await
    .unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn time_and_budget_opens_offline_and_takes_a_budget(pool: PgPool) {
    let world = World::start(pool).await;
    let token = world.token(world.owner).await;
    let (workspace, owner) = (world.workspace, world.owner);
    // A server on a runtime of its own: ending that cuts the open connection.
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address: SocketAddr = listener.local_addr().unwrap();
    let listener = listener.into_std().unwrap();
    let options = (*world.pool.connect_options()).clone();
    tokio::task::spawn_blocking(move || {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        runtime.spawn(async move {
            let pool = PgPool::connect_with(options).await.unwrap();
            let listener = TcpListener::from_std(listener).unwrap();
            Box::pin(server::serve(
                listener,
                pool,
                None,
                None,
                None,
                std::future::pending(),
            ))
            .await
        });
        let ui = &mut Ui::open(address, workspace, owner, &token);
        ui.until("online", |ui| ui.shows("Label", "No projects"));
        new_project(ui, "Website");
        ui.until("saved", |ui| ui.pending() == 0);
        runtime.shutdown_background();
        ui.until("the offline banner", |ui| ui.shows("Status", "Offline"));
        ui.keys("escape ctrl-shift-b");
        assert!(
            ui.shows("Label", "The weeks come back when you are online."),
            "{:#?}",
            ui.nodes()
        );
        set_budget(ui, "h", "40");
        assert!(ui.shows("Group", "Hours logged, 0 h, 0% of 40 h"));
        assert_eq!(ui.pending(), 1, "kept until the server is back");
    })
    .await
    .unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn f_gives_and_takes_finance_access(pool: PgPool) {
    let world = World::start(pool).await;
    world.member("member").await;
    let token = world.token(world.owner).await;
    let (server, workspace, owner) = (world.server, world.workspace, world.owner);
    tokio::task::spawn_blocking(move || {
        let ui = &mut Ui::open(server, workspace, owner, &token);
        let finance = |ui: &mut Ui| ui.shows("ListItem", "Member, No projects, finance access");
        ui.until("online", Ui::online);
        ui.keys("ctrl-shift-m");
        ui.until("the owner", |ui| {
            ui.shows("ListItem", "ada, ada@example.com, Owner")
        });
        assert!(ui.shows(
            "ListItem",
            "ada, ada@example.com, Owner, All projects, finance access"
        ));
        ui.keys("k f");
        assert!(
            ui.shows("Alert", "The Owner role always has finance access."),
            "{:#?}",
            ui.nodes()
        );
        ui.keys("j f");
        assert!(ui.shows("Alert", "can now see budgets and rates"));
        ui.until("saved", |ui| ui.pending() == 0);
        assert!(finance(ui), "{:#?}", ui.nodes());
        ui.keys("f");
        assert!(ui.shows("Alert", "can no longer see money"));
        ui.until("saved", |ui| ui.pending() == 0);
        assert!(!finance(ui));
    })
    .await
    .unwrap();
}

/// Insights open on every project; this picks the first one.
fn pick_first_project(ui: &mut Ui) {
    ui.click("insights-project");
    ui.click("insights-menu-1");
}

#[sqlx::test(migrations = "../../migrations")]
async fn insights_show_progress_the_plan_and_cost_to_finance(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login"]);
        ui.until("saved", |ui| ui.pending() == 0);
        ui.keys("ctrl-shift-i");
        pick_first_project(ui);
        assert!(ui.shows("Heading", "Insights"), "{:#?}", ui.nodes());
        ui.until("the report", |ui| {
            ui.shows("Tab", "Work in progress, 0 tasks")
        });
        assert!(ui.shows("Label", "Finished tasks show here"));
        let (flow, finish) = (ui.bounds("insights-flow"), ui.bounds("insights-finish"));
        assert_eq!(flow.size, finish.size, "side by side and equally tall");
        assert_eq!(flow.top(), finish.top());
        assert!(ui.shows("Label", "No task has been worked on yet."));
        assert!(ui.shows("Label", "Nobody has work in progress."));

        ui.keys("d");
        assert!(ui.shows("ListBox", "Dates for WEB"), "{:#?}", ui.nodes());
        ui.type_text("today to 2099-12-31");
        assert!(
            ui.shows("ListBoxOption", "From today to"),
            "{:#?}",
            ui.nodes()
        );
        ui.keys("enter");
        assert!(
            ui.shows("Alert", "WEB runs from today to"),
            "{:#?}",
            ui.nodes()
        );
        ui.until("saved", |ui| ui.pending() == 0);

        ui.keys("ctrl-shift-b");
        set_budget(ui, "h", "40");
        add_rate(ui, "75");
        ui.until("saved", |ui| ui.pending() == 0);
        ui.keys("escape j shift-t");
        assert!(
            ui.shows("ListBox", "Log time on WEB-1"),
            "{:#?}",
            ui.nodes()
        );
        ui.type_text("2h");
        ui.keys("enter");
        ui.until("saved", |ui| ui.pending() == 0);

        // The burn is on Reports, in the project's open row.
        ui.keys("g r");
        ui.keys("d");
        assert!(
            ui.shows("Alert", "Pick one project here to set its dates."),
            "{:#?}",
            ui.nodes()
        );
        ui.click("report-row-0");
        ui.until("the hours", |ui| {
            ui.shows("Image", "Hours burn: 2h logged against a plan of")
        });
        assert!(
            ui.shows("Image", "Cost burn: 150.00 USD logged."),
            "{:#?}",
            ui.nodes()
        );
        assert!(
            ui.shows("ListItem", "ada, 2 h, 100% of its hours"),
            "{:#?}",
            ui.nodes()
        );
        // From the keyboard too, the dates open at their button.
        ui.keys("d");
        assert!(ui.shows("ListBox", "Dates for WEB"), "{:#?}", ui.nodes());
        let (button, popup) = (ui.bounds("report-dates"), ui.bounds("picker"));
        let near = gpui::px(16.);
        assert!(
            popup.top() <= button.bottom() + near
                && popup.bottom() >= button.top() - near
                && popup.left() <= button.right()
                && popup.right() >= button.left(),
            "{popup:?} is not at {button:?}"
        );
        ui.keys("escape");
        ui.click("report-row-0");
        assert!(!ui.shows("Image", "Hours burn"), "a second press closes it");
        ui.keys("escape");
        assert!(!ui.shows("Region", "Reports"));
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_member_sees_insights_without_money_and_cannot_set_dates(pool: PgPool) {
    let world = World::start(pool).await;
    let bob = world.member("member").await;
    let (owners, bobs) = (world.token(world.owner).await, world.token(bob).await);
    let (server, workspace, owner) = (world.server, world.workspace, world.owner);
    let runtime = tokio::runtime::Handle::current();
    tokio::task::spawn_blocking(move || {
        {
            let ui = &mut Ui::open(server, workspace, owner, &owners);
            list_with(ui, &["Fix login"]);
            ui.keys("ctrl-shift-b");
            set_budget(ui, "m", "5000");
            ui.until("saved", |ui| ui.pending() == 0);
        }
        runtime.block_on(world.join_projects(bob, "member"));
        let ui = &mut Ui::open(server, workspace, bob, &bobs);
        ui.until("the tasks", |ui| ui.shows("ListItem", "Fix login"));
        ui.keys("ctrl-shift-i");
        pick_first_project(ui);
        ui.until("the report", |ui| {
            ui.shows("Tab", "Work in progress, 0 tasks")
        });
        let money: Vec<_> = ui
            .nodes()
            .into_iter()
            .filter(|(_, label)| label.contains("USD") || label.contains("Cost"))
            .collect();
        assert!(money.is_empty(), "{money:#?}");
        ui.keys("d");
        assert!(ui.shows("Alert", "Only admins and the project lead set its dates."));

        ui.keys("escape g r");
        ui.click("report-row-0");
        ui.until("the hours", |ui| ui.shows("Image", "Hours burn: no time"));
        let money: Vec<_> = ui
            .nodes()
            .into_iter()
            .filter(|(_, label)| label.contains("USD") || label.contains("Cost"))
            .collect();
        assert!(money.is_empty(), "{money:#?}");
        assert!(!ui.shows("Button", "Project dates"), "{:#?}", ui.nodes());
        assert_eq!(ui.pending(), 0);
    })
    .await
    .unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn insights_pick_a_measure_a_period_and_a_project(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login"]);
        new_project(ui, "Apps");
        ui.until("saved", |ui| ui.pending() == 0);
        ui.keys("ctrl-shift-i");
        ui.until("the report", |ui| {
            ui.shows("Tab", "Work in progress, 0 tasks")
        });
        assert!(
            ui.shows("Group", "Tasks finished by week"),
            "{:#?}",
            ui.nodes()
        );
        assert!(ui.shows("Image", "Week of "));
        ui.click("insights-tile-time");
        assert!(
            ui.shows("Group", "Time to finish by week"),
            "{:#?}",
            ui.nodes()
        );

        ui.click("insights-period");
        assert!(ui.shows("Menu", "Period"), "{:#?}", ui.nodes());
        ui.keys("escape");
        assert!(!ui.shows("Menu", "Period"), "Esc closes the menu first");
        assert!(ui.shows("Region", "Insights"));
        ui.click("insights-period");
        assert!(ui.shows("Menu", "Period"));
        ui.click("insights-period");
        assert!(
            !ui.shows("Menu", "Period"),
            "its button closes the menu, not reopens it"
        );
        ui.click("insights-period");
        ui.click("insights-export");
        assert!(!ui.shows("Menu", "Period"));
        assert!(ui.shows("Menu", "Export"), "one press, not two");
        ui.keys("escape");
        ui.click("insights-period");
        ui.click("insights-menu-0");
        assert!(ui.shows("Button", "Last 4 weeks"), "{:#?}", ui.nodes());
        assert!(!ui.shows("Menu", "Period"));

        assert!(ui.shows("Button", "All projects"), "{:#?}", ui.nodes());
        assert!(!ui.shows("Group", "Tasks by status over time"));
        ui.click("insights-project");
        assert!(ui.shows("MenuItem", "Website"), "{:#?}", ui.nodes());
        ui.click("insights-menu-2");
        assert!(ui.shows("Button", "Website"), "{:#?}", ui.nodes());
        ui.until("the other report", |ui| {
            ui.shows("Tab", "Work in progress, 0 tasks")
        });
        assert!(
            ui.shows("Group", "Time to finish by week"),
            "the measure stays"
        );
        assert!(ui.shows("Group", "Tasks by status over time"));
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn insights_of_an_empty_project_say_what_fills_them(pool: PgPool) {
    with_owner(pool, |ui| {
        new_project(ui, "Website");
        ui.until("saved", |ui| ui.pending() == 0);
        ui.keys("ctrl-shift-i");
        pick_first_project(ui);
        ui.until("the report", |ui| {
            ui.shows("Tab", "Work in progress, 0 tasks")
        });
        assert!(
            ui.shows("Label", "Create tasks to see them move"),
            "{:#?}",
            ui.nodes()
        );
        assert!(
            ui.shows("Tab", "Time to finish, None yet"),
            "{:#?}",
            ui.nodes()
        );
        assert!(
            ui.shows("Label", "No task has been worked on yet."),
            "{:#?}",
            ui.nodes()
        );
        // Its burn is on Reports, and says what fills it there.
        ui.keys("escape g r");
        ui.click("report-row-0");
        ui.until("the hours", |ui| {
            ui.shows("Image", "Hours burn: no time logged yet.")
        });
        assert!(ui.shows("Image", "Cost burn: no time logged yet."));
        assert!(ui.shows("Label", "No time logged yet. Log some on a task"));
        assert!(ui.shows("Label", "No cost yet: it follows logged time"));
    })
    .await;
}

/// Runs the palette's issue search for `key` and opens it, then sets its status to the first
/// match of `status`.
fn set_status(ui: &mut Ui, key: &str, status: &str) {
    ui.keys("ctrl-k");
    ui.type_text(key);
    ui.keys("enter");
    assert!(ui.shows("Dialog", key), "{key}: {:#?}", ui.nodes());
    ui.keys("s");
    ui.type_text(status);
    ui.keys("enter escape");
    ui.until("saved", |ui| ui.pending() == 0);
}

/// Gives the focused issue to ada and, if given, a due date.
fn mine_due(ui: &mut Ui, due: Option<domain::Day>) {
    ui.keys("a");
    ui.type_text("ada");
    ui.keys("enter");
    if let Some(due) = due {
        ui.keys("d");
        ui.type_text(&due.to_string());
        ui.keys("enter");
    }
    ui.until("saved", |ui| ui.pending() == 0);
}

/// Website with: WEB-1 Late (mine, due yesterday), WEB-2 Soon (mine, due today), WEB-3 Doing
/// (mine, in progress), WEB-4 Theirs (nobody's, due yesterday), WEB-5 Shipped (mine, done).
fn my_week(ui: &mut Ui) {
    let today = super::planning::today();
    list_with(ui, &["Late", "Soon", "Doing", "Theirs", "Shipped"]);
    ui.keys("j");
    mine_due(ui, Some(today.plus(-1)));
    ui.keys("j");
    mine_due(ui, Some(today));
    ui.keys("j");
    mine_due(ui, None);
    ui.keys("j d");
    ui.type_text(&today.plus(-1).to_string());
    ui.keys("enter j");
    mine_due(ui, Some(today.plus(-1)));
    set_status(ui, "WEB-3", "in pro");
    set_status(ui, "WEB-5", "done");
}

#[sqlx::test(migrations = "../../migrations")]
async fn home_shows_what_needs_me_and_how_projects_are_coming(pool: PgPool) {
    with_owner(pool, |ui| {
        my_week(ui);
        ui.keys("g h");
        assert!(ui.shows("Region", "Home"), "{:#?}", ui.nodes());
        // `Dashboard.dc.html:112-120`: This week holds what is due within seven days, late first.
        assert_eq!(
            selected(ui, "Tab", "This week").as_deref(),
            Some("This week, 2"),
            "{:#?}",
            ui.nodes()
        );
        for row in ["WEB-1 Late, Website, Overdue", "WEB-2 Soon, Website, Today"] {
            assert!(ui.shows("ListItem", row), "{row}: {:#?}", ui.nodes());
        }
        assert!(!ui.shows("ListItem", "WEB-3 Doing, "), "undated");
        assert!(!ui.shows("ListItem", "WEB-4 Theirs, "), "not mine");
        assert!(!ui.shows("ListItem", "WEB-5 Shipped, "), "done");
        // `Dashboard.dc.html:121-125`: a row per project: name, standing, budget, next date.
        assert!(ui.shows("Button", "View reports"), "{:#?}", ui.nodes());
        assert!(
            ui.shows("ListItem", "Website, no budget, No dates set"),
            "{:#?}",
            ui.nodes()
        );
        assert!(ui.shows("Button", "Home, G then H"));

        ui.keys("j");
        assert!(ui.focused().starts_with("WEB-1 Late"), "{}", ui.focused());
        ui.keys("j");
        assert!(ui.focused().starts_with("WEB-2 Soon"), "{}", ui.focused());
        ui.press("enter");
        assert!(!ui.shows("Region", "Home"));
        assert!(ui.shows("Dialog", "WEB-2"), "{:#?}", ui.nodes());
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn up_next_tabs_filter_by_due_and_space_marks_done(pool: PgPool) {
    with_owner(pool, |ui| {
        my_week(ui);
        ui.keys("g h");
        // `Dashboard.dc.html:317`: today `due <= 0`, overdue `due < 0`.
        ui.click("focus-tab-overdue");
        assert_eq!(
            selected(ui, "Tab", "Overdue").as_deref(),
            Some("Overdue, 1"),
            "{:#?}",
            ui.nodes()
        );
        assert!(ui.shows("ListItem", "WEB-1 Late"));
        assert!(!ui.shows("ListItem", "WEB-2 Soon"), "{:#?}", ui.nodes());
        ui.click("focus-tab-today");
        assert_eq!(selected(ui, "Tab", "Today").as_deref(), Some("Today, 2"));
        assert!(ui.shows("ListItem", "WEB-2 Soon"));

        // Space marks it done (the design draws no box): it stays, muted, and the counts drop it.
        ui.keys("j j");
        assert!(ui.focused().starts_with("WEB-2 Soon"), "{}", ui.focused());
        ui.press("space");
        assert!(ui.shows("Alert", "WEB-2 marked done."), "{:#?}", ui.nodes());
        ui.until("saved", |ui| ui.pending() == 0);
        assert!(ui.shows("ListItem", "WEB-2 Soon, Website, done"));
        assert!(ui.shows("Button", "Done. Change status"));
        assert_eq!(selected(ui, "Tab", "Today").as_deref(), Some("Today, 1"));
        assert!(ui.shows("Group", "Due in the next 3 days, 1 task, 1 overdue"));

        // Again, it goes back where it was.
        ui.press("space");
        assert!(ui.shows("Alert", "WEB-2 reopened."), "{:#?}", ui.nodes());
        ui.until("saved", |ui| ui.pending() == 0);
        assert!(ui.shows("ListItem", "WEB-2 Soon, Website, Today"));
        assert!(ui.shows("Group", "Due in the next 3 days, 2 tasks, 1 overdue"));

        // Shift+D does the same, as everywhere else.
        ui.keys("k");
        assert!(ui.focused().starts_with("WEB-1 Late"), "{}", ui.focused());
        ui.keys("shift-d");
        assert!(ui.shows("Alert", "WEB-1 marked done."), "{:#?}", ui.nodes());
    })
    .await;
}
#[sqlx::test(migrations = "../../migrations")]
async fn my_tasks_groups_what_is_open_and_mine(pool: PgPool) {
    with_owner(pool, |ui| {
        my_week(ui);
        ui.keys("g m");
        assert!(ui.shows("Region", "My tasks"), "{:#?}", ui.nodes());
        // `MyTasks.dc.html:300`: by due date first, late on top.
        for group in ["Overdue, 1", "Today, 1", "No date, 1"] {
            assert!(ui.shows("Heading", group), "{group}: {:#?}", ui.nodes());
        }
        assert!(!ui.shows("Heading", "Later"), "empty groups stay out");
        // Rows, columns and header are the project page's, and each row names its project.
        assert!(
            ui.shows("CheckBox", "Select all tasks"),
            "{:#?}",
            ui.nodes()
        );
        assert!(!ui.shows("ListItem", "WEB-4 Theirs"));
        assert!(!ui.shows("ListItem", "WEB-5 Shipped"));
        for row in [
            "WEB-1 Late, Website",
            "WEB-2 Soon, Website",
            "WEB-3 Doing, Website",
        ] {
            ui.keys("j");
            assert!(ui.focused().starts_with(row), "{row}: {}", ui.focused());
        }
        // By status, as the page grouped them before.
        ui.keys("shift-g");
        assert_eq!(ui.focused(), "Due date", "{:#?}", ui.nodes());
        ui.keys("j");
        ui.press("enter");
        assert!(ui.shows("Button", "Group: Status"), "{:#?}", ui.nodes());
        assert!(ui.shows("Heading", "In progress, 1"), "{:#?}", ui.nodes());
        assert!(ui.shows("Heading", "To do, 2"));
        assert!(!ui.shows("Heading", "In review"), "empty groups stay out");
        // WEB-3 stays selected; To do is above it, the earliest due first.
        for row in ["WEB-2 Soon", "WEB-1 Late"] {
            ui.keys("k");
            assert!(ui.focused().starts_with(row), "{row}: {}", ui.focused());
        }
        ui.keys("escape");
        assert!(!ui.shows("Region", "My tasks"));
        assert!(ui.shows("ListItem", "WEB-1 Late"), "the tasks are back");
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn home_and_my_issues_say_what_fills_them_when_empty(pool: PgPool) {
    with_owner(pool, |ui| {
        new_project(ui, "Website");
        ui.until("saved", |ui| ui.pending() == 0);
        ui.keys("g h");
        assert!(ui.shows("Region", "Home"), "{:#?}", ui.nodes());
        assert!(
            ui.shows("Label", "All clear. Nothing left in this list. Nice work."),
            "{:#?}",
            ui.nodes()
        );
        assert!(ui.shows("ListItem", "Website, no budget, No dates set"));
        ui.keys("g m");
        assert!(ui.shows("Region", "My tasks"));
        assert!(
            ui.shows("Label", "Nothing here. Try a different filter or search."),
            "{:#?}",
            ui.nodes()
        );
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn home_switches_closes_and_opens_a_project_from_the_keyboard(pool: PgPool) {
    with_owner(pool, |ui| {
        my_week(ui);
        ui.keys("g h");
        assert!(ui.shows("Region", "Home"));
        ui.keys("g m");
        assert!(ui.shows("Region", "My tasks"), "{:#?}", ui.nodes());
        assert!(!ui.shows("Region", "Home"));
        ui.keys("escape");
        assert!(!ui.shows("Region", "My tasks"));

        ui.keys("g h");
        // The rows are one tab stop, not one per row.
        let mut order = Vec::new();
        for _ in 0..12 {
            ui.keys("tab");
            order.push(ui.focused());
        }
        let rows: Vec<_> = order
            .iter()
            .filter(|l| l.starts_with("WEB-") && l.contains(", Website"))
            .collect();
        assert!(!rows.is_empty(), "the rows are reachable: {order:#?}");
        assert!(
            rows.iter().all(|l| *l == rows[0]),
            "one row per lap: {order:#?}"
        );

        ui.keys("escape g h j j j j");
        assert!(
            ui.focused().starts_with("Website, no budget, No dates set"),
            "{}",
            ui.focused()
        );
        ui.press("enter");
        assert!(!ui.shows("Region", "Home"));
        assert!(ui.shows("ListItem", "WEB-1 Late"), "the project's tasks");
        assert!(!ui.shows("Dialog", "WEB-"), "a project row opens no panel");
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn github_connects_a_repo_from_the_keyboard_and_copies_its_setup(pool: PgPool) {
    with_owner(pool, |ui| {
        one_issue(ui);
        ui.keys("ctrl-shift-g");
        assert!(ui.shows("Region", "GitHub"), "{:#?}", ui.nodes());
        assert!(ui.shows("Label", "No repo connected yet."));

        ui.keys("n");
        assert!(
            ui.shows("ListBox", "Connect a GitHub repo"),
            "{:#?}",
            ui.nodes()
        );
        ui.type_text("https://github.com/acme/web.git");
        ui.keys("enter");
        ui.until("the repo", |ui| ui.shows("ListItem", "acme/web, 0 links"));
        assert!(ui.shows("Alert", "Connected acme/web."));
        let copied = ui.cx.read_from_clipboard().and_then(|item| item.text());
        let copied = copied.unwrap_or_default();
        assert!(copied.contains("/github/"), "{copied}");
        assert!(
            copied.contains("Secret: ") && copied.contains("Pull requests"),
            "{copied}"
        );
        ui.until("saved", |ui| ui.pending() == 0);

        ui.keys("n");
        ui.type_text("acme/WEB");
        ui.keys("enter");
        assert!(
            ui.shows("Alert", "acme/WEB is connected already."),
            "{:#?}",
            ui.nodes()
        );

        ui.keys("j shift-delete");
        ui.confirm();
        ui.until("disconnected", |ui| !ui.shows("ListItem", "acme/web"));
        assert!(ui.shows("Alert", "Disconnected acme/web."));
        ui.keys("ctrl-z");
        ui.until("back", |ui| ui.shows("ListItem", "acme/web, 0 links"));
        ui.until("saved", |ui| ui.pending() == 0);

        ui.keys("escape");
        assert!(!ui.shows("Region", "GitHub"));
        ui.keys("j shift-b");
        let branch = ui.cx.read_from_clipboard().and_then(|item| item.text());
        assert_eq!(branch.as_deref(), Some("web-1-fix-login"));
        assert!(ui.shows("Alert", "Copied web-1-fix-login."));
        ui.cx
            .write_to_clipboard(gpui::ClipboardItem::new_string(String::new()));
        ui.keys("ctrl-shift-.");
        let again = ui.cx.read_from_clipboard().and_then(|item| item.text());
        assert_eq!(
            again.as_deref(),
            Some("web-1-fix-login"),
            "Ctrl+Shift+. copies too"
        );
        ui.press("enter");
        assert!(
            ui.shows("List", "Development"),
            "the panel lists links: {:#?}",
            ui.nodes()
        );
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn signing_out_names_the_unsent_work(pool: PgPool) {
    let world = World::start(pool).await;
    let token = world.token(world.owner).await;
    let (workspace, owner) = (world.workspace, world.owner);
    let spare = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address: SocketAddr = spare.local_addr().unwrap();
    drop(spare);
    tokio::task::spawn_blocking(move || {
        let mut ui = Ui::open(address, workspace, owner, &token);
        ui.until("the offline banner", |ui| ui.shows("Status", "Offline"));
        ui.keys("ctrl-shift-n");
        ui.type_text("Website");
        ui.keys("enter");
        ui.until("the waiting change", |ui| {
            ui.shows("Status", "1 change waiting")
        });
        ui.click("account");
        ui.click("sign-out");
        assert!(
            ui.shows(
                "Label",
                "1 change has not reached the server yet. Signing out deletes it."
            ),
            "{:#?}",
            ui.nodes()
        );
        ui.press("enter");
        assert!(ui.shows("Heading", "Website"), "still signed in");
    })
    .await
    .unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn cycles_from_the_keyboard_burn_down_on_sprints(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login", "Write docs"]);
        ui.until("saved", |ui| ui.pending() == 0);
        let today = super::planning::today();
        let ends = today.plus(13);
        let range = format!("today to {}", super::planning::date_text(ends, today));
        ui.keys("j shift-e");
        ui.type_text("5");
        ui.keys("enter");
        ui.keys("shift-c");
        assert!(ui.shows("ListBox", "Sprint"), "{:#?}", ui.nodes());
        assert!(ui.shows("ListBoxOption", "No sprint"));
        ui.type_text(&format!("today to {ends}"));
        assert!(
            ui.shows("ListBoxOption", &format!("Create a sprint from {range}")),
            "{:#?}",
            ui.nodes()
        );
        ui.keys("enter");
        assert!(
            ui.shows("Alert", &format!("Created a sprint from {range}.")),
            "{:#?}",
            ui.nodes()
        );
        ui.until("saved", |ui| ui.pending() == 0);
        ui.press("enter");
        assert!(
            ui.shows("Button", "Sprint: Sprint 1 · "),
            "{:#?}",
            ui.nodes()
        );
        ui.keys("escape j shift-c");
        ui.type_text("sprint 1");
        ui.keys("enter");
        ui.until("saved", |ui| ui.pending() == 0);

        ui.keys("g s");
        ui.click("sprints-insights");
        ui.until("the burndown", |ui| {
            ui.shows("Image", "Work left is 5 pts.")
        });
        assert!(ui.shows("Row", "WEB-1"), "{:#?}", ui.nodes());
        assert!(ui.shows("Row", "WEB-2"), "{:#?}", ui.nodes());
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_title_bar_goes_back_and_forward_and_switches_theme(pool: PgPool) {
    with_owner(pool, |ui| {
        new_project(ui, "Website");
        ui.until("saved", |ui| ui.pending() == 0);
        assert!(ui.shows("Status", "All changes synced"));
        assert!(ui.shows("Button", "Forward, Alt+Right, nothing there"));
        ui.keys("g h");
        assert!(ui.shows("Region", "Home"));
        ui.keys("g i");
        assert!(ui.shows("Region", "Notifications"), "{:#?}", ui.nodes());

        ui.keys("alt-left");
        assert!(ui.shows("Region", "Home"), "back to Home");
        assert!(ui.shows("Button", "Forward, Alt+Right"));
        ui.keys("alt-left");
        assert!(!ui.shows("Region", "Home"), "back to the tasks");
        assert!(ui.shows("Heading", "Website"));
        ui.keys("alt-right alt-right");
        assert!(ui.shows("Region", "Notifications"), "forward twice");
        assert!(ui.shows("Button", "Forward, Alt+Right, nothing there"));
        // Going somewhere new drops the places ahead.
        ui.keys("alt-left g m");
        assert!(ui.shows("Region", "My tasks"));
        assert!(ui.shows("Button", "Forward, Alt+Right, nothing there"));

        let switch = |ui: &mut Ui| {
            ["light", "dark"]
                .into_iter()
                .find(|mode| ui.shows("Button", &format!("Switch to {mode} theme, Ctrl+Shift+L")))
                .unwrap_or_default()
        };
        let before = switch(ui);
        assert!(!before.is_empty(), "{:#?}", ui.nodes());
        ui.switch_theme();
        assert_ne!(switch(ui), before, "the theme flipped");
        ui.switch_theme();
        assert_eq!(switch(ui), before);

        // Every control is reachable with Tab and pressed with Enter. The walk starts in My tasks,
        // whose own stops (its days, its rows) come first.
        let mut seen = Vec::new();
        for _ in 0..60 {
            ui.keys("tab");
            seen.push(ui.focused());
        }
        for label in [
            "Acme settings",
            "Back, Alt+Left",
            "Search tasks",
            "Switch to",
            "Notifications",
        ] {
            assert!(
                seen.iter().any(|l| l.starts_with(label)),
                "{label} not in {seen:#?}"
            );
        }
        for _ in 0..seen.len() {
            if ui.focused() == "Notifications" {
                break;
            }
            ui.keys("shift-tab");
        }
        assert_eq!(ui.focused(), "Notifications");
        ui.press("enter");
        assert!(
            ui.shows("Region", "Notifications"),
            "Enter on the bell opens the Inbox"
        );
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_sidebar_tree_opens_each_page_of_a_project(pool: PgPool) {
    with_owner(pool, |ui| {
        new_project(ui, "Website");
        ui.until("the project to be stored", |ui| {
            ui.shows("Button", "New task") && ui.pending() == 0
        });
        assert!(ui.shows("Tree", "Projects"), "{:#?}", ui.nodes());
        assert!(ui.shows("TreeItem", "Website"));
        assert!(ui.shows("Label", "1 project"));

        // One row per page.
        let pages: Vec<String> = ui
            .nodes()
            .into_iter()
            .filter(|(role, _)| role == "TreeItem")
            .map(|(_, label)| label)
            .collect();
        assert_eq!(
            pages,
            [
                "Website",
                "Board",
                "Timeline",
                "Backlog",
                "Sprints",
                "Milestones & releases",
                "Documents",
                "GitHub",
                "Time & budget",
                "Subscriptions",
                "Reports"
            ]
        );
        ui.click("tree-Website-timeline");
        assert!(ui.shows("Region", "Timeline"), "{:#?}", ui.nodes());
        ui.click("tree-Website-board");
        assert!(ui.shows("List", "Tasks"));
        ui.click("tree-Website-sprints");
        assert!(ui.shows("Region", "Sprints"), "{:#?}", ui.nodes());
        ui.click("tree-Website-board");
        ui.click("tree-Website-backlog");
        assert!(ui.shows("Region", "Backlog"), "{:#?}", ui.nodes());
        ui.click("tree-Website-docs");
        assert!(ui.shows("Region", "Documents"), "{:#?}", ui.nodes());
        ui.click("tree-Website-github");
        assert!(ui.shows("Region", "GitHub"), "{:#?}", ui.nodes());
        ui.click("tree-Website-subscriptions");
        assert!(ui.shows("Region", "Subscriptions"), "{:#?}", ui.nodes());
        ui.click("tree-Website-reports");
        assert!(ui.shows("Region", "Reports"), "{:#?}", ui.nodes());

        // A milestone follows the pages and opens the Timeline.
        ui.click("tree-Website-board");
        ui.until("the project to be stored", |ui| {
            ui.shows("Button", "New task") && ui.pending() == 0
        });
        ui.keys("c");
        ui.type_text("Ship it");
        ui.keys("enter escape j shift-m");
        ui.type_text("Beta");
        ui.keys("enter");
        // Only a dated milestone joins the tree (UX-06 D11).
        ui.until("saved", |ui| ui.pending() == 0);
        ui.keys("escape alt-m enter");
        ui.type_text("2027-03-31");
        ui.keys("enter");
        ui.until("the milestone", |ui| ui.shows("TreeItem", "Beta"));
        ui.click("tree-Website-milestone-Beta");
        assert!(
            ui.shows("Region", "Milestones and releases"),
            "{:#?}",
            ui.nodes()
        );
        assert!(ui.shows("Button", "Beta. No tasks yet") || ui.shows("Button", "Beta. "));

        ui.click("toggle-Website");
        assert!(!ui.shows("TreeItem", "Backlog"), "collapsed");
        ui.click("toggle-Website");
        assert!(ui.shows("TreeItem", "Backlog"), "open again");

        // From the keyboard: Left closes the project, Right opens it.
        for _ in 0..30 {
            if ui.focused() == "Website" {
                break;
            }
            ui.keys("tab");
        }
        assert_eq!(ui.focused(), "Website");
        ui.keys("left");
        assert!(!ui.shows("TreeItem", "Backlog"));
        ui.keys("right");
        assert!(ui.shows("TreeItem", "Backlog"));

        // A project closed while selected stays closed when another is chosen.
        new_project(ui, "Mobile");
        ui.until("Mobile", |ui| ui.shows("Heading", "Mobile"));
        ui.click("toggle-Website");
        assert!(ui.shows("Group", "Website pages"), "opened beside Mobile");
        ui.click("tree-Website-board");
        ui.click("toggle-Website");
        assert!(!ui.shows("Group", "Website pages"));
        ui.keys("ctrl-alt-right");
        assert!(ui.shows("Heading", "Mobile"));
        assert!(!ui.shows("Group", "Website pages"), "stays closed");
        ui.keys("ctrl-alt-left");
        assert!(
            ui.shows("Group", "Website pages"),
            "choosing it shows its pages"
        );
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_sidebar_creates_opens_settings_and_collapses_to_a_rail(pool: PgPool) {
    with_owner(pool, |ui| {
        new_project(ui, "Website");
        ui.until("the project to be stored", |ui| {
            ui.shows("Button", "New task") && ui.pending() == 0
        });
        ui.click("create-issue");
        assert_eq!(ui.focused(), "Task title");
        ui.keys("escape");

        ui.click("settings-entry");
        assert!(ui.shows("Region", "Settings"), "{:#?}", ui.nodes());

        ui.click("collapse-sidebar");
        assert!(!ui.shows("Tree", "Projects"), "{:#?}", ui.nodes());
        assert_eq!(
            ui.focused(),
            "Expand sidebar, Ctrl+\\",
            "focus moves to the rail"
        );
        assert!(ui.shows("Navigation", "Sidebar, collapsed"));
        assert!(ui.shows("Button", "Expand sidebar, Ctrl+\\"));
        ui.click("rail-inbox");
        assert!(ui.shows("Region", "Notifications"));
        ui.click("rail-project-Website");
        assert!(ui.shows("Heading", "Website"));
        ui.click("expand-sidebar");
        assert!(ui.shows("Tree", "Projects"));
    })
    .await;
}

/// The toolbar is the design's (`Main.dc.html:84-106`, UX-06 D7): Board, List and Timeline,
/// then search, Group, Filter and New task. Order, archived and saved views stay in Ctrl+K.
#[sqlx::test(migrations = "../../migrations")]
async fn the_toolbar_searches_filters_and_opens_the_timeline(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login", "Write docs"]);
        for tab in ["Board", "List"] {
            assert!(ui.shows("Tab", tab), "{tab}: {:#?}", ui.nodes());
        }
        assert!(ui.shows("Button", "New task"));
        assert!(ui.shows("Button", "Group: Status"));
        for gone in ["Order:", "Save view"] {
            assert!(!ui.shows("Button", gone), "{gone} lives in Ctrl+K");
        }

        ui.click("search-tasks");
        ui.type_text("docs");
        assert_eq!(ui.items_in("Tasks"), ["WEB-2 Write docs"]);
        ui.keys("escape ctrl-b");
        assert_eq!(
            ui.items_in("Todo"),
            ["WEB-2 Write docs"],
            "the board searches too"
        );
        ui.keys("ctrl-b");
        ui.click("search-tasks");
        ui.type_text(" nothing");
        assert_eq!(ui.items_in("Tasks"), Vec::<String>::new());
        assert!(
            ui.shows("Label", "No tasks match this search."),
            "{:#?}",
            ui.nodes()
        );
        ui.keys("ctrl-a backspace");
        assert_eq!(ui.items_in("Tasks").len(), 2, "an empty search shows all");

        ui.keys("escape escape f");
        ui.type_text("high");
        ui.keys("enter escape");
        assert!(ui.shows("Button", "Filter · 1"), "{:#?}", ui.nodes());
        ui.keys("shift-f");
        assert!(ui.shows("Button", "Filter"));
        assert!(!ui.shows("Button", "Filter ·"));

        // A saved view opens as saved, without a search left over.
        ui.keys("ctrl-shift-v");
        ui.type_text("All");
        ui.keys("enter");
        ui.until("the server to confirm", |ui| ui.pending() == 0);
        ui.click("search-tasks");
        ui.type_text("docs");
        assert_eq!(ui.items_in("Tasks").len(), 1);
        ui.keys("escape");
        open_view_from_palette(ui, "All");
        assert_eq!(ui.items_in("Tasks").len(), 2, "{:#?}", ui.nodes());

        ui.click("tree-Website-timeline");
        assert!(ui.shows("Region", "Timeline"), "{:#?}", ui.nodes());
    })
    .await;
}

/// The health pill (UX-06 D8) shows once the project has dates; none before.
#[sqlx::test(migrations = "../../migrations")]
async fn the_title_shows_health_once_the_project_has_dates(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login", "Write docs"]);
        assert!(ui.shows("Heading", "Website"));
        assert!(!ui.shows("Label", "Health:"), "no dates, no pill");

        ui.keys("escape ctrl-shift-i");
        pick_first_project(ui);
        ui.keys("d");
        ui.type_text("today to 2027-03-31");
        ui.keys("enter");
        ui.until("saved", |ui| ui.pending() == 0);
        ui.click("tree-Website-board");
        assert!(ui.shows("Label", "Health: On track"), "{:#?}", ui.nodes());
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_project_header_shows_its_figures_and_switches_layout(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login", "Write docs"]);
        assert!(ui.shows("Heading", "Website"));
        assert!(
            ui.shows("Group", "Progress, 0%, 0 of 2 done"),
            "{:#?}",
            ui.nodes()
        );
        assert!(ui.shows("Group", "Schedule, No dates"));
        // A start with no target yet, set by typing, shows as saved.
        let root = ui.root;
        root.update(&mut ui.app, |root, _, cx| {
            let project = root.selected.unwrap();
            root.typed_dates(project, "today to", cx);
        })
        .unwrap();
        assert!(ui.shows("Alert", "starts today"), "{:#?}", ui.nodes());
        assert!(ui.shows("Group", "Schedule, No target, starts "));
        // A finance member sees money: the budget, then the forecast (`Main.dc.html:69-80`);
        // hours live on the Time page.
        assert!(ui.shows("Group", "Budget, "), "{:#?}", ui.nodes());
        assert!(!ui.shows("Group", "Hours, "));
        assert!(
            ui.shows("Group", "Forecast, No forecast"),
            "{:#?}",
            ui.nodes()
        );
        ui.keys("j x s");
        ui.type_text("done");
        ui.keys("enter");
        assert!(ui.shows("Group", "Progress, 50%, 1 of 2 done"));

        ui.click("layout-Board");
        let _ = ui.bounds("column-Todo");
        ui.click("layout-List");
        assert!(ui.shows("List", "Tasks"));
        // The tabs, search and Filter are Tab stops, in reading order.
        let order: Vec<String> = (0..40)
            .map(|_| {
                ui.keys("tab");
                ui.focused()
            })
            .collect();
        let after: Vec<&str> = order
            .iter()
            .skip_while(|l| *l != "Invite people")
            .skip(1)
            .take(7)
            .map(String::as_str)
            .collect();
        assert_eq!(
            after,
            [
                "New task",
                "Board",
                "List",
                "Search tasks",
                "Group: Status",
                "Dates: all",
                "Filter"
            ],
            "{order:#?}"
        );
        // With the sheet open over a narrower window, Tab still runs through the toolbar.
        ui.cx
            .simulate_resize(gpui::size(gpui::px(1280.), gpui::px(800.)));
        for _ in 0..60 {
            if ui.focused().starts_with("WEB-") {
                break;
            }
            ui.keys("tab");
        }
        let filter = ui.bounds("filter");
        ui.press("enter");
        assert!(ui.shows("Dialog", "WEB-"), "{:#?}", ui.nodes());
        // The sheet lies over the page, which stays as it was.
        assert_eq!(ui.bounds("filter"), filter);
        let order: Vec<String> = (0..60)
            .map(|_| {
                ui.keys("tab");
                ui.focused()
            })
            .collect();
        let after: Vec<&str> = order
            .iter()
            .skip_while(|l| *l != "Invite people")
            .skip(1)
            .take(4)
            .map(String::as_str)
            .collect();
        assert_eq!(
            after,
            ["New task", "Board", "List", "Search tasks"],
            "{order:#?}"
        );
        ui.click("panel-close");
        ui.click("invite");
        assert!(ui.shows("Region", "Settings"));
    })
    .await;
}

/// Board and List are tabs of the page of tasks alone; the other pages are the sidebar's, and say
/// beside the project's name which one is open.
#[sqlx::test(migrations = "../../migrations")]
async fn only_the_board_and_the_list_are_tabs(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login"]);
        let tabs = |ui: &mut Ui| -> Vec<String> {
            let nodes = ui.nodes().into_iter();
            let tabs = nodes.filter(|(role, _)| role == "Tab");
            tabs.map(|(_, label)| label).collect()
        };
        assert_eq!(tabs(ui), ["Board", "List"]);
        ui.click("layout-Board");
        assert!(!ui.shows("List", "Tasks"), "{:#?}", ui.nodes());
        for (page, region) in [
            ("timeline", "Timeline"),
            ("backlog", "Backlog"),
            ("sprints", "Sprints"),
            ("milestones", "Milestones and releases"),
            ("docs", "Documents"),
            ("github", "GitHub"),
        ] {
            ui.click(&format!("tree-Website-{page}"));
            assert!(ui.shows("Region", region), "{page}: {:#?}", ui.nodes());
            assert!(ui.shows("Heading", "Website"), "{page}");
            assert_eq!(ui.maybe_bounds("layout-Board"), None, "{page}");
        }
        // Back on the tasks, they are shown as they were.
        ui.click("tree-Website-board");
        assert!(!ui.shows("List", "Tasks"), "{:#?}", ui.nodes());
        ui.click("layout-List");
        assert!(ui.shows("List", "Tasks"), "{:#?}", ui.nodes());
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn home_shows_this_weeks_hours_and_my_open_work(pool: PgPool) {
    with_owner(pool, |ui| {
        my_week(ui);
        ui.keys("escape j shift-t");
        ui.type_text("1h 30m");
        ui.keys("enter");
        ui.until("saved", |ui| ui.pending() == 0);
        ui.keys("g h");
        assert!(
            ui.shows("Group", "Logged this week, 1h 30m, 4% of 40h"),
            "{:#?}",
            ui.nodes()
        );
        // The design's strip (`Dashboard.dc.html:105-109, 323`): due soon is within three days.
        assert!(ui.shows("Group", "Your week"), "{:#?}", ui.nodes());
        assert!(
            ui.shows("Group", "Due in the next 3 days, 2 tasks, 1 overdue"),
            "{:#?}",
            ui.nodes()
        );
        assert!(!ui.shows("Group", "Budget used"), "no budget is set");
        assert!(ui.shows("Group", "Hours this week, 1h 30m, 100% billable"));
        // `Dashboard.dc.html:98-104`: the date, the first name, Log time and New task.
        assert!(ui.shows("Heading", ", ada"), "{:#?}", ui.nodes());
        assert!(ui.shows("Button", "New task"));
        ui.click("home-log-time");
        assert!(ui.shows("Region", "Timesheet"), "{:#?}", ui.nodes());
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn hours_this_week_reads_each_day_and_says_the_hovered_or_focused_one(pool: PgPool) {
    with_owner(pool, |ui| {
        my_week(ui);
        ui.keys("escape j shift-t");
        ui.type_text("1h 30m");
        ui.keys("enter");
        ui.until("saved", |ui| ui.pending() == 0);
        ui.keys("g h");
        // `Dashboard.dc.html:161-165`: a focusable bar per working day, read by project; a day
        // of the weekend only when it is today or has time on it.
        let days: Vec<String> = ui
            .nodes()
            .into_iter()
            .filter(|(role, _)| role == "Image")
            .map(|(_, name)| name)
            .filter(|name| name.contains("day, "))
            .collect();
        assert!((5..=7).contains(&days.len()), "{days:#?}");
        let logged = days
            .iter()
            .filter(|d| d.ends_with(", 1h 30m: Website 1h 30m"));
        assert_eq!(logged.count(), 1, "{days:#?}");
        let free = days.iter().filter(|d| d.ends_with(", nothing logged"));
        assert_eq!(free.count(), days.len() - 1, "{days:#?}");
        assert!(days[0].starts_with("Monday, "), "{days:#?}");
        assert!(
            ui.shows("Group", "Hours this week, 1h 30m"),
            "{:#?}",
            ui.nodes()
        );
        ui.bounds("home-days-bar-4");
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn home_shows_budget_used_to_finance_members(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login"]);
        ui.keys("escape ctrl-shift-b");
        set_budget(ui, "m", "100");
        add_rate(ui, "75");
        ui.until("saved", |ui| ui.pending() == 0);
        ui.keys("escape j shift-t");
        ui.type_text("2h");
        ui.keys("enter");
        ui.until("saved", |ui| ui.pending() == 0);
        ui.keys("g h");
        // `Dashboard.dc.html:323`: spent as the value, the share of the budget beside the name.
        ui.until("the budget cell", |ui| {
            ui.shows("Group", "Budget used, $150, 150% of $100")
        });
        assert!(
            ui.shows("ListItem", ", Over budget, 150% of budget, No dates set"),
            "{:#?}",
            ui.nodes()
        );
    })
    .await;
}
#[sqlx::test(migrations = "../../migrations")]
async fn new_issue_on_home_without_a_project_keeps_home_and_says_why(pool: PgPool) {
    with_owner(pool, |ui| {
        ui.keys("g h");
        assert!(ui.shows("Region", "Home"), "{:#?}", ui.nodes());
        ui.click("home-new-issue");
        assert!(ui.shows("Region", "Home"), "Home stays: {:#?}", ui.nodes());
        assert!(
            ui.shows("Alert", "Create a project first"),
            "{:#?}",
            ui.nodes()
        );
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn reports_sums_hours_cost_and_budgets_across_projects(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login"]);
        ui.until("saved", |ui| ui.pending() == 0);
        ui.keys("g r");
        assert!(ui.shows("Region", "Reports"), "{:#?}", ui.nodes());
        assert!(ui.shows("Group", "Hours logged, 0 h, 1 project"));
        assert!(ui.shows("Group", "Over budget, 0 projects, None"));
        assert!(ui.shows("Group", "Team, "), "{:#?}", ui.nodes());
        assert!(ui.shows("Group", "Share of hours, nothing logged yet"));

        ui.keys("escape ctrl-shift-b");
        set_budget(ui, "m", "100");
        add_rate(ui, "75");
        ui.until("saved", |ui| ui.pending() == 0);
        ui.keys("escape j shift-t");
        ui.type_text("2h");
        ui.keys("enter");
        ui.until("saved", |ui| ui.pending() == 0);
        ui.keys("g r");
        ui.until("the cost", |ui| ui.shows("Group", "Cost to date, $150"));
        assert!(ui.shows("Button", "Reports, G then R"), "{:#?}", ui.nodes());
        assert!(ui.shows("Group", "Hours logged, 2 h, 1 project"));
        assert!(
            ui.shows("Group", "Budget used, 150%, of $100"),
            "{:#?}",
            ui.nodes()
        );
        assert!(ui.shows("Group", "Over budget, 1 project, Website"));
        assert!(
            ui.shows("ListItem", "Website, 2 h, $150, 150% of budget"),
            "{:#?}",
            ui.nodes()
        );
        assert!(ui.shows("Group", "Share of hours, 2 h in total"));
        // `Reports.dc.html:118-131`: a line per project, off and on again by its chip, and how
        // long each budget lasts.
        ui.until("the weeks", |ui| {
            ui.shows("ListItem", "150% of budget, used up")
                && ui.shows("Button", "Website, 150%, shown")
        });
        assert!(ui.shows("Image", "Website 150%"), "{:#?}", ui.nodes());
        ui.click("reports-chip-0");
        assert!(ui.shows("Button", "Website, 150%, hidden"));
        assert!(!ui.shows("Image", "Website 150%"), "{:#?}", ui.nodes());
        ui.click("reports-chip-0");
        ui.bounds("reports-weeks-step-7");
        ui.click("reports-range");
        assert!(ui.shows("Menu", "How far back"), "{:#?}", ui.nodes());
        ui.click("reports-range-4");
        assert!(!ui.shows("Menu", "How far back"));
        ui.bounds("reports-weeks-step-3");
        assert!(ui.shows("Button", "How far back"));

        // `Reports.dc.html:241`: a figure header sorts high to low, then flips.
        assert!(
            ui.shows("Button", "Hours, sorted high to low"),
            "{:#?}",
            ui.nodes()
        );
        ui.click("reports-sort-hours");
        assert!(
            ui.shows("Button", "Hours, sorted low to high"),
            "{:#?}",
            ui.nodes()
        );
        ui.click("reports-sort-project");
        assert!(
            ui.shows("Button", "Project, sorted low to high"),
            "{:#?}",
            ui.nodes()
        );
        assert!(ui.shows("Button", "Hours, not sorted"), "{:#?}", ui.nodes());

        assert_eq!(expanded(ui, "Button", "Website"), Some(false));
        ui.click("report-row-0");
        assert_eq!(expanded(ui, "Button", "Website"), Some(true));
        scroll_down(ui, "report-row-0", 600.);
        ui.click("report-budget");
        assert!(ui.shows("Region", "Time and budget"), "{:#?}", ui.nodes());
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn timesheet_shows_the_week_and_logs_on_a_chosen_day(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login"]);
        ui.until("saved", |ui| ui.pending() == 0);
        ui.keys("g t");
        assert!(ui.shows("Region", "Timesheet"), "{:#?}", ui.nodes());
        assert!(ui.shows("Button", "Timesheet, G then T"));
        assert!(
            ui.shows("Group", "Logged, 0h 00m, 0% of 40h"),
            "{:#?}",
            ui.nodes()
        );
        assert!(ui.shows("Group", "nothing logged"), "{:#?}", ui.nodes());

        ui.keys("escape j shift-t");
        ui.type_text("2h");
        ui.keys("enter t");
        ui.until("saved", |ui| ui.pending() == 0);
        ui.keys("g t");
        assert!(
            ui.shows("Group", "Logged, 2h 00m, 5% of 40h"),
            "{:#?}",
            ui.nodes()
        );
        assert!(ui.shows("Group", "Billable, 2h 00m, 100% of logged"));
        assert!(ui.shows("ListItem", "Fix login, WEB-1 · Website, 2h 00m this week"));
        assert!(ui.shows("ListItem", "Website, 2h 00m"), "{:#?}", ui.nodes());
        // The timer is the sidebar card's.
        assert_eq!(timer_on(ui), Some(1));
        open_timer_card(ui);
        ui.click("timer-chip");
        ui.until("saved", |ui| ui.pending() == 0);
        assert_eq!(timer_on(ui), None);

        // Another day of the week, by its cell.
        let (cell, _) = free_day();
        ui.click(&cell);
        ui.type_text("30m");
        ui.keys("enter");
        ui.until("saved", |ui| ui.pending() == 0);
        assert!(
            ui.shows("ListItem", "Fix login, WEB-1 · Website, 2h 30m this week"),
            "{:#?}",
            ui.nodes()
        );
        assert!(ui.shows("Group", "Logged, 2h 30m, 6% of 40h"));
        ui.keys("left left left left left left");
        assert!(ui.shows("Button", "Day, Monday"), "{:#?}", ui.nodes());
        ui.keys("right");
        assert!(ui.shows("Button", "Day, Tuesday"), "{:#?}", ui.nodes());

        assert!(!ui.shows("Button", "Next week"), "no weeks ahead");
        ui.click("sheet-previous");
        assert!(ui.shows("Group", "Logged, 0h 00m, 0% of 40h"));
        assert!(ui.shows("Button", "Next week"));
        ui.click("sheet-next");
        assert!(ui.shows("Group", "Logged, 2h 30m, 6% of 40h"));
        ui.click("sheet-previous");
        ui.click("sheet-this-week");
        assert!(ui.shows("Group", "Logged, 2h 30m, 6% of 40h"));
        assert!(!ui.shows("Button", "This week"));
        ui.keys("left");
        assert!(ui.shows("Button", "Day, Monday"), "keys stay on the sheet");

        // The week goes for approval, and stays as submitted.
        assert!(ui.shows("Group", "Week approval: Draft"));
        ui.click("sheet-submit");
        assert!(ui.shows("Alert", "Sent for approval"), "{:#?}", ui.nodes());
        ui.until("submitted", |ui| {
            ui.shows("Group", "Week approval: Submitted, Waiting for approval")
        });
        assert!(!ui.shows("Button", "Submit week"), "one submit at a time");
        assert!(!ui.shows("Group", "Log time"), "a sent week takes no time");
        ui.click(&cell);
        assert!(
            !ui.shows("TextInput", "Fix login"),
            "its cells only tell: {:#?}",
            ui.nodes()
        );
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn settings_has_general_and_members_with_their_controls(pool: PgPool) {
    with_owner(pool, |ui| {
        ui.keys("ctrl-shift-m");
        ui.until("the owner", |ui| ui.shows("ListItem", "Owner"));
        assert!(ui.shows("Heading", "Settings"), "{:#?}", ui.nodes());
        assert!(ui.shows("Tab", "Members"));
        assert!(ui.shows("Button", "Invite people"));
        assert!(ui.shows("ListItem", "ada, ada@example.com, Owner"));
        assert!(
            !ui.shows("Button", "Role of ada"),
            "nobody changes their own"
        );
        assert!(ui.shows("Switch", "Finance access"), "{:#?}", ui.nodes());

        ui.click("settings-general");
        assert!(!ui.shows("Button", "Invite people"), "Members is hidden");
        assert!(ui.shows("Button", "Time zone, UTC. Change"));
        assert!(ui.shows(
            "Button",
            "Who can create projects, Admins and team leads. Change"
        ));
        ui.click("settings-zone");
        assert!(ui.shows("ListBox", "Time zone"), "{:#?}", ui.nodes());
        ui.keys("escape");

        ui.click("settings-members");
        assert!(ui.shows("Button", "Invite people"));

        ui.click("settings-general");
        ui.keys("i");
        assert!(ui.shows("Dialog", "Invite people"), "{:#?}", ui.nodes());
        ui.press("escape");
        assert!(!ui.shows("Dialog", "Invite people"));
        assert!(ui.shows("Heading", "General"), "it closes where it opened");
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_new_issue_dialog_creates_by_button_and_by_key(pool: PgPool) {
    with_owner(pool, |ui| {
        new_project(ui, "Website");
        ui.until("the project to be stored", |ui| {
            ui.shows("Button", "New task") && ui.pending() == 0
        });
        ui.keys("c");
        assert!(ui.shows("Dialog", "New task"), "{:#?}", ui.nodes());
        assert_eq!(ui.focused(), "Task title");
        assert!(ui.shows("Button", "Create task"), "{:#?}", ui.nodes());
        assert!(ui.shows("Button", "Cancel"));

        ui.type_text("Made with the mouse");
        ui.click("submit-issue");
        assert!(
            ui.shows("ListItem", "Made with the mouse"),
            "{:#?}",
            ui.nodes()
        );
        assert!(!ui.shows("Dialog", "New task"));

        ui.keys("c");
        ui.type_text("Made with the keyboard");
        // A chip takes Enter, so Ctrl+Enter is the key that creates from one.
        ui.keys("tab");
        assert_eq!(ui.focused(), "Start in Backlog");
        ui.keys("tab");
        ui.keys("enter");
        assert_eq!(
            toggled(ui, "Button", "Start in Todo").as_deref(),
            Some("True")
        );
        ui.keys("ctrl-enter");
        assert!(
            ui.shows("ListItem", "Made with the keyboard"),
            "{:#?}",
            ui.nodes()
        );
        assert!(!ui.shows("Dialog", "New task"));
        ui.until("both task numbers", |ui| ui.shows("ListItem", "WEB-2"));

        // Ctrl+Enter in the title is one press: one task.
        ui.keys("c");
        ui.type_text("Made once");
        ui.keys("ctrl-enter");
        ui.until("saved", |ui| ui.pending() == 0);
        let made = ui
            .nodes()
            .iter()
            .filter(|(role, label)| role == "ListItem" && label.contains("Made once"))
            .count();
        assert_eq!(made, 1);

        ui.keys("c");
        ui.click("cancel-issue");
        assert!(!ui.shows("Dialog", "New task"));
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_new_issue_dialog_asks_for_a_title_and_keeps_single_keys_out(pool: PgPool) {
    with_owner(pool, |ui| {
        new_project(ui, "Website");
        ui.until("the project to be stored", |ui| {
            ui.shows("Button", "New task") && ui.pending() == 0
        });
        ui.keys("c");
        ui.click("submit-issue");
        assert!(
            ui.shows("Alert", "Give the task a title."),
            "{:#?}",
            ui.nodes()
        );
        assert!(ui.shows("Dialog", "New task"));
        assert_eq!(ui.focused(), "Task title", "focus returns to the title");
        ui.type_text("x");
        assert!(!ui.shows("Alert", "Give the task a title."));

        // On a button, a letter is no shortcut: the dialog stays and nothing opens behind it.
        ui.keys("shift-tab");
        assert_eq!(ui.focused(), "Close");
        ui.keys("c g i");
        assert!(ui.shows("Dialog", "New task"));
        assert!(!ui.shows("Region", "Notifications"));

        // Tab walks the dialog in the order it is drawn and stays inside it.
        let mut order = Vec::new();
        for _ in 0..12 {
            ui.keys("tab");
            order.push(ui.focused());
        }
        assert_eq!(
            order,
            [
                "Task title",
                "Start in Backlog",
                "Start in Todo",
                "Start in In progress",
                "Start in In review",
                "Start in Done",
                "Start in Canceled",
                "Assign to ada",
                "Due date",
                "Cancel",
                "Create task",
                "Close"
            ]
        );
        ui.keys("escape");
        assert!(ui.shows("Dialog", "Discard this task?"));
        ui.keys("escape");
        assert!(ui.shows("Dialog", "New task"), "the question alone closes");
        ui.keys("escape");
        ui.confirm();
        assert!(!ui.shows("Dialog", "New task"));
        assert!(!ui.shows("ListItem", "x"));
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn typed_forms_have_buttons_that_do_what_enter_does(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login"]);
        ui.keys("j shift-t");
        assert!(ui.shows("Button", "Cancel"), "{:#?}", ui.nodes());
        assert!(ui.shows("Button", "Confirm"), "nothing typed yet");
        ui.click("picker-confirm");
        assert!(
            ui.shows("ListBox", "Log time on WEB-1"),
            "a disabled button does nothing"
        );

        ui.type_text("45m by mouse");
        assert!(
            ui.shows("Button", "Log 45m today: by mouse"),
            "{:#?}",
            ui.nodes()
        );
        ui.click("picker-confirm");
        assert!(
            ui.shows("Alert", "Logged 45m on WEB-1."),
            "{:#?}",
            ui.nodes()
        );
        assert!(!ui.shows("ListBox", "Log time on WEB-1"));

        ui.keys("shift-t");
        ui.click("picker-cancel");
        assert!(!ui.shows("ListBox", "Log time on WEB-1"));

        ui.keys("ctrl-shift-m");
        ui.until("the owner", |ui| ui.shows("ListItem", "Owner"));
        ui.keys("i");
        ui.type_text("dana@example.com");
        ui.click("invite-send");
        ui.until("the invite", |ui| {
            ui.shows("ListItem", "dana@example.com, Invited by ada, Member")
        });
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn description_and_comment_have_buttons(pool: PgPool) {
    with_owner(pool, |ui| {
        one_issue(ui);
        ui.press("enter");
        // The description saves itself when the pointer goes elsewhere (`Main.dc.html:240`).
        ui.keys("e");
        ui.type_text("Saved by mouse");
        ui.slow_click("sheet-title");
        assert!(!ui.shows("MultilineTextInput", "Description"));
        assert_eq!(ui.issue().1, "Saved by mouse");

        ui.click("description");
        ui.type_text(" and dropped");
        ui.keys("escape");
        ui.confirm();
        assert!(!ui.shows("MultilineTextInput", "Description"));
        assert_eq!(ui.issue().1, "Saved by mouse", "Esc throws the edit away");

        ui.until("the history", |ui| {
            ui.shows("Tab", "Activity, ") && !ui.shows("Tab", ", loading")
        });
        ui.keys("m");
        ui.type_text("Sent by mouse ");
        // Half written, it waits while the task is closed.
        ui.keys("escape");
        ui.keys("escape");
        assert!(ui.maybe_bounds("sheet-title").is_none());
        ui.press("enter");
        ui.keys("m");
        ui.keys("end");
        assert!(
            !ui.shows("Button", "Cancel"),
            "a new comment has nothing to cancel"
        );
        // The composer is at the foot of the sheet.
        scroll_sheet(ui);
        // Esc closes the picker and nothing else, wherever the keyboard is.
        ui.click("comment-emoji");
        ui.root
            .update(&mut ui.cx, |this, window, cx| {
                this.focus.focus(window, cx);
            })
            .unwrap();
        ui.keys("escape");
        assert!(ui.maybe_bounds("emoji-picker").is_none());
        assert!(
            ui.maybe_bounds("sheet-title").is_some(),
            "{:#?}",
            ui.nodes()
        );
        assert_eq!(ui.focused(), "Comment");
        ui.click("comment-emoji");
        ui.type_text("rocket");
        ui.keys("enter");
        assert_eq!(ui.focused(), "Comment");
        ui.click("comment-send");
        ui.until("the comment", |ui| {
            ui.shows("ListItem", ": Sent by mouse 🚀")
        });
        ui.until("saved", |ui| ui.pending() == 0);
        // The faded button with nothing to send puts the cursor back in the field.
        ui.slow_click("sheet-title");
        ui.click("comment-send");
        assert_eq!(ui.focused(), "Comment");
        assert_eq!(ui.pending(), 0);
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn every_button_can_be_pressed_by_assistive_tech(pool: PgPool) {
    fn check(ui: &mut Ui) -> usize {
        let mut buttons = 0;
        for node in ui.tree()["nodes"].as_object().unwrap().values() {
            let aria = &node["aria"];
            // A disabled button says so in its name; the debug tree has no disabled flag.
            let label = aria["label"].as_str().unwrap_or_default();
            if aria["role"].as_str() != Some("Button") || label.ends_with(", nothing there") {
                continue;
            }
            buttons += 1;
            assert!(
                aria["on_action"].to_string().contains("Click"),
                "a button a screen reader cannot press: {node:#}"
            );
            assert!(
                aria["selected"].is_null(),
                "a selected state makes Windows drop a button's Invoke: {node:#}"
            );
        }
        buttons
    }
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login"]);
        ui.keys("g h");
        assert!(check(ui) >= 10, "the expanded sidebar and Home");
        ui.keys("ctrl-\\");
        assert!(ui.shows("Navigation", "Sidebar, collapsed"));
        assert!(check(ui) >= 10, "the collapsed rail");
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_right_click_opens_the_issue_menu_on_that_issue(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["First", "Second"]);
        ui.right_click("row-WEB-2");
        for item in [
            "Status…",
            "Priority…",
            "Assignee…",
            "Copy branch name",
            "Sprint…",
            "Start timer",
            "Pin",
            "Delete",
        ] {
            assert!(
                ui.nodes().iter().any(|(_, label)| label.starts_with(item)),
                "{item}: {:#?}",
                ui.nodes()
            );
        }
        let priority = ui
            .nodes()
            .into_iter()
            .find(|(_, label)| label.starts_with("Priority…"))
            .unwrap();
        assert_eq!(priority.0, "MenuItem", "{priority:?}");
        ui.keys("down enter");
        assert!(ui.shows("ListBox", "Status"), "{:#?}", ui.nodes());
        ui.type_text("Done");
        ui.keys("enter");
        assert_eq!(
            ui.state_of("Second"),
            "Done",
            "the right-clicked task changed"
        );
        assert_eq!(ui.state_of("First"), "Todo", "the other one did not");
    })
    .await;
}

/// The details sheet slides over the page (`Main.dc.html:199-298`): its header steps through the
/// tasks and copies the ID, its footer marks the task done or reopens it, and the scrim closes it.
#[sqlx::test(migrations = "../../migrations")]
#[cfg_attr(
    not(debug_assertions),
    ignore = "element bounds are recorded in debug builds only"
)]
async fn the_sheet_steps_copies_finishes_and_closes(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login", "Write docs"]);
        ui.keys("j");
        ui.press("enter");
        assert!(
            ui.shows("Dialog", "WEB-1 Fix login details"),
            "{:#?}",
            ui.nodes()
        );
        ui.click("panel-next");
        assert!(ui.shows("Dialog", "WEB-2 Write docs details"));
        ui.click("panel-prev");
        assert!(ui.shows("Dialog", "WEB-1 Fix login details"));

        ui.click("panel-copy");
        let copied = ui.cx.read_from_clipboard().and_then(|item| item.text());
        assert_eq!(copied.as_deref(), Some("WEB-1"));
        assert!(ui.shows("Alert", "WEB-1 copied"), "{:#?}", ui.nodes());

        assert!(ui.shows("Button", "Mark done, Shift+D"));
        ui.click("panel-done");
        assert_eq!(ui.state_of("Fix login"), "Done");
        assert!(ui.shows("Button", "Reopen, Shift+D"), "{:#?}", ui.nodes());
        ui.keys("shift-d");
        assert_eq!(ui.state_of("Fix login"), "In progress");
        ui.switch_theme();
        assert!(
            ui.shows("Dialog", "WEB-1 Fix login details"),
            "the theme switch keeps it open"
        );

        // A click away from a picker closes the picker, not the sheet.
        let away = gpui::point(
            gpui::px(300.),
            ui.bounds("panel-close").center().y + gpui::px(200.),
        );
        ui.keys("s");
        assert!(ui.shows("ListBox", ""), "{:#?}", ui.nodes());
        ui.cx.simulate_click(away, gpui::Modifiers::none());
        ui.cx.run_until_parked();
        assert!(!ui.shows("ListBox", ""), "the picker closed");
        assert!(ui.shows("Dialog", "WEB-1"), "the sheet stayed");

        // The scrim closes the sheet and keeps a title being typed.
        ui.click("sheet-title");
        ui.keys("ctrl-a");
        ui.type_text("Fix the login");
        ui.cx.simulate_click(away, gpui::Modifiers::none());
        ui.cx.run_until_parked();
        assert!(!ui.shows("Dialog", "WEB-1"), "the scrim closes the sheet");
        assert!(
            ui.shows("ListItem", "WEB-1 Fix the login"),
            "{:#?}",
            ui.nodes()
        );
        ui.until("saved", |ui| ui.pending() == 0);
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_issue_panel_has_buttons_to_copy_archive_and_close(pool: PgPool) {
    with_owner(pool, |ui| {
        one_issue(ui);
        ui.press("enter");
        assert!(ui.shows("Dialog", "WEB-1 Fix login"), "{:#?}", ui.nodes());
        ui.keys("shift-b");
        let copied = ui.cx.read_from_clipboard().and_then(|item| item.text());
        assert!(
            copied.is_some_and(|text| text.contains("web-1")),
            "the branch name is copied"
        );
        // It stands below the edge of the window.
        for _ in 0..60 {
            if ui.focused().starts_with("Log, ") {
                break;
            }
            ui.press("tab");
        }
        ui.press("enter");
        assert!(
            ui.shows("ListBox", "Log time on WEB-1"),
            "{:#?}",
            ui.nodes()
        );
        ui.click("picker-cancel");
        assert!(ui.shows("Button", "Add files"), "{:#?}", ui.nodes());
        ui.click("panel-close");
        assert!(
            !ui.shows("Dialog", "WEB-1 Fix login"),
            "Close closes the panel"
        );

        ui.press("enter");
        ui.click("panel-archive");
        ui.confirm();
        ui.until("deleted", |ui| ui.shows("Alert", "Deleted"));
    })
    .await;
}

/// A project with `titles` in its Timeline: line 0 is the group, the tasks follow.
fn timeline_with(ui: &mut Ui, titles: &[&str]) {
    list_with(ui, titles);
    ui.until("saved", |ui| ui.pending() == 0);
    ui.keys("g a");
    assert!(ui.shows("Region", "Timeline"), "{:#?}", ui.nodes());
}

/// Days from the left edge of one bar to that of another.
fn days_between(from: gpui::Bounds<gpui::Pixels>, to: gpui::Bounds<gpui::Pixels>) -> f32 {
    (to.origin.x - from.origin.x) / gpui::px(44.)
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_task_due_in_a_week_has_a_bar_from_today_to_that_day(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login"]);
        ui.until("saved", |ui| ui.pending() == 0);
        ui.keys("j d");
        ui.type_text("In a week");
        ui.keys("enter");
        ui.until("saved", |ui| ui.pending() == 0);
        ui.keys("g a");
        let bar = ui.bounds("bar-1").size.width;
        // 44 px a day, both ends counted.
        assert!((bar - gpui::px(8. * 44.)).abs() < gpui::px(1.), "{bar:?}");

        ui.click("timeline-title-1");
        let today = super::planning::long_date(super::planning::today());
        let start = format!("Start date: {today}");
        assert!(ui.shows("Button", &start), "{:#?}", ui.nodes());

        // A task with a due date alone, as older ones have, gets its start with the next one.
        ui.keys("alt-d");
        ui.type_text("No start");
        ui.keys("enter");
        ui.until("one day", |ui| {
            ui.bounds("bar-1").size.width < gpui::px(45.)
        });
        ui.keys("d");
        ui.type_text("1 day later");
        ui.keys("enter");
        ui.until("nine days or more", |ui| {
            ui.bounds("bar-1").size.width > gpui::px(8.5 * 44.)
        });
        ui.keys("ctrl-z ctrl-z");
        ui.until("both undone", |ui| {
            (ui.bounds("bar-1").size.width - bar).abs() < gpui::px(1.)
        });

        ui.keys("escape");

        // One undo takes back both dates.
        ui.keys("ctrl-z");
        ui.until("undone", |ui| {
            ui.shows("ListItem", "WEB-1 Fix login, no dates")
        });
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_timeline_bar_moves_and_stretches_by_keyboard(pool: PgPool) {
    with_owner(pool, |ui| {
        timeline_with(ui, &["Fix login"]);
        assert!(ui.shows("Heading", "No milestone"), "{:#?}", ui.nodes());
        assert!(ui.shows("ListItem", "WEB-1 Fix login, no dates"));
        let was = ui.bounds("bar-1");

        ui.keys("j right");
        ui.until("saved", |ui| ui.pending() == 0);
        assert!(ui.shows("Alert", "Fix login moved, "), "{:#?}", ui.nodes());
        assert!((days_between(was, ui.bounds("bar-1")) - 1.).abs() < 0.1);

        ui.keys("shift-right shift-right");
        ui.until("saved", |ui| ui.pending() == 0);
        assert!(
            ui.shows("Alert", "Fix login now runs "),
            "{:#?}",
            ui.nodes()
        );
        let long = ui.bounds("bar-1");
        assert!(
            (long.size.width - gpui::px(132.)).abs() < gpui::px(1.),
            "{long:?}"
        );

        // Enter opens the bar's menu; Esc closes it and leaves the page open.
        ui.press("enter");
        assert!(
            ui.shows("MenuItem", "Move one week later"),
            "{:#?}",
            ui.nodes()
        );
        assert!(ui.shows("RadioButton", "Teal"));
        ui.keys("escape");
        assert!(!ui.shows("MenuItem", "Move one week later"));
        assert!(ui.shows("Region", "Timeline"));
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_timeline_bar_drags_to_new_days_and_esc_lets_go(pool: PgPool) {
    with_owner(pool, |ui| {
        timeline_with(ui, &["Fix login"]);
        let was = ui.bounds("bar-1");
        let day = gpui::px(44.);
        let at = |x| gpui::point(was.center().x + day * x, was.center().y);

        // Mid-drag a label says the dates and nothing is saved; Esc puts it back.
        ui.hold(at(0.), at(3.));
        assert!(ui.maybe_bounds("timeline-tip").is_some());
        assert!((days_between(was, ui.bounds("bar-1")) - 3.).abs() < 0.1);
        assert_eq!(ui.pending(), 0, "nothing is written mid-drag");
        ui.keys("escape");
        ui.release(at(3.));
        assert_eq!(ui.pending(), 0);
        assert!(ui.maybe_bounds("timeline-tip").is_none());
        assert_eq!(ui.bounds("bar-1").origin, was.origin);

        ui.drag_through(at(0.), &[at(1.)], at(3.));
        ui.until("saved", |ui| ui.pending() == 0);
        assert!(
            ui.shows("Alert", "Fix login now runs "),
            "{:#?}",
            ui.nodes()
        );
        let moved = ui.bounds("bar-1");
        assert!((days_between(was, moved) - 3.).abs() < 0.1);

        // The strip at its end changes only the end.
        ui.hover(moved.center());
        let grip = ui.bounds("grip-end-1").center();
        ui.drag_through(grip, &[], gpui::point(grip.x + day * 2., grip.y));
        ui.until("saved", |ui| ui.pending() == 0);
        let long = ui.bounds("bar-1");
        assert_eq!(long.origin, moved.origin);
        assert!(
            (long.size.width - day * 3.).abs() < gpui::px(1.),
            "{long:?}"
        );

        // A press that moves nothing opens the task.
        ui.click("bar-1");
        assert!(ui.shows("Dialog", "WEB-1"), "{:#?}", ui.nodes());
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_dot_links_two_timeline_bars_and_a_click_on_the_line_changes_it(pool: PgPool) {
    with_owner(pool, |ui| {
        timeline_with(ui, &["Design", "Build"]);
        ui.keys("j right j right");
        ui.until("saved", |ui| ui.pending() == 0);
        let (design, build) = (ui.bounds("bar-1"), ui.bounds("bar-2"));
        ui.hover(design.center());
        let dot = ui.bounds("link-end-1").center();
        let start = gpui::point(build.left() + gpui::px(4.), build.center().y);
        ui.hold(dot, start);
        assert!(
            ui.shows("Label", "Build starts after Design finishes"),
            "{:#?}",
            ui.nodes()
        );
        ui.release(start);
        ui.until("saved", |ui| ui.pending() == 0);
        assert!(
            ui.shows("Alert", "Build now starts after Design finishes. Moved to "),
            "{:#?}",
            ui.nodes()
        );
        let after = ui.bounds("bar-2");
        assert!(after.left() >= design.right() - gpui::px(1.), "{after:?}");

        // The other way round would close a loop: the source's own line is no target.
        ui.hover(after.center());
        let back = ui.bounds("link-end-2").center();
        let first = gpui::point(design.left() + gpui::px(4.), design.center().y);
        ui.hold(back, first);
        assert!(
            ui.shows("Label", "This would make a loop"),
            "{:#?}",
            ui.nodes()
        );
        ui.release(first);
        assert!(
            ui.shows("Alert", "That would make a loop: "),
            "{:#?}",
            ui.nodes()
        );
        assert_eq!(ui.pending(), 0);

        // The line leaves the first bar's end; a click on it opens the link's settings.
        let line = gpui::point(design.right() + gpui::px(6.), design.center().y);
        ui.hover(line);
        ui.cx.simulate_click(line, gpui::Modifiers::default());
        ui.cx.run_until_parked();
        assert!(ui.shows("Dialog", "Link settings"), "{:#?}", ui.nodes());
        assert!(ui.shows("RadioButton", "Starts after it starts"));
        ui.click("gap-more");
        ui.until("saved", |ui| ui.pending() == 0);
        assert!(
            ui.bounds("bar-2").left() > after.left(),
            "the gap moves it on"
        );
        ui.click("link-remove");
        ui.until("saved", |ui| ui.pending() == 0);
        assert!(ui.shows("Alert", "Link removed"), "{:#?}", ui.nodes());
        assert!(!ui.shows("Dialog", "Link settings"));
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_task_sheet_on_the_timeline_links_tasks_and_moves_its_due_date(pool: PgPool) {
    with_owner(pool, |ui| {
        timeline_with(ui, &["Design", "Build"]);
        ui.keys("j right j right");
        ui.until("saved", |ui| ui.pending() == 0);
        ui.click("timeline-title-2");
        assert!(ui.shows("Heading", "Linked tasks"), "{:#?}", ui.nodes());
        ui.click("sheet-add-link");
        ui.click("page-menu-0");
        ui.until("saved", |ui| ui.pending() == 0);
        assert!(
            ui.shows("ListItem", "Design. This task starts after it finishes"),
            "{:#?}",
            ui.nodes()
        );

        // Its due date is the bar's end, and moving it says so.
        ui.keys("d");
        assert!(
            ui.shows("ListBoxOption", "1 week later"),
            "{:#?}",
            ui.nodes()
        );
        ui.type_text("1 week");
        ui.keys("enter");
        ui.until("saved", |ui| ui.pending() == 0);
        assert!(ui.shows("Alert", "Build now runs "), "{:#?}", ui.nodes());

        // Without a start of its own, it starts after the task it waits for.
        let gap = |ui: &mut Ui| days_between(ui.bounds("bar-1"), ui.bounds("bar-2"));
        ui.keys("alt-d");
        ui.type_text("No start");
        ui.keys("enter");
        ui.until("saved", |ui| ui.pending() == 0);
        ui.keys("d");
        ui.type_text("1 week");
        ui.keys("enter");
        ui.until("saved", |ui| ui.pending() == 0);
        assert!(gap(ui) >= 0.9, "{}", gap(ui));

        // A start after its due date moves both, and says so as moving the bar does.
        ui.keys("alt-d");
        ui.type_text("2099-12-31");
        ui.keys("enter");
        ui.until("saved", |ui| ui.pending() == 0);
        assert!(
            ui.shows("Alert", "Build now runs Dec 31"),
            "{:#?}",
            ui.nodes()
        );
        ui.keys("ctrl-z");
        ui.until("saved", |ui| ui.pending() == 0);

        ui.click("sheet-remove-Design");
        ui.until("saved", |ui| ui.pending() == 0);
        assert!(!ui.shows("ListItem", "This task starts after"));
        assert!(ui.shows("Alert", "Link removed"));
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_timeline_zooms_scrolls_and_filters(pool: PgPool) {
    with_owner(pool, |ui| {
        timeline_with(ui, &["Fix login", "Write docs"]);
        let width = |ui: &mut Ui| ui.bounds("bar-1").size.width;
        assert!((width(ui) - gpui::px(44.)).abs() < gpui::px(1.));
        ui.click("zoom-in");
        assert!((width(ui) - gpui::px(60.)).abs() < gpui::px(1.));
        ui.click("zoom-out");
        ui.click("zoom-out");
        assert!((width(ui) - gpui::px(30.)).abs() < gpui::px(1.));
        ui.click("zoom-in");

        // Shift+wheel shows later days; Today comes back.
        let was = ui.bounds("bar-2");
        ui.cx.simulate_event(gpui::ScrollEvent {
            position: was.center(),
            delta: gpui::ScrollDelta::Pixels(gpui::point(gpui::px(0.), gpui::px(-96.))),
            modifiers: gpui::Modifiers::shift(),
            ..Default::default()
        });
        ui.cx.run_until_parked();
        let moved = was.origin.x - ui.bounds("bar-2").origin.x;
        assert!((moved - gpui::px(96.)).abs() < gpui::px(2.), "{moved:?}");
        ui.click("timeline-today");
        assert_eq!(ui.bounds("bar-2").origin, was.origin);

        // The group closes, and the tick marks a task done.
        ui.click("timeline-tick-1");
        ui.until("saved", |ui| ui.pending() == 0);
        assert!(
            ui.shows("Alert", "Fix login marked done"),
            "{:#?}",
            ui.nodes()
        );
        ui.click("timeline-filter");
        ui.click("page-menu-1");
        ui.keys("escape");
        assert!(!ui.shows("ListItem", "Fix login"), "{:#?}", ui.nodes());
        assert!(ui.shows("ListItem", "Write docs"));
        ui.click("timeline-toggle-0");
        assert!(!ui.shows("ListItem", "Write docs"), "{:#?}", ui.nodes());
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn github_shows_pull_requests_commits_and_branches_in_one_place(pool: PgPool) {
    let world = World::start(pool).await;
    let token = world.token(world.owner).await;
    let (server, workspace, owner) = (world.server, world.workspace, world.owner);
    let runtime = tokio::runtime::Handle::current();
    tokio::task::spawn_blocking(move || {
        let ada = &mut Ui::open(server, workspace, owner, &token);
        one_issue(ada);
        ada.click("tree-Website-github");
        ada.click("repo-connect");
        ada.type_text("acme/web");
        ada.click("picker-confirm");
        ada.until("saved", |ui| ui.pending() == 0);
        runtime.block_on(world.seed_git_links());

        // A fresh window loads the links GitHub sent.
        let ui = &mut Ui::open(server, workspace, owner, &token);
        ui.until("the project", |ui| ui.shows("TreeItem", "Website"));
        ui.click("tree-Website-github");
        // Merged work leaves the list; Activity keeps it.
        assert!(ui.shows("Tab", "Pull requests, 1"), "{:#?}", ui.nodes());
        assert!(ui.shows("Tab", "Branches, 1"));
        assert!(
            ui.shows("Group", "Open, 1 pull request, 0 drafts"),
            "{:#?}",
            ui.nodes()
        );
        assert!(ui.shows("Group", "Merged this week, 1, +1 on last week"));
        assert!(ui.shows("Group", "Opened and merged"), "{:#?}", ui.nodes());
        assert!(
            ui.shows("Image", "Commits each day for the last 13 weeks, 1 in all"),
            "{:#?}",
            ui.nodes()
        );
        let pulls = ui.items_in("Pull requests");
        assert_eq!(pulls.len(), 1, "{pulls:?}");
        assert!(
            pulls[0].starts_with("Fix the login form, #7, open, WEB-1"),
            "{pulls:?}"
        );

        ui.click("git-tab-activity");
        assert!(
            !ui.shows("Group", "Opened and merged"),
            "Pull requests only"
        );
        let activity = ui.items_in("Activity");
        assert_eq!(activity.len(), 4, "{activity:?}");
        for event in [
            "#7 Fix the login form, opened, WEB-1",
            "#5 Add sign-in page, merged, WEB-1",
            "a1b2c3d WEB-1 trim the email, pushed, WEB-1",
            "web-1-fix-login, created, WEB-1",
        ] {
            assert!(activity.iter().any(|row| row == event), "{activity:?}");
        }
        ui.click("git-tab-settings");
        assert!(ui.shows("Group", "Automations"));
        assert!(ui.shows("ListItem", "acme/web, 4 links"));

        // J walks the rows; Enter copies a branch's name.
        ui.click("git-tab-branches");
        assert_eq!(ui.items_in("Branches").len(), 1);
        ui.keys("j");
        ui.press("enter");
        let copied = ui.cx.read_from_clipboard().and_then(|item| item.text());
        assert_eq!(copied.as_deref(), Some("web-1-fix-login"));
        assert!(ui.shows("Alert", "Copied web-1-fix-login"));

        // The search, the repository and the group's head narrow the pull requests.
        ui.click("git-tab-pulls");
        ui.click("git-search");
        ui.type_text("#8");
        assert!(ui.shows("Label", "No pull requests"), "{:#?}", ui.nodes());
        ui.keys("ctrl-a backspace");
        ui.type_text("web-1");
        ui.click("git-repo");
        assert!(ui.shows("Menu", "Repository"), "{:#?}", ui.nodes());
        ui.click("page-menu-1");
        assert_eq!(ui.items_in("Pull requests").len(), 1);
        ui.click("git-group-0");
        assert_eq!(ui.items_in("Pull requests").len(), 0, "folded");
        ui.click("git-group-0");

        // A row opens on GitHub; its task's key opens the task.
        ui.click("git-row-7");
        ui.until("the browser", |ui| ui.app.opened_url().is_some());
        assert!(
            ui.app
                .opened_url()
                .unwrap()
                .starts_with("https://github.com/acme/web/")
        );
        ui.click("git-issue-7");
        assert!(ui.shows("Dialog", "WEB-1 Fix login"), "{:#?}", ui.nodes());
    })
    .await
    .unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn github_says_when_each_repo_last_delivered_and_failed(pool: PgPool) {
    let world = World::start(pool.clone()).await;
    let token = world.token(world.owner).await;
    let (server, workspace, owner) = (world.server, world.workspace, world.owner);
    let runtime = tokio::runtime::Handle::current();
    tokio::task::spawn_blocking(move || {
        let ada = &mut Ui::open(server, workspace, owner, &token);
        one_issue(ada);
        ada.click("tree-Website-github");
        ada.click("repo-connect");
        ada.type_text("acme/web");
        ada.click("picker-confirm");
        ada.until("the repo", |ui| {
            ui.shows("ListItem", "acme/web, 0 links, Nothing received yet")
        });
        ada.until("saved", |ui| ui.pending() == 0);

        let failed = "UPDATE github_repos SET last_error = 'the secret does not match', \
                      last_error_at = now() - interval '61 seconds'";
        let delivered = "UPDATE github_repos SET last_delivery_at = now() - interval '3 hours'";
        let error = "Last error: the secret does not match, 1 min ago";
        for (sql, said) in [
            (failed, error.to_owned()),
            (delivered, format!("Last delivery 3 h ago, {error}")),
        ] {
            runtime.block_on(sqlx::query(sql).execute(&pool)).unwrap();
            // A fresh window reads what the server stored.
            let ui = &mut Ui::open(server, workspace, owner, &token);
            ui.until("the project", |ui| ui.shows("TreeItem", "Website"));
            ui.click("tree-Website-github");
            ui.click("git-tab-settings");
            let row = format!("acme/web, 0 links, {said}");
            assert!(ui.shows("ListItem", &row), "{:#?}", ui.nodes());
        }
    })
    .await
    .unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn github_connects_and_disconnects_a_repo_by_mouse(pool: PgPool) {
    with_owner(pool, |ui| {
        one_issue(ui);
        ui.click("tree-Website-github");
        assert!(ui.shows("Region", "GitHub"), "{:#?}", ui.nodes());
        ui.click("repo-connect");
        assert!(
            ui.shows("ListBox", "Connect a GitHub repo"),
            "{:#?}",
            ui.nodes()
        );
        ui.type_text("acme/web");
        ui.click("picker-confirm");
        ui.until("the repo", |ui| ui.shows("ListItem", "acme/web, 0 links"));
        ui.until("saved", |ui| ui.pending() == 0);
        ui.click("repo-disconnect");
        ui.confirm();
        ui.until("gone", |ui| !ui.shows("ListItem", "acme/web"));
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn time_and_budget_works_by_mouse(pool: PgPool) {
    with_owner(pool, |ui| {
        one_issue(ui);
        ui.until("saved", |ui| ui.pending() == 0);
        // One of the project's pages in the sidebar, marked while it is open.
        ui.click("tree-Website-budget");
        assert!(ui.shows("Region", "Time and budget"), "{:#?}", ui.nodes());
        for button in [
            "Export",
            "Edit budget",
            "Edit billing",
            "Add expense",
            "Manage rates",
        ] {
            assert!(ui.shows("Button", button), "{button}: {:#?}", ui.nodes());
        }
        ui.click("budget-edit");
        ui.type_text("40");
        ui.click("form-save");
        assert!(
            ui.shows("Alert", "Budget of Website saved."),
            "{:#?}",
            ui.nodes()
        );
        // An untouched form closes with a press beside it.
        ui.click("budget-expense-add");
        assert!(ui.shows("Dialog", "Add an expense"), "{:#?}", ui.nodes());
        ui.click("workspace-switcher");
        assert!(!ui.shows("Dialog", "Add an expense"), "{:#?}", ui.nodes());
        ui.until("saved", |ui| ui.pending() == 0);
        ui.click("budget-rates-manage");
        assert!(
            ui.shows("Heading", "Rates and budgets"),
            "{:#?}",
            ui.nodes()
        );
    })
    .await;
}

#[test]
fn the_sheet_says_how_far_off_a_due_date_is() {
    use super::planning::due_note;
    let today = domain::Day::from_ymd(2026, 12, 21).unwrap();
    let note = |days: i32, closed: bool| due_note((today.plus(days), None), (today, 600), closed);
    assert_eq!(note(0, false), ("Due today".to_owned(), false));
    assert_eq!(note(1, false), ("In 1 day".to_owned(), false));
    assert_eq!(note(4, false), ("In 4 days".to_owned(), false));
    assert_eq!(note(-1, false), ("Overdue by 1 day".to_owned(), true));
    assert_eq!(note(-6, false), ("Overdue by 6 days".to_owned(), true));
    assert_eq!(
        note(-6, true),
        ("Completed".to_owned(), false),
        "closed is never late"
    );
    let at = |minute, closed| due_note((today, Some(minute)), (today, 600), closed);
    assert_eq!(at(600, false), ("Due today".to_owned(), false));
    assert_eq!(at(599, false), ("Overdue".to_owned(), true));
    assert_eq!(at(599, true), ("Completed".to_owned(), false));
}

/// The due day and time of the first task.
fn due_of(ui: &mut Ui) -> (Option<domain::Day>, Option<u16>) {
    ui.root
        .read_with(&ui.app, |root, _| {
            let model = root.engine().model();
            let row = model.issues().find(|issue| issue.number == 1).unwrap();
            (row.due, row.due_minute)
        })
        .unwrap()
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_due_date_and_time_are_picked_from_a_calendar(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login"]);
        let today = super::planning::today();
        ui.keys("j d");
        ui.frame();
        let (year, month, _) = today.ymd();
        let last = (28..=31)
            .rev()
            .find_map(|date| domain::Day::from_ymd(year, month, date))
            .unwrap();
        assert!(ui.shows("Button", "Month before"), "{:#?}", ui.nodes());
        ui.click(&format!("day-{last}"));
        assert!(ui.shows("ListBox", "Due date"), "it waits for a time");
        ui.until("saved", |ui| ui.pending() == 0);
        assert_eq!(due_of(ui), (Some(last), None));

        ui.click("time-1020");
        ui.until("saved", |ui| ui.pending() == 0);
        assert_eq!(due_of(ui), (Some(last), Some(1020)));

        // Text that is no time says so and changes nothing; the right one is taken by Enter.
        ui.click("time-field");
        ui.keys("ctrl-a");
        ui.type_text("noonish");
        ui.keys("enter");
        assert!(ui.shows("Alert", "Type a time"), "{:#?}", ui.nodes());
        assert_eq!(due_of(ui).1, Some(1020));
        ui.keys("ctrl-a");
        ui.type_text("17:30");
        assert!(!ui.shows("Alert", "Type a time"));
        ui.keys("enter");
        ui.until("saved", |ui| ui.pending() == 0);
        assert_eq!(due_of(ui), (Some(last), Some(1050)));

        ui.click("time-clear");
        ui.until("saved", |ui| ui.pending() == 0);
        assert_eq!(due_of(ui), (Some(last), None));
        ui.click("picker-confirm");
        assert!(!ui.shows("ListBox", "Due date"));
        ui.keys("ctrl-z");
        ui.until("the undo to save", |ui| ui.pending() == 0);
        assert_eq!(due_of(ui), (Some(last), Some(1050)), "Undo brings it back");
    })
    .await;
}

/// A time for several tasks leaves the dates they have.
#[sqlx::test(migrations = "../../migrations")]
async fn a_time_for_several_tasks_keeps_their_dates(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login", "Write docs"]);
        let far = super::planning::today().plus(30);
        let dues = |ui: &mut Ui| {
            let read = |root: &super::Workspace, _: &gpui_kit::App| {
                let model = root.engine().model();
                let mut all: Vec<_> = model.issues().cloned().collect();
                all.sort_by_key(|issue| issue.number);
                all
            };
            ui.root.read_with(&ui.app, read).unwrap()
        };
        let dated = dues(ui)[1].id;
        ui.root
            .update(&mut ui.cx, |this, _, cx| {
                let patch = protocol::IssuePatch {
                    due: Some(protocol::Set::To(far)),
                    ..Default::default()
                };
                this.edit(vec![protocol::Op::UpdateIssue { id: dated, patch }], cx);
            })
            .unwrap();
        ui.keys("j x j x d");
        ui.frame();
        ui.click("time-1020");
        ui.until("saved", |ui| ui.pending() == 0);
        let after = dues(ui);
        assert_eq!((after[1].due, after[1].due_minute), (Some(far), Some(1020)));
        assert!(after[0].due.is_some_and(|due| due < far));
        ui.click("picker-confirm");
        assert_eq!(
            dues(ui)[1].due_minute,
            Some(1020),
            "Done writes nothing more"
        );
        ui.keys("ctrl-z");
        ui.until("the undo to save", |ui| ui.pending() == 0);
        let undone = dues(ui);
        assert_eq!((undone[0].due, undone[0].due_minute), (None, None));
        assert_eq!((undone[1].due, undone[1].due_minute), (Some(far), None));
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_calendar_is_walked_with_the_keys(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login"]);
        let today = super::planning::today();
        ui.keys("j d");
        // From the text field over the month's two buttons.
        for _ in 0..4 {
            if ui.focused().contains(". ") {
                break;
            }
            ui.keys("tab");
        }
        for _ in 0..12 {
            ui.keys("tab");
            assert_ne!(ui.focused(), "Notifications", "Tab stays in the picker");
        }
        while !ui.focused().contains(". ") {
            ui.keys("tab");
        }
        ui.keys("right down enter");
        ui.until("saved", |ui| ui.pending() == 0);
        assert_eq!(due_of(ui).0, Some(today.plus(8)), "{:#?}", ui.nodes());
        ui.keys("pagedown space");
        ui.until("saved", |ui| ui.pending() == 0);
        let expected = super::picker::month::months_on(today.plus(8), 1);
        assert_eq!(due_of(ui).0, Some(expected));
        ui.keys("escape");
        assert!(!ui.shows("ListBox", "Due date"));
    })
    .await;
}

#[test]
fn a_month_on_is_the_same_date_or_the_last_there_is() {
    use super::picker::month::months_on;
    let day = |y, m, d| domain::Day::from_ymd(y, m, d).unwrap();
    assert_eq!(months_on(day(2027, 1, 31), 1), day(2027, 2, 28));
    assert_eq!(months_on(day(2027, 12, 15), 1), day(2028, 1, 15));
    assert_eq!(months_on(day(2027, 1, 15), -1), day(2026, 12, 15));
}

#[test]
fn the_sheet_names_a_sprint_by_its_days() {
    use super::planning::sprint_text;
    let day = |m, d| domain::Day::from_ymd(2026, m, d).unwrap();
    let mut cycle = protocol::CycleRow {
        id: domain::CycleId::from_uuid(uuid::Uuid::nil()),
        project: domain::ProjectId::from_uuid(uuid::Uuid::nil()),
        number: 14,
        starts: day(12, 7),
        ends: day(12, 20),
        archived: false,
        name: String::new(),
        goal: String::new(),
        completed: None,
    };
    assert_eq!(sprint_text(&cycle), "Sprint 14 · Dec 7 – 20");
    cycle.number = 15;
    cycle.starts = day(12, 21);
    cycle.ends = domain::Day::from_ymd(2027, 1, 3).unwrap();
    assert_eq!(sprint_text(&cycle), "Sprint 15 · Dec 21 – Jan 3");
    cycle.name = "Sign-in week".to_owned();
    assert_eq!(sprint_text(&cycle), "Sign-in week · Dec 21 – Jan 3");
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_sheet_adds_ticks_and_counts_subtasks(pool: PgPool) {
    with_owner(pool, |ui| {
        one_issue(ui);
        ui.press("enter");
        assert!(ui.shows("List", "Subtasks"), "{:#?}", ui.nodes());
        assert!(
            ui.shows("Label", "0 of 0 subtasks done"),
            "{:#?}",
            ui.nodes()
        );
        for title in ["Agree on scope", "Build it"] {
            ui.click("subtask-new");
            ui.type_text(title);
            ui.keys("enter");
        }
        ui.until("both subtasks", |ui| {
            ui.shows("Label", "0 of 2 subtasks done")
        });
        ui.until("the numbers", |ui| {
            ui.shows("CheckBox", "WEB-2 Agree on scope")
        });
        ui.until("saved", |ui| ui.pending() == 0);
        // Sub-issues live in their parent (UX-06 D12): the list keeps one row.
        assert!(!ui.shows("ListItem", "WEB-2"), "{:#?}", ui.nodes());

        ui.click("tick-WEB-2 Agree on scope");
        ui.until("the tick", |ui| {
            toggled(ui, "CheckBox", "WEB-2 Agree on scope").as_deref() == Some("True")
        });
        assert!(
            ui.shows("Label", "1 of 2 subtasks done"),
            "{:#?}",
            ui.nodes()
        );
        assert!(ui.shows("ProgressIndicator", "Progress, 50%"));
        ui.click("tick-WEB-2 Agree on scope");
        ui.until("reopened", |ui| ui.shows("Label", "0 of 2 subtasks done"));
        ui.until("saved", |ui| ui.pending() == 0);
    })
    .await;
}

/// Scrolls the open details sheet to its foot, where Time and the conversation are.
fn scroll_sheet(ui: &mut Ui) {
    scroll_down(ui, "sheet-title", 2000.);
}

/// The wheel turned `by` pixels over the element tagged `selector`.
pub(super) fn scroll_down(ui: &mut Ui, selector: &str, by: f32) {
    let position = ui.bounds(selector).center();
    ui.cx.simulate_event(gpui::ScrollEvent {
        position,
        delta: gpui::ScrollDelta::Pixels(gpui::point(gpui::px(0.), gpui::px(-by))),
        ..Default::default()
    });
    ui.cx.run_until_parked();
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_sheet_logs_typed_time_and_copies_a_branch(pool: PgPool) {
    with_owner(pool, |ui| {
        one_issue(ui);
        ui.press("enter");
        // No link yet: the dashed note and its button (`Main.dc.html:257`).
        assert!(ui.shows("List", "Development"), "{:#?}", ui.nodes());
        assert!(ui.shows("Button", "Copy branch name"), "{:#?}", ui.nodes());
        scroll_sheet(ui);
        ui.click("copy-branch");
        let copied = ui.cx.read_from_clipboard().and_then(|item| item.text());
        assert!(copied.is_some_and(|text| text.starts_with("web-1")));

        assert!(
            ui.shows("Label", "0h 00m logged on this task"),
            "{:#?}",
            ui.nodes()
        );
        scroll_sheet(ui);
        ui.click("time-field");
        ui.type_text("soon");
        ui.keys("enter");
        assert!(
            ui.shows("Alert", "Use a time like 1:30, 1.5h or 45m."),
            "{:#?}",
            ui.nodes()
        );
        ui.keys("ctrl-a backspace");
        ui.type_text("1:30");
        scroll_sheet(ui);
        ui.click("time-log");
        ui.until("the entry", |ui| {
            ui.shows("Label", "1h 30m logged on this task")
        });
        // With nothing typed, Log opens the picker, as Shift+T does.
        scroll_sheet(ui);
        ui.click("time-log");
        assert!(
            ui.shows("ListBox", "Log time on WEB-1"),
            "{:#?}",
            ui.nodes()
        );
        ui.keys("escape");
        ui.until("saved", |ui| ui.pending() == 0);
    })
    .await;
}

#[test]
fn a_conversation_names_its_days_and_says_times_as_people_do() {
    let today = domain::Day::from_ymd(2026, 12, 22).unwrap();
    assert_eq!(super::planning::day_heading(today, today), "Today");
    assert_eq!(
        super::planning::day_heading(today.plus(-1), today),
        "Yesterday"
    );
    let ninth = domain::Day::from_ymd(2026, 12, 9).unwrap();
    assert_eq!(
        super::planning::day_heading(ninth, today),
        "Wednesday, Dec 9"
    );
    // `Inbox.dc.html:184`: "4:10 pm", no leading zero, lowercase.
    let clock = super::planning::clock_at(1_795_856_400_000);
    assert!(
        (clock.ends_with(" am") || clock.ends_with(" pm")) && !clock.starts_with('0'),
        "{clock}"
    );
}

/// M shows the field it puts the cursor in, also once a long thread has loaded over it.
#[sqlx::test(migrations = "../../migrations")]
async fn m_brings_the_comment_box_into_view(pool: PgPool) {
    with_owner(pool, |ui| {
        one_issue(ui);
        let in_view = |ui: &mut Ui| {
            ui.frame();
            ui.frame();
            let height = ui.cx.update(|window, _| window.viewport_size().height);
            let send = ui.bounds("comment-send");
            send.bottom() <= height && send.top() > gpui::px(0.)
        };
        let size = ui.cx.update(|window, _| window.viewport_size());
        ui.cx
            .simulate_resize(gpui::size(size.width, gpui::px(700.)));
        ui.keys("m");
        assert!(in_view(ui), "{:?}", ui.bounds("comment-send"));
        for n in 0..12 {
            ui.type_text(&format!("Note {n}"));
            ui.keys("ctrl-enter");
        }
        ui.until("saved", |ui| ui.pending() == 0);
        assert!(in_view(ui), "after sending");
        ui.keys("escape escape");
        ui.keys("m");
        ui.until("the thread", |ui| ui.shows("ListItem", ": Note 11"));
        assert!(in_view(ui), "{:?}", ui.bounds("comment-send"));

        // E brings the box into view and Esc goes back to the comment. The oldest is off screen.
        while !ui.focused().contains(": Note 0") {
            ui.keys("shift-tab");
        }
        let title = ui.bounds("sheet-title");
        ui.cx.simulate_event(gpui::ScrollEvent {
            position: title.center(),
            delta: gpui::ScrollDelta::Pixels(gpui::point(gpui::px(0.), gpui::px(4000.))),
            ..Default::default()
        });
        ui.frame();
        let top = ui.bounds("sheet-title");
        ui.keys("e");
        assert!(in_view(ui), "editing");
        ui.keys("escape");
        ui.frame();
        assert_eq!(ui.bounds("sheet-title"), top, "back where it was");
        assert!(ui.focused().contains(": Note 0"), "{}", ui.focused());
    })
    .await;
}

/// A handle written out wins over a colleague whose name matches it, a sent message leaves
/// nothing behind, and a row is always chosen.
#[sqlx::test(migrations = "../../migrations")]
async fn enter_writes_the_person_whose_handle_was_typed(pool: PgPool) {
    let world = World::start(pool).await;
    let mut team = Vec::new();
    for (email, name) in [
        ("alex@example.com", "Alex Samson"),
        ("sam@example.com", "Sam Young"),
        ("sara@example.com", "Sara Lee"),
    ] {
        let user = world.member("member").await;
        sqlx::query("UPDATE users SET email = $2, name = $3 WHERE id = $1")
            .bind(user.as_uuid())
            .bind(email)
            .bind(name)
            .execute(&world.pool)
            .await
            .unwrap();
        team.push(user);
    }
    let token = world.token(world.owner).await;
    let (server, workspace, owner) = (world.server, world.workspace, world.owner);
    tokio::task::spawn_blocking(move || {
        let ui = &mut Ui::open(server, workspace, owner, &token);
        one_issue(ui);
        give_project(ui, &team);
        ui.keys("m");
        let menu = |ui: &mut Ui| {
            ui.frame();
            ui.shows("Menu", "Mention someone")
        };
        let comment = |ui: &mut Ui, text: &str| {
            let text = format!(": {text}");
            ui.nodes()
                .iter()
                .any(|(role, name)| role == "ListItem" && name.contains(&text))
        };
        ui.type_text("hi @sam");
        assert!(menu(ui));
        // The field keeps the focus, so a screen reader hears the choice from its name.
        assert_eq!(ui.focused(), "Comment, Sam Young, @sam, 1 of 2");
        ui.keys("down");
        assert_eq!(ui.focused(), "Comment, Alex Samson, @alex, 2 of 2");
        ui.keys("up");
        assert!(ui.shows("MenuItem", "Alex Samson"));
        ui.keys("enter");
        assert_eq!(ui.focused(), "Comment");
        ui.type_text("ok");
        ui.keys("ctrl-enter");
        ui.until("the comment", |ui| comment(ui, "hi @sam ok"));

        // Before a mark, no space.
        ui.type_text("Thanks .");
        ui.keys("left");
        ui.type_text("@sam");
        ui.keys("enter");
        assert!(!menu(ui), "the pick closes the list");
        ui.keys("ctrl-enter");
        ui.until("the comment", |ui| comment(ui, "Thanks @sam."));

        // Esc shuts the list for that `@` only, not for the next message's.
        ui.type_text("@sa");
        assert!(menu(ui));
        ui.keys("escape ctrl-enter");
        ui.until("the comment", |ui| comment(ui, "@sa"));
        ui.type_text("@");
        assert!(menu(ui));

        // The last of the long list, then a shorter one.
        ui.type_text("sar");
        ui.keys("left left left");
        assert!(menu(ui));
        ui.keys("down down right right right");
        assert!(menu(ui));
        ui.keys("enter ctrl-enter");
        ui.until("the comment", |ui| comment(ui, "@sara"));

        // Another page takes the list away with the field.
        ui.type_text("@");
        assert!(menu(ui));
        ui.keys("ctrl-shift-m");
        assert!(!menu(ui), "{:#?}", ui.nodes());
    })
    .await
    .unwrap();
}

/// `@` offers who may see the task, at the cursor; picking one writes their handle.
#[sqlx::test(migrations = "../../migrations")]
async fn an_at_sign_offers_the_people_to_mention(pool: PgPool) {
    let world = World::start(pool).await;
    let (bob, eve) = (world.member("member").await, world.member("guest").await);
    let mut team = vec![bob];
    for _ in 0..3 {
        team.push(world.member("member").await);
    }
    let (owners, bobs) = (world.token(world.owner).await, world.token(bob).await);
    let (server, workspace, owner) = (world.server, world.workspace, world.owner);
    tokio::task::spawn_blocking(move || {
        let ada = &mut Ui::open(server, workspace, owner, &owners);
        one_issue(ada);
        ada.press("enter");
        ada.until("saved", |ui| ui.pending() == 0);
        give_project(ada, &team);
        let menu = |ui: &mut Ui| {
            ui.frame();
            ui.shows("Menu", "Mention someone")
        };
        let said = |ui: &mut Ui, text: &str| ui.nodes().iter().any(|(_, name)| name == text);
        let person = format!("member {bob}");
        ada.keys("m");
        ada.type_text("Over to @");
        ada.until("Bob", |ui| ui.shows("MenuItem", &person));
        assert!(menu(ada));
        press_corner(ada);
        assert!(!menu(ada), "a press outside closes the list");
        ada.keys("backspace");
        ada.type_text("@");
        ada.until("Bob", |ui| ui.shows("MenuItem", &person));
        let size = ada.cx.update(|window, _| window.viewport_size());
        ada.cx
            .simulate_resize(gpui::size(size.width, gpui::px(2000.)));
        ada.frame();
        ada.frame();
        let (send, under) = (ada.bounds("comment-send"), ada.bounds("mention-menu"));
        assert!(
            under.top() < send.bottom() && under.top() > send.top() - gpui::px(50.),
            "{under:?} {send:?}"
        );
        // It follows its `@` when the sheet scrolls.
        ada.cx.simulate_resize(size);
        ada.frame();
        ada.frame();
        let before = ada.bounds("comment-send");
        scroll_sheet(ada);
        ada.frame();
        ada.frame();
        let (send, list) = (ada.bounds("comment-send"), ada.bounds("mention-menu"));
        assert_ne!(send, before, "the sheet scrolled");
        // Two lines of the field, 4 px under them and the list's own 6 px gap.
        let gap = send.top() - list.bottom();
        assert!((gap - gpui::px(50.)).abs() < gpui::px(1.), "{gap:?}");
        assert!(
            !ada.shows("MenuItem", &format!("guest {eve}")),
            "a guest outside the project cannot see the task"
        );
        assert!(
            !ada.nodes()
                .iter()
                .any(|(role, name)| role == "MenuItem" && name.contains("Ada")),
            "nobody mentions themselves"
        );

        // Nobody is called this; the name, as well as the handle, finds Bob.
        ada.type_text("zzz");
        assert!(!menu(ada));
        ada.keys("backspace backspace backspace");
        ada.type_text("mem");
        assert!(menu(ada));

        // Esc closes the list and nothing else, until another `@`.
        ada.keys("escape");
        assert!(!menu(ada));
        assert!(ada.focused().starts_with("Comment"), "{}", ada.focused());
        ada.type_text("b");
        assert!(!menu(ada));
        ada.type_text(" @");
        assert!(menu(ada));
        ada.keys("down up enter");
        assert!(!menu(ada));
        ada.type_text("please");
        ada.keys("ctrl-enter");
        ada.until("the comment", |ui| {
            ui.shows("ListItem", &format!(": Over to @memb @{bob} please"))
        });
        ada.until("saved", |ui| ui.pending() == 0);

        // The Inbox: its button opens the list too, and Enter picks before it sends.
        let bob = &mut Ui::open(server, workspace, bob, &bobs);
        bob.until("the mention", |ui| {
            ui.shows("Button", "Notifications, 1 unread, G then I")
        });
        bob.keys("g i");
        bob.until("the task", |ui| ui.maybe_bounds("inbox-mention").is_some());
        bob.click("inbox-mention");
        assert!(menu(bob), "{:#?}", bob.nodes());
        // At the cursor: just under its line, or just over it where there is no room.
        let size = bob.cx.update(|window, _| window.viewport_size());
        let mut place = |height: gpui::Pixels| {
            bob.cx.simulate_resize(gpui::size(size.width, height));
            bob.frame();
            bob.frame();
            (bob.bounds("inbox-composer"), bob.bounds("mention-menu"))
        };
        let (field, over) = place(size.height);
        let line = field.center().y;
        assert!(
            over.left() >= field.left() && over.left() < field.left() + gpui::px(40.),
            "{over:?} {field:?}"
        );
        assert!(
            over.bottom() < line && over.bottom() > line - gpui::px(24.),
            "{over:?} {field:?}"
        );
        let first = bob.focused();
        assert_eq!(first, "Message, ada, @ada, 1 of 4");
        // Fewer people, the same side.
        bob.type_text("ad");
        bob.frame();
        assert!(bob.bounds("mention-menu").bottom() < line);
        assert!(bob.bounds("mention-menu").size.height < over.size.height);
        bob.keys("enter");
        assert!(!menu(bob));
        assert_eq!(bob.focused(), "Message");
        bob.type_text("done");
        bob.keys("enter");
        bob.until("the answer", |ui| said(ui, "@ada done"));

        // The cursor away from the `@` closes the list, so Enter sends.
        bob.type_text("ok @");
        assert!(menu(bob));
        bob.keys("home");
        assert!(!menu(bob));
        bob.keys("end");
        assert!(menu(bob));
        bob.keys("home enter");
        bob.until("the note", |ui| said(ui, "ok @"));

        // A click picks as well, and the field keeps the cursor. A whole handle needs no list.
        bob.click("inbox-mention");
        bob.frame();
        bob.click("mention-0");
        assert!(!menu(bob));
        assert_eq!(bob.focused(), "Message");
        bob.type_text("and @ada");
        assert!(!menu(bob));
        bob.keys("enter");
        bob.until("the second answer", |ui| said(ui, "@ada and @ada"));
    })
    .await
    .unwrap();
}

#[test]
fn mention_and_code_join_the_message_after_one_space() {
    use super::conversation::appended;
    assert_eq!(appended("", "@"), "@");
    assert_eq!(appended("   ", "@"), "@");
    assert_eq!(appended("hi  ", "@"), "hi @");
    assert_eq!(appended("see", "`code`"), "see `code`");
}

#[test]
fn a_draft_stays_with_its_task() {
    use super::inbox::swap_draft;
    let (a, b) = (
        domain::IssueId::from_uuid(uuid::Uuid::now_v7()),
        domain::IssueId::from_uuid(uuid::Uuid::now_v7()),
    );
    let mut drafts = std::collections::HashMap::new();
    assert_eq!(swap_draft(&mut drafts, None, String::new(), a), "");
    assert_eq!(swap_draft(&mut drafts, Some(a), "for a".into(), b), "");
    assert_eq!(swap_draft(&mut drafts, Some(b), "  ".into(), a), "for a");
    assert_eq!(swap_draft(&mut drafts, Some(a), String::new(), b), "");
    assert!(drafts.is_empty());
}

#[test]
fn the_burndown_axes_tick_as_the_design_does() {
    use super::sprints::burndown::{x_ticks, x_ticks_around, y_ticks};
    assert_eq!(y_ticks(34), [36, 24, 12, 0], "the design's points");
    assert_eq!(y_ticks(10), [12, 8, 4, 0], "the design's tasks");
    assert_eq!(y_ticks(5), [6, 4, 2, 0]);
    assert_eq!(y_ticks(1), [3, 2, 1, 0]);
    assert_eq!(y_ticks(0), [3, 2, 1, 0]);
    assert_eq!(x_ticks(13), [0, 4, 7, 10, 13], "Sprints.dc.html:154");
    assert_eq!(x_ticks(0), [0]);
    assert_eq!(x_ticks(6), [0, 3, 6]);
    assert_eq!(x_ticks_around(13, 4), [0, 4, 7, 10, 13], "today among them");
    assert_eq!(
        x_ticks_around(13, 9),
        [0, 4, 7, 9, 13],
        "Dec 17 would touch it"
    );
    assert_eq!(x_ticks_around(13, 13), [0, 4, 7, 10, 13]);
    assert_eq!(x_ticks_around(13, 20), [0, 4, 7, 10, 13], "after it ended");
}

#[test]
fn reports_shows_whole_hours_to_the_nearest() {
    // `Reports.dc.html:202`: `1,046 h`.
    assert_eq!(super::reports::hours(0), "0 h");
    assert_eq!(super::reports::hours(29), "0 h");
    assert_eq!(super::reports::hours(30), "1 h");
    assert_eq!(super::reports::hours(1046 * 60), "1,046 h");
    assert_eq!(super::reports::hours(-5), "0 h");
}

#[test]
fn the_strip_says_what_keeps_changes_from_syncing() {
    use client::{Connection, Status, Trouble};
    let text = |connection, trouble, unsaved, waiting| {
        let status = Status {
            connection,
            trouble,
            unsaved,
            current: true,
            version: 0,
        };
        super::sync_trouble(status, waiting, "https://loomis.example").unwrap_or_default()
    };
    let offline = |trouble, waiting| text(Connection::Offline, Some(trouble), false, waiting);
    assert_eq!(text(Connection::Online, None, false, 3), "");
    assert_eq!(text(Connection::Connecting, None, false, 0), "");
    assert_eq!(
        offline(Trouble::Unreachable, 3),
        "Offline. 3 changes waiting to sync. No answer from https://loomis.example."
    );
    assert!(offline(Trouble::TooOld, 0).contains("Update it"));
    assert!(offline(Trouble::Removed, 1).ends_with("1 change waiting to sync."));
    let full = text(Connection::Online, None, true, 0);
    assert!(full.contains("cannot save") && !full.contains("your changes"));
    assert!(text(Connection::Online, None, true, 2).contains("Keep Loomis open"));
    let both = text(Connection::Offline, Some(Trouble::Removed), true, 1);
    assert!(both.contains("no longer have access") && both.contains("cannot save"));
}

#[test]
fn refused_changes_are_counted_and_named() {
    use protocol::{Op, RejectCode};
    let refused = |name: &str, code| client::Rejection {
        mutation: uuid::Uuid::now_v7(),
        code,
        op: Op::CreateProject {
            id: domain::ProjectId::from_uuid(uuid::Uuid::now_v7()),
            key: "WEB".into(),
            name: name.into(),
            color: "#5E6AD2".into(),
            visibility: domain::Visibility::Public,
            states: Vec::new(),
        },
    };
    let says = |refused: &[client::Rejection]| {
        super::refusals(refused, |op| match op {
            Op::CreateProject { name, .. } => Some(name.clone()),
            _ => None,
        })
    };
    assert_eq!(says(&[]), None);
    let one = says(&[refused("Web", RejectCode::Forbidden)]).unwrap();
    assert!(one.starts_with("Web: You're not allowed"), "{one}");
    let sprint = client::Rejection {
        op: Op::CompleteCycle {
            id: domain::CycleId::from_uuid(uuid::Uuid::now_v7()),
            to: None,
            undo: None,
        },
        ..refused("", RejectCode::Conflict)
    };
    let taken = says(&[sprint]).unwrap();
    assert!(taken.starts_with("The sprint changed meanwhile"), "{taken}");
    let several = [
        refused("Web", RejectCode::Forbidden),
        refused("App", RejectCode::Invalid),
        refused("App", RejectCode::Invalid),
    ];
    assert_eq!(
        says(&several).unwrap(),
        "The server refused 3 changes, such as Web, App. They were undone."
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_long_picker_keeps_the_highlight_in_view(pool: PgPool) {
    let world = World::start(pool).await;
    let mut team = Vec::new();
    for _ in 0..16 {
        team.push(world.member("member").await);
    }
    let token = world.token(world.owner).await;
    let (server, workspace, owner) = (world.server, world.workspace, world.owner);
    tokio::task::spawn_blocking(move || {
        let ui = &mut Ui::open(server, workspace, owner, &token);
        one_issue(ui);
        give_project(ui, &team);
        ui.press("enter");
        ui.keys("a");
        let last = "option-17";
        let seen = |ui: &mut Ui| {
            let list = ui.bounds("options");
            let row = ui.bounds(last);
            row.top() >= list.top() && row.bottom() <= list.bottom()
        };
        assert!(!seen(ui), "the list is longer than its box");
        ui.keys(&["down"; 17].join(" "));
        assert!(seen(ui), "the arrows bring it along");
        ui.keys("enter");
        ui.keys("a");
        assert!(seen(ui), "opens at the current choice");
    })
    .await
    .unwrap();
}

/// What the running timer costs each second: one redraw of the open page.
#[sqlx::test(migrations = "../../migrations")]
#[cfg_attr(debug_assertions, ignore = "frame budgets are for release builds")]
async fn every_page_redraws_within_a_frame(pool: PgPool) {
    use super::{Context, Window, Workspace};
    type Open = fn(&mut Workspace, &mut Window, &mut Context<Workspace>);
    let pages: [(&str, Open); 13] = [
        ("list", |_, _, _| {}),
        ("home", |w, window, cx| {
            w.open_mine(super::mine::Kind::Home, window, cx);
        }),
        ("my tasks", |w, window, cx| {
            w.open_mine(super::mine::Kind::MyIssues, window, cx);
        }),
        ("inbox", Workspace::open_inbox),
        ("timesheet", Workspace::open_timesheet),
        ("reports", Workspace::open_reports),
        ("insights", Workspace::open_insights),
        ("timeline", Workspace::open_timeline),
        ("docs", Workspace::open_docs),
        ("github", Workspace::open_github),
        ("sprints", Workspace::open_sprints),
        ("backlog", Workspace::open_backlog),
        ("budget", Workspace::open_budget),
    ];
    with_owner(pool, move |ui| {
        new_project(ui, "Website");
        ui.until("the project to be stored", |ui| {
            ui.shows("Button", "New task") && ui.pending() == 0
        });
        ui.until("saved", |ui| ui.pending() == 0);
        ui.bulk_issues("Website", 2_000);
        ui.until("all sent", |ui| ui.pending() == 0);
        let root = ui.root;
        let mut slow = Vec::new();
        for (name, open) in pages {
            root.update(&mut ui.app, open).unwrap();
            ui.cx.run_until_parked();
            let mut took: Vec<_> = (0..40)
                .map(|_| {
                    let started = Instant::now();
                    root.update(&mut ui.app, |_, _, cx| cx.notify()).unwrap();
                    ui.cx.run_until_parked();
                    started.elapsed()
                })
                .collect();
            took.sort();
            let (median, worst) = (took[20], took[38]);
            println!("REDRAW {name}: median {median:?}, p95 {worst:?}");
            if worst > Duration::from_micros(16_700) {
                slow.push((name, worst));
            }
        }
        assert!(slow.is_empty(), "{slow:?}");
    })
    .await;
}

/// My tasks with 2,000 tasks of mine, as a list and as a board.
#[sqlx::test(migrations = "../../migrations")]
#[cfg_attr(debug_assertions, ignore = "frame budgets are for release builds")]
async fn my_tasks_of_2000_stays_within_a_frame(pool: PgPool) {
    with_owner(pool, |ui| {
        new_project(ui, "Website");
        ui.until("the project to be stored", |ui| {
            ui.shows("Button", "New task") && ui.pending() == 0
        });
        ui.bulk_issues("Website", 2_000);
        ui.until("all sent", |ui| ui.pending() == 0);
        let (me, ids) = ui
            .root
            .read_with(&ui.app, |root, _| {
                let engine = root.engine();
                let model = engine.model();
                let ids: Vec<_> = model.issues().map(|issue| issue.id).collect();
                (model.me(), ids)
            })
            .unwrap();
        // The outbox holds only so many.
        for ids in ids.chunks(200) {
            ui.root
                .read_with(&ui.app, |root, _| {
                    for &id in ids {
                        let patch = protocol::IssuePatch {
                            assignee: Some(protocol::Assignee::User(me)),
                            ..protocol::IssuePatch::default()
                        };
                        let op = protocol::Op::UpdateIssue { id, patch };
                        root.engine().mutate(op).unwrap();
                    }
                })
                .unwrap();
            ui.until("all sent", |ui| ui.pending() == 0);
        }
        ui.keys("g m");
        assert!(ui.shows("Heading", "No date, "), "{:#?}", ui.nodes());
        let mut slow = Vec::new();
        for (name, first, steps) in [
            ("list", "j", ["j", "j", "k", "j"]),
            ("board", "ctrl-b", ["j", "right", "left", "j"]),
        ] {
            ui.keys(first);
            ui.keys("j");
            let mut took = Vec::new();
            for round in 0..200 {
                let started = Instant::now();
                ui.keys(steps[round % 4]);
                took.push(started.elapsed());
            }
            took.sort();
            let (median, worst) = (took[100], took[198]);
            println!("MY TASKS {name}: median {median:?}, p99 {worst:?}");
            if worst > Duration::from_micros(16_700) {
                slow.push((name, worst));
            }
        }
        let started = Instant::now();
        ui.keys("ctrl-right");
        println!("MY TASKS move a card: {:?}", started.elapsed());
        assert!(slow.is_empty(), "{slow:?}");
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_long_backlog_draws_what_shows_and_j_scrolls_along(pool: PgPool) {
    with_owner(pool, |ui| {
        new_project(ui, "Website");
        ui.until("the project to be stored", |ui| {
            ui.shows("Button", "New task") && ui.pending() == 0
        });
        ui.until("saved", |ui| ui.pending() == 0);
        ui.bulk_issues("Website", 200);
        let root = ui.root;
        root.update(&mut ui.app, super::Workspace::open_backlog)
            .unwrap();
        ui.cx.run_until_parked();
        let drawn = |ui: &mut Ui| {
            let nodes = ui.nodes();
            nodes.iter().filter(|(role, _)| role == "ListItem").count()
        };
        let few = drawn(ui);
        assert!((5..60).contains(&few), "{few} rows drawn");
        // The focused row, and whether it shows whole.
        let whole = |ui: &mut Ui| {
            let label = ui.focused();
            let key = label.split(' ').next().unwrap().to_owned();
            let row = ui.bounds(&format!("backlog-{key}"));
            let height = ui.cx.update(|window, _| window.viewport_size().height);
            row.top() >= gpui::px(40.) && row.bottom() <= height
        };
        ui.keys("j alt-d");
        assert!(ui.shows("ListBox", "Start date"), "{:#?}", ui.nodes());
        ui.keys("escape");
        let first = ui.focused();
        assert!(first.contains("Card"), "{first}");
        for step in 0..60 {
            ui.keys("j");
            assert!(whole(ui), "J {step}: {}", ui.focused());
        }
        let far = ui.focused();
        let first_key = first.split(' ').next().unwrap().to_owned();
        let top = ui.bounds(&format!("backlog-{first_key}")).top();
        assert!(top < gpui::px(0.), "the page moved on: {top:?}");
        assert!(drawn(ui) < 60);
        for step in 0..40 {
            ui.keys("tab");
            assert!(whole(ui), "Tab {step}: {}", ui.focused());
        }
        for step in 0..40 {
            ui.keys("shift-tab");
            assert!(whole(ui), "back {step}: {}", ui.focused());
        }
        assert_eq!(ui.focused(), far, "Tab misses no row");
        ui.press("enter");
        assert!(ui.shows("Dialog", "WEB-"), "Enter opens it");
        ui.keys("j");
        ui.keys("escape");
        assert!(!ui.shows("Dialog", "WEB-"));
        ui.keys("k j");
        assert_eq!(ui.focused(), far, "goes on from the row it was on");

        // The wheel, over the middle of the page.
        let wheel = |ui: &mut Ui, by: f32| {
            let position = ui.cx.update(|window, _| {
                let size = window.viewport_size();
                gpui::point(size.width / 2., size.height / 2.)
            });
            ui.cx.simulate_event(gpui::ScrollEvent {
                position,
                delta: gpui::ScrollDelta::Pixels(gpui::point(gpui::px(0.), gpui::px(by))),
                ..Default::default()
            });
            ui.cx.run_until_parked();
        };
        // From outside the list Tab goes to its first row, wherever the page stands.
        wheel(ui, 100_000.);
        ui.click("backlog-search");
        wheel(ui, -4_000.);
        for _ in 0..12 {
            ui.keys("tab");
            if ui.focused().contains("Card") {
                break;
            }
        }
        assert_eq!(ui.focused(), first, "Tab enters at the first row");
        // At the end J stays, and brings the row back when it was scrolled away.
        for _ in 0..200 {
            ui.keys("j");
        }
        let end = ui.focused();
        wheel(ui, 2_000.);
        assert!(!whole(ui));
        ui.keys("j");
        assert_eq!(ui.focused(), end);
        assert!(whole(ui), "J shows the row it stays on");
        // A click on a row that is cut off does not move the page under the pointer.
        ui.keys("k");
        wheel(ui, 20.);
        let key = end.split(' ').next().unwrap().to_owned();
        let row = ui.bounds(&format!("backlog-{key}"));
        ui.cx.simulate_mouse_down(
            row.origin + gpui::point(gpui::px(200.), gpui::px(5.)),
            gpui::MouseButton::Left,
            gpui::Modifiers::none(),
        );
        ui.cx.run_until_parked();
        assert_eq!(ui.focused(), end, "the press reached the row");
        assert_eq!(
            ui.bounds(&format!("backlog-{key}")),
            row,
            "the page stands still"
        );
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_change_already_on_screen_is_not_drawn_again(pool: PgPool) {
    with_owner(pool, |ui| {
        one_issue(ui);
        ui.until("the server to confirm", |ui| ui.pending() == 0);
        ui.cx.run_until_parked();
        let root = ui.root;
        let redraws = std::rc::Rc::new(std::cell::Cell::new(0));
        let counted = redraws.clone();
        root.update(&mut ui.app, |_, _, cx| {
            cx.observe_self(move |_, _| counted.set(counted.get() + 1))
                .detach();
        })
        .unwrap();
        root.update(&mut ui.app, super::Workspace::synced).unwrap();
        ui.cx.run_until_parked();
        assert_eq!(redraws.get(), 0, "all of it is on screen");
        ui.bulk_issues("Website", 1);
        ui.until("the new task", |ui| ui.shows("ListItem", "Card 0"));
        assert!(redraws.get() > 0, "a change is drawn");
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_sprint_can_be_archived_and_brought_back(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login"]);
        ui.until("saved", |ui| ui.pending() == 0);
        ui.keys("g b");
        run_sprint(ui);
        ui.click("plan-WEB-1");
        ui.until("saved", |ui| ui.pending() == 0);
        let archive = |ui: &mut Ui| {
            ui.keys("ctrl-k");
            ui.type_text("Remove sprint");
            ui.keys("enter");
        };
        archive(ui);
        assert!(ui.shows("Dialog", "Remove Sprint 1?"), "{:#?}", ui.nodes());
        ui.keys("escape");

        ui.keys("g s");
        ui.click("sprints-tab-completed");
        archive(ui);
        assert!(ui.shows("Alert", "Open Active"), "{:#?}", ui.nodes());
        ui.click("sprints-tab-active");
        assert!(ui.shows("Heading", "Sprint 1"), "the running one stays");
        archive(ui);
        ui.confirm();
        ui.until("it to go", |ui| !ui.shows("Heading", "Sprint 1"));
        assert!(ui.shows("Alert", "Removed Sprint 1"), "{:#?}", ui.nodes());
        ui.until("saved", |ui| ui.pending() == 0);
        archive(ui);
        assert!(
            ui.shows("Alert", "No sprint to remove"),
            "{:#?}",
            ui.nodes()
        );
        ui.keys("g b");
        assert!(ui.shows("List", "Backlog, 1 item"), "{:#?}", ui.nodes());

        ui.keys("ctrl-z");
        ui.until("the sprint again", |ui| {
            ui.shows("List", "Sprint 1 items, 1")
        });
        ui.until("saved", |ui| ui.pending() == 0);
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn insights_draw_the_flow_and_each_finished_task(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login", "Write docs"]);
        ui.until("saved", |ui| ui.pending() == 0);
        ui.keys("j");
        for status in ["in progress", "done"] {
            ui.keys("s");
            ui.type_text(status);
            ui.keys("enter");
            ui.until("saved", |ui| ui.pending() == 0);
        }
        ui.keys("ctrl-shift-i");
        pick_first_project(ui);
        let today = super::planning::today();
        let dot_label = format!(
            "Finished {} after 0 days",
            super::planning::date_text(today, today)
        );
        ui.until("the dot", |ui| ui.shows("Image", &dot_label));
        assert!(
            ui.shows("Image", ": 1 finished, 0 in progress or review, 1 to do"),
            "{:#?}",
            ui.nodes()
        );
        let (first, last) = (ui.bounds("insights-flow-0"), ui.bounds("insights-flow-7"));
        let inner = ui.bounds("insights-flow-3");
        assert!((inner.size.width - first.size.width * 2.).abs() < gpui::px(2.));
        assert!((last.size.width - first.size.width).abs() < gpui::px(2.));
        let dot = ui.bounds("insights-dot-0");
        assert_eq!(dot.size.width, gpui::px(10.));
        ui.cx
            .simulate_mouse_move(dot.center(), None, gpui::Modifiers::none());
        ui.cx.run_until_parked();
        let grown = ui.bounds("insights-dot-0");
        assert_eq!(grown.size.width, gpui::px(15.), "the dot under the pointer");
        assert!((grown.center().x - dot.center().x).abs() < gpui::px(1.));
        assert!(
            ui.shows(
                "Group",
                &format!("Time to finish, task by task, {dot_label}")
            ),
            "the dot is read: {:#?}",
            ui.nodes()
        );
        assert!(
            ui.shows("Label", "No time logged yet."),
            "{:#?}",
            ui.nodes()
        );
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn insights_split_the_logged_time(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login"]);
        ui.until("saved", |ui| ui.pending() == 0);
        ui.keys("j shift-t");
        ui.type_text("2h");
        ui.keys("enter");
        ui.until("saved", |ui| ui.pending() == 0);
        ui.keys("ctrl-shift-i");
        ui.until("the split", |ui| ui.shows("ListItem", "Website, 100%, 2 h"));
        assert!(ui.shows("Group", "Where time went, the largest part is 100%"));
        pick_first_project(ui);
        ui.until("the people", |ui| ui.shows("ListItem", ", 100%, 2 h"));
        assert!(!ui.shows("ListItem", "Website, 100%"));
    })
    .await;
}

/// Task 1 moved to In review nine days ago and the other to In progress four days ago, both made
/// ten days ago.
async fn seed_stays(world: &World) {
    let mut tx = world.pool.begin().await.unwrap();
    sqlx::query("SELECT set_config('app.workspace_id', $1, true)")
        .bind(world.workspace.to_string())
        .execute(&mut *tx)
        .await
        .unwrap();
    for sql in [
        "UPDATE projects SET created_at = now() - interval '10 days'",
        "UPDATE issues SET created_at = now() - interval '10 days'",
        "UPDATE activity SET created_at = now() - interval '10 days'",
        "UPDATE activity SET created_at = now() - interval '4 days' WHERE field = 'state'",
        "UPDATE activity SET created_at = now() - interval '9 days' WHERE field = 'state' \
         AND issue_id = (SELECT id FROM issues WHERE number = 1)",
    ] {
        sqlx::query(sql).execute(&mut *tx).await.unwrap();
    }
    tx.commit().await.unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn insights_list_the_longest_tasks_of_a_stage_and_point_at_slow_reviews(pool: PgPool) {
    let world = World::start(pool).await;
    let (first, second) = (
        world.token(world.owner).await,
        world.token(world.owner).await,
    );
    let (server, workspace, owner) = (world.server, world.workspace, world.owner);
    let runtime = tokio::runtime::Handle::current();
    tokio::task::spawn_blocking(move || {
        {
            let ui = &mut Ui::open(server, workspace, owner, &first);
            list_with(ui, &["Fix login", "Write docs"]);
            ui.until("saved", |ui| ui.pending() == 0);
            for (title, state) in [("Fix login", "In review"), ("Write docs", "In progress")] {
                let (id, sort_key, state) = ui
                    .root
                    .read_with(&ui.app, |root, _| {
                        let model = root.engine().model();
                        let issue = model.issues().find(|i| i.title == title).unwrap();
                        let state = model.states().find(|s| s.name == state).unwrap();
                        (issue.id, issue.sort_key.clone(), state.id)
                    })
                    .unwrap();
                tell(
                    ui,
                    protocol::Op::MoveIssue {
                        id,
                        state,
                        sort_key,
                    },
                );
            }
        }
        runtime.block_on(seed_stays(&world));
        let ui = &mut Ui::open(server, workspace, owner, &second);
        ui.until("the project", |ui| ui.shows("TreeItem", "Website"));
        ui.keys("ctrl-shift-i");
        ui.until("the longest", |ui| {
            ui.shows("Link", "WEB-1 Fix login, 9 days")
        });
        assert!(ui.shows("List", "Longest in review"), "{:#?}", ui.nodes());
        assert!(ui.shows("Button", "In review, 69%"), "{:#?}", ui.nodes());

        // Reviews took nine of the thirteen days.
        assert!(ui.shows("ListItem", "Reviews are the slowest step. 69% "));
        ui.click("insights-finding-dismiss-0");
        assert!(!ui.shows("ListItem", "Reviews are the slowest step"));
        assert!(
            ui.shows("Label", "Nothing stands out. "),
            "{:#?}",
            ui.nodes()
        );

        ui.click("insights-stage-In progress");
        assert!(ui.shows("List", "Longest in progress"), "{:#?}", ui.nodes());
        assert!(!ui.shows("Link", "WEB-1 Fix login"));
        ui.click("insights-waiting");
        assert!(ui.shows("List", "Longest waiting to start"));
        assert!(ui.shows("Label", "None right now"));
        ui.click("insights-stage-In progress");
        ui.click("insights-stay-0");
        ui.until("its sheet", |ui| ui.shows("Dialog", "WEB-2"));
        ui.keys("escape");
        assert!(!ui.shows("Dialog", "WEB-2"), "{:#?}", ui.nodes());
        assert!(ui.shows("Region", "Insights"), "Esc closes the sheet first");

        // Put away for every project together; the project itself still says it.
        pick_first_project(ui);
        ui.until("the project finding", |ui| {
            ui.shows("Link", "Open pull requests, Reviews are the slowest step")
        });
    })
    .await
    .unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn insights_count_each_persons_work_in_progress(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login", "Write docs"]);
        ui.until("saved", |ui| ui.pending() == 0);
        ui.keys("j s");
        ui.type_text("in progress");
        ui.keys("enter a");
        ui.type_text("ada");
        ui.keys("enter");
        ui.until("saved", |ui| ui.pending() == 0);
        ui.keys("ctrl-shift-i");
        pick_first_project(ui);
        ui.until("the person", |ui| {
            ui.shows("Label", "ada: 1 here, 1 in total")
        });
        let (stages, people) = (ui.bounds("insights-stages"), ui.bounds("insights-people"));
        assert_eq!(stages.top(), people.top(), "side by side");
        assert_eq!(stages.size.height, people.size.height, "equally tall");
        // Nothing stands out in a new project; a stage's press lists its longest tasks.
        assert!(
            ui.shows("Label", "Nothing stands out. "),
            "{:#?}",
            ui.nodes()
        );
        assert!(ui.shows("List", "Longest in review"), "{:#?}", ui.nodes());
        assert!(ui.shows("Label", "None right now"));
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn insights_open_on_every_project_and_back_returns_to_the_one_picked(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login"]);
        ui.keys("j a");
        ui.type_text("ada");
        ui.keys("enter s");
        ui.type_text("in progress");
        ui.keys("enter");
        ui.until("saved", |ui| ui.pending() == 0);
        new_project(ui, "Apps");
        ui.until("saved", |ui| ui.pending() == 0);
        ui.keys("ctrl-shift-i");
        ui.until("the workspace report", |ui| {
            ui.shows("Tab", "Work in progress, 1 task")
        });
        assert!(ui.shows("Label", "ada: 1 of 3"), "{:#?}", ui.nodes());
        assert!(
            !ui.shows("Image", "Hours burn"),
            "one project's charts only"
        );
        ui.keys("d");
        assert!(
            ui.shows("Alert", "Pick one project here to set its dates."),
            "{:#?}",
            ui.nodes()
        );
        ui.click("insights-project");
        ui.click("insights-menu-1");
        ui.until("the report of Apps", |ui| {
            ui.shows("Tab", "Work in progress, 0 tasks")
        });
        ui.keys("alt-left alt-right");
        assert!(ui.shows("Button", "Apps"), "{:#?}", ui.nodes());
        ui.keys("alt-left");
        assert!(ui.shows("Button", "All projects"), "{:#?}", ui.nodes());
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn up_next_adds_a_task_for_today_and_its_rows_change_from_the_keyboard(pool: PgPool) {
    with_owner(pool, |ui| {
        new_project(ui, "Website");
        ui.until("the project to be stored", |ui| {
            ui.shows("Button", "New task") && ui.pending() == 0
        });
        ui.until("saved", |ui| ui.pending() == 0);
        ui.keys("g h");
        // `Dashboard.dc.html:103, 116`: New task goes to the add field; Add shows with text.
        ui.click("home-new-issue");
        assert_eq!(ui.focused(), "Add a task for today", "{:#?}", ui.nodes());
        assert!(!ui.shows("Button", "Add task"), "{:#?}", ui.nodes());
        ui.type_text("Send the invoice");
        assert!(ui.shows("Button", "Add task"), "{:#?}", ui.nodes());
        ui.press("enter");
        assert!(
            ui.shows("Alert", "“Send the invoice” added for today"),
            "{:#?}",
            ui.nodes()
        );
        ui.until("the row", |ui| {
            ui.shows("ListItem", "WEB-1 Send the invoice, Website, Today")
        });
        ui.until("saved", |ui| ui.pending() == 0);
        assert_eq!(ui.focused(), "Add a task for today", "ready for the next");
        ui.type_text("Second");
        ui.click("home-add");
        ui.until("the second row", |ui| {
            ui.shows("ListItem", "WEB-2 Second, Website, Today")
        });
        ui.until("saved", |ui| ui.pending() == 0);
        ui.press("escape");
        assert!(ui.shows("Region", "Home"), "Esc leaves the field first");

        // The row's buttons and the usual keys change it where it is.
        ui.keys("j p");
        ui.type_text("high");
        ui.keys("enter");
        assert!(
            ui.shows("Button", "High priority. Change priority"),
            "{:#?}",
            ui.nodes()
        );
        assert!(ui.shows("Region", "Home"));
        ui.click("row-status-WEB-1");
        ui.type_text("in pro");
        ui.keys("enter");
        assert!(
            ui.shows("Button", "In progress. Change status"),
            "{:#?}",
            ui.nodes()
        );
        ui.until("saved", |ui| ui.pending() == 0);
        ui.click("row-timer-WEB-1");
        assert!(
            ui.shows("Alert", "Timer started on WEB-1."),
            "{:#?}",
            ui.nodes()
        );
        ui.until("tracking", |ui| {
            ui.shows(
                "ListItem",
                "WEB-1 Send the invoice, Website, Today, tracking",
            )
        });
        ui.until("saved", |ui| ui.pending() == 0);
        ui.keys("k t");
        assert!(
            ui.shows("Alert", "Stopped the timer on WEB-1"),
            "{:#?}",
            ui.nodes()
        );
        ui.until("saved", |ui| ui.pending() == 0);

        ui.click("home-all-tasks");
        assert!(!ui.shows("Region", "Home"), "{:#?}", ui.nodes());
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn my_tasks_plan_two_weeks_and_a_day_narrows_the_list(pool: PgPool) {
    with_owner(pool, |ui| {
        my_week(ui);
        ui.until("saved", |ui| ui.pending() == 0);
        ui.keys("g m");
        // Without estimates the charts count tasks.
        let today = "Today and overdue, 2 tasks: Late 1 task, Soon 1 task";
        assert!(ui.shows("Button", today), "{:#?}", ui.nodes());
        assert!(
            ui.shows("ListItem", "Website, 100%, 3 tasks"),
            "{:#?}",
            ui.nodes()
        );

        // A day narrows the list; pressed again, or its button, it shows all.
        ui.click("work-days-bar-0");
        assert!(ui.shows("ListItem", "WEB-1 Late"), "{:#?}", ui.nodes());
        assert!(!ui.shows("ListItem", "WEB-3"), "{:#?}", ui.nodes());
        assert_eq!(
            toggled(ui, "Button", "Today and overdue, 2 tasks").as_deref(),
            Some("True")
        );
        ui.click("work-days-bar-0");
        assert!(ui.shows("ListItem", "WEB-3"), "{:#?}", ui.nodes());
        ui.click("work-days-bar-1");
        assert!(ui.shows("Label", "Nothing here."), "{:#?}", ui.nodes());
        ui.click("work-day");
        assert!(ui.shows("ListItem", "WEB-3"), "{:#?}", ui.nodes());
        assert!(!ui.shows("Button", "show every day"), "{:#?}", ui.nodes());

        // The board keeps to the day too, and Esc leaves it before the page.
        ui.click("work-days-bar-0");
        ui.keys("ctrl-b");
        assert!(ui.maybe_bounds("card-WEB-1").is_some());
        assert!(ui.maybe_bounds("card-WEB-3").is_none());
        assert!(ui.maybe_bounds("card-WEB-5").is_none());
        ui.keys("escape");
        assert!(ui.shows("Region", "My tasks"), "{:#?}", ui.nodes());
        assert!(ui.maybe_bounds("card-WEB-3").is_some());
        ui.keys("ctrl-b");

        // With an estimate the charts count points.
        ui.keys("j shift-e");
        ui.type_text("5");
        ui.keys("enter");
        assert!(
            ui.shows("Button", "Today and overdue, 5 points: Late 5 points"),
            "{:#?}",
            ui.nodes()
        );
        assert!(
            ui.shows("ListItem", "Website, 100%, 5 pts"),
            "{:#?}",
            ui.nodes()
        );

        ui.click("work-charts");
        assert!(!ui.shows("Group", "Your next two weeks"));
        assert!(ui.shows("Button", "Show charts"), "{:#?}", ui.nodes());
        ui.click("work-charts");
        assert!(ui.shows("Group", "Your next two weeks"));
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn my_tasks_sums_searches_and_shows_what_is_done(pool: PgPool) {
    with_owner(pool, |ui| {
        my_week(ui);
        ui.until("saved", |ui| ui.pending() == 0);
        ui.keys("g m");
        // `MyTasks.dc.html:95-106, 310`.
        assert!(
            ui.shows("Label", "3 open tasks in 1 project"),
            "{:#?}",
            ui.nodes()
        );
        for cell in [
            "Needs you now, 2 tasks, 1 overdue",
            "Next 7 days, 0 tasks, 0 points",
            "Open, 0 points, 0 doing, 0 review",
            "Logged today, 0h 00m, 8h 00m left",
        ] {
            assert!(ui.shows("Group", cell), "{cell}: {:#?}", ui.nodes());
        }

        // An estimate set on the selected task counts at once.
        ui.keys("j j j shift-e");
        ui.type_text("5");
        ui.keys("enter");
        assert!(
            ui.shows("Group", "Open, 5 points, 5 doing, 0 review"),
            "{:#?}",
            ui.nodes()
        );

        // F goes to the search, Esc leaves it with the page open.
        ui.keys("f");
        assert_eq!(ui.focused(), "Search tasks");
        ui.type_text("web-2");
        assert!(ui.shows("ListItem", "WEB-2 Soon"), "{:#?}", ui.nodes());
        assert!(!ui.shows("ListItem", "WEB-1 Late"), "{:#?}", ui.nodes());
        ui.type_text("zz");
        assert!(ui.shows("Label", "Nothing here. Try a different filter or search."));
        ui.press("escape");
        assert!(ui.shows("Region", "My tasks"), "{:#?}", ui.nodes());

        ui.keys("escape g m");
        ui.click("work-tab-done");
        assert!(ui.shows("Heading", "Finished, 1"), "{:#?}", ui.nodes());
        assert!(ui.shows("ListItem", "WEB-5 Shipped, Website"));
        assert!(ui.shows("Tab", "Assigned, 3"));

        // A group folds from its heading, and Z folds them all.
        ui.click("work-tab-assigned");
        ui.click("fold-Overdue");
        assert!(!ui.shows("ListItem", "WEB-1 Late"), "{:#?}", ui.nodes());
        ui.keys("z");
        assert!(!ui.shows("ListItem", "WEB-2 Soon"), "{:#?}", ui.nodes());
        ui.keys("z");
        assert!(ui.shows("ListItem", "WEB-1 Late"), "{:#?}", ui.nodes());
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn my_tasks_composes_a_task_with_its_project_and_date(pool: PgPool) {
    with_owner(pool, |ui| {
        new_project(ui, "Website");
        ui.until("the project to be stored", |ui| {
            ui.shows("Button", "New task") && ui.pending() == 0
        });
        ui.until("saved", |ui| ui.pending() == 0);
        ui.keys("g m");
        ui.click("work-tab-done");
        // `MyTasks.dc.html:117`: New task opens the bar on Assigned, due today.
        ui.click("work-new");
        assert_eq!(ui.focused(), "Task title", "{:#?}", ui.nodes());
        assert_eq!(
            selected(ui, "Tab", "Assigned").as_deref(),
            Some("Assigned, 0")
        );
        assert!(ui.shows("Button", "Project: Website"));
        assert!(ui.shows("Button", "Due: Today"));
        ui.type_text("Call the bank");
        ui.press("enter");
        assert!(
            ui.shows("Alert", "“Call the bank” added"),
            "{:#?}",
            ui.nodes()
        );
        ui.until("the row", |ui| {
            ui.shows("ListItem", "WEB-1 Call the bank, Website")
        });
        assert!(ui.shows("Heading", "Today, 1"), "{:#?}", ui.nodes());
        assert_eq!(ui.focused(), "Task title", "ready for the next");

        // The date menu: Esc closes it alone; a date goes with the next task.
        ui.click("work-due");
        assert!(ui.shows("Menu", "Due date"), "{:#?}", ui.nodes());
        ui.press("escape");
        assert!(!ui.shows("Menu", "Due date"), "{:#?}", ui.nodes());
        ui.click("work-due");
        ui.keys("up");
        ui.press("enter");
        assert!(ui.shows("Button", "Due: No date"), "{:#?}", ui.nodes());
        assert_eq!(ui.focused(), "Task title", "{:#?}", ui.nodes());
        ui.type_text("Someday");
        ui.click("work-add");
        ui.until("the row", |ui| {
            ui.shows("ListItem", "WEB-2 Someday, Website")
        });
        assert!(ui.shows("Heading", "No date, 1"), "{:#?}", ui.nodes());
        ui.press("escape");
        assert!(!ui.shows("Button", "Add task"), "{:#?}", ui.nodes());
        assert!(ui.shows("Region", "My tasks"), "Esc closes the bar first");

        // A board column's + brings its status.
        ui.keys("ctrl-b");
        ui.click("column-add-2");
        assert!(
            ui.shows("Label", "Status: In progress"),
            "{:#?}",
            ui.nodes()
        );
        ui.type_text("Started already");
        ui.press("enter");
        ui.until("the card", |ui| ui.shows("List", "In progress, 1"));
        ui.click("work-cancel");
        assert!(!ui.shows("Button", "Add task"), "{:#?}", ui.nodes());
        ui.until("saved", |ui| ui.pending() == 0);
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn my_tasks_selects_and_changes_many_and_takes_drops(pool: PgPool) {
    with_owner(pool, |ui| {
        my_week(ui);
        ui.until("saved", |ui| ui.pending() == 0);
        ui.keys("g m j x j x");
        assert!(ui.shows("Status", "2 tasks selected"), "{:#?}", ui.nodes());
        assert_eq!(
            toggled(ui, "CheckBox", "Select Late").as_deref(),
            Some("True")
        );
        ui.click("work-bulk-priority");
        ui.type_text("high");
        ui.keys("enter");
        ui.until("saved", |ui| ui.pending() == 0);
        let high = ui
            .nodes()
            .into_iter()
            .filter(|(role, name)| role == "Button" && name == "Change priority, High")
            .count();
        assert_eq!(high, 2, "{:#?}", ui.nodes());
        ui.keys("escape");
        assert!(!ui.shows("Status", "tasks selected"), "{:#?}", ui.nodes());
        assert!(
            ui.shows("Region", "My tasks"),
            "Esc clears the selection first"
        );
        ui.click("check-WEB-1");
        assert!(ui.shows("Status", "1 task selected"), "{:#?}", ui.nodes());
        ui.click("bulk-clear");
        assert!(!ui.shows("Status", "1 task selected"), "{:#?}", ui.nodes());

        // A row dropped in another group joins it; one dropped on Overdue does not.
        let grip = |ui: &mut Ui, row: &str| {
            let row = ui.bounds(row);
            gpui::point(row.left() + gpui::px(10.), row.center().y)
        };
        let (from, onto) = (grip(ui, "row-WEB-2"), grip(ui, "row-WEB-3"));
        ui.drag(from, onto);
        assert!(
            ui.shows("Alert", "Due date removed from WEB-2"),
            "{:#?}",
            ui.nodes()
        );
        assert!(ui.shows("Heading", "No date, 2"), "{:#?}", ui.nodes());
        ui.until("saved", |ui| ui.pending() == 0);
        ui.keys("ctrl-z");
        assert!(ui.shows("Heading", "Today, 1"), "{:#?}", ui.nodes());
        ui.until("saved", |ui| ui.pending() == 0);
        let (from, onto) = (grip(ui, "row-WEB-2"), grip(ui, "row-WEB-1"));
        ui.drag(from, onto);
        assert!(ui.shows("Heading", "Overdue, 1"), "{:#?}", ui.nodes());
        assert!(ui.shows("Heading", "Today, 1"), "{:#?}", ui.nodes());

        // The board has the project board's columns; a card dropped on one takes its project's
        // matching status, and Undo takes it back.
        ui.keys("ctrl-b");
        assert!(ui.shows("List", "Backlog, "), "{:#?}", ui.nodes());
        for column in [
            "Backlog, 0",
            "To do, 2",
            "In progress, 1",
            "In review, 0",
            "Done, 1",
        ] {
            assert!(ui.shows("List", column), "{column}: {:#?}", ui.nodes());
        }
        let (card, column) = (ui.bounds("card-WEB-2"), ui.bounds("column-In review"));
        ui.drag(card.center(), column.center());
        assert!(
            ui.shows("Alert", "WEB-2 moved to In review"),
            "{:#?}",
            ui.nodes()
        );
        assert!(ui.shows("List", "In review, 1"), "{:#?}", ui.nodes());
        assert!(ui.focused().starts_with("WEB-2"), "{}", ui.focused());
        ui.until("saved", |ui| ui.pending() == 0);
        ui.keys("ctrl-z");
        assert!(ui.shows("List", "To do, 2"), "{:#?}", ui.nodes());
        ui.until("saved", |ui| ui.pending() == 0);

        // The keys move it the same way, and up and down say why it stays.
        ui.keys("ctrl-right");
        assert!(ui.shows("List", "In progress, 2"), "{:#?}", ui.nodes());
        assert!(ui.focused().starts_with("WEB-2"), "{}", ui.focused());
        ui.keys("ctrl-down");
        assert!(ui.shows("Alert", "My tasks sorts its cards by due date."));
        ui.until("saved", |ui| ui.pending() == 0);

        // What was picked, folded and shown here stays out of the project, and the other way.
        ui.keys("escape");
        assert!(!ui.shows("Region", "My tasks"), "{:#?}", ui.nodes());
        assert!(ui.shows("Heading", "Todo, "), "{:#?}", ui.nodes());
        assert!(!ui.shows("List", "Backlog, "), "{:#?}", ui.nodes());
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn my_tasks_draws_a_long_list_in_part_and_moves_tasks_of_two_projects(pool: PgPool) {
    with_owner(pool, |ui| {
        new_project(ui, "Website");
        ui.until("the project to be stored", |ui| {
            ui.shows("Button", "New task") && ui.pending() == 0
        });
        ui.bulk_issues("Website", 120);
        ui.root
            .read_with(&ui.app, |root, _| {
                let engine = root.engine();
                let (me, ids) = {
                    let model = engine.model();
                    let ids: Vec<_> = model.issues().map(|issue| issue.id).collect();
                    (model.me(), ids)
                };
                for id in ids {
                    let patch = protocol::IssuePatch {
                        assignee: Some(protocol::Assignee::User(me)),
                        ..protocol::IssuePatch::default()
                    };
                    engine
                        .mutate(protocol::Op::UpdateIssue { id, patch })
                        .unwrap();
                }
            })
            .unwrap();
        ui.until("saved", |ui| ui.pending() == 0);
        ui.keys("g m");
        let drawn = |ui: &mut Ui| {
            ui.nodes()
                .iter()
                .filter(|(role, name)| role == "ListItem" && name.starts_with("WEB-"))
                .count()
        };
        let open = ui
            .nodes()
            .into_iter()
            .find(|(role, name)| role == "Heading" && name.starts_with("No date, "))
            .map(|(_, name)| name["No date, ".len()..].parse::<usize>().unwrap())
            .unwrap();
        assert!(open > 60, "{open}");
        assert!(drawn(ui) < 50, "{} rows drawn of {open}", drawn(ui));
        // Every J lands on another drawn row, past the bottom of the window too.
        let mut seen = std::collections::HashSet::new();
        for _ in 0..open {
            ui.keys("j");
            assert!(seen.insert(ui.focused()), "{} again", ui.focused());
        }
        assert_eq!(seen.len(), open);
        assert!(drawn(ui) < 50, "{} rows drawn at the end", drawn(ui));

        // `MyTasks.dc.html:281`: tasks of two projects share what a status is, not a workflow.
        new_project(ui, "Mobile");
        ui.until("saved", |ui| ui.pending() == 0);
        ui.keys("g m");
        ui.click("work-new");
        ui.type_text("Ship the app");
        ui.press("enter");
        ui.press("escape");
        ui.until("saved", |ui| ui.pending() == 0);
        ui.keys("j x j x");
        assert!(ui.shows("Status", "2 tasks selected"), "{:#?}", ui.nodes());
        assert!(ui.shows("ListItem", "MOB-1 Ship the app, Mobile"));
        ui.click("work-bulk-assign");
        assert!(ui.shows("Alert", "Select tasks of one project"));
        ui.click("work-bulk-status");
        assert!(ui.shows("Menu", "Status"), "{:#?}", ui.nodes());
        ui.click("work-menu-4");
        assert!(
            ui.shows("Alert", "2 tasks moved to Done"),
            "{:#?}",
            ui.nodes()
        );
        assert!(!ui.shows("ListItem", "Ship the app"), "{:#?}", ui.nodes());
        ui.until("saved", |ui| ui.pending() == 0);

        // The bar went with its last task; the page's own keys still work.
        ui.keys("ctrl-b");
        assert!(ui.shows("List", "Backlog, "), "{:#?}", ui.nodes());
        // Its columns draw only the cards in view.
        assert!(drawn(ui) < 50, "{} cards drawn of {open}", drawn(ui));
        assert!(ui.shows("ListItem", "MOB-1 Ship the app, Mobile"));
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_invitation_says_what_is_wrong_before_it_is_sent(pool: PgPool) {
    with_dana(pool, |ui, _| {
        new_project(ui, "Website");
        ui.keys("ctrl-shift-m");
        ui.until("dana", |ui| ui.shows("ListItem", "dana"));
        ui.click("people-invite");
        assert_eq!(
            toggled(ui, "RadioButton", "Member").as_deref(),
            Some("True")
        );
        assert!(!ui.shows("RadioButton", "Owner"));
        ui.click("invite-send");
        assert!(ui.shows("Alert", "Add at least one email address."));
        ui.type_text("dana");
        assert!(!ui.shows("Alert", "Add at least"), "typing clears it");
        ui.click("invite-send");
        assert!(ui.shows("Alert", "dana isn’t a complete email address."));
        assert_eq!(ui.focused(), "Email addresses");
        // Backspace in the empty field takes out the last address.
        ui.keys("backspace");
        assert!(!ui.shows("Button", "Remove dana"), "{:#?}", ui.nodes());
        ui.type_text("dana@example.com ");
        ui.click("invite-send");
        assert!(ui.shows("Alert", "dana is already here."));
        ui.click("invite-drop-0");

        ui.type_text("client@elsewhere.org ");
        assert!(ui.shows("Status", "One address is outside Acme."));
        ui.click("invite-as-guest");
        assert!(!ui.shows("Status", "One address"), "{:#?}", ui.nodes());
        ui.click("invite-send");
        assert!(ui.shows("Alert", "Choose at least one project for a guest."));
        ui.click("invite-project-0");
        ui.click("invite-send");
        let client = "client@elsewhere.org, Invited by ada, Guest, Website";
        ui.until("the invitation", |ui| ui.shows("ListItem", client));
        ui.until("saved", |ui| ui.pending() == 0);
        ui.keys("ctrl-z");
        ui.until("cancelled", |ui| !ui.shows("ListItem", client));
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn settings_menus_close_on_a_press_beside_them(pool: PgPool) {
    with_dana(pool, |ui, dana| {
        ui.keys("ctrl-shift-m");
        ui.until("dana", |ui| ui.shows("ListItem", "dana"));
        let role = format!("role-{dana}");
        ui.click(&role);
        assert!(ui.shows("Menu", "Role of dana"), "{:#?}", ui.nodes());
        ui.click("settings-title");
        assert!(!ui.shows("Menu", "Role of dana"), "{:#?}", ui.nodes());
        assert!(ui.shows("Region", "Settings"));
        ui.click(&role);
        ui.click(&role);
        assert!(
            !ui.shows("Menu", "Role of dana"),
            "its own button closes it"
        );

        ui.click("people-invite");
        assert!(ui.shows("Dialog", "Invite people"), "{:#?}", ui.nodes());
        ui.cx.simulate_click(
            gpui::point(gpui::px(8.), gpui::px(400.)),
            gpui::Modifiers::none(),
        );
        ui.cx.run_until_parked();
        assert!(!ui.shows("Dialog", "Invite people"), "{:#?}", ui.nodes());

        ui.click(&format!("finance-{dana}"));
        assert!(ui.shows("Alert", "dana can now see budgets and rates"));
        ui.until("saved", |ui| ui.pending() == 0);
    })
    .await;
}

/// A new role is a copy to change, then given to someone from its own page.
#[sqlx::test(migrations = "../../migrations")]
async fn a_role_is_copied_changed_saved_and_given(pool: PgPool) {
    with_dana(pool, |ui, dana| {
        ui.keys("ctrl-shift-m");
        ui.until("dana", |ui| ui.shows("ListItem", "dana"));
        ui.click("settings-roles");
        assert!(ui.shows("Tab", "Member, 1 person"), "{:#?}", ui.nodes());
        ui.click("role-owner");
        assert!(ui.shows("Label", "See projects: All"), "{:#?}", ui.nodes());
        assert!(
            !ui.shows("Button", "See projects"),
            "the owner's never change"
        );

        ui.click("role-member");
        ui.click("level-CreateProjects");
        ui.click("level-menu-Yes");
        assert!(
            ui.shows("Status", "1 change. Applies to dana when you save."),
            "{:#?}",
            ui.nodes()
        );
        // It waits while another role and another section show.
        ui.click("settings-members");
        ui.click("settings-roles");
        assert!(ui.shows("Tab", "Member, 1 person, unsaved changes"));
        ui.click("role-discard");
        ui.confirm();
        assert!(ui.shows("Button", "Create projects: No. Change"));

        ui.click("role-new");
        assert!(ui.shows("Menu", "Start from"), "{:#?}", ui.nodes());
        ui.click("copy-Member");
        assert_eq!(ui.focused(), "Role name");
        ui.keys("ctrl-a");
        ui.type_text("Sales");
        assert!(ui.shows("Status", "New role, not saved yet."));
        ui.click("level-SeeBudgets");
        ui.click("level-menu-Yes");
        ui.click("role-save");
        assert!(ui.shows("Alert", "Sales saved"), "{:#?}", ui.nodes());
        ui.until("saved", |ui| ui.pending() == 0);
        assert!(ui.shows("Tab", "Sales, 0 people"), "{:#?}", ui.nodes());

        ui.click("role-give");
        ui.click("give-0");
        assert!(
            ui.shows("Dialog", "Change dana’s role to Sales?"),
            "{:#?}",
            ui.nodes()
        );
        ui.confirm();
        assert!(ui.shows("Alert", "dana is now Sales"), "{:#?}", ui.nodes());
        ui.until("given", |ui| {
            ui.pending() == 0 && ui.shows("Tab", "Sales, 1 person")
        });
        ui.click("settings-members");
        assert!(ui.shows("ListItem", "dana, dana@example.com, Sales"));
        assert!(ui.maybe_bounds(&format!("role-{dana}")).is_some());
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn preferences_change_the_look_and_the_size(pool: PgPool) {
    with_owner(pool, |ui| {
        ui.keys("ctrl-shift-m");
        ui.until("the owner", |ui| ui.shows("ListItem", "Owner"));
        ui.click("settings-preferences");
        ui.click("reduce-motion");
        assert_eq!(
            toggled(ui, "Switch", "Reduce motion").as_deref(),
            Some("True")
        );
        for name in ["Dark", "Light", "Match my computer"] {
            ui.click(&format!("look-{}", name.to_lowercase().replace(' ', "-")));
            assert_eq!(
                toggled(ui, "RadioButton", name).as_deref(),
                Some("True"),
                "{name}"
            );
        }
        ui.click("zoom");
        ui.click("zoom-110%");
        assert!(ui.shows("Button", "Interface size, 110%. Change"));
        ui.keys("ctrl-0");
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn settings_shows_roles_rates_integrations_and_shortcuts(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login"]);
        ui.until("saved", |ui| ui.pending() == 0);
        ui.keys("ctrl-shift-b r");
        ui.click("form-person");
        ui.click("form-person-0");
        ui.type_text("75");
        ui.keys("tab tab ctrl-a");
        ui.type_text("2026-01-01");
        ui.keys("enter");
        ui.until("saved", |ui| ui.pending() == 0);
        ui.keys("escape ctrl-shift-m");

        ui.click("settings-roles");
        assert!(ui.shows("Heading", "Roles"), "{:#?}", ui.nodes());
        ui.click("settings-rates");
        assert!(
            ui.shows(
                "ListItem",
                "ada, $75.00 an hour, not billed, from Jan 1, 2026"
            ),
            "{:#?}",
            ui.nodes()
        );
        ui.click("settings-integrations");
        assert!(ui.shows("Label", "Not connected."), "{:#?}", ui.nodes());
        assert!(ui.shows("Label",
            "Pull request that says \u{201c}fixes\u{201d} and the task ID merged to the default branch: Done, always on"));
        ui.click("settings-shortcuts");
        assert!(ui.shows("Heading", "Shortcuts"), "{:#?}", ui.nodes());
        assert!(ui.shows("ListItem", "Create project"), "{:#?}", ui.nodes());
        assert!(
            ui.shows("ListItem", "Change project role, Shift+R"),
            "{:#?}",
            ui.nodes()
        );

        // The section list is walked with Tab and opened with Enter.
        ui.click("settings-members");
        ui.click("settings-general");
        ui.keys("tab");
        ui.press("enter");
        assert!(ui.shows("List", "Members"), "{:#?}", ui.nodes());
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn settings_hides_rates_without_finance_access(pool: PgPool) {
    let world = World::start(pool).await;
    let bob = world.member("member").await;
    let token = world.token(bob).await;
    let (server, workspace) = (world.server, world.workspace);
    tokio::task::spawn_blocking(move || {
        let ui = &mut Ui::open(server, workspace, bob, &token);
        ui.until("online", Ui::online);
        ui.keys("ctrl-shift-m");
        ui.until("their profile", |ui| ui.shows("TextInput", "Job title"));
        for tab in ["Profile", "Preferences", "Shortcuts", "Integrations"] {
            assert!(ui.shows("Tab", tab), "{tab}: {:#?}", ui.nodes());
        }
        for tab in [
            "General",
            "Members",
            "Roles",
            "Security",
            "Audit log",
            "Rates and budgets",
        ] {
            assert!(!ui.shows("Tab", tab), "{tab}: {:#?}", ui.nodes());
        }
        assert!(!ui.shows("Button", "Invite people"));
        // Their hours are agreed with whoever manages members; their usual day is their own.
        assert!(
            !ui.shows("Button", "Agreed hours a week"),
            "{:#?}",
            ui.nodes()
        );
        assert!(ui.shows("Button", "Usual start and finish, Not set. Change"));
    })
    .await
    .unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn my_tasks_folds_its_groups_and_the_board_follows_the_keys(pool: PgPool) {
    with_owner(pool, |ui| {
        my_week(ui);
        for n in 0..14 {
            new_task(ui, &format!("Extra {n}"));
            ui.keys("escape");
        }
        ui.until("saved", |ui| ui.pending() == 0);
        ui.keys("g m");
        ui.click("fold-Overdue");
        assert!(!ui.shows("ListItem", "WEB-1 Late"), "{:#?}", ui.nodes());
        ui.click("fold-Overdue");
        assert!(ui.shows("ListItem", "WEB-1 Late"), "{:#?}", ui.nodes());

        ui.keys("ctrl-b");
        assert!(ui.shows("List", "Backlog, "), "{:#?}", ui.nodes());
        let window = ui.cx.update(|window, _| window.viewport_size());
        for step in ["j", "j", "right", "right", "right", "left", "left", "left"] {
            ui.keys(step);
            let name = ui.focused();
            let key = name.split_whitespace().next().unwrap().to_owned();
            let card = ui.bounds(&format!("card-{key}"));
            assert!(
                card.top() >= gpui::px(0.)
                    && card.bottom() <= window.height
                    && card.left() >= gpui::px(0.)
                    && card.right() <= window.width,
                "{name} is out of view at {card:?} in {window:?}"
            );
        }
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_closed_invitation_starts_empty_again(pool: PgPool) {
    with_owner(pool, |ui| {
        ui.keys("ctrl-shift-m");
        ui.until("the owner", |ui| ui.shows("ListItem", "Owner"));
        ui.click("people-invite");
        ui.type_text("sam@example.com ");
        assert!(ui.shows("Button", "Remove sam@example.com"));
        ui.click("invite-cancel");
        assert!(ui.shows("Dialog", "Discard this invitation?"));
        ui.press("enter");
        assert!(!ui.shows("Dialog", "Discard this invitation?"));
        assert!(ui.shows("Button", "Remove sam@example.com"), "Cancel first");
        ui.keys("escape");
        ui.confirm();
        assert!(!ui.shows("Dialog", "Invite people"), "{:#?}", ui.nodes());
        assert_eq!(ui.focused(), "Invite people");
        ui.click("people-invite");
        assert!(!ui.shows("Button", "Remove sam@example.com"));
    })
    .await;
}

/// The zone is the window's: a workspace in another one, on another thread, moves no days here.
#[test]
fn each_window_keeps_its_own_time_zone() {
    use super::planning::{follow_zone, now};
    follow_zone("Asia/Karachi");
    std::thread::spawn(|| follow_zone("Pacific/Auckland"))
        .join()
        .unwrap();
    assert_eq!(now().time_zone().iana_name(), Some("Asia/Karachi"));
}

/// A card moved past the first forty of a column is still drawn, and keeps the keys.
#[sqlx::test(migrations = "../../migrations")]
#[cfg_attr(
    not(debug_assertions),
    ignore = "bounds are recorded in debug builds only"
)]
async fn a_card_moved_down_a_long_column_keeps_the_keys(pool: PgPool) {
    with_owner(pool, |ui| {
        new_project(ui, "Website");
        ui.until("the project to be stored", |ui| {
            ui.shows("Button", "New task") && ui.pending() == 0
        });
        ui.bulk_issues("Website", 120);
        ui.root
            .read_with(&ui.app, |root, _| {
                let engine = root.engine();
                let (me, ids) = {
                    let model = engine.model();
                    let ids: Vec<_> = model.issues().map(|i| (i.number, i.id)).collect();
                    (model.me(), ids)
                };
                for (number, id) in ids {
                    let high = number <= 90;
                    let patch = protocol::IssuePatch {
                        assignee: Some(protocol::Assignee::User(me)),
                        priority: Some(if high {
                            domain::Priority::High
                        } else {
                            domain::Priority::None
                        }),
                        ..protocol::IssuePatch::default()
                    };
                    engine
                        .mutate(protocol::Op::UpdateIssue { id, patch })
                        .unwrap();
                }
            })
            .unwrap();
        ui.until("saved", |ui| ui.pending() == 0);
        ui.keys("g m ctrl-b");
        ui.click("work-group");
        ui.click("work-menu-1");
        assert!(ui.shows("Button", "Sort: Priority"), "{:#?}", ui.nodes());
        // Down past every High card of the column, to the first with no priority.
        let drawn = |ui: &mut Ui| {
            ui.nodes()
                .iter()
                .filter(|(role, name)| role == "ListItem" && name.starts_with("WEB-"))
                .count()
        };
        let mut seen = std::collections::HashSet::new();
        for _ in 0..61 {
            ui.keys("j");
            seen.insert(ui.focused());
            assert!(drawn(ui) < 50, "{} cards drawn", drawn(ui));
        }
        assert!(seen.len() > 15, "the keys walk the column: {seen:#?}");
        let last = ui.focused();
        assert!(last.starts_with("WEB-"), "{last}");
        ui.keys("p");
        ui.type_text("urgent");
        ui.keys("enter");
        // It sorts to the top now, still selected, focused and drawn.
        let key = last.split_whitespace().next().unwrap();
        assert!(ui.focused().starts_with(key), "{key}: {}", ui.focused());
        assert!(ui.maybe_bounds(&format!("card-{key}")).is_some());
    })
    .await;
}

/// `Reports.dc.html:107-115, 134-136`: the Cost tab shares out the cost, a legend row under the
/// keyboard names its slice, and Export opens a menu that Esc closes.
#[sqlx::test(migrations = "../../migrations")]
async fn reports_shares_cost_and_exports_from_a_menu(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login"]);
        ui.until("saved", |ui| ui.pending() == 0);
        ui.keys("g r");
        assert!(ui.shows("Tab", "Hours"), "{:#?}", ui.nodes());
        ui.click("reports-tab-cost");
        assert!(
            ui.shows("Group", "Share of cost, nothing logged yet"),
            "{:#?}",
            ui.nodes()
        );
        assert!(ui.shows("ListItem", "Website, 0%, $0"), "{:#?}", ui.nodes());

        ui.click("export-report");
        assert!(ui.shows("Menu", "Export"), "{:#?}", ui.nodes());
        assert_eq!(ui.focused(), "CSV");
        ui.keys("escape");
        assert!(!ui.shows("Menu", "Export"));
        assert_eq!(ui.focused(), "Export", "focus goes back to the button");
        assert!(ui.shows("Region", "Reports"), "Esc closed the menu only");
        ui.press("enter");
        assert!(ui.shows("Menu", "Export"), "Enter opens it too");
        ui.click("export-report");
        assert!(!ui.shows("Menu", "Export"), "the button closes it");

        // CSV asks where to save; Cancel writes nothing and says nothing.
        let folder = std::env::temp_dir().join(format!("loomis-ask-{}", uuid::Uuid::now_v7()));
        std::fs::create_dir_all(&folder).unwrap();
        ui.click("export-report");
        ui.click("reports-export-csv");
        assert!(ui.app.did_prompt_for_new_path());
        ui.app.simulate_new_path_selection(|_| None);
        ui.wait(100);
        assert!(!ui.shows("Alert", "xport"), "{:#?}", ui.nodes());
        ui.click("export-report");
        ui.click("reports-export-csv");
        let chosen = folder.join("mine.csv");
        ui.app.simulate_new_path_selection(|_| Some(chosen.clone()));
        ui.until("the export", |ui| {
            ui.shows("Alert", "Exported mine.csv to ")
        });
        let text = std::fs::read_to_string(&chosen).unwrap();
        assert!(text.starts_with("project,hours,"), "{text}");
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1);
        std::fs::remove_dir_all(&folder).unwrap();
    })
    .await;
}

/// Page up, page down, Home and End move the open page; the sheet's own text while it is open.
#[sqlx::test(migrations = "../../migrations")]
async fn page_keys_scroll_the_open_page(pool: PgPool) {
    use super::{Context, Window, Workspace};
    type Open = fn(&mut Workspace, &mut Window, &mut Context<Workspace>);
    with_owner(pool, |ui| {
        new_project(ui, "Website");
        ui.until("the project to be stored", |ui| {
            ui.shows("Button", "New task") && ui.pending() == 0
        });
        ui.bulk_issues("Website", 120);
        ui.until("saved", |ui| ui.pending() == 0);
        let top = |ui: &mut Ui| {
            ui.root
                .read_with(&ui.app, |this, _| this.list.scroll.logical_scroll_top())
                .unwrap()
                .item_ix
        };
        assert_eq!(top(ui), 0);
        ui.keys("pagedown");
        let paged = top(ui);
        assert!(paged > 3, "a page down: {paged}");
        ui.keys("pageup");
        assert_eq!(top(ui), 0);
        ui.keys("end");
        assert!(top(ui) > paged, "the last rows show");
        ui.keys("home");
        assert_eq!(top(ui), 0);

        let pages: [(&str, Open); 5] = [
            ("backlog", Workspace::open_backlog),
            ("insights", Workspace::open_insights),
            ("reports", Workspace::open_reports),
            ("timesheet", Workspace::open_timesheet),
            ("settings", |this, window, cx| {
                this.open_people(window, cx);
            }),
        ];
        let at = |ui: &mut Ui| {
            let scroll = ui
                .root
                .read_with(&ui.app, |this, _| this.whole_page().unwrap().clone())
                .unwrap();
            (scroll.offset().y, scroll.max_offset().y)
        };
        // Short enough that every one of them is longer than the window.
        ui.cx
            .simulate_resize(gpui::size(gpui::px(1280.), gpui::px(260.)));
        for (name, open) in pages {
            ui.root.update(&mut ui.app, open).unwrap();
            // A report comes from the server first.
            ui.until(name, |ui| at(ui).1 > gpui_kit::px(0.));
            ui.keys("end");
            let (now, most) = at(ui);
            assert_eq!(now, -most, "{name} at its end");
            ui.keys("pageup");
            assert!(at(ui).0 > now, "{name} a page up");
            ui.keys("home");
            assert_eq!(at(ui).0, gpui_kit::px(0.), "{name} back at the top");
        }

        // The page behind a dialog stays still.
        ui.root
            .update(&mut ui.app, Workspace::open_reports)
            .unwrap();
        ui.until("reports", |ui| at(ui).1 > gpui_kit::px(0.));
        ui.keys("ctrl-shift-n");
        for _ in 0..12 {
            if ui.focused() == "Cancel" {
                break;
            }
            ui.keys("tab");
        }
        assert_eq!(ui.focused(), "Cancel");
        ui.keys("end");
        assert_eq!(at(ui).0, gpui_kit::px(0.), "a dialog is open");
        ui.keys("escape");
        // So does the page behind an open menu.
        ui.root
            .update(&mut ui.app, Workspace::open_insights)
            .unwrap();
        ui.until("insights", |ui| at(ui).1 > gpui_kit::px(0.));
        ui.click("insights-period");
        assert!(ui.shows("Menu", "Period"), "{:#?}", ui.nodes());
        ui.keys("end");
        assert_eq!(at(ui).0, gpui_kit::px(0.), "a menu is open");
        ui.keys("escape");
        let sync = |ui: &mut Ui| {
            ui.root
                .update(&mut ui.app, |this, window, cx| {
                    let press = gpui_kit::ClickEvent::default();
                    this.press_title_menu(super::title_bar::Menu::Sync, &press, window, cx);
                })
                .unwrap();
        };
        sync(ui);
        ui.keys("end");
        assert_eq!(at(ui).0, gpui_kit::px(0.), "a title bar menu is open");
        sync(ui);
        // A sheet left open on the task page is hidden here: the page moves, not the sheet.
        ui.keys("escape");
        ui.cx
            .simulate_resize(gpui::size(gpui::px(1280.), gpui::px(800.)));
        ui.keys("j");
        ui.press("enter");
        assert!(
            ui.root
                .read_with(&ui.app, |this, _| this.panel_shown())
                .unwrap()
        );
        ui.cx
            .simulate_resize(gpui::size(gpui::px(1280.), gpui::px(260.)));
        ui.root
            .update(&mut ui.app, Workspace::open_reports)
            .unwrap();
        ui.until("reports again", |ui| at(ui).1 > gpui_kit::px(0.));
        ui.keys("end");
        let reports = ui
            .root
            .read_with(&ui.app, |this, _| {
                this.reports.as_ref().unwrap().scroll.offset().y
            })
            .unwrap();
        assert!(reports < gpui_kit::px(0.), "Reports moves: {reports:?}");
    })
    .await;
}

/// The sidebar's pages and its project tree are one Tab stop each, and the arrows move inside.
#[sqlx::test(migrations = "../../migrations")]
async fn the_sidebar_is_walked_with_tab_and_the_arrows(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login", "Fix logout"]);
        let mut lap: Vec<String> = Vec::new();
        for _ in 0..60 {
            ui.keys("tab");
            let at = ui.focused();
            if lap.first() == Some(&at) {
                break;
            }
            lap.push(at);
        }
        let stops = |names: &[&str]| -> Vec<&String> {
            lap.iter()
                .filter(|at| names.iter().any(|name| at.starts_with(name)))
                .collect()
        };
        let pages = [
            "Home, G",
            "Notifications, G",
            "My tasks",
            "Timesheet, G",
            "Reports, G",
            "Insights, C",
            "Settings, C",
        ];
        assert_eq!(stops(&pages), ["Home, G then H"], "{lap:#?}");
        let between = |from: &str, to: &str| {
            let at = |name: &str| lap.iter().position(|stop| stop == name).unwrap();
            &lap[at(from) + 1..at(to)]
        };
        assert_eq!(between("New project", "Start timer"), ["Website"]);

        let reach = |ui: &mut Ui, name: &str| {
            for _ in 0..60 {
                if ui.focused() == name {
                    return;
                }
                ui.keys("tab");
            }
            panic!("{name} is out of reach");
        };
        reach(ui, "Home, G then H");
        ui.keys("up");
        assert_eq!(ui.focused(), "Home, G then H", "the first stays");
        ui.keys("down down down");
        assert!(ui.focused().starts_with("My tasks"), "{}", ui.focused());
        ui.keys("tab");
        assert_eq!(ui.focused(), "New project", "one Tab leaves the pages");
        ui.keys("shift-tab");
        assert_eq!(ui.focused(), "Home, G then H", "and back in, to the first");

        reach(ui, "Website");
        ui.keys("down");
        assert_eq!(ui.focused(), "Board");
        ui.keys("down");
        assert_eq!(ui.focused(), "Timeline");
        ui.keys("j");
        assert!(
            ui.focused().starts_with("WEB-"),
            "J walks the tasks: {}",
            ui.focused()
        );

        // A click hands the keys back to the page; only the keyboard stays in the tree.
        ui.root
            .update(&mut ui.app, |this, window, cx| {
                this.focus.focus(window, cx);
            })
            .unwrap();
        let project = ui
            .root
            .read_with(&ui.app, |this, _| this.selected.unwrap())
            .unwrap();
        ui.click(&format!("project-{project}"));
        ui.keys("down");
        assert!(ui.focused().starts_with("WEB-"), "{}", ui.focused());

        // A row the arrows reach is scrolled into view, once the page's own has been.
        ui.frame();
        ui.cx
            .simulate_resize(gpui::size(gpui::px(1280.), gpui::px(480.)));
        reach(ui, "Website");
        ui.keys("down down down down down down down down down down down");
        assert_eq!(ui.focused(), "Reports");
        ui.frame();
        let (row, body) = (ui.bounds("tree-Website-reports"), ui.bounds("sidebar-body"));
        assert!(row.bottom() <= body.bottom(), "{row:?} in {body:?}");
        ui.keys("up up up up up up up up up up up");
        ui.frame();
        let row = ui.bounds(&format!("project-{project}"));
        assert!(row.top() >= body.top(), "{row:?} in {body:?}");
    })
    .await;
}

/// A project's pages are reached from the sidebar only: those of the open one are in view, also
/// in a low window with many projects.
#[sqlx::test(migrations = "../../migrations")]
async fn the_sidebar_shows_the_pages_of_the_open_project(pool: PgPool) {
    with_owner(pool, |ui| {
        ui.cx
            .simulate_resize(gpui::size(gpui::px(1280.), gpui::px(760.)));
        for name in ["Alpha", "Bravo", "Charlie", "Website"] {
            new_project(ui, name);
        }
        ui.until("the last one", |ui| ui.shows("TreeItem", "Website"));
        let seen = |ui: &mut Ui, project: &str| {
            ui.frame();
            ui.frame();
            let body = ui.bounds("sidebar-body");
            for page in ["board", "sprints", "docs", "reports"] {
                let row = ui.bounds(&format!("tree-{project}-{page}"));
                let inside = row.top() >= body.top() && row.bottom() <= body.bottom();
                assert!(inside, "{project} {page}: {row:?} in {body:?}");
            }
        };
        // From anywhere, here the project switcher's own keys.
        ui.click("tree-Website-sprints");
        seen(ui, "Website");
        ui.keys("ctrl-1");
        seen(ui, "Alpha");
        // What waits for the person stays in view above them.
        let body = ui.bounds("sidebar-body");
        for page in ["home-entry", "inbox-entry", "chat-entry", "my-issues-entry"] {
            let row = ui.bounds(page);
            assert!(row.bottom() <= body.top(), "{page}: {row:?} over {body:?}");
        }
        // Where the person scrolls to afterwards is theirs.
        ui.cx.simulate_event(gpui::ScrollEvent {
            position: body.center(),
            delta: gpui::ScrollDelta::Pixels(gpui::point(gpui::px(0.), gpui::px(400.))),
            ..Default::default()
        });
        ui.frame();
        let top = ui.bounds("tree-Alpha-board").top();
        ui.click("home-entry");
        ui.frame();
        ui.frame();
        assert_eq!(ui.bounds("tree-Alpha-board").top(), top);
    })
    .await;
}

/// The collapsed sidebar too: its pages are one Tab stop, its projects another.
#[sqlx::test(migrations = "../../migrations")]
async fn the_collapsed_sidebar_is_walked_the_same_way(pool: PgPool) {
    with_owner(pool, |ui| {
        new_project(ui, "Website");
        new_project(ui, "Mobile");
        ui.until("both projects", |ui| {
            ui.shows("TreeItem", "Mobile") && ui.shows("TreeItem", "Website")
        });
        ui.keys("ctrl-\\");
        ui.wait(400);
        ui.frame();
        let mut lap: Vec<String> = Vec::new();
        for _ in 0..60 {
            ui.keys("tab");
            let at = ui.focused();
            if lap.first() == Some(&at) {
                break;
            }
            lap.push(at);
        }
        let at = lap
            .iter()
            .position(|stop| stop.starts_with("Expand sidebar"))
            .unwrap();
        assert_eq!(
            &lap[at + 1..at + 4],
            ["Create task, C", "Home, G then H", "Mobile"],
            "{lap:#?}"
        );
        assert!(!lap[at + 4..].contains(&"Website".to_owned()), "{lap:#?}");

        while ui.focused() != "Home, G then H" {
            ui.keys("tab");
        }
        ui.keys("down");
        assert!(
            ui.focused().starts_with("Notifications"),
            "{}",
            ui.focused()
        );
        ui.keys("up up");
        assert_eq!(ui.focused(), "Home, G then H");
        ui.keys("tab");
        assert_eq!(ui.focused(), "Mobile", "the open project");
        ui.keys("down");
        ui.keys("up");
        let first = ui.focused();
        ui.keys("down");
        assert_ne!(ui.focused(), first, "the arrows move between projects");
        ui.click("rail-project-Website");
        assert_ne!(ui.focused(), "Website", "a click leaves the sidebar");
    })
    .await;
}

/// The Inbox's rows are one Tab stop: the focused one, else the chosen one, else the first.
#[sqlx::test(migrations = "../../migrations")]
async fn inbox_rows_are_one_tab_stop(pool: PgPool) {
    let world = World::start(pool).await;
    let (first, second) = (
        world.token(world.owner).await,
        world.token(world.owner).await,
    );
    let (server, workspace, owner) = (world.server, world.workspace, world.owner);
    let runtime = tokio::runtime::Handle::current();
    tokio::task::spawn_blocking(move || {
        let ui = &mut Ui::open(server, workspace, owner, &first);
        list_with(ui, &["Fix login", "Fix logout", "Fix signup"]);
        ui.until("saved", |ui| ui.pending() == 0);
        runtime.block_on(world.notify(owner));
        let ui = &mut Ui::open(server, workspace, owner, &second);
        ui.until("the tasks", |ui| ui.shows("ListItem", "Fix login"));
        ui.keys("g i");
        ui.until("the rows", |ui| ui.maybe_bounds("inbox-item-3").is_some());
        ui.keys("j");
        let chosen = ui.focused();
        assert!(chosen.contains("WEB-"), "{chosen}");
        let mut rows = Vec::new();
        for _ in 0..60 {
            ui.keys("tab");
            let at = ui.focused();
            if at.contains(" WEB-") && at.contains("assigned") {
                rows.push(at);
            }
        }
        assert!(!rows.is_empty(), "the rows are reachable");
        assert!(rows.iter().all(|at| *at == rows[0]), "{rows:#?}");
    })
    .await
    .unwrap();
}

/// A long Inbox or task list pages back from its end by one view, not to the top.
#[sqlx::test(migrations = "../../migrations")]
async fn long_lists_page_back_from_their_end(pool: PgPool) {
    let world = World::start(pool).await;
    let (first, second) = (
        world.token(world.owner).await,
        world.token(world.owner).await,
    );
    let (server, workspace, owner) = (world.server, world.workspace, world.owner);
    let runtime = tokio::runtime::Handle::current();
    tokio::task::spawn_blocking(move || {
        let ui = &mut Ui::open(server, workspace, owner, &first);
        new_project(ui, "Website");
        ui.until("the project to be stored", |ui| {
            ui.shows("Button", "New task") && ui.pending() == 0
        });
        ui.until("saved", |ui| ui.pending() == 0);
        runtime.block_on(async {
            world.seed_issues("WEB", 100).await;
            world.notify(owner).await;
        });
        let ui = &mut Ui::open(server, workspace, owner, &second);
        ui.until("the tasks", |ui| ui.shows("ListItem", "Card "));
        ui.keys("g i");
        ui.until("the rows", |ui| ui.shows("Tab", "All, 100"));
        let top = |ui: &mut Ui| {
            ui.root
                .read_with(&ui.app, |this, _| {
                    let inbox = this.inbox.as_ref().unwrap();
                    inbox.scroll.logical_scroll_top().item_ix
                })
                .unwrap()
        };
        ui.keys("pagedown");
        let view = top(ui);
        assert!(view > 2, "{view}");
        ui.keys("end");
        ui.keys("pagedown");
        ui.keys("pageup");
        let back = top(ui);
        assert!(
            back > 100 - 4 * view,
            "one view back: {back}, a view is {view}"
        );
        // Far from the chosen row, Tab still reaches the rows on screen.
        let reached = |ui: &mut Ui, holds: &str| {
            (0..60).any(|_| {
                ui.keys("tab");
                ui.focused().contains(holds)
            })
        };
        assert!(reached(ui, "assigned WEB-"), "the Inbox's rows");
        ui.keys("shift-tab");
        assert!(!ui.focused().contains("assigned WEB-"), "{}", ui.focused());
        ui.keys("home end");
        ui.keys("tab");
        assert!(
            ui.focused().contains("assigned WEB-"),
            "the next Tab after End: {}",
            ui.focused()
        );
        // The task list draws only the rows in view too.
        ui.keys("escape");
        let top = |ui: &mut Ui| {
            ui.root
                .read_with(&ui.app, |this, _| {
                    this.list.scroll.logical_scroll_top().item_ix
                })
                .unwrap()
        };
        ui.keys("pagedown");
        let view = top(ui);
        assert!(view > 2, "{view}");
        ui.keys("end");
        let end = top(ui);
        ui.keys("pageup");
        let back = top(ui);
        assert!(
            back < end && back + 2 * view > end,
            "one view back from {end}: {back}, a view is {view}"
        );
        assert!(reached(ui, "WEB-"), "the task list's rows");
        ui.keys("shift-tab");
        assert!(!ui.focused().contains("WEB-"), "{}", ui.focused());
        ui.keys("home end");
        ui.keys("tab");
        assert!(
            ui.focused().contains("WEB-"),
            "the next Tab after End: {}",
            ui.focused()
        );
    })
    .await
    .unwrap();
}

/// One press on another button swaps the menus; one on the open menu's own button closes it.
#[sqlx::test(migrations = "../../migrations")]
async fn a_press_on_another_button_swaps_the_menus_of_a_page(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login"]);
        ui.root
            .update(&mut ui.app, super::Workspace::open_backlog)
            .unwrap();
        ui.click("backlog-add");
        ui.click("backlog-sort");
        assert!(ui.shows("Menu", "Sort by"), "{:#?}", ui.nodes());
        ui.click("backlog-new-kind");
        assert!(!ui.shows("Menu", "Sort by"));
        assert!(ui.shows("Menu", "Type"), "{:#?}", ui.nodes());
        ui.click("backlog-new-kind");
        assert!(!ui.shows("Menu", "Type"), "its own button closes it");
    })
    .await;
}

/// Lost work is not a passing message: the strip stays until it is dismissed.
#[sqlx::test(migrations = "../../migrations")]
async fn changes_that_could_not_be_read_stay_on_the_page(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login"]);
        ui.until("saved", |ui| ui.pending() == 0);
        assert!(!ui.shows("Status", "Some changes from last time"));
        ui.root
            .update(&mut ui.app, |this, _, cx| {
                this.lost = true;
                cx.notify();
            })
            .unwrap();
        ui.wait(5_000);
        assert!(
            ui.shows("Status", "Some changes from last time could not be read"),
            "{:#?}",
            ui.nodes()
        );
        ui.click("strip-lost");
        assert!(!ui.shows("Status", "Some changes from last time"));
        ui.keys("j");
        assert!(ui.focused().starts_with("WEB-1"), "{}", ui.focused());
    })
    .await;
}

/// People's hours are for who may see them: they go the moment the role does.
#[sqlx::test(migrations = "../../migrations")]
#[cfg_attr(
    not(debug_assertions),
    ignore = "element bounds are recorded in debug builds only"
)]
async fn an_open_report_follows_the_role(pool: PgPool) {
    let world = World::start(pool).await;
    let bob = world.member("admin").await;
    let (owners, bobs) = (world.token(world.owner).await, world.token(bob).await);
    let (server, workspace, owner) = (world.server, world.workspace, world.owner);
    let runtime = tokio::runtime::Handle::current();
    tokio::task::spawn_blocking(move || {
        let a = &mut Ui::open(server, workspace, owner, &owners);
        list_with(a, &["Fix login"]);
        a.keys("escape j shift-t");
        a.type_text("2h");
        a.keys("enter");
        a.until("saved", |ui| ui.pending() == 0);
        runtime.block_on(world.join_projects(bob, "member"));
        let b = &mut Ui::open(server, workspace, bob, &bobs);
        b.until("the tasks", |ui| ui.shows("ListItem", "Fix login"));
        b.keys("g r");
        b.click("report-row-0");
        b.until("who worked on it", |ui| ui.shows("ListItem", "ada, 2 h"));

        let role = a
            .root
            .read_with(&a.app, |root, _| {
                let model = root.engine().model();
                let roles = model.roles().into_iter();
                let mut plain = roles.filter(|role| role.kind == domain::RoleKind::Member);
                plain.next().unwrap().id
            })
            .unwrap();
        let send = |ui: &mut Ui, op: protocol::Op| {
            ui.root
                .read_with(&ui.app, |root, _| {
                    root.engine().mutate(op).unwrap();
                })
                .unwrap();
            ui.until("saved", |ui| ui.pending() == 0);
        };
        send(a, protocol::Op::AssignRole { user: bob, role });
        b.until("the hours of others to go", |ui| {
            !ui.shows("ListItem", "ada, 2 h")
        });
        assert!(b.shows("Image", "Hours burn: 2h"), "{:#?}", b.nodes());
        assert!(!b.shows("Button", "Project dates"), "{:#?}", b.nodes());
    })
    .await
    .unwrap();
}

/// The first row's cell of a day of this week that is not today, and the day's place.
fn free_day() -> (String, usize) {
    let today = super::planning::today();
    let at = usize::from(today == domain::week_start(today));
    (format!("sheet-cell-0-{at}"), at)
}

/// Gives the first task the timesheet's Add a task offers a row.
fn add_sheet_row(ui: &mut Ui) {
    ui.click("sheet-add");
    assert!(ui.shows("Menu", "Add a task"), "{:#?}", ui.nodes());
    ui.click("sheet-task-0");
}

/// Two tasks of the owner's, "Write docs" the newer, and the timesheet open with a row for each.
fn sheet_of_two(ui: &mut Ui) {
    list_with(ui, &["Fix login", "Write docs"]);
    ui.until("saved", |ui| ui.pending() == 0);
    for _ in 0..2 {
        ui.keys("j");
        mine_due(ui, None);
    }
    ui.keys("g t");
    add_sheet_row(ui);
    add_sheet_row(ui);
}

#[sqlx::test(migrations = "../../migrations")]
async fn timesheet_cells_are_typed_in_by_the_keys(pool: PgPool) {
    with_owner(pool, |ui| {
        sheet_of_two(ui);
        let rows = ui.items_in("Tasks this week");
        assert_eq!(rows.len(), 2, "{:#?}", ui.nodes());
        let (first, at) = free_day();
        let second = format!("sheet-cell-1-{at}");

        // Enter saves and goes down; Up comes back; the last row's Enter leaves the grid.
        ui.click(&first);
        ui.type_text("1:30");
        ui.keys("enter");
        let below = ui.focused();
        ui.type_text("90m");
        ui.keys("up");
        assert_ne!(ui.focused(), below, "Up goes to the row above");
        ui.keys("down");
        assert_eq!(ui.focused(), below);
        ui.keys("enter");
        assert_eq!(ui.focused(), "Timesheet");
        assert!(ui.shows("Group", "Logged, 3h 00m"), "{:#?}", ui.nodes());

        // Esc puts the cell back, then leaves it; the page stays.
        ui.click(&first);
        ui.type_text("9");
        ui.keys("escape");
        assert_ne!(ui.focused(), "Timesheet");
        ui.keys("escape");
        assert_eq!(ui.focused(), "Timesheet");
        assert!(ui.shows("Group", "Logged, 3h 00m"), "{:#?}", ui.nodes());

        // What is no time is said and dropped.
        ui.click(&first);
        ui.type_text("soon");
        ui.keys("enter");
        assert!(ui.shows("Alert", "Type a time like 1:30, 1.5 or 90m"));
        assert!(ui.shows("Group", "Logged, 3h 00m"), "{:#?}", ui.nodes());

        // Leaving by the mouse saves too, and clearing a cell removes its time.
        ui.keys("escape");
        assert_eq!(ui.focused(), "Timesheet");
        ui.click(&second);
        ui.type_text("2h");
        ui.click("sheet-log-note");
        assert_eq!(ui.focused(), "Note");
        assert!(ui.shows("Group", "Logged, 3h 30m"), "{:#?}", ui.nodes());
        ui.click(&second);
        ui.keys("backspace enter");
        assert!(ui.shows("Group", "Logged, 1h 30m"), "{:#?}", ui.nodes());
        ui.until("saved", |ui| ui.pending() == 0);
        assert!(ui.shows("Group", "Logged, 1h 30m"), "{:#?}", ui.nodes());
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn timesheet_rows_come_and_go(pool: PgPool) {
    with_owner(pool, |ui| {
        sheet_of_two(ui);
        ui.click("sheet-add");
        assert!(
            ui.shows("Alert", "No other task is assigned to you"),
            "{:#?}",
            ui.nodes()
        );
        let (cell, _) = free_day();
        ui.click(&cell);
        ui.type_text("1");
        ui.keys("enter escape");
        assert!(ui.shows("Group", "Logged, 1h 00m"), "{:#?}", ui.nodes());
        ui.click("sheet-remove-0");
        ui.confirm();
        assert!(
            ui.shows("Alert", "removed from this week"),
            "{:#?}",
            ui.nodes()
        );
        assert_eq!(ui.items_in("Tasks this week").len(), 1);
        assert!(ui.shows("Group", "Logged, 0h 00m"));
        ui.keys("ctrl-z");
        assert_eq!(ui.items_in("Tasks this week").len(), 2);
        assert!(ui.shows("Group", "Logged, 1h 00m"), "{:#?}", ui.nodes());

        // Last week's tasks come along, without their time.
        ui.click("sheet-previous");
        assert_eq!(ui.items_in("Tasks this week").len(), 0);
        ui.click("sheet-copy");
        assert!(ui.shows("Alert", "Nothing was logged last week"));
        add_sheet_row(ui);
        add_sheet_row(ui);
        for cell in ["sheet-cell-0-2", "sheet-cell-1-2"] {
            ui.click(cell);
            ui.type_text("2");
        }
        ui.click("sheet-next");
        assert_eq!(ui.items_in("Tasks this week").len(), 1);
        ui.click("sheet-copy");
        assert!(
            ui.shows("Alert", "1 task added from last week"),
            "{:#?}",
            ui.nodes()
        );
        assert_eq!(ui.items_in("Tasks this week").len(), 2);
        assert!(ui.shows("Group", "Logged, 1h 00m"));
        ui.click("sheet-copy");
        assert!(ui.shows("Alert", "All of last week’s tasks are already here"));
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn timesheet_logs_a_line_from_its_bar(pool: PgPool) {
    with_owner(pool, |ui| {
        sheet_of_two(ui);
        ui.click("sheet-log-task");
        assert!(ui.shows("Menu", "Task"), "{:#?}", ui.nodes());
        ui.keys("escape");
        assert!(!ui.shows("Menu", "Task"));
        assert!(ui.focused().starts_with("Task, "), "{}", ui.focused());
        ui.click("sheet-log-task");
        ui.keys("down");
        let picked = ui.focused();
        ui.press("enter");
        assert!(ui.shows("Button", &format!("Task, {picked}")));

        ui.click("sheet-log-day");
        ui.click("sheet-pick-day-2");
        assert!(ui.shows("Button", "Day, Wednesday"), "{:#?}", ui.nodes());

        ui.click("sheet-log-note");
        ui.type_text("Pairing");
        ui.keys("enter");
        assert!(ui.shows("Alert", "Type how long it took"));
        ui.click("sheet-log-time");
        ui.type_text("45m");
        ui.keys("enter");
        assert!(
            ui.shows("Alert", "Logged 0h 45m on Wednesday"),
            "{:#?}",
            ui.nodes()
        );
        assert!(ui.shows("ListItem", &format!("{picked}, WEB-")));
        assert!(ui.shows("Group", "Logged, 0h 45m"));
        ui.keys("enter");
        assert!(
            ui.shows("Alert", "Type how long it took"),
            "the bar is empty again"
        );
        ui.until("saved", |ui| ui.pending() == 0);
        assert!(ui.shows("Group", "Logged, 0h 45m"));
    })
    .await;
}

/// A timer's entry of 75 minutes on this week's Monday, and a colleague's submitted week.
async fn seed_sheet(world: &World, colleague: domain::UserId) {
    let monday = domain::week_start(super::planning::today()).to_string();
    let mut tx = world.pool.begin().await.unwrap();
    sqlx::query("SELECT set_config('app.workspace_id', $1, true)")
        .bind(world.workspace.to_string())
        .execute(&mut *tx)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO time_entries (id, workspace_id, project_id, issue_id, user_id, work_date, \
         started_at, ended_at, minutes, source) \
         SELECT gen_random_uuid(), workspace_id, project_id, id, $1, $2::text::date, \
         $2::text::date + interval '9 hours', $2::text::date + interval '10 hours 15 minutes', \
         75, 'timer' FROM issues",
    )
    .bind(world.owner.as_uuid())
    .bind(&monday)
    .execute(&mut *tx)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO week_approvals (workspace_id, user_id, week_start, status) \
         VALUES ($1, $2, $3::text::date, 'submitted')",
    )
    .bind(world.workspace.as_uuid())
    .bind(colleague.as_uuid())
    .bind(&monday)
    .execute(&mut *tx)
    .await
    .unwrap();
    tx.commit().await.unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn timesheet_changes_a_calendar_entry_and_decides_a_week(pool: PgPool) {
    let world = World::start(pool).await;
    let colleague = world.member("member").await;
    let (first, second) = (
        world.token(world.owner).await,
        world.token(world.owner).await,
    );
    let (server, workspace, owner) = (world.server, world.workspace, world.owner);
    let runtime = tokio::runtime::Handle::current();
    tokio::task::spawn_blocking(move || {
        {
            let ui = &mut Ui::open(server, workspace, owner, &first);
            list_with(ui, &["Fix login"]);
            ui.until("saved", |ui| ui.pending() == 0);
        }
        runtime.block_on(seed_sheet(&world, colleague));
        let ui = &mut Ui::open(server, workspace, owner, &second);
        ui.until("the entry", |ui| {
            ui.root
                .read_with(&ui.app, |root, _| {
                    root.engine().model().my_entries().count()
                })
                .unwrap()
                == 1
        });
        ui.keys("g t");
        ui.click("sheet-tab-calendar");
        assert!(
            ui.shows("Button", "Fix login, Monday "),
            "{:#?}",
            ui.nodes()
        );
        let monday = domain::week_start(super::planning::today()).to_string();
        let start: jiff::Timestamp = format!("{monday}T09:00:00Z").parse().unwrap();
        let clock = super::planning::clock_at(start.as_millisecond());
        let start = domain::parse_clock(&clock).unwrap();
        let entry = format!("sheet-entry-0-{start}");

        // The keys bring it into sight, whatever time it is now.
        ui.keys("down");
        assert!(ui.focused().starts_with("Fix login, Monday "));
        ui.click(&entry);
        assert!(ui.shows("Dialog", "Fix login"), "{:#?}", ui.nodes());
        assert_eq!(ui.focused(), "Start");
        ui.click("sheet-entry-length");
        ui.keys("ctrl-a");
        ui.type_text("1:30");
        ui.click("sheet-entry-billable");
        ui.click("sheet-entry-save");
        assert!(ui.shows("Alert", "Entry updated"), "{:#?}", ui.nodes());
        assert!(ui.shows("Group", "Logged, 1h 30m"));
        assert!(ui.shows("Group", "Billable, 0h 00m"), "{:#?}", ui.nodes());
        assert!(!ui.shows("Dialog", "Fix login"));
        ui.click(&entry);
        ui.click("sheet-entry-length");
        ui.keys("ctrl-a");
        ui.type_text("lots");
        ui.keys("enter");
        assert!(
            ui.shows("Alert", "Type how long it took"),
            "{:#?}",
            ui.nodes()
        );
        ui.keys("escape");
        assert!(!ui.shows("Dialog", "Fix login"), "Esc drops what was typed");
        assert!(ui.shows("Group", "Logged, 1h 30m"));
        assert!(ui.focused().starts_with("Fix login, Monday "));
        ui.click(&entry);
        ui.click("sheet-entry-delete");
        ui.confirm();
        assert!(ui.shows("Alert", "Entry deleted"));
        assert!(!ui.shows("Button", "Fix login, Monday "));
        ui.keys("ctrl-z");
        assert!(
            ui.shows("Button", "Fix login, Monday "),
            "{:#?}",
            ui.nodes()
        );
        ui.until("saved", |ui| ui.pending() == 0);

        assert!(ui.shows("Tab", "Team approvals, 1 waiting"));
        ui.click("sheet-tab-approvals");
        assert!(ui.shows("ListItem", ", Submitted"), "{:#?}", ui.nodes());
        ui.click("sheet-approve-0");
        assert!(
            ui.shows("Alert", "Approved member’s week"),
            "{:#?}",
            ui.nodes()
        );
        ui.until("the decision", |ui| ui.shows("ListItem", ", Approved"));
        assert!(!ui.shows("Button", "Approve, "), "decided once");
        assert!(ui.shows("Tab", "Team approvals, 0 waiting"));
    })
    .await
    .unwrap();
}

/// The owner's Timesheet on its Calendar tab, with a timer's entry of 75 minutes from 9:00 UTC on
/// Monday, focused.
async fn with_calendar(pool: PgPool, test: impl FnOnce(&mut Ui, u16) + Send + 'static) {
    let world = World::start(pool).await;
    let colleague = world.member("member").await;
    let (first, second) = (
        world.token(world.owner).await,
        world.token(world.owner).await,
    );
    let (server, workspace, owner) = (world.server, world.workspace, world.owner);
    let runtime = tokio::runtime::Handle::current();
    tokio::task::spawn_blocking(move || {
        {
            let ui = &mut Ui::open(server, workspace, owner, &first);
            list_with(ui, &["Fix login"]);
            ui.until("saved", |ui| ui.pending() == 0);
        }
        runtime.block_on(seed_sheet(&world, colleague));
        let ui = &mut Ui::open(server, workspace, owner, &second);
        ui.until("the entry", |ui| !entries(ui).is_empty());
        ui.keys("g t");
        ui.click("sheet-tab-calendar");
        ui.keys("down");
        assert!(ui.focused().starts_with("Fix login, Monday "));
        let start = entries(ui)[0].1.unwrap();
        test(ui, start);
        ui.until("saved", |ui| ui.pending() == 0);
    })
    .await
    .unwrap();
}

/// Your entries: day (0 for this week's Monday), start in minutes after midnight, and length.
fn entries(ui: &mut Ui) -> Vec<(i32, Option<u16>, u16)> {
    let monday = domain::week_start(super::planning::today());
    let mut entries: Vec<_> = ui
        .root
        .read_with(&ui.app, |root, _| {
            let model = root.engine().model();
            model
                .my_entries()
                .map(|e| {
                    let start = e.started_ms.and_then(super::planning::minute_of_day);
                    (e.day.days() - monday.days(), start, e.minutes)
                })
                .collect()
        })
        .unwrap();
    entries.sort_unstable();
    entries
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_calendar_moves_and_stretches_an_entry_by_dragging(pool: PgPool) {
    with_calendar(pool, |ui, start| {
        use gpui::{point, px};
        let entry = format!("sheet-entry-0-{start}");
        let hour = px(72.);
        let at = ui.bounds(&entry).center();

        ui.hold(at, point(at.x, at.y + hour));
        assert!(
            ui.shows("Label", " · 1h 15m"),
            "a live label: {:#?}",
            ui.nodes()
        );
        ui.keys("escape");
        ui.release(point(at.x, at.y + hour));
        assert_eq!(entries(ui), [(0, Some(start), 75)], "Esc puts it back");
        assert!(ui.shows("Region", "Timesheet"), "and the page stays");

        ui.drag(at, point(at.x, at.y + hour + px(3.)));
        assert_eq!(entries(ui), [(0, Some(start + 60), 75)]);
        assert!(ui.shows("Alert", "Moved to Monday, "), "{:#?}", ui.nodes());
        ui.keys("ctrl-z");
        assert_eq!(entries(ui), [(0, Some(start), 75)]);

        let column = ui.bounds("sheet-day-1").center().x;
        let at = ui.bounds(&entry).center();
        ui.drag(at, point(column, at.y));
        assert_eq!(entries(ui), [(1, Some(start), 75)]);
        ui.until("saved", |ui| ui.pending() == 0);

        let edge = ui.bounds(&format!("sheet-edge-1-{start}")).center();
        ui.drag(edge, point(edge.x, edge.y + px(36.)));
        assert_eq!(entries(ui), [(1, Some(start), 105)]);
        assert!(ui.shows("Alert", "Now 1h 45m"), "{:#?}", ui.nodes());
        let edge = ui.bounds(&format!("sheet-edge-1-{start}")).center();
        ui.drag(edge, point(edge.x, edge.y - hour * 4.));
        assert_eq!(
            entries(ui),
            [(1, Some(start), 15)],
            "never shorter than a step"
        );
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_calendar_logs_time_on_the_hours_drawn(pool: PgPool) {
    with_calendar(pool, |ui, start| {
        use gpui::{point, px};
        let below = ui.bounds(&format!("sheet-entry-0-{start}"));
        let from = point(below.center().x, below.bottom() + px(20.));
        ui.drag(from, point(from.x, from.y + px(72.)));
        assert!(
            ui.shows("Dialog", "Log time on Monday, "),
            "{:#?}",
            ui.nodes()
        );
        assert_eq!(ui.focused(), "Note");
        ui.type_text("Pairing");
        ui.keys("enter");
        assert!(
            ui.shows("Alert", "Logged 1h 15m on Monday"),
            "{:#?}",
            ui.nodes()
        );
        // 20 px under the entry's end is 17 minutes on: the step from a quarter past it.
        assert_eq!(
            entries(ui),
            [(0, Some(start), 75), (0, Some(start + 90), 75)]
        );
        ui.keys("ctrl-z");
        assert_eq!(entries(ui), [(0, Some(start), 75)], "Undo takes it off");

        let at = point(from.x, from.y);
        ui.drag(at, point(at.x, at.y + px(40.)));
        assert!(ui.shows("Dialog", "Log time on"));
        ui.keys("escape");
        assert!(!ui.shows("Dialog", "Log time on"));
        assert_eq!(entries(ui).len(), 1);
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_calendar_works_by_the_keys(pool: PgPool) {
    with_calendar(pool, |ui, start| {
        ui.keys("ctrl-down");
        assert_eq!(entries(ui), [(0, Some(start + 15), 75)]);
        ui.keys("ctrl-up ctrl-up");
        assert_eq!(entries(ui), [(0, Some(start - 15), 75)]);
        ui.keys("ctrl-right");
        assert_eq!(entries(ui), [(1, Some(start - 15), 75)]);
        assert!(
            ui.focused().starts_with("Fix login, Tuesday "),
            "it keeps the keys"
        );
        ui.keys("shift-down");
        assert_eq!(entries(ui), [(1, Some(start - 15), 90)]);
        ui.keys("shift-up shift-up");
        assert_eq!(entries(ui), [(1, Some(start - 15), 60)]);
        ui.press("enter");
        assert!(ui.shows("Dialog", "Fix login"), "{:#?}", ui.nodes());
        ui.keys("escape");

        // Typed on Tuesday in the log bar: no start, so it waits in the strip over the hours.
        ui.click("sheet-log-day");
        ui.click("sheet-pick-day-1");
        ui.click("sheet-log-time");
        ui.type_text("0:30");
        ui.keys("enter");
        assert!(ui.shows("Group", "Any time"), "{:#?}", ui.nodes());
        assert_eq!(entries(ui), [(1, None, 30), (1, Some(start - 15), 60)]);
        ui.keys("escape");
        ui.keys("down");
        assert!(ui.focused().contains("any time"), "{}", ui.focused());
        ui.keys("down");
        assert!(ui.focused().starts_with("Fix login, Tuesday "));
        ui.keys("up ctrl-down");
        assert_eq!(entries(ui), [(1, Some(start - 15), 60), (1, Some(540), 30)]);
        assert!(!ui.shows("Group", "Any time"));
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_entry_without_a_start_is_dragged_into_the_hours(pool: PgPool) {
    with_calendar(pool, |ui, start| {
        use gpui::point;
        ui.click("sheet-log-day");
        ui.click("sheet-pick-day-1");
        ui.click("sheet-log-time");
        ui.type_text("0:45");
        ui.keys("enter escape");
        let chip = ui.bounds("sheet-loose-1-45").center();
        let target = ui.bounds(&format!("sheet-entry-0-{start}")).origin;
        let column = ui.bounds("sheet-day-2").center().x;
        ui.drag(chip, point(column, target.y));
        let entries = entries(ui);
        assert_eq!(entries.len(), 2);
        let (day, at, minutes) = entries[1];
        assert_eq!((day, minutes), (2, 45));
        assert!(at.unwrap().abs_diff(start) <= 15, "{at:?}");
        assert!(ui.maybe_bounds("sheet-any-time").is_none());
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_submitted_week_stands_still_on_the_calendar(pool: PgPool) {
    with_calendar(pool, |ui, start| {
        use gpui::{point, px};
        ui.click("sheet-submit");
        let entry = format!("sheet-entry-0-{start}");
        let at = ui.bounds(&entry).center();
        ui.drag(at, point(at.x, at.y + px(72.)));
        ui.click(&entry);
        assert_eq!(entries(ui), [(0, Some(start), 75)]);
        assert!(!ui.shows("Dialog", "Fix login"));
        ui.drag(point(at.x, at.y + px(90.)), point(at.x, at.y + px(150.)));
        assert!(!ui.shows("Dialog", "Log time on"));
    })
    .await;
}

#[test]
fn a_sprint_names_its_days_as_the_design_does() {
    use super::sprints::dates;
    let day = |y, m, d| domain::Day::from_ymd(y, m, d).unwrap();
    assert_eq!(
        dates(day(2026, 12, 7), day(2026, 12, 20)),
        "Dec 7 \u{2013} 20"
    );
    assert_eq!(
        dates(day(2026, 12, 21), day(2027, 1, 3)),
        "Dec 21 \u{2013} Jan 3"
    );
}

/// A sprint says it when the time of a task due today has passed, as every other list does.
#[sqlx::test(migrations = "../../migrations")]
async fn a_sprint_shows_a_passed_time_as_overdue(pool: PgPool) {
    with_owner(pool, |ui| {
        sprint_with_one_task(ui);
        let today = super::planning::today();
        ui.root
            .update(&mut ui.cx, |this, _, cx| {
                let id = this
                    .engine()
                    .model()
                    .issues()
                    .find(|issue| issue.number == 1)
                    .unwrap()
                    .id;
                let patch = protocol::IssuePatch {
                    due: Some(protocol::Set::To(today)),
                    due_minute: Some(protocol::Set::To(0)),
                    ..Default::default()
                };
                this.edit(vec![protocol::Op::UpdateIssue { id, patch }], cx);
            })
            .unwrap();
        ui.until("saved", |ui| ui.pending() == 0);
        ui.frame();
        let says = ui.nodes();
        assert!(
            says.iter()
                .any(|node| format!("{node:?}").contains("Due Overdue")),
            "{says:?}"
        );
    })
    .await;
}

/// "Fix login" in a sprint that started today, "Write docs" in the backlog, Sprints open.
/// Creates a sprint on the Backlog page and starts it: two weeks from today.
fn run_sprint(ui: &mut Ui) {
    ui.click("sprint-new");
    ui.until("the sprint's number", |ui| ui.shows("Group", "Sprint 1"));
    ui.click("backlog-start");
    assert!(ui.shows("Dialog", "Start Sprint 1"), "{:#?}", ui.nodes());
    ui.click("start-confirm");
    assert!(
        ui.shows("Alert", "Sprint 1 started today with "),
        "{:#?}",
        ui.nodes()
    );
    ui.until("saved", |ui| ui.pending() == 0);
}

fn sprint_with_one_task(ui: &mut Ui) {
    list_with(ui, &["Fix login", "Write docs"]);
    ui.until("saved", |ui| ui.pending() == 0);
    ui.keys("g b");
    run_sprint(ui);
    ui.click("plan-WEB-1");
    ui.until("saved", |ui| ui.pending() == 0);
    ui.keys("g s");
    ui.until("the task", |ui| ui.shows("Row", "WEB-1 Fix login"));
}

#[sqlx::test(migrations = "../../migrations")]
async fn sprints_adds_from_the_backlog_and_moves_tasks_between_groups(pool: PgPool) {
    with_owner(pool, |ui| {
        sprint_with_one_task(ui);
        ui.click("sprints-add");
        assert!(
            ui.shows("Menu", "Add from the backlog"),
            "{:#?}",
            ui.nodes()
        );
        assert!(ui.shows(
            "MenuItem",
            "Write docs, WEB-2 \u{b7} No estimate \u{b7} Backlog"
        ));
        assert!(!ui.shows("MenuItem", "Fix login"), "it is in the sprint");
        ui.keys("escape");
        assert!(!ui.shows("Menu", "Add from the backlog"));
        assert!(ui.shows("Region", "Sprints"), "only the menu closes");

        // The group's own button adds into that group.
        ui.click("sprints-add-0");
        ui.press("enter");
        ui.until("the task", |ui| ui.shows("RowGroup", "In progress, 1"));
        assert!(
            ui.shows("Alert", "WEB-2 added to Sprint 1"),
            "{:#?}",
            ui.nodes()
        );
        ui.until("saved", |ui| ui.pending() == 0);
        assert!(ui.shows("RowGroup", "To do, 1"));

        let from = ui.bounds("sprints-WEB-1").center();
        let to = ui.bounds("sprints-group-1").center();
        ui.drag(from, to);
        ui.until("the move", |ui| ui.shows("RowGroup", "In review, 1"));
        assert!(ui.shows("Alert", "WEB-1 moved to In review"));
        assert!(ui.shows("RowGroup", "To do, 0"));
        ui.until("saved", |ui| ui.pending() == 0);

        ui.click("sprints-fold-0");
        assert!(!ui.shows("Row", "WEB-2"), "folded away");
        ui.click("sprints-fold-0");
        assert!(ui.shows("Row", "WEB-2"));

        ui.click("sprints-search");
        ui.type_text("login");
        assert!(ui.shows("Row", "WEB-1"));
        assert!(!ui.shows("Row", "WEB-2"));
        ui.type_text(" nowhere");
        assert!(ui.shows("Label", "Nothing here"), "{:#?}", ui.nodes());
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn sprints_works_by_keyboard_and_filters_to_one_person(pool: PgPool) {
    with_owner(pool, |ui| {
        sprint_with_one_task(ui);
        ui.keys("j");
        assert!(
            ui.focused().starts_with("WEB-1 Fix login"),
            "{}",
            ui.focused()
        );

        ui.keys("x");
        assert!(ui.shows("Status", "1 selected"), "{:#?}", ui.nodes());
        ui.keys("escape");
        assert!(!ui.shows("Status", "1 selected"));
        assert!(ui.shows("Region", "Sprints"), "only the picks go");

        ui.keys("j shift-e");
        ui.until("the estimate picker", |ui| ui.shows("ListBox", "Estimate"));
        ui.type_text("5");
        ui.press("enter");
        ui.until("the estimate", |ui| ui.shows("Button", "5 points"));
        ui.until("saved", |ui| ui.pending() == 0);
        assert!(ui.shows("Group", "Progress, 0%, 0 of 5 pts"));

        ui.keys("t");
        ui.until("the timer", |ui| {
            ui.shows("Alert", "Timer started on WEB-1")
        });
        ui.until("saved", |ui| ui.pending() == 0);
        ui.keys("t");
        ui.until("the stop", |ui| {
            ui.shows("Alert", "Stopped the timer on WEB-1")
        });

        ui.click("sprints-insights");
        // Mine alone, from Team load and from the toolbar.
        let root = ui.root;
        root.update(&mut ui.app, |root, _, cx| {
            let (me, issue) = {
                let model = root.engine.model();
                let issue = model.issues().find(|issue| issue.title == "Fix login");
                (model.me(), issue.map(|issue| issue.id).unwrap())
            };
            let patch = protocol::IssuePatch {
                assignee: Some(protocol::Assignee::User(me)),
                ..protocol::IssuePatch::default()
            };
            root.edit(vec![protocol::Op::UpdateIssue { id: issue, patch }], cx);
        })
        .unwrap();
        ui.until("the person", |ui| ui.shows("Button", "ada, 0 of 5 pts"));
        ui.click("sprints-person-0");
        assert!(ui.shows("Row", "WEB-1"));
        ui.click("sprints-everyone");
        assert!(ui.shows("Menu", "Show tasks for"), "{:#?}", ui.nodes());
        ui.press("enter");
        assert!(!ui.shows("Menu", "Show tasks for"));
        assert!(ui.shows("Row", "WEB-1"));

        ui.click("sprints-WEB-1");
        ui.until("the task", |ui| ui.shows("Dialog", "WEB-1"));
        ui.keys("escape");
        assert!(!ui.shows("Dialog", "WEB-1"));
        assert!(ui.shows("Region", "Sprints"));
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_work_left_reads_day_by_day(pool: PgPool) {
    with_owner(pool, |ui| {
        sprint_with_one_task(ui);
        ui.click("sprints-insights");
        ui.until("the report", |ui| ui.shows("Image", "Work left is 1 task."));
        let days = |ui: &mut Ui| {
            let nodes = ui.nodes();
            nodes
                .iter()
                .filter(|(role, label)| role == "Button" && label.contains(", ideal "))
                .count()
        };
        assert_eq!(days(ui), 13, "every day still to come has its ideal");
        ui.click("sprints-unit-points");
        assert!(
            ui.shows("Image", "Work left is 0 pts."),
            "{:#?}",
            ui.nodes()
        );
        assert!(ui.shows("Label", "0 pts left, ideal 0"));
    })
    .await;
}

/// How long a Sprints redraw takes with a full sprint, against the frame budget the other pages
/// keep.
#[sqlx::test(migrations = "../../migrations")]
async fn sprints_draws_only_the_rows_in_view(pool: PgPool) {
    with_owner(pool, |ui| {
        sprint_with_one_task(ui);
        ui.bulk_issues("Website", 200);
        ui.until("all sent", |ui| ui.pending() == 0);
        let root = ui.root;
        root.update(&mut ui.app, |root, _, cx| {
            let ops = {
                let model = root.engine.model();
                let project = root.selected.unwrap();
                let cycle = model.cycles(project)[0].id;
                model
                    .issues()
                    .filter(|issue| issue.cycle.is_none())
                    .map(|issue| protocol::Op::UpdateIssue {
                        id: issue.id,
                        patch: protocol::IssuePatch {
                            cycle: Some(protocol::Set::To(cycle)),
                            ..protocol::IssuePatch::default()
                        },
                    })
                    .collect()
            };
            root.edit(ops, cx);
        })
        .unwrap();
        ui.until("all planned", |ui| ui.pending() == 0);
        ui.cx.run_until_parked();
        let nodes = ui.nodes();
        let drawn = nodes.iter().filter(|(role, _)| role == "Row").count();
        assert!((3..70).contains(&drawn), "{drawn} rows drawn");
        for _ in 0..60 {
            ui.keys("j");
        }
        let key = ui.focused().split(' ').next().unwrap().to_owned();
        let row = ui.bounds(&format!("sprints-{key}"));
        let foot = ui.cx.update(|window, _| window.viewport_size().height);
        // The page is still 4 px low: its slide-in stands at the first frame here.
        assert!(
            row.bottom() <= foot + gpui::px(4.) && row.top() > gpui::px(0.),
            "{row:?}"
        );
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_backlog_adds_sorts_and_drags_items(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login"]);
        ui.until("saved", |ui| ui.pending() == 0);
        ui.keys("g b");
        // The field at the end makes a task of the type picked, then waits for the next.
        ui.click("backlog-add");
        ui.click("backlog-new-kind");
        assert!(ui.shows("Menu", "Type"), "{:#?}", ui.nodes());
        ui.click("page-menu-1");
        ui.click("backlog-type-features");
        ui.click("backlog-draft");
        ui.type_text("Crash on start");
        ui.press("enter");
        ui.until("the bug", |ui| ui.shows("ListItem", "WEB-2 Crash on start"));
        assert!(ui.shows("Image", "Bug"), "{:#?}", ui.nodes());
        assert!(ui.shows("Tab", "Bugs, 1"));
        assert!(ui.shows(
            "Alert",
            "\u{201c}Crash on start\u{201d} added to the backlog"
        ));
        ui.type_text("Third");
        ui.press("enter");
        ui.until("the third", |ui| ui.shows("ListItem", "WEB-3 Third"));
        ui.until("saved", |ui| ui.pending() == 0);
        ui.keys("escape");
        assert!(!ui.shows("TextInput", "New task"), "Esc puts it away");

        // Dropped on a row it goes before it; the keys do the same one step at a time.
        let keys = |ui: &mut Ui| -> Vec<String> {
            let rows = ui.items_in("Backlog, ").into_iter();
            rows.map(|row| row.split(' ').next().unwrap().to_owned())
                .collect()
        };
        assert_eq!(keys(ui), ["WEB-1", "WEB-2", "WEB-3"]);
        let (from, to) = (
            ui.bounds("backlog-WEB-3").center(),
            ui.bounds("backlog-WEB-1").center(),
        );
        ui.drag(from, to);
        assert_eq!(keys(ui), ["WEB-3", "WEB-1", "WEB-2"]);
        ui.until("saved", |ui| ui.pending() == 0);
        assert!(ui.focused().starts_with("WEB-3"), "{}", ui.focused());
        ui.keys("ctrl-down");
        assert_eq!(keys(ui), ["WEB-1", "WEB-3", "WEB-2"]);
        ui.until("saved", |ui| ui.pending() == 0);

        ui.click("backlog-sort");
        assert!(ui.shows("Menu", "Sort by"));
        ui.click("page-menu-3");
        assert_eq!(keys(ui), ["WEB-3", "WEB-2", "WEB-1"], "newest first");
        ui.keys("ctrl-up");
        assert_eq!(keys(ui), ["WEB-3", "WEB-2", "WEB-1"]);

        ui.click("sprint-new");
        ui.until("the sprint's number", |ui| ui.shows("Group", "Sprint 1"));
        ui.until("saved", |ui| ui.pending() == 0);
        // Two picked go together.
        ui.click("row-check-WEB-1");
        ui.click("row-check-WEB-2");
        assert!(ui.shows("Button", "Move to\u{2026}"), "{:#?}", ui.nodes());
        let from = ui.bounds("backlog-WEB-1").center();
        let to = ui.bounds("group-Sprint 1").center();
        ui.drag(from, to);
        ui.until("the plan", |ui| ui.shows("List", "Sprint 1 items, 2"));
        assert!(ui.shows("Alert", "2 tasks planned in Sprint 1"));
        ui.until("saved", |ui| ui.pending() == 0);
        ui.keys("escape");
        let from = ui.bounds("backlog-WEB-1").center();
        let to = ui.bounds("backlog-add").center();
        ui.drag(from, to);
        ui.until("back", |ui| ui.shows("List", "Sprint 1 items, 1"));
        assert!(ui.shows("Alert", "WEB-1 moved back to the backlog"));
        ui.until("saved", |ui| ui.pending() == 0);

        // A task added at the end of the sprint is in it, and a fold hides its rows.
        ui.click("sprint-add");
        ui.type_text("In the sprint");
        ui.press("enter");
        ui.until("the new one", |ui| ui.shows("List", "Sprint 1 items, 2"));
        ui.until("saved", |ui| ui.pending() == 0);
        ui.click("backlog-fold-0");
        assert!(!ui.shows("List", "Sprint 1 items"), "{:#?}", ui.nodes());
        ui.click("backlog-more-Sprint 1");
        for row in ["Start sprint", "Rename", "Set the goal", "Remove sprint"] {
            assert!(ui.shows("MenuItem", row), "{row}: {:#?}", ui.nodes());
        }
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn documents_sort_search_and_show_as_cards(pool: PgPool) {
    with_owner(pool, |ui| {
        one_issue(ui);
        ui.until("saved", |ui| ui.pending() == 0);
        ui.click("tree-Website-docs");
        let root = ui.root;
        for name in ["Budget.xlsx", "Architecture.pdf", "Contract.docx"] {
            let sent = root
                .read_with(&ui.app, |root, _| {
                    let project = root.engine().model().projects().next().unwrap().id;
                    let to = protocol::AttachTo::Project(project);
                    root.engine().upload(to, name.into(), b"%PDF-1.7".to_vec())
                })
                .unwrap();
            assert!(sent.blocking_recv().unwrap().is_ok());
        }
        ui.until("the documents", |ui| ui.shows("List", "Documents, 3"));
        let names = |ui: &mut Ui| {
            let rows = ui.items_in("Documents, 3").into_iter();
            rows.map(|row| row.split('.').next().unwrap().to_owned())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            names(ui),
            ["Contract", "Architecture", "Budget"],
            "newest first"
        );
        ui.click("docs-tree-Recent");
        assert_eq!(names(ui), ["Contract", "Architecture", "Budget"]);
        ui.click("docs-tree-All documents");
        ui.click("docs-sort-Name");
        assert_eq!(names(ui), ["Architecture", "Budget", "Contract"]);
        ui.click("docs-sort-Name");
        assert_eq!(names(ui), ["Contract", "Budget", "Architecture"]);

        ui.keys("j");
        assert!(
            ui.focused().starts_with("Contract.docx"),
            "{}",
            ui.focused()
        );
        ui.press("enter");
        assert!(ui.shows("Heading", "Contract.docx"), "{:#?}", ui.nodes());
        assert!(ui.app.opened_url().is_none(), "it opens here");
        ui.keys("escape");
        assert!(
            ui.focused().starts_with("Contract.docx"),
            "back on its row: {}",
            ui.focused()
        );

        ui.click("docs-grid-view");
        assert_eq!(names(ui), ["Contract", "Budget", "Architecture"]);
        ui.click("docs-search");
        ui.type_text("budg");
        assert!(ui.shows("List", "Documents, 1"), "{:#?}", ui.nodes());
        ui.type_text("zzz");
        ui.until_later("the look inside the files", |ui| {
            ui.shows("Label", "No documents found")
        });
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_sprint_tasks_stay_put_when_the_work_left_arrives(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login"]);
        ui.keys("g b");
        run_sprint(ui);
        ui.until("saved", |ui| ui.pending() == 0);
        ui.keys("g s");
        ui.click("sprints-insights");
        assert!(
            ui.shows("Label", "Working out the work left"),
            "{:#?}",
            ui.nodes()
        );
        let waiting = ui.bounds("sprints-burndown").size;
        ui.until("the report", |ui| ui.shows("Tab", "Points"));
        assert_eq!(ui.bounds("sprints-burndown").size, waiting);
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
#[cfg_attr(
    not(debug_assertions),
    ignore = "bounds are recorded in debug builds only"
)]
async fn undoing_a_shortened_cell_brings_back_what_its_day_can_hold(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login", "Write docs"]);
        ui.until("saved", |ui| ui.pending() == 0);
        let log = |ui: &mut Ui, text: &str| {
            ui.keys("shift-t");
            ui.type_text(text);
            ui.keys("enter");
            ui.until("saved", |ui| ui.pending() == 0);
        };
        ui.keys("j");
        let picked = if ui.focused().contains("Fix login") {
            1
        } else {
            2
        };
        log(ui, "10h");
        log(ui, "10h");
        assert_eq!(entries_on(ui, picked), [600, 600]);

        // Two entries cut to 5 hours, then 5 more on the other task.
        let today = super::planning::today();
        let at = today.days() - domain::week_start(today).days();
        let cut = |ui: &mut Ui| {
            ui.keys("g t");
            ui.click(&format!("sheet-cell-0-{at}"));
            ui.type_text("5");
            ui.keys("enter escape");
            ui.until("saved", |ui| ui.pending() == 0);
            assert_eq!(entries_on(ui, picked), [300]);
        };
        cut(ui);
        ui.keys("ctrl-z");
        ui.until("saved", |ui| ui.pending() == 0);
        assert_eq!(entries_on(ui, picked), [600, 600], "none lost");

        cut(ui);
        ui.keys("j");
        log(ui, "5h");
        assert_eq!(entries_on(ui, 3 - picked), [300]);

        ui.keys("ctrl-z");
        ui.until("saved", |ui| ui.pending() == 0);
        // No way around a day's 24 hours, not even an undo: what does not fit is said.
        assert_eq!(entries_on(ui, picked), [600]);
        assert!(
            ui.shows("Alert", "A day holds at most 24 hours"),
            "{:#?}",
            ui.nodes()
        );
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_week_is_not_sent_without_a_cell_its_day_cannot_hold(pool: PgPool) {
    with_owner(pool, |ui| {
        sheet_of_two(ui);
        let (first, at) = free_day();
        ui.click(&first);
        ui.type_text("20");
        ui.keys("enter");
        ui.type_text("8");
        ui.click("sheet-submit");
        let full = "A day holds at most 24 hours, so that time was not saved.";
        assert!(ui.shows("Alert", full), "{at}: {:#?}", ui.nodes());
        assert!(!ui.shows("Alert", "Sent for approval"), "{:#?}", ui.nodes());
        // Making room in the row above is enough.
        ui.click(&first);
        ui.type_text("16");
        ui.keys("enter");
        ui.type_text("8");
        ui.click("sheet-submit");
        assert!(ui.shows("Alert", "Sent for approval"), "{:#?}", ui.nodes());
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_week_is_not_sent_while_a_cell_holds_no_time(pool: PgPool) {
    with_owner(pool, |ui| {
        sheet_of_two(ui);
        let (first, _) = free_day();
        ui.click(&first);
        ui.type_text("8h3O");
        ui.click("sheet-submit");
        assert!(ui.shows("Alert", "Type a time like 1:30, 1.5 or 90m"));
        assert!(!ui.shows("Alert", "Sent for approval"), "{:#?}", ui.nodes());
        ui.click(&first);
        ui.type_text("8");
        ui.click("sheet-submit");
        assert!(ui.shows("Alert", "Sent for approval"), "{:#?}", ui.nodes());
        assert!(ui.shows("Group", "Logged, 8h 00m"), "{:#?}", ui.nodes());
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
#[cfg_attr(
    not(debug_assertions),
    ignore = "bounds are recorded in debug builds only"
)]
async fn a_task_gets_one_timesheet_row(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login"]);
        ui.until("saved", |ui| ui.pending() == 0);
        ui.keys("j");
        mine_due(ui, None);
        ui.keys("g t");
        ui.click("sheet-add");
        // Time on the task arrives while the menu that offers it is open.
        let root = ui.root;
        root.update(&mut ui.app, |root, _, cx| {
            let issue = root.engine.model().issues().next().map(|issue| issue.id);
            let op = protocol::Op::LogTime {
                id: domain::TimeEntryId::from_uuid(uuid::Uuid::now_v7()),
                issue: issue.unwrap(),
                day: super::planning::today(),
                minutes: 30,
                note: String::new(),
                billable: true,
                started_ms: None,
            };
            root.edit(vec![op], cx);
        })
        .unwrap();
        ui.until("its row", |ui| ui.items_in("Tasks this week").len() == 1);
        ui.click("sheet-task-0");
        assert_eq!(ui.items_in("Tasks this week").len(), 1);
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
#[cfg_attr(
    not(debug_assertions),
    ignore = "bounds are recorded in debug builds only"
)]
async fn sprint_picks_that_leave_the_screen_are_let_go(pool: PgPool) {
    with_owner(pool, |ui| {
        sprint_with_one_task(ui);
        ui.click("sprints-add");
        ui.press("enter");
        ui.until("both tasks", |ui| ui.shows("Row", "WEB-2 Write docs"));
        ui.until("saved", |ui| ui.pending() == 0);
        ui.keys("j ctrl-a");
        assert!(ui.shows("Status", "2 selected"), "{:#?}", ui.nodes());
        ui.click("sprints-search");
        ui.type_text("login");
        assert!(ui.shows("Status", "1 selected"), "{:#?}", ui.nodes());
        assert!(!ui.shows("Row", "WEB-2"));
    })
    .await;
}

/// A thread longer than one page shows its newest comments, then older ones when asked.
#[sqlx::test(migrations = "../../migrations")]
async fn older_comments_load_from_a_button(pool: PgPool) {
    let world = World::start(pool).await;
    let token = world.token(world.owner).await;
    let (server, workspace, owner) = (world.server, world.workspace, world.owner);
    let runtime = tokio::runtime::Handle::current();
    tokio::task::spawn_blocking(move || {
        let ui = &mut Ui::open(server, workspace, owner, &token);
        list_with(ui, &["Long talk"]);
        runtime.block_on(world.remark(owner, 700));
        ui.keys("j");
        ui.press("enter");
        ui.until("the newest comments", |ui| {
            ui.shows("Tab", "Comments, 500+")
        });
        assert!(ui.shows("Button", "Show older comments"));
        let title = ui.bounds("sheet-title").center();
        let down = ui.bounds("older-comments").top() - gpui::px(300.);
        ui.cx.simulate_event(gpui::ScrollEvent {
            position: title,
            delta: gpui::ScrollDelta::Pixels(gpui::point(gpui::px(0.), -down)),
            ..Default::default()
        });
        ui.frame();
        ui.click("older-comments");
        ui.until("the older comments", |ui| ui.shows("Tab", "Comments, 700"));
        assert!(!ui.shows("Tab", "Comments, 700+"));
        assert!(!ui.shows("Button", "Show older comments"));
    })
    .await
    .unwrap();
}

/// Withdrawing opens the week again, and the person who decides it sees that at once.
#[sqlx::test(migrations = "../../migrations")]
#[cfg_attr(
    not(debug_assertions),
    ignore = "element bounds are recorded in debug builds only"
)]
async fn a_withdrawn_week_leaves_the_approvers_list(pool: PgPool) {
    let world = World::start(pool).await;
    let bob = world.member("member").await;
    let (owners, bobs) = (world.token(world.owner).await, world.token(bob).await);
    let (server, workspace, owner) = (world.server, world.workspace, world.owner);
    tokio::task::spawn_blocking(move || {
        let ada = &mut Ui::open(server, workspace, owner, &owners);
        ada.keys("g t");
        ada.until("the approvals tab", |ui| {
            ui.shows("Tab", "Team approvals, 0 waiting")
        });
        ada.click("sheet-tab-approvals");
        let bob = &mut Ui::open(server, workspace, bob, &bobs);
        bob.until("online", Ui::online);
        bob.keys("g t");
        bob.keys("alt-w");
        assert!(bob.shows("Alert", "This week is not waiting for approval"));
        bob.click("sheet-submit");
        ada.until("the sent week", |ui| {
            ui.shows("Tab", "Team approvals, 1 waiting")
        });
        assert!(ada.shows("Button", "Approve, "), "{:#?}", ada.nodes());

        assert!(!bob.shows("Button", "Submit week"));
        bob.click("sheet-withdraw");
        assert!(bob.shows("Alert", "Week withdrawn."), "{:#?}", bob.nodes());
        assert!(bob.shows("Group", "Week approval: Withdrawn"));
        assert!(bob.shows("Button", "Submit week"), "it can be sent again");
        assert!(bob.shows("Group", "Log time"), "and takes time again");
        ada.until("the week to go", |ui| {
            ui.shows("Tab", "Team approvals, 0 waiting")
        });
        assert!(ada.shows("ListItem", ", Withdrawn"), "{:#?}", ada.nodes());
        assert!(!ada.shows("Button", "Approve, "), "nothing to decide");

        bob.keys("ctrl-z");
        ada.until("the week sent again", |ui| {
            ui.shows("Tab", "Team approvals, 1 waiting")
        });
        bob.until("saved", |ui| ui.pending() == 0);
        bob.keys("alt-w");
        assert!(bob.shows("Group", "Week approval: Withdrawn"));

        // Sent again by hand and sent back: the old Undo no longer sends it.
        ada.until("the week withdrawn again", |ui| {
            ui.shows("Tab", "Team approvals, 0 waiting")
        });
        bob.click("sheet-submit");
        ada.until("the week sent by hand", |ui| {
            ui.shows("Tab", "Team approvals, 1 waiting")
        });
        ada.click("sheet-send-back-0");
        bob.until("the week sent back", |ui| {
            ui.shows("Group", "Week approval: Sent back")
        });
        bob.keys("ctrl-z");
        assert!(
            bob.shows("Group", "Week approval: Sent back"),
            "{:#?}",
            bob.nodes()
        );
        assert!(bob.shows("Alert", "That item is no longer available"));
    })
    .await
    .unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
#[cfg_attr(
    not(debug_assertions),
    ignore = "element bounds are recorded in debug builds only"
)]
async fn time_is_marked_billable_or_not_until_its_week_is_sent(pool: PgPool) {
    with_owner(pool, |ui| {
        sheet_of_two(ui);
        assert!(ui.shows("Image", "Nothing logged yet"), "{:#?}", ui.nodes());
        let (first, at) = free_day();
        ui.click(&first);
        ui.type_text("1:30");
        ui.keys("enter escape");
        ui.until("saved", |ui| ui.pending() == 0);
        assert!(ui.shows("Button", "Billable, "), "{:#?}", ui.nodes());
        ui.click("sheet-billable-0");
        assert!(ui.shows("Alert", "The time is no longer billable."));
        assert!(ui.shows("Button", "Not billable, "), "{:#?}", ui.nodes());
        assert!(ui.shows("Group", "Billable, 0h 00m"));
        ui.keys("ctrl-z");
        assert!(ui.shows("Group", "Billable, 1h 30m"), "{:#?}", ui.nodes());

        // Another day of a row that is not billed is not billed either.
        ui.click("sheet-billable-0");
        ui.click(&format!("sheet-cell-0-{}", 1 - at));
        ui.type_text("2:00");
        ui.keys("enter escape");
        assert!(ui.shows("Button", "Not billable, "), "{:#?}", ui.nodes());
        assert!(ui.shows("Group", "Billable, 0h 00m"));
        ui.click("sheet-billable-0");
        assert!(ui.shows("Group", "Billable, 3h 30m"), "{:#?}", ui.nodes());
        ui.until("saved", |ui| ui.pending() == 0);

        ui.click("sheet-submit");
        assert!(ui.shows("Image", "Billable"), "a sent week only tells");
        assert!(!ui.shows("Button", "Billable, "), "{:#?}", ui.nodes());
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
#[cfg_attr(
    not(debug_assertions),
    ignore = "element bounds are recorded in debug builds only"
)]
async fn an_entry_on_a_task_is_marked_not_billable(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login"]);
        ui.keys("j shift-t");
        ui.type_text("45m");
        ui.keys("enter");
        ui.until("saved", |ui| ui.pending() == 0);
        ui.press("enter");
        scroll_sheet(ui);
        ui.click("time-entry-0");
        ui.type_text("mark");
        ui.keys("enter");
        assert!(
            ui.shows("Button", "Today, 45m, by hand, not billable"),
            "{:#?}",
            ui.nodes()
        );
        ui.until("saved", |ui| ui.pending() == 0);

        // Once the week is sent, its entries stand.
        ui.keys("escape escape g t");
        ui.click("sheet-submit");
        ui.until("saved", |ui| ui.pending() == 0);
        ui.keys("escape j");
        ui.press("enter");
        scroll_sheet(ui);
        ui.click("time-entry-0");
        assert!(
            ui.shows("Alert", "That week was sent for approval"),
            "{:#?}",
            ui.nodes()
        );
        assert!(!ui.shows("ListBox", "Time entry"));
        ui.keys("escape shift-t");
        ui.type_text("30m");
        ui.keys("enter");
        assert_eq!(ui.pending(), 0, "nothing was sent");
        assert_eq!(entries_on(ui, 1), [45]);
    })
    .await;
}

/// Time goes on the day picked beside what is typed.
#[sqlx::test(migrations = "../../migrations")]
async fn time_is_logged_on_a_day_picked_from_the_calendar(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login"]);
        let day = super::planning::today().plus(-1);
        ui.keys("j shift-t");
        ui.type_text("45m Calls");
        if day.ymd().1 != day.plus(1).ymd().1 {
            ui.click("month-before");
        }
        ui.click(&format!("day-{day}"));
        ui.keys("enter");
        ui.until("saved", |ui| ui.pending() == 0);
        let logged: Vec<_> = ui
            .root
            .read_with(&ui.app, |root, _| {
                let model = root.engine().model();
                let issue = model.issues().next().unwrap().id;
                let entries = model.time_entries(issue).into_iter();
                entries.map(|entry| (entry.day, entry.minutes)).collect()
            })
            .unwrap();
        assert_eq!(logged, [(day, 45)]);
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn time_on_a_far_off_day_is_refused_before_it_is_sent(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login"]);
        ui.keys("j");
        let today = super::planning::today();
        let (year, month, date) = today.ymd();
        let first = domain::Day::from_ymd(year - 1, month, date)
            .or_else(|| domain::Day::from_ymd(year - 1, month, 28))
            .unwrap();
        let log = |ui: &mut Ui, minutes: u16, day: domain::Day| {
            ui.keys("shift-t");
            ui.type_text(&format!("{minutes}m {day}"));
            ui.keys("enter");
        };
        for far in [first.plus(-1), today.plus(8)] {
            log(ui, 30, far);
            assert!(
                ui.shows(
                    "Alert",
                    "Time can be logged from 1 year back to 1 week ahead"
                ),
                "{far}: {:#?}",
                ui.nodes()
            );
            assert!(!ui.shows("Alert", "Logged "), "{:#?}", ui.nodes());
            assert_eq!(ui.pending(), 0, "nothing was sent");
        }
        assert_eq!(entries_on(ui, 1), Vec::<u16>::new());
        log(ui, 10, first);
        log(ui, 20, today.plus(7));
        ui.until("saved", |ui| ui.pending() == 0);
        assert_eq!(entries_on(ui, 1), [20, 10]);
    })
    .await;
}

/// Sends `op` as the app would and waits until the server has it.
fn tell(ui: &mut Ui, op: protocol::Op) {
    ui.root
        .read_with(&ui.app, |root, _| root.engine().mutate(op).unwrap())
        .unwrap();
    ui.until("saved", |ui| ui.pending() == 0);
}

/// Every sprint of the first project, in the order of its days.
fn sprints_of(ui: &mut Ui) -> Vec<protocol::CycleRow> {
    ui.root
        .read_with(&ui.app, |root, _| {
            let model = root.engine().model();
            let project = model.projects().next().unwrap().id;
            let mut cycles: Vec<_> = model.cycles(project).into_iter().cloned().collect();
            cycles.sort_by_key(|cycle| cycle.starts);
            cycles
        })
        .unwrap()
}

/// A second sprint, the fortnight after the running one.
fn next_sprint(ui: &mut Ui) -> domain::CycleId {
    let starts = super::planning::today().plus(14);
    sprint_of_days(ui, starts, starts.plus(13))
}

fn sprint_of_days(ui: &mut Ui, starts: domain::Day, ends: domain::Day) -> domain::CycleId {
    let project = ui
        .root
        .read_with(&ui.app, |root, _| {
            root.engine().model().projects().next().unwrap().id
        })
        .unwrap();
    let id = domain::CycleId::from_uuid(uuid::Uuid::now_v7());
    tell(
        ui,
        protocol::Op::CreateCycle {
            id,
            project,
            starts,
            ends,
        },
    );
    id
}

/// The titles of the tasks in sprint `id`, sorted.
fn titles_in(ui: &mut Ui, id: domain::CycleId) -> Vec<String> {
    ui.root
        .read_with(&ui.app, |root, _| {
            let model = root.engine().model();
            let mut titles: Vec<_> = model
                .issues()
                .filter(|issue| issue.cycle == Some(id))
                .map(|issue| issue.title.clone())
                .collect();
            titles.sort();
            titles
        })
        .unwrap()
}

/// "Edit sprint", its row `at`, then `text` in place of what the field held.
fn edit_sprint(ui: &mut Ui, at: usize, text: &str) {
    ui.click("sprints-edit");
    assert!(ui.shows("Menu", "Edit sprint"), "{:#?}", ui.nodes());
    ui.click(&format!("page-menu-{at}"));
    ui.keys("ctrl-a backspace");
    ui.type_text(text);
    ui.keys("enter");
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_backlog_plans_into_the_next_sprint_and_leaves_the_running_one(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Now", "Later"]);
        ui.until("saved", |ui| ui.pending() == 0);
        ui.keys("g b");
        run_sprint(ui);
        ui.click("plan-WEB-1");
        ui.until("saved", |ui| ui.pending() == 0);
        ui.click("sprint-new");
        ui.until("the next one", |ui| ui.shows("List", "Sprint 2 items, 0"));
        assert!(
            !ui.shows("Button", "Start sprint") && ui.shows("Button", "Complete sprint"),
            "one runs and the next is there: {:#?}",
            ui.nodes()
        );
        let (first, second) = (sprints_of(ui)[0].id, sprints_of(ui)[1].id);
        assert!(
            ui.shows("List", "Backlog, 1 item"),
            "the running sprint's task is planned: {:#?}",
            ui.nodes()
        );
        ui.click("plan-WEB-2");
        ui.until("the plan", |ui| ui.shows("List", "Sprint 2 items, 1"));
        assert_eq!(titles_in(ui, first), ["Now"]);
        assert_eq!(titles_in(ui, second), ["Later"]);

        // Part of another task, it still counts in its sprint, so it still shows there.
        let (now, later) = ui
            .root
            .read_with(&ui.app, |root, _| {
                let model = root.engine().model();
                let id = |title: &str| model.issues().find(|i| i.title == title).unwrap().id;
                (id("Now"), id("Later"))
            })
            .unwrap();
        tell(
            ui,
            protocol::Op::UpdateIssue {
                id: later,
                patch: protocol::IssuePatch {
                    parent: Some(protocol::Set::To(now)),
                    ..protocol::IssuePatch::default()
                },
            },
        );
        ui.until("saved", |ui| ui.pending() == 0);
        assert!(ui.shows("List", "Sprint 2 items, 1"), "{:#?}", ui.nodes());
        ui.click("unplan-WEB-2");
        assert!(ui.shows("Alert", "WEB-2 is out of the sprint."));
        assert!(ui.shows("List", "Backlog, 0 items"), "{:#?}", ui.nodes());
    })
    .await;
}

/// A sprint nobody completed runs on after its last day, and the one after it waits.
#[sqlx::test(migrations = "../../migrations")]
async fn a_sprint_past_its_last_day_is_still_completed_by_hand(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Left over", "Part of it"]);
        ui.until("saved", |ui| ui.pending() == 0);
        let day = super::planning::today();
        let late = sprint_of_days(ui, day.plus(-15), day.plus(-2));
        let next = sprint_of_days(ui, day.plus(-1), day.plus(12));
        ui.until("saved", |ui| ui.pending() == 0);
        ui.keys("g b");
        ui.click("plan-WEB-1");
        ui.until("saved", |ui| ui.pending() == 0);
        // Whatever it is planned into first, it is in the late one now.
        let id = ui
            .root
            .read_with(&ui.app, |root, _| {
                let model = root.engine().model();
                model.issues().find(|i| i.title == "Left over").unwrap().id
            })
            .unwrap();
        let patch = protocol::IssuePatch {
            cycle: Some(protocol::Set::To(late)),
            estimate: Some(protocol::Set::To(5)),
            ..protocol::IssuePatch::default()
        };
        tell(ui, protocol::Op::UpdateIssue { id, patch });
        assert!(
            ui.shows("Group", "Sprint 1") && ui.shows("Group", "Sprint 2"),
            "{:#?}",
            ui.nodes()
        );
        ui.keys("g s");
        assert!(ui.shows("Group", "Time, "), "{:#?}", ui.nodes());
        ui.click("sprints-complete");
        assert!(ui.shows("Dialog", "Complete Sprint 1"), "{:#?}", ui.nodes());
        ui.click("complete-confirm");
        ui.until("saved", |ui| ui.pending() == 0);
        let sprints = sprints_of(ui);
        assert_eq!(sprints[0].completed, Some(day));
        assert_eq!(titles_in(ui, next).len(), 1, "it went on to the next one");
    })
    .await;
}

/// Let go over the empty part of its own group, a task keeps its place.
#[sqlx::test(migrations = "../../migrations")]
async fn a_task_let_go_beside_its_own_group_stays(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["One", "Two", "Three"]);
        ui.until("saved", |ui| ui.pending() == 0);
        ui.keys("g b");
        let keys = |ui: &mut Ui| {
            ui.root
                .read_with(&ui.app, |root, _| {
                    let model = root.engine().model();
                    let mut keys: Vec<_> = model
                        .issues()
                        .map(|i| (i.number, i.sort_key.clone()))
                        .collect();
                    keys.sort_by_key(|(number, _)| *number);
                    keys
                })
                .unwrap()
        };
        let before = keys(ui);
        let from = ui.bounds("backlog-WEB-1").center();
        let head = ui.bounds("backlog-fold-0").center();
        ui.drag(from, head);
        assert_eq!(keys(ui), before);
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn completing_a_sprint_moves_its_three_open_tasks_and_undo_returns_them(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["One", "Two", "Three", "Shipped", "Not planned"]);
        ui.until("saved", |ui| ui.pending() == 0);
        ui.keys("g b");
        run_sprint(ui);
        for key in ["WEB-1", "WEB-2", "WEB-3", "WEB-4"] {
            ui.click(&format!("plan-{key}"));
            ui.until("saved", |ui| ui.pending() == 0);
        }
        let (id, sort_key, state) = ui
            .root
            .read_with(&ui.app, |root, _| {
                let model = root.engine().model();
                let issue = model.issues().find(|i| i.title == "Shipped").unwrap();
                let done = model
                    .states()
                    .find(|s| s.category == domain::StatusCategory::Done)
                    .unwrap();
                (issue.id, issue.sort_key.clone(), done.id)
            })
            .unwrap();
        tell(
            ui,
            protocol::Op::MoveIssue {
                id,
                state,
                sort_key,
            },
        );
        let first = sprints_of(ui)[0].id;
        let second = next_sprint(ui);
        ui.until("its number", |ui| sprints_of(ui)[1].number == 2);

        ui.keys("g s");
        ui.click("sprints-complete");
        assert!(ui.shows("Dialog", "Complete Sprint 1"), "{:#?}", ui.nodes());
        assert!(
            ui.shows("Label", "1 task is done and 3 tasks are still open."),
            "{:#?}",
            ui.nodes()
        );
        assert!(ui.shows("RadioButton", "Sprint 2, Starts "));
        assert!(ui.shows("RadioButton", "A new sprint, "));
        assert!(ui.shows("RadioButton", "Backlog, "));
        assert!(ui.focused().starts_with("Sprint 2, "), "the next sprint");
        // The page behind takes no keys, and Tab goes round inside.
        ui.keys("c");
        assert!(!ui.shows("Dialog", "New task"), "{:#?}", ui.nodes());
        ui.keys("tab");
        assert!(ui.focused().starts_with("A new sprint, "));
        ui.keys("tab");
        assert!(ui.focused().starts_with("Backlog, "), "{}", ui.focused());
        ui.keys("tab tab");
        assert_eq!(ui.focused(), "Complete sprint");
        ui.keys("tab");
        assert!(ui.focused().starts_with("Sprint 2, "), "{}", ui.focused());
        press_corner(ui);
        assert!(!ui.shows("Dialog", "Complete Sprint 1"));
        assert_eq!(ui.focused(), "Complete sprint", "back on its button");
        ui.keys("alt-c");
        ui.keys("escape");
        assert!(!ui.shows("Dialog", "Complete Sprint 1"));
        assert_eq!(titles_in(ui, first).len(), 4, "Esc changes nothing");

        ui.keys("alt-c");
        ui.click("complete-confirm");
        assert!(
            ui.shows("Alert", "Sprint 1 completed. 3 tasks moved to Sprint 2."),
            "{:#?}",
            ui.nodes()
        );
        ui.until("saved", |ui| ui.pending() == 0);
        assert_eq!(titles_in(ui, second), ["One", "Three", "Two"]);
        assert_eq!(titles_in(ui, first), ["Shipped"]);
        assert!(sprints_of(ui)[0].completed.is_some());
        // How it went, with the keyboard on Done.
        assert!(ui.shows("Dialog", "Sprint 1 is complete"));
        assert!(ui.shows("Label", "Done: 1 of 4 tasks"), "{:#?}", ui.nodes());
        assert!(ui.shows("Label", "Moved: 3 tasks to Sprint 2"));
        assert_eq!(ui.focused(), "Done");
        ui.press("enter");
        assert!(!ui.shows("Dialog", "Sprint 1 is complete"));
        assert!(
            ui.shows("Label", "No sprint is running."),
            "over before its last day: {:#?}",
            ui.nodes()
        );
        assert!(!ui.shows("Button", "Complete sprint"));

        ui.keys("ctrl-z");
        ui.until("saved", |ui| ui.pending() == 0);
        assert_eq!(titles_in(ui, first), ["One", "Shipped", "Three", "Two"]);
        assert_eq!(titles_in(ui, second), [""; 0]);
        assert_eq!(sprints_of(ui)[0].completed, None);
        assert!(ui.shows("Button", "Complete sprint"), "{:#?}", ui.nodes());
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_sprint_completed_into_the_backlog_is_gone_from_the_pickers(pool: PgPool) {
    with_owner(pool, |ui| {
        sprint_with_one_task(ui);
        next_sprint(ui);
        ui.click("sprints-complete");
        assert!(ui.shows("Label", "0 tasks are done and 1 task is still open."));
        ui.click("complete-to-2");
        ui.click("complete-confirm");
        assert!(
            ui.shows("Alert", "Sprint 1 completed. 1 task moved to the backlog."),
            "{:#?}",
            ui.nodes()
        );
        ui.until("saved", |ui| ui.pending() == 0);
        ui.keys("escape");
        assert!(!ui.shows("Dialog", "Sprint 1 is complete"));
        ui.keys("escape");
        ui.until("the list", |ui| ui.shows("List", "Tasks"));
        ui.keys("j shift-c");
        assert!(ui.shows("ListBoxOption", "Sprint 2, "), "{:#?}", ui.nodes());
        assert!(!ui.shows("ListBoxOption", "Sprint 1, "));
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_second_person_sees_a_sprints_name_goal_and_days_and_undo(pool: PgPool) {
    let world = World::start(pool).await;
    let bob = world.member("member").await;
    let owners = world.token(world.owner).await;
    let bobs = world.token(bob).await;
    let (server, workspace, owner) = (world.server, world.workspace, world.owner);
    let runtime = tokio::runtime::Handle::current();
    tokio::task::spawn_blocking(move || {
        let a = &mut Ui::open(server, workspace, owner, &owners);
        sprint_with_one_task(a);
        runtime.block_on(world.join_projects(bob, "member"));
        let b = &mut Ui::open(server, workspace, bob, &bobs);
        b.until("the tasks", |ui| ui.shows("ListItem", "Fix login"));
        b.keys("g s");
        b.until("the sprint", |ui| ui.shows("Heading", "Sprint 1"));
        assert!(!b.shows("Button", "Edit sprint"), "a member only looks");
        assert!(!b.shows("Button", "Complete sprint"));
        b.keys("alt-c");
        assert!(b.shows("Alert", "Only project leads can complete sprints."));

        edit_sprint(a, 0, "Sign-in week");
        assert!(
            a.shows("Alert", "Sprint 1 is now Sign-in week."),
            "{:#?}",
            a.nodes()
        );
        edit_sprint(a, 1, "People can sign in");
        a.until("saved", |ui| ui.pending() == 0);
        b.until("the name", |ui| ui.shows("Heading", "Sign-in week"));
        b.until("the goal", |ui| {
            ui.shows("Label", "Goal: People can sign in")
        });

        let today = super::planning::today();
        let was = sprints_of(a)[0].ends;
        let ends = today.plus(6);
        edit_sprint(a, 2, &format!("today to {ends}"));
        a.until("saved", |ui| ui.pending() == 0);
        b.until("the days", |ui| sprints_of(ui)[0].ends == ends);

        for _ in 0..3 {
            a.keys("ctrl-z");
            a.until("saved", |ui| ui.pending() == 0);
        }
        b.until("the old name", |ui| ui.shows("Heading", "Sprint 1"));
        assert!(!b.shows("Label", "Goal: "), "{:#?}", b.nodes());
        assert_eq!(sprints_of(b)[0].ends, was);
    })
    .await
    .unwrap();
}

/// The first press on the month is the first day, the second the last; Enter saves both.
#[sqlx::test(migrations = "../../migrations")]
async fn a_sprints_days_are_picked_on_one_month(pool: PgPool) {
    with_owner(pool, |ui| {
        sprint_with_one_task(ui);
        let was = sprints_of(ui)[0].clone();
        ui.click("sprints-edit");
        ui.click("page-menu-2");
        assert!(ui.shows("Button", "First day"), "{:#?}", ui.nodes());
        assert!(ui.shows("Button", "Last day"), "{:#?}", ui.nodes());
        // The second press comes after the first, inside the month that shows.
        let (year, month, date) = was.starts.ymd();
        let from = domain::Day::from_ymd(year, month, date.min(20)).unwrap();
        let to = from.plus(6);
        // A week is one row, Monday to Sunday.
        let monday = domain::week_start(from);
        let (first, last) = (
            ui.bounds(&format!("day-{monday}")),
            ui.bounds(&format!("day-{}", monday.plus(6))),
        );
        assert_eq!(first.top(), last.top(), "the week wraps");
        ui.click(&format!("day-{from}"));
        assert!(ui.shows("Button", "First day"), "it waits for the last day");
        ui.click(&format!("day-{to}"));
        ui.keys("enter");
        ui.until("saved", |ui| ui.pending() == 0);
        let now = sprints_of(ui)[0].clone();
        assert_eq!((now.starts, now.ends), (from, to));
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn sprint_days_that_overlap_or_run_too_long_are_refused_before_sending(pool: PgPool) {
    with_owner(pool, |ui| {
        sprint_with_one_task(ui);
        next_sprint(ui);
        ui.until("its number", |ui| sprints_of(ui)[1].number == 2);
        let was = sprints_of(ui);
        let today = super::planning::today();
        edit_sprint(ui, 2, &format!("today to {}", today.plus(20)));
        assert_eq!(ui.pending(), 0, "nothing is sent");
        assert!(
            ui.shows("Alert", "Those days overlap Sprint 2, "),
            "{:#?}",
            ui.nodes()
        );
        edit_sprint(ui, 2, &format!("today to {}", today.plus(90)));
        assert_eq!(ui.pending(), 0, "nothing is sent");
        assert!(
            ui.shows("Alert", "A sprint runs 1 to "),
            "{:#?}",
            ui.nodes()
        );
        assert_eq!(sprints_of(ui), was);
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn start_sprint_brings_its_first_day_to_today(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login"]);
        ui.until("saved", |ui| ui.pending() == 0);
        let id = next_sprint(ui);
        ui.until("its number", |ui| sprints_of(ui)[0].number == 1);
        let was = sprints_of(ui)[0].clone();
        ui.keys("g b");
        ui.click("backlog-start");
        assert!(ui.shows("Dialog", "Start Sprint 1"), "{:#?}", ui.nodes());
        assert_eq!(sprints_of(ui)[0], was, "the button only asks");
        ui.click("start-confirm");
        assert!(
            ui.shows("Alert", "Sprint 1 started today with 0 points"),
            "{:#?}",
            ui.nodes()
        );
        ui.until("saved", |ui| ui.pending() == 0);
        let now = sprints_of(ui)[0].clone();
        assert_eq!(
            (now.id, now.starts, now.ends),
            (
                id,
                super::planning::today(),
                super::planning::today().plus(13)
            )
        );
        ui.keys("ctrl-z");
        ui.until("saved", |ui| ui.pending() == 0);
        assert_eq!(sprints_of(ui)[0], was);

        // By the keyboard, with a name, a goal and a last day of one's own.
        ui.keys("alt-s");
        ui.type_text("Sign-in week");
        ui.keys("tab");
        ui.type_text("People can sign in");
        ui.keys("tab ctrl-a backspace");
        ui.type_text("someday");
        ui.click("start-confirm");
        assert!(
            ui.shows("Alert", "Pick a day, or type one"),
            "{:#?}",
            ui.nodes()
        );
        ui.keys("ctrl-a backspace");
        let ends = super::planning::today().plus(6);
        ui.type_text(&ends.to_string());
        ui.click("start-confirm");
        ui.until("saved", |ui| ui.pending() == 0);
        let now = sprints_of(ui)[0].clone();
        assert_eq!(
            (now.name.as_str(), now.goal.as_str()),
            ("Sign-in week", "People can sign in")
        );
        assert_eq!((now.starts, now.ends), (super::planning::today(), ends));
        ui.keys("alt-s");
        assert!(
            ui.shows("Alert", "A sprint is running."),
            "{:#?}",
            ui.nodes()
        );
    })
    .await;
}

/// The project keyed `key` as this window has it: name, colour, lead's name, health, archived.
fn project_of(
    ui: &mut Ui,
    key: &str,
) -> (String, String, Option<String>, Option<domain::Health>, bool) {
    ui.root
        .read_with(&ui.app, |root, _| {
            let model = root.engine().model();
            let row = model.projects().find(|p| p.key == key).unwrap();
            let lead = row.lead.and_then(|user| model.member(user));
            (
                row.name.clone(),
                row.color.clone(),
                lead.map(|member| member.name.clone()),
                row.health,
                row.archived,
            )
        })
        .unwrap()
}

/// Whether `user` leads the project keyed `key` by role, as this window has it.
fn has_lead_role(ui: &mut Ui, key: &str, user: domain::UserId) -> bool {
    ui.root
        .read_with(&ui.app, |root, _| {
            let model = root.engine().model();
            let id = model.projects().find(|p| p.key == key).unwrap().id;
            model.project_role(id, user) == Some(domain::ProjectRole::Lead)
        })
        .unwrap()
}

#[sqlx::test(migrations = "../../migrations")]
async fn each_project_change_shows_for_a_second_person_and_one_undo_takes_it_back(pool: PgPool) {
    let world = World::start(pool).await;
    let bob = world.member("member").await;
    let (owners, bobs) = (world.token(world.owner).await, world.token(bob).await);
    let (server, workspace, owner) = (world.server, world.workspace, world.owner);
    tokio::task::spawn_blocking(move || {
        let ada = &mut Ui::open(server, workspace, owner, &owners);
        one_issue(ada);
        give_project(ada, &[bob]);
        let b = &mut Ui::open(server, workspace, bob, &bobs);
        b.until("the project", |ui| ui.shows("Heading", "Website"));
        let was = project_of(ada, "WEB");

        ada.keys("alt-r");
        assert!(ada.shows("ListBox", "Rename Website"), "{:#?}", ada.nodes());
        assert_eq!(
            ada.bounds("options").size.height,
            gpui::px(0.),
            "no list to match before a name is typed"
        );
        ada.type_text("Shop");
        assert!(ada.shows("ListBoxOption", "Rename to “Shop”"));
        ada.keys("enter");
        assert!(
            ada.shows("Alert", "Website is now Shop."),
            "{:#?}",
            ada.nodes()
        );
        assert!(ada.shows("Heading", "Shop"));
        b.until("the new name", |ui| {
            ui.shows("Heading", "Shop") && ui.shows("TreeItem", "Shop")
        });
        ada.keys("ctrl-z");
        b.until("the old name", |ui| ui.shows("Heading", "Website"));

        ada.keys("alt-shift-c");
        assert!(ada.shows("ListBox", "Colour of Website"));
        ada.type_text("green");
        ada.keys("enter");
        b.until("the new colour", |ui| project_of(ui, "WEB").1 == "#16A34A");
        ada.keys("ctrl-z");
        b.until("the old colour", |ui| project_of(ui, "WEB").1 == was.1);

        ada.keys("alt-h");
        ada.type_text("off");
        ada.keys("enter");
        assert!(
            ada.shows("Label", "Health: Off track"),
            "{:#?}",
            ada.nodes()
        );
        b.until("the health", |ui| ui.shows("Label", "Health: Off track"));
        ada.keys("ctrl-z");
        b.until("no health", |ui| !ui.shows("Label", "Health:"));

        ada.keys("alt-l");
        ada.type_text("member");
        ada.keys("enter");
        assert!(ada.shows("Alert", "leads Website."), "{:#?}", ada.nodes());
        b.until("the new lead", |ui| ui.shows("Group", "led by member"));
        b.until("the Lead role", |ui| has_lead_role(ui, "WEB", bob));
        assert!(
            has_lead_role(b, "WEB", owner),
            "the old lead keeps the role"
        );
        ada.keys("ctrl-z");
        b.until("the old lead", |ui| project_of(ui, "WEB") == was);
        b.until("no role", |ui| !has_lead_role(ui, "WEB", bob));
    })
    .await
    .unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_archived_project_leaves_everything_and_restore_brings_it_back(pool: PgPool) {
    with_owner(pool, |ui| {
        two_projects(ui);
        ui.keys("ctrl-2");
        ui.until("Website", |ui| ui.shows("ListItem", "WEB-1 Fix login"));
        ui.keys("j");
        mine_due(ui, Some(super::planning::today()));
        ui.keys("ctrl-shift-v");
        ui.type_text("Hot");
        ui.keys("enter");
        ui.until("saved", |ui| ui.pending() == 0);
        assert!(palette_finds_view(ui, "Hot"));
        ui.click("row-WEB-1");
        assert!(ui.shows("Button", "Assignee: ada"), "{:#?}", ui.nodes());

        ui.keys("escape t");
        assert_eq!(timer_on(ui), Some(1), "{:#?}", ui.nodes());
        ui.click("row-WEB-1");
        ui.keys("alt-shift-delete");
        ui.confirm();
        assert!(ui.shows("Alert", "Archived Website."), "{:#?}", ui.nodes());
        assert!(ui.shows("Region", "Home"), "its page gives way to Home");
        assert!(!ui.shows("Button", "Assignee:"), "its open task closes");
        open_timer_card(ui);
        ui.click("timer-chip");
        ui.until("saved", |ui| ui.pending() == 0);
        assert_eq!(timer_on(ui), None, "a running timer can still stop");
        assert!(!ui.shows("TreeItem", "Website"));
        assert!(!ui.nodes().iter().any(|(_, l)| l.contains("Fix login")));
        ui.keys("g m");
        assert!(!ui.nodes().iter().any(|(_, l)| l.contains("Fix login")));
        ui.keys("g r");
        assert!(!ui.nodes().iter().any(|(_, l)| l.contains("Website")));
        ui.keys("ctrl-k");
        ui.type_text("Website");
        assert!(!results(ui).iter().any(|row| row.starts_with("Website")));
        ui.keys("escape");
        assert!(!palette_finds_view(ui, "Hot"));
        ui.keys("alt-left");
        assert!(!ui.shows("Heading", "Website"), "Back skips it");
        ui.until("saved", |ui| ui.pending() == 0);

        ui.keys("alt-shift-r");
        assert!(
            ui.shows("ListBox", "Restore a project"),
            "{:#?}",
            ui.nodes()
        );
        assert!(ui.shows("ListBoxOption", "Website (WEB)"));
        ui.keys("enter");
        assert!(ui.shows("Alert", "Restored Website."), "{:#?}", ui.nodes());
        assert!(ui.shows("Heading", "Website"));
        assert!(ui.shows("TreeItem", "Website"));
        ui.until("its tasks", |ui| ui.shows("ListItem", "WEB-1 Fix login"));
        assert!(palette_finds_view(ui, "Hot"));
        ui.keys("g m");
        assert!(ui.nodes().iter().any(|(_, l)| l.contains("Fix login")));

        // One Undo takes the restore back, and one more restores it again.
        ui.keys("ctrl-z");
        assert!(!ui.shows("TreeItem", "Website"), "{:#?}", ui.nodes());
        ui.until("saved", |ui| ui.pending() == 0);
        assert!(project_of(ui, "WEB").4);
        ui.keys("alt-shift-r enter");
        assert!(ui.shows("TreeItem", "Website"));
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_project_archived_by_someone_else_closes_with_a_reason(pool: PgPool) {
    let world = World::start(pool).await;
    let bob = world.member("member").await;
    let (owners, bobs) = (world.token(world.owner).await, world.token(bob).await);
    let (server, workspace, owner) = (world.server, world.workspace, world.owner);
    tokio::task::spawn_blocking(move || {
        let ada = &mut Ui::open(server, workspace, owner, &owners);
        one_issue(ada);
        give_project(ada, &[bob]);
        let b = &mut Ui::open(server, workspace, bob, &bobs);
        b.until("the task", |ui| ui.shows("ListItem", "WEB-1 Fix login"));
        // A member who does not lead it is told so and offered no menu.
        b.keys("alt-shift-delete");
        assert!(
            b.shows("Alert", "Only admins and the lead can change Website."),
            "{:#?}",
            b.nodes()
        );
        assert!(!b.shows("Button", "Project menu"));
        b.keys("ctrl-shift-v");
        b.type_text("Mine");
        b.keys("enter");
        b.until("saved", |ui| ui.pending() == 0);
        b.keys("ctrl-shift-delete");
        b.confirm();
        b.until("deleted", |ui| ui.pending() == 0);

        ada.keys("alt-shift-delete");
        ada.confirm();
        b.until("Home", |ui| ui.shows("Region", "Home"));
        assert!(
            b.shows("Alert", "Website was archived, so it was closed."),
            "{:#?}",
            b.nodes()
        );
        b.keys("ctrl-z");
        assert!(
            b.shows("Alert", "no longer available"),
            "a view does not come back into an archived project: {:#?}",
            b.nodes()
        );
        b.keys("alt-shift-r");
        assert!(b.shows("Alert", "There is no archived project you can restore."));
        ada.keys("ctrl-z");
        b.until("it is back", |ui| ui.shows("TreeItem", "Website"));
    })
    .await
    .unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_project_menu_opens_beside_its_name_and_on_its_row(pool: PgPool) {
    with_owner(pool, |ui| {
        two_projects(ui);
        ui.until("saved", |ui| ui.pending() == 0);
        ui.click("project-menu");
        for item in ["Rename…", "Colour…", "Lead…", "Health…", "Archive project"] {
            assert!(ui.shows("MenuItem", item), "{item}: {:#?}", ui.nodes());
        }
        ui.keys("down enter");
        assert!(ui.shows("ListBox", "Rename Mobile"), "{:#?}", ui.nodes());
        ui.keys("escape");

        // On another project's row the menu acts on that project.
        let row = ui
            .root
            .read_with(&ui.app, |root, _| {
                let model = root.engine().model();
                model.projects().find(|p| p.key == "WEB").unwrap().id
            })
            .unwrap();
        ui.right_click(&format!("project-{row}"));
        assert!(ui.shows("MenuItem", "Rename…"), "{:#?}", ui.nodes());
        ui.keys("down enter");
        assert!(ui.shows("ListBox", "Rename Website"), "{:#?}", ui.nodes());
        ui.type_text("Shop");
        ui.keys("enter");
        assert!(ui.shows("TreeItem", "Shop"), "{:#?}", ui.nodes());
        assert!(ui.shows("Heading", "Mobile"), "the open project stays");
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_narrow_window_shows_the_rail_and_the_shortcut_peeks_the_sidebar(pool: PgPool) {
    with_owner(pool, |ui| {
        let wide = ui.cx.update(|window, _| window.viewport_size());
        assert!(ui.maybe_bounds("collapse-sidebar").is_some());
        ui.cx
            .simulate_resize(gpui::size(gpui::px(820.), gpui::px(900.)));
        assert!(ui.maybe_bounds("rail-create").is_some());
        assert!(ui.maybe_bounds("collapse-sidebar").is_none());
        ui.keys("ctrl-\\");
        assert!(ui.maybe_bounds("collapse-sidebar").is_some(), "it peeks");
        ui.keys("ctrl-\\");
        assert!(ui.maybe_bounds("collapse-sidebar").is_none());
        // The setting is untouched: a wide window has the whole sidebar again.
        ui.cx.simulate_resize(wide);
        assert!(ui.maybe_bounds("collapse-sidebar").is_some());
        assert!(ui.maybe_bounds("rail-create").is_none());
    })
    .await;
}

/// A test's window cannot be pictured, so this is the way without the front: at once, everywhere.
/// The front itself is in `theme/wave/tests.rs`.
#[sqlx::test(migrations = "../../migrations")]
async fn the_theme_changes_by_its_shortcut_and_its_button(pool: PgPool) {
    use crate::theme;
    with_owner(pool, |ui| {
        let mode = |ui: &mut Ui| ui.cx.update(|_, cx| theme::palette(cx).mode);
        let before = mode(ui);
        ui.keys("ctrl-shift-l");
        ui.frame();
        assert_ne!(mode(ui), before);
        assert!(ui.maybe_bounds("search").is_some(), "the page stays");
        ui.click("theme");
        ui.frame();
        assert_eq!(mode(ui), before);
        ui.cx.update(|_, cx| cx.set_reduce_motion(true));
        ui.keys("ctrl-shift-l");
        assert_ne!(mode(ui), before, "at once with Reduce motion");
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_title_bar_makes_room_in_narrow_windows(pool: PgPool) {
    with_owner(pool, |ui| {
        let at = |ui: &mut Ui, width: f32| {
            ui.cx
                .simulate_resize(gpui::size(gpui::px(width), gpui::px(900.)));
            ui.maybe_bounds("search")
        };
        // `TitleBar.dc.html:15-17`: beside the sync state, then its icon alone, then gone.
        for (window, field) in [(900., 300.), (760., 260.), (700., 30.)] {
            let search = at(ui, window).expect("the search shows");
            assert_eq!(search.size.width, gpui::px(field), "at {window}");
            assert!(search.right() <= ui.bounds("theme").left(), "at {window}");
        }
        assert!(at(ui, 420.).is_none());
        ui.keys("ctrl-k");
        ui.type_text("Switch light or dark");
        assert!(
            ui.tree().to_string().contains("Switch light or dark theme"),
            "Ctrl+K still searches"
        );
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn settings_change_the_company_calendar(pool: PgPool) {
    fn calendar(ui: &mut Ui) -> protocol::CalendarRow {
        ui.root
            .read_with(&ui.app, |root, _| root.engine().model().calendar().clone())
            .unwrap()
    }
    with_owner(pool, |ui| {
        ui.keys("ctrl-shift-m");
        ui.until("the owner", |ui| ui.shows("ListItem", "Owner"));
        ui.click("settings-general");
        // The last working day stays; any other turns off and comes back with Undo.
        ui.click("work-day-4");
        ui.until("four days", |ui| !calendar(ui).week[4] && ui.pending() == 0);
        ui.keys("ctrl-z");
        ui.until("five days", |ui| calendar(ui).week[4]);
        for day in 0..5 {
            ui.click(&format!("work-day-{day}"));
        }
        assert!(ui.shows("Alert", "A week needs a working day"));
        assert!(calendar(ui).week[4]);

        assert!(ui.shows("Button", "Hours in a day, 8 hours. Change"));
        ui.click("day-hours");
        ui.type_text("7.5");
        ui.keys("enter");
        ui.until("7.5 hours", |ui| calendar(ui).day_minutes == 450);

        ui.click("add-day-off");
        ui.type_text("2099-01-15 Maghe Sankranti");
        assert!(ui.shows(
            "ListBoxOption",
            "Maghe Sankranti, Thursday, January 15, 2099"
        ));
        ui.keys("enter");
        ui.until("the day off", |ui| {
            ui.shows("Button", "Remove Maghe Sankranti") && ui.pending() == 0
        });
        ui.click("remove-day-off-0");
        assert!(ui.shows("Dialog", "Remove the day off “Maghe Sankranti”?"));
        ui.confirm();
        ui.until("removed", |ui| calendar(ui).days_off.is_empty());
        assert!(ui.shows("Alert", "Maghe Sankranti removed"));
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn settings_put_their_sections_on_top_in_a_narrow_window(pool: PgPool) {
    with_owner(pool, |ui| {
        ui.keys("ctrl-shift-m");
        ui.until("the owner", |ui| ui.shows("ListItem", "Owner"));
        ui.click("settings-general");
        // `Settings.dc.html:108`: beside the page, then a row above it that uses the full width.
        for (window, beside) in [(1440., true), (420., false)] {
            ui.cx
                .simulate_resize(gpui::size(gpui::px(window), gpui::px(900.)));
            let (list, page) = (ui.bounds("settings-sections"), ui.bounds("settings-page"));
            assert_eq!(list.right() <= page.left(), beside, "at {window}");
            assert_eq!(list.bottom() <= page.top(), !beside, "at {window}");
            assert!(page.size.width >= gpui::px(350.), "at {window}: {page:?}");
        }
        // The wheel moves the row of sections, and the table fits the page.
        scroll_down(ui, "settings-sections", 120.);
        ui.frame();
        ui.click("settings-members");
        let (table, page) = (ui.bounds("people-columns"), ui.bounds("settings-page"));
        assert!(
            table.left() >= page.left() && table.right() <= page.right(),
            "{table:?} {page:?}"
        );
    })
    .await;
}

/// Every popup on screen: menus, dialogs that hang on a button, and pickers' lists.
fn popups(ui: &mut Ui) -> Vec<(String, String)> {
    let floats = ["Menu", "Dialog", "ListBox"];
    let mut nodes = ui.nodes();
    nodes.retain(|(role, _)| floats.contains(&role.as_str()));
    nodes
}

/// The button `selector` opens a popup that its own press, a press anywhere else and Esc close.
fn opens_and_closes(ui: &mut Ui, selector: &str) {
    assert_eq!(popups(ui), [], "{selector}: nothing open yet");
    ui.click(selector);
    assert!(
        !popups(ui).is_empty(),
        "{selector} opens: {:#?}",
        ui.nodes()
    );
    ui.click(selector);
    assert_eq!(
        popups(ui),
        [],
        "a press on {selector} closes its popup for good"
    );

    let none = gpui::Modifiers::none();
    let window = ui.bounds("workspace");
    let bar = ui.bounds("sync-state");
    let outside = [
        // The bare title bar, which drags the window, and the page's foot.
        gpui::point(bar.left() - gpui::px(12.), bar.center().y),
        window.bottom_right() - gpui::point(gpui::px(6.), gpui::px(6.)),
    ];
    for at in outside {
        ui.click(selector);
        assert!(!popups(ui).is_empty(), "{selector} opens again");
        ui.cx.simulate_click(at, none);
        ui.cx.run_until_parked();
        assert_eq!(popups(ui), [], "a press at {at:?} closes {selector}");
    }
    ui.click(selector);
    assert!(!popups(ui).is_empty(), "{selector} opens a last time");
    ui.keys("escape");
    assert_eq!(popups(ui), [], "Esc closes {selector}");
}

#[sqlx::test(migrations = "../../migrations")]
async fn every_popup_closes_on_a_press_outside_its_button_and_esc(pool: PgPool) {
    with_owner(pool, |ui| {
        one_issue(ui);
        for button in ["workspace-switcher", "search", "sync-state", "account"] {
            opens_and_closes(ui, button);
        }
        for button in ["filter", "project-menu"] {
            opens_and_closes(ui, button);
        }
        for (key, buttons) in [
            ("ctrl-shift-i", &["insights-period", "insights-project"][..]),
            ("g r", &["export-report"]),
            ("g t", &["sheet-log-day"]),
            ("g b", &["backlog-sort"]),
            ("g a", &["timeline-filter"]),
            ("g m", &["work-group"]),
        ] {
            ui.keys(key);
            for button in buttons {
                opens_and_closes(ui, button);
            }
        }
        ui.keys("ctrl-shift-m");
        ui.until("the owner", |ui| ui.shows("ListItem", "Owner"));
        ui.click("settings-general");
        opens_and_closes(ui, "settings-zone");
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn one_menu_is_open_at_a_time_and_gives_the_keyboard_back(pool: PgPool) {
    with_owner(pool, |ui| {
        one_issue(ui);
        ui.click("account");
        ui.click("search");
        assert!(ui.shows("ListBox", "Results"), "{:#?}", ui.nodes());
        assert!(!ui.shows("Menu", "Account"), "the account menu went");
        ui.keys("escape");
        assert!(ui.focused().starts_with("Search tasks"), "{}", ui.focused());

        // The filter's menu goes when the account's opens, and the other way round.
        ui.click("filter");
        ui.click("account");
        assert_eq!(popups(ui), [("Menu".to_owned(), "Account".to_owned())]);
        // A picker or a dialog opened from the keyboard takes the menu's place.
        ui.keys("ctrl-k");
        assert!(!ui.shows("Menu", "Account"));
        ui.keys("escape");
        assert!(ui.focused().starts_with("Account menu"), "{}", ui.focused());
        ui.press("enter");
        assert!(ui.shows("Menu", "Account"), "Enter opens it");
        ui.keys(&["down"; 9].join(" "));
        ui.press("enter");
        assert!(ui.shows("Region", "Settings"), "Enter picks Settings");
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_rails_account_menu_shows_who_is_signed_in(pool: PgPool) {
    with_owner(pool, |ui| {
        one_issue(ui);
        ui.keys("ctrl-\\");
        ui.wait(400);
        ui.frame();
        opens_and_closes(ui, "rail-account");
        ui.click("rail-account");
        ui.keys("down down down down down down down down down");
        assert_eq!(ui.focused(), "Settings");
        ui.keys("down");
        ui.press("enter");
        assert!(!ui.shows("Menu", "Account"), "a row closes it");
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_timesheets_task_menu_closes_like_the_others(pool: PgPool) {
    with_owner(pool, |ui| {
        sheet_of_two(ui);
        opens_and_closes(ui, "sheet-log-task");
    })
    .await;
}

/// A press at the window's bottom right corner, on nothing.
fn press_corner(ui: &mut Ui) {
    let corner = ui.bounds("workspace").bottom_right() - gpui::point(gpui::px(6.), gpui::px(6.));
    ui.cx.simulate_click(corner, gpui::Modifiers::none());
    ui.cx.run_until_parked();
}

#[sqlx::test(migrations = "../../migrations")]
async fn pickers_and_dialogs_close_on_a_press_outside(pool: PgPool) {
    with_owner(pool, |ui| {
        one_issue(ui);
        let row = ui.focused();
        for key in ["s", "p", "a", "ctrl-k"] {
            ui.keys(key);
            assert!(!popups(ui).is_empty(), "{key} opens: {:#?}", ui.nodes());
            press_corner(ui);
            assert_eq!(popups(ui), [], "{key}: a press outside closes it");
            assert_eq!(ui.focused(), row, "{key}: the keyboard is back on the row");
        }
        ui.right_click("row-WEB-1");
        assert!(!popups(ui).is_empty(), "{:#?}", ui.nodes());
        press_corner(ui);
        assert_eq!(popups(ui), [], "the row's own menu");

        for (key, text) in [("c", "Half a title"), ("ctrl-shift-n", "Half a name")] {
            ui.keys(key);
            assert!(!popups(ui).is_empty(), "{key} opens a dialog");
            press_corner(ui);
            assert_eq!(popups(ui), [], "{key}: an empty dialog goes");
            ui.keys(key);
            ui.type_text(text);
            press_corner(ui);
            assert!(!popups(ui).is_empty(), "{key}: typed text is not lost");
            ui.keys("escape");
            if ui.shows("Dialog", "Discard this ") {
                ui.confirm();
            }
            assert_eq!(popups(ui), [], "{key}: Esc still closes it");
        }
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_face_narrows_each_page_to_that_persons_tasks(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Hers", "Nobody's"]);
        ui.until("saved", |ui| ui.pending() == 0);
        ui.keys("j");
        ui.keys("a");
        ui.type_text("ada");
        ui.keys("enter");
        ui.until("saved", |ui| ui.pending() == 0);
        let shows = |ui: &mut Ui, title: &str| {
            let nodes = ui.nodes();
            nodes.iter().any(|(_, name)| name.contains(title))
        };
        for (key, stack) in [
            (None, "project-people"),
            (Some("g b"), "backlog-team"),
            (Some("g a"), "timeline-team"),
        ] {
            if let Some(key) = key {
                ui.keys(key);
            }
            let face = format!("{stack}-0");
            ui.until(stack, |ui| ui.maybe_bounds(&face).is_some());
            assert!(ui.shows("Group", "1 person"), "{:#?}", ui.nodes());
            assert_eq!(toggled(ui, "Button", "ada, Lead").as_deref(), Some("False"));
            let both = [shows(ui, "Hers"), shows(ui, "Nobody's")];
            assert_eq!(both, [true, true], "{stack}: {:#?}", ui.nodes());
            ui.click(&face);
            assert_eq!(toggled(ui, "Button", "ada, Lead").as_deref(), Some("True"));
            let left = [shows(ui, "Hers"), shows(ui, "Nobody's")];
            // One of the two is hers: which one depends on the row J landed on.
            assert_eq!(left.iter().filter(|shown| **shown).count(), 1, "{stack}");
            ui.press("enter");
            assert_eq!(
                [shows(ui, "Hers"), shows(ui, "Nobody's")],
                [true, true],
                "{stack}: again brings everyone back"
            );
        }
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_people_list_ticks_who_is_shown_and_leads_to_invite(pool: PgPool) {
    with_owner(pool, |ui| {
        one_issue(ui);
        opens_and_closes(ui, "project-people-more");
        assert_eq!(ui.focused(), "Show everyone", "the keyboard is back");
        ui.press("enter");
        assert!(ui.shows("ListBox", "Find someone"), "{:#?}", ui.nodes());
        assert!(ui.shows("ListBoxOption", "ada, Lead"), "{:#?}", ui.nodes());
        ui.keys("enter");
        assert!(ui.shows("ListBox", "Find someone"), "it stays for the next");
        assert_eq!(toggled(ui, "Button", "ada, Lead").as_deref(), Some("True"));
        ui.type_text("invite");
        ui.keys("enter");
        assert!(ui.shows("Region", "Settings"), "{:#?}", ui.nodes());

        // Documents has no tasks: a face opens the board with theirs.
        ui.keys("g d");
        ui.until("documents", |ui| ui.maybe_bounds("docs-team-0").is_some());
        ui.click("docs-team-0");
        assert_eq!(toggled(ui, "Button", "ada, Lead").as_deref(), Some("True"));
        assert!(ui.maybe_bounds("project-people-0").is_some());
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn settings_profile_is_changed_by_keyboard_and_mouse(pool: PgPool) {
    with_owner(pool, |ui| {
        ui.keys("ctrl-shift-m");
        ui.until("the owner", |ui| ui.shows("ListItem", "Owner"));
        ui.click("settings-profile");
        assert!(ui.shows("Heading", "Profile"), "{:#?}", ui.nodes());
        // Past Preferences, Voice and sounds, Shortcuts, About, General, Members, Roles, Security, Audit log, Files,
        // Emoji, Rates, Integrations and the picture.
        for _ in 0..15 {
            ui.keys("tab");
        }
        assert_eq!(ui.focused(), "Name");
        ui.keys("ctrl-a");
        ui.type_text("Ada Byron");
        ui.keys("tab");
        assert_eq!(ui.focused(), "Job title", "Tab leaves the field");
        ui.until("saved", |ui| ui.shows("Alert", "Profile saved"));
        ui.until("the new name", |ui| {
            ui.shows("Button", "Account menu for Ada Byron")
        });
        ui.type_text("Engineer");
        ui.press("enter");
        ui.until("the server to confirm", |ui| ui.pending() == 0);
        let me = |ui: &mut Ui| {
            ui.root
                .read_with(&ui.app, |root, _| {
                    let model = root.engine().model();
                    model.member(model.me()).cloned().unwrap()
                })
                .unwrap()
        };
        let row = me(ui);
        assert_eq!((&*row.name, &*row.title), ("Ada Byron", "Engineer"));

        // Esc gives up what was typed, and Settings stays.
        ui.type_text(" and more");
        ui.keys("escape");
        assert!(ui.shows("Heading", "Profile"), "{:#?}", ui.nodes());
        assert_eq!(me(ui).title, "Engineer");

        ui.click("usual-day");
        ui.type_text("9:30 - 17:00");
        ui.keys("enter");
        ui.until("the usual day", |ui| {
            ui.shows(
                "Button",
                "Usual start and finish, 9:30 am – 5:00 pm. Change",
            )
        });
        ui.click("week-hours");
        ui.type_text("36");
        ui.keys("enter");
        ui.until("the week", |ui| {
            ui.shows("Button", "Agreed hours a week, 36 hours. Change")
        });
        ui.until("saved", |ui| ui.pending() == 0);
        let row = me(ui);
        assert_eq!(
            (row.starts, row.ends, row.week_minutes),
            (Some(570), Some(1020), 2160)
        );
        ui.keys("ctrl-z");
        ui.until("Undo", |ui| {
            ui.shows("Button", "Agreed hours a week, 40 hours. Change")
        });
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_backlog_charts_its_size_and_types_and_hides_them(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login", "Write docs"]);
        ui.until("saved", |ui| ui.pending() == 0);
        ui.keys("g b");
        assert!(ui.shows("Region", "Backlog"), "{:#?}", ui.nodes());
        assert!(!ui.shows("Group", "Size of the backlog"), "folded at first");
        ui.click("backlog-insights");
        ui.until("the open tasks", |ui| {
            ui.shows("Image", "Now: Open 2 tasks")
        });
        assert!(
            ui.shows("ListItem", "Chores, 100%, 2 items"),
            "without estimates it counts items: {:#?}",
            ui.nodes()
        );
        assert!(ui.shows("Group", "Backlog health"), "{:#?}", ui.nodes());
        assert!(ui.shows("Group", "Waiting to be planned, 0 pts, 2 items"));
        assert!(ui.shows("Group", "Without an owner, 2 items, Assign before planning"));
        ui.click("backlog-insights");
        assert!(!ui.shows("Group", "Size of the backlog"));
    })
    .await;
}

/// The fields say what is stored again when what was typed is no name.
#[sqlx::test(migrations = "../../migrations")]
async fn settings_profile_refuses_an_empty_name(pool: PgPool) {
    with_owner(pool, |ui| {
        ui.keys("ctrl-shift-m");
        ui.until("the owner", |ui| ui.shows("ListItem", "Owner"));
        ui.click("settings-profile");
        for _ in 0..15 {
            ui.keys("tab");
        }
        ui.keys("ctrl-a backspace tab");
        ui.until("why", |ui| {
            ui.shows("Alert", "A name is 1 to 100 characters.")
        });
        assert_eq!(ui.pending(), 0);
        // Closing Settings saves what was typed last.
        ui.type_text("Founder");
        ui.click("home-entry");
        assert!(!ui.shows("Heading", "Profile"), "{:#?}", ui.nodes());
        let title = ui
            .root
            .read_with(&ui.app, |root, _| {
                let model = root.engine().model();
                model.member(model.me()).unwrap().title.clone()
            })
            .unwrap();
        assert_eq!(title, "Founder");
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn settings_security_changes_sign_in_and_ends_devices(pool: PgPool) {
    let world = World::start(pool).await;
    let phone = world.token(world.owner).await;
    let token = world.token(world.owner).await;
    sqlx::query("UPDATE sessions SET provider = 'google', device_name = CASE WHEN access_hash = sha256($1::bytea) \
                 THEN 'Phone' ELSE '' END")
        .bind(phone.as_bytes())
        .execute(&world.pool)
        .await
        .unwrap();
    let (server, workspace, owner) = (world.server, world.workspace, world.owner);
    tokio::task::spawn_blocking(move || {
        let ui = &mut Ui::open(server, workspace, owner, &token);
        ui.until("online", Ui::online);
        ui.keys("ctrl-shift-m");
        ui.until("the owner", |ui| ui.shows("ListItem", "Owner"));
        ui.click("settings-security");
        ui.until("the devices", |ui| {
            ui.shows("ListItem", "Unnamed device, this device")
        });
        assert!(
            ui.shows("ListItem", "Phone, Last used "),
            "{:#?}",
            ui.nodes()
        );
        ui.click("end-device-1");
        ui.confirm();
        ui.until("signed out", |ui| {
            ui.shows("Alert", "Signed out of Phone") && !ui.shows("ListItem", "Phone")
        });

        assert_eq!(
            toggled(ui, "Switch", "Microsoft sign-in").as_deref(),
            Some("True")
        );
        ui.click("sign-in-microsoft");
        ui.confirm();
        ui.click("sign-in-github");
        ui.confirm();
        ui.until("saved", |ui| ui.pending() == 0);
        assert_eq!(
            toggled(ui, "Switch", "Microsoft sign-in").as_deref(),
            Some("False")
        );
        // The last one stays.
        ui.click("sign-in-google");
        assert!(
            ui.shows("Alert", "Keep at least one way to sign in"),
            "{:#?}",
            ui.nodes()
        );
        assert_eq!(
            toggled(ui, "Switch", "Google sign-in").as_deref(),
            Some("True")
        );

        // By keyboard from the last switch: its menu opens on what holds now.
        ui.keys("tab tab tab");
        assert!(
            ui.focused().starts_with("Sign out when idle"),
            "{}",
            ui.focused()
        );
        ui.press("enter");
        assert!(ui.shows("Menu", "Sign out when idle"), "{:#?}", ui.nodes());
        ui.keys("escape");
        ui.click("sign-out-idle");
        ui.click("idle-7");
        ui.until("saved", |ui| {
            ui.pending() == 0 && ui.shows("Button", "Sign out when idle, After 7 days. Change")
        });
    })
    .await
    .unwrap();
}

/// What a code app shows for `secret`; the database counts it, as the app has nothing for it.
async fn code_for(pool: &PgPool, secret: &str) -> String {
    let letters = secret.bytes().filter(|letter| *letter != b' ');
    let bits = letters.flat_map(|letter| {
        let all = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
        let at = all.iter().position(|one| *one == letter).unwrap();
        format!("{at:05b}").into_bytes()
    });
    let bits: Vec<u8> = bits.collect();
    let key: Vec<u8> = (bits.as_chunks::<8>().0.iter())
        .map(|byte| u8::from_str_radix(std::str::from_utf8(byte).unwrap(), 2).unwrap())
        .collect();
    let step = std::time::UNIX_EPOCH.elapsed().unwrap().as_secs() / 30;
    sqlx::query("CREATE EXTENSION IF NOT EXISTS pgcrypto")
        .execute(pool)
        .await
        .unwrap();
    let mac: Vec<u8> = sqlx::query_scalar("SELECT hmac(int8send($1), $2, 'sha1')")
        .bind(i64::try_from(step).unwrap())
        .bind(key)
        .fetch_one(pool)
        .await
        .unwrap();
    let at = usize::from(mac[19] & 15);
    let four = u32::from_be_bytes(mac[at..at + 4].try_into().unwrap());
    format!("{:06}", (four & 0x7FFF_FFFF) % 1_000_000)
}

#[sqlx::test(migrations = "../../migrations")]
async fn settings_security_says_who_gets_in(pool: PgPool) {
    server::offer_second_step("a key for tests, which nobody uses").unwrap();
    let world = World::start(pool).await;
    let token = world.token(world.owner).await;
    let runtime = tokio::runtime::Handle::current();
    let (server, workspace, owner) = (world.server, world.workspace, world.owner);
    let pool = world.pool.clone();
    tokio::task::spawn_blocking(move || {
        let ui = &mut Ui::open(server, workspace, owner, &token);
        ui.until("online", Ui::online);
        ui.keys("ctrl-shift-m");
        ui.until("the owner", |ui| ui.shows("ListItem", "Owner"));
        ui.click("settings-security");
        ui.until("the rules", |ui| {
            ui.shows("Switch", "Ask for a second step")
        });

        ui.click("sign-out-again");
        ui.click("again-30");
        ui.until("saved", |ui| {
            ui.pending() == 0 && ui.shows("Button", "Sign in again, After 30 days. Change")
        });

        // What is no address is said in the dialog, and nothing is sent.
        ui.click("entry-domains");
        assert!(ui.shows("Dialog", "Who can get in"), "{:#?}", ui.nodes());
        ui.type_text("not one");
        ui.press("enter");
        assert!(
            ui.shows("Alert", "Write up to ten endings"),
            "{:#?}",
            ui.nodes()
        );
        ui.keys("ctrl-a");
        ui.type_text("Example.com");
        ui.press("enter");
        assert!(!ui.shows("Dialog", "Who can get in"));
        ui.until("saved", |ui| {
            ui.pending() == 0 && ui.shows("Alert", "Only these addresses")
        });

        // Whoever asks for a code has one first.
        ui.click("entry-code");
        ui.until("the set-up", |ui| {
            ui.shows("Dialog", "Set up your second step")
        });
        let nodes = ui.nodes();
        let key = nodes
            .iter()
            .find(|(role, text)| role == "Label" && text.len() == 39);
        let key = key
            .unwrap_or_else(|| panic!("no key: {nodes:#?}"))
            .1
            .clone();
        ui.type_text("000000");
        ui.press("enter");
        ui.until("refused", |ui| ui.shows("Alert", "That code is not right"));
        ui.keys("ctrl-a");
        ui.type_text(&runtime.block_on(code_for(&pool, &key)));
        ui.press("enter");
        ui.until("the spare codes", |ui| {
            ui.shows("Dialog", "Your second step is on")
        });
        // One key pressed too early does not take them away.
        ui.press("escape");
        assert!(ui.shows("Dialog", "Your second step is on"));
        assert!(
            ui.shows("Status", "Without them a lost phone"),
            "{:#?}",
            ui.nodes()
        );
        ui.press("escape");
        assert!(!ui.shows("Dialog", "Your second step is on"));
        ui.click("entry-code");
        ui.confirm();
        ui.until("asked for", |ui| {
            ui.pending() == 0 && ui.shows("Alert", "Everyone needs a second step now")
        });
        assert!(ui.online(), "the owner stays in");

        ui.click("settings-profile");
        ui.until("my own", |ui| {
            ui.shows("Button", "Turn off your second step")
        });
    })
    .await
    .unwrap();
}

/// `count` entries about access by the owner, a minute apart, the first the newest.
async fn write_audit(world: &World, count: i32) {
    let mut tx = world.pool.begin().await.unwrap();
    sqlx::query("SELECT set_config('app.workspace_id', $1, true)")
        .bind(world.workspace.to_string())
        .execute(&mut *tx)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO audit_log (id, workspace_id, at, actor_id, kind, what, device) \
         SELECT gen_random_uuid(), $1, now() - make_interval(mins => n), $2, \
                CASE WHEN n % 2 = 0 THEN 'role' ELSE 'private' END, 'Entry ' || n, 'STUDIO-PC' \
         FROM generate_series(1, $3) n",
    )
    .bind(world.workspace.as_uuid())
    .bind(world.owner.as_uuid())
    .bind(count)
    .execute(&mut *tx)
    .await
    .unwrap();
    tx.commit().await.unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn settings_audit_log_is_filtered_searched_paged_and_exported(pool: PgPool) {
    let world = World::start(pool).await;
    write_audit(&world, 60).await;
    let token = world.token(world.owner).await;
    let (server, workspace, owner) = (world.server, world.workspace, world.owner);
    tokio::task::spawn_blocking(move || {
        let ui = &mut Ui::open(server, workspace, owner, &token);
        ui.until("online", Ui::online);
        ui.keys("ctrl-shift-m");
        ui.until("the owner", |ui| ui.shows("ListItem", "Owner"));
        ui.click("settings-audit");
        ui.until("the log", |ui| ui.shows("List", "Audit log"));
        assert_eq!(ui.items_in("Audit log").len(), 50);
        let first = ui.items_in("Audit log")[0].clone();
        assert!(first.ends_with("ada: Entry 1, from STUDIO-PC"), "{first}");
        assert!(!ui.shows("Button", "Show older entries"));
        assert!(
            ui.shows("Status", "1 to 50 of 60 entries"),
            "{:#?}",
            ui.nodes()
        );
        let down = |ui: &mut Ui| {
            for _ in 0..12 {
                scroll_down(ui, "settings-page", 400.);
            }
        };
        down(ui);
        assert!(ui.shows("Button", "No previous page"));
        ui.click("audit-next");
        ui.until("the second page", |ui| ui.items_in("Audit log").len() == 10);
        let first = ui.items_in("Audit log")[0].clone();
        assert!(first.ends_with("ada: Entry 51, from STUDIO-PC"), "{first}");
        assert!(ui.shows("Status", "51 to 60 of 60 entries"));
        assert!(ui.shows("Button", "No next page"));

        // Fewer rows a page: the first of them stays in sight.
        down(ui);
        ui.click("audit-size-25");
        ui.until("the third page of three", |ui| {
            ui.shows("Status", "51 to 60 of 60 entries") && ui.shows("Button", "Page 3 of 3")
        });
        down(ui);
        ui.click("audit-page-2");
        ui.until("the page in the middle", |ui| {
            ui.items_in("Audit log").len() == 25
        });
        let first = ui.items_in("Audit log")[0].clone();
        assert!(first.ends_with("ada: Entry 26, from STUDIO-PC"), "{first}");
        assert!(
            ui.bounds("audit-roles").top() > gpui::px(0.),
            "another page shows from its top"
        );

        // A filter starts again at the first page.
        ui.click("audit-roles");
        ui.until("the roles", |ui| {
            ui.shows("Status", "1 to 25 of 30 entries") && ui.items_in("Audit log").len() == 25
        });
        ui.keys("tab tab tab tab tab tab");
        assert_eq!(ui.focused(), "Search the log");
        ui.type_text("entry 12");
        ui.wait(300);
        ui.until("what was searched", |ui| {
            ui.shows("List", "Audit log") && ui.items_in("Audit log").len() == 1
        });
        ui.type_text("34");
        ui.wait(300);
        ui.until("nothing", |ui| ui.shows("Label", "Nothing found"));

        let folder = std::env::temp_dir().join(format!("loomis-audit-{}", uuid::Uuid::now_v7()));
        std::fs::create_dir_all(&folder).unwrap();
        ui.click("audit-export");
        ui.until("where to save", |ui| ui.app.did_prompt_for_new_path());
        let chosen = folder.join("log.csv");
        ui.app.simulate_new_path_selection(|_| Some(chosen.clone()));
        ui.until("the export", |ui| ui.shows("Alert", "Exported log.csv to "));
        let text = std::fs::read_to_string(&chosen).unwrap();
        assert!(text.starts_with("time_utc,name,"), "{text}");
        assert_eq!(text.lines().count(), 1, "only what the filters let through");
        std::fs::remove_dir_all(&folder).unwrap();
    })
    .await
    .unwrap();
}

/// A press on an entry shows where it was done from, and leads to all else done from there.
#[sqlx::test(migrations = "../../migrations")]
async fn settings_audit_log_tells_all_it_knows_of_an_entry(pool: PgPool) {
    let world = World::start(pool).await;
    write_audit(&world, 4).await;
    let mut tx = world.pool.begin().await.unwrap();
    sqlx::query("SELECT set_config('app.workspace_id', $1, true)")
        .bind(world.workspace.to_string())
        .execute(&mut *tx)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO audit_log (id, workspace_id, at, actor_id, kind, what, device, ip, app, provider) \
         SELECT gen_random_uuid(), $1, now() - make_interval(days => 40 * n), $2, 'work', \
                'Archived the project ' || n, 'FIELD-PC', '203.0.113.9', 'Loomis/0.4.0 (windows)', \
                'google' \
         FROM generate_series(0, 1) n",
    )
    .bind(world.workspace.as_uuid())
    .bind(world.owner.as_uuid())
    .execute(&mut *tx)
    .await
    .unwrap();
    tx.commit().await.unwrap();
    let token = world.token(world.owner).await;
    let (server, workspace, owner) = (world.server, world.workspace, world.owner);
    tokio::task::spawn_blocking(move || {
        let ui = &mut Ui::open(server, workspace, owner, &token);
        ui.until("online", Ui::online);
        ui.keys("ctrl-shift-m");
        ui.until("the owner", |ui| ui.shows("ListItem", "Owner"));
        ui.click("settings-audit");
        let entries = |ui: &mut Ui, many: usize| {
            ui.until("the entries", |ui| {
                ui.shows("List", "Audit log") && ui.items_in("Audit log").len() == many
            });
        };
        entries(ui, 6);
        assert!(ui.shows("Heading", "Today"), "{:#?}", ui.nodes());
        assert!(!ui.shows("Button", "Clear the filters"));

        ui.click("audit-row-0");
        for fact in [
            "App: Loomis 0.4.0 on Windows",
            "Address: 203.0.113.9",
            "Signed in with: Google",
            "Sign-in ID: Not recorded",
            "Device: FIELD-PC",
        ] {
            assert!(ui.shows("Label", fact), "{fact}: {:#?}", ui.nodes());
        }
        ui.click("audit-of-address");
        entries(ui, 2);
        assert!(!ui.shows("Group", "Details of the entry"));
        ui.click("audit-since");
        ui.keys("down down down");
        assert_eq!(ui.focused(), "Last 30 days");
        ui.press("enter");
        entries(ui, 1);
        ui.click("audit-clear");
        entries(ui, 6);

        // Between two days, picked or typed; the last one counts too.
        ui.click("audit-since");
        ui.keys("up");
        assert_eq!(ui.focused(), "Pick dates…");
        ui.press("enter");
        assert!(
            ui.shows("Button", "First day, Not set"),
            "{:#?}",
            ui.nodes()
        );
        let day = super::planning::today().plus(-40);
        ui.type_text(&format!("{day} to {day}"));
        ui.press("enter");
        entries(ui, 1);
        assert!(ui.items_in("Audit log")[0].contains("Archived the project 1"));
        ui.click("audit-clear");
        entries(ui, 6);

        ui.click("audit-person");
        ui.keys("down");
        assert_eq!(ui.focused(), "ada");
        ui.press("enter");
        entries(ui, 6);
        ui.click("audit-work");
        entries(ui, 2);
    })
    .await
    .unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn settings_invite_link_is_turned_on_copied_and_reset(pool: PgPool) {
    with_owner(pool, |ui| {
        ui.until("online", Ui::online);
        ui.keys("ctrl-shift-m");
        ui.until("the link", |ui| ui.shows("Switch", "Invite link"));
        assert!(!ui.shows("Button", "Copy invite link"));
        ui.click("invite-link-on");
        ui.until("the address", |ui| ui.shows("Button", "Copy invite link"));
        assert!(ui.shows("Alert", "The invite link is on"));
        let copy = |ui: &mut Ui| {
            ui.click("invite-link-copy");
            let copied = ui.cx.read_from_clipboard();
            copied.and_then(|item| item.text()).unwrap()
        };
        let old = copy(ui);
        assert!(old.contains("/join/"), "{old}");
        // Reset is the next stop after Copy.
        ui.keys("tab");
        assert_eq!(ui.focused(), "Reset invite link");
        ui.press("enter");
        ui.confirm();
        ui.until("another address", |ui| {
            ui.shows("Alert", "The old link no longer works")
        });
        assert_ne!(copy(ui), old);
        ui.click("invite-link-on");
        ui.confirm();
        ui.until("off", |ui| !ui.shows("Button", "Copy invite link"));
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn settings_invite_link_needs_a_company_address(pool: PgPool) {
    let world = World::start(pool).await;
    sqlx::query("UPDATE users SET email = 'ada@gmail.com' WHERE id = $1")
        .bind(world.owner.as_uuid())
        .execute(&world.pool)
        .await
        .unwrap();
    let token = world.token(world.owner).await;
    let (server, workspace, owner) = (world.server, world.workspace, world.owner);
    tokio::task::spawn_blocking(move || {
        let ui = &mut Ui::open(server, workspace, owner, &token);
        ui.until("online", Ui::online);
        ui.keys("ctrl-shift-m");
        ui.until("the owner", |ui| ui.shows("ListItem", "Owner"));
        ui.until("the answer", |ui| {
            !ui.shows("Status", "Loading the invite link")
        });
        assert!(!ui.shows("Switch", "Invite link"), "{:#?}", ui.nodes());
        assert!(
            !ui.shows("Alert", "Loomis could not load"),
            "{:#?}",
            ui.nodes()
        );
    })
    .await
    .unwrap();
}

/// The audit log says why it is not there, and comes once it can: on Try again after a failure,
/// and by itself after the connection returns.
#[sqlx::test(migrations = "../../migrations")]
async fn settings_audit_log_says_when_it_failed_or_is_offline(pool: PgPool) {
    let world = World::start(pool).await;
    write_audit(&world, 3).await;
    let token = world.token(world.owner).await;
    let (workspace, owner, pool) = (world.workspace, world.owner, world.pool.clone());
    let spare = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = spare.local_addr().unwrap();
    drop(spare);
    let main = tokio::runtime::Handle::current();
    tokio::task::spawn_blocking(move || {
        // A server on its own runtime, so dropping that cuts every connection at once.
        let serve = || {
            let runtime = tokio::runtime::Runtime::new().unwrap();
            let options = (*pool.connect_options()).clone();
            runtime.spawn(async move {
                let pool = PgPool::connect_lazy_with(options);
                let listener = TcpListener::bind(address).await.unwrap();
                Box::pin(server::serve(
                    listener,
                    pool,
                    None,
                    None,
                    None,
                    std::future::pending(),
                ))
                .await
            });
            runtime
        };
        let rename = |sql: &'static str| {
            main.block_on(sqlx::query(sql).execute(&pool)).unwrap();
        };
        let first = serve();
        let ui = &mut Ui::open(address, workspace, owner, &token);
        ui.until("online", Ui::online);
        ui.keys("ctrl-shift-m");
        ui.until("the owner", |ui| ui.shows("ListItem", "Owner"));
        rename("ALTER TABLE audit_log RENAME TO audit_log_away");
        ui.click("settings-audit");
        ui.until("why", |ui| {
            ui.shows("Alert", "Loomis could not load the audit log.")
        });
        rename("ALTER TABLE audit_log_away RENAME TO audit_log");
        ui.click("audit-waiting-retry");
        ui.until("the log", |ui| ui.shows("List", "Audit log"));

        first.shutdown_background();
        ui.until("the offline banner", |ui| ui.shows("Status", "Offline"));
        ui.click("settings-security");
        ui.click("settings-audit");
        assert!(
            ui.shows("Status", "You’re offline. Loomis shows the audit log"),
            "{:#?}",
            ui.nodes()
        );
        let second = serve();
        ui.until("the log again", |ui| ui.shows("List", "Audit log"));
        second.shutdown_background();
    })
    .await
    .unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_timesheet_draws_its_days_and_projects_on_the_week_tab(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login"]);
        ui.until("saved", |ui| ui.pending() == 0);
        ui.keys("g t");
        assert!(
            ui.shows("Label", "Nothing logged yet."),
            "{:#?}",
            ui.nodes()
        );
        ui.keys("escape j shift-t");
        ui.type_text("2h");
        ui.keys("enter");
        ui.until("saved", |ui| ui.pending() == 0);
        ui.keys("g t");
        assert!(
            ui.shows("ListItem", "Website, 100%, 2h 00m"),
            "{:#?}",
            ui.nodes()
        );
        let today = usize::try_from(super::planning::weekday(super::planning::today())).unwrap();
        let bar = format!("sheet-days-bar-{today}");
        assert!(ui.bounds(&bar).size.width > gpui::px(0.));
        assert!(ui.shows("Group", "Day by day"));
        ui.click("sheet-tab-calendar");
        assert!(
            !ui.shows("Group", "Day by day"),
            "the calendar stays as it was"
        );
        assert!(ui.shows("Group", "Where the week went, 2h 00m logged"));
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn people_shows_logged_time_a_persons_page_and_who_can_see_it(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login"]);
        ui.until("saved", |ui| ui.pending() == 0);
        ui.keys("escape j shift-t");
        ui.type_text("2h");
        ui.keys("enter");
        ui.until("saved", |ui| ui.pending() == 0);

        ui.keys("g p");
        assert!(ui.shows("Region", "People"), "{:#?}", ui.nodes());
        assert!(ui.shows("Button", "People, G then P"));
        ui.until("the people", |ui| ui.shows("ListItem", "2 h logged"));
        assert!(ui.shows("Group", "Hours logged, 2 h"), "{:#?}", ui.nodes());
        assert!(
            !ui.shows("ListItem", "Usual range"),
            "one person has no usual range"
        );

        // The table is walked with the arrows, Enter opens the page and Esc comes back.
        ui.keys("j");
        assert!(ui.focused().starts_with("Open "), "{}", ui.focused());
        ui.press("enter");
        ui.until("the page", |ui| ui.shows("Group", "Hours each week"));
        assert!(ui.shows("Group", "Hours logged, 2 h"), "{:#?}", ui.nodes());
        ui.click("work-tab-work");
        assert!(
            ui.shows("ListItem", "Fix login, Website"),
            "{:#?}",
            ui.nodes()
        );
        ui.click("work-tab-log");
        assert!(
            ui.shows("ListItem", "Logged 2h on Fix login"),
            "{:#?}",
            ui.nodes()
        );

        ui.click("work-access");
        assert!(ui.shows("Dialog", "Who can see this"));
        assert_eq!(ui.focused(), "Close");
        ui.until("the views", |ui| {
            ui.shows("Heading", "Recent views") && !ui.shows("Status", "Loading")
        });
        assert!(ui.shows("ListItem", "See everyone."), "{:#?}", ui.nodes());
        ui.keys("tab tab");
        assert_eq!(ui.focused(), "Close", "Tab stays in the sheet");
        ui.keys("escape");
        assert!(!ui.shows("Dialog", "Who can see this"));
        assert_eq!(ui.focused(), "Who can see this");

        ui.keys("escape");
        ui.until("everyone again", |ui| ui.shows("List", "People"));
        ui.click("work-period");
        ui.keys("down");
        ui.press("enter");
        ui.until("eight weeks", |ui| ui.shows("Group", "Over 8 weeks"));
        ui.keys("escape");
        assert!(!ui.shows("Region", "People"), "{:#?}", ui.nodes());
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_member_goes_to_their_own_page_and_a_guest_has_none(pool: PgPool) {
    let world = World::start(pool).await;
    let (dana, guest) = (world.member("member").await, world.member("guest").await);
    world.rename(dana, "dana").await;
    let tokens = [world.token(dana).await, world.token(guest).await];
    let (server, workspace) = (world.server, world.workspace);
    tokio::task::spawn_blocking(move || {
        let [member, visitor] = tokens;
        {
            let ui = &mut Ui::open(server, workspace, dana, &member);
            ui.until("the row", |ui| ui.shows("Button", "People, G then P"));
            ui.click("people-entry");
            ui.until("their page", |ui| ui.shows("Heading", "dana"));
            assert!(!ui.shows("Button", "Back to People"));
            assert!(!ui.shows("Button", "Export"));
            ui.until("the numbers", |ui| ui.shows("Group", "Hours each week"));
            ui.keys("escape");
            assert!(!ui.shows("Region", "People"), "{:#?}", ui.nodes());
        }
        let ui = &mut Ui::open(server, workspace, guest, &visitor);
        ui.until("online", Ui::online);
        ui.until("settings", |ui| {
            ui.shows("Button", "Settings, Ctrl+Shift+M")
        });
        assert!(!ui.shows("Button", "People, G then P"));
        ui.keys("g p");
        assert!(!ui.shows("Region", "People"), "{:#?}", ui.nodes());
    })
    .await
    .unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn members_opens_a_persons_work_and_the_audit_log_notes_it(pool: PgPool) {
    let world = World::start(pool).await;
    let dana = world.member("member").await;
    world.rename(dana, "dana").await;
    let token = world.token(world.owner).await;
    let (server, workspace, owner) = (world.server, world.workspace, world.owner);
    tokio::task::spawn_blocking(move || {
        let ui = &mut Ui::open(server, workspace, owner, &token);
        ui.until("online", Ui::online);
        ui.keys("ctrl-shift-m");
        ui.until("Dana", |ui| ui.shows("ListItem", "dana"));
        // In a narrow window what may be changed stands under the name, and all of it in reach.
        let (more, seats) = (format!("more-{dana}"), format!("finance-{dana}"));
        for (width, under) in [(1440., false), (820., true), (420., true)] {
            ui.cx
                .simulate_resize(gpui::size(gpui::px(width), gpui::px(900.)));
            let (page, more, seats) = (
                ui.bounds("settings-page"),
                ui.bounds(&more),
                ui.bounds(&seats),
            );
            assert!(more.right() < page.right(), "{width}: {more:?}");
            assert_eq!(seats.top() > more.bottom(), under, "{width}: {seats:?}");
        }
        ui.cx
            .simulate_resize(gpui::size(gpui::px(1440.), gpui::px(900.)));
        ui.click(&more);
        assert!(ui.shows("MenuItem", "See their work"), "{:#?}", ui.nodes());
        ui.press("enter");
        ui.until("their page", |ui| {
            ui.shows("Heading", "dana") && ui.shows("Group", "Hours each week")
        });
        ui.click("work-access");
        ui.until("the opening", |ui| {
            ui.shows("ListItem", "Opened dana's page (dana@example.com)")
        });
    })
    .await
    .unwrap();
}

/// People gives way to whichever page opens next, and no other page stays under it.
#[sqlx::test(migrations = "../../migrations")]
async fn people_gives_way_to_every_other_page(pool: PgPool) {
    with_owner(pool, |ui| {
        new_project(ui, "Website");
        ui.until("saved", |ui| ui.pending() == 0);
        for keys in [
            "g h",
            "g i",
            "g c",
            "g m",
            "g t",
            "g r",
            "g q",
            "g a",
            "g d",
            "g s",
            "g b",
            "ctrl-shift-m",
            "ctrl-shift-b",
            "ctrl-shift-g",
        ] {
            ui.click("people-entry");
            assert!(ui.shows("Region", "People"), "before {keys}");
            ui.keys(keys);
            assert!(
                !ui.shows("Region", "People"),
                "after {keys}: {:#?}",
                ui.nodes()
            );
        }
        // A debug build keeps Ctrl+Shift+I for the inspector on pages with keys of their own.
        ui.click("people-entry");
        ui.click("insights-entry");
        assert!(!ui.shows("Region", "People"), "{:#?}", ui.nodes());
    })
    .await;
}

/// Opens the invitation mailed last, and joins with the button on its page.
async fn join_from_the_mail(world: &World) {
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
    let dir = std::env::temp_dir().join(format!("loomis-join-{}", uuid::Uuid::now_v7()));
    let mailer = server::Mailer::local(&dir);
    server::run_due_jobs_with(&world.pool, mailer, server::HookReach::Public)
        .await
        .unwrap();
    let mail = std::fs::read_dir(&dir).unwrap().next().unwrap().unwrap();
    let mail = std::fs::read_to_string(mail.path()).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    let (_, rest) = mail.split_once("/auth/invite/").unwrap();
    let token = rest.split_whitespace().next().unwrap();
    let mut page = tokio::net::TcpStream::connect(world.server).await.unwrap();
    let ask = format!(
        "POST /auth/invite/{token} HTTP/1.1\r\nHost: {}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        world.server
    );
    page.write_all(ask.as_bytes()).await.unwrap();
    let mut answer = String::new();
    page.read_to_string(&mut answer).await.unwrap();
    assert!(answer.contains("You are in Acme"), "{answer}");
}

/// The platform release's last check: someone new is invited, joins, writes to the team and links
/// two tasks, with nothing but what the app and the mail offer.
#[sqlx::test(migrations = "../../migrations")]
async fn a_new_person_is_invited_writes_to_the_team_and_links_two_tasks(pool: PgPool) {
    let world = World::start(pool).await;
    let (_, sam) = server::bootstrap(&world.pool, "sam@beta.studio", "beta", "Beta")
        .await
        .unwrap();
    let (adas, sams) = (world.token(world.owner).await, world.token(sam).await);
    let now = tokio::runtime::Handle::current();
    tokio::task::spawn_blocking(move || {
        let ada = &mut Ui::open(world.server, world.workspace, world.owner, &adas);
        timeline_with(ada, &["Design", "Build"]);
        ada.keys("j right j right");
        ada.until("saved", |ui| ui.pending() == 0);
        ada.keys("g c shift-n");
        ada.type_text("launch");
        ada.keys("enter");
        ada.type_text("Welcome, everyone");
        ada.keys("enter escape");
        ada.until("saved", |ui| ui.pending() == 0);
        ada.keys("ctrl-shift-m");
        ada.keys("i");
        ada.type_text("sam@beta.studio");
        ada.keys("enter");
        ada.click("invite-project-0");
        ada.click("invite-send");
        ada.until("the invitation", |ui| {
            ui.shows("ListItem", "sam@beta.studio, Invited by ada")
        });
        ada.until("saved", |ui| ui.pending() == 0);

        now.block_on(join_from_the_mail(&world));

        let sam = &mut Ui::open(world.server, world.workspace, sam, &sams);
        sam.until("online", Ui::online);
        sam.until("the project", |ui| ui.shows("TreeItem", "Website"));
        assert!(!sam.shows("Button", "New project"), "{:#?}", sam.nodes());
        sam.keys("ctrl-shift-n");
        assert!(!sam.shows("Dialog", "New project"));
        assert!(sam.shows("Alert", "Your role can't create projects."));
        sam.keys("ctrl-shift-m");
        sam.click("settings-shortcuts");
        assert!(sam.shows("Heading", "Shortcuts"), "{:#?}", sam.nodes());
        assert!(
            !sam.shows("ListItem", "Create project"),
            "{:#?}",
            sam.nodes()
        );

        // To the team.
        sam.keys("g c");
        sam.until("a channel", |ui| ui.shows("Article", "Welcome, everyone"));
        sam.click("chat-join");
        assert_eq!(sam.focused(), "Message #launch");
        sam.type_text("Hello, I am Sam");
        sam.keys("enter escape");
        ada.keys("g c");
        ada.until("the message", |ui| ui.shows("Article", "Hello, I am Sam"));

        // Two tasks, one after the other.
        sam.keys("g a");
        assert!(sam.shows("Region", "Timeline"), "{:#?}", sam.nodes());
        sam.click("timeline-title-2");
        sam.click("sheet-add-link");
        sam.click("page-menu-0");
        sam.until("saved", |ui| ui.pending() == 0);
        let linked = "Design. This task starts after it finishes";
        assert!(sam.shows("ListItem", linked), "{:#?}", sam.nodes());
        ada.keys("g a");
        ada.click("timeline-title-2");
        ada.until("the link", |ui| ui.shows("ListItem", linked));
    })
    .await
    .unwrap();
}

/// The whole computer says who is away: working in another program is being here.
#[sqlx::test(migrations = "../../migrations")]
async fn only_leaving_the_computer_shows_as_away(pool: PgPool) {
    use domain::Presence;
    use protocol::Here;

    let world = World::start(pool).await;
    let token = world.token(world.owner).await;
    let bob = world.member("member").await;
    let bobs = world.token(bob).await;
    let (server, workspace, owner) = (world.server, world.workspace, world.owner);
    tokio::task::spawn_blocking(move || {
        let mut ui = Ui::open(server, workspace, owner, &token);
        let mut colleague = Ui::open(server, workspace, bob, &bobs);
        let seen = |ui: &mut Ui| {
            ui.root
                .read_with(&ui.app, |root, _| root.engine().model().presence(owner))
                .unwrap()
        };
        let here = |ui: &mut Ui, here: Here| {
            ui.root
                .read_with(&ui.app, |root, _| root.engine().set_here(here))
                .unwrap();
        };
        colleague.until("Ada is here", |ui| seen(ui) == Presence::Online);
        ui.cx.deactivate_window();
        ui.cx.executor().advance_clock(Duration::from_mins(6));
        ui.cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(1_500));
        colleague.until("Ada works elsewhere", |ui| seen(ui) == Presence::Online);
        here(&mut ui, Here::LOCKED);
        colleague.until("Ada is away", |ui| seen(ui) == Presence::Away);
        here(&mut ui, Here::ACTIVE);
        colleague.until("Ada is back", |ui| seen(ui) == Presence::Online);
    })
    .await
    .unwrap();
}

/// Section 6 of P6: one sets the own status on the own picture, and others read it.
#[sqlx::test(migrations = "../../migrations")]
async fn a_status_set_on_the_own_picture_shows_to_others(pool: PgPool) {
    use domain::Presence;

    let world = World::start(pool).await;
    let token = world.token(world.owner).await;
    let bob = world.member("member").await;
    let bobs = world.token(bob).await;
    let (server, workspace, owner) = (world.server, world.workspace, world.owner);
    tokio::task::spawn_blocking(move || {
        let mut ada = Ui::open(server, workspace, owner, &token);
        let mut colleague = Ui::open(server, workspace, bob, &bobs);
        let seen = |ui: &mut Ui| {
            ui.root
                .read_with(&ui.app, |root, _| root.engine().model().status(owner))
                .unwrap()
        };
        ada.until("online", |ui| {
            ui.shows("Button", "Account menu for ada, Online")
        });
        ada.click("account");
        assert!(ada.shows("MenuItemRadio", "Automatic, As your computer and phone say"));
        assert_eq!(ada.focused(), "Automatic, As your computer and phone say");

        ada.keys("down");
        ada.press("enter");
        assert_eq!(ada.focused(), "Away", "the card stays open");
        colleague.until("away by hand", |ui| seen(ui).presence == Presence::Away);

        ada.click("status-quiet-1");
        colleague.until("not to be disturbed", |ui| {
            let shown = seen(ui);
            shown.presence == Presence::DoNotDisturb && shown.until_ms.is_some()
        });
        assert!(
            ada.shows("Status", "Do not disturb until"),
            "{:#?}",
            ada.nodes()
        );

        // Another time, from the keyboard: the choice opens at the own picture.
        while !ada.focused().starts_with("Do not disturb, ") {
            ada.keys("up");
        }
        ada.press("enter");
        let (own, popup) = (ada.bounds("account"), ada.bounds("picker"));
        assert!(
            popup.left() < own.right() && popup.bottom() < own.center().y,
            "{popup:?} at {own:?}"
        );
        ada.keys("escape");
        ada.click("account");

        ada.click("status-quick-0");
        colleague.until("the text", |ui| seen(ui).text == domain::QUICK_STATUS[0].0);
        ada.keys("escape q s");
        ada.keys("down");
        assert_eq!(ada.focused(), "Clear your text");
        ada.press("enter");
        assert_eq!(ada.focused(), "What are you up to?");
        colleague.until("no text", |ui| seen(ui).text.is_empty());

        ada.click("status-appear-offline");
        colleague.until("offline for others", |ui| {
            let shown = seen(ui);
            shown.presence == Presence::Offline && shown.until_ms.is_none()
        });
        assert!(ada.shows("Status", "You appear offline"));

        // The same from the keyboard, with a word to say it worked.
        ada.keys("escape q a");
        colleague.until("back", |ui| seen(ui).presence == Presence::Online);
        assert!(ada.shows("Button", "Account menu for ada, Online"));
        ada.keys("q s");
        assert_eq!(ada.focused(), "What are you up to?");
        ada.type_text("Writing the plan");
        ada.keys("enter");
        colleague.until("what Ada writes", |ui| seen(ui).text == "Writing the plan");
        ada.keys("down down");
        assert_eq!(ada.focused(), "Never clear the text");
    })
    .await
    .unwrap();
}

/// Section 6 of P6: one reads "Do not disturb until" before writing.
#[sqlx::test(migrations = "../../migrations")]
async fn a_chat_says_before_writing_that_someone_is_not_to_be_disturbed(pool: PgPool) {
    let world = World::start(pool).await;
    let token = world.token(world.owner).await;
    let bob = world.member("member").await;
    let bobs = world.token(bob).await;
    let (server, workspace, owner) = (world.server, world.workspace, world.owner);
    tokio::task::spawn_blocking(move || {
        let mut ada = Ui::open(server, workspace, owner, &token);
        let mut colleague = Ui::open(server, workspace, bob, &bobs);
        let root = colleague.root;
        root.update(&mut colleague.cx, |this, window, cx| {
            this.message_person(owner, window, cx);
        })
        .unwrap();
        colleague.until("the chat", |ui| {
            ui.shows("MultilineTextInput", "Message ada")
        });
        assert!(!colleague.shows("Status", "Do not disturb until"));
        ada.keys("q 1");
        colleague.until("the line over the field", |ui| {
            ui.shows("Status", "Do not disturb until")
        });
        ada.keys("q a");
        colleague.until("the line goes", |ui| {
            !ui.shows("Status", "Do not disturb until")
        });
    })
    .await
    .unwrap();
}

/// Section 6 of P6: nothing says a word, and the Inbox still fills and counts.
#[sqlx::test(migrations = "../../migrations")]
async fn do_not_disturb_is_silent_and_the_inbox_still_fills(pool: PgPool) {
    let world = World::start(pool).await;
    let bob = world.member("member").await;
    let (owners, bobs) = (world.token(world.owner).await, world.token(bob).await);
    let (server, workspace, owner) = (world.server, world.workspace, world.owner);
    let runtime = tokio::runtime::Handle::current();
    tokio::task::spawn_blocking(move || {
        let ada = &mut Ui::open(server, workspace, owner, &owners);
        one_issue(ada);
        ada.press("enter");
        ada.until("saved", |ui| ui.pending() == 0);
        runtime.block_on(world.join_projects(bob, "member"));
        let bob = &mut Ui::open(server, workspace, bob, &bobs);
        bob.until("the task", |ui| ui.shows("ListItem", "WEB-1 Fix login"));
        ada.keys("q 2");
        ada.until("quiet", |ui| ui.shows("Button", "Do not disturb until"));
        bob.keys("j m");
        bob.type_text("Can you check this @ada");
        bob.keys("ctrl-enter");
        ada.until("the badge", |ui| {
            assert!(!ui.shows("Alert", "mentioned you"), "it stays silent");
            ui.shows("Button", "Notifications, 1 unread")
        });
        assert!(!ada.shows("Alert", "mentioned you"));
    })
    .await
    .unwrap();
}

/// Sends `op` as the person whose window `ui` is.
fn send(ui: &mut Ui, op: protocol::Op) {
    let root = ui.root;
    root.update(&mut ui.cx, |this, _, cx| this.mutate(op, cx))
        .unwrap();
    ui.until("saved", |ui| ui.pending() == 0);
}

#[sqlx::test(migrations = "../../migrations")]
async fn news_of_a_task_and_of_a_week_reaches_the_inbox(pool: PgPool) {
    let world = World::start(pool).await;
    let bob = world.member("member").await;
    let (owners, bobs) = (world.token(world.owner).await, world.token(bob).await);
    let (server, workspace, owner) = (world.server, world.workspace, world.owner);
    let runtime = tokio::runtime::Handle::current();
    tokio::task::spawn_blocking(move || {
        let ada = &mut Ui::open(server, workspace, owner, &owners);
        one_issue(ada);
        ada.press("enter");
        ada.until("saved", |ui| ui.pending() == 0);
        runtime.block_on(world.join_projects(bob, "member"));
        let (issue, elsewhere) = {
            let find = |root: &super::Workspace, _: &gpui::App| {
                let model = root.engine().model();
                let issue = model.issues().next().unwrap().clone();
                let done = model
                    .states()
                    .find(|state| state.category == domain::StatusCategory::Done)
                    .unwrap();
                (issue, done.clone())
            };
            ada.root.read_with(&ada.app, find).unwrap()
        };
        let bob_ui = &mut Ui::open(server, workspace, bob, &bobs);
        bob_ui.until("the task", |ui| ui.shows("ListItem", "WEB-1 Fix login"));

        // Ada made the task, so its news are hers to hear.
        send(
            bob_ui,
            protocol::Op::CreateComment {
                id: domain::CommentId::from_uuid(uuid::Uuid::now_v7()),
                issue: issue.id,
                parent: None,
                body_md: "The **form** works".into(),
            },
        );
        ada.until("the comment's toast", |ui| {
            ui.shows("Alert", "commented on WEB-1 Fix login")
        });
        send(
            bob_ui,
            protocol::Op::MoveIssue {
                id: issue.id,
                state: elsewhere.id,
                sort_key: issue.sort_key.clone(),
            },
        );
        let moved = format!("moved WEB-1 Fix login to {}", elsewhere.name);
        ada.until("the move's toast", |ui| ui.shows("Alert", &moved));
        let monday = domain::week_start(super::planning::today());
        send(
            bob_ui,
            protocol::Op::SubmitWeek {
                week_start: monday,
                note: String::new(),
            },
        );
        ada.until("the week's toast", |ui| {
            ui.shows("Alert", "handed in a week: Week of ")
        });
        ada.until("the badge", |ui| {
            ui.shows("Button", "Notifications, 3 unread")
        });
        ada.keys("escape g h");
        assert!(ada.shows("ListItem", &moved), "{:#?}", ada.nodes());

        ada.keys("escape g i");
        assert!(ada.shows("Tab", "All, 3"), "{:#?}", ada.nodes());
        assert!(ada.shows("Tab", "Mentions, 0"), "only mentions of them");
        let week = ada.focused();
        assert!(week.contains("handed in a week"), "newest first: {week}");
        ada.press("enter");
        assert!(!ada.shows("Region", "Notifications"));
        assert!(ada.shows("ListItem", ", Submitted"), "{:#?}", ada.nodes());
        ada.until("read", |ui| ui.shows("Button", "Notifications, 2 unread"));

        // Seen in the task, a task's news is read.
        ada.root
            .update(&mut ada.cx, |this, window, cx| {
                this.open_panel(issue.id, window, cx);
            })
            .unwrap();
        ada.until("read in the task", |ui| {
            ui.shows("Button", "Notifications, G then I")
        });
        // From a link, over the open task: the Inbox loads the thread it shows.
        ada.root
            .update(&mut ada.cx, |this, window, cx| {
                this.open_inbox(window, cx);
                assert!(this.panel.is_none());
            })
            .unwrap();
        ada.keys("escape g t");
        ada.click("sheet-tab-approvals");
        ada.click("sheet-approve-0");
        bob_ui.until("the decision's toast", |ui| {
            ui.shows("Alert", "approved your week: Week of ")
        });
        bob_ui.keys("g i");
        assert!(
            bob_ui.focused().contains("approved your week"),
            "{}",
            bob_ui.focused()
        );
        bob_ui.click("inbox-go-to-message");
        assert!(bob_ui.shows("Tab", "Week"), "{:#?}", bob_ui.nodes());
        ada.keys("g i");
        assert!(ada.focused().contains("handed in a week"));
        ada.keys("u");
        assert!(
            ada.shows("Button", "Notifications, 1 unread"),
            "{:#?}",
            ada.nodes()
        );
        ada.keys("shift-u");
        assert!(
            ada.shows("Button", "Notifications, G then I"),
            "{:#?}",
            ada.nodes()
        );
    })
    .await
    .unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn preferences_say_what_comes_by_email(pool: PgPool) {
    with_owner(pool, |ui| {
        ui.keys("ctrl-shift-m");
        ui.until("the owner", |ui| ui.shows("ListItem", "Owner"));
        ui.click("settings-preferences");
        ui.until("the choices", |ui| ui.maybe_bounds("email-chat").is_some());
        for name in ["Tasks", "Messages", "Pull requests", "Timesheets"] {
            let on = toggled(ui, "Switch", name);
            assert_eq!(on.as_deref(), Some("True"), "{name}");
        }
        ui.click("email-chat");
        assert_eq!(toggled(ui, "Switch", "Messages").as_deref(), Some("False"));
        // The server kept it: another visit asks again, also while it is still being saved.
        ui.click("settings-members");
        ui.click("settings-preferences");
        ui.until("the choices again", |ui| {
            ui.maybe_bounds("email-chat").is_some()
        });
        assert_eq!(toggled(ui, "Switch", "Messages").as_deref(), Some("False"));
        assert_eq!(toggled(ui, "Switch", "Tasks").as_deref(), Some("True"));
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_status_set_from_the_palette_shows_to_others(pool: PgPool) {
    use domain::Presence;

    let world = World::start(pool).await;
    let token = world.token(world.owner).await;
    let bob = world.member("member").await;
    let bobs = world.token(bob).await;
    let (server, workspace, owner) = (world.server, world.workspace, world.owner);
    tokio::task::spawn_blocking(move || {
        let mut ada = Ui::open(server, workspace, owner, &token);
        let mut colleague = Ui::open(server, workspace, bob, &bobs);
        ada.until("online", |ui| {
            ui.shows("Button", "Account menu for ada, Online")
        });
        for (command, presence) in [
            ("Do not disturb 1 h", Presence::DoNotDisturb),
            ("Set yourself as away", Presence::Away),
            ("Appear offline", Presence::Offline),
            ("Set your status to automatic", Presence::Online),
        ] {
            ada.keys("ctrl-k");
            ada.type_text(command);
            let first = selected(&mut ada, "ListBoxOption", "").unwrap_or_default();
            assert!(first.starts_with(command), "{first} for {command}");
            ada.keys("enter");
            colleague.until(command, |ui| {
                let root = &ui.root;
                root.read_with(&ui.app, |root, _| root.engine().model().presence(owner))
                    .unwrap()
                    == presence
            });
        }
        ada.keys("ctrl-k");
        ada.type_text("Write what you are up to");
        ada.keys("enter");
        assert_eq!(ada.focused(), "What are you up to?");
    })
    .await
    .unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_low_window_scrolls_the_account_card_along_with_the_keys(pool: PgPool) {
    let world = World::start(pool).await;
    let token = world.token(world.owner).await;
    let (server, workspace, owner) = (world.server, world.workspace, world.owner);
    tokio::task::spawn_blocking(move || {
        let mut ui = Ui::open(server, workspace, owner, &token);
        ui.cx
            .simulate_resize(gpui::size(gpui::px(1280.), gpui::px(300.)));
        ui.keys("q s");
        ui.type_text("Lunch");
        ui.keys("enter");
        ui.frame();
        let card = ui.bounds("account-menu");
        assert!(
            card.top() >= gpui::px(0.) && card.bottom() <= gpui::px(300.),
            "{card:?}"
        );
        for (rows, selector) in [
            (10, "status-automatic"),
            (3, "status-quiet-0"),
            (4, "status-appear-offline"),
            (1, "status-last-seen"),
            (4, "sign-out"),
            (1, "own-status"),
        ] {
            for _ in 0..rows {
                ui.keys("down");
            }
            settle(&mut ui);
            let row = ui.bounds(selector);
            assert!(
                row.top() >= card.top() && row.bottom() <= card.bottom(),
                "{selector} at {row:?}, focus on {}",
                ui.focused()
            );
        }
        assert_eq!(ui.focused(), "What are you up to?");
    })
    .await
    .unwrap();
}

/// The rest of a sprint goes into one made for it, and one Undo takes both back.
#[sqlx::test(migrations = "../../migrations")]
async fn a_sprint_completes_into_a_new_one(pool: PgPool) {
    with_owner(pool, |ui| {
        sprint_with_one_task(ui);
        ui.click("sprints-complete");
        ui.click("complete-to-0");
        ui.click("complete-confirm");
        ui.until("saved", |ui| ui.pending() == 0);
        assert!(ui.shows("Label", "Moved: 1 task to a new sprint"));
        let sprints = sprints_of(ui);
        assert_eq!(sprints.len(), 2);
        assert!(sprints[1].starts > sprints[0].ends);
        assert_eq!(titles_in(ui, sprints[1].id), ["Fix login"]);
        ui.click("finished-plan");
        assert!(ui.shows("Region", "Backlog"), "{:#?}", ui.nodes());

        ui.keys("ctrl-z");
        ui.until("saved", |ui| ui.pending() == 0);
        let sprints = sprints_of(ui);
        assert_eq!(sprints.len(), 1, "the new one is gone");
        assert_eq!(titles_in(ui, sprints[0].id), ["Fix login"]);
        assert_eq!(sprints[0].completed, None);
    })
    .await;
}

/// Ctrl+K also finds what stands inside files, once the server read them, and opens them there.
#[sqlx::test(migrations = "../../migrations")]
async fn the_palette_finds_words_inside_files(pool: PgPool) {
    let world = World::start(pool.clone()).await;
    let token = world.token(world.owner).await;
    let (server, workspace, owner) = (world.server, world.workspace, world.owner);
    let runtime = tokio::runtime::Handle::current();
    tokio::task::spawn_blocking(move || {
        let ui = &mut Ui::open(server, workspace, owner, &token);
        list_with(ui, &["Fix login"]);
        ui.until("saved", |ui| ui.pending() == 0);
        let root = ui.root;
        root.update(&mut ui.cx, |this, _, cx| {
            let issue = this.engine.model().issues().next().unwrap().id;
            let text = b"The harbour opens at nine.".to_vec();
            let file = (
                "minutes.txt".to_owned(),
                client::FileSource::Memory(text.into()),
            );
            this.send_files(protocol::AttachTo::Issue(issue), vec![file], cx);
        })
        .unwrap();
        ui.keys("j");
        ui.press("enter");
        ui.until("the file to come back", |ui| {
            ui.shows("Button", "Open minutes.txt, ")
        });
        // This server has no folder for files, and only one with a folder reads them.
        runtime.block_on(read_like_a_server(
            &pool,
            workspace,
            "The harbour opens at nine.",
        ));
        ui.keys("escape");
        ui.keys("ctrl-k");
        ui.type_text("harbour");
        ui.until_later("the file", |ui| ui.shows("ListBoxOption", "minutes.txt, "));
        assert!(
            ui.shows(
                "ListBoxOption",
                "minutes.txt, WEB-1 Fix login, harbour opens at nine"
            ),
            "{:#?}",
            ui.nodes()
        );
        ui.press("enter");
        assert!(ui.shows("Dialog", "minutes.txt"), "{:#?}", ui.nodes());
        ui.keys("escape");
        assert!(!ui.shows("Dialog", "minutes.txt"));
    })
    .await
    .unwrap();
}

/// Keeps `text` as what stands in every file.
pub(in crate::views) async fn read_like_a_server(
    db: &PgPool,
    workspace: domain::WorkspaceId,
    text: &str,
) {
    let mut tx = db.begin().await.unwrap();
    sqlx::query("SELECT set_config('app.workspace_id', $1, true)")
        .bind(workspace.to_string())
        .execute(&mut *tx)
        .await
        .unwrap();
    for sql in [
        "INSERT INTO file_contents (workspace_id, sha256, size, kind, picture, words) \
         SELECT $1, sha256(convert_to($2, 'UTF8')), length($2), 'text', 'none', 'ready'",
        "UPDATE attachments SET content = sha256(convert_to($2, 'UTF8')) WHERE workspace_id = $1",
        "INSERT INTO file_texts (workspace_id, sha256, page, part, body) \
         SELECT $1, sha256(convert_to($2, 'UTF8')), 1, 0, $2",
        "INSERT INTO file_words (workspace_id, sha256, page, part, words) \
         SELECT $1, sha256(convert_to($2, 'UTF8')), 1, 0, \
                to_tsvector('simple', $2) || to_tsvector('english', $2)",
    ] {
        sqlx::query(sql)
            .bind(workspace.as_uuid())
            .bind(text)
            .execute(&mut *tx)
            .await
            .unwrap();
    }
    tx.commit().await.unwrap();
}

/// The server makes repeating tasks at night, so today's comes from the app.
#[sqlx::test(migrations = "../../migrations")]
async fn a_repeat_from_today_shows_its_first_task_at_once(pool: PgPool) {
    with_owner(pool, |ui| {
        one_issue(ui);
        ui.keys("ctrl-alt-t");
        ui.until("the template to be stored", |ui| ui.pending() == 0);
        ui.keys("g q");
        ui.until("Triage", |ui| ui.shows("Region", "Triage"));
        ui.keys("r");
        ui.keys("enter");
        ui.type_text("7");
        ui.keys("enter");
        assert!(
            ui.shows("Alert", "Repeating every 7 days"),
            "{:#?}",
            ui.nodes()
        );
        assert!(ui.shows("ListItem", "Fix login · every 7 days · next "));
        ui.until("saved", |ui| ui.pending() == 0);
        ui.keys("escape");
        ui.until("today's task", |ui| ui.shows("ListItem", "WEB-2 Fix login"));
    })
    .await;
}

/// What this process holds for itself, in MiB.
fn memory() -> u64 {
    let ask = format!(
        "(Get-Process -Id {}).PrivateMemorySize64",
        std::process::id()
    );
    let told = std::process::Command::new("powershell")
        .args(["-NoProfile", "-Command", &ask])
        .output()
        .unwrap();
    let bytes: u64 = String::from_utf8(told.stdout)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    bytes >> 20
}

#[sqlx::test(migrations = "../../migrations")]
#[ignore = "opens 640 pages, run alone"]
async fn pages_opened_and_left_hold_no_memory(pool: PgPool) {
    with_owner(pool, |ui| {
        let titles: Vec<_> = (0..12).map(|n| format!("Task {n}")).collect();
        let titles: Vec<_> = titles.iter().map(String::as_str).collect();
        board_with(ui, &titles);
        let pages = [
            "g h", "g i", "g c", "g l", "g m", "g t", "g r", "g p", "g f", "g q", "g a", "g e",
            "g d", "g s", "g b", "ctrl-b",
        ];
        let mut held = Vec::new();
        for round in 0..40 {
            for page in pages {
                ui.keys(page);
                ui.wait(20);
            }
            if round % 5 == 4 {
                held.push(memory());
            }
        }
        println!("after each 80 pages: {held:?} MiB");
        // The first quarter warms up.
        let (then, now) = (held[1].max(held[2]), held[6].min(held[7]));
        assert!(now <= then + then / 10 + 8, "{held:?}");
    })
    .await;
}

/// A press begun while the sidebar still folds is a click once the button comes up.
#[sqlx::test(migrations = "../../migrations")]
async fn a_press_while_the_sidebar_folds_is_a_click(pool: PgPool) {
    with_owner(pool, |ui| {
        new_project(ui, "Website");
        new_project(ui, "Mobile");
        ui.until("both projects", |ui| {
            ui.shows("TreeItem", "Mobile") && ui.shows("TreeItem", "Website")
        });
        let open = |ui: &mut Ui| ui.root.read_with(&ui.app, |this, _| this.selected).unwrap();
        let was = open(ui);
        ui.keys("ctrl-\\");
        let at = ui.bounds("rail-project-Website").center();
        ui.cx.simulate_event(gpui::MouseDownEvent {
            position: at,
            modifiers: gpui::Modifiers::none(),
            button: gpui::MouseButton::Left,
            click_count: 1,
            first_mouse: false,
        });
        assert!(ui.maybe_bounds("sidebar-fold").is_some(), "it still folds");
        std::thread::sleep(crate::motion::SIDEBAR);
        ui.frame();
        assert!(ui.maybe_bounds("sidebar-fold").is_none(), "it has folded");
        ui.release(at);
        assert_ne!(open(ui), was, "the other project opens");
    })
    .await;
}

/// Who reads further down the notifications stays there when another one arrives above.
#[sqlx::test(migrations = "../../migrations")]
async fn news_leaves_the_place_in_the_notifications(pool: PgPool) {
    let world = World::start(pool).await;
    let bob = world.member("member").await;
    let (first, second) = (
        world.token(world.owner).await,
        world.token(world.owner).await,
    );
    let bobs = world.token(bob).await;
    let (server, workspace, owner) = (world.server, world.workspace, world.owner);
    let runtime = tokio::runtime::Handle::current();
    tokio::task::spawn_blocking(move || {
        let ui = &mut Ui::open(server, workspace, owner, &first);
        new_project(ui, "Website");
        ui.until("saved", |ui| {
            ui.shows("Button", "New task") && ui.pending() == 0
        });
        runtime.block_on(async {
            world.seed_issues("WEB", 60).await;
            world.join_projects(bob, "member").await;
            world.notify(owner).await;
            world.age_half(owner).await;
        });
        let ui = &mut Ui::open(server, workspace, owner, &second);
        ui.keys("g i");
        ui.until("the notifications", |ui| ui.shows("Tab", "All, 60"));
        let bob = &mut Ui::open(server, workspace, bob, &bobs);
        bob.until("the tasks", |ui| ui.shows("ListItem", "Card "));
        let issue = (bob.root)
            .read_with(&bob.app, |root, _| {
                let model = root.engine().model();
                model.issues().next().unwrap().id
            })
            .unwrap();
        let comment = |ui: &mut Ui| {
            let id = domain::CommentId::from_uuid(uuid::Uuid::now_v7());
            let body_md = "The form works".into();
            let parent = None;
            send(
                ui,
                protocol::Op::CreateComment {
                    id,
                    issue,
                    parent,
                    body_md,
                },
            );
        };
        let top = |ui: &mut Ui| {
            ui.root
                .read_with(&ui.app, |this, _| {
                    let inbox = this.inbox.as_ref().unwrap();
                    inbox.scroll.logical_scroll_top().item_ix
                })
                .unwrap()
        };
        ui.keys("pagedown pagedown");
        let was = top(ui);
        assert!(was > 2, "{was}");
        comment(bob);
        ui.until("the news", |ui| ui.shows("Tab", "All, 61"));
        assert_eq!(top(ui), was + 1, "the same notification is at the top");
        // With a day's heading at the top too: "Today", 31 of today, then "Earlier".
        ui.root
            .read_with(&ui.app, |this, _| {
                let inbox = this.inbox.as_ref().unwrap();
                inbox.scroll.scroll_to(gpui::ListOffset {
                    item_ix: 32,
                    offset_in_item: gpui::px(0.),
                });
            })
            .unwrap();
        ui.frame();
        comment(bob);
        ui.until("other news", |ui| ui.shows("Tab", "All, 62"));
        assert_eq!(top(ui), 33, "the heading is still at the top");
        // At the very top the news is what one sees.
        ui.keys("home");
        comment(bob);
        ui.until("more news", |ui| ui.shows("Tab", "All, 63"));
        assert_eq!(top(ui), 0);
        // Another filter starts at its top.
        ui.keys("pagedown");
        assert!(top(ui) > 2);
        let reached = (0..60).any(|_| {
            ui.keys("tab");
            ui.focused() == "Assigned, 60"
        });
        assert!(reached && top(ui) > 2);
        ui.press("enter");
        assert_eq!(top(ui), 0, "another filter starts at its top");
    })
    .await
    .unwrap();
}
