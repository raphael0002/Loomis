use domain::{Day, IssueType, MilestoneId, MilestoneKind, ProjectId, SortKey};
use protocol::MilestoneRow;
use uuid::Uuid;

use super::notes;

#[test]
fn notes_list_what_is_done_under_what_it_is() {
    let row = MilestoneRow {
        id: MilestoneId::from_uuid(Uuid::now_v7()),
        project: ProjectId::from_uuid(Uuid::now_v7()),
        name: "1.2".to_owned(),
        description: "Faster everywhere".to_owned(),
        target: None,
        sort_key: SortKey::between(None, None).unwrap(),
        archived: false,
        dates_locked: false,
        kind: MilestoneKind::Release,
        released: "2027-01-05".parse::<Day>().ok(),
    };
    let task = |kind, title: &str, key: &str| (kind, title.to_owned(), key.to_owned());
    let tasks = [
        task(IssueType::Bug, "Login works again", "WEB-3"),
        task(IssueType::Feature, "Calendars", "WEB-1"),
        task(IssueType::Feature, "Releases", "WEB-2"),
    ];
    assert_eq!(
        notes(&row, &tasks),
        "# 1.2\n\nReleased January 5, 2027\n\nFaster everywhere\n\n\
         ## New\n\n- Calendars (WEB-1)\n- Releases (WEB-2)\n\n\
         ## Fixed\n\n- Login works again (WEB-3)\n"
    );
}
