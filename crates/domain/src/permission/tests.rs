use super::*;
use uuid::Uuid;

const ME: UserId = UserId::from_uuid(Uuid::from_u128(1));
const OTHER: UserId = UserId::from_uuid(Uuid::from_u128(2));

const ACTIONS: [Action; 11] = [
    Action::ViewProject,
    Action::Comment,
    Action::CreateIssue,
    Action::EditIssue,
    Action::PlanTimeline,
    Action::ManageProject,
    Action::ViewBudget,
    Action::ManageBudget,
    Action::ViewFinancials,
    Action::ManageCosts,
    Action::ManageRates,
];
const PROJECT_ROLES: [Option<ProjectRole>; 4] = [
    None,
    Some(ProjectRole::Viewer),
    Some(ProjectRole::Member),
    Some(ProjectRole::Lead),
];

fn holding(rights: Rights, kind: RoleKind) -> Actor {
    Actor {
        user: ME,
        kind,
        rights,
        project_role: None,
        status: MembershipStatus::Active,
        timed_out: false,
    }
}

fn actor(kind: RoleKind) -> Actor {
    holding(kind.rights(), kind)
}

/// The design's example of a custom role: follows projects and budgets, plans nothing.
fn sales() -> Actor {
    let rights = RoleKind::Member
        .rights()
        .with(Permission::EditTasks, Level::Own)
        .with(Permission::PlanTimeline, Level::No)
        .with(Permission::SeeBudgets, Level::All);
    holding(rights, RoleKind::Custom)
}

fn target(visibility: Visibility, assignee: Option<UserId>) -> Target {
    Target {
        visibility,
        assignee,
    }
}

/// Every active actor (roles, with and without finance access, project roles) on every target.
fn all() -> Vec<(Actor, Target, Action)> {
    let mut out = Vec::new();
    let mut people: Vec<Actor> = RoleKind::BUILT_IN.map(actor).to_vec();
    people.push(sales());
    for person in people {
        for finance in [false, true] {
            for project_role in PROJECT_ROLES {
                let actor = Actor {
                    rights: person.rights.held(person.kind, finance),
                    project_role,
                    ..person
                };
                for visibility in [Visibility::Public, Visibility::Private] {
                    for assignee in [None, Some(ME), Some(OTHER)] {
                        for action in ACTIONS {
                            out.push((actor, target(visibility, assignee), action));
                        }
                    }
                }
            }
        }
    }
    out
}

#[test]
fn archived_members_can_do_nothing() {
    for (actor, target, action) in all() {
        let archived = Actor {
            status: MembershipStatus::Archived,
            ..actor
        };
        assert!(!can(&archived, action, &target), "{actor:?} {action:?}");
        for permission in Permission::ALL {
            assert!(!allowed(&archived, permission));
            assert!(!reaches(&archived, permission, ME, true));
        }
        assert!(!can_view_members(&archived) && !can_view_emails(&archived));
    }
}

#[test]
fn every_action_needs_the_project_to_be_seen() {
    for (actor, target, action) in all() {
        if can(&actor, action, &target) {
            assert!(
                can(&actor, Action::ViewProject, &target),
                "{actor:?} {action:?}"
            );
        }
    }
}

#[test]
fn people_see_the_projects_they_belong_to_public_or_not() {
    for (actor, target, _) in all() {
        let everywhere = matches!(actor.kind, RoleKind::Owner | RoleKind::Admin);
        assert_eq!(
            can(&actor, Action::ViewProject, &target),
            everywhere || actor.project_role.is_some(),
            "{actor:?} {target:?}"
        );
    }
}

#[test]
fn more_rights_never_take_an_action_away() {
    for (actor, target, action) in all() {
        if actor.kind.guest() || !can(&actor, action, &target) {
            continue;
        }
        let owner = Actor {
            kind: RoleKind::Owner,
            rights: RoleKind::Owner.rights(),
            ..actor
        };
        assert!(can(&owner, action, &target), "{actor:?} {action:?}");
    }
}

#[test]
fn guests_comment_and_edit_their_own_tasks_but_never_their_dates() {
    for (actor, target, action) in all() {
        if !actor.kind.guest() || !can(&actor, action, &target) {
            continue;
        }
        match action {
            Action::ViewProject | Action::Comment => {}
            Action::EditIssue => assert_eq!(target.assignee, Some(ME)),
            other => panic!("guest allowed {other:?}"),
        }
    }
}

#[test]
fn project_viewers_change_only_the_tasks_given_to_them() {
    for (actor, target, action) in all() {
        let viewer = actor.project_role == Some(ProjectRole::Viewer)
            && actor.rights.level(Permission::EditTasks) != Level::All;
        if !viewer || !can(&actor, action, &target) {
            continue;
        }
        match action {
            Action::ViewProject | Action::Comment | Action::ViewBudget | Action::ViewFinancials => {
            }
            Action::EditIssue | Action::PlanTimeline => assert_eq!(target.assignee, Some(ME)),
            other => panic!("viewer allowed {other:?}"),
        }
    }
}

#[test]
fn money_follows_its_two_permissions() {
    for (actor, target, action) in all() {
        if !can(&actor, action, &target) {
            continue;
        }
        match action {
            Action::ViewBudget | Action::ManageBudget => {
                assert!(actor.rights.has(Permission::SeeBudgets), "{actor:?}");
            }
            Action::ViewFinancials | Action::ManageCosts | Action::ManageRates => {
                assert!(actor.rights.has(Permission::SeeRates), "{actor:?}");
            }
            _ => {}
        }
    }
    // Budgets alone show no rates or costs.
    let sales = Actor {
        project_role: Some(ProjectRole::Member),
        ..sales()
    };
    let one = target(Visibility::Private, None);
    assert!(can(&sales, Action::ViewBudget, &one));
    assert!(!can(&sales, Action::ViewFinancials, &one));
    assert!(!can(&sales, Action::ManageBudget, &one));
}

#[test]
fn projects_are_managed_by_their_leads_and_whoever_edits_everywhere() {
    for (actor, target, action) in all() {
        if !can(&actor, action, &target) {
            continue;
        }
        let everywhere = actor.rights.level(Permission::EditTasks) == Level::All;
        match action {
            Action::ManageProject | Action::ManageBudget | Action::ManageCosts => {
                assert!(everywhere || actor.project_role == Some(ProjectRole::Lead));
            }
            Action::ManageRates => assert!(actor.rights.has(Permission::ManageMembers)),
            _ => {}
        }
    }
}

#[test]
fn project_members_create_edit_and_plan() {
    let one = target(Visibility::Private, Some(OTHER));
    for kind in [RoleKind::TeamLead, RoleKind::Member] {
        let member = Actor {
            project_role: Some(ProjectRole::Member),
            ..actor(kind)
        };
        for action in [
            Action::ViewProject,
            Action::Comment,
            Action::CreateIssue,
            Action::EditIssue,
            Action::PlanTimeline,
        ] {
            assert!(can(&member, action, &one), "{kind:?} {action:?}");
        }
        assert!(!can(&member, Action::ManageProject, &one));
    }
}

#[test]
fn a_right_reaches_no_further_than_its_level() {
    for (kind, own, led, anyone) in [
        (RoleKind::Owner, true, true, true),
        (RoleKind::Admin, true, true, true),
        (RoleKind::TeamLead, true, true, false),
        (RoleKind::Member, true, false, false),
        (RoleKind::Guest, false, false, false),
    ] {
        let actor = actor(kind);
        for permission in [Permission::SeeTime, Permission::SeePeople] {
            assert_eq!(reaches(&actor, permission, ME, false), own, "{kind:?}");
            assert_eq!(reaches(&actor, permission, OTHER, true), led, "{kind:?}");
            assert_eq!(
                reaches(&actor, permission, OTHER, false),
                anyone,
                "{kind:?}"
            );
        }
        assert_eq!(can_track_time(&actor), own, "{kind:?}");
    }
}

#[test]
fn running_the_workspace_follows_the_role() {
    for (kind, creates, runs) in [
        (RoleKind::Owner, true, true),
        (RoleKind::Admin, true, true),
        (RoleKind::TeamLead, true, false),
        (RoleKind::Member, false, false),
        (RoleKind::Guest, false, false),
    ] {
        let actor = actor(kind);
        assert_eq!(can_create_project(&actor), creates, "{kind:?}");
        for may in [
            can_invite(&actor),
            can_run_workspace(&actor),
            can_purge(&actor),
        ] {
            assert_eq!(may, runs, "{kind:?}");
        }
        assert!(can_view_members(&actor));
        assert_eq!(can_view_emails(&actor), kind != RoleKind::Guest);
    }
}

#[test]
fn nobody_gives_or_touches_a_role_above_their_own() {
    let powerful = Held {
        kind: RoleKind::Custom,
        rights: RoleKind::Owner.rights(),
    };
    let roles = RoleKind::BUILT_IN.map(Held::built_in);
    for who in RoleKind::BUILT_IN {
        let actor = actor(who);
        for role in roles.into_iter().chain([powerful]) {
            let below = match who {
                RoleKind::Owner => true,
                RoleKind::Admin => role.kind != RoleKind::Owner && role != powerful,
                _ => false,
            };
            let name = format!("{who:?} {:?}", role.kind);
            assert_eq!(can_invite_as(&actor, &role), below, "{name}");
            assert_eq!(can_manage_member(&actor, &role, OTHER), below, "{name}");
            assert!(!can_manage_member(&actor, &role, ME), "{name}: oneself");
            assert_eq!(can_set_week_hours(&actor, &role, OTHER), below, "{name}");
            let own = can_set_week_hours(&actor, &role, ME);
            assert_eq!(own, can_invite(&actor), "{name}: their own");
            for new in roles {
                let expected = below && (who == RoleKind::Owner || new.kind != RoleKind::Owner);
                assert_eq!(
                    can_change_role(&actor, &role, &new, OTHER),
                    expected,
                    "{name}"
                );
                assert!(!can_change_role(&actor, &role, &new, ME), "{name}: oneself");
            }
        }
    }
}

#[test]
fn finance_access_is_for_roles_without_money_and_never_for_guests() {
    use FinanceDenied::{Always, Guest, NotFinanceAdmin, Own};
    let admin = actor(RoleKind::Admin);
    for (kind, denied) in [
        (RoleKind::Owner, Some(Always)),
        (RoleKind::Admin, Some(Always)),
        (RoleKind::TeamLead, None),
        (RoleKind::Member, None),
        (RoleKind::Guest, Some(Guest)),
    ] {
        assert_eq!(
            finance_denied(&admin, &Held::built_in(kind), OTHER),
            denied,
            "{kind:?}"
        );
    }
    let member = Held::built_in(RoleKind::Member);
    assert_eq!(finance_denied(&admin, &member, ME), Some(Own));
    let lead = actor(RoleKind::TeamLead);
    assert_eq!(finance_denied(&lead, &member, OTHER), Some(NotFinanceAdmin));
    let poor = holding(
        admin.rights.with(Permission::SeeRates, Level::No),
        RoleKind::Custom,
    );
    assert_eq!(finance_denied(&poor, &member, OTHER), Some(NotFinanceAdmin));
}

#[test]
fn project_roles_are_set_by_who_manages_and_guests_never_lead() {
    use ProjectRole::{Lead, Member, Viewer};
    for project_role in PROJECT_ROLES {
        for kind in RoleKind::BUILT_IN {
            let actor = Actor {
                project_role,
                ..actor(kind)
            };
            let manages = matches!(kind, RoleKind::Owner | RoleKind::Admin)
                || !kind.guest() && project_role == Some(Lead);
            for role in PROJECT_ROLES {
                assert_eq!(
                    can_set_project_role(&actor, RoleKind::Member, role),
                    manages
                );
                assert_eq!(
                    can_set_project_role(&actor, RoleKind::Guest, role),
                    manages && role != Some(Lead)
                );
            }
        }
    }
    assert_eq!(project_role_for(RoleKind::CustomGuest, Lead), Member);
    assert_eq!(project_role_for(RoleKind::Guest, Viewer), Viewer);
    assert_eq!(project_role_for(RoleKind::Member, Lead), Lead);
    assert!(can_lead(RoleKind::Member, MembershipStatus::Active));
    assert!(!can_lead(RoleKind::Member, MembershipStatus::Archived));
    assert!(!can_lead(RoleKind::Guest, MembershipStatus::Active));
}

#[test]
fn teams_are_made_by_who_sees_everyone_and_never_with_guests() {
    let third = UserId::from_uuid(Uuid::from_u128(3));
    let member = (OTHER, RoleKind::Member);
    for kind in RoleKind::BUILT_IN {
        let may = matches!(kind, RoleKind::Owner | RoleKind::Admin);
        let by = actor(kind);
        assert_eq!(can_set_lead(&by, member, (third, RoleKind::TeamLead)), may);
        assert!(!can_set_lead(&by, member, member), "their own lead");
        assert!(!can_set_lead(&by, member, (third, RoleKind::Guest)));
        assert!(!can_set_lead(
            &by,
            (OTHER, RoleKind::Guest),
            (third, RoleKind::Admin)
        ));
    }
    let narrow = holding(
        RoleKind::Admin
            .rights()
            .with(Permission::SeePeople, Level::Team),
        RoleKind::Custom,
    );
    assert!(!can_set_lead(&narrow, member, (ME, RoleKind::Custom)));
}

#[test]
fn a_file_is_changed_by_who_added_it_or_edits_its_task() {
    for (actor, target, _) in all() {
        let edits = can(&actor, Action::EditIssue, &target);
        let writes = can(&actor, Action::Comment, &target);
        let may = |on_task, by| can_change_file(&actor, on_task, by, &target);
        assert_eq!(may(true, ME), edits || writes, "{actor:?} {target:?}");
        assert_eq!(may(true, OTHER), edits, "{actor:?} {target:?}");
        assert_eq!(may(false, ME), edits, "a document has no owner's right");
        assert_eq!(may(false, OTHER), edits);
    }
}
