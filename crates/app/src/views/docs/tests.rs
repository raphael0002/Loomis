use std::{fs, path::PathBuf};

use client::FileSource;
use gpui_kit::{ExternalPaths, FileDropEvent, Modifiers};
use sqlx::PgPool;
use uuid::Uuid;

use super::{bring::walk, *};
use crate::{
    tests::{Ui, World},
    views::tests::{list_with, read_like_a_server, with_owner},
};

fn on<R>(
    ui: &mut Ui,
    act: impl FnOnce(&mut Workspace, &mut Window, &mut Context<Workspace>) -> R,
) -> R {
    let root = ui.root;
    let done = root.update(&mut ui.cx, act).unwrap();
    ui.cx.run_until_parked();
    done
}

fn open_page(ui: &mut Ui) {
    list_with(ui, &["Fix login"]);
    ui.until("saved", |ui| ui.pending() == 0);
    ui.click("tree-Website-docs");
    assert!(ui.shows("Region", "Documents"), "{:#?}", ui.nodes());
}

/// A new folder on the disk with these files, each a path in it.
fn on_the_disk(files: &[&str]) -> PathBuf {
    let top = std::env::temp_dir().join(format!("loomis-docs-{}", Uuid::now_v7()));
    for file in files {
        let path = top.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, file.as_bytes()).unwrap();
    }
    top
}

fn bring(ui: &mut Ui, paths: Vec<PathBuf>) {
    on(ui, |this, window, cx| {
        let into = this.docs_folder();
        this.bring(into, paths, window, cx);
    });
}

/// The names on the page, in order.
fn names(ui: &mut Ui) -> Vec<String> {
    on(ui, |this, _, _| {
        let entries = this.entries(this.selected.unwrap()).into_iter();
        entries.map(|entry| entry.name.to_string()).collect()
    })
}

fn picked(ui: &mut Ui) -> usize {
    on(ui, |this, _, _| {
        this.docs.as_ref().unwrap().walk.picked.len()
    })
}

fn wait_for(ui: &mut Ui, names_then: &[&str]) {
    ui.until(&format!("{names_then:?}"), |ui| names(ui) == names_then);
}

#[test]
fn a_look_comes_back_from_its_number() {
    for (column, ..) in COLUMNS {
        for bits in 0..8 {
            let look = Look {
                grid: bits & 1 == 1,
                bare: bits & 2 == 2,
                sort: (column, bits & 4 == 4),
            };
            assert!(Look::kept(Some(look.number())) == look);
        }
    }
    assert!(Look::kept(None).sort == (Column::Added, true));
    assert!(Look::kept(Some(255)).sort.0 == Column::Added, "from later");
}

#[test]
fn a_folder_is_walked_with_all_in_it_but_what_programs_leave() {
    let top = on_the_disk(&["a.txt", "Thumbs.db", "one/b.txt", "one/two/c.txt"]);
    let found = walk(vec![top.clone(), top.join("a.txt")], 8);
    assert_eq!((found.dirs.len(), found.files.len()), (3, 4));
    assert_eq!(found.left_out, 0);
    let found = walk(vec![top.clone()], 2);
    assert_eq!(
        (found.dirs.len(), found.files.len()),
        (2, 2),
        "two is too deep"
    );
    assert_eq!(found.left_out, 1);
    let found = walk(vec![top.join("not there")], 8);
    assert_eq!(found.left_out, 1);
    fs::remove_dir_all(top).unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_whole_folder_is_uploaded_opened_searched_and_deleted(pool: PgPool) {
    with_owner(pool, |ui| {
        open_page(ui);
        let top = on_the_disk(&["Design/home.txt", "Design/Screens/login.txt"]);
        let position = ui.bounds("docs-new-folder").center() + gpui_kit::point(px(0.), px(200.));
        let paths = ExternalPaths([top.join("Design")].into_iter().collect());
        ui.cx
            .simulate_event(FileDropEvent::Entered { position, paths });
        ui.cx.simulate_event(FileDropEvent::Pending { position });
        ui.cx.simulate_event(FileDropEvent::Submit { position });
        wait_for(ui, &["Design"]);
        assert!(ui.shows("TreeItem", "Design"), "{:#?}", ui.nodes());

        ui.keys("j");
        ui.press("enter");
        wait_for(ui, &["Screens", "home.txt"]);
        ui.until("saved", |ui| {
            ui.pending() == 0 && ui.shows("ListItem", "Folder Screens, 1 item")
        });
        ui.keys("backspace");
        assert_eq!(names(ui), ["Design"], "up again");

        ui.click("docs-search");
        ui.type_text("log");
        assert_eq!(names(ui), ["login.txt"], "found in every folder");
        on(ui, |this, _, _| {
            let entry = &this.entries(this.selected.unwrap())[0];
            assert_eq!(entry.within.as_deref(), Some("Design / Screens"));
        });
        ui.click("docs-tree-All documents");
        assert_eq!(names(ui), ["Design"], "the search is gone with it");

        ui.right_click("doc-open-Design");
        ui.click("file-delete");
        ui.confirm();
        ui.until("deleted", |ui| names(ui).is_empty());
        assert!(ui.shows("Alert", "Moved Design to the trash."));
        ui.click("docs-tree-Trash");
        assert_eq!(names(ui), ["Design"], "as one, with all in it");
        assert!(ui.shows("ListItem", "Folder Design, 2 items"));
        ui.right_click("doc-open-Design");
        ui.click("file-restore");
        ui.click("docs-tree-All documents");
        assert_eq!(names(ui), ["Design"]);
        fs::remove_dir_all(top).unwrap();
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_taken_name_is_asked_about(pool: PgPool) {
    with_owner(pool, |ui| {
        open_page(ui);
        let top = on_the_disk(&["a.txt", "b.txt"]);
        let both = vec![top.join("a.txt"), top.join("b.txt")];
        bring(ui, both.clone());
        ui.until("both", |ui| names(ui).len() == 2);
        ui.click("docs-sort-Name");

        bring(ui, both.clone());
        ui.until("the question", |ui| ui.shows("Alert", "This name is taken"));
        ui.click("same-skip");
        assert!(!ui.shows("Alert", "This name is taken"), "for both");
        assert_eq!(names(ui), ["a.txt", "b.txt"]);

        bring(ui, both.clone());
        ui.until("the question", |ui| ui.shows("Alert", "This name is taken"));
        ui.click("same-all");
        ui.click("same-keep");
        assert!(ui.shows("Alert", "This name is taken"), "now for b.txt");
        ui.click("same-replace");
        wait_for(ui, &["a (2).txt", "a.txt", "b.txt"]);
        ui.click("docs-tree-Trash");
        wait_for(ui, &["b.txt"]);
        fs::remove_dir_all(top).unwrap();
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn several_things_are_picked_and_moved(pool: PgPool) {
    with_owner(pool, |ui| {
        open_page(ui);
        let project = on(ui, |this, _, _| this.selected.unwrap());
        for name in ["a.txt", "b.txt", "c.txt"] {
            on(ui, |this, _, cx| {
                let to = protocol::AttachTo::Project(project);
                let file = (name.to_owned(), FileSource::Memory(name.as_bytes().into()));
                this.send_files(to, vec![file], cx);
            });
        }
        ui.until("the files", |ui| names(ui).len() == 3);
        ui.click("docs-sort-Name");
        ui.click("docs-new-folder");
        ui.type_text("Contracts");
        ui.press("enter");
        wait_for(ui, &["Contracts", "a.txt", "b.txt", "c.txt"]);
        ui.click("docs-new-folder");
        ui.type_text("contracts");
        ui.press("enter");
        assert!(ui.shows("Alert", "There is already a folder called contracts here."));
        ui.keys("escape");

        ui.click("doc-check-a.txt");
        let last = ui.bounds("doc-check-c.txt").right_center() + gpui_kit::point(px(60.), px(0.));
        ui.cx.simulate_click(last, Modifiers::shift());
        assert_eq!(picked(ui), 3);
        assert!(
            ui.shows("Status", "3 items selected, 15 B"),
            "{:#?}",
            ui.nodes()
        );
        ui.cx.simulate_click(last, Modifiers::control());
        assert_eq!(picked(ui), 2);
        ui.click("docs-act-move-to");
        ui.press("enter");
        wait_for(ui, &["Contracts", "c.txt"]);
        assert!(ui.shows("Alert", "Moved to Contracts."));

        let (from, to) = (
            ui.bounds("doc-check-c.txt").right_center() + gpui_kit::point(px(60.), px(0.)),
            ui.bounds("docs-tree-Contracts").center(),
        );
        ui.drag(from, to);
        wait_for(ui, &["Contracts"]);
        ui.click("docs-tree-Contracts");
        assert_eq!(names(ui), ["a.txt", "b.txt", "c.txt"]);
        ui.keys("ctrl-a");
        assert_eq!(picked(ui), 3);
        ui.keys("escape");
        assert_eq!(picked(ui), 0);
        assert!(ui.shows("Region", "Documents"), "Esc only let them go");
    })
    .await;
}

/// Folders of the project by their paths, and the files in them.
fn fill(ui: &mut Ui, files: &[&str]) {
    let top = on_the_disk(files);
    let mut inside: Vec<_> = fs::read_dir(&top)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    inside.sort();
    let count = inside.len();
    bring(ui, inside);
    ui.until("the files", |ui| {
        names(ui).len() == count && ui.pending() == 0
    });
    // The bars of what was sent stand above the list until then.
    ui.until("the bars to go", |ui| !ui.shows("ProgressIndicator", ""));
    ui.click("docs-sort-Name");
    fs::remove_dir_all(top).unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn it_goes_back_and_forward_as_explorer_does(pool: PgPool) {
    with_owner(pool, |ui| {
        open_page(ui);
        fill(
            ui,
            &["Design/Screens/login.txt", "Design/home.txt", "notes.txt"],
        );
        assert_eq!(names(ui), ["Design", "notes.txt"]);
        ui.click("doc-check-notes.txt");
        assert!(ui.shows("Group", "Details"), "{:#?}", ui.nodes());
        assert!(ui.shows("Label", "Size: 9 B"), "{:#?}", ui.nodes());

        ui.double_click("doc-open-Design");
        assert_eq!(names(ui), ["Screens", "home.txt"]);
        ui.click("docs-below-1");
        ui.press("enter");
        assert_eq!(names(ui), ["login.txt"], "by the arrow after Design");
        ui.keys("alt-left");
        assert_eq!(names(ui), ["Screens", "home.txt"]);
        assert_eq!(picked(ui), 1, "the folder one was in");
        ui.click("docs-back");
        assert_eq!(names(ui), ["Design", "notes.txt"]);
        ui.keys("alt-right");
        ui.click("docs-ahead");
        assert_eq!(names(ui), ["login.txt"]);
        ui.click("docs-up");
        assert_eq!(names(ui), ["Screens", "home.txt"]);
        ui.click("docs-crumb-Website");
        assert_eq!(names(ui), ["Design", "notes.txt"]);
        ui.click("docs-details");
        assert!(!ui.shows("Group", "Details"));
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_name_is_changed_where_it_stands(pool: PgPool) {
    with_owner(pool, |ui| {
        open_page(ui);
        fill(ui, &["a.txt", "b.txt", "Plans/c.txt"]);
        assert_eq!(names(ui), ["Plans", "a.txt", "b.txt"]);
        ui.keys("down down");
        assert_eq!(picked(ui), 1);
        ui.keys("f2");
        ui.type_text("agenda");
        ui.press("enter");
        wait_for(ui, &["Plans", "agenda.txt", "b.txt"]);
        assert!(!ui.shows("Dialog", ""), "no dialog for it");
        assert!(ui.focused().starts_with("agenda.txt"), "{}", ui.focused());

        ui.keys("f2");
        ui.type_text("setup.exe/");
        ui.press("enter");
        assert!(
            ui.shows("Alert", "Not a name a file can have"),
            "{:#?}",
            ui.nodes()
        );
        ui.keys("escape");
        assert!(ui.maybe_bounds("doc-name").is_none());
        assert_eq!(names(ui), ["Plans", "agenda.txt", "b.txt"]);

        // A press elsewhere keeps the name.
        ui.click("doc-open-Plans");
        ui.click("docs-act-rename");
        ui.type_text("Ideas");
        ui.slow_click("docs-files");
        wait_for(ui, &["Ideas", "agenda.txt", "b.txt"]);
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn cut_things_are_pasted_into_another_folder(pool: PgPool) {
    with_owner(pool, |ui| {
        open_page(ui);
        fill(ui, &["Plans/Old/c.txt", "a.txt", "b.txt"]);
        assert_eq!(names(ui), ["Plans", "a.txt", "b.txt"]);
        ui.keys("down down shift-down");
        assert_eq!(picked(ui), 2);
        ui.keys("ctrl-x");
        ui.click("docs-tree-Plans");
        ui.keys("ctrl-v");
        wait_for(ui, &["Old", "a.txt", "b.txt"]);

        // A folder does not go into itself or one in it.
        ui.click("docs-tree-All documents");
        assert_eq!(names(ui), ["Plans"]);
        ui.click("doc-open-Plans");
        ui.click("docs-cut");
        ui.click("docs-tree-Plans");
        ui.keys("ctrl-v");
        assert_eq!(names(ui), ["Old", "a.txt", "b.txt"]);
        ui.click("docs-tree-All documents");
        assert_eq!(names(ui), ["Plans"]);
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_arrows_walk_over_large_icons(pool: PgPool) {
    with_owner(pool, |ui| {
        open_page(ui);
        let files: Vec<String> = (10..60).map(|n| format!("{n}.txt")).collect();
        let files: Vec<&str> = files.iter().map(String::as_str).collect();
        fill(ui, &files);
        ui.click("docs-grid-view");
        ui.keys("home right");
        assert!(ui.focused().starts_with("11.txt"), "{}", ui.focused());
        ui.keys("down up left");
        assert!(ui.focused().starts_with("10.txt"), "{}", ui.focused());
        ui.keys("end");
        assert!(ui.focused().starts_with("59.txt"), "{}", ui.focused());
        let (icon, pane) = (ui.bounds("doc-card-59.txt"), ui.bounds("docs-files"));
        assert!(icon.bottom() <= pane.bottom(), "{icon:?} in {pane:?}");
        ui.keys("shift-home");
        assert_eq!(picked(ui), 50);
        ui.press("escape");
        assert_eq!(picked(ui), 0);
    })
    .await;
}

/// The search of the page finds words inside the project's files, and opens them there.
#[sqlx::test(migrations = "../../migrations")]
async fn the_search_finds_words_inside_files(pool: PgPool) {
    let world = World::start(pool.clone()).await;
    let token = world.token(world.owner).await;
    let (server, workspace, owner) = (world.server, world.workspace, world.owner);
    let runtime = tokio::runtime::Handle::current();
    tokio::task::spawn_blocking(move || {
        let ui = &mut Ui::open(server, workspace, owner, &token);
        open_page(ui);
        on(ui, |this, _, cx| {
            let project = this.selected.unwrap();
            let text = b"The harbour opens at nine.".to_vec();
            let file = ("minutes.txt".to_owned(), FileSource::Memory(text.into()));
            this.send_files(protocol::AttachTo::Project(project), vec![file], cx);
        });
        ui.until("the file", |ui| names(ui) == ["minutes.txt"]);
        let text = "The harbour opens at nine.";
        runtime.block_on(read_like_a_server(&pool, workspace, text));

        ui.click("docs-search");
        ui.type_text("harbour");
        assert!(names(ui).is_empty(), "no name has the word");
        let found = "Open minutes.txt, Documents \u{b7} Website, harbour opens at nine";
        ui.until_later("the words", |ui| ui.shows("Button", found));
        assert!(!ui.shows("Label", "No documents found"));
        ui.click("docs-inside-0");
        assert!(ui.shows("Dialog", "minutes.txt"), "{:#?}", ui.nodes());
        ui.keys("escape");

        // A filter that leaves the file out leaves its words out too.
        on(ui, |this, _, cx| {
            this.docs.as_mut().unwrap().kind = Some(FileKind::Picture);
            cx.notify();
        });
        assert!(!ui.shows("List", "Inside files"));
    })
    .await
    .unwrap();
}
