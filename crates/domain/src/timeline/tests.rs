use proptest::prelude::*;
use uuid::Uuid;

use super::*;

const HOUR: i64 = 3_600_000;

fn state(n: u8) -> WorkflowStateId {
    WorkflowStateId::from_uuid(Uuid::from_u128(u128::from(n) + 1))
}

/// States 0..=4 are backlog, todo, in progress, done, canceled.
fn category(id: WorkflowStateId) -> Option<StatusCategory> {
    use StatusCategory::{Backlog, Canceled, Done, InProgress, Todo};
    (0..5)
        .find(|n| state(*n) == id)
        .map(|n| [Backlog, Todo, InProgress, Done, Canceled][usize::from(n)])
}

fn facts(state_n: u8) -> Facts {
    Facts {
        state: state(state_n),
        archived: false,
        cycle: None,
        estimate: None,
    }
}

fn now(created_ms: i64, state_n: u8) -> IssueNow {
    IssueNow {
        created_ms,
        facts: facts(state_n),
    }
}

/// Everything `rewind` shows for each end, as (end, issue, facts).
fn seen(issues: &[IssueNow], changes: &[Rewind], ends: &[i64]) -> Vec<(usize, usize, Facts)> {
    let mut seen = Vec::new();
    rewind(issues, changes, ends, |end, issue, facts| {
        seen.push((end, issue, *facts));
    });
    seen.sort_by_key(|(end, issue, _)| (*end, *issue));
    seen
}

#[test]
fn rewinding_undoes_changes_made_after_the_instant() {
    // Issue 0: created at 0 in todo, moved to in progress at 10h, archived at 20h.
    // Issue 1: created at 15h.
    let issues = [
        IssueNow {
            created_ms: 0,
            facts: Facts {
                archived: true,
                ..facts(2)
            },
        },
        now(15 * HOUR, 1),
    ];
    let changes = [
        Rewind {
            issue: 0,
            at_ms: 20 * HOUR,
            was: Was::Archived(false),
        },
        Rewind {
            issue: 0,
            at_ms: 10 * HOUR,
            was: Was::State(state(1)),
        },
    ];
    let ends = [5 * HOUR, 10 * HOUR, 16 * HOUR, 30 * HOUR];
    assert_eq!(
        seen(&issues, &changes, &ends),
        [
            (0, 0, facts(1)),
            (1, 0, facts(1)),
            (2, 0, facts(2)),
            (2, 1, facts(1)),
            (
                3,
                0,
                Facts {
                    archived: true,
                    ..facts(2)
                }
            ),
            (3, 1, facts(1)),
        ],
        "a change exactly at the instant belongs to the next day; issue 1 is absent before it exists"
    );
}

#[test]
fn rewinding_puts_back_cycle_and_estimate() {
    let cycle = CycleId::from_uuid(Uuid::from_u128(99));
    let issues = [IssueNow {
        created_ms: 0,
        facts: Facts {
            cycle: Some(cycle),
            estimate: Some(5),
            ..facts(1)
        },
    }];
    let changes = [
        Rewind {
            issue: 0,
            at_ms: 3 * HOUR,
            was: Was::Estimate(Some(3)),
        },
        Rewind {
            issue: 0,
            at_ms: 2 * HOUR,
            was: Was::Cycle(None),
        },
    ];
    let at = |ms| seen(&issues, &changes, &[ms])[0].2;
    assert_eq!((at(HOUR).cycle, at(HOUR).estimate), (None, Some(3)));
    assert_eq!(
        (at(2 * HOUR + 1).cycle, at(2 * HOUR + 1).estimate),
        (Some(cycle), Some(3))
    );
    assert_eq!(at(4 * HOUR).estimate, Some(5));
}

#[test]
fn time_in_status_sums_each_stay_inside_the_window() {
    // Issue 0: todo from 0, in progress from 10h, done from 15h.
    // Issue 1: in progress since 2h, still there at 20h.
    let issues = [now(0, 3), now(2 * HOUR, 2)];
    let changes = [
        Rewind {
            issue: 0,
            at_ms: 15 * HOUR,
            was: Was::State(state(2)),
        },
        Rewind {
            issue: 0,
            at_ms: 12 * HOUR,
            was: Was::Estimate(None),
        },
        Rewind {
            issue: 0,
            at_ms: 10 * HOUR,
            was: Was::State(state(1)),
        },
    ];
    let spent = time_in_status(&issues, &changes, (4 * HOUR, 20 * HOUR), category);
    let mut spent: Vec<_> = spent.into_iter().collect();
    spent.sort_by_key(|(state, _)| *state);
    assert_eq!(
        spent,
        [
            (state(1), (6 * HOUR, 1)),
            (state(2), (5 * HOUR + 16 * HOUR, 2)),
        ],
        "clipped at 4h; done is left out; the estimate change is no state change"
    );
}

#[test]
fn the_longest_stays_are_of_issues_still_there() {
    // Issue 0: in progress since its last move at 10h, not since the first at 5h.
    // Issue 1: in progress since it was made at 2h; its estimate changed at 12h.
    // Issue 2: made before the window and never moved: counted from its start, 1h.
    // Issue 3: archived. Issue 4: the shortest of the todo ones.
    let mut archived = now(0, 2);
    archived.facts.archived = true;
    let issues = [
        now(0, 2),
        now(2 * HOUR, 2),
        now(0, 2),
        archived,
        now(9 * HOUR, 1),
    ];
    let change = |issue, at_ms, was| Rewind { issue, at_ms, was };
    let changes = [
        change(1, 12 * HOUR, Was::Estimate(None)),
        change(0, 10 * HOUR, Was::State(state(1))),
        change(0, 5 * HOUR, Was::State(state(2))),
    ];
    let stays = |most| longest_in_status(&issues, &changes, (HOUR, 20 * HOUR), most);
    assert_eq!(
        stays(3)[&state(2)],
        [(2, 19 * HOUR), (1, 18 * HOUR), (0, 10 * HOUR)]
    );
    assert_eq!(stays(3)[&state(1)], [(4, 11 * HOUR)]);
    assert_eq!(stays(1)[&state(2)], [(2, 19 * HOUR)]);
}

#[test]
fn an_issue_made_after_the_window_spends_nothing_in_it() {
    let spent = time_in_status(&[now(30 * HOUR, 1)], &[], (0, 20 * HOUR), category);
    assert!(spent.is_empty());
}

/// An issue's life told forwards: its first state, then (gap in hours, new state or an archive
/// toggle) steps.
type Life = (u8, Vec<(i64, Option<u8>)>);

fn arb_life() -> impl Strategy<Value = Life> {
    (
        0..5_u8,
        prop::collection::vec((1..50_i64, prop::option::of(0..5_u8)), 0..8),
    )
}

/// Builds `IssueNow` and its newest-first changes from forward lives, all created at 0.
fn replay(lives: &[Life]) -> (Vec<IssueNow>, Vec<Rewind>) {
    let mut issues = Vec::new();
    let mut changes = Vec::new();
    for (index, (first, steps)) in lives.iter().enumerate() {
        let mut current = facts(*first);
        let mut at = 0;
        for (gap, step) in steps {
            at += gap * HOUR;
            if let Some(next) = step {
                changes.push(Rewind {
                    issue: index,
                    at_ms: at,
                    was: Was::State(current.state),
                });
                current.state = state(*next);
            } else {
                changes.push(Rewind {
                    issue: index,
                    at_ms: at,
                    was: Was::Archived(current.archived),
                });
                current.archived = !current.archived;
            }
        }
        issues.push(IssueNow {
            created_ms: 0,
            facts: current,
        });
    }
    changes.sort_by_key(|c| std::cmp::Reverse(c.at_ms));
    (issues, changes)
}

proptest! {
    #[test]
    fn rewinding_to_the_first_instant_gives_the_first_values(
        lives in prop::collection::vec(arb_life(), 1..6)
    ) {
        let (issues, changes) = replay(&lives);
        // Changes start at 1h, so the instant 1ms after creation sees every issue's start.
        let firsts: Vec<Facts> = seen(&issues, &changes, &[1])
            .into_iter()
            .map(|(_, _, facts)| facts)
            .collect();
        let expected: Vec<Facts> = lives.iter().map(|(first, _)| facts(*first)).collect();
        prop_assert_eq!(firsts, expected);
    }

    #[test]
    fn an_issue_spends_at_most_the_window_and_all_of_it_when_never_finished(
        life in arb_life(),
        from in 0..100_i64,
        len in 1..400_i64,
    ) {
        let (issues, changes) = replay(std::slice::from_ref(&life));
        let window = (from * HOUR, (from + len) * HOUR);
        let spent: i64 = time_in_status(&issues, &changes, window, category)
            .values()
            .map(|(ms, _)| ms)
            .sum();
        prop_assert!(spent <= len * HOUR);
        let mut states = std::iter::once(life.0).chain(life.1.iter().filter_map(|(_, s)| *s));
        if !states.any(|s| s >= 3) {
            prop_assert_eq!(spent, len * HOUR);
        }
    }
}

#[test]
fn reopened_work_counts_both_stays_and_the_issue_once() {
    // Todo from 0, done at 4h, reopened to todo at 6h, now 10h: 4h + 4h in todo.
    let issues = [now(0, 1)];
    let changes = [
        Rewind {
            issue: 0,
            at_ms: 6 * HOUR,
            was: Was::State(state(3)),
        },
        Rewind {
            issue: 0,
            at_ms: 4 * HOUR,
            was: Was::State(state(1)),
        },
    ];
    let spent = time_in_status(&issues, &changes, (0, 10 * HOUR), category);
    assert_eq!(spent.get(&state(1)), Some(&(8 * HOUR, 1)));
    assert_eq!(
        spent.get(&state(3)),
        None,
        "done has no end, so it is left out"
    );
}
