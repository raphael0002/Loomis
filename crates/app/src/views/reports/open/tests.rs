use super::{Report, charts};

/// The report in hand may hold money from before the right to see it was taken away.
#[test]
fn the_cost_goes_with_the_right_to_see_it() {
    let seeds: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/insights.json")).unwrap();
    let report: Report = serde_json::from_value(seeds[1]["report"].clone()).unwrap();
    assert!(report.money.is_some());
    assert_eq!(charts(&report, (None, None), (true, true)).len(), 2);
    assert_eq!(charts(&report, (None, None), (false, true)).len(), 1);
}
