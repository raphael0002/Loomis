use super::work_left;

#[test]
fn the_work_left_is_told_in_sprints() {
    assert_eq!(
        work_left(36, Some(31)).as_deref(),
        Some("2 sprints of work")
    );
    assert_eq!(work_left(9, Some(31)).as_deref(), Some("1 sprint of work"));
    assert_eq!(work_left(0, Some(31)), None, "nothing to do");
    assert_eq!(work_left(36, None), None, "no sprint has ended");
}
