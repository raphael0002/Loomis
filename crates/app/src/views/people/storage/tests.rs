use client::FileSource;
use domain::IssueId;
use protocol::{AttachTo, Op};
use sqlx::PgPool;

use super::*;
use crate::{
    tests::Ui,
    views::tests::{list_with, scroll_down, with_owner},
};

fn on<R>(ui: &mut Ui, act: impl FnOnce(&mut Workspace, &mut Context<Workspace>) -> R) -> R {
    let root = ui.root;
    let done = root
        .update(&mut ui.cx, |this, _, cx| act(this, cx))
        .unwrap();
    ui.cx.run_until_parked();
    done
}

/// A task with these files, and Settings' Files open.
fn files_page(ui: &mut Ui, files: &[(&str, usize)]) -> IssueId {
    list_with(ui, &["Fix login"]);
    ui.until("saved", |ui| ui.pending() == 0);
    ui.keys("j");
    ui.press("enter");
    let first = |this: &mut Workspace, _: &mut Context<Workspace>| {
        this.engine.model().issues().next().map(|issue| issue.id)
    };
    let issue = on(ui, first).unwrap();
    for (name, size) in files {
        let file = (
            (*name).to_owned(),
            FileSource::Memory(vec![b'a'; *size].into()),
        );
        on(ui, |this, cx| {
            this.send_files(AttachTo::Issue(issue), vec![file], cx);
        });
        ui.until("the file to come back", |ui| {
            ui.shows("Button", &format!("Open {name}, "))
        });
    }
    ui.keys("escape ctrl-shift-m");
    ui.until("the owner", |ui| ui.shows("ListItem", "Owner"));
    ui.click("settings-files");
    ui.until("the files", |ui| ui.shows("List", "All files"));
    ui.until("the numbers", |ui| ui.shows("Group", "Used: "));
    ui.until("the settings", |ui| ui.shows("Button", "Largest file"));
    issue
}

fn listed(ui: &mut Ui) -> Vec<String> {
    // Nothing is drawn as a list while it is asked for.
    if !ui.shows("List", "All files") {
        return Vec::new();
    }
    let rows = ui.items_in("All files").into_iter();
    rows.map(|row| row.split(", ").next().unwrap_or_default().to_owned())
        .collect()
}

#[sqlx::test(migrations = "../../migrations")]
async fn files_are_listed_filtered_deleted_restored_and_erased(pool: PgPool) {
    with_owner(pool, |ui| {
        files_page(ui, &[("small.txt", 10), ("large.txt", 3000)]);
        assert!(
            ui.shows("Group", "Files: 2. 3 KB together"),
            "{:#?}",
            ui.nodes()
        );
        assert_eq!(listed(ui), ["large.txt", "small.txt"], "the newest first");
        ui.click("files-largest");
        ui.until_later("the largest", |ui| listed(ui) == ["large.txt", "small.txt"]);

        // Several at once: they ask, leave the list, and the numbers follow.
        ui.click("files-tick-large.txt");
        ui.click("files-tick-small.txt");
        assert!(ui.shows("Status", "2 files chosen"), "{:#?}", ui.nodes());
        ui.click("files-delete");
        assert!(ui.shows("Dialog", "Delete 2 files?"), "{:#?}", ui.nodes());
        ui.confirm();
        assert!(ui.shows("Alert", "Moved 2 files to the trash."));
        ui.until_later("nothing left", |ui| ui.shows("Label", "No files yet"));
        ui.until_later("the numbers", |ui| ui.shows("Group", "In the trash: 2"));

        ui.click("files-in-trash");
        ui.until_later("the trash", |ui| listed(ui).len() == 2);
        ui.click("files-restore-small.txt");
        assert_eq!(listed(ui), ["large.txt"], "at once");
        ui.until_later("saved", |ui| ui.pending() == 0);
        ui.until_later("the numbers", |ui| ui.shows("Group", "In the trash: 1"));

        ui.click("files-empty-trash");
        assert!(ui.shows("Dialog", "Empty the trash?"), "{:#?}", ui.nodes());
        ui.confirm();
        ui.until_later("the answer", |ui| {
            ui.shows("Alert", "Erased 1 file for good.")
        });
        ui.until_later("an empty trash", |ui| {
            ui.shows("Label", "The trash is empty")
        });

        // They take the button to empty it away, and the list moves up.
        ui.until_later("the numbers", |ui| ui.shows("Group", "In the trash: 0"));

        // The search is by name, and says when nothing fits.
        ui.click("files-newest");
        ui.until_later("the one left", |ui| listed(ui) == ["small.txt"]);
        ui.click("files-kind");
        ui.until_later("the kinds", |ui| ui.shows("Menu", "Kind"));
        ui.click("files-kind-1");
        ui.until_later("no pictures", |ui| ui.shows("Label", "Nothing found"));
        ui.click("files-kind");
        ui.click("files-kind-0");
        ui.until_later("all again", |ui| listed(ui) == ["small.txt"]);
        ui.click("files-row-small.txt");
        assert!(ui.shows("Dialog", "small.txt"), "{:#?}", ui.nodes());
        ui.keys("escape");
        assert_eq!(listed(ui), ["small.txt"], "back on the page");

        // One that went to the trash with its folder is listed there, and stays with it.
        let folder = domain::FolderId::from_uuid(uuid::Uuid::now_v7());
        on(ui, |this, cx| {
            let project = this.engine.model().projects().next().unwrap().id;
            let name = "Old".to_owned();
            let op = Op::CreateFolder {
                id: folder,
                project,
                parent: None,
                name,
            };
            assert!(this.send(vec![op], cx));
        });
        ui.until("the folder", |ui| ui.pending() == 0);
        on(ui, |this, cx| {
            let file = (
                "notes.txt".to_owned(),
                FileSource::Memory(vec![b'a'; 5].into()),
            );
            this.send_files(AttachTo::Folder(folder), vec![file], cx);
        });
        ui.until("the file", |ui| {
            on(ui, |this, _| {
                let model = this.engine.model();
                let project = model.projects().next().unwrap().id;
                model.folder_items(project).get(&folder).copied()
            }) == Some(1)
        });
        on(ui, |this, cx| {
            let op = Op::ArchiveFolder {
                id: folder,
                archived: true,
            };
            assert!(this.send(vec![op], cx));
        });
        ui.until("the folder in the trash", |ui| ui.pending() == 0);
        ui.click("files-in-trash");
        ui.until_later("the file in it", |ui| listed(ui) == ["notes.txt"]);
        let row = ui.items_in("All files").remove(0);
        assert!(row.ends_with(" with its folder"), "{row}");
        assert!(!ui.shows("Button", "Restore notes.txt"));
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn what_may_be_uploaded_is_set_on_the_page(pool: PgPool) {
    with_owner(pool, |ui| {
        files_page(ui, &[("small.txt", 10)]);
        for _ in 0..8 {
            crate::views::tests::scroll_down(ui, "settings-page", 400.);
        }
        ui.click("files-space");
        ui.click("files-space-1");
        ui.until("the limit in the numbers", |ui| {
            ui.shows("Group", "Used: 10 B. of 1.0 GB allowed")
        });
        ui.click("files-kinds");
        ui.click("files-kinds-0");
        ui.until("one kind less", |ui| {
            ui.shows("Button", "Kinds that may be uploaded, 8 of 9")
        });
        assert!(ui.shows("Menu", "Kinds that may be uploaded"), "stays open");
        ui.keys("escape");

        // A shorter time in the trash erases files, so it asks.
        let days = |ui: &mut Ui| {
            on(ui, |this, _| {
                let rules = this.people.as_ref().unwrap().storage.rules.here();
                rules.map(|settings| settings.rules.trash_days).unwrap()
            })
        };
        let before = days(ui);
        ui.click("files-trash-days");
        ui.click("files-trash-days-0");
        assert!(
            ui.shows("Dialog", "Keep deleted files for "),
            "{:#?}",
            ui.nodes()
        );
        assert_eq!(days(ui), before, "not before the answer");
        ui.confirm();
        ui.until_later("the shorter time", |ui| days(ui) < before);
        let kept = on(ui, |this, _| {
            let rules = this.people.as_ref().unwrap().storage.rules.here();
            rules.map(|settings| settings.rules.clone()).unwrap()
        });
        assert_eq!(kept.space_bytes, Some(1 << 30));
        assert_eq!(kept.kinds.map(|kinds| kinds.len()), Some(8));
    })
    .await;
}

#[test]
fn sizes_and_counts_read_well() {
    let sizes = [
        (0, "0 B"),
        (1023, "1023 B"),
        (1025, "2 KB"),
        (3 << 20, "3.0 MB"),
        ((3 << 20) + (1 << 19), "3.5 MB"),
        (250 << 20, "250 MB"),
        (4 << 30, "4.0 GB"),
    ];
    for (bytes, text) in sizes {
        assert_eq!(room(bytes), text);
    }
    assert_eq!(files_text(1), "1 file");
    assert_eq!(files_text(1_284), "1,284 files");
    assert_eq!(grouped(1_000_000), "1,000,000");
    assert_eq!(grouped(999), "999");
}

#[test]
fn the_months_without_files_are_shown_too() {
    let months = last_months(&[("2026-02".into(), 7), ("2024-01".into(), 9)], (2026, 3));
    assert_eq!(months.len(), 12);
    assert_eq!(months[0], ("2025-04".into(), 0));
    assert_eq!(months[10], ("2026-02".into(), 7));
    assert_eq!(months[11], ("2026-03".into(), 0));
}

#[sqlx::test(migrations = "../../migrations")]
async fn many_files_come_in_pages(pool: PgPool) {
    with_owner(pool, |ui| {
        let names: Vec<_> = (1..=26).map(|at| format!("file-{at:02}.txt")).collect();
        let files: Vec<_> = names.iter().map(|name| (name.as_str(), 10)).collect();
        files_page(ui, &files);
        assert_eq!(listed(ui).len(), 26);
        assert!(
            ui.shows("Status", "1 to 26 of 26 files"),
            "{:#?}",
            ui.nodes()
        );
        let foot = |ui: &mut Ui| {
            for _ in 0..12 {
                scroll_down(ui, "settings-page", 400.);
            }
        };
        foot(ui);
        ui.click("files-size-25");
        ui.until("a full page", |ui| listed(ui).len() == 25);
        assert!(!ui.shows("Button", "Show more files"));
        foot(ui);
        ui.click("files-next");
        ui.until("the oldest", |ui| listed(ui) == ["file-01.txt"]);
        assert!(ui.shows("Status", "26 to 26 of 26 files"));

        // Once the last file of the page goes, the page before it shows.
        ui.click("files-tick-file-01.txt");
        ui.click("files-delete");
        ui.confirm();
        assert!(!ui.shows("Label", "No files yet"), "{:#?}", ui.nodes());
        ui.until_later("the page before", |ui| listed(ui).len() == 25);
        assert!(!ui.shows("Status", "26 to 26"), "{:#?}", ui.nodes());
    })
    .await;
}
