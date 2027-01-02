use uuid::Uuid;

use super::*;
use crate::{Action, Actor, MembershipStatus, ProjectRole, RoleKind, Target, Visibility, can};

const ME: UserId = UserId::from_uuid(Uuid::from_u128(1));
const OTHER: UserId = UserId::from_uuid(Uuid::from_u128(2));

fn actor(role: RoleKind, project_role: Option<ProjectRole>, status: MembershipStatus) -> Actor {
    Actor {
        user: ME,
        kind: role,
        rights: role.rights(),
        project_role,
        status,
        timed_out: false,
    }
}

const ROLES: [RoleKind; 5] = RoleKind::BUILT_IN;
const PROJECT_ROLES: [Option<ProjectRole>; 4] = [
    None,
    Some(ProjectRole::Viewer),
    Some(ProjectRole::Member),
    Some(ProjectRole::Lead),
];
const STATUSES: [MembershipStatus; 2] = [MembershipStatus::Active, MembershipStatus::Archived];

#[test]
fn bodies_are_trimmed_not_empty_and_bounded() {
    assert_eq!(comment_body("  Looks good \n"), Ok("Looks good"));
    assert_eq!(comment_body(" \n\t "), Err(DomainError::EmptyComment));
    let longest = "é".repeat(COMMENT_MAX);
    assert_eq!(comment_body(&longest).map(str::len), Ok(longest.len()));
    assert_eq!(
        comment_body(&format!("{longest}x")),
        Err(DomainError::CommentTooLong)
    );
}

#[test]
fn people_in_the_project_comment_and_viewers_too_but_nobody_outside_it() {
    for role in ROLES {
        for project_role in PROJECT_ROLES {
            for status in STATUSES {
                for visibility in [Visibility::Public, Visibility::Private] {
                    let actor = actor(role, project_role, status);
                    let target = Target {
                        visibility,
                        assignee: None,
                    };
                    let expected = status == MembershipStatus::Active
                        && (matches!(role, RoleKind::Admin | RoleKind::Owner)
                            || project_role.is_some());
                    assert_eq!(
                        can(&actor, Action::Comment, &target),
                        expected,
                        "{role:?} {project_role:?} {status:?} {visibility:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn authors_edit_their_comments_and_admins_may_also_delete_them() {
    for role in ROLES {
        for status in STATUSES {
            let actor = actor(role, None, status);
            let active = status == MembershipStatus::Active;
            assert_eq!(can_edit_comment(&actor, ME), active, "{role:?} {status:?}");
            assert!(!can_edit_comment(&actor, OTHER));
            assert_eq!(can_delete_comment(&actor, ME), active);
            assert_eq!(
                can_delete_comment(&actor, OTHER),
                active && matches!(role, RoleKind::Admin | RoleKind::Owner),
                "{role:?} {status:?}"
            );
        }
    }
}

#[test]
fn every_reaction_has_its_own_emoji() {
    let emoji: std::collections::HashSet<&str> = REACTIONS.iter().map(|r| r.emoji()).collect();
    assert_eq!(emoji.len(), REACTIONS.len());
    let labels: std::collections::HashSet<&str> = REACTIONS.iter().map(|r| r.label()).collect();
    assert_eq!(labels.len(), REACTIONS.len());
    assert!(!labels.contains(""));
}

#[test]
fn mentions_are_at_handles_after_a_space_or_punctuation() {
    let body = "@Dana see this, cc (@bob.smith) and @ana-k. Not dana@example.com or @.";
    assert_eq!(mention_handles(body), ["dana", "bob.smith", "ana-k"]);
    assert_eq!(mention_handles("@dana @DANA @dana"), ["dana"]);
    assert_eq!(mention_handles("no mentions here"), Vec::<String>::new());
    assert_eq!(mention_handles("trailing @ada..."), ["ada"]);
    assert_eq!(mention_handles("`@code` @x_y"), ["code", "x_y"]);
}

#[test]
fn one_comment_mentions_at_most_twenty_people_by_ascii_handle() {
    let body = (0..100)
        .map(|n| format!("@user{n}"))
        .collect::<Vec<_>>()
        .join(" ");
    let handles = mention_handles(&body);
    assert_eq!(handles.len(), MENTIONS_MAX);
    assert_eq!(handles.last().map(String::as_str), Some("user19"));
    assert_eq!(mention_handles("@JOSÉ and @Zoë but @ZOE"), ["zoe"]);
}

#[test]
fn the_handle_being_written_ends_at_the_cursor() {
    let at = |body: &str, cursor| mention_at(body, cursor);
    assert_eq!(at("@", 1), Some((0..1, String::new())));
    assert_eq!(at("cc @Da", 6), Some((3..6, "da".to_owned())));
    assert_eq!(at("(@bob.sm", 8), Some((1..8, "bob.sm".to_owned())));
    // The rest of a handle is replaced with it.
    assert_eq!(at("@dana, hi", 3), Some((0..5, "da".to_owned())));
    assert_eq!(
        at("ask @da.", 7),
        Some((4..7, "da".to_owned())),
        "the period stays"
    );
    assert_eq!(at("ask @da.v", 7), Some((4..9, "da".to_owned())));
    assert_eq!(at("@da.", 4), Some((0..4, "da.".to_owned())));
    assert_eq!(at("dana@exam", 9), None, "an email address");
    assert_eq!(at("@dana ", 6), None, "finished");
    assert_eq!(at("no one", 6), None);
    assert_eq!(at("@é", 3), None);
    assert_eq!(at("é", 1), None, "inside a character");
    assert_eq!(at("@a", 9), None, "past the end");
}

#[test]
fn a_member_is_mentioned_by_the_name_in_their_email() {
    assert_eq!(
        mention_handle("Dana.Lee@example.com").as_deref(),
        Some("dana.lee")
    );
    // No `@handle` finds these people.
    for email in [
        "dana+work@example.com",
        "josé@example.com",
        "dana.@x.com",
        "@x.com",
        "",
    ] {
        assert_eq!(mention_handle(email), None, "{email}");
    }
}

#[test]
fn who_deleted_a_comment_or_runs_the_workspace_brings_it_back() {
    let author = actor(
        RoleKind::Member,
        Some(ProjectRole::Member),
        MembershipStatus::Active,
    );
    let admin = actor(RoleKind::Admin, None, MembershipStatus::Active);
    let other = UserId::from_uuid(uuid::Uuid::from_u128(77));
    assert!(can_restore_comment(&author, author.user, Some(author.user)));
    assert!(!can_restore_comment(&author, author.user, Some(other)));
    assert!(!can_restore_comment(&author, author.user, None));
    assert!(can_restore_comment(&admin, other, None));
}
