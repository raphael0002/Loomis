use proptest::prelude::*;
use uuid::Uuid;

use super::*;
use crate::{Actor, MembershipStatus, RoleKind, UserId};

const MINUTE: i64 = 60_000;

fn today() -> Day {
    Day::from_ymd(2026, 12, 12).unwrap()
}

#[test]
fn a_timer_under_a_minute_logs_nothing_and_longer_ones_round() {
    assert_eq!(elapsed_minutes(0, 59_999), None);
    assert_eq!(elapsed_minutes(0, MINUTE), Some(1));
    assert_eq!(elapsed_minutes(0, 89_999), Some(1));
    assert_eq!(elapsed_minutes(0, 90_000), Some(2));
    assert_eq!(elapsed_minutes(10, 10 + 25 * MINUTE), Some(25));
    assert_eq!(
        elapsed_minutes(0, 30 * 60 * MINUTE),
        Some(ENTRY_MAX_MINUTES)
    );
    assert_eq!(
        elapsed_minutes(5 * MINUTE, 0),
        None,
        "a clock that went back"
    );
}

proptest! {
    #[test]
    fn elapsed_minutes_never_panics_and_stays_in_range(start: i64, end: i64) {
        if let Some(minutes) = elapsed_minutes(start, end) {
            prop_assert!((1..=ENTRY_MAX_MINUTES).contains(&minutes));
        }
    }
}

#[test]
fn worklogs_read_a_duration_then_a_day_then_a_note() {
    let log = |text: &str| parse_worklog(text, today());
    let at = |minutes, day, note: &str| {
        Ok(Worklog {
            minutes,
            day,
            note: note.to_owned(),
        })
    };
    assert_eq!(log("1h 30m"), at(90, today(), ""));
    assert_eq!(log("1h30m"), at(90, today(), ""));
    assert_eq!(log("90m"), at(90, today(), ""));
    assert_eq!(log("90"), at(90, today(), ""));
    assert_eq!(log("1.5h"), at(90, today(), ""));
    assert_eq!(log("1:30"), at(90, today(), ""));
    assert_eq!(log(" 2H yesterday "), at(120, today().plus(-1), ""));
    assert_eq!(log("15m today standup"), at(15, today(), "standup"));
    assert_eq!(
        log("45m 2026-12-01 fixed the login bug"),
        at(
            45,
            Day::from_ymd(2026, 12, 1).unwrap(),
            "fixed the login bug"
        )
    );
    assert_eq!(log("2h review notes"), at(120, today(), "review notes"));
    for bad in [
        "",
        "0m",
        "abc",
        "25h",
        "1441",
        "h",
        "1.5.5h",
        "-1h",
        "yesterday 2h",
    ] {
        assert!(log(bad).is_err(), "{bad:?}");
    }
    let too_long = format!("1h {}", "x".repeat(NOTE_MAX + 1));
    assert_eq!(log(&too_long), Err(DomainError::NoteTooLong));
}

#[test]
fn durations_read_as_hours_and_minutes() {
    assert_eq!(duration_text(0), "0m");
    assert_eq!(duration_text(45), "45m");
    assert_eq!(duration_text(60), "1h");
    assert_eq!(duration_text(90), "1h 30m");
    assert_eq!(duration_text(1440), "24h");
    assert_eq!(clock_text(0), "0:00");
    assert_eq!(clock_text(5), "0:05");
    assert_eq!(clock_text(125), "2:05");
}

#[test]
fn the_timer_card_reads_seconds_and_padded_totals() {
    assert_eq!(seconds_clock_text(0), "0:00:00");
    assert_eq!(seconds_clock_text(42 * 60 + 10), "0:42:10");
    assert_eq!(seconds_clock_text(3_725), "1:02:05");
    assert_eq!(total_text(0), "0h 00m");
    assert_eq!(total_text(5), "0h 05m");
    assert_eq!(total_text(312), "5h 12m");
    assert_eq!(total_text(1_900), "31h 40m");
}

#[test]
fn totals_count_each_entry_on_its_own_day() {
    let day = |d| crate::Day::from_ymd(2026, 12, d).unwrap();
    // Monday 21st; Sunday 20th belongs to the week before.
    let today = day(21);
    let entries = [(day(21), 30), (day(20), 45), (day(23), 15), (day(14), 60)];
    assert_eq!(timer_totals(entries, today), (30, 45));
    // A timer started on Sunday and still running on Monday counts on Sunday, where it logs.
    assert_eq!(timer_totals([(day(20), 90)], today), (0, 0));
    assert_eq!(
        timer_totals([(day(22), 10), (day(27), 5)], day(22)),
        (10, 15)
    );
}

#[test]
fn a_paused_clock_keeps_only_what_was_logged() {
    assert_eq!(paused_seconds(0, 2), 120);
    assert_eq!(paused_seconds(120, 0), 120, "under a minute logs nothing");
    assert_eq!(paused_seconds(120, 1), 180);
    assert_eq!(paused_seconds(u32::MAX, 5), u32::MAX);
}

#[test]
fn the_auto_timer_starts_on_entering_work_and_stops_on_leaving_it() {
    use StatusCategory::{Backlog, Canceled, Done, InProgress, Todo};
    assert_eq!(auto_timer(Todo, InProgress, false), Some(AutoTimer::Start));
    assert_eq!(
        auto_timer(Backlog, InProgress, false),
        Some(AutoTimer::Start)
    );
    assert_eq!(
        auto_timer(Todo, InProgress, true),
        None,
        "already running here"
    );
    assert_eq!(auto_timer(InProgress, InProgress, false), None);
    assert_eq!(auto_timer(InProgress, Done, true), Some(AutoTimer::Stop));
    assert_eq!(
        auto_timer(InProgress, Canceled, true),
        Some(AutoTimer::Stop)
    );
    assert_eq!(auto_timer(InProgress, Todo, false), None, "no timer here");
    assert_eq!(auto_timer(Todo, Done, true), None, "never was in progress");
}

#[test]
fn only_the_owner_edits_an_entry() {
    let ada = UserId::from_uuid(Uuid::from_u128(1));
    let ben = UserId::from_uuid(Uuid::from_u128(2));
    let actor = |user, kind: RoleKind, status| Actor {
        user,
        kind,
        rights: kind.rights(),
        project_role: None,
        status,
        timed_out: false,
    };
    assert!(can_edit_entry(
        &actor(ada, RoleKind::Member, MembershipStatus::Active),
        ada
    ));
    assert!(!can_edit_entry(
        &actor(ben, RoleKind::Owner, MembershipStatus::Active),
        ada
    ));
    assert!(!can_edit_entry(
        &actor(ada, RoleKind::Member, MembershipStatus::Archived),
        ada
    ));
}

#[test]
fn a_number_in_the_note_is_not_more_time() {
    let log = |text| parse_worklog(text, today()).unwrap();
    let both = log("2h 3 bugs fixed");
    assert_eq!((both.minutes, both.note.as_str()), (120, "3 bugs fixed"));
    let after = log("45m 2 retries");
    assert_eq!((after.minutes, after.note.as_str()), (45, "2 retries"));
    let bare = log("90 2 retries");
    assert_eq!((bare.minutes, bare.note.as_str()), (90, "2 retries"));
    assert_eq!(log("1h 30m").minutes, 90, "units still add up");
}

proptest! {
    #[test]
    fn parsing_any_text_never_panics(text in "\\PC{0,80}") {
        if let Ok(log) = parse_worklog(&text, today()) {
            prop_assert!((1..=ENTRY_MAX_MINUTES).contains(&log.minutes));
        }
    }
}

#[test]
fn hours_budgets_read_whole_hours_or_durations() {
    assert_eq!(parse_hours("40"), Ok(2_400));
    assert_eq!(parse_hours("37.5"), Ok(2_250));
    assert_eq!(parse_hours("40h 30m"), Ok(2_430));
    assert_eq!(parse_hours(" 12h "), Ok(720));
    for bad in ["", "0", "0h", "abc", "-4", "40 hours please"] {
        assert!(parse_hours(bad).is_err(), "{bad}");
    }
}

#[test]
fn a_worklog_without_a_day_falls_on_the_default_but_named_days_stay_real() {
    let monday = today().plus(-5);
    let on = |text| parse_worklog_on(text, today(), monday).unwrap().day;
    assert_eq!(on("1h"), monday);
    assert_eq!(on("1h fixed it"), monday);
    assert_eq!(on("1h today"), today());
    assert_eq!(on("1h yesterday"), today().plus(-1));
    assert_eq!(parse_worklog("1h", today()).unwrap().day, today());
}

#[test]
fn weeks_are_decided_by_admins_and_the_persons_lead_never_by_themself() {
    let (ada, ben) = (
        UserId::from_uuid(Uuid::from_u128(1)),
        UserId::from_uuid(Uuid::from_u128(2)),
    );
    for (kind, led, anyone) in [
        (RoleKind::Owner, true, true),
        (RoleKind::Admin, true, true),
        (RoleKind::TeamLead, true, false),
        (RoleKind::Member, false, false),
        (RoleKind::Guest, false, false),
    ] {
        let actor = Actor {
            user: ada,
            kind,
            rights: kind.rights(),
            project_role: None,
            status: MembershipStatus::Active,
            timed_out: false,
        };
        assert_eq!(can_approve_week(&actor, ben, true), led, "{kind:?}");
        assert_eq!(can_approve_week(&actor, ben, false), anyone, "{kind:?}");
        assert!(!can_approve_week(&actor, ada, true), "{kind:?}: their own");
        let archived = Actor {
            status: MembershipStatus::Archived,
            ..actor
        };
        assert!(!can_approve_week(&archived, ben, true), "{kind:?}");
    }
}

#[test]
fn a_submitted_or_approved_week_locks_its_time() {
    assert!(Approval::Submitted.locks());
    assert!(Approval::Approved.locks());
    assert!(!Approval::Rejected.locks());
}

#[test]
fn the_sheet_shows_logged_time_as_hours_and_padded_minutes() {
    assert_eq!(logged_text(0), "0h 00m");
    assert_eq!(logged_text(185), "3h 05m");
    assert_eq!(logged_text(600), "10h 00m");
}

#[test]
fn a_typed_day_is_hours_up_to_24_or_nothing() {
    for (text, minutes) in [
        ("", 0),
        ("0", 0),
        ("1:30", 90),
        ("1h 30m", 90),
        ("1.5", 90),
        ("1.5h", 90),
        ("90m", 90),
        ("24", 1440),
    ] {
        assert_eq!(parse_day_time(text), Ok(minutes), "{text}");
    }
    for bad in ["90", "24:01", "soon", "-1", "1:75"] {
        assert!(parse_day_time(bad).is_err(), "{bad}");
    }
}

#[test]
fn a_new_total_grows_the_last_entry_and_shrinks_from_it_back() {
    let to = |entries: &[u16], total| {
        let Retimed { entries, new } = retime(entries, total);
        (entries, new)
    };
    assert_eq!(to(&[], 30), (vec![], 30));
    assert_eq!(to(&[60, 30], 120), (vec![60, 60], 0));
    assert_eq!(to(&[60, 30], 75), (vec![60, 15], 0));
    assert_eq!(to(&[60, 30], 45), (vec![45, 0], 0));
    assert_eq!(to(&[60, 30], 0), (vec![0, 0], 0));
}

#[test]
fn a_day_holds_24_hours_but_can_always_shrink() {
    assert!(day_holds(0, 1440));
    assert!(!day_holds(1440, 1441));
    assert!(!day_holds(1500, 1501));
    assert!(day_holds(1500, 1500), "a timer may have run past it");
    assert!(day_holds(1500, 1450));
}

#[test]
fn time_goes_on_days_from_a_year_back_to_a_week_ahead() {
    let day = |y, m, d| Day::from_ymd(y, m, d).unwrap();
    for ok in [day(2025, 12, 12), today(), day(2026, 12, 19)] {
        assert!(loggable(ok, today()), "{ok}");
    }
    for far in [day(2025, 12, 11), day(2026, 12, 20)] {
        assert!(!loggable(far, today()), "{far}");
    }
    // 29 February has no date a year back: the 28th stands in for it.
    let leap = day(2028, 2, 29);
    assert!(loggable(day(2027, 2, 28), leap));
    assert!(!loggable(day(2027, 2, 27), leap));
    // A year over a leap day is still the same date.
    assert!(loggable(day(2027, 12, 12), day(2028, 12, 12)));
}

#[test]
fn only_a_waiting_week_can_be_withdrawn_and_then_it_is_open() {
    assert!(Approval::Submitted.waits());
    for decided in [Approval::Approved, Approval::Rejected, Approval::Withdrawn] {
        assert!(!decided.waits(), "{decided:?}");
    }
    assert!(!Approval::Withdrawn.locks());
}

#[test]
fn an_entry_ends_by_midnight_unless_a_timer_ran_past_it() {
    assert!(start_fits(0, 1440, false));
    assert!(start_fits(1380, 60, false));
    assert!(!start_fits(1381, 60, false));
    assert!(start_fits(1381, 60, true));
    assert!(!start_fits(1440, 0, true), "that is the next day");
    assert!(!start_fits(u16::MAX, u16::MAX, false));
}

#[test]
fn a_dragged_entry_starts_on_a_step_inside_its_day() {
    let to = |at| snapped_start(at, 60);
    assert_eq!((to(547), to(552), to(553)), (540, 555, 555));
    assert_eq!((to(-500), to(3), to(1439)), (0, 0, 1380));
    assert_eq!(snapped_start(1439, 50), 1390, "the latest that fits");
    assert_eq!(snapped_start(700, 1440), 0);
}

#[test]
fn a_dragged_end_keeps_a_step_and_stops_at_midnight() {
    assert_eq!(snapped_length(540, 610), 75);
    assert_eq!(snapped_length(547, 610), 68, "the end is on a step");
    assert_eq!(snapped_length(540, 300), 15);
    assert_eq!(snapped_length(1380, 2000), 60);
    assert_eq!(snapped_length(1435, 1436), 5);
}

#[test]
fn a_time_of_day_reads_and_is_read_back() {
    for (minute, text) in [
        (0, "12:00 am"),
        (545, "9:05 am"),
        (720, "12:00 pm"),
        (870, "2:30 pm"),
        (1439, "11:59 pm"),
    ] {
        assert_eq!(day_clock_text(minute), text);
        assert_eq!(parse_clock(text), Some(minute), "{text}");
    }
    assert_eq!(day_clock_text(1440), "12:00 am", "midnight again");
    for (typed, minute) in [
        ("9", 540),
        ("9:30", 570),
        (" 14:30 ", 870),
        ("9am", 540),
        ("12 pm", 720),
    ] {
        assert_eq!(parse_clock(typed), Some(minute), "{typed}");
    }
    for wrong in [
        "", "am", "24", "9:3", "9:60", "13pm", "0am", "+9", "9:+5", "nine", "9:30:00", "99999",
    ] {
        assert_eq!(parse_clock(wrong), None, "{wrong}");
    }
}

#[test]
fn a_press_dragged_either_way_covers_whole_steps() {
    assert_eq!(swept(547, 547), (540, 15));
    assert_eq!(swept(547, 610), (540, 75));
    assert_eq!(swept(610, 547), (540, 75));
    assert_eq!(swept(-40, 3), (0, 15));
    assert_eq!(swept(1400, 9000), (1395, 45));
}

#[test]
fn a_time_of_day_is_late_from_the_next_minute_and_a_day_from_the_next_day() {
    let due = Day::from_ymd(2027, 1, 5).unwrap();
    let at = |days: i32, minute| (due.plus(days), minute);
    for (minute, now, late) in [
        (None, at(0, 1439), false),
        (None, at(1, 0), true),
        (Some(1020), at(-1, 1439), false),
        (Some(1020), at(0, 1020), false),
        (Some(1020), at(0, 1021), true),
        (Some(1020), at(1, 0), true),
        (Some(0), at(0, 0), false),
    ] {
        assert_eq!(is_late(due, minute, now), late, "{minute:?} at {now:?}");
        let counts = due_as(Some(due), minute, now).unwrap();
        assert_eq!(counts < now.0, late, "it counts by days as it is said");
        assert!(late || counts == due);
    }
    assert_eq!(minute_of_day(0), Some(0));
    assert_eq!(minute_of_day(1439), Some(1439));
    assert_eq!(minute_of_day(1440), None);
}
