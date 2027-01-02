use std::path::PathBuf;

use sqlx::PgPool;

use super::{import_outcome, rows_left_out};
use crate::tests::{Ui, World};
use protocol::ImportDone;

#[test]
fn rows_left_out_are_named_and_counted() {
    assert_eq!(
        rows_left_out(&[3]),
        "Row 3 has no title and will be left out."
    );
    assert_eq!(
        rows_left_out(&[3, 6]),
        "Rows 3 and 6 have no title and will be left out."
    );
    assert_eq!(
        rows_left_out(&[2, 3, 4, 5, 6, 7, 8]),
        "Rows 2, 3, 4, 5, 6 and 2 more have no title and will be left out."
    );
}

#[test]
fn the_toast_says_what_was_made_and_what_was_there() {
    let says = |made, kept| import_outcome(ImportDone { made, kept }, "Website");
    assert_eq!(says(3, 0), "Imported 3 tasks into Website");
    assert_eq!(
        says(1, 2),
        "Imported 1 task into Website; 2 were already here"
    );
    assert_eq!(says(0, 1), "That task was already here, so nothing changed");
    assert_eq!(
        says(0, 3),
        "All 3 tasks were already here, so nothing changed"
    );
}

/// A file of its own in the system's temporary folder, gone at the end.
struct File(PathBuf);

impl File {
    fn new(name: &str, bytes: &[u8]) -> Self {
        let path = std::env::temp_dir().join(format!("{}-{name}", uuid::Uuid::now_v7()));
        std::fs::write(&path, bytes).unwrap();
        Self(path)
    }
}

impl Drop for File {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Picks `file` in the open dialog and waits until `text` shows.
fn choose(ui: &mut Ui, file: &File, role: &str, text: &str) {
    ui.click("import-file");
    let path = file.0.clone();
    ui.app
        .simulate_path_prompt_response(move |_| Some(vec![path]));
    ui.until(text, |ui| ui.shows(role, text));
}

async fn with_project(pool: PgPool, test: impl FnOnce(&mut Ui) + Send + 'static) {
    let world = World::start(pool).await;
    let token = world.token(world.owner).await;
    let (server, workspace, owner) = (world.server, world.workspace, world.owner);
    tokio::task::spawn_blocking(move || {
        let ui = &mut Ui::open(server, workspace, owner, &token);
        ui.until("online", Ui::online);
        ui.until("the owner", |ui| {
            ui.root
                .read_with(&ui.app, |root, _| {
                    root.engine().model().members().next().is_some()
                })
                .unwrap()
        });
        ui.keys("ctrl-shift-n");
        ui.type_text("Website");
        ui.keys("enter");
        ui.until("the project's states", |ui| ui.shows("Button", "New task"));
        ui.until("the project to be saved", |ui| ui.pending() == 0);
        test(ui);
    })
    .await
    .unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_export_shows_what_it_makes_then_makes_it_once(pool: PgPool) {
    with_project(pool, |ui| {
        let jira = File::new(
            "jira.csv",
            b"Summary,Issue key,Status\nFix the header,WEB-1,In Progress\n,WEB-2,To Do\nWrite copy,WEB-3,Done\n",
        );
        ui.keys("alt-i");
        assert!(ui.shows("Dialog", "Import tasks"), "{:#}", ui.tree());
        assert_eq!(ui.focused(), "Choose a CSV file");
        // Nothing to send yet.
        ui.click("import-tasks");
        assert!(ui.shows("Alert", "Choose a file first."));

        choose(ui, &jira, "Button", "Import the other 2");
        assert!(ui.shows("Tab", "Jira"));
        assert!(ui.shows("Label", "In progress, 1 task"), "{:#?}", ui.nodes());
        assert!(ui.shows("Label", "Done, 1 task"));
        assert!(ui.shows("ListItem", "Fix the header"));
        assert!(ui.shows("Status", "Row 3 has no title and will be left out."));
        assert_eq!(ui.focused(), "Import the other 2");

        ui.keys("ctrl-enter");
        ui.until("the dialog to close", |ui| !ui.shows("Dialog", "Import tasks"));
        assert!(ui.shows("Alert", "Imported 2 tasks into Website"), "{:#?}", ui.nodes());
        ui.until("the tasks", |ui| {
            let model = ui.root.read_with(&ui.app, |root, _| {
                root.engine().model().issues().map(|issue| issue.title.clone()).collect::<Vec<_>>()
            });
            model.unwrap().len() == 2
        });

        // The same file again changes nothing, and says so.
        ui.keys("alt-i");
        choose(ui, &jira, "Button", "Import the other 2");
        ui.keys("ctrl-enter");
        ui.until("the second answer", |ui| {
            ui.shows("Alert", "All 2 tasks were already here, so nothing changed")
        });
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_file_that_holds_no_tasks_says_why(pool: PgPool) {
    with_project(pool, |ui| {
        let wrong = File::new("people.csv", b"Person,Phone\nAna,1\n");
        let binary = File::new("sheet.xlsx", &[0x50, 0x4B, 0xFF, 0xFE]);
        let cut = File::new("cut.csv", b"Title\n\"Fix the");
        ui.keys("alt-i");
        choose(ui, &wrong, "Alert", "one has to be \u{201c}Title\u{201d}");
        // Read as Jira it looks for Jira's column.
        ui.click("import-from-jira");
        assert!(ui.shows("Alert", "one has to be \u{201c}Summary\u{201d}"));
        ui.keys("ctrl-enter");
        assert!(ui.shows("Dialog", "Import tasks"));
        choose(ui, &binary, "Alert", "This is not a CSV text file.");
        choose(ui, &cut, "Alert", "a quoted text never ends");
        ui.keys("escape");
        assert!(!ui.shows("Dialog", "Import tasks"));
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn tab_stays_in_the_import_dialog_and_a_press_outside_closes_it(pool: PgPool) {
    with_project(pool, |ui| {
        ui.keys("alt-i");
        let mut seen = vec![ui.focused()];
        for _ in 0..3 {
            ui.keys("tab");
            seen.push(ui.focused());
        }
        assert_eq!(
            seen,
            ["Choose a CSV file", "Cancel", "Import", "Choose a CSV file"]
        );
        ui.keys("shift-tab");
        assert_eq!(ui.focused(), "Import");
        let corner =
            ui.bounds("workspace").bottom_right() - gpui::point(gpui::px(6.), gpui::px(6.));
        ui.cx.simulate_click(corner, gpui::Modifiers::none());
        ui.cx.run_until_parked();
        assert!(!ui.shows("Dialog", "Import tasks"));
    })
    .await;
}
