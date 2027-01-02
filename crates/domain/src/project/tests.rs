use proptest::prelude::*;

use super::*;

#[test]
fn keys_are_two_to_ten_capitals_or_digits_starting_with_a_letter() {
    for good in ["WEB", "AB", "A1", "ABCDEFGHIJ", "Q3PLAN"] {
        assert!(valid_key(good), "{good}");
    }
    for bad in ["", "A", "web", "1AB", "ABCDEFGHIJK", "AB-C", "ÄB", "A B"] {
        assert!(!valid_key(bad), "{bad}");
    }
}

#[test]
fn suggested_keys_come_from_the_name() {
    assert_eq!(suggest_key("Website").as_deref(), Some("WEB"));
    assert_eq!(suggest_key("Mobile app").as_deref(), Some("MA"));
    assert_eq!(
        suggest_key("Customer Support Portal").as_deref(),
        Some("CSP")
    );
    assert_eq!(suggest_key("q3 2027 plan").as_deref(), Some("Q2P"));
    assert_eq!(suggest_key("X").as_deref(), Some("XX"));
    assert_eq!(suggest_key("नेपाली"), None);
    assert_eq!(suggest_key("  "), None);
    assert_eq!(suggest_key("2027"), None);
}

proptest! {
    #[test]
    fn a_suggested_key_is_always_valid(name in "\\PC{0,40}") {
        if let Some(key) = suggest_key(&name) {
            prop_assert!(valid_key(&key), "{name:?} -> {key}");
        }
    }
}

mod health {
    use crate::{Day, Health, health};

    /// Oct 30 2026 to Jan 8 2027, as in the design's Main page.
    fn dates() -> (Day, Day) {
        let start = Day::from_ymd(2026, 10, 30).unwrap();
        (start, start.plus(70))
    }

    #[test]
    fn the_designs_project_is_on_track() {
        // Dec 11: 60 % of the days gone, 18 of 35 leaf issues done (51 %), within 10 points.
        let (start, target) = dates();
        assert_eq!(
            health(Some(start), Some(target), start.plus(42), 18, 35),
            Some(Health::OnTrack)
        );
    }

    #[test]
    fn more_than_ten_points_behind_is_at_risk() {
        let (start, target) = dates();
        // 60 % gone, 17 of 35 (48 %) done: 12 points behind.
        assert_eq!(
            health(Some(start), Some(target), start.plus(42), 17, 35),
            Some(Health::AtRisk)
        );
        // Exactly 10 points behind is still on track: 50 % done at 60 % gone.
        assert_eq!(
            health(Some(start), Some(target), start.plus(42), 5, 10),
            Some(Health::OnTrack)
        );
    }

    #[test]
    fn past_the_end_with_open_work_is_off_track() {
        let (start, target) = dates();
        assert_eq!(
            health(Some(start), Some(target), target.plus(1), 34, 35),
            Some(Health::OffTrack)
        );
        assert_eq!(
            health(Some(start), Some(target), target.plus(1), 35, 35),
            Some(Health::OnTrack),
            "all done is on track whenever"
        );
        assert_eq!(
            health(Some(start), Some(target), target, 0, 35),
            Some(Health::AtRisk),
            "the last day is not past the end"
        );
    }

    #[test]
    fn before_the_start_nothing_is_behind() {
        let (start, target) = dates();
        assert_eq!(
            health(Some(start), Some(target), start.plus(-5), 0, 35),
            Some(Health::OnTrack)
        );
    }

    #[test]
    fn no_dates_or_no_work_has_no_health() {
        let (start, target) = dates();
        let today = start.plus(10);
        assert_eq!(health(None, Some(target), today, 1, 2), None);
        assert_eq!(health(Some(start), None, today, 1, 2), None);
        assert_eq!(
            health(Some(target), Some(start), today, 1, 2),
            None,
            "end before start"
        );
        assert_eq!(
            health(Some(start), Some(start), today, 1, 2),
            None,
            "no days"
        );
        assert_eq!(health(Some(start), Some(target), today, 0, 0), None);
    }
}

mod leaves {
    use crate::{IssueId, StatusCategory, leaf_progress};
    use uuid::Uuid;

    fn id(n: u128) -> IssueId {
        IssueId::from_uuid(Uuid::from_u128(n))
    }

    #[test]
    fn a_parent_counts_through_its_sub_issues_and_canceled_work_drops_out() {
        let issues = [
            (id(1), None, StatusCategory::InProgress),
            (id(2), Some(id(1)), StatusCategory::Done),
            (id(3), Some(id(1)), StatusCategory::Todo),
            (id(4), None, StatusCategory::Done),
            (id(5), None, StatusCategory::Canceled),
            (id(6), Some(id(3)), StatusCategory::Done),
        ];
        // Leaves: 2 (done), 4 (done), 5 (canceled, not counted), 6 (done).
        assert_eq!(leaf_progress(&issues), (3, 3));
        assert_eq!(leaf_progress(&[]), (0, 0));
    }
}

mod names_and_health {
    use crate::{DomainError, Health, project_name, shown_health};

    #[test]
    fn a_project_name_is_trimmed_and_one_to_a_hundred_characters() {
        assert_eq!(project_name("  Website "), Ok("Website"));
        assert_eq!(project_name("   "), Err(DomainError::EmptyName));
        assert_eq!(
            project_name(&"é".repeat(100)),
            Ok("é".repeat(100).as_str()),
            "characters, not bytes"
        );
        assert_eq!(
            project_name(&"x".repeat(101)),
            Err(DomainError::NameTooLong)
        );
    }

    #[test]
    fn health_set_by_a_person_wins_until_it_is_cleared() {
        let worked_out = Some(Health::OnTrack);
        assert_eq!(
            shown_health(Some(Health::OffTrack), worked_out),
            Some(Health::OffTrack)
        );
        assert_eq!(shown_health(None, worked_out), worked_out);
        assert_eq!(
            shown_health(Some(Health::AtRisk), None),
            Some(Health::AtRisk),
            "a project with no dates can have one too"
        );
        assert_eq!(shown_health(None, None), None);
    }
}
