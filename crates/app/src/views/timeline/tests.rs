use domain::{IssueId, LinkRule};
use uuid::Uuid;

use super::{drag::linked, links, *};

fn id(n: u128) -> IssueId {
    IssueId::from_uuid(Uuid::from_u128(n))
}

fn task(n: u128) -> PlanItem {
    PlanItem::Issue(id(n))
}

fn view(day: f32) -> View {
    let today = Day::from_ymd(2026, 12, 11).unwrap();
    View {
        today,
        first: today.plus(-BEFORE),
        end: today.plus(AFTER),
        left: 0.,
        day,
        width: 880.,
        side: SIDE,
    }
}

#[test]
fn the_outline_puts_sub_issues_under_their_parent_in_order() {
    let items = [
        (id(1), None, 3),
        (id(2), Some(id(1)), 5),
        (id(3), None, 1),
        (id(4), Some(id(1)), 4),
        (id(5), Some(id(4)), 9),
        // Its parent is not shown: a root.
        (id(6), Some(id(99)), 2),
    ];
    assert_eq!(
        plan::outline(&items),
        [(2, 0), (5, 0), (0, 0), (3, 1), (4, 2), (1, 1)]
    );
}

#[test]
fn a_parent_loop_still_lists_every_issue_once() {
    let items = [
        (id(1), Some(id(2)), 1),
        (id(2), Some(id(1)), 2),
        (id(3), None, 3),
    ];
    let mut listed: Vec<usize> = plan::outline(&items)
        .into_iter()
        .map(|(at, _)| at)
        .collect();
    listed.sort_unstable();
    assert_eq!(listed, [0, 1, 2]);
}

#[test]
fn today_opens_at_thirty_percent_of_the_chart() {
    let mut view = view(44.);
    view.centre();
    assert!((view.x(view.today) - 880. * 0.3).abs() < 0.01);
}

#[test]
fn the_chart_scrolls_no_further_than_its_days() {
    let mut view = view(44.);
    view.scroll_to(-400.);
    assert!(
        (view.x(view.first)).abs() < 0.01,
        "the first day is at the edge"
    );
    view.scroll_to(400.);
    assert!((view.x(view.end) - view.width).abs() < 0.01);
}

#[test]
fn a_bar_covers_both_its_days() {
    let view = view(44.);
    let span = Span {
        start: view.today,
        end: view.today.plus(2),
    };
    assert_eq!(view.bar(span), (0., 132.));
}

#[test]
fn what_leads_to_a_task_is_found_along_every_link() {
    let link = |before, after| domain::Link {
        before: task(before),
        after: task(after),
        rule: LinkRule::FinishStart,
        gap: 0,
    };
    let all = [link(1, 2), link(2, 3), link(4, 3)];
    assert_eq!(
        linked(&all, task(3), true),
        HashSet::from([task(1), task(2), task(4)])
    );
    assert_eq!(
        linked(&all, task(1), false),
        HashSet::from([task(2), task(3)])
    );
}

#[test]
fn a_line_runs_between_the_lines_when_there_is_no_room_across() {
    // From one bar's end back to the start of a bar that begins earlier, one line down.
    let corners = links::route((200., 26.), Edge::End, (93., 78.), Edge::Start, ROW);
    assert_eq!(
        corners,
        [
            (200., 26.),
            (212., 26.),
            (212., 52.),
            (81., 52.),
            (81., 78.),
            (93., 78.)
        ]
    );
    assert!(links::on_line(&corners, (150., 55.)), "within 7 px of it");
    assert!(!links::on_line(&corners, (150., 65.)));
}

#[test]
fn a_link_reads_as_people_say_it() {
    assert_eq!(
        plan::sentence(LinkRule::FinishStart, "Design", "Build"),
        "Build starts after Design finishes"
    );
    assert_eq!(
        plan::sentence(LinkRule::StartFinish, "Design", "Build now"),
        "Build now finishes after Design starts"
    );
}
