use domain::{Day, IssueId, ProjectId, TimeEntryId, UserId};
use protocol::{Change, IssueRow, Mutation, Op, PurgedRow, Row, Set, TimeEntryRow, TimeSource};
use uuid::Uuid;

use crate::Model;

const ME: UserId = UserId::from_uuid(Uuid::from_u128(1));
const PROJECT: ProjectId = ProjectId::from_uuid(Uuid::from_u128(2));
const DAY: Day = Day::from_days(20_799);

fn issue_id(n: u8) -> IssueId {
    IssueId::from_uuid(Uuid::from_u128(100 + u128::from(n)))
}

fn entry_id(n: u8) -> TimeEntryId {
    TimeEntryId::from_uuid(Uuid::from_u128(800 + u128::from(n)))
}

fn model() -> Model {
    let rows = (1..=2)
        .map(|n| {
            Row::Issue(IssueRow {
                id: issue_id(n),
                project: PROJECT,
                number: u32::from(n),
                title: format!("issue {n}"),
                description_md: String::new(),
                state: domain::WorkflowStateId::from_uuid(Uuid::from_u128(5)),
                issue_type: domain::IssueType::Task,
                priority: domain::Priority::None,
                assignee: None,
                sort_key: domain::SortKey::spread(1).unwrap().pop().unwrap(),
                archived: false,
                parent: None,
                milestone: None,
                cycle: None,
                labels: Vec::new(),
                due: None,
                due_minute: None,
                estimate: None,
                logged_minutes: 0,
                start: None,
                triage: false,
                dates_locked: false,
                first_start: None,
                first_due: None,
                color: None,
                release: None,
            })
        })
        .collect();
    Model::new(ME, rows, 10)
}

fn mutation(op: Op) -> Mutation {
    Mutation {
        id: Uuid::now_v7(),
        op,
    }
}

fn start(entry: u8, issue: u8) -> Mutation {
    mutation(Op::StartTimer {
        id: entry_id(entry),
        issue: issue_id(issue),
        day: DAY,
    })
}

fn log(entry: u8, issue: u8, day: i32, minutes: u16) -> Mutation {
    mutation(Op::LogTime {
        id: entry_id(entry),
        issue: issue_id(issue),
        day: Day::from_days(day),
        minutes,
        note: String::new(),
        billable: true,
        started_ms: None,
    })
}

fn minutes(model: &Model, issue: u8) -> Vec<u16> {
    model
        .time_entries(issue_id(issue))
        .iter()
        .map(|e| e.minutes)
        .collect()
}

#[test]
fn a_timer_shows_at_once_and_a_second_start_stops_the_first() {
    let mut model = model();
    assert!(model.running_timer().is_none());
    model.push(start(1, 1));
    let running = model.running_timer().unwrap();
    assert_eq!(
        (running.id, running.issue, running.project, running.user),
        (entry_id(1), issue_id(1), PROJECT, ME)
    );
    assert!(running.started_ms.is_some());

    model.push(start(2, 2));
    assert_eq!(model.running_timer().unwrap().id, entry_id(2));
    assert_eq!(
        minutes(&model, 1),
        Vec::<u16>::new(),
        "the first ran under a minute, so nothing is logged"
    );

    let stop = mutation(Op::StopTimer { id: entry_id(2) });
    let refused = stop.id;
    model.push(stop);
    assert!(model.running_timer().is_none());
    assert!(model.reject(refused));
    assert_eq!(
        model.running_timer().unwrap().id,
        entry_id(2),
        "a refused stop keeps the timer running"
    );
}

#[test]
fn logged_time_lists_newest_day_first_and_changes_in_place() {
    let mut model = model();
    model.push(log(1, 1, 20_790, 30));
    model.push(log(2, 1, 20_799, 90));
    assert_eq!(minutes(&model, 1), [90, 30]);
    model.push(mutation(Op::UpdateTimeEntry {
        id: entry_id(1),
        billable: None,
        minutes: Some(45),
        archived: None,
        note: None,
        day: None,
        started_ms: None,
    }));
    model.push(mutation(Op::UpdateTimeEntry {
        id: entry_id(2),
        billable: None,
        minutes: None,
        archived: Some(true),
        note: None,
        day: None,
        started_ms: None,
    }));
    assert_eq!(minutes(&model, 1), [45]);
}

#[test]
fn only_my_entries_list_and_a_purge_takes_them_away() {
    let mut model = model();
    let entry = |n, user| TimeEntryRow {
        id: entry_id(n),
        issue: issue_id(1),
        project: PROJECT,
        user,
        day: DAY,
        started_ms: None,
        ended_ms: None,
        minutes: 20,
        billable: true,
        note: String::new(),
        source: TimeSource::Manual,
        archived: false,
    };
    model.apply(
        &[
            Change {
                sync_id: 11,
                row: Row::TimeEntry(entry(1, ME)),
            },
            Change {
                sync_id: 12,
                row: Row::TimeEntry(entry(2, UserId::from_uuid(Uuid::from_u128(9)))),
            },
        ],
        12,
    );
    assert_eq!(minutes(&model, 1), [20]);
    model.apply(
        &[Change {
            sync_id: 13,
            row: Row::Purged(PurgedRow {
                issue: issue_id(1),
                project: PROJECT,
            }),
        }],
        13,
    );
    assert_eq!(minutes(&model, 1), Vec::<u16>::new());
}

#[test]
fn a_refused_start_brings_back_the_timer_it_stopped() {
    let mut model = model();
    model.push(start(1, 1));
    let switch = start(2, 2);
    let refused = switch.id;
    model.push(switch);
    assert_eq!(model.running_timer().unwrap().id, entry_id(2));
    assert!(model.reject(refused));
    assert_eq!(
        model.running_timer().unwrap().id,
        entry_id(1),
        "the first timer runs again"
    );
    assert!(model.time_entry(entry_id(2)).is_none());
}

/// Back online after a while with a timer started offline: many entries changed at once, and the
/// timer still shows over them.
#[test]
fn a_long_catch_up_keeps_a_waiting_timer() {
    let mut model = model();
    model.push(start(1, 1));
    let entry = |n: u32, note: &str| {
        Row::TimeEntry(TimeEntryRow {
            id: TimeEntryId::from_uuid(Uuid::from_u128(10_000 + u128::from(n))),
            issue: issue_id(2),
            project: PROJECT,
            user: ME,
            day: DAY,
            started_ms: None,
            ended_ms: None,
            minutes: 15,
            billable: true,
            note: note.to_owned(),
            source: TimeSource::Manual,
            archived: false,
        })
    };
    let changes = |from: i64, note: &str| -> Vec<Change> {
        (0..2000)
            .map(|n| Change {
                sync_id: from + i64::from(n),
                row: entry(n, note),
            })
            .collect()
    };
    model.apply(&changes(11, "first"), 2010);
    model.apply(&changes(2011, "second"), 4010);
    assert_eq!(model.running_timer().unwrap().id, entry_id(1));
    let entries = model.my_entries().filter(|entry| entry.note == "second");
    assert_eq!(entries.count(), 2000);
}

/// A start travels with the time logged, a move carries its day, and undo puts all of it back.
#[test]
fn an_entry_moves_with_its_start_and_undo_puts_it_back() {
    let mut model = model();
    let logged = Op::LogTime {
        id: entry_id(1),
        issue: issue_id(1),
        day: DAY,
        minutes: 60,
        note: "first".into(),
        billable: true,
        started_ms: Some(1_000),
    };
    model.push(mutation(logged));
    let shown = |model: &Model| {
        let entry = model.time_entry(entry_id(1)).unwrap();
        (entry.day, entry.started_ms, entry.note.clone())
    };
    assert_eq!(shown(&model), (DAY, Some(1_000), "first".to_owned()));

    let change = Op::UpdateTimeEntry {
        id: entry_id(1),
        billable: None,
        minutes: None,
        archived: None,
        note: Some(" second ".into()),
        day: Some(DAY.plus(1)),
        started_ms: Some(Set::To(9_000)),
    };
    let back = model.inverse(&change).unwrap();
    model.push(mutation(change));
    assert_eq!(
        shown(&model),
        (DAY.plus(1), Some(9_000), "second".to_owned())
    );
    model.push(mutation(back));
    assert_eq!(shown(&model), (DAY, Some(1_000), "first".to_owned()));
}

#[test]
fn a_full_day_takes_no_entry_from_another() {
    let mut model = model();
    model.push(log(1, 1, 20_790, 1_400));
    model.push(log(2, 1, 20_791, 60));
    let to = |day| Op::UpdateTimeEntry {
        id: entry_id(2),
        billable: None,
        minutes: None,
        archived: None,
        note: None,
        day: Some(Day::from_days(day)),
        started_ms: None,
    };
    assert!(!model.day_holds(&to(20_790)));
    assert!(model.day_holds(&to(20_792)));
}

#[test]
fn removed_time_comes_back_only_into_a_day_with_room() {
    let mut model = model();
    let removed = |archived| Op::UpdateTimeEntry {
        id: entry_id(1),
        billable: None,
        minutes: None,
        archived: Some(archived),
        note: None,
        day: None,
        started_ms: None,
    };
    model.push(log(1, 1, 20_790, 600));
    assert!(model.day_holds(&removed(true)));
    model.push(mutation(removed(true)));
    model.push(log(2, 1, 20_790, 840));
    assert!(model.day_holds(&removed(false)));
    model.push(log(3, 1, 20_790, 1));
    assert!(!model.day_holds(&removed(false)));
}
