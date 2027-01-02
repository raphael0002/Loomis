use super::{DAY_MS, expires, project_text};

#[test]
fn projects_are_named_then_counted() {
    assert_eq!(project_text(&[], false), "No projects");
    assert_eq!(project_text(&["Website"], false), "Website");
    assert_eq!(project_text(&["Website", "App"], false), "2 projects");
    assert_eq!(project_text(&["Website"], true), "All projects");
}

#[test]
fn an_invitation_counts_down_to_expired() {
    let left = |ms| expires(1_000 + ms, 1_000);
    assert_eq!(left(7 * DAY_MS), ("In 7 days".to_owned(), false));
    assert_eq!(left(DAY_MS), ("In 1 day".to_owned(), false));
    assert_eq!(left(DAY_MS - 1), ("Expires today".to_owned(), false));
    assert_eq!(left(0), ("Expired".to_owned(), true));
    assert_eq!(left(-DAY_MS), ("Expired".to_owned(), true));
}
