use super::*;
use Level::{All, No, Own, Team};

/// The plan's role table, row by row: Owner, Admin, Team lead, Member, Guest.
const PLAN: [(Permission, [Level; 5]); Permission::COUNT] = [
    (Permission::SeeProjects, [All, All, Team, Team, Team]),
    (Permission::EditTasks, [All, All, Team, Team, Own]),
    (Permission::PlanTimeline, [All, All, All, All, No]),
    (Permission::CreateProjects, [All, All, All, No, No]),
    (Permission::SeeTime, [All, All, Team, Own, No]),
    (Permission::ApproveTime, [All, All, Team, No, No]),
    (Permission::SeePeople, [All, All, Team, Own, No]),
    (Permission::SeeBudgets, [All, All, No, No, No]),
    (Permission::SeeRates, [All, All, No, No, No]),
    (Permission::ManageBilling, [All, No, No, No, No]),
    (Permission::PostPublicly, [All, All, All, All, No]),
    (Permission::CreateChannels, [All, All, All, All, No]),
    (Permission::ManageMembers, [All, All, No, No, No]),
    (Permission::ManageRoles, [All, All, No, No, No]),
    (Permission::ReadAudit, [All, All, No, No, No]),
    (Permission::TellEveryone, [All, All, All, No, No]),
    (Permission::CallPeople, [All, All, All, All, No]),
    (Permission::ShareScreen, [All, All, All, All, No]),
    (Permission::ModerateCalls, [All, All, All, No, No]),
    (Permission::ModeratePeople, [All, All, No, No, No]),
];

#[test]
fn the_built_in_roles_start_as_the_plan_says() {
    for (at, (permission, levels)) in PLAN.into_iter().enumerate() {
        assert_eq!(Permission::ALL[at], permission);
        assert_eq!(permission as usize, at, "{permission:?} indexes the array");
        for (kind, level) in RoleKind::BUILT_IN.into_iter().zip(levels) {
            assert_eq!(
                kind.rights().level(permission),
                level,
                "{kind:?} {permission:?}"
            );
            assert!(
                permission.levels().contains(&level),
                "{permission:?} {level:?}"
            );
        }
    }
}

#[test]
fn a_permission_refuses_a_level_it_does_not_have() {
    let rights = Rights::default()
        .with(Permission::SeeBudgets, Team)
        .with(Permission::ApproveTime, Own)
        .with(Permission::Unknown, All);
    assert_eq!(rights, Rights::default());
    assert!(!rights.has(Permission::Unknown));
}

#[test]
fn guests_never_hold_money_people_or_the_workspace_even_in_a_custom_role() {
    let everything = RoleKind::Owner.rights();
    for kind in [RoleKind::Guest, RoleKind::CustomGuest] {
        let held = everything.held(kind, true);
        for permission in Permission::ALL {
            assert_eq!(
                held.has(permission),
                !permission.never_for_guests(),
                "{permission:?}"
            );
        }
    }
}

#[test]
fn finance_access_adds_budgets_and_rates_and_nothing_else() {
    let member = RoleKind::Member.rights();
    let held = member.held(RoleKind::Member, true);
    for (permission, level) in held.grants() {
        let money = matches!(permission, Permission::SeeBudgets | Permission::SeeRates);
        let expected = if money { All } else { member.level(permission) };
        assert_eq!(level, expected, "{permission:?}");
    }
}

#[test]
fn the_owner_role_has_everything_whatever_is_stored() {
    assert_eq!(
        Rights::default().held(RoleKind::Owner, false),
        RoleKind::Owner.rights()
    );
}

#[test]
fn a_role_is_saved_only_with_what_its_editor_has() {
    let (owner, admin) = (RoleKind::Owner.rights(), RoleKind::Admin.rights());
    let member = RoleKind::Member.rights();
    let billing = member.with(Permission::ManageBilling, All);
    assert!(can_save_role(&admin, RoleKind::Custom, &member, &admin));
    assert!(!can_save_role(&admin, RoleKind::Custom, &member, &billing));
    assert!(can_save_role(&owner, RoleKind::Custom, &member, &billing));
    // A role with more than its editor has is not theirs to change, not even to less.
    assert!(!can_save_role(&admin, RoleKind::Custom, &billing, &billing));
    assert!(!can_save_role(&admin, RoleKind::Custom, &billing, &member));
    assert!(!can_save_role(&owner, RoleKind::Owner, &owner, &member));
    assert!(!can_save_role(&member, RoleKind::Custom, &member, &member));
    let guest = RoleKind::Guest.rights();
    let paid = guest.with(Permission::SeeBudgets, All);
    let plans = guest.with(Permission::PlanTimeline, All);
    assert!(!can_save_role(&owner, RoleKind::Guest, &guest, &plans));
    assert!(
        !plans
            .held(RoleKind::CustomGuest, false)
            .has(Permission::PlanTimeline)
    );
    assert!(!can_save_role(&owner, RoleKind::Guest, &guest, &paid));
    assert!(!can_save_role(&owner, RoleKind::CustomGuest, &guest, &paid));
    assert!(can_save_role(
        &owner,
        RoleKind::CustomGuest,
        &guest,
        &guest.with(Permission::PostPublicly, All)
    ));
}

#[test]
fn older_apps_never_take_a_role_for_more_than_it_is() {
    for kind in RoleKind::BUILT_IN {
        assert!(
            RoleKind::of(kind.base()).rights().within(&kind.rights()),
            "{kind:?}"
        );
    }
    assert_eq!(RoleKind::Admin.copied().base(), WorkspaceRole::Member);
    assert_eq!(RoleKind::Guest.copied().base(), WorkspaceRole::Guest);
}

#[test]
fn an_app_that_knows_fewer_permissions_leaves_the_others_as_they_are() {
    let lead = RoleKind::TeamLead.rights();
    // Version 0.2 sends all it knows, and nothing about what came after.
    let sent = lead
        .with(Permission::CreateProjects, No)
        .with(Permission::TellEveryone, No);
    let saved = sent.as_known(Permission::FIRST, &lead);
    assert_eq!(saved.level(Permission::TellEveryone), All);
    assert_eq!(saved.level(Permission::CreateProjects), No);
    // One that never had it does not get it that way.
    let member = RoleKind::Member.rights();
    let saved = lead.as_known(Permission::FIRST, &member);
    assert!(!saved.has(Permission::TellEveryone));
    // An app that knows them all, or more, means what it says.
    for known in [Permission::COUNT, Permission::COUNT + 3, usize::MAX] {
        assert_eq!(sent.as_known(known, &lead), sent);
    }
    assert_eq!(sent.as_known(0, &lead), lead);
    assert_eq!(
        Permission::ALL[Permission::FIRST],
        Permission::TellEveryone,
        "what 0.2 knows comes first"
    );
}

#[test]
fn a_custom_role_starts_without_telling_everyone_and_a_guest_never_gets_it() {
    for kind in [RoleKind::Custom, RoleKind::CustomGuest] {
        assert!(!kind.rights().has(Permission::TellEveryone));
    }
    let owner = RoleKind::Owner.rights();
    let guest = RoleKind::Guest.rights();
    let loud = guest.with(Permission::TellEveryone, All);
    assert!(!can_save_role(&owner, RoleKind::CustomGuest, &guest, &loud));
    assert!(
        !loud
            .held(RoleKind::CustomGuest, false)
            .has(Permission::TellEveryone)
    );
}

#[test]
fn a_guest_role_can_be_given_the_screen_but_never_calling_or_moderating() {
    let given = Permission::ALL
        .into_iter()
        .skip(Permission::TellEveryone as usize + 1)
        .fold(RoleKind::Guest.rights(), |rights, permission| {
            rights.with(permission, All)
        })
        .held(RoleKind::CustomGuest, false);
    assert!(given.has(Permission::ShareScreen));
    for never in [
        Permission::CallPeople,
        Permission::ModerateCalls,
        Permission::ModeratePeople,
    ] {
        assert!(!given.has(never), "{never:?}");
    }
}

#[test]
fn a_role_saved_by_the_released_app_keeps_the_rights_it_never_heard_of() {
    let old = RoleKind::Admin.rights();
    // What app 0.2 sends: its fifteen permissions, one of them changed.
    let sent = Permission::ALL.into_iter().take(Permission::FIRST);
    let sent: Rights = sent
        .map(|permission| (permission, old.level(permission)))
        .collect();
    let sent = sent.with(Permission::ReadAudit, No);
    let saved = sent.as_known(Permission::FIRST, &old);
    assert_eq!(saved, old.with(Permission::ReadAudit, No));
    // And what one sends that knows telling everyone, but nothing of calls.
    let next = Permission::TellEveryone as usize + 1;
    let sent = sent.with(Permission::TellEveryone, No);
    let saved = sent.as_known(next, &old);
    assert!(!saved.has(Permission::TellEveryone));
    assert!(saved.has(Permission::ModerateCalls) && saved.has(Permission::ModeratePeople));
}
