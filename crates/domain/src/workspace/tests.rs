use super::*;

#[test]
fn a_workspace_name_is_one_trimmed_line() {
    assert_eq!(workspace_name("  Acme "), Ok("Acme"));
    assert_eq!(workspace_name("  "), Err(DomainError::EmptyName));
    assert_eq!(workspace_name("A\nB"), Err(DomainError::InvalidName));
    let longest = "é".repeat(WORKSPACE_NAME_MAX);
    assert_eq!(workspace_name(&longest), Ok(longest.as_str()));
    let longer = "é".repeat(WORKSPACE_NAME_MAX + 1);
    assert_eq!(workspace_name(&longer), Err(DomainError::NameTooLong));
}

#[test]
fn sign_ins_end_after_one_of_three_spans_or_never() {
    for days in [None, Some(1), Some(7), Some(30)] {
        assert!(valid_idle_days(days), "{days:?}");
    }
    for days in [0, 2, 31] {
        assert!(!valid_idle_days(Some(days)), "{days}");
    }
}

#[test]
fn a_workspace_opens_with_its_methods_and_always_keeps_one() {
    assert!(opens_with(&["google"], Some(&"google")));
    assert!(opens_with(&["google"], None), "an older sign-in");
    assert!(!opens_with(&["google"], Some(&"github")));
    assert!(can_keep_only(&["google"], Some(&"google")));
    assert!(!can_keep_only(&["google"], Some(&"github")), "their own");
    assert!(!can_keep_only::<&str>(&[], None));
}

#[test]
fn anyone_but_a_guest_makes_workspaces_until_they_own_ten() {
    use WorkspaceRole::{Admin, Guest, Member, Owner};
    assert!(can_create_workspace(&[Member]));
    assert!(can_create_workspace(&[Guest, Admin]));
    assert!(!can_create_workspace(&[]), "no longer anywhere");
    assert!(!can_create_workspace(&[Guest, Guest]));
    let mut roles = vec![Owner; WORKSPACES_OWNED_MAX - 1];
    roles.push(Member);
    assert!(can_create_workspace(&roles));
    roles.push(Owner);
    assert!(!can_create_workspace(&roles));
}

#[test]
fn a_slug_fits_the_schema_whatever_the_name() {
    assert_eq!(workspace_slug("Acme Studio"), "acme-studio");
    assert_eq!(workspace_slug("  --Acme & Söhne!  "), "acme-s-hne");
    for short in ["", "A", "株式会社", "!!"] {
        assert_eq!(workspace_slug(short), "workspace", "{short:?}");
    }
    let long = workspace_slug(&"abc ".repeat(40));
    assert!(long.len() <= SLUG_MAX && !long.ends_with('-'), "{long}");
}
