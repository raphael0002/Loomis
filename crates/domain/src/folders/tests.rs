use std::collections::HashMap;

use proptest::prelude::*;
use uuid::Uuid;

use super::*;

fn id(n: u8) -> FolderId {
    FolderId::from_uuid(Uuid::from_u128(u128::from(n)))
}

/// Folders from `(number, parent, name, in the trash)`.
fn tree(rows: &[(u8, Option<u8>, &'static str, bool)]) -> Folders<'static> {
    let folder = |&(n, parent, name, archived): &(u8, Option<u8>, &'static str, bool)| Folder {
        id: id(n),
        parent: parent.map(id),
        name,
        archived,
    };
    rows.iter().map(folder).collect()
}

#[test]
fn names_are_short_and_no_paths() {
    assert_eq!(folder_name("  Screens "), Ok("Screens".to_owned()));
    assert!(folder_name(&"ä".repeat(FOLDER_NAME_MAX)).is_ok());
    let long = "ä".repeat(FOLDER_NAME_MAX + 1);
    for wrong in ["", "  ", "a/b", "a\\b", ".", "..", "a\nb", &long] {
        assert_eq!(folder_name(wrong), Err(DomainError::InvalidFolderName));
    }
    assert_eq!(folder_name_from_disk("a\u{7}b/c "), "abc");
    assert_eq!(folder_name_from_disk(".."), "Folder");
    assert_eq!(folder_name_from_disk(&long), "ä".repeat(FOLDER_NAME_MAX));
}

#[test]
fn a_path_starts_at_the_top() {
    let tree = tree(&[(1, None, "Design", false), (2, Some(1), "Screens", false)]);
    assert_eq!(tree.path(id(2)), [id(1), id(2)]);
    assert_eq!(tree.path(id(1)), [id(1)]);
    assert_eq!(tree.path(id(9)), []);
}

#[test]
fn what_lies_in_a_trashed_folder_is_in_the_trash_too() {
    let tree = tree(&[
        (1, None, "Design", true),
        (2, Some(1), "Screens", false),
        (3, None, "Contracts", false),
        // Its parent is not here yet: it stands at the top until it is.
        (4, Some(9), "Late", false),
    ]);
    assert!(tree.in_trash(Some(id(1))));
    assert!(tree.in_trash(Some(id(2))));
    for live in [Some(id(3)), Some(id(4)), Some(id(9)), None] {
        assert!(!tree.in_trash(live));
    }
}

#[test]
fn a_folder_never_ends_up_in_itself_or_in_the_trash() {
    let tree = tree(&[
        (1, None, "Design", false),
        (2, Some(1), "Screens", false),
        (3, None, "Old", true),
    ]);
    assert_eq!(tree.may_put(Some(id(2)), None), Ok(()));
    assert_eq!(tree.may_put(None, Some(id(2))), Ok(()));
    for into in [1, 2] {
        let refused = Err(DomainError::FolderInItself);
        assert_eq!(tree.may_put(Some(id(1)), Some(id(into))), refused);
    }
    for gone in [3, 9] {
        let refused = Err(DomainError::FolderGone);
        assert_eq!(tree.may_put(None, Some(id(gone))), refused);
    }
}

#[test]
fn folders_go_so_deep_and_no_deeper() {
    let mut rows = vec![(1, None, "1", false)];
    rows.extend((2..=8).map(|n| (n, Some(n - 1), "x", false)));
    rows.extend([(20, None, "two", false), (21, Some(20), "deep", true)]);
    let tree = tree(&rows);
    assert_eq!(tree.may_put(None, Some(id(7))), Ok(()));
    assert_eq!(
        tree.may_put(None, Some(id(8))),
        Err(DomainError::FolderTooDeep)
    );
    // One in the trash counts: it can come back to its place.
    assert_eq!(tree.may_put(Some(id(20)), Some(id(6))), Ok(()));
    assert_eq!(
        tree.may_put(Some(id(20)), Some(id(7))),
        Err(DomainError::FolderTooDeep)
    );
}

#[test]
fn a_taken_name_gets_a_number() {
    let tree = tree(&[
        (1, None, "Design", false),
        (2, None, "design (2)", false),
        (3, None, "Old", true),
        (4, Some(1), "Screens", false),
    ]);
    assert_eq!(tree.free_name(None, None, "DESIGN"), "DESIGN (3)");
    assert_eq!(tree.free_name(Some(id(1)), None, "design"), "design");
    assert_eq!(tree.free_name(None, Some(id(1)), "Design"), "Design");
    assert_eq!(tree.free_name(None, None, "Old"), "Old");
    assert_eq!(tree.named(None, "dEsign"), Some(id(1)));
    assert_eq!(tree.named(None, "Old"), None);

    let long = "x".repeat(FOLDER_NAME_MAX);
    let full = [Folder {
        id: id(1),
        parent: None,
        name: &long,
        archived: false,
    }];
    let next = full.into_iter().collect::<Folders>();
    let next = next.free_name(None, None, &long);
    assert!(next.ends_with("x (2)"));
    assert!(folder_name(&next).is_ok());
}

proptest! {
    /// Whatever is moved where, each folder still leads to the top, and none lies too deep.
    #[test]
    fn moving_never_makes_a_loop(moves in prop::collection::vec((0_u8..14, 0_u8..15), 1..80)) {
        let mut parents: HashMap<FolderId, Option<FolderId>> =
            (0..14).map(|n| (id(n), None)).collect();
        for (what, into) in moves {
            let into = (into < 14).then(|| id(into));
            let tree: Folders = parents.iter().map(|(&id, &parent)| Folder {
                id, parent, name: "x", archived: false,
            }).collect();
            if tree.may_put(Some(id(what)), into).is_ok() {
                parents.insert(id(what), into);
            }
            for start in parents.keys() {
                let (mut at, mut steps) = (Some(*start), 0);
                while let Some(folder) = at {
                    at = parents[&folder];
                    steps += 1;
                    prop_assert!(steps <= FOLDER_DEPTH_MAX);
                }
            }
        }
    }
}

#[test]
fn a_free_name_is_found_at_once_among_thousands() {
    let names: Vec<String> = std::iter::once("New".to_owned())
        .chain((2..=5_000).map(|n| format!("New ({n})")))
        .collect();
    let folders: Folders = (names.iter().zip(1_u128..))
        .map(|(name, n)| Folder {
            id: FolderId::from_uuid(Uuid::from_u128(n)),
            parent: None,
            name,
            archived: false,
        })
        .collect();
    let started = std::time::Instant::now();
    assert_eq!(folders.free_name(None, None, "new"), "new (5001)");
    assert!(
        started.elapsed() < std::time::Duration::from_millis(500),
        "{:?}",
        started.elapsed()
    );
    let first = FolderId::from_uuid(Uuid::from_u128(1));
    assert_eq!(folders.free_name(Some(first), None, "New"), "New");
}
