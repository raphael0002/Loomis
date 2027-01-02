use domain::{Choice, IDLE_AWAY_S};

use super::*;

mod calls;

const NOW: i64 = 1_800_000_000_000;
const SECOND: i64 = 1000;
const MINUTE: i64 = 60 * SECOND;
const SETTLED: i64 = NOW + MINUTE;

const fn user(n: u128) -> UserId {
    UserId::from_uuid(Uuid::from_u128(n))
}
const ADA: UserId = user(1);
const BEN: UserId = user(2);
const LAPTOP: Uuid = Uuid::from_u128(10);
const PHONE: Uuid = Uuid::from_u128(11);

fn channel(n: u128) -> ChannelId {
    ChannelId::from_uuid(Uuid::from_u128(n))
}

struct Scene {
    board: Board,
    heard: broadcast::Receiver<Move>,
}

impl Scene {
    /// A workspace whose server has run for a while.
    fn new() -> Self {
        let board = Board::new();
        board.load(HashMap::new(), NOW);
        board.tick(SETTLED);
        let heard = board.subscribe();
        Self { board, heard }
    }

    fn here(&self, socket: u64, session: Uuid, here: Here, now: i64) {
        self.board.set_here(socket, session, ADA, here, now);
    }

    fn choose(&self, choice: Choice, until_ms: Option<i64>, now: i64) {
        let chosen = ChosenStatus {
            choice,
            until_ms,
            ..ChosenStatus::default()
        };
        self.board.choose(ADA, chosen, now);
    }

    /// Everything told since the last look.
    fn told(&mut self) -> Vec<Move> {
        std::iter::from_fn(|| self.heard.try_recv().ok()).collect()
    }

    /// What others are told of Ada at `now`; none when nothing is.
    fn news(&mut self, now: i64) -> Option<Shown> {
        self.board.tick(now);
        let told = self.told().into_iter();
        let mut news = told.filter_map(|news| match news {
            Move::Statuses(people) => people.iter().find(|(user, _)| *user == ADA).cloned(),
            _ => None,
        });
        let first = news.next().map(|(_, shown)| shown);
        assert_eq!(news.next(), None, "at most once a time");
        first
    }

    fn sees(&mut self, now: i64) -> Option<Presence> {
        self.news(now).map(|shown| shown.presence)
    }
}

fn gone_since(last_seen_ms: i64) -> Shown {
    Shown {
        last_seen_ms: Some(last_seen_ms),
        ..Shown::default()
    }
}

#[test]
fn leaving_the_desk_is_away_and_the_phone_takes_over() {
    let mut s = Scene::new();
    s.here(1, LAPTOP, Here::ACTIVE, SETTLED);
    assert_eq!(s.sees(SETTLED), Some(Presence::Online));
    assert_eq!(s.board.unrung(SETTLED), HashSet::from([ADA]));
    let left = SETTLED + i64::from(IDLE_AWAY_S) * SECOND;
    s.here(1, LAPTOP, Here::IDLE, left);
    assert_eq!(s.sees(left), Some(Presence::Away));
    assert_eq!(s.board.unrung(left), HashSet::new());
    // The first movement brings them back.
    s.here(1, LAPTOP, Here::ACTIVE, left + MINUTE);
    assert_eq!(s.sees(left + MINUTE), Some(Presence::Online));
}

#[test]
fn a_locked_computer_is_away_and_a_sleeping_one_offline_at_once() {
    let mut s = Scene::new();
    s.here(1, LAPTOP, Here::ACTIVE, SETTLED);
    s.news(SETTLED);
    let locked = SETTLED + SECOND;
    s.here(1, LAPTOP, Here::LOCKED, locked);
    assert_eq!(s.sees(locked), Some(Presence::Away));
    let slept = SETTLED + 5 * SECOND;
    s.here(1, LAPTOP, Here::ASLEEP, slept);
    let left = s.board.tick(slept);
    assert_eq!(left, [(ADA, locked)], "stored as it happens");
    assert_eq!(s.board.tick(slept + MINUTE), [], "and once");
    let told = s.board.statuses().0;
    assert_eq!(told[&ADA], gone_since(locked));
    // The same connection may still stand as it wakes up.
    s.told();
    s.here(1, LAPTOP, Here::ACTIVE, slept + MINUTE);
    assert_eq!(s.sees(slept + MINUTE), Some(Presence::Online));
}

#[test]
fn a_short_break_is_not_seen() {
    let mut s = Scene::new();
    s.here(1, LAPTOP, Here::ACTIVE, SETTLED);
    s.news(SETTLED);
    s.board.leave(1, ADA, SETTLED);
    assert_eq!(s.news(SETTLED + 19 * SECOND), None);
    // Their phone rings all the same: nothing reaches them on the computer.
    assert_eq!(s.board.unrung(SETTLED + SECOND), HashSet::new());
    s.here(2, LAPTOP, Here::ACTIVE, SETTLED + 19 * SECOND);
    assert_eq!(s.news(SETTLED + 19 * SECOND), None);
    assert_eq!(
        s.news(SETTLED + 5 * MINUTE),
        None,
        "the old one is forgotten"
    );
    // Back, but not at the desk: what the lost connection said does not hold them.
    s.board.leave(2, ADA, SETTLED + 5 * MINUTE);
    s.here(3, LAPTOP, Here::IDLE, SETTLED + 5 * MINUTE + SECOND);
    assert_eq!(s.sees(SETTLED + 5 * MINUTE + SECOND), Some(Presence::Away));
}

#[test]
fn offline_comes_after_twenty_seconds_with_when_they_were_last_here() {
    let mut s = Scene::new();
    s.here(1, LAPTOP, Here::ACTIVE, SETTLED);
    s.news(SETTLED);
    let left = SETTLED + MINUTE;
    s.board.leave(1, ADA, left);
    assert_eq!(s.board.tick(left + OFFLINE_AFTER_MS - 1), []);
    assert_eq!(s.board.tick(left + OFFLINE_AFTER_MS), [(ADA, left)]);
    assert_eq!(s.board.statuses().0[&ADA], gone_since(left));
    assert_eq!(s.board.tick(left + MINUTE), [], "stored once");
}

/// Twice in one list, the database refuses the whole list, and nobody's is stored.
#[test]
fn two_devices_that_go_at_once_are_one_person_who_left() {
    let mut s = Scene::new();
    s.here(1, LAPTOP, Here::ACTIVE, SETTLED);
    s.here(2, PHONE, Here::ACTIVE, SETTLED);
    s.news(SETTLED);
    let left = SETTLED + MINUTE;
    s.board.leave(1, ADA, left - SECOND);
    s.board.leave(2, ADA, left);
    assert_eq!(s.board.tick(left + OFFLINE_AFTER_MS), [(ADA, left)]);
    assert_eq!(s.board.statuses().0[&ADA], gone_since(left));
}

#[test]
fn a_phone_in_the_pocket_is_away_and_a_minute_later_offline() {
    let mut s = Scene::new();
    s.here(1, PHONE, Here::ACTIVE, SETTLED);
    s.news(SETTLED);
    let pocket = SETTLED + MINUTE;
    s.here(1, PHONE, Here::IN_POCKET, pocket);
    assert_eq!(s.sees(pocket), Some(Presence::Away));
    assert_eq!(s.news(pocket + 59 * SECOND), None);
    assert_eq!(s.news(pocket + 60 * SECOND), Some(gone_since(pocket)));
    // The connection ending later changes nothing.
    s.board.leave(1, ADA, pocket + 90 * SECOND);
    assert_eq!(s.news(pocket + 5 * MINUTE), None);
    s.here(2, PHONE, Here::ACTIVE, pocket + 6 * MINUTE);
    assert_eq!(s.sees(pocket + 6 * MINUTE), Some(Presence::Online));
}

#[test]
fn the_most_present_device_counts() {
    let mut s = Scene::new();
    s.here(1, LAPTOP, Here::ACTIVE, SETTLED);
    s.here(2, PHONE, Here::IN_POCKET, SETTLED);
    assert_eq!(s.sees(SETTLED), Some(Presence::Online));
    s.here(2, PHONE, Here::ACTIVE, SETTLED + SECOND);
    s.here(1, LAPTOP, Here::IDLE, SETTLED + 2 * SECOND);
    assert_eq!(s.news(SETTLED + 2 * SECOND), None);
    // The laptop is shut; the phone, touched before that, goes later.
    let shut = SETTLED + MINUTE;
    s.here(1, LAPTOP, Here::ACTIVE, shut);
    s.here(1, LAPTOP, Here::ASLEEP, shut);
    s.here(2, PHONE, Here::IN_POCKET, shut - 10 * SECOND);
    assert_eq!(s.sees(shut), Some(Presence::Away));
    let gone = s.news(shut + MINUTE);
    assert_eq!(gone, Some(gone_since(shut)), "last at the laptop");
}

#[test]
fn two_hundred_who_come_back_are_one_message() {
    let mut s = Scene::new();
    for n in 0..200 {
        let socket = u64::try_from(n).unwrap();
        s.board.set_here(
            socket,
            Uuid::from_u128(1000 + n),
            user(100 + n),
            Here::ACTIVE,
            SETTLED,
        );
    }
    s.board.tick(SETTLED);
    let told = s.told();
    assert!(matches!(&told[..], [Move::Statuses(people)] if people.len() == 200));
    s.board.tick(SETTLED + MINUTE);
    assert!(s.told().is_empty(), "an idle workspace says nothing");
}

#[test]
fn a_status_ends_on_time_with_nobody_there() {
    let mut s = Scene::new();
    s.here(1, LAPTOP, Here::ACTIVE, SETTLED);
    let end = SETTLED + 30 * MINUTE;
    s.choose(Choice::DoNotDisturb, Some(end), SETTLED);
    let shown = s.news(SETTLED).unwrap();
    assert_eq!(
        (shown.presence, shown.until_ms),
        (Presence::DoNotDisturb, Some(end))
    );
    assert_eq!(s.board.unrung(SETTLED), HashSet::from([ADA]));
    s.board.leave(1, ADA, SETTLED + MINUTE);
    assert_eq!(s.news(SETTLED + 10 * MINUTE), None);
    assert_eq!(
        s.board.unrung(end - 1),
        HashSet::from([ADA]),
        "no push at home either"
    );
    assert_eq!(s.news(end), Some(gone_since(SETTLED + MINUTE)));
    assert_eq!(s.board.unrung(end), HashSet::new());
    assert_eq!(s.board.chosen(ADA), ChosenStatus::default());
}

#[test]
fn a_call_shows_until_it_ends_also_over_a_short_break() {
    let mut s = Scene::new();
    s.here(1, LAPTOP, Here::ACTIVE, SETTLED);
    s.board.talk(1, ADA, Some((channel(5), Limits::default())));
    assert_eq!(s.sees(SETTLED), Some(Presence::InCall));
    s.here(1, LAPTOP, Here::IDLE, SETTLED + SECOND);
    assert_eq!(
        s.news(SETTLED + SECOND),
        None,
        "listening is not being away"
    );
    s.board.leave(1, ADA, SETTLED + 2 * SECOND);
    assert_eq!(s.news(SETTLED + 3 * SECOND), None);
    s.here(2, LAPTOP, Here::IDLE, SETTLED + 4 * SECOND);
    assert_eq!(s.news(SETTLED + 4 * SECOND), None);
    s.board.talk(2, ADA, Some((channel(5), Limits::default())));
    assert_eq!(s.news(SETTLED + MINUTE), None);
    s.board.talk(2, ADA, None);
    assert_eq!(s.sees(SETTLED + MINUTE), Some(Presence::Away));
}

#[test]
fn a_call_that_did_not_go_on_after_a_break_is_over() {
    let mut s = Scene::new();
    s.here(1, LAPTOP, Here::ACTIVE, SETTLED);
    s.board.talk(1, ADA, Some((channel(5), Limits::default())));
    s.news(SETTLED);
    s.board.leave(1, ADA, SETTLED);
    s.here(2, LAPTOP, Here::ACTIVE, SETTLED + SECOND);
    assert_eq!(s.sees(SETTLED + OFFLINE_AFTER_MS), Some(Presence::Online));
}

/// Everything a device does, for someone who appears offline: nobody hears a word of it, except
/// that they are in a call.
#[test]
fn appearing_offline_says_nothing_at_all() {
    let mut s = Scene::new();
    let issue = Some((
        IssueId::from_uuid(Uuid::from_u128(7)),
        ProjectId::from_uuid(Uuid::from_u128(8)),
    ));
    let looks = |viewing| Seen { user: ADA, viewing };
    s.here(1, LAPTOP, Here::ACTIVE, SETTLED);
    s.board.set(1, looks(issue));
    s.board.talk(1, ADA, Some((channel(5), Limits::default())));
    s.news(SETTLED);
    s.choose(Choice::AppearOffline, None, SETTLED + SECOND);
    assert_eq!(s.board.current(), HashMap::new());
    // All they showed is taken back.
    let told = s.told();
    let own = |news: &Move| match news {
        Move::Talks(talk) => talk.user == ADA,
        Move::Chosen(user) | Move::How(user) => *user == ADA,
        Move::Call(room) => *room == channel(5),
        _ => false,
    };
    let nowhere = |news: &Move| matches!(news, Move::Looks(seen) if *seen == looks(None));
    assert!(told.iter().any(nowhere));
    assert!(
        told.iter().all(|news| own(news) || nowhere(news)),
        "{told:?}"
    );
    assert_eq!(s.news(SETTLED + SECOND), Some(gone_since(SETTLED + SECOND)));

    let mut now = SETTLED + MINUTE;
    let mut step = |s: &mut Scene, act: &dyn Fn(&Scene, i64)| {
        act(s, now);
        assert_eq!(s.board.tick(now), [], "nothing is stored either");
        let told = s.told();
        assert!(told.iter().all(own), "{told:?}");
        assert_eq!(s.board.statuses().0[&ADA], gone_since(SETTLED + SECOND));
        now += MINUTE;
    };
    step(&mut s, &|s, now| s.here(1, LAPTOP, Here::IDLE, now));
    step(&mut s, &|s, now| s.here(1, LAPTOP, Here::ACTIVE, now));
    step(&mut s, &|s, now| s.here(2, PHONE, Here::ACTIVE, now));
    step(&mut s, &|s, now| s.board.types(ADA, channel(5), None, now));
    step(&mut s, &|s, _| s.board.set(1, looks(None)));
    step(&mut s, &|s, _| s.board.set(1, looks(issue)));
    step(&mut s, &|s, _| _ = s.board.talk(1, ADA, None));
    step(&mut s, &|s, _| {
        s.board.talk(1, ADA, Some((channel(5), Limits::default())));
    });
    step(&mut s, &|s, now| s.choose(Choice::AppearOffline, None, now));
    step(&mut s, &|s, now| assert!(!s.board.here(now).contains(&ADA)));
    step(&mut s, &|s, now| s.board.leave(1, ADA, now));
    step(&mut s, &|s, now| s.board.leave(2, ADA, now));
    step(&mut s, &|s, now| s.here(3, LAPTOP, Here::ACTIVE, now));
    assert!(s.board.unrung(now).contains(&ADA), "their own phone knows");
    assert_eq!(s.board.present(now), [], "nor as the server stops");

    // Seen again, and what they do with it.
    s.board.set(3, looks(issue));
    s.told();
    s.choose(Choice::Automatic, None, now);
    let told = s.told();
    assert!(
        told.iter()
            .any(|n| matches!(n, Move::Looks(seen) if *seen == looks(issue)))
    );
    assert_eq!(s.sees(now), Some(Presence::Online));
}

#[test]
fn after_a_start_whoever_is_not_back_yet_is_not_called_offline() {
    let board = Board::new();
    let stored = Person {
        last_seen_ms: Some(NOW - MINUTE),
        ..Person::default()
    };
    board.load(HashMap::from([(ADA, stored)]), NOW);
    let mut heard = board.subscribe();
    board.set_here(1, LAPTOP, BEN, Here::ACTIVE, NOW);
    board.tick(NOW + SECOND);
    let (people, settled) = board.statuses();
    assert!(!settled && !people.contains_key(&ADA) && people.contains_key(&BEN));
    let told = heard.try_recv().unwrap();
    assert!(matches!(told, Move::Statuses(people) if people.len() == 1));
    board.tick(NOW + OFFLINE_AFTER_MS);
    assert!(matches!(heard.try_recv(), Ok(Move::Settled)));
    let (people, settled) = board.statuses();
    assert!(settled);
    assert_eq!(people[&ADA], gone_since(NOW - MINUTE));
}

#[test]
fn someone_stored_as_appearing_offline_is_so_from_the_first_moment() {
    let board = Board::new();
    let stored = Person {
        chosen: ChosenStatus {
            choice: Choice::AppearOffline,
            ..ChosenStatus::default()
        },
        outward: ChosenStatus {
            choice: Choice::AppearOffline,
            ..ChosenStatus::default()
        },
        last_seen_ms: None,
    };
    board.load(HashMap::from([(ADA, stored)]), NOW);
    let mut heard = board.subscribe();
    board.set_here(1, LAPTOP, ADA, Here::ACTIVE, NOW);
    let project = ProjectId::from_uuid(Uuid::from_u128(8));
    let viewing = Some((IssueId::from_uuid(Uuid::from_u128(7)), project));
    board.set(1, Seen { user: ADA, viewing });
    board.tick(NOW);
    assert!(heard.try_recv().is_err());
}

#[test]
fn as_the_server_stops_everyone_here_was_last_seen_now() {
    let s = Scene::new();
    s.here(1, LAPTOP, Here::ACTIVE, SETTLED);
    s.board.set_here(2, PHONE, BEN, Here::IDLE, SETTLED);
    let mut present = s.board.present(SETTLED + MINUTE);
    present.sort_unstable();
    let idle_since = SETTLED - i64::from(IDLE_AWAY_S) * SECOND;
    assert_eq!(present, [(ADA, SETTLED + MINUTE), (BEN, idle_since)]);
}

#[test]
fn a_hidden_last_seen_is_told_to_nobody() {
    let mut s = Scene::new();
    s.here(1, LAPTOP, Here::ACTIVE, SETTLED);
    let hides = ChosenStatus {
        hides_last_seen: true,
        ..ChosenStatus::default()
    };
    s.board.choose(ADA, hides, SETTLED);
    s.news(SETTLED);
    s.here(1, LAPTOP, Here::ASLEEP, SETTLED + SECOND);
    assert_eq!(s.news(SETTLED + SECOND), Some(Shown::default()));
}

#[test]
fn a_lock_or_sleep_long_after_the_last_key_is_not_when_they_were_here() {
    let mut s = Scene::new();
    s.here(1, LAPTOP, Here::ACTIVE, SETTLED);
    let idle = SETTLED + 30 * MINUTE;
    let left = idle - i64::from(IDLE_AWAY_S) * SECOND;
    s.here(1, LAPTOP, Here::IDLE, idle);
    s.here(1, LAPTOP, Here::LOCKED, idle + 10 * MINUTE);
    s.here(1, LAPTOP, Here::ASLEEP, idle + 20 * MINUTE);
    assert_eq!(s.news(idle + 20 * MINUTE), Some(gone_since(left)));
    // A phone that finds a network again in the pocket was not touched either.
    s.here(2, PHONE, Here::IN_POCKET, idle + 30 * MINUTE);
    assert_eq!(s.board.tick(idle + 40 * MINUTE), []);
    assert_eq!(s.board.statuses().0[&ADA], gone_since(left));
}

#[test]
fn a_text_written_while_appearing_offline_shows_only_afterwards() {
    let mut s = Scene::new();
    s.here(1, LAPTOP, Here::ACTIVE, SETTLED);
    let with = |choice, text: &str, hides_last_seen| ChosenStatus {
        choice,
        text: text.into(),
        hides_last_seen,
        ..ChosenStatus::default()
    };
    s.board
        .choose(ADA, with(Choice::Automatic, "Lunch", false), SETTLED);
    s.news(SETTLED);
    s.board
        .choose(ADA, with(Choice::AppearOffline, "Lunch", false), SETTLED);
    let gone = s.news(SETTLED).unwrap();
    assert_eq!(
        (gone.presence, gone.text.as_str()),
        (Presence::Offline, "Lunch")
    );
    s.board
        .choose(ADA, with(Choice::AppearOffline, "Writing", true), SETTLED);
    assert_eq!(s.news(SETTLED + SECOND), None);
    assert_eq!(
        s.board.chosen(ADA).text,
        "Writing",
        "their own devices know"
    );
    s.board
        .choose(ADA, with(Choice::Automatic, "Writing", true), SETTLED);
    assert_eq!(s.news(SETTLED + 2 * SECOND).unwrap().text, "Writing");
}

#[test]
fn not_to_be_disturbed_and_gone_is_not_told_as_here() {
    let s = Scene::new();
    s.here(1, LAPTOP, Here::ACTIVE, SETTLED);
    s.choose(Choice::DoNotDisturb, Some(SETTLED + 60 * MINUTE), SETTLED);
    assert_eq!(s.board.here(SETTLED), HashSet::from([ADA]));
    s.here(1, LAPTOP, Here::ASLEEP, SETTLED + MINUTE);
    assert_eq!(s.board.here(SETTLED + MINUTE), HashSet::new());
}

#[test]
fn a_newcomer_starts_from_what_everyone_was_told() {
    let mut s = Scene::new();
    s.here(1, LAPTOP, Here::ACTIVE, SETTLED);
    s.news(SETTLED);
    // Locked and back between two rounds of news: a newcomer in between would hear of neither.
    let locked = SETTLED + SECOND;
    s.here(1, LAPTOP, Here::LOCKED, locked);
    let picture = s.board.statuses().0;
    s.here(1, LAPTOP, Here::ACTIVE, locked);
    assert_eq!(s.news(locked), None);
    assert_eq!(picture[&ADA].presence, Presence::Online);
}
