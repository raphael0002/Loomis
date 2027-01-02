use super::*;

fn page(left: Option<Left>) -> To {
    match left {
        Some(Left::Page(link)) => link.to,
        other => panic!("not a page: {other:?}"),
    }
}

const SPACE: &str = "01a2b44d-7e18-7220-892f-26b89d968d1a";

fn to(what: &str) -> Option<To> {
    parse(&format!("loomis://open/{SPACE}/{what}")).map(|link| link.to)
}

#[test]
fn a_link_names_a_page_or_a_task_and_nothing_else() {
    assert_eq!(to("inbox"), Some(To::Inbox));
    assert_eq!(to("chat"), Some(To::Chat));
    assert_eq!(to("timesheet"), Some(To::Timesheet));
    assert_eq!(to("approvals"), Some(To::Approvals));
    assert_eq!(to("WEB-12"), Some(To::Task("WEB-12".into())));
    let id = "01a2b44d-7e18-7220-892f-26b89d968d1b".parse().unwrap();
    let link = file(SPACE.parse().unwrap(), id);
    assert_eq!(parse(&link).map(|link| link.to), Some(To::File(id)));
    let id = domain::FolderId::from_uuid(uuid::Uuid::now_v7());
    let link = folder(SPACE.parse().unwrap(), id);
    assert_eq!(parse(&link).map(|link| link.to), Some(To::Folder(id)));
    assert!(link.len() < 256);
    let id = "01a2b44d-7e18-7220-892f-26b89d968d1b".parse().unwrap();
    let link = channel(SPACE.parse().unwrap(), id);
    assert_eq!(parse(&link).map(|link| link.to), Some(To::Channel(id)));
    assert_eq!(to("channel-12"), None);
    for wrong in [
        "",
        "web-12",
        "WEB-",
        "WEB-x",
        "-1",
        "WEB-12 --server",
        "file-",
        "file-12",
        "file-../x",
        "../x",
        "settings",
    ] {
        assert_eq!(to(wrong), None, "{wrong:?}");
    }
    for wrong in [
        "https://open/x/chat",
        "loomis://open/not-an-id/chat",
        "loomis://message/01a2b44d-7e18-7220-892f-26b89d968d1a",
        "",
    ] {
        assert_eq!(parse(wrong), None, "{wrong:?}");
    }
}

#[test]
fn a_link_left_for_the_open_window_is_taken_once() {
    let dir = std::env::temp_dir().join(format!("loomis-link-{}", uuid::Uuid::now_v7()));
    fs::create_dir_all(&dir).unwrap();
    assert_eq!(take(&dir), None);
    leave(&dir, &format!("loomis://open/{SPACE}/chat")).unwrap();
    assert_eq!(page(take(&dir)), To::Chat);
    assert_eq!(take(&dir), None);
    for front in ["loomis://open", "loomis://open/"] {
        leave(&dir, front).unwrap();
        assert_eq!(take(&dir), Some(Left::Front), "{front}");
        assert_eq!(take(&dir), None);
    }
    for more in ["loomis://open?x=1", "loomis://open//", "loomis://opens"] {
        leave(&dir, more).unwrap();
        assert_eq!(take(&dir), None, "{more}");
    }
    leave(&dir, &"x".repeat(5000)).unwrap();
    assert_eq!(take(&dir), None);
    assert!(!place(&dir).exists(), "junk goes too");
    leave(&dir, &format!("loomis://open/{SPACE}/chat")).unwrap();
    let hour_ago = std::time::SystemTime::now() - Duration::from_secs(3600);
    let file = fs::File::options().write(true).open(place(&dir)).unwrap();
    file.set_modified(hour_ago).unwrap();
    drop(file);
    assert_eq!(take(&dir), None, "left for a window that closed");
    fs::remove_dir_all(&dir).unwrap();
}
