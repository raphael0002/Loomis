use std::path::Path;

use gpui_kit::{ExternalPaths, FileDropEvent};
use sqlx::PgPool;

use super::*;
use crate::{
    tests::{Ui, World},
    views::tests::{list_with, with_owner},
};

/// A picture of 4 by 2 points.
const PICTURE: &[u8] = &[
    0x42, 0x4D, 0x4E, 0, 0, 0, 0, 0, 0, 0, 0x36, 0, 0, 0, 0x28, 0, 0, 0, 4, 0, 0, 0, 2, 0, 0, 0, 1,
    0, 0x18, 0, 0, 0, 0, 0, 0x18, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 200, 10,
    10, 200, 10, 10, 200, 10, 10, 200, 10, 10, 10, 200, 10, 10, 200, 10, 10, 200, 10, 10, 200, 10,
];

fn open_task(ui: &mut Ui) -> IssueId {
    list_with(ui, &["Fix login"]);
    ui.until("saved", |ui| ui.pending() == 0);
    ui.keys("j");
    ui.press("enter");
    assert!(ui.shows("Group", "Files, 0"), "{:#?}", ui.nodes());
    let issue = |root: &Workspace, _: &App| root.engine.model().issues().next().unwrap().id;
    ui.root.read_with(&ui.app, issue).unwrap()
}

fn on<R>(
    ui: &mut Ui,
    act: impl FnOnce(&mut Workspace, &mut Window, &mut Context<Workspace>) -> R,
) -> R {
    let root = ui.root;
    let done = root.update(&mut ui.cx, act).unwrap();
    ui.cx.run_until_parked();
    done
}

/// Sends `bytes` as a file named `name` and waits for its card.
fn add(ui: &mut Ui, to: AttachTo, name: &str, bytes: &[u8]) {
    let file = (name.to_owned(), FileSource::Memory(bytes.into()));
    on(ui, |this, _, cx| this.send_files(to, vec![file], cx));
    ui.until("the file to come back", |ui| {
        ui.shows("Button", &format!("Open {name}, "))
    });
}

/// Shows a picture for every file named, as if the server had sent its small copy.
fn give_art(ui: &mut Ui, issue: IssueId) {
    on(ui, |this, _, cx| {
        for item in this.task_files(issue) {
            let image = Arc::new(Image::from_bytes(ImageFormat::Bmp, PICTURE.to_vec()));
            this.files
                .art
                .insert((item.id, CopySize::Small), (0, Art::Here(image)));
        }
        cx.notify();
    });
}

fn left(ui: &mut Ui, issue: IssueId) -> Vec<String> {
    on(ui, |this, _, _| {
        let files = this.task_files(issue).into_iter();
        files.map(|file| file.name.to_string()).collect()
    })
}

#[test]
fn a_part_sent_is_a_percentage_that_never_says_done() {
    assert_eq!(percent(0, None), 0);
    assert_eq!(percent(5, Some(0)), 0);
    assert_eq!(percent(50, Some(200)), 25);
    assert_eq!(percent(200, Some(200)), 99);
    assert_eq!(percent(900, Some(200)), 99);
}

#[test]
fn only_pictures_are_drawn_and_nothing_that_could_run() {
    assert_eq!(format_of("image/webp"), Some(ImageFormat::Webp));
    for never in ["image/svg+xml", "text/html", "application/pdf", ""] {
        assert_eq!(format_of(never), None, "{never}");
    }
    assert!(matches!(
        art(Some(Err(FileError::NoPreview))),
        Art::None(Missing::Never)
    ));
    assert_eq!(why(&FileError::NotHere).as_ref(), "Not on this device yet");
    assert_eq!(
        why(&FileError::Gone).as_ref(),
        "It was deleted, or you may no longer see it."
    );
}

#[test]
fn the_clipboard_gives_pictures_and_files_but_not_the_picture_beside_a_text() {
    let image = Image::from_bytes(ImageFormat::Png, vec![1, 2, 3]);
    let files = on_clipboard(&ClipboardItem::new_image(&image));
    let names: Vec<_> = files.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names, ["Screenshot.png"]);
    assert!(on_clipboard(&ClipboardItem::new_string("words".into())).is_empty());
    assert!(on_disk(&[std::env::temp_dir()]).is_empty(), "no folders");
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_file_is_added_seen_deleted_and_brought_back(pool: PgPool) {
    with_owner(pool, |ui| {
        let issue = open_task(ui);
        let to = AttachTo::Issue(issue);
        add(ui, to, "error.bmp", PICTURE);
        add(ui, to, "notes.txt", b"one\ntwo\n");
        assert!(ui.shows("Group", "Files, 2"), "{:#?}", ui.nodes());
        give_art(ui, issue);

        // A press opens the preview in the app; the arrows go through the files of the task.
        ui.click("file-error.bmp");
        assert!(ui.shows("Dialog", "error.bmp, 1 of 2"), "{:#?}", ui.nodes());
        ui.keys("right");
        assert!(ui.shows("Dialog", "notes.txt, 2 of 2"));
        ui.keys("right");
        assert!(ui.shows("Dialog", "notes.txt, 2 of 2"), "that was the last");
        ui.until("the text", |ui| ui.shows("Label", "two"));
        ui.keys("i");
        assert!(ui.shows("Label", "Size: 8 B"), "{:#?}", ui.nodes());
        ui.keys("left escape");
        assert!(!ui.shows("Dialog", "error.bmp, "), "{:#?}", ui.nodes());
        assert!(ui.shows("Group", "Files, 2"), "back at the task");
        assert!(
            ui.focused().starts_with("Open error.bmp"),
            "{}",
            ui.focused()
        );

        // Delete asks, moves it to the trash, and Ctrl+Z takes it back.
        ui.press("delete");
        assert!(ui.shows("Dialog", "Delete the file “error.bmp”?"));
        ui.confirm();
        assert!(
            ui.shows("Alert", "Moved error.bmp to the trash."),
            "{:#?}",
            ui.nodes()
        );
        assert_eq!(left(ui, issue), ["notes.txt"]);
        ui.keys("ctrl-z");
        assert_eq!(left(ui, issue), ["error.bmp", "notes.txt"]);
        ui.until("saved", |ui| ui.pending() == 0);
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_trash_of_a_task_restores_and_erases(pool: PgPool) {
    with_owner(pool, |ui| {
        let issue = open_task(ui);
        let to = AttachTo::Issue(issue);
        add(ui, to, "a.txt", b"a");
        add(ui, to, "b.txt", b"b");
        // From the preview it goes on to the next file, and closes after the last.
        ui.click("file-a.txt");
        ui.press("delete");
        ui.confirm();
        assert!(ui.shows("Dialog", "b.txt"), "{:#?}", ui.nodes());
        ui.press("delete");
        ui.confirm();
        assert!(!ui.shows("Heading", "b.txt"), "{:#?}", ui.nodes());
        assert_eq!(left(ui, issue), [""; 0]);

        ui.click("files-trash");
        assert!(ui.shows("ListItem", "a.txt"), "{:#?}", ui.nodes());
        let id = on(ui, |this, _, _| this.trashed_files(to)[0].id);
        ui.click(&format!("restore-{id}"));
        assert_eq!(left(ui, issue), ["a.txt"]);
        ui.until("saved", |ui| ui.pending() == 0);

        let id = on(ui, |this, _, _| this.trashed_files(to)[0].id);
        ui.click(&format!("erase-{id}"));
        assert!(
            ui.shows("Dialog", "Erase b.txt for good?"),
            "{:#?}",
            ui.nodes()
        );
        ui.confirm();
        ui.until("the server to erase it", |ui| ui.pending() == 0);
        assert_eq!(on(ui, |this, _, _| this.trashed_files(to).len()), 0);
        assert!(ui.shows("Dialog", "Deleted files"), "the trash stays open");
        assert!(ui.shows("Alert", "Erased b.txt."), "{:#?}", ui.nodes());
        // The button that had the keyboard is gone: the page below must not get it.
        ui.keys("shift-d");
        assert!(ui.shows("Dialog", "Deleted files"));
        assert!(!done(ui, issue), "a key reached the task under the dialog");
        ui.keys("escape");
        assert!(!ui.shows("Dialog", "Deleted files"));
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_files_menu_renames_copies_its_link_and_downloads(pool: PgPool) {
    with_owner(pool, |ui| {
        let issue = open_task(ui);
        add(ui, AttachTo::Issue(issue), "draft.txt", b"words");
        ui.right_click("file-draft.txt");
        assert!(ui.shows("MenuItem", "Rename"), "{:#?}", ui.nodes());
        assert!(ui.shows("MenuItem", "Open in its program"));
        ui.click("file-rename");
        assert_eq!(ui.focused(), "Name of the file");
        ui.keys("ctrl-a");
        ui.type_text("virus.exe");
        ui.keys("enter");
        assert!(
            ui.shows("Alert", "Programs are refused"),
            "{:#?}",
            ui.nodes()
        );
        ui.keys("ctrl-a");
        ui.type_text("final");
        ui.keys("enter");
        assert_eq!(left(ui, issue), ["final.txt"]);
        ui.until("saved", |ui| ui.pending() == 0);
        assert_eq!(left(ui, issue), ["final.txt"], "the server took it");

        ui.right_click("file-final.txt");
        ui.click("file-copy-link");
        let link = ui.app.read_from_clipboard().and_then(|item| item.text());
        let link = link.unwrap();
        assert!(
            link.starts_with("loomis://open/") && link.contains("/file-"),
            "{link}"
        );

        let folder = std::env::temp_dir().join(format!("loomis-save-{}", Uuid::now_v7()));
        std::fs::create_dir_all(&folder).unwrap();
        let chosen = folder.join("mine.txt");
        ui.right_click("file-final.txt");
        ui.click("file-download");
        assert!(ui.app.did_prompt_for_new_path());
        let answer = chosen.clone();
        ui.app.simulate_new_path_selection(move |_| Some(answer));
        ui.until("the download", |ui| {
            ui.shows("Alert", "Downloaded final.txt")
        });
        assert_eq!(std::fs::read(&chosen).unwrap(), b"words");
        remove(&folder);
    })
    .await;
}

fn remove(folder: &Path) {
    std::fs::remove_dir_all(folder).unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_upload_that_is_refused_says_why_and_can_be_tried_again(pool: PgPool) {
    with_owner(pool, |ui| {
        let issue = open_task(ui);
        let to = AttachTo::Issue(issue);
        let program = (
            "tool.exe".to_owned(),
            FileSource::Memory(b"MZ".as_slice().into()),
        );
        on(ui, |this, _, cx| this.send_files(to, vec![program], cx));
        ui.until("the refusal", |ui| {
            ui.shows("Alert", "tool.exe was not sent")
        });
        assert!(
            ui.shows("Button", "Try again, tool.exe"),
            "{:#?}",
            ui.nodes()
        );
        let id = on(ui, |this, _, _| this.files.sending[0].file.id);
        ui.click(&format!("file-remove-{id}"));
        assert!(!ui.shows("Alert", "tool.exe was not sent"));

        // What is on the clipboard goes on the open task.
        let image = Image::from_bytes(ImageFormat::Bmp, PICTURE.to_vec());
        ui.app.write_to_clipboard(ClipboardItem::new_image(&image));
        ui.keys("ctrl-v");
        ui.until("the screenshot", |ui| {
            ui.shows("Button", "Open Screenshot.bmp, ")
        });
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_viewer_sees_and_downloads_but_does_not_change(pool: PgPool) {
    let world = World::start(pool).await;
    let owner_token = world.token(world.owner).await;
    let viewer = world.member("guest").await;
    let token = world.token(viewer).await;
    let (server, workspace, owner) = (world.server, world.workspace, world.owner);
    let runtime = tokio::runtime::Handle::current();
    tokio::task::spawn_blocking(move || {
        let ada = &mut Ui::open(server, workspace, owner, &owner_token);
        let issue = open_task(ada);
        add(ada, AttachTo::Issue(issue), "plan.txt", b"words");

        runtime.block_on(world.join_projects(viewer, "viewer"));
        let ui = &mut Ui::open(server, workspace, viewer, &token);
        ui.until("the file", |ui| {
            let known = |root: &Workspace, _: &App| !root.task_files(issue).is_empty();
            ui.root.read_with(&ui.app, known).unwrap()
        });
        let acts = on(ui, |this, _, _| {
            let item = this.task_files(issue)[0].clone();
            this.file_acts(&item)
        });
        assert!(acts.contains(&Act::Download) && acts.contains(&Act::Open));
        for never in [Act::Delete, Act::Rename] {
            assert!(!acts.contains(&never), "{never:?}");
        }
        on(ui, |this, window, cx| {
            let item = this.task_files(issue)[0].clone();
            this.trash_file(&item, window, cx);
        });
        assert_eq!(left(ui, issue), ["plan.txt"]);
        assert_eq!(ui.pending(), 0);
    })
    .await
    .unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_link_to_a_file_opens_it_where_it_is(pool: PgPool) {
    with_owner(pool, |ui| {
        let issue = open_task(ui);
        add(ui, AttachTo::Issue(issue), "brief.txt", b"words");
        let id = on(ui, |this, _, _| this.task_files(issue)[0].id);
        ui.keys("escape");
        ui.click("tree-Website-docs");
        assert!(on(ui, |this, window, cx| this.follow_file_link(id, window, cx)));
        assert!(ui.shows("Heading", "brief.txt"), "{:#?}", ui.nodes());
        let gone = AttachmentId::from_uuid(Uuid::now_v7());
        assert!(!on(ui, |this, window, cx| {
            this.follow_file_link(gone, window, cx)
        }));
        // Going to another page takes the preview along.
        ui.keys("ctrl-shift-b");
        assert!(!ui.shows("Heading", "brief.txt"), "{:#?}", ui.nodes());
    })
    .await;
}

/// The preview must not hold on to a file that this person lost sight of.
#[sqlx::test(migrations = "../../migrations")]
async fn a_file_that_goes_away_leaves_the_open_preview(pool: PgPool) {
    with_owner(pool, |ui| {
        let issue = open_task(ui);
        add(ui, AttachTo::Issue(issue), "secret.bmp", PICTURE);
        ui.click("file-secret.bmp");
        on(ui, |this, _, cx| {
            let image = Image::from_bytes(ImageFormat::Bmp, PICTURE.to_vec());
            this.files.viewer.as_mut().unwrap().sent(image);
            cx.notify();
        });
        assert!(ui.shows("Image", "secret.bmp"), "{:#?}", ui.nodes());
        let id = on(ui, |this, _, _| this.task_files(issue)[0].id);
        on(ui, |this, _, cx| {
            this.mutate(Op::ArchiveAttachment { id, archived: true }, cx);
        });
        assert!(!ui.shows("Image", "secret.bmp"), "{:#?}", ui.nodes());
        assert!(ui.shows("Group", "This file is not here any more"));
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_upload_that_is_cancelled_leaves_nothing_behind(pool: PgPool) {
    with_owner(pool, |ui| {
        let issue = open_task(ui);
        let to = AttachTo::Issue(issue);
        let bytes = FileSource::Memory(vec![7; 9 * 1024 * 1024].into());
        let file = ("Long.bin".to_owned(), bytes);
        let id = on(ui, |this, _, cx| {
            this.send_files(to, vec![file], cx);
            this.files.sending[0].file.id
        });
        on(ui, |this, _, cx| this.cancel_sending(id, cx));
        assert!(on(ui, |this, _, _| this.files.sending.is_empty()));
        // A file sent after it comes back alone.
        add(ui, to, "Next.txt", b"next");
        assert_eq!(left(ui, issue), ["Next.txt"]);
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn files_dropped_on_a_task_are_added_to_it(pool: PgPool) {
    with_owner(pool, |ui| {
        let issue = open_task(ui);
        let folder = std::env::temp_dir().join(format!("loomis-drop-{}", Uuid::now_v7()));
        std::fs::create_dir(&folder).unwrap();
        let path = folder.join("Dropped.txt");
        std::fs::write(&path, b"dropped").unwrap();
        let paths = ExternalPaths([path].into_iter().collect());
        let position = ui.bounds("sheet-title").center();
        ui.cx
            .simulate_event(FileDropEvent::Entered { position, paths });
        ui.cx.simulate_event(FileDropEvent::Pending { position });
        ui.cx.simulate_event(FileDropEvent::Submit { position });
        ui.until("the dropped file", |ui| {
            ui.shows("Button", "Open Dropped.txt, ")
        });
        assert_eq!(left(ui, issue), ["Dropped.txt"]);
        remove(&folder);
    })
    .await;
}

/// Search, a link or a notification can open something else while a file is looked at.
#[sqlx::test(migrations = "../../migrations")]
async fn a_preview_goes_when_its_task_does(pool: PgPool) {
    with_owner(pool, |ui| {
        let issue = open_task(ui);
        add(ui, AttachTo::Issue(issue), "brief.txt", b"words");
        ui.click("file-brief.txt");
        assert!(ui.shows("Heading", "brief.txt"), "{:#?}", ui.nodes());
        on(ui, Workspace::close_panel);
        assert!(!ui.shows("Heading", "brief.txt"), "{:#?}", ui.nodes());
    })
    .await;
}

fn done(ui: &mut Ui, issue: IssueId) -> bool {
    let done = |this: &Workspace, _: &App| {
        let model = this.engine.model();
        let state = model.issue(issue).unwrap().state;
        let done = domain::StatusCategory::Done;
        model.states().any(|s| s.id == state && s.category == done)
    };
    ui.root.read_with(&ui.app, done).unwrap()
}

/// What had the keyboard can go away with the file it belonged to.
#[sqlx::test(migrations = "../../migrations")]
async fn the_keyboard_stays_in_the_preview(pool: PgPool) {
    with_owner(pool, |ui| {
        let issue = open_task(ui);
        let to = AttachTo::Issue(issue);
        for name in ["a.txt", "b.txt"] {
            add(ui, to, name, b"words");
        }
        ui.click("file-a.txt");
        assert!(ui.shows("Heading", "a.txt"), "{:#?}", ui.nodes());
        // The arrow is not drawn at the last file.
        for _ in 0..20 {
            if ui.focused() == "Next file, Right" {
                break;
            }
            ui.keys("tab");
        }
        assert_eq!(ui.focused(), "Next file, Right");
        ui.press("enter");
        assert!(ui.shows("Heading", "b.txt"), "{:#?}", ui.nodes());
        ui.keys("shift-d");
        assert!(!done(ui, issue), "a key reached the task under the preview");
        ui.keys("left");
        assert!(ui.shows("Heading", "a.txt"), "{:#?}", ui.nodes());
        // The menu over it keeps the keys of the page away too.
        ui.click("file-preview-more");
        assert!(ui.shows("Menu", "a.txt"), "{:#?}", ui.nodes());
        ui.keys("shift-d");
        ui.keys("c");
        assert!(!done(ui, issue));
        assert!(ui.shows("Menu", "a.txt"), "{:#?}", ui.nodes());
        ui.keys("escape");
        // A dialog of the page does not open behind it.
        ui.keys("ctrl-shift-n");
        assert!(!ui.shows("Heading", "a.txt"), "{:#?}", ui.nodes());
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_dialog_of_a_file_goes_with_its_page(pool: PgPool) {
    with_owner(pool, |ui| {
        let issue = open_task(ui);
        add(ui, AttachTo::Issue(issue), "brief.txt", b"words");
        on(ui, |this, window, cx| {
            let item = this.task_files(issue)[0].clone();
            this.ask_name(&On::File(item), window, cx);
        });
        assert!(ui.shows("Dialog", "Rename"), "{:#?}", ui.nodes());
        on(ui, Workspace::close_panel);
        assert!(!ui.shows("Dialog", "Rename"), "{:#?}", ui.nodes());
    })
    .await;
}

/// Leaving the workspace stops what is being sent, so it is asked about first.
#[sqlx::test(migrations = "../../migrations")]
async fn a_file_on_the_way_is_told_of_before_one_leaves(pool: PgPool) {
    with_owner(pool, |ui| {
        let issue = open_task(ui);
        assert_eq!(on(ui, |this, _, _| this.files_on_the_way()), None);
        let bytes = FileSource::Memory(vec![7; 9 * 1024 * 1024].into());
        let told = on(ui, |this, _, cx| {
            this.send_files(
                AttachTo::Issue(issue),
                vec![("Long.bin".to_owned(), bytes)],
                cx,
            );
            this.files_on_the_way()
        });
        let told = told.unwrap();
        assert!(told.starts_with("1 file is still being sent."), "{told}");
        ui.until("it is there", |ui| {
            on(ui, |this, _, _| this.files_on_the_way().is_none())
        });
    })
    .await;
}

/// A picture of `count` frames of 40 by 30 points, each of one colour.
fn moving(format: image::ImageFormat, count: u8) -> Vec<u8> {
    use image::{Delay, Frame, Rgba, RgbaImage, codecs::gif::GifEncoder};
    let frame = |n: u8| RgbaImage::from_pixel(40, 30, Rgba([200, n, 10, 255]));
    let mut bytes = Vec::new();
    if format == image::ImageFormat::Gif {
        let mut encoder = GifEncoder::new(&mut bytes);
        for n in 0..count {
            let delay = Delay::from_numer_denom_ms(100, 1);
            encoder
                .encode_frame(Frame::from_parts(frame(n), 0, 0, delay))
                .unwrap();
        }
    } else {
        let mut written = std::io::Cursor::new(&mut bytes);
        frame(0).write_to(&mut written, format).unwrap();
    }
    bytes
}

/// A WebP that moves, of two times the picture in the WebP `one` of 40 by 30 points.
fn twice(one: &[u8]) -> Vec<u8> {
    let part = |name: &[u8], body: &[u8]| {
        let size = u32::try_from(body.len()).unwrap().to_le_bytes();
        let mut part = [name, &size, body].concat();
        part.resize(part.len().next_multiple_of(2), 0);
        part
    };
    let sides = [39, 0, 0, 29, 0, 0];
    // After "RIFF", the size and "WEBP" comes the picture's own part.
    let frame = [&[0; 6], &sides[..], &[100, 0, 0, 0], &one[12..]].concat();
    let parts = [
        b"WEBP".to_vec(),
        part(b"VP8X", &[&[0x02, 0, 0, 0], &sides[..]].concat()),
        part(b"ANIM", &[0; 6]),
        part(b"ANMF", &frame),
        part(b"ANMF", &frame),
    ];
    part(b"RIFF", &parts.concat())
}

#[test]
fn a_moving_picture_is_drawn_as_its_first_frame() {
    use image::ImageFormat::{Gif, WebP};
    let shown = still("image/gif", moving(Gif, 50)).unwrap();
    assert_eq!(shown.format, ImageFormat::Png);
    let first = image::load_from_memory(&shown.bytes).unwrap().into_rgba8();
    assert_eq!(first.dimensions(), (40, 30));
    assert_eq!(first.get_pixel(5, 5).0[0], 200);

    // One that stands still stays as it is, and one that moves does not.
    let still_one = moving(WebP, 1);
    assert_eq!(
        still("image/webp", still_one.clone()).unwrap().format,
        ImageFormat::Webp
    );
    let shown = still("image/webp", twice(&still_one)).unwrap();
    assert_eq!(shown.format, ImageFormat::Png);
    let photo = still("image/png", moving(image::ImageFormat::Png, 1)).unwrap();
    assert_eq!(photo.format, ImageFormat::Png);
    assert!(still("image/svg+xml", b"<svg/>".to_vec()).is_none());
}

#[test]
fn a_moving_picture_with_a_canvas_beyond_reason_is_not_unpacked() {
    let mut bytes = moving(image::ImageFormat::Gif, 1);
    // The canvas of a GIF stands after its six letters, two bytes a side.
    bytes[6..10].copy_from_slice(&[0xff; 4]);
    assert!(still("image/gif", bytes).is_none());
}
