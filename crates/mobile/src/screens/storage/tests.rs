use super::*;

fn rules() -> FileRules {
    FileRules {
        quality: Quality::High,
        max_bytes: None,
        kinds: None,
        trash_days: 30,
        space_bytes: Some(3 * GB),
    }
}

#[test]
fn sizes_read_like_on_the_desktop() {
    let read = [0, 1023, 1025, 3_250_586, 150 << 20, 4_509_715_661].map(room);
    assert_eq!(
        read,
        ["0 B", "1023 B", "2 KB", "3.1 MB", "150 MB", "4.2 GB"]
    );
    assert_eq!(size(10 * GB), "10 GB");
}

#[test]
fn twelve_months_end_with_this_one() {
    let day = Day::from_ymd(2026, 2, 3).unwrap();
    let had = [("2025-12".to_owned(), 50), ("2026-02".to_owned(), 200)];
    let months = last_months(&had, day);
    let ends = [months.first(), months.last()].map(|month| month.map(|m| (m.year, m.month)));
    assert_eq!(ends, [Some((2025, 3)), Some((2026, 2))]);
    assert_eq!(
        (months.len(), months[9].percent, months[11].percent),
        (12, 25, 100)
    );
}

#[test]
fn little_room_is_warned_of() {
    assert_eq!(warning(79, 100), None);
    assert!(warning(80, 100).unwrap().starts_with("More than 80 %"));
    assert!(warning(95, 100).unwrap().starts_with("Almost"));
    assert!(warning(100, 100).unwrap().starts_with("There is no room"));
    assert!(warning(5, 0).unwrap().starts_with("There is no room"));
}

#[test]
fn the_last_kind_stays_and_other_limits_are_offered() {
    let settings = |rules| FileSettings {
        rules,
        largest: 100 * MB,
        copies: false,
    };
    let shown = storage_rules(&settings(rules()));
    assert_eq!(
        (shown.quality, shown.kinds_now.as_str()),
        (None, "Every kind")
    );
    // 3 GB is none of the usual limits.
    let space: Vec<_> = shown
        .space
        .iter()
        .map(|one| (one.name.as_str(), one.on))
        .collect();
    assert_eq!(
        space[..4],
        [
            ("No limit", false),
            ("1 GB", false),
            ("3 GB", true),
            ("5 GB", false)
        ]
    );
    let one = shown.kinds[0].rules.clone();
    assert_eq!(one.kinds.as_ref().unwrap().len(), 8);

    let only = FileRules {
        kinds: Some(vec![FileKind::Pdf]),
        ..rules()
    };
    let shown = storage_rules(&settings(only.clone()));
    assert_eq!(shown.kinds_now, "PDF");
    assert_eq!(shown.kinds[1].rules, only);
    let most = FileKind::ALL.into_iter().skip(1).collect();
    let most = storage_rules(&settings(FileRules {
        kinds: Some(most),
        ..rules()
    }));
    assert_eq!(most.kinds[0].rules.kinds, None);
}
