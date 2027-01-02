use domain::{IssueId, ProjectId, UserId, ViewId};
use uuid::Uuid;

use super::{CallPrefs, Pin, PinTarget, Prefs, SoundDevice, TimerCarry};

struct TempFile(std::path::PathBuf);

impl TempFile {
    fn new() -> Self {
        Self(std::env::temp_dir().join(format!("loomis-prefs-{}.sqlite", Uuid::now_v7())))
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        for suffix in ["", "-wal", "-shm"] {
            let mut file = self.0.as_os_str().to_owned();
            file.push(suffix);
            std::fs::remove_file(file).ok();
        }
    }
}

const WEB: ProjectId = ProjectId::from_uuid(Uuid::from_u128(1));
const APP: ProjectId = ProjectId::from_uuid(Uuid::from_u128(2));

fn issue(n: u128) -> IssueId {
    IssueId::from_uuid(Uuid::from_u128(100 + n))
}

fn view(n: u128) -> ViewId {
    ViewId::from_uuid(Uuid::from_u128(200 + n))
}

fn targets(prefs: &Prefs, project: ProjectId) -> Vec<PinTarget> {
    prefs.pins(project).map(|pin| pin.target).collect()
}

#[test]
fn settings_and_pins_survive_a_restart() {
    let file = TempFile::new();
    {
        let mut prefs = Prefs::open(&file.0).unwrap();
        assert_eq!(prefs.width(), None);
        assert!(!prefs.hidden());
        assert!(!prefs.auto_timer(), "the auto timer starts off");
        prefs.set_auto_timer(true).unwrap();
        assert!(prefs.stays(), "a closed Loomis goes on at first");
        prefs.set_stays(false).unwrap();
        assert!(prefs.tell_stays().unwrap(), "said once");
        assert_eq!((prefs.dark(), prefs.reduce_motion()), (None, None));
        prefs.set_dark(Some(false)).unwrap();
        prefs.set_reduce_motion(true).unwrap();
        prefs.set_width(260.0).unwrap();
        prefs.set_hidden(true).unwrap();
        prefs
            .toggle_pin(WEB, PinTarget::Issue(issue(1)), 10)
            .unwrap();
    }
    let mut prefs = Prefs::open(&file.0).unwrap();
    assert_eq!(
        (prefs.dark(), prefs.reduce_motion()),
        (Some(false), Some(true))
    );
    prefs.set_dark(None).unwrap();
    let mut prefs = Prefs::open(&file.0).unwrap();
    assert!(!prefs.stays());
    assert!(!prefs.tell_stays().unwrap());
    assert_eq!(prefs.dark(), None, "back to the computer's theme");
    assert_eq!(prefs.width(), Some(260.0));
    assert!(prefs.hidden());
    assert!(prefs.auto_timer());
    assert_eq!(targets(&prefs, WEB), [PinTarget::Issue(issue(1))]);
}

#[test]
fn a_paused_timer_survives_a_restart_and_clears() {
    let file = TempFile::new();
    let paused = TimerCarry {
        issue: issue(1),
        seconds: 2_530,
        paused: true,
    };
    {
        let mut prefs = Prefs::open(&file.0).unwrap();
        assert_eq!(prefs.timer_carry(), None);
        prefs.set_timer_carry(Some(paused)).unwrap();
    }
    let mut prefs = Prefs::open(&file.0).unwrap();
    assert_eq!(prefs.timer_carry(), Some(paused));
    let resumed = TimerCarry {
        paused: false,
        ..paused
    };
    prefs.set_timer_carry(Some(resumed)).unwrap();
    assert_eq!(prefs.timer_carry(), Some(resumed));
    prefs.set_timer_carry(None).unwrap();
    assert_eq!(Prefs::open(&file.0).unwrap().timer_carry(), None);
}

#[test]
fn a_second_toggle_unpins_and_pins_stay_in_their_project() {
    let file = TempFile::new();
    let mut prefs = Prefs::open(&file.0).unwrap();
    assert!(
        prefs
            .toggle_pin(WEB, PinTarget::Issue(issue(1)), 1)
            .unwrap()
    );
    assert!(prefs.toggle_pin(WEB, PinTarget::View(view(1)), 2).unwrap());
    assert!(
        prefs
            .toggle_pin(APP, PinTarget::Issue(issue(2)), 3)
            .unwrap()
    );
    assert_eq!(
        targets(&prefs, WEB),
        [PinTarget::Issue(issue(1)), PinTarget::View(view(1))]
    );
    assert!(
        !prefs
            .toggle_pin(WEB, PinTarget::Issue(issue(1)), 4)
            .unwrap()
    );
    assert_eq!(targets(&prefs, WEB), [PinTarget::View(view(1))]);
    assert_eq!(targets(&prefs, APP), [PinTarget::Issue(issue(2))]);
    assert!(prefs.pinned(PinTarget::View(view(1))));
    assert!(!prefs.pinned(PinTarget::Issue(issue(1))));
}

#[test]
fn a_pin_reads_back_as_it_was_written() {
    let pin = Pin {
        project: WEB,
        target: PinTarget::View(view(7)),
    };
    let file = TempFile::new();
    let mut prefs = Prefs::open(&file.0).unwrap();
    prefs.toggle_pin(pin.project, pin.target, 1).unwrap();
    drop(prefs);
    let prefs = Prefs::open(&file.0).unwrap();
    assert_eq!(prefs.pins(WEB).collect::<Vec<_>>(), [&pin]);
}

#[test]
fn a_deleted_issue_leaves_no_pin_even_after_a_restart() {
    let file = TempFile::new();
    {
        let mut prefs = Prefs::open(&file.0).unwrap();
        prefs
            .toggle_pin(WEB, PinTarget::Issue(issue(1)), 10)
            .unwrap();
        prefs.toggle_pin(WEB, PinTarget::View(view(1)), 11).unwrap();
        prefs.forget(issue(1)).unwrap();
        assert_eq!(targets(&prefs, WEB), [PinTarget::View(view(1))]);
    }
    let prefs = Prefs::open(&file.0).unwrap();
    assert_eq!(targets(&prefs, WEB), [PinTarget::View(view(1))]);
}

#[test]
fn prefs_from_a_build_with_recent_drop_it_and_keep_their_pins() {
    let file = TempFile::new();
    drop(Prefs::open(&file.0).unwrap());
    let conn = rusqlite::Connection::open(&file.0).unwrap();
    conn.execute_batch(
        "CREATE TABLE recent (issue BLOB PRIMARY KEY, at INTEGER NOT NULL,
             rank INTEGER NOT NULL) WITHOUT ROWID;
         INSERT INTO pins VALUES ('issue', zeroblob(16), zeroblob(16), '', 10);",
    )
    .unwrap();
    drop(conn);
    let prefs = Prefs::open(&file.0).unwrap();
    assert_eq!(prefs.pins(ProjectId::from_uuid(Uuid::nil())).count(), 1);
    drop(prefs);
    let conn = rusqlite::Connection::open(&file.0).unwrap();
    let left: bool = conn
        .query_row(
            "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE name = 'recent')",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert!(!left, "the old Recent table is gone");
}

#[test]
fn the_zoom_survives_a_restart_and_a_bad_one_reads_as_one() {
    let file = TempFile::new();
    let mut prefs = Prefs::open(&file.0).unwrap();
    assert!((prefs.zoom() - 1.0).abs() < f64::EPSILON);
    prefs.set_zoom(1.25).unwrap();
    drop(prefs);
    assert!((Prefs::open(&file.0).unwrap().zoom() - 1.25).abs() < f64::EPSILON);
    let mut prefs = Prefs::open(&file.0).unwrap();
    prefs.set_zoom(9.0).unwrap();
    drop(prefs);
    assert!((Prefs::open(&file.0).unwrap().zoom() - 1.0).abs() < f64::EPSILON);
}

#[test]
fn pins_filed_into_folders_by_an_older_build_list_in_pinning_order() {
    let file = TempFile::new();
    drop(Prefs::open(&file.0).unwrap());
    let conn = rusqlite::Connection::open(&file.0).unwrap();
    let web = WEB.as_uuid().into_bytes();
    for (n, folder, at) in [(1_u128, "Zeta", 1_i64), (2, "", 3), (3, "Alpha", 2)] {
        conn.execute(
            "INSERT INTO pins (kind, target, project, folder, at) VALUES ('issue', ?1, ?2, ?3, ?4)",
            rusqlite::params![issue(n).as_uuid().into_bytes(), web, folder, at],
        )
        .unwrap();
    }
    drop(conn);
    let prefs = Prefs::open(&file.0).unwrap();
    assert_eq!(
        targets(&prefs, WEB),
        [
            PinTarget::Issue(issue(1)),
            PinTarget::Issue(issue(3)),
            PinTarget::Issue(issue(2))
        ]
    );
}

fn device(id: &str) -> SoundDevice {
    SoundDevice {
        id: id.to_owned(),
        name: format!("{id}, Realtek"),
    }
}

#[test]
fn the_sound_devices_survive_a_restart_until_the_computer_chooses_again() {
    let file = TempFile::new();
    {
        let mut prefs = Prefs::open(&file.0).unwrap();
        assert_eq!((prefs.microphone(), prefs.speaker()), (None, None));
        prefs.set_microphone(Some(device("desk"))).unwrap();
        prefs.set_speaker(Some(device("head"))).unwrap();
        prefs.set_speaker(None).unwrap();
    }
    let prefs = Prefs::open(&file.0).unwrap();
    assert_eq!(prefs.microphone(), Some(&device("desk")));
    assert_eq!(prefs.speaker(), None);
}

#[test]
fn another_workspace_takes_over_the_sound_devices() {
    let (one, two) = (TempFile::new(), TempFile::new());
    let mut from = Prefs::open(&one.0).unwrap();
    from.set_microphone(Some(device("desk"))).unwrap();
    let mut to = Prefs::open(&two.0).unwrap();
    to.set_speaker(Some(device("old"))).unwrap();
    to.follow(&from).unwrap();
    assert_eq!(to.microphone(), Some(&device("desk")));
    assert_eq!(to.speaker(), None);
}

#[test]
fn how_calls_sound_survives_a_restart_and_goes_along_to_another_workspace() {
    let (one, two) = (TempFile::new(), TempFile::new());
    let ravi = UserId::from_uuid(Uuid::from_u128(7));
    {
        let mut prefs = Prefs::open(&one.0).unwrap();
        assert_eq!(prefs.calls(), &CallPrefs::default());
        prefs
            .change_calls(|calls| {
                calls.push_to_talk = true;
                calls.silent.insert("mute".into());
                calls.set_percent(ravi, 130);
            })
            .unwrap();
    }
    let from = Prefs::open(&one.0).unwrap();
    assert!(from.calls().push_to_talk);
    assert_eq!(from.calls().percent(ravi), 130);
    let mut to = Prefs::open(&two.0).unwrap();
    to.follow(&from).unwrap();
    assert_eq!(to.calls(), from.calls());
}

#[test]
fn a_person_is_made_louder_softer_and_silent_on_top_of_the_whole_call() {
    let mut calls = CallPrefs::default();
    let ravi = UserId::from_uuid(Uuid::from_u128(7));
    assert_eq!(calls.played(ravi), 100);
    calls.set_percent(ravi, 150);
    calls.volume = 50;
    assert_eq!(calls.played(ravi), 75);
    calls.volume = 200;
    assert_eq!(calls.played(ravi), 200, "never louder than the loudest");
    calls.set_muted(ravi, true);
    assert_eq!((calls.played(ravi), calls.percent(ravi)), (0, 150));
    calls.set_muted(ravi, false);
    assert_eq!(calls.percent(ravi), 150, "as before");
    calls.set_percent(ravi, 900);
    assert_eq!(calls.percent(ravi), 200);
    calls.set_percent(ravi, 100);
    calls.volume = 100;
    assert_eq!(calls, CallPrefs::default(), "nothing of them is kept");
}

#[test]
fn call_settings_that_cannot_be_read_are_the_usual_ones() {
    let file = TempFile::new();
    drop(Prefs::open(&file.0).unwrap());
    let conn = rusqlite::Connection::open(&file.0).unwrap();
    conn.execute(
        "INSERT INTO settings (key, value) VALUES ('calls', x'00ff')",
        [],
    )
    .unwrap();
    drop(conn);
    assert_eq!(Prefs::open(&file.0).unwrap().calls(), &CallPrefs::default());
}

#[test]
fn how_documents_are_shown_is_kept_for_each_project() {
    let file = TempFile::new();
    let [web, app] = [1, 2].map(|n| ProjectId::from_uuid(Uuid::from_u128(n)));
    let mut prefs = Prefs::open(&file.0).unwrap();
    assert_eq!(prefs.docs_look(web), None);
    prefs.set_docs_look(web, 13).unwrap();
    drop(prefs);
    let prefs = Prefs::open(&file.0).unwrap();
    assert_eq!(
        (prefs.docs_look(web), prefs.docs_look(app)),
        (Some(13), None)
    );
}
