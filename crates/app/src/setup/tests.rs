use std::{fs, path::Path, time::Duration};

use super::{
    Setup, Stage,
    work::{Choice, Facts, Kind, Step, Told, Trouble, same, size, watch, words},
};
use crate::tests::{Ui, app};

const FACTS: &str = "\u{feff}name=Loomis\r\nversion=0.6.0\r\nkind=new\r\nhad=\r\n\
    folder=C:\\Users\\ada\\AppData\\Local\\Programs\\Loomis\r\nneeds=150000000\r\n\
    setup=C:\\Users\\ada\\Downloads\\Loomis-Setup-0.6.0.exe\r\nstate=C:\\Temp\\is-1\\state.txt\r\n\
    watch=0\r\nusual=C:\\Users\\ada\\AppData\\Local\\Programs\\Loomis\r\nstart=0\r\nopen=--profile trial\r\ndisk=C|100000000|500000000000\r\n\
    disk=D|900000000000|1000000000000\r\ndisk=?|1|1\r\n";

fn facts() -> Facts {
    Facts::read(FACTS).unwrap()
}

fn folder(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("loomis-setup-{name}-{}", uuid::Uuid::now_v7()));
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn it_reads_what_the_installer_says() {
    let facts = facts();
    assert_eq!((facts.kind, facts.version.as_str()), (Kind::New, "0.6.0"));
    assert_eq!(facts.open, ["--profile", "trial"]);
    let letters: Vec<char> = facts.disks.iter().map(|disk| disk.letter).collect();
    assert_eq!(letters, ['C', 'D']);
    assert_eq!(Facts::read(""), None);
    assert_eq!(Facts::read(&FACTS.replace("kind=new", "kind=odd")), None);
    assert_eq!(Facts::read(&FACTS.replace("folder=C:", "folder=")), None);
}

#[test]
fn a_disk_has_a_folder_of_its_own_for_it() {
    let facts = facts();
    assert_eq!(facts.on('C'), facts.folder);
    assert_eq!(facts.on('D'), Path::new("D:\\Loomis"));
    // Back from another disk it does not go to the top of this one, where everybody may write.
    let moved = Facts {
        folder: "D:\\Loomis".into(),
        ..facts.clone()
    };
    assert_eq!(moved.on('C'), facts.usual);
    assert_eq!(facts.within(Path::new("D:\\")), Path::new("D:\\Loomis"));
    assert_eq!(
        facts.within(Path::new("D:\\Apps")),
        Path::new("D:\\Apps\\Loomis")
    );
    assert_eq!(
        facts.within(Path::new("D:\\apps\\loomis")),
        Path::new("D:\\apps\\loomis")
    );
    assert!(same(
        Path::new("d:\\APPS\\Loomis\\"),
        Path::new("D:\\Apps\\loomis")
    ));
}

#[test]
fn it_says_before_why_a_folder_will_not_do() {
    let mut facts = facts();
    let full = facts.against(&facts.folder.clone()).unwrap();
    assert_eq!(full, "C: has 95 MB free, and Loomis needs 143 MB.");
    for disk in &mut facts.disks {
        disk.free = disk.all;
    }
    let dir = folder("against");
    assert_eq!(facts.against(&dir.join("new").join("Loomis")), None);
    assert!(!dir.join("new").exists(), "it only looks");
    fs::write(dir.join("is-AB12.tmp"), "").unwrap();
    assert_eq!(
        facts.against(&dir),
        None,
        "what an interrupted install left"
    );
    fs::write(dir.join("holiday.jpg"), "").unwrap();
    assert!(facts.against(&dir).unwrap().contains("has files in it"));
    // Its own folder is never empty.
    facts.folder.clone_from(&dir);
    facts.kind = Kind::Same;
    assert_eq!(facts.against(&dir), None);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn sizes_read_as_windows_writes_them() {
    let all = [
        150_000_000,
        1_288_490_189,
        500_000_000_000,
        2_199_023_255_552,
    ];
    assert_eq!(all.map(size), ["143 MB", "1.2 GB", "465 GB", "2.0 TB"]);
}

#[test]
fn a_line_that_is_half_written_says_nothing() {
    assert_eq!(
        Told::read("copying 42\r\n"),
        Some(Told::Step(Step::Copying(42)))
    );
    assert_eq!(Told::read("closing"), Some(Told::Step(Step::Closing)));
    assert_eq!(Told::read("leaving"), Some(Told::Step(Step::Leaving)));
    assert_eq!(Told::read("open"), Some(Told::Trouble(Trouble::Open)));
    let full = Trouble::Other("There is no room.".into());
    assert_eq!(
        Told::read("trouble There is no room."),
        Some(Told::Trouble(full))
    );
    for odd in ["", "cop", "copying", "copying x", "copying 101"] {
        assert_eq!(Told::read(odd), None, "{odd}");
    }
}

#[test]
fn the_quiet_installer_hears_what_was_chosen() {
    let choice = Choice {
        folder: "D:\\My apps\\Loomis".into(),
        icon: true,
        close: false,
    };
    let said = words(&facts(), &choice);
    assert!(said.contains(&"/VERYSILENT".to_owned()));
    assert!(said.contains(&"/DIR=D:\\My apps\\Loomis".to_owned()));
    assert!(said.contains(&"/TASKS=desktop".to_owned()));
    assert!(!said.contains(&"/CLOSE".to_owned()));
    let choice = Choice {
        icon: false,
        close: true,
        ..choice
    };
    let said = words(&facts(), &choice);
    assert!(said.contains(&"/CLOSE".to_owned()) && !said.contains(&"/TASKS=desktop".to_owned()));
}

#[test]
fn an_update_is_followed_to_its_end_and_not_for_ever() {
    let dir = folder("watch");
    let state = dir.join("state.txt");
    assert_eq!(watch(&state, Duration::from_millis(200), &|_| {}), None);
    fs::write(&state, "done").unwrap();
    assert_eq!(
        watch(&state, Duration::from_secs(5), &|_| {}),
        Some(Told::Done)
    );
    fs::remove_dir_all(dir).unwrap();
}

fn window(facts: Facts) -> Ui<Setup> {
    let mut app = app();
    let root = app.add_window(|window, cx| Setup::new(facts, window, cx));
    Ui::wrap(app, root)
}

fn stage(ui: &mut Ui<Setup>) -> Stage {
    ui.root
        .read_with(&ui.app, |setup, _| setup.stage.clone())
        .unwrap()
}

#[test]
fn a_disk_and_a_folder_are_chosen() {
    let dir = folder("chosen");
    let mut facts = facts();
    for disk in &mut facts.disks {
        disk.free = disk.all;
    }
    let mut ui = window(facts);
    ui.until("the question", |ui| ui.shows("Heading", "Install Loomis"));
    assert!(
        ui.shows("RadioButton", "C:, 465 GB free"),
        "{:#?}",
        ui.nodes()
    );
    assert!(ui.shows("CheckBox", "Icon on the desktop"));
    let chosen = |ui: &mut Ui<Setup>| {
        ui.root
            .read_with(&ui.app, |setup, _| setup.folder.clone())
            .unwrap()
    };
    ui.click("setup-disk-D");
    assert_eq!(chosen(&mut ui), Path::new("D:\\Loomis"));
    ui.click("setup-disk-C");
    assert!(chosen(&mut ui).ends_with("Programs\\Loomis"));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_full_disk_says_so_and_nothing_starts() {
    let mut ui = window(facts());
    ui.until("the question", |ui| ui.shows("Alert", "C: has 95 MB free"));
    ui.click("setup-go");
    assert_eq!(stage(&mut ui), Stage::Ask);
}

#[test]
fn a_loomis_that_does_not_end_can_be_closed_from_here() {
    let mut ui = window(facts());
    ui.root
        .update(&mut ui.cx, |setup, _, cx| {
            setup.stage = Stage::Trouble(Trouble::Open);
            cx.notify();
        })
        .unwrap();
    ui.until("the offer", |ui| {
        ui.shows("Button", "Close Loomis and continue")
    });
    assert!(ui.shows("Button", "Try again"));
}

#[test]
fn a_newer_loomis_stays() {
    let mut facts = facts();
    facts.kind = Kind::Newer;
    facts.had = "0.7.0".into();
    let mut ui = window(facts);
    ui.until("the refusal", |ui| {
        ui.shows("Heading", "A newer Loomis is here")
    });
    assert!(ui.maybe_bounds("setup-go").is_none());
}

#[test]
fn a_move_that_leaves_nothing_says_so_and_takes_another_folder() {
    let mut facts = facts();
    (facts.kind, facts.folder) = (Kind::Older, folder("left"));
    let mut ui = window(facts);
    ui.root
        .update(&mut ui.cx, |setup, window, cx| {
            let why = Trouble::Other("There is no room.".into());
            setup.hear(Some(Told::Trouble(why)), window, cx);
        })
        .unwrap();
    let said = "There is no room. Loomis is not installed now; your work is safe.".to_owned();
    assert_eq!(stage(&mut ui), Stage::Trouble(Trouble::Other(said)));
    ui.until("the way out", |ui| {
        ui.shows("Button", "Choose another folder")
    });
    ui.click("setup-back");
    assert_eq!(stage(&mut ui), Stage::Ask);
}

#[test]
fn one_that_does_not_open_is_opened_again_and_not_installed_again() {
    let mut ui = window(facts());
    ui.root
        .update(&mut ui.cx, |setup, _, cx| {
            setup.folder = folder("empty");
            setup.stage = Stage::Trouble(Trouble::Shut("It did not open.".into()));
            cx.notify();
        })
        .unwrap();
    ui.until("the offer", |ui| ui.shows("Button", "Try again"));
    assert!(ui.maybe_bounds("setup-again").is_none());
    ui.click("setup-open");
    assert!(matches!(stage(&mut ui), Stage::Trouble(Trouble::Shut(_))));
}
