use super::*;
use crate::DomainError;
use proptest::prelude::*;

fn between(a: Option<&str>, b: Option<&str>) -> Result<String, DomainError> {
    let a = a.map(str::parse::<SortKey>).transpose()?;
    let b = b.map(str::parse::<SortKey>).transpose()?;
    SortKey::between(a.as_ref(), b.as_ref()).map(|k| k.as_str().to_owned())
}

#[test]
fn reference_vectors() {
    let top = format!("z{}y", "z".repeat(25));
    let max = "z".repeat(27);
    let cases: Vec<(Option<&str>, Option<&str>, String)> = vec![
        (None, None, "a0".into()),
        (None, Some("a0"), "Zz".into()),
        (None, Some("Zz"), "Zy".into()),
        (Some("a0"), None, "a1".into()),
        (Some("a1"), None, "a2".into()),
        (Some("a0"), Some("a1"), "a0V".into()),
        (Some("a1"), Some("a2"), "a1V".into()),
        (Some("a0V"), Some("a1"), "a0l".into()),
        (Some("Zz"), Some("a0"), "ZzV".into()),
        (Some("Zz"), Some("a1"), "a0".into()),
        (None, Some("Y00"), "Xzzz".into()),
        (Some("bzz"), None, "c000".into()),
        (Some("a0"), Some("a0V"), "a0G".into()),
        (Some("a0"), Some("a0G"), "a08".into()),
        (Some("b125"), Some("b129"), "b127".into()),
        (Some("a0"), Some("a1V"), "a1".into()),
        (Some("Zz"), Some("a01"), "a0".into()),
        (None, Some("a0V"), "a0".into()),
        (None, Some("b999"), "b99".into()),
        (
            None,
            Some("A000000000000000000000000001"),
            "A000000000000000000000000000V".into(),
        ),
        (Some(&top), None, max.clone()),
        (Some(&max), None, format!("{max}V")),
    ];
    for (a, b, want) in cases {
        assert_eq!(between(a, b), Ok(want.clone()), "between({a:?}, {b:?})");
    }
}

#[test]
fn rejects_invalid_and_unordered() {
    for bad in [
        "",
        "0",
        "a",
        "a00",
        "A00000000000000000000000000",
        "a0!",
        "ä0",
        "b1",
    ] {
        assert_eq!(
            bad.parse::<SortKey>(),
            Err(DomainError::InvalidSortKey),
            "{bad}"
        );
    }
    assert_eq!(
        between(Some("a1"), Some("a0")),
        Err(DomainError::SortKeyOrder)
    );
    assert_eq!(
        between(Some("a1"), Some("a1")),
        Err(DomainError::SortKeyOrder)
    );
}

#[test]
fn ten_thousand_appends_and_prepends_stay_short() {
    let mut last = SortKey::between(None, None).unwrap();
    let mut first = last.clone();
    for _ in 0..10_000 {
        let next = SortKey::between(Some(&last), None).unwrap();
        assert!(next > last);
        last = next;
        let prev = SortKey::between(None, Some(&first)).unwrap();
        assert!(prev < first);
        first = prev;
    }
    assert!(last.as_str().len() <= 64 && first.as_str().len() <= 64);
    assert!(!last.needs_rebalance() && !first.needs_rebalance());
}

#[test]
fn repeated_insert_between_same_neighbours_flags_rebalance() {
    let low = SortKey::between(None, None).unwrap();
    let mut high = SortKey::between(Some(&low), None).unwrap();
    let mut flagged_at = None;
    for i in 0..1_000 {
        let mid = SortKey::between(Some(&low), Some(&high)).unwrap();
        assert!(low < mid && mid < high);
        if mid.needs_rebalance() {
            flagged_at = Some(i);
            assert!(mid.as_str().len() > 64);
            break;
        }
        assert!(mid.as_str().len() <= 64);
        high = mid;
    }
    assert!(flagged_at.is_some());
}

#[test]
fn spread_is_strictly_increasing() {
    assert_eq!(SortKey::spread(0), Ok(Vec::new()));
    let keys = SortKey::spread(5_000).unwrap();
    assert_eq!(keys.len(), 5_000);
    assert!(keys.windows(2).all(|w| w[0] < w[1]));
    assert!(keys.iter().all(|k| k.as_str().len() <= 4));
}

proptest! {
    #[test]
    fn random_inserts_keep_strict_order(steps in prop::collection::vec(any::<prop::sample::Index>(), 1..200)) {
        let mut keys: Vec<SortKey> = Vec::new();
        for step in steps {
            let at = step.index(keys.len() + 1);
            let low = at.checked_sub(1).and_then(|i| keys.get(i));
            let key = SortKey::between(low, keys.get(at)).unwrap();
            prop_assert_eq!(key.as_str().parse::<SortKey>(), Ok(key.clone()));
            keys.insert(at, key);
        }
        prop_assert!(keys.windows(2).all(|w| w[0] < w[1]));
    }
}

#[test]
fn overlong_keys_are_rejected() {
    let ok = format!("a0{}", "z".repeat(MAX_PARSE_LEN - 2));
    assert!(ok.parse::<SortKey>().is_ok());
    assert_eq!(
        format!("{ok}z").parse::<SortKey>(),
        Err(DomainError::InvalidSortKey)
    );
}

/// Valid keys with long runs of '0' and 'z', the digits that drive carries and recursion.
fn arb_key() -> impl Strategy<Value = SortKey> {
    let heads = b"WXYZabcd".to_vec();
    let digits = b"000zzzz19VaA".to_vec();
    (
        prop::sample::select(heads),
        prop::collection::vec(prop::sample::select(digits.clone()), 4),
        prop::collection::vec(prop::sample::select(digits), 0..40),
    )
        .prop_map(|(head, int, mut fraction)| {
            let len = match head {
                b'a'..=b'z' => usize::from(head - b'a') + 1,
                _ => usize::from(b'Z' - head) + 1,
            };
            while fraction.last() == Some(&b'0') {
                fraction.pop();
            }
            let key = [&[head], &int[..len], fraction.as_slice()].concat();
            String::from_utf8(key).unwrap().parse().unwrap()
        })
}

proptest! {
    #[test]
    fn between_any_two_valid_keys_is_strictly_inside(a in arb_key(), b in arb_key()) {
        let after = SortKey::between(Some(&a), None).unwrap();
        prop_assert!(after > a);
        prop_assert_eq!(after.as_str().parse::<SortKey>(), Ok(after.clone()));
        let before = SortKey::between(None, Some(&a)).unwrap();
        prop_assert!(before < a);
        prop_assert_eq!(before.as_str().parse::<SortKey>(), Ok(before.clone()));
        prop_assume!(a != b);
        let (low, high) = if a < b { (a, b) } else { (b, a) };
        let mid = SortKey::between(Some(&low), Some(&high)).unwrap();
        prop_assert!(low < mid && mid < high, "{} < {} < {}", low.as_str(), mid.as_str(), high.as_str());
        prop_assert_eq!(mid.as_str().parse::<SortKey>(), Ok(mid.clone()));
    }
}

#[test]
fn a_moved_card_lands_where_it_was_dropped() {
    let keys = SortKey::spread(3).unwrap();
    let column = [(1, &keys[0]), (2, &keys[1]), (3, &keys[2])];
    let between = |key: &SortKey, low: &SortKey, high: &SortKey| low < key && key < high;
    // Dropped on its own place, or right below itself: nothing to write.
    assert_eq!(place(&column, 2, 1), None);
    assert_eq!(place(&column, 2, 2), None);
    assert!(place(&column, 2, 0).unwrap() < keys[0]);
    assert!(place(&column, 1, 3).unwrap() > keys[2]);
    assert!(between(&place(&column, 1, 2).unwrap(), &keys[1], &keys[2]));
    // From another column, and past the end.
    assert!(between(&place(&column, 9, 1).unwrap(), &keys[0], &keys[1]));
    assert!(place(&column, 9, 99).unwrap() > keys[2]);
    // Two cards with one key: the card lands after both.
    let tied = [(1, &keys[0]), (2, &keys[0]), (3, &keys[2])];
    assert!(between(&place(&tied, 9, 1).unwrap(), &keys[0], &keys[2]));
}

#[test]
fn arranging_puts_all_that_move_at_the_place_and_parts_equal_keys() {
    let keys = SortKey::spread(3).unwrap();
    let order = |others: &[(u8, &SortKey)], moved: Vec<(u8, SortKey)>| {
        let mut all: Vec<(u8, SortKey)> = others
            .iter()
            .filter(|(id, _)| moved.iter().all(|(to, _)| to != id))
            .map(|(id, key)| (*id, (*key).clone()))
            .collect();
        all.extend(moved);
        all.sort_by(|a, b| a.1.cmp(&b.1));
        assert!(all.windows(2).all(|pair| pair[0].1 < pair[1].1), "{all:?}");
        all.into_iter().map(|(id, _)| id).collect::<Vec<_>>()
    };
    let others = [(1, &keys[0]), (2, &keys[1]), (3, &keys[2])];
    for (slot, want) in [
        (0, [8, 9, 1, 2, 3]),
        (1, [1, 8, 9, 2, 3]),
        (3, [1, 2, 3, 8, 9]),
        (7, [1, 2, 3, 8, 9]),
    ] {
        let moved = super::arrange(&others, &[8, 9], slot).unwrap();
        assert_eq!(moved.len(), 2, "only what moves is written");
        assert_eq!(order(&others, moved), want, "{slot}");
    }
    // Two statuses gave their tasks the same key.
    let same = [(1, &keys[0]), (2, &keys[0]), (3, &keys[1])];
    let moved = super::arrange(&same, &[9], 1).unwrap();
    assert_eq!(order(&same, moved), [1, 9, 2, 3]);
}

#[test]
fn a_key_after_the_last_is_never_one_that_is_refused() {
    let end: SortKey = "z".repeat(MAX_PARSE_LEN).parse().unwrap();
    assert_eq!(
        SortKey::between(Some(&end), None),
        Err(DomainError::SortKeyExhausted)
    );
    assert_eq!(SortKey::after(Some(&end)), end);
    assert_eq!(SortKey::after(None).as_str(), "a0");
    let first = SortKey::after(None);
    assert!(SortKey::after(Some(&first)) > first);
    // Short, but the last there can be.
    let far: SortKey = "z".repeat(27).parse().unwrap();
    assert!(far.needs_rebalance() && !first.needs_rebalance());
}

#[test]
fn filling_a_gap_keeps_the_order_and_the_keys_short() {
    let low = SortKey::after(None);
    let high = SortKey::after(Some(&low));
    for (low, high) in [(None, None), (Some(&low), Some(&high)), (None, Some(&low))] {
        let keys = SortKey::fill(low, high, 1_000).unwrap();
        assert_eq!(keys.len(), 1_000);
        assert!(keys.windows(2).all(|w| w[0] < w[1]));
        assert!(low.is_none_or(|low| *low < keys[0]) && high.is_none_or(|high| keys[999] < *high));
        assert!(
            keys.iter()
                .all(|key| key.as_str().len() <= 32 && !key.needs_rebalance())
        );
        assert!(
            keys.iter()
                .all(|key| key.as_str().parse::<SortKey>().is_ok())
        );
    }
    assert_eq!(SortKey::fill(None, None, 0), Ok(Vec::new()));
}
