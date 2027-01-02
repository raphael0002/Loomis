use domain::{IssueId, SortKey, place};
use uuid::Uuid;

fn ids(n: usize) -> Vec<IssueId> {
    (0..n).map(|_| IssueId::from_uuid(Uuid::now_v7())).collect()
}

/// The order after moving `moving` to `key`, as the board sorts: by key, then id.
fn order_after(column: &[(IssueId, SortKey)], moving: IssueId, key: SortKey) -> Vec<IssueId> {
    let mut rows: Vec<(SortKey, IssueId)> = column
        .iter()
        .filter(|(id, _)| *id != moving)
        .map(|(id, k)| (k.clone(), *id))
        .collect();
    rows.push((key, moving));
    rows.sort();
    rows.into_iter().map(|(_, id)| id).collect()
}

fn column(ids: &[IssueId]) -> Vec<(IssueId, SortKey)> {
    ids.iter()
        .copied()
        .zip(SortKey::spread(ids.len()).unwrap())
        .collect()
}

fn borrowed(column: &[(IssueId, SortKey)]) -> Vec<(IssueId, &SortKey)> {
    column.iter().map(|(id, key)| (*id, key)).collect()
}

#[test]
fn a_card_from_another_column_lands_at_the_slot() {
    let cards = ids(4);
    let col = column(&cards[..3]);
    let stranger = cards[3];
    for at in 0..=3 {
        let key = place(&borrowed(&col), stranger, at).unwrap();
        let order = order_after(&col, stranger, key);
        assert_eq!(order[at], stranger, "slot {at}: {order:?}");
    }
}

#[test]
fn a_card_moves_within_its_column() {
    let cards = ids(4);
    let col = column(&cards);
    // Slots count the card itself, as drawn: slot 4 is below the last card.
    let key = place(&borrowed(&col), cards[0], 4).unwrap();
    assert_eq!(
        order_after(&col, cards[0], key),
        [cards[1], cards[2], cards[3], cards[0]]
    );
    let key = place(&borrowed(&col), cards[3], 1).unwrap();
    assert_eq!(
        order_after(&col, cards[3], key),
        [cards[0], cards[3], cards[1], cards[2]]
    );
}

#[test]
fn dropping_a_card_where_it_is_writes_nothing() {
    let cards = ids(3);
    let col = column(&cards);
    // Just above itself or just below itself is the same place.
    assert_eq!(place(&borrowed(&col), cards[1], 1), None);
    assert_eq!(place(&borrowed(&col), cards[1], 2), None);
}

#[test]
fn an_empty_column_takes_a_card() {
    let card = ids(1)[0];
    assert!(place(&[], card, 0).is_some());
}

#[test]
fn equal_keys_from_two_clients_still_take_a_card() {
    let cards = ids(3);
    let tie = SortKey::spread(1).unwrap().remove(0);
    let col = vec![(cards[0], tie.clone()), (cards[1], tie)];
    let key = place(&borrowed(&col), cards[2], 1).unwrap();
    // It cannot go between two equal keys; it lands right after them.
    assert_eq!(order_after(&col, cards[2], key)[2], cards[2]);
}

#[test]
fn a_slot_past_the_end_means_the_end() {
    let cards = ids(3);
    let col = column(&cards[..2]);
    let key = place(&borrowed(&col), cards[2], 99).unwrap();
    assert_eq!(order_after(&col, cards[2], key)[2], cards[2]);
}

#[test]
fn the_last_card_one_slot_lower_is_the_same_place() {
    let cards = ids(3);
    let col = column(&cards);
    assert_eq!(place(&borrowed(&col), cards[2], 3), None);
    assert_eq!(place(&borrowed(&col), cards[2], 4), None);
}

#[test]
fn a_card_tied_with_its_neighbour_still_moves() {
    let cards = ids(3);
    let keys = SortKey::spread(2).unwrap();
    // cards[0] and cards[1] share a key; cards[1] moves below cards[2].
    let col = vec![
        (cards[0], keys[0].clone()),
        (cards[1], keys[0].clone()),
        (cards[2], keys[1].clone()),
    ];
    let key = place(&borrowed(&col), cards[1], 3).unwrap();
    assert_eq!(order_after(&col, cards[1], key)[2], cards[1]);
}

#[test]
fn a_card_summary_is_the_first_text_line_without_markdown_markers() {
    assert_eq!(super::summary("").as_deref(), None);
    assert_eq!(super::summary("\n  \n").as_deref(), None);
    assert_eq!(super::summary("## Goal\nShip it").as_deref(), Some("Goal"));
    assert_eq!(
        super::summary("\n- [x] first\n- second").as_deref(),
        Some("[x] first")
    );
    assert_eq!(super::summary(&"a".repeat(300)).map(|s| s.len()), Some(160));
}
