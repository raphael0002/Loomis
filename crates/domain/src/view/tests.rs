use std::{
    cmp::Ordering,
    sync::atomic::{AtomicU64, Ordering as Atomic},
};

use proptest::prelude::*;
use uuid::Uuid;

use super::*;
use crate::{
    DomainError, IssueId, IssueType, MilestoneId, Priority, SortKey, UserId, WorkflowStateId,
};

/// A fresh id each call, increasing.
fn next() -> Uuid {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    Uuid::from_u128(u128::from(NEXT.fetch_add(1, Atomic::Relaxed)))
}

fn state() -> WorkflowStateId {
    WorkflowStateId::from_uuid(next())
}

fn user() -> UserId {
    UserId::from_uuid(next())
}

fn facets(state: WorkflowStateId) -> Facets {
    Facets {
        state,
        priority: Priority::High,
        assignee: None,
        issue_type: IssueType::Bug,
        milestone: None,
        release: None,
    }
}

const PRIORITIES: [Priority; 5] = [
    Priority::None,
    Priority::Urgent,
    Priority::High,
    Priority::Medium,
    Priority::Low,
];
const TYPES: [IssueType; 4] = [
    IssueType::Task,
    IssueType::Bug,
    IssueType::Feature,
    IssueType::Improvement,
];

proptest! {
    #[test]
    fn an_empty_filter_matches_every_issue(
        priority in 0..5_usize,
        kind in 0..4_usize,
        assigned in any::<bool>(),
    ) {
        let issue = Facets {
            state: state(),
            priority: PRIORITIES[priority],
            assignee: assigned.then(user),
            issue_type: TYPES[kind],
            milestone: Some(MilestoneId::from_uuid(next())),
            release: None,
        };
        prop_assert!(Filter::default().matches(&issue));
    }
}

#[test]
fn each_facet_narrows_and_facets_combine() {
    let todo = state();
    let issue = facets(todo);
    let by_state = Filter {
        states: vec![todo],
        ..Filter::default()
    };
    assert!(by_state.matches(&issue));
    assert!(!by_state.matches(&facets(state())));

    let urgent_or_high = Filter {
        priorities: vec![Priority::Urgent, Priority::High],
        ..Filter::default()
    };
    assert!(urgent_or_high.matches(&issue));
    let low = Filter {
        priorities: vec![Priority::Low],
        ..Filter::default()
    };
    assert!(!low.matches(&issue));

    let features = Filter {
        types: vec![IssueType::Feature],
        ..Filter::default()
    };
    assert!(!features.matches(&issue));

    // Facets combine with AND; options within one facet with OR.
    let both = Filter {
        states: vec![todo],
        types: vec![IssueType::Feature],
        ..Filter::default()
    };
    assert!(!both.matches(&issue));
}

#[test]
fn no_assignee_is_an_option_of_its_own() {
    let ada = user();
    let nobody = Filter {
        assignees: vec![None],
        ..Filter::default()
    };
    let mut issue = facets(state());
    assert!(nobody.matches(&issue));
    issue.assignee = Some(ada);
    assert!(!nobody.matches(&issue));
    let ada_or_nobody = Filter {
        assignees: vec![None, Some(ada)],
        ..Filter::default()
    };
    assert!(ada_or_nobody.matches(&issue));
}

#[test]
fn a_filter_holds_at_most_200_options_per_facet() {
    let mut filter = Filter {
        states: (0..FILTER_MAX).map(|_| state()).collect(),
        ..Filter::default()
    };
    assert_eq!(filter.validate(), Ok(()));
    filter.states.push(state());
    assert_eq!(filter.validate(), Err(DomainError::FilterTooLarge));
    let assignees = Filter {
        assignees: (0..=FILTER_MAX).map(|_| Some(user())).collect(),
        ..Filter::default()
    };
    assert_eq!(assignees.validate(), Err(DomainError::FilterTooLarge));
}

struct Issue {
    id: IssueId,
    sort_key: SortKey,
    priority: Priority,
    number: u32,
}

fn issues() -> Vec<Issue> {
    let keys = SortKey::spread(5).unwrap();
    [
        (Priority::None, 3),
        (Priority::Low, 1),
        (Priority::Urgent, 5),
        (Priority::High, 0),
        (Priority::Urgent, 2),
    ]
    .into_iter()
    .zip(keys)
    .map(|((priority, number), sort_key)| Issue {
        id: IssueId::from_uuid(next()),
        sort_key,
        priority,
        number,
    })
    .collect()
}

fn ranked(issue: &Issue) -> Ranked<'_> {
    Ranked {
        id: issue.id,
        sort_key: &issue.sort_key,
        priority: issue.priority,
        number: issue.number,
    }
}

fn sorted(order: Order) -> Vec<usize> {
    let all = issues();
    let mut at: Vec<usize> = (0..all.len()).collect();
    at.sort_by(|a, b| order.compare(&ranked(&all[*a]), &ranked(&all[*b])));
    at
}

#[test]
fn manual_order_follows_the_sort_key() {
    assert_eq!(sorted(Order::Manual), [0, 1, 2, 3, 4]);
}

#[test]
fn priority_order_puts_urgent_first_and_no_priority_last() {
    // Two urgent issues keep their manual order.
    assert_eq!(sorted(Order::Priority), [2, 4, 3, 1, 0]);
}

#[test]
fn newest_order_puts_unconfirmed_issues_first() {
    // Number 0 is not confirmed yet: it is the newest.
    assert_eq!(sorted(Order::Newest), [3, 2, 0, 4, 1]);
}

#[test]
fn equal_keys_fall_back_to_the_id() {
    let key = SortKey::spread(1).unwrap().remove(0);
    let first = IssueId::from_uuid(next());
    let second = IssueId::from_uuid(next());
    let a = Ranked {
        id: first,
        sort_key: &key,
        priority: Priority::None,
        number: 1,
    };
    let b = Ranked { id: second, ..a };
    assert_eq!(Order::Manual.compare(&a, &b), Ordering::Less);
    assert_eq!(Order::Manual.compare(&b, &a), Ordering::Greater);
}

#[test]
fn a_view_name_is_trimmed_and_between_one_and_80_characters() {
    assert_eq!(view_name("  My bugs "), Ok("My bugs"));
    assert_eq!(view_name("   "), Err(DomainError::EmptyViewName));
    assert_eq!(view_name(&"é".repeat(80)).map(str::len), Ok(160));
    assert_eq!(
        view_name(&"é".repeat(81)),
        Err(DomainError::ViewNameTooLong)
    );
}

#[test]
fn milestones_and_releases_filter_apart_and_none_means_without() {
    let (beta, version) = (
        MilestoneId::from_uuid(next()),
        MilestoneId::from_uuid(next()),
    );
    let mut issue = facets(state());
    let in_beta = Filter {
        milestones: vec![Some(beta)],
        ..Filter::default()
    };
    let without_release = Filter {
        releases: vec![None],
        ..Filter::default()
    };
    assert!(!in_beta.is_empty() && !without_release.is_empty());
    assert!(!in_beta.matches(&issue));
    assert!(without_release.matches(&issue));
    (issue.milestone, issue.release) = (Some(beta), Some(version));
    assert!(in_beta.matches(&issue));
    assert!(!without_release.matches(&issue));

    let many = Filter {
        releases: vec![None; FILTER_MAX + 1],
        ..Filter::default()
    };
    assert_eq!(many.validate(), Err(DomainError::FilterTooLarge));
}
