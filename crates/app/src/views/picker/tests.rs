use super::matches;

const NAMES: [&str; 5] = ["Backlog", "Todo", "In Progress", "In Review", "Done"];

#[test]
fn an_empty_query_keeps_every_option_in_order() {
    assert_eq!(matches(&NAMES, ""), vec![0, 1, 2, 3, 4]);
    assert_eq!(matches(&NAMES, "   "), vec![0, 1, 2, 3, 4]);
}

#[test]
fn prefix_matches_come_before_substring_matches() {
    // "do": "Done" starts with it; "Todo" only contains it.
    assert_eq!(matches(&NAMES, "do"), vec![4, 1]);
}

#[test]
fn matching_ignores_case_and_surrounding_space() {
    assert_eq!(matches(&NAMES, "  IN r "), vec![3]);
    assert_eq!(matches(&NAMES, "in"), vec![2, 3]);
}

#[test]
fn no_match_is_empty() {
    assert_eq!(matches(&NAMES, "zz"), Vec::<usize>::new());
}
