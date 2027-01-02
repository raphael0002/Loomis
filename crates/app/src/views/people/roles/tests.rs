use domain::{Level, Permission, Rights, RoleKind};

use super::{Draft, GROUPS, free_name, level_name};

fn draft(rights: Rights) -> Draft {
    Draft {
        copy_of: None,
        kind: RoleKind::Custom,
        name: "Sales".to_owned(),
        about: String::new(),
        rights,
    }
}

#[test]
fn every_permission_is_on_the_page_once() {
    for permission in Permission::ALL {
        let rows = GROUPS.iter().flat_map(|(_, rows)| rows.iter());
        assert_eq!(
            rows.filter(|(at, _)| *at == permission).count(),
            1,
            "{permission:?}"
        );
    }
}

#[test]
fn the_levels_of_a_permission_have_their_own_names() {
    for permission in Permission::ALL {
        let mut names: Vec<_> = permission
            .levels()
            .iter()
            .map(|level| level_name(permission, *level))
            .collect();
        let count = names.len();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), count, "{permission:?}: {names:?}");
    }
}

#[test]
fn a_draft_counts_what_differs() {
    let was = draft(RoleKind::Member.rights());
    let mut now = was.clone();
    assert_eq!(now.changes(&was), 0);
    now.rights = now.rights.with(Permission::SeeBudgets, Level::All);
    now.name.push('!');
    assert_eq!(now.changes(&was), 2);
}

#[test]
fn a_copy_gets_a_name_nobody_has() {
    let taken = ["Member".to_owned(), "member copy".to_owned()];
    assert_eq!(free_name(&taken, "Admin copy"), "Admin copy");
    assert_eq!(free_name(&taken, "Member copy"), "Member copy 2");
}
