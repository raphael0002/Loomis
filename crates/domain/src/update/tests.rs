use super::*;

fn v(text: &str) -> Version {
    text.parse().unwrap()
}

#[test]
fn versions_are_read_and_said_exactly() {
    for text in ["0.2.0", "0.10.3", "12.0.65535"] {
        assert_eq!(v(text).to_string(), text);
    }
    for text in [
        "",
        "1",
        "1.2",
        "1.2.3.4",
        "v1.2.3",
        "1.2.x",
        "1..3",
        " 1.2.3",
        "1.2.3\n",
        "+1.2.3",
        "1.02.3",
        "1.2.65536",
        "1.2.3-beta",
        "-1.2.3",
    ] {
        assert!(text.parse::<Version>().is_err(), "{text:?}");
    }
}

#[test]
fn numbers_not_letters_decide_which_is_newer() {
    assert!(v("0.10.0") > v("0.9.9"));
    assert!(v("1.0.0") > v("0.99.99"));
    assert!(v("0.6.1") > v("0.6.0"));
}

#[test]
fn only_a_newer_version_is_taken() {
    let on = |offered| update_step(v("0.6.0"), v(offered), None, None);
    assert_eq!(on("0.6.1"), UpdateStep::Take);
    assert_eq!(on("0.6.0"), UpdateStep::Stay);
    assert_eq!(on("0.5.9"), UpdateStep::Stay);
}

#[test]
fn a_server_that_is_too_old_goes_first() {
    let on = |needs, server| {
        let server = Option::map(server, v);
        update_step(v("0.6.0"), v("0.7.0"), Some(v(needs)), server)
    };
    assert_eq!(on("0.6.0", Some("0.6.0")), UpdateStep::Take);
    assert_eq!(on("0.6.0", Some("0.7.0")), UpdateStep::Take);
    assert_eq!(
        on("0.6.0", Some("0.5.9")),
        UpdateStep::ServerFirst(v("0.6.0"))
    );
    // A server from before servers told their version counts as the oldest of them.
    assert_eq!(on("0.2.0", None), UpdateStep::Take);
    assert_eq!(on("0.2.1", None), UpdateStep::ServerFirst(v("0.2.1")));
    // Nothing newer: the server does not matter.
    let old = update_step(v("0.6.0"), v("0.6.0"), Some(v("9.0.0")), None);
    assert_eq!(old, UpdateStep::Stay);
}

#[test]
fn a_server_is_asked_only_when_its_answer_can_matter() {
    for (needs, matters) in [("0.1.0", false), ("0.2.0", false), ("0.2.1", true)] {
        assert_eq!(server_matters(v(needs)), matters, "{needs}");
        let step = update_step(v("0.1.0"), v("9.0.0"), Some(v(needs)), None);
        assert_eq!(step != UpdateStep::Take, matters, "{needs}");
    }
}

#[test]
fn a_version_put_off_is_asked_about_again_the_next_day() {
    let day = Duration::from_hours(24);
    let soon = day.checked_sub(Duration::from_secs(1)).unwrap();
    assert!(asks_about_update(v("0.6.0"), None));
    assert!(!asks_about_update(
        v("0.6.0"),
        Some((v("0.6.0"), Duration::ZERO))
    ));
    assert!(!asks_about_update(v("0.6.0"), Some((v("0.6.0"), soon))));
    assert!(asks_about_update(v("0.6.0"), Some((v("0.6.0"), day))));
    // Another one is news.
    assert!(asks_about_update(
        v("0.6.1"),
        Some((v("0.6.0"), Duration::ZERO))
    ));
}
