use super::*;
use crate::Shout;

const NOW: i64 = 1_800_000_000_000;
const LATER: i64 = NOW + 60_000;
const SEEN: i64 = NOW - 7_200_000;

fn chose(choice: Choice) -> ChosenStatus {
    ChosenStatus {
        choice,
        until_ms: (choice == Choice::DoNotDisturb).then_some(LATER),
        ..ChosenStatus::default()
    }
}

fn at(at: Online, in_call: bool) -> Whereabouts {
    Whereabouts {
        at,
        in_call,
        last_seen_ms: (at == Online::Offline).then_some(SEEN),
    }
}

fn everywhere() -> Vec<Whereabouts> {
    [Online::Offline, Online::Away, Online::Active]
        .into_iter()
        .flat_map(|online| [at(online, false), at(online, true)])
        .collect()
}

/// Section 6, "What people see".
#[test]
fn automatic_is_what_the_devices_say() {
    let seen = |online, call| {
        chose(Choice::Automatic)
            .shown(at(online, call), NOW)
            .presence
    };
    assert_eq!(seen(Online::Active, false), Presence::Online);
    assert_eq!(seen(Online::Away, false), Presence::Away);
    assert_eq!(seen(Online::Active, true), Presence::InCall);
    assert_eq!(seen(Online::Offline, false), Presence::Offline);
    let gone = chose(Choice::Automatic).shown(at(Online::Offline, false), NOW);
    assert_eq!(gone.last_seen_ms, Some(SEEN));
}

/// "Which one wins": each beats all that follow it.
#[test]
fn appear_offline_then_do_not_disturb_then_away_then_a_call() {
    let seen = |choice, whereabouts| chose(choice).shown(whereabouts, NOW).presence;
    for whereabouts in everywhere() {
        assert_eq!(seen(Choice::AppearOffline, whereabouts), Presence::Offline);
        assert_eq!(
            seen(Choice::DoNotDisturb, whereabouts),
            Presence::DoNotDisturb
        );
    }
    for call in [false, true] {
        for online in [Online::Away, Online::Active] {
            assert_eq!(seen(Choice::Away, at(online, call)), Presence::Away);
        }
    }
    // Not touching the mouse while talking is not being away.
    assert_eq!(
        seen(Choice::Automatic, at(Online::Away, true)),
        Presence::InCall
    );
}

/// Away by hand makes nobody present whose devices are all off.
#[test]
fn away_by_hand_is_offline_once_no_device_is_left() {
    let shown = chose(Choice::Away).shown(at(Online::Offline, false), NOW);
    assert_eq!(shown.presence, Presence::Offline);
    assert_eq!(shown.last_seen_ms, Some(SEEN));
}

#[test]
fn appearing_offline_is_told_exactly_as_being_offline() {
    for text in ["", "Off today"] {
        for hides_last_seen in [false, true] {
            let with = |choice| ChosenStatus {
                text: text.into(),
                hides_last_seen,
                ..chose(choice)
            };
            let gone = with(Choice::Automatic).shown(at(Online::Offline, false), NOW);
            for whereabouts in everywhere() {
                let whereabouts = Whereabouts {
                    last_seen_ms: Some(SEEN),
                    ..whereabouts
                };
                assert_eq!(with(Choice::AppearOffline).shown(whereabouts, NOW), gone);
            }
        }
    }
}

#[test]
fn others_read_until_when_not_to_disturb() {
    let shown = chose(Choice::DoNotDisturb).shown(at(Online::Active, false), NOW);
    assert_eq!(shown.until_ms, Some(LATER));
    let away = ChosenStatus {
        until_ms: Some(LATER),
        ..chose(Choice::Away)
    };
    assert_eq!(away.shown(at(Online::Active, false), NOW).until_ms, None);
}

#[test]
fn last_seen_is_told_only_of_who_is_offline_and_does_not_hide_it() {
    let seen = |chosen: &ChosenStatus, at| {
        let whereabouts = Whereabouts {
            at,
            in_call: false,
            last_seen_ms: Some(SEEN),
        };
        chosen.shown(whereabouts, NOW).last_seen_ms
    };
    let open = chose(Choice::Automatic);
    assert_eq!(seen(&open, Online::Offline), Some(SEEN));
    assert_eq!(seen(&open, Online::Away), None);
    assert_eq!(seen(&open, Online::Active), None);
    assert_eq!(seen(&chose(Choice::DoNotDisturb), Online::Offline), None);
    let hides = ChosenStatus {
        hides_last_seen: true,
        ..open
    };
    assert_eq!(seen(&hides, Online::Offline), None);
}

#[test]
fn each_part_ends_on_its_own() {
    let chosen = ChosenStatus {
        text: "Lunch".into(),
        text_until_ms: Some(LATER + 1),
        hides_last_seen: true,
        ..chose(Choice::DoNotDisturb)
    };
    assert_eq!(chosen.next_end(), Some(LATER));
    assert_eq!(chosen.clone().at(LATER - 1), chosen);
    let then = chosen.clone().at(LATER);
    assert_eq!((then.choice, then.until_ms), (Choice::Automatic, None));
    assert_eq!(then.text, "Lunch");
    assert_eq!(then.next_end(), Some(LATER + 1));
    let after = chosen.clone().at(LATER + 1);
    let left = ChosenStatus {
        hides_last_seen: true,
        ..ChosenStatus::default()
    };
    assert_eq!(after, left);
    // Read without being cleaned up first, it is over all the same.
    let shown = chosen.shown(at(Online::Active, false), LATER + 1);
    assert_eq!(shown, Presence::Online.into());
    assert!(chosen.quiet(LATER - 1) && !chosen.quiet(LATER));
}

#[test]
fn only_do_not_disturb_is_quiet() {
    for choice in [Choice::Automatic, Choice::Away, Choice::AppearOffline] {
        assert!(!chose(choice).quiet(NOW), "{choice:?}");
    }
    assert!(chose(Choice::DoNotDisturb).quiet(NOW));
    assert!(chose(Choice::AppearOffline).hidden(NOW));
    assert!(!chose(Choice::DoNotDisturb).hidden(NOW));
}

#[test]
fn a_phone_rings_unless_its_person_is_at_a_device_or_must_not_be_disturbed() {
    let rings = |choice, at| chose(choice).rings_phone(at, NOW);
    for at in [Online::Offline, Online::Away, Online::Active] {
        assert!(!rings(Choice::DoNotDisturb, at));
        assert!(rings(Choice::Away, at), "they said they are not there");
        let idle = at != Online::Active;
        assert_eq!(rings(Choice::Automatic, at), idle);
        assert_eq!(rings(Choice::AppearOffline, at), idle);
    }
}

#[test]
fn here_reaches_who_is_present() {
    let here = Presence::ALL.map(|presence| Shout::Here.reaches(presence));
    assert_eq!(here, [true, false, true, true, false]);
    let all = Presence::ALL.map(|presence| Shout::Everyone.reaches(presence));
    assert_eq!(all, [true; 5]);
}

#[test]
fn an_older_app_is_told_the_nearest_it_knows() {
    use Online::{Active, Away, Offline};
    let plain = Presence::ALL.map(Presence::plain);
    assert_eq!(plain, [Active, Away, Active, Active, Offline]);
    for online in [Active, Away, Offline] {
        assert_eq!(Presence::from(online).plain(), online);
    }
}

#[test]
fn a_status_is_checked_before_it_is_kept() {
    let ok = |chosen: ChosenStatus| chosen.checked(NOW);
    let text = |text: &str| ChosenStatus {
        text: text.into(),
        ..ChosenStatus::default()
    };
    assert_eq!(ok(text("  Lunch ")).unwrap().text, "Lunch");
    assert!(ok(text(&"ü".repeat(STATUS_TEXT_MAX))).is_ok());
    let long = ok(text(&"ü".repeat(STATUS_TEXT_MAX + 1)));
    assert_eq!(long, Err(DomainError::NoteTooLong));
    assert_eq!(ok(text("two\nlines")), Err(DomainError::InvalidName));

    let until = |choice, until_ms| ChosenStatus {
        choice,
        until_ms,
        ..ChosenStatus::default()
    };
    let end = Err(DomainError::InvalidDate);
    assert_eq!(ok(until(Choice::DoNotDisturb, None)), end);
    let far = Some(NOW + STATUS_MAX_MS + 1);
    assert_eq!(ok(until(Choice::DoNotDisturb, far)), end);
    let far = ChosenStatus {
        text_until_ms: far,
        ..text("Travelling")
    };
    assert_eq!(ok(far), end);
    // Chosen without a connection, and over by the time it got here.
    let over = ok(until(Choice::DoNotDisturb, Some(NOW)));
    assert_eq!(over, Ok(ChosenStatus::default()));
    // Nothing is left of an end that has nothing to end.
    let idle = ok(until(Choice::Automatic, Some(LATER)));
    assert_eq!(idle, Ok(ChosenStatus::default()));
    let silent = ChosenStatus {
        text_until_ms: Some(LATER),
        ..text(" ")
    };
    assert_eq!(ok(silent), Ok(ChosenStatus::default()));
}

#[test]
fn the_quick_texts_can_be_kept() {
    for (quick, _) in QUICK_STATUS {
        let chosen = ChosenStatus {
            text: quick.into(),
            ..ChosenStatus::default()
        };
        assert_eq!(chosen.clone().checked(NOW), Ok(chosen));
    }
}

/// Someone who is gone changes nothing: others keep what they saw as this person hid.
#[test]
fn who_appears_offline_changes_nothing_for_others() {
    let before = ChosenStatus {
        text: "Lunch".into(),
        text_until_ms: Some(LATER),
        ..ChosenStatus::default()
    };
    let hidden = ChosenStatus {
        text: "Writing in secret".into(),
        hides_last_seen: true,
        ..chose(Choice::AppearOffline)
    };
    let outward = hidden.outward(before.clone(), NOW);
    assert!(outward.hidden(NOW));
    assert_eq!(
        (outward.text.as_str(), outward.text_until_ms),
        ("Lunch", Some(LATER))
    );
    assert!(!outward.hides_last_seen);
    let back = ChosenStatus {
        choice: Choice::Automatic,
        ..hidden
    };
    assert_eq!(back.outward(outward, NOW), back);
}

#[test]
fn not_to_be_disturbed_and_gone_is_not_here() {
    let there = |at, in_call| Whereabouts {
        at,
        in_call,
        last_seen_ms: None,
    };
    let quiet = chose(Choice::DoNotDisturb);
    assert!(quiet.is_here(there(Online::Active, false), NOW));
    assert!(quiet.is_here(there(Online::Offline, true), NOW));
    assert!(!quiet.is_here(there(Online::Offline, false), NOW));
    assert!(!chose(Choice::AppearOffline).is_here(there(Online::Active, true), NOW));
}
