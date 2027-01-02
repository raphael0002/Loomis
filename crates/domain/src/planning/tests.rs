use std::collections::HashMap;

use uuid::Uuid;

use super::*;

fn issue(n: u128) -> IssueId {
    IssueId::from_uuid(Uuid::from_u128(n))
}

#[test]
fn names_are_trimmed_and_bounded() {
    assert_eq!(label_name("  bug "), Ok("bug"));
    assert_eq!(label_name("   "), Err(DomainError::EmptyName));
    assert_eq!(label_name(&"x".repeat(41)), Err(DomainError::NameTooLong));
    assert_eq!(label_name(&"é".repeat(40)), Ok("é".repeat(40).as_str()));
    assert_eq!(milestone_name(&"m".repeat(80)), Ok("m".repeat(80).as_str()));
    assert_eq!(
        milestone_name(&"m".repeat(81)),
        Err(DomainError::NameTooLong)
    );
}

#[test]
fn colours_are_six_hex_digits() {
    assert_eq!(label_color("#5E6AD2"), Ok("#5E6AD2"));
    for bad in ["5E6AD2", "#5E6AD", "#5E6AD2F", "#GGGGGG", ""] {
        assert_eq!(label_color(bad), Err(DomainError::InvalidColor), "{bad}");
    }
}

#[test]
fn labels_dedupe_sort_and_cap() {
    assert_eq!(issue_labels(&[3, 1, 3, 2]), Ok(vec![1, 2, 3]));
    let twenty: Vec<u32> = (0..20).collect();
    assert_eq!(issue_labels(&twenty).map(|l| l.len()), Ok(20));
    let more: Vec<u32> = (0..21).collect();
    assert_eq!(issue_labels(&more), Err(DomainError::TooManyLabels));
    assert_eq!(estimate(1000), Ok(1000));
    assert_eq!(estimate(1001), Err(DomainError::EstimateTooLarge));
}

#[test]
fn a_parent_may_not_be_the_issue_or_below_it() {
    // 1 ← 2 ← 3 (3's parent is 2, 2's parent is 1); 4 stands alone.
    let parents: HashMap<IssueId, IssueId> = [(issue(2), issue(1)), (issue(3), issue(2))].into();
    let parent_of = |id: IssueId| parents.get(&id).copied();
    assert!(creates_cycle(issue(1), issue(1), parent_of), "itself");
    assert!(creates_cycle(issue(1), issue(3), parent_of), "a grandchild");
    assert!(creates_cycle(issue(2), issue(3), parent_of), "a child");
    assert!(
        !creates_cycle(issue(3), issue(1), parent_of),
        "an ancestor is fine"
    );
    assert!(!creates_cycle(issue(4), issue(3), parent_of));
    let looped: HashMap<IssueId, IssueId> = [(issue(5), issue(6)), (issue(6), issue(5))].into();
    assert!(
        creates_cycle(issue(7), issue(5), |id| looped.get(&id).copied()),
        "a stored loop"
    );
}

#[test]
fn attachment_names_lose_paths_and_header_breakers() {
    assert_eq!(attachment_name("C:\\Users\\a\\report.pdf"), "report.pdf");
    assert_eq!(attachment_name("../../etc/passwd"), "passwd");
    assert_eq!(attachment_name("a\"b;c\r\n.txt"), "abc.txt");
    assert_eq!(attachment_name(".."), "file");
    assert_eq!(attachment_name("   "), "file");
    assert_eq!(
        attachment_name(&"n".repeat(300)).chars().count(),
        ATTACHMENT_NAME_MAX
    );
}

#[test]
fn mime_types_keep_only_a_clean_essence() {
    assert_eq!(attachment_mime(Some("image/PNG")), "image/png");
    assert_eq!(
        attachment_mime(Some("text/plain; charset=utf-8")),
        "text/plain"
    );
    for bad in [
        None,
        Some(""),
        Some("text"),
        Some("text/"),
        Some("a/b c"),
        Some("a/b\r\nX: y"),
    ] {
        assert_eq!(attachment_mime(bad), "application/octet-stream", "{bad:?}");
    }
}

#[test]
fn a_work_week_needs_a_working_day_and_a_sane_day_length() {
    let weekdays = [true, true, true, true, true, false, false];
    for minutes in [60, 480, 24 * 60] {
        assert_eq!(check_work_week(weekdays, minutes), Ok(()));
    }
    for minutes in [0, 59, 24 * 60 + 1] {
        assert_eq!(
            check_work_week(weekdays, minutes),
            Err(DomainError::InvalidWeek)
        );
    }
    assert_eq!(
        check_work_week([false; 7], 480),
        Err(DomainError::InvalidWeek)
    );
    assert_eq!(day_off_name("  Christmas Day "), Ok("Christmas Day"));
    assert_eq!(day_off_name("  "), Err(DomainError::EmptyName));
}

#[test]
fn a_milestone_is_reached_by_its_tasks_and_a_release_by_going_out() {
    let [before, today, after] = [9, 10, 11].map(Day::from_days);
    let goal = |target, work| milestone_reach(MilestoneKind::Goal, (target, None), work, today);
    assert_eq!(goal(Some(before), (1, 2)), Reach::Late);
    assert_eq!(
        goal(Some(today), (1, 2)),
        Reach::Upcoming,
        "today still counts"
    );
    assert_eq!(goal(None, (0, 0)), Reach::Undated);
    assert_eq!(goal(Some(before), (2, 2)), Reach::Reached);
    assert_eq!(
        goal(Some(after), (0, 0)),
        Reach::Upcoming,
        "an empty one is not done"
    );
    let release =
        |target, out| milestone_reach(MilestoneKind::Release, (target, out), (2, 2), today);
    assert_eq!(
        release(Some(after), None),
        Reach::Upcoming,
        "ready, not out"
    );
    assert_eq!(release(Some(before), None), Reach::Late);
    assert_eq!(release(None, Some(before)), Reach::Reached);
}

#[test]
fn a_milestones_description_is_one_short_line() {
    assert_eq!(
        milestone_about("  Beta \n for all ").unwrap(),
        "Beta for all"
    );
    assert_eq!(milestone_about(" ").unwrap(), "");
    assert_eq!(
        milestone_about(&"a".repeat(281)),
        Err(DomainError::NameTooLong)
    );
}
