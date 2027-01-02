use domain::{CycleId, WorkflowStateId};
use uuid::Uuid;

use super::{Was, was};

#[test]
fn every_stored_old_value_reads_back() {
    let id = Uuid::from_u128(7);
    let text = id.to_string();
    assert_eq!(
        was("state", Some(&text)),
        Some(Was::State(WorkflowStateId::from_uuid(id)))
    );
    assert_eq!(was("archived", Some("true")), Some(Was::Archived(true)));
    assert_eq!(was("archived", Some("false")), Some(Was::Archived(false)));
    assert_eq!(was("cycle", None), Some(Was::Cycle(None)));
    assert_eq!(
        was("cycle", Some(&text)),
        Some(Was::Cycle(Some(CycleId::from_uuid(id))))
    );
    assert_eq!(was("estimate", None), Some(Was::Estimate(None)));
    assert_eq!(was("estimate", Some("8")), Some(Was::Estimate(Some(8))));
}

#[test]
fn values_that_do_not_parse_are_none() {
    assert_eq!(was("state", None), None, "a state is never empty");
    assert_eq!(was("state", Some("todo")), None);
    assert_eq!(was("archived", Some("yes")), None);
    assert_eq!(was("estimate", Some("-1")), None);
    assert_eq!(was("estimate", Some("70000")), None);
    assert_eq!(was("title", Some("x")), None, "only replayed fields");
}
