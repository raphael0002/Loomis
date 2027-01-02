use domain::{Presence, Shown};

use super::*;

const MINUTE_MS: i64 = 60_000;

fn shown(presence: Presence) -> Shown {
    Shown {
        presence,
        ..Shown::default()
    }
}

#[test]
fn each_status_has_words_of_its_own() {
    let words = [
        Presence::Online,
        Presence::Away,
        Presence::InCall,
        Presence::DoNotDisturb,
        Presence::Offline,
    ]
    .map(|presence| words(&shown(presence)));
    assert_eq!(
        words,
        ["Online", "Away", "In a call", "Do not disturb", "Offline"]
    );
}

#[test]
fn the_words_say_until_when_and_since_when() {
    let day = today();
    let end = ms_at(day, 15 * 60).unwrap();
    let quiet = Shown {
        until_ms: Some(end),
        ..shown(Presence::DoNotDisturb)
    };
    assert_eq!(words(&quiet), "Do not disturb until 3:00 pm");
    let morning = Shown {
        until_ms: ms_at(day.plus(1), 8 * 60),
        ..quiet
    };
    assert_eq!(words(&morning), "Do not disturb until tomorrow, 8:00 am");
    let gone = Shown {
        last_seen_ms: Some(client::now_ms() - 121 * MINUTE_MS),
        ..shown(Presence::Offline)
    };
    assert_eq!(words(&gone), "Last seen 2h ago");
}

#[test]
fn a_text_stands_behind_the_status() {
    let writes = Shown {
        text: "In a meeting".into(),
        ..shown(Presence::Away)
    };
    assert_eq!(line(&writes), "Away · In a meeting");
    assert_eq!(line(&shown(Presence::Away)), "Away");
}

#[test]
fn do_not_disturb_ends_when_its_name_says() {
    let now = ms_at(today(), 14 * 60).unwrap();
    assert_eq!(Quiet::HalfHour.end(now) - now, 30 * MINUTE_MS);
    assert_eq!(Quiet::Hour.end(now) - now, 60 * MINUTE_MS);
    assert_eq!(Quiet::TwoHours.end(now) - now, 120 * MINUTE_MS);
    assert_eq!(
        Some(Quiet::Tomorrow.end(now)),
        ms_at(today().plus(1), 8 * 60)
    );
}

#[test]
fn a_time_already_past_is_tomorrows() {
    let now = ms_at(today(), 14 * 60).unwrap();
    assert_eq!(next_time(15 * 60, now), ms_at(today(), 15 * 60));
    assert_eq!(next_time(14 * 60, now), ms_at(today().plus(1), 14 * 60));
    assert_eq!(next_time(9 * 60, now), ms_at(today().plus(1), 9 * 60));
}

#[test]
fn a_typed_time_is_offered_and_read_back() {
    assert_eq!(offered("15:00").as_deref(), Some("Until 3:00 pm"));
    assert_eq!(offered("half past"), None);
    let offer = offered("9:30").unwrap();
    assert_eq!(
        offer.strip_prefix("Until ").and_then(parse_clock),
        Some(9 * 60 + 30)
    );
}

#[test]
fn a_text_for_today_ends_at_midnight() {
    let now = ms_at(today(), 14 * 60).unwrap();
    assert_eq!(Keep::Today.end(now), ms_at(today().plus(1), 0));
    assert_eq!(Keep::Always.end(now), None);
    assert_eq!(Keep::Hours(4).end(now), Some(now + 240 * MINUTE_MS));
}

#[test]
fn the_rows_of_the_card_do_not_overlap() {
    assert_eq!(KEEP + Keep::ALL.len(), QUICK);
    assert_eq!(QUICK + QUICK_STATUS.len(), CHOICES);
    assert_eq!(CHOICES + 3, QUIET);
    assert_eq!(QUIET + Quiet::ALL.len(), HIDDEN);
    assert_eq!(REST + 4, ROWS);
}
