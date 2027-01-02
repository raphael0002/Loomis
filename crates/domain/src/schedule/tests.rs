use proptest::prelude::*;

use super::*;

/// Day 0 is Friday, October 30, 2026, as in the design.
fn day(n: i32) -> Day {
    Day::from_ymd(2026, 10, 30).unwrap().plus(n)
}

fn date(year: i32, month: u32, day: u32) -> Day {
    Day::from_ymd(year, month, day).unwrap()
}

fn span(start: i32, end: i32) -> Span {
    Span {
        start: day(start),
        end: day(end),
    }
}

/// Monday to Friday, with Christmas and New Year's Day off.
fn company() -> Calendar {
    Calendar::new(
        [true, true, true, true, true, false, false],
        [date(2026, 12, 25), date(2027, 1, 1)],
    )
}

const BETA: u32 = 0;

fn task(id: u32, start: i32, end: i32) -> Planned<u32> {
    Planned {
        id,
        span: span(start, end),
        milestone: false,
        locked: false,
        done: false,
    }
}

/// The design's tasks, by issue number.
fn plan() -> Vec<Planned<u32>> {
    let done = |task| Planned { done: true, ..task };
    vec![
        done(task(104, 3, 35)),
        done(task(110, 20, 40)),
        task(102, 30, 45),
        task(103, 34, 46),
        task(105, 33, 47),
        task(106, 37, 48),
        task(101, 38, 49),
        task(109, 42, 50),
        task(107, 48, 51),
        task(108, 48, 53),
        task(111, 54, 67),
        Planned {
            milestone: true,
            locked: true,
            ..task(BETA, 49, 49)
        },
    ]
}

fn schedule(
    tasks: &[Planned<u32>],
    links: &[Link<u32>],
    calendar: &Calendar,
    moves: LinkedMoves,
) -> Schedule<u32> {
    Schedule {
        tasks: tasks.to_vec(),
        links: links.to_vec(),
        calendar: calendar.clone(),
        moves,
    }
}

fn link(before: u32, after: u32, rule: LinkRule, gap: i16) -> Link<u32> {
    Link {
        before,
        after,
        rule,
        gap,
    }
}

fn links() -> Vec<Link<u32>> {
    use LinkRule::{FinishFinish, FinishStart, StartStart};
    vec![
        link(104, 101, FinishStart, 0),
        link(110, 109, FinishStart, 0),
        link(102, 103, StartStart, 2),
        link(103, 107, FinishStart, 0),
        link(105, 108, FinishStart, 0),
        link(108, 111, FinishStart, 0),
        link(109, 111, FinishStart, 0),
        link(106, 109, FinishFinish, 0),
        link(101, BETA, FinishStart, 0),
        link(108, BETA, FinishStart, 0),
    ]
}

/// Moves a task by calendar days, as a drag does, and gives every changed one by number.
fn drag(id: u32, days: i32, calendar: &Calendar, moves: LinkedMoves) -> Vec<(u32, Span)> {
    let tasks = plan();
    let to = tasks
        .iter()
        .find(|task| task.id == id)
        .unwrap()
        .span
        .moved(days);
    sorted(schedule(&tasks, &links(), calendar, moves).shift(id, to))
}

fn sorted(mut changed: Vec<(u32, Span)>) -> Vec<(u32, Span)> {
    changed.sort_by_key(|(id, _)| *id);
    changed
}

/// The plan's own example: "Moving Board drag and drop by three days moved the accessibility pass
/// to Dec 21 – 24 and the timesheet export to Dec 28 – Jan 7, skipping both holidays."
#[test]
fn moving_a_task_moves_what_waits_for_it_past_the_holidays() {
    let dates = |from, to| Span {
        start: from,
        end: to,
    };
    assert_eq!(
        drag(105, 3, &company(), LinkedMoves::IfNeeded),
        [
            (105, span(36, 50)),
            (108, dates(date(2026, 12, 21), date(2026, 12, 24))),
            (111, dates(date(2026, 12, 28), date(2027, 1, 7))),
        ]
    );
}

/// Task, first day, last day.
type Dates = &'static [(u32, i32, i32)];

/// Every other expectation here was printed by the design's own code (`Timeline.dc.html`).
#[test]
fn drags_give_the_dates_the_design_gives() {
    let (company, every_day) = (company(), Calendar::every_day());
    let cases: [(u32, i32, &Calendar, LinkedMoves, Dates); 12] = [
        (
            106,
            5,
            &company,
            LinkedMoves::IfNeeded,
            &[(106, 42, 53), (109, 46, 53)],
        ),
        (105, -4, &company, LinkedMoves::IfNeeded, &[(105, 29, 43)]),
        (
            105,
            3,
            &every_day,
            LinkedMoves::IfNeeded,
            &[(105, 36, 50), (108, 51, 56), (111, 57, 70)],
        ),
        (
            106,
            5,
            &every_day,
            LinkedMoves::IfNeeded,
            &[(106, 42, 53), (109, 45, 53)],
        ),
        (
            105,
            3,
            &company,
            LinkedMoves::Together,
            &[(105, 36, 50), (108, 52, 55), (111, 59, 69)],
        ),
        (
            106,
            5,
            &company,
            LinkedMoves::Together,
            &[(106, 42, 53), (109, 47, 54), (111, 60, 70)],
        ),
        (
            105,
            -4,
            &company,
            LinkedMoves::Together,
            &[(105, 29, 43), (108, 46, 49), (111, 52, 62)],
        ),
        (
            106,
            5,
            &every_day,
            LinkedMoves::Together,
            &[(106, 42, 53), (109, 47, 55), (111, 59, 72)],
        ),
        (
            105,
            -4,
            &every_day,
            LinkedMoves::Together,
            &[(105, 29, 43), (108, 44, 49), (111, 51, 64)],
        ),
        (105, 3, &company, LinkedMoves::Leave, &[(105, 36, 50)]),
        (106, 5, &company, LinkedMoves::Leave, &[(106, 42, 53)]),
        (105, -4, &every_day, LinkedMoves::Leave, &[(105, 29, 43)]),
    ];
    for (id, days, calendar, moves, expected) in cases {
        let expected: Vec<_> = expected
            .iter()
            .map(|(id, start, end)| (*id, span(*start, *end)))
            .collect();
        assert_eq!(
            drag(id, days, calendar, moves),
            expected,
            "{id} by {days}, {moves:?}"
        );
    }
}

/// A new or changed link moves its later task, as the design's `addLink` and `setLink` do.
#[test]
fn a_link_that_would_break_moves_its_later_task() {
    use LinkRule::{FinishFinish, FinishStart, StartFinish};
    let with = |changed: Link<u32>| {
        let mut all = links();
        all.retain(|link| (link.before, link.after) != (changed.before, changed.after));
        all.push(changed);
        sorted(schedule(&plan(), &all, &company(), LinkedMoves::IfNeeded).settle(&changed))
    };
    let moved = [(108, span(52, 55)), (111, span(59, 69))];
    assert_eq!(with(link(107, 108, FinishStart, 0)), moved);
    assert_eq!(with(link(107, 109, FinishFinish, 0)), [(109, span(45, 52))]);
    assert_eq!(with(link(107, 109, StartFinish, 0)), []);
    assert_eq!(with(link(105, 108, FinishStart, 2)), moved);
    assert_eq!(with(link(105, 108, FinishStart, -2)), []);
}

#[test]
fn a_link_into_a_locked_or_finished_task_or_in_a_project_that_leaves_them_moves_nothing() {
    let late = link(111, 107, LinkRule::FinishStart, 0);
    let change = |edit: fn(&mut Planned<u32>), moves| {
        let mut tasks = plan();
        edit(tasks.iter_mut().find(|task| task.id == 107).unwrap());
        schedule(&tasks, &[late], &company(), moves).settle(&late)
    };
    assert_eq!(change(|_| {}, LinkedMoves::IfNeeded).len(), 1);
    assert_eq!(change(|task| task.locked = true, LinkedMoves::IfNeeded), []);
    assert_eq!(change(|task| task.done = true, LinkedMoves::IfNeeded), []);
    assert_eq!(change(|_| {}, LinkedMoves::Leave), []);
}

/// The locked beta keeps its date and shows the design's one conflict.
#[test]
fn a_locked_milestone_stays_and_shows_a_conflict() {
    let tasks = plan();
    let find = |id| tasks.iter().find(|task| task.id == id).unwrap();
    let broken: Vec<(u32, u32)> = links()
        .iter()
        .filter(|link| company().broken(link, find(link.before), find(link.after)))
        .map(|link| (link.before, link.after))
        .collect();
    assert_eq!(broken, [(108, BETA)]);
    let changed = drag(101, 10, &company(), LinkedMoves::Together);
    assert!(changed.iter().all(|(id, _)| *id != BETA));
}

#[test]
fn a_loop_is_found_through_other_tasks() {
    let plan = schedule(&plan(), &links(), &company(), LinkedMoves::IfNeeded);
    // 105 → 108 → 111 already, so 111 → 105 closes a loop; 105 → 111 does not.
    assert!(plan.loops(111, 105));
    assert!(!plan.loops(105, 111));
}

#[test]
fn spare_time_counts_working_days_and_leaves_milestones_out() {
    let spare = schedule(&plan(), &links(), &company(), LinkedMoves::IfNeeded).spare_days();
    let expected = SPARE;
    for (id, days) in expected {
        assert_eq!(spare.get(&id), Some(&days), "{id}");
    }
    assert_eq!(spare.get(&BETA), None);
    assert_eq!(spare.len(), plan().len() - 1);
}

/// Unfinished tasks only: the design names finished ones "Done".
const SPARE: [(u32, i32); 9] = [
    (102, 12),
    (103, 11),
    (105, 0),
    (106, 4),
    (101, 10),
    (109, 3),
    (107, 10),
    (108, 0),
    (111, 0),
];

#[test]
fn a_calendar_skips_days_off_and_survives_a_week_with_none() {
    let company = company();
    assert!(company.works(date(2026, 12, 24)));
    assert!(!company.works(date(2026, 12, 25)));
    assert!(!company.works(date(2026, 12, 26)));
    assert_eq!(company.step(date(2026, 12, 24), 1), date(2026, 12, 28));
    assert_eq!(company.step(date(2026, 12, 28), -1), date(2026, 12, 24));
    assert_eq!(company.length(span(54, 67)), 8);
    let sunday_to_thursday = Calendar::new([true, true, true, true, false, false, true], []);
    assert!(sunday_to_thursday.works(date(2026, 12, 27)));
    assert!(!sunday_to_thursday.works(date(2026, 12, 25)));
    assert_eq!(Calendar::new([false; 7], []), Calendar::every_day());
}

/// Tasks 0..n with links only from a lower number to a higher one, so never a loop.
fn plans() -> impl Strategy<Value = (Vec<Planned<u32>>, Vec<Link<u32>>)> {
    let tasks = prop::collection::vec((0..60_i32, 0..15_i32, any::<bool>(), 0..10_u8), 2..12);
    tasks.prop_flat_map(|tasks| {
        let count = u32::try_from(tasks.len()).unwrap();
        let tasks: Vec<_> = (0..count)
            .zip(tasks)
            .map(|(id, (start, days, done, locked))| Planned {
                done: done && locked < 3,
                locked: locked == 9,
                ..task(id, start, start + days)
            })
            .collect();
        let rule = prop_oneof![
            Just(LinkRule::FinishStart),
            Just(LinkRule::StartStart),
            Just(LinkRule::FinishFinish),
            Just(LinkRule::StartFinish),
        ];
        let ends = (0..count, 0..count).prop_filter("a link joins two tasks", |(a, b)| a != b);
        let links = prop::collection::vec(
            (ends, rule, -LINK_OVERLAP_MAX..=LINK_GAP_MAX)
                .prop_map(|((a, b), rule, gap)| link(a.min(b), a.max(b), rule, gap)),
            0..16,
        );
        (Just(tasks), links)
    })
}

proptest! {
    /// After a move no link into a task that moved is broken, finished and locked tasks are where
    /// they were, and every task that followed keeps its working days.
    #[test]
    fn a_move_leaves_no_broken_link_behind_it(
        (tasks, links) in plans(),
        by in -30..30_i32,
        together in any::<bool>(),
    ) {
        let calendar = company();
        let moves = if together { LinkedMoves::Together } else { LinkedMoves::IfNeeded };
        let first = tasks[0];
        let changed = schedule(&tasks, &links, &calendar, moves).shift(first.id, first.span.moved(by));
        let after: HashMap<u32, Span> = changed.iter().copied().collect();
        let now: Vec<_> = tasks
            .iter()
            .map(|task| Planned { span: after.get(&task.id).copied().unwrap_or(task.span), ..*task })
            .collect();
        for (old, new) in tasks.iter().zip(&now).skip(1) {
            if old.locked || old.done {
                prop_assert_eq!(old.span, new.span);
            } else if after.contains_key(&old.id) && calendar.length(old.span) > 0 {
                prop_assert_eq!(calendar.length(old.span), calendar.length(new.span));
            }
        }
        for link in &links {
            let find = |id: u32| now.iter().find(|task| task.id == id).unwrap();
            let (before, later) = (find(link.before), find(link.after));
            if after.contains_key(&later.id) && later.id != first.id {
                prop_assert!(!calendar.broken(link, before, later), "{link:?}");
            }
        }
    }

    /// Slipping a task by its spare time never ends the project later.
    #[test]
    fn spare_time_is_safe_to_use((tasks, links) in plans(), pick in any::<prop::sample::Index>()) {
        let calendar = Calendar::every_day();
        // Start from a plan that holds, so spare time means something.
        let mut tasks: Vec<_> = tasks
            .into_iter()
            .map(|task| Planned { done: false, locked: false, ..task })
            .collect();
        for id in schedule(&tasks, &links, &calendar, LinkedMoves::IfNeeded).in_order() {
            for link in links.iter().filter(|link| link.after == id) {
                for (id, span) in schedule(&tasks, &links, &calendar, LinkedMoves::IfNeeded).settle(link) {
                    tasks.iter_mut().find(|task| task.id == id).unwrap().span = span;
                }
            }
        }
        let end = |tasks: &[Planned<u32>]| tasks.iter().map(|task| task.span.end).max();
        let task = tasks[pick.index(tasks.len())];
        let spare = schedule(&tasks, &links, &calendar, LinkedMoves::IfNeeded).spare_days()[&task.id];
        let to = task.span.moved(spare);
        let mut after = tasks.clone();
        for (id, span) in schedule(&tasks, &links, &calendar, LinkedMoves::IfNeeded).shift(task.id, to) {
            after.iter_mut().find(|task| task.id == id).unwrap().span = span;
        }
        prop_assert_eq!(end(&tasks), end(&after));
    }
}

fn issue(n: u128) -> PlanItem {
    PlanItem::Issue(IssueId::from_uuid(uuid::Uuid::from_u128(n)))
}

fn items(tasks: &[(u128, i32, i32)], links: Vec<Link<PlanItem>>) -> Schedule<PlanItem> {
    Schedule {
        tasks: tasks
            .iter()
            .map(|(id, start, end)| Planned {
                id: issue(*id),
                span: span(*start, *end),
                milestone: false,
                locked: false,
                done: false,
            })
            .collect(),
        links,
        calendar: company(),
        moves: LinkedMoves::IfNeeded,
    }
}

#[test]
fn a_task_without_dates_can_be_put_on_the_plan() {
    let plan = items(&[(1, 34, 38)], Vec::new());
    assert_eq!(
        plan.reschedule(issue(2), span(41, 45)),
        [(issue(2), span(41, 45))]
    );
}

#[test]
fn adding_a_link_moves_its_task_replaces_the_old_one_and_refuses_a_loop() {
    // Thursday to Monday: three working days.
    let after = |before, after, rule| Link {
        before: issue(before),
        after: issue(after),
        rule,
        gap: 0,
    };
    let plan = items(
        &[(1, 34, 38), (2, 34, 38)],
        vec![after(1, 2, LinkRule::StartStart)],
    );
    assert_eq!(
        plan.clone().with_link(after(1, 2, LinkRule::FinishStart)),
        Some(vec![(issue(2), span(39, 41))])
    );
    assert_eq!(plan.with_link(after(2, 1, LinkRule::FinishStart)), None);
}

#[test]
fn a_link_joins_two_things_with_a_gap_in_range() {
    for gap in [-LINK_OVERLAP_MAX, 0, LINK_GAP_MAX] {
        assert!(link(1, 2, LinkRule::FinishStart, gap).checked().is_ok());
    }
    for bad in [
        link(1, 1, LinkRule::FinishStart, 0),
        link(1, 2, LinkRule::FinishStart, -LINK_OVERLAP_MAX - 1),
        link(1, 2, LinkRule::FinishStart, LINK_GAP_MAX + 1),
    ] {
        assert_eq!(bad.checked(), Err(DomainError::InvalidLink));
    }
}

#[test]
fn the_first_milestone_with_work_past_it_is_the_one_to_look_at() {
    let task = |n: u128| IssueId::from_uuid(uuid::Uuid::from_u128(n));
    let goal = |n: u128| MilestoneId::from_uuid(uuid::Uuid::from_u128(n));
    let milestones = [(goal(1), day(20)), (goal(2), day(10)), (goal(3), day(5))];
    let tasks = [
        (task(1), goal(1), day(30)),
        (task(2), goal(2), day(12)),
        (task(3), goal(2), day(15)),
        // On its day is in time.
        (task(4), goal(2), day(10)),
        (task(5), goal(3), day(5)),
    ];
    let over = first_overrun(&milestones, &tasks);
    assert_eq!(
        over,
        Some(Overrun {
            milestone: goal(2),
            task: task(3),
            ends: day(15),
            count: 2,
        })
    );
    assert_eq!(first_overrun(&milestones, &tasks[3..]), None);
}

/// Day by day, as anyone would count it.
fn walked(calendar: &Calendar, from: Day, count: i32) -> Day {
    let one = if count < 0 { -1 } else { 1 };
    let working = |mut day: Day| {
        while !calendar.works(day) {
            day = day.plus(one);
        }
        day
    };
    (0..count.unsigned_abs()).fold(working(from), |day, _| working(day.plus(one)))
}

proptest! {
    #[test]
    fn working_days_are_counted_as_if_walked(
        week in any::<[bool; 7]>(),
        off in prop::collection::vec(-60_i32..60, 0..40),
        from in -50_i32..50,
        count in -40_i32..40,
        to in -50_i32..50,
    ) {
        let calendar = Calendar::new(week, off.into_iter().map(day));
        prop_assert_eq!(calendar.step(day(from), count), walked(&calendar, day(from), count));
        let near = Calendar::new(week, [Day::from_days(3), Day::from_days(-4)]);
        let zero = Day::from_days(from);
        prop_assert_eq!(near.step(zero, count), walked(&near, zero, count));
        let worked = |range: std::ops::Range<i32>| {
            i32::try_from(range.filter(|n| calendar.works(day(*n))).count()).unwrap()
        };
        let passed = if from <= to {
            worked(from + 1..to + 1)
        } else {
            -worked(to..from)
        };
        prop_assert_eq!(calendar.between(day(from), day(to)), passed);
    }
}

#[test]
fn a_chain_of_tasks_that_last_centuries_is_moved_at_once_and_ends() {
    let (start, end) = (date(1900, 1, 1), date(2999, 12, 31));
    let chain = 6_000;
    let tasks = (0..chain)
        .map(|id| Planned {
            span: Span { start, end },
            ..task(id, 0, 0)
        })
        .collect();
    let links = (1..chain)
        .map(|id| link(id - 1, id, LinkRule::FinishStart, 0))
        .collect();
    let plan = Schedule {
        tasks,
        links,
        calendar: company(),
        moves: LinkedMoves::IfNeeded,
    };
    let began = std::time::Instant::now();
    let moved = plan.shift(0, Span { start, end });
    assert_eq!(moved.len(), chain as usize);
    assert!(!plan.loops(0, chain - 1));
    assert!(began.elapsed().as_secs() < 3, "{:?}", began.elapsed());
}
