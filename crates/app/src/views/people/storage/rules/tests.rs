use super::*;

#[test]
fn a_kind_is_switched_by_its_row_and_one_always_stays() {
    let all = FileRules::default();
    let ways = allowed(&all);
    assert!(ways.iter().all(|(_, _, holds, _)| *holds));
    let without = &ways[0].3;
    assert_eq!(without.kinds.as_ref().map(Vec::len), Some(8));
    assert!(!allowed(without)[0].2);
    assert_eq!(allowed(without)[0].3.kinds, None, "all again");
    let one = FileRules {
        kinds: Some(vec![FileKind::Pdf]),
        ..FileRules::default()
    };
    assert_eq!(allowed(&one)[1].3.kinds, one.kinds, "the last one stays");
    assert_eq!(allowed_text(&one), "PDF");
}

#[test]
fn a_value_set_elsewhere_is_among_the_choices() {
    let rules = FileRules {
        trash_days: 21,
        ..FileRules::default()
    };
    let names: Vec<_> = trash(&rules).into_iter().map(|way| way.0).collect();
    assert_eq!(
        names,
        [
            "7 days", "14 days", "21 days", "30 days", "60 days", "90 days"
        ]
    );
    assert_eq!(size(25 * MB), "25 MB");
    assert_eq!(size(5 * GB), "5 GB");
}
