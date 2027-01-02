use domain::ProjectId;

use super::{History, Place};

#[test]
fn back_and_forward_walk_the_visits() {
    let mut history = History::default();
    assert!(!history.can_go_back());
    history.visit(Place::Home);
    history.visit(Place::Inbox);
    history.visit(Place::Inbox);
    history.visit(Place::People);
    assert_eq!(history.back(), Some(Place::Inbox));
    assert_eq!(history.back(), Some(Place::Home));
    assert_eq!(history.back(), None, "nothing before the first place");
    assert!(history.can_go_forward());
    assert_eq!(history.forward(), Some(Place::Inbox));
    // A visit after going back drops the places ahead.
    history.visit(Place::MyIssues);
    assert!(!history.can_go_forward());
    assert_eq!(history.back(), Some(Place::Inbox));
}

#[test]
fn going_back_does_not_record_a_new_visit() {
    let mut history = History::default();
    history.visit(Place::Home);
    history.visit(Place::Inbox);
    let back = history.back();
    // The window renders the place it went back to; that is not a new visit.
    history.visit(back.expect("one back"));
    assert_eq!(history.forward(), Some(Place::Inbox));
}

#[test]
fn history_is_bounded_and_forgets_gone_projects() {
    let mut history = History::default();
    let gone = ProjectId::from_uuid(uuid::Uuid::from_u128(7));
    history.visit(Place::Issues(Some(gone)));
    for _ in 0..30 {
        history.visit(Place::Home);
        history.visit(Place::Inbox);
    }
    assert_eq!(history.back.len(), super::DEPTH);
    history.visit(Place::Insights(Some(gone)));
    history.visit(Place::People);
    history.forget(
        |place| matches!(place, Place::Insights(Some(id)) | Place::Issues(Some(id)) if id == gone),
    );
    assert_eq!(
        history.back(),
        Some(Place::Inbox),
        "the gone project is skipped"
    );
}

#[test]
fn landing_elsewhere_keeps_the_places_ahead() {
    let mut history = History::default();
    history.visit(Place::Issues(None));
    history.visit(Place::Home);
    assert_eq!(history.back(), Some(Place::Issues(None)));
    // The window still had a project selected, so it showed that project's issues.
    let shown = Place::Issues(Some(ProjectId::from_uuid(uuid::Uuid::from_u128(9))));
    history.settle(shown);
    history.visit(shown);
    assert_eq!(history.forward(), Some(Place::Home), "Forward still works");
}
