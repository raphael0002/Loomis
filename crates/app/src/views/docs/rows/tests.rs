use super::*;

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.001
}

#[test]
fn an_edge_takes_its_room_from_the_column_after_it() {
    let shares = COLUMNS.map(|(.., share)| share);
    let all = seen(WIDE + 1.);
    let wider = widened(shares, &all, 0, 0.45);
    assert!(near(wider[0], 0.45) && near(wider[1], 0.08), "{wider:?}");
    assert_eq!(wider[2..], shares[2..]);
    let least = widened(shares, &all, 0, 0.99);
    assert!(near(least[1], LEAST), "{least:?}");
    assert!(near(least.iter().sum(), shares.iter().sum()));
    // Name and Added alone: Type, Owner and Size are not touched.
    let two = widened(shares, &seen(WIDE), 0, 0.5);
    assert!(near(two[0], two[4]), "{two:?}");
    assert_eq!(two[1..4], shares[1..4]);
    assert_eq!(
        widened(shares, &all, 4, 0.5),
        shares,
        "the last has no edge"
    );
}
