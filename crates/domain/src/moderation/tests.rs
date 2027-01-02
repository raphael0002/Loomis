use uuid::Uuid;

use super::*;
use crate::{Level, MembershipStatus, Rights, Writers, can_delete_message, can_post};

const ME: UserId = UserId::from_uuid(Uuid::from_u128(1));
const THEM: UserId = UserId::from_uuid(Uuid::from_u128(2));
const MAKER: UserId = UserId::from_uuid(Uuid::from_u128(3));
const KINDS: [ChannelKind; 4] = [
    ChannelKind::Public,
    ChannelKind::Private,
    ChannelKind::Client,
    ChannelKind::Direct,
];

fn actor(kind: RoleKind) -> Actor {
    Actor {
        user: ME,
        kind,
        rights: kind.rights(),
        project_role: None,
        status: MembershipStatus::Active,
        timed_out: false,
    }
}

fn over(actor: &Actor, room: Room, maker: UserId, them: RoleKind) -> Powers {
    powers_over(
        actor,
        Some((room, Some(maker))),
        THEM,
        &Held::built_in(them),
    )
}

/// Section 7's table, for every role in every kind of channel, inside and outside, over a member.
#[test]
fn who_may_moderate_whom_in_each_channel() {
    // Owner, Admin, Team lead, Member, Guest.
    let calls = [true, true, true, false, false];
    let people = [true, true, false, false, false];
    for (at, role) in RoleKind::BUILT_IN.into_iter().enumerate() {
        for kind in KINDS {
            for member in [false, true] {
                let actor = actor(role);
                let room = Room::new(kind, member);
                let here = can_read_channel(&actor, room) && kind != ChannelKind::Direct;
                let may = over(&actor, room, MAKER, RoleKind::Guest);
                let what = format!("{role:?} in {kind:?}, member: {member}");
                assert_eq!(may.call, here && calls[at], "{what}");
                assert_eq!(may.ban, here && people[at], "{what}");
                assert_eq!(may.remove, here && people[at], "{what}");
                // These three are about the workspace, wherever they are asked for.
                assert_eq!(may.time_out, people[at], "{what}");
                assert_eq!(may.suspend, people[at], "{what}");
                assert_eq!(may.ban_workspace, people[at], "{what}");
                assert_eq!(
                    can_delete_message(&actor, room, THEM),
                    here && people[at],
                    "{what}"
                );
            }
        }
    }
}

#[test]
fn whoever_made_a_channel_and_its_managers_moderate_it_and_nothing_else() {
    for kind in KINDS {
        for (role, manager, maker) in [
            (RoleKind::Member, true, MAKER),
            (RoleKind::Member, false, ME),
            (RoleKind::TeamLead, true, MAKER),
            (RoleKind::Guest, true, MAKER),
            (RoleKind::Guest, false, ME),
        ] {
            let actor = actor(role);
            let room = Room::new(kind, true).managed(manager || maker == ME);
            let may = over(&actor, room, maker, RoleKind::Member);
            let here = kind != ChannelKind::Direct && role != RoleKind::Guest;
            assert_eq!(may.call, here, "{role:?} in {kind:?}");
            assert_eq!((may.ban, may.remove), (here, here), "{role:?} in {kind:?}");
            assert_eq!(can_delete_message(&actor, room, THEM), here);
            assert!(!may.time_out && !may.suspend && !may.ban_workspace);
            // Out of the channel, being its manager says nothing.
            let outside = Room::new(kind, false).managed(true);
            let may = over(&actor, outside, maker, RoleKind::Member);
            assert_eq!(may.call, here && kind == ChannelKind::Public);
        }
    }
}

#[test]
fn rank_goes_before_every_right() {
    let everywhere = Room::new(ChannelKind::Public, true).managed(true);
    for (at, mine) in RoleKind::BUILT_IN.into_iter().enumerate() {
        for (rank, theirs) in RoleKind::BUILT_IN.into_iter().enumerate() {
            let may = over(&actor(mine), everywhere, ME, theirs);
            let allowed = mine != RoleKind::Guest && theirs != RoleKind::Owner && at <= rank;
            assert_eq!(may.call, allowed, "{mine:?} over {theirs:?}");
            assert_eq!(may.ban, allowed, "{mine:?} over {theirs:?}");
            if !allowed {
                assert!(
                    !may.time_out && !may.ban_workspace,
                    "{mine:?} over {theirs:?}"
                );
            }
        }
        // Nobody acts on themselves.
        let held = Held::built_in(RoleKind::Guest);
        let mine = powers_over(&actor(mine), Some((everywhere, Some(MAKER))), ME, &held);
        assert_eq!(mine, Powers::default());
    }
    // A custom role with one right more than the moderator has is out of reach.
    let above = Held {
        kind: RoleKind::Custom,
        rights: RoleKind::TeamLead
            .rights()
            .with(Permission::ReadAudit, Level::All),
    };
    let place = Some((everywhere, Some(MAKER)));
    let may = powers_over(&actor(RoleKind::TeamLead), place, THEM, &above);
    assert_eq!(may, Powers::default());
}

#[test]
fn a_manager_does_not_turn_on_whoever_made_the_channel() {
    let room = Room::new(ChannelKind::Private, true);
    let may = |role, room| {
        let held = Held::built_in(RoleKind::Member);
        powers_over(&actor(role), Some((room, Some(THEM))), THEM, &held)
    };
    let manager = may(RoleKind::Member, room.managed(true));
    assert_eq!(manager, Powers::default());
    // Someone whose role moderates everywhere does.
    let admin = may(RoleKind::Admin, room);
    assert!(admin.call && admin.ban && admin.remove);
    let lead = may(RoleKind::TeamLead, room.managed(true));
    assert!(lead.call && !lead.ban && !lead.remove);
}

#[test]
fn whoever_is_timed_out_or_gone_moderates_nothing_and_writes_nothing() {
    for role in RoleKind::BUILT_IN {
        let mut out = actor(role);
        out.timed_out = true;
        let mut gone = actor(role);
        gone.status = MembershipStatus::Archived;
        for kind in KINDS {
            let room = Room::new(kind, true).managed(true);
            for actor in [&out, &gone] {
                assert!(!can_post(actor, room), "{role:?} in {kind:?}");
                assert!(!can_call_people(actor, room) && !can_share_screen(actor, room));
                let held = Held::built_in(RoleKind::Guest);
                let may = powers_over(actor, Some((room, Some(ME))), THEM, &held);
                assert!(!may.call && !may.ban && !may.time_out && !may.ban_workspace);
                assert!(!can_delete_message(actor, room, THEM));
            }
            // Reading goes on, and so does taking back what they wrote themselves.
            let reads = can_read_channel(&actor(role), room);
            assert_eq!(can_read_channel(&out, room), reads);
            assert_eq!(can_delete_message(&out, room, ME), reads);
        }
    }
}

#[test]
fn a_ban_closes_every_kind_of_channel_to_every_role() {
    for role in RoleKind::BUILT_IN {
        for kind in KINDS {
            for member in [false, true] {
                let room = Room::new(kind, member)
                    .managed(true)
                    .written_by(Writers::Everyone, true)
                    .banned(true);
                let actor = actor(role);
                assert!(!can_read_channel(&actor, room), "{role:?} in {kind:?}");
                assert!(!can_post(&actor, room) && !can_delete_message(&actor, room, ME));
                assert!(!over(&actor, room, ME, RoleKind::Guest).call);
            }
        }
    }
}

#[test]
fn who_calls_and_who_shows_a_screen() {
    let given = RoleKind::Guest
        .rights()
        .with(Permission::ShareScreen, Level::All)
        .with(Permission::CallPeople, Level::All)
        .held(RoleKind::CustomGuest, false);
    let shows = |rights: Rights, kind| Actor {
        rights,
        ..actor(kind)
    };
    for kind in KINDS {
        let room = Room::new(kind, true);
        for role in RoleKind::BUILT_IN {
            let colleague = role != RoleKind::Guest;
            assert_eq!(can_call_people(&actor(role), room), colleague);
            assert_eq!(can_share_screen(&actor(role), room), colleague);
        }
        let guest = shows(given, RoleKind::CustomGuest);
        let theirs = matches!(kind, ChannelKind::Client | ChannelKind::Direct);
        assert_eq!(can_share_screen(&guest, room), theirs, "{kind:?}");
        assert!(!can_call_people(&guest, room));
        // Where only chosen people speak, only they show something.
        let listening = room.written_by(Writers::Chosen, false);
        assert!(!can_share_screen(&actor(RoleKind::TeamLead), listening));
    }
}

#[test]
fn managers_are_colleagues_named_by_whoever_manages_the_channel() {
    let room = Room::new(ChannelKind::Client, true);
    let names =
        |role, room: Room, maker, kind| can_name_manager(&actor(role), room, Some(maker), kind);
    assert!(names(RoleKind::Member, room, ME, RoleKind::Member));
    assert!(names(RoleKind::Admin, room, MAKER, RoleKind::Member));
    assert!(!names(RoleKind::Member, room, ME, RoleKind::Guest));
    // A manager moderates, but does not make others managers.
    assert!(!names(
        RoleKind::Member,
        room.managed(true),
        MAKER,
        RoleKind::Member
    ));
    let direct = Room::new(ChannelKind::Direct, true);
    assert!(!names(RoleKind::Owner, direct, ME, RoleKind::Member));
}

#[test]
fn a_time_out_ends_within_a_week_and_a_ban_whenever_it_says() {
    let now = 1_000_000;
    for length in TIME_OUTS_MS {
        assert!(can_time_out_until(now + length, now), "{length}");
    }
    assert!(!can_time_out_until(now, now) && !can_time_out_until(now - 1, now));
    assert!(!can_time_out_until(now + 8 * 24 * 60 * 60 * 1000, now));
    assert!(!can_time_out_until(i64::MAX, now));
    assert!(can_ban_until(None, now) && can_ban_until(Some(now + 1), now));
    assert!(!can_ban_until(Some(now), now) && !can_ban_until(Some(i64::MAX), now));
}

#[test]
fn reasons_and_what_a_call_is_about_are_one_short_line() {
    assert_eq!(moderation_reason("  Too loud "), Ok("Too loud"));
    assert_eq!(moderation_reason(""), Ok(""));
    assert!(moderation_reason("a\nb").is_err());
    assert!(moderation_reason(&"x".repeat(REASON_MAX)).is_ok());
    assert!(moderation_reason(&"x".repeat(REASON_MAX + 1)).is_err());
    assert_eq!(call_about(" Release 1.4 "), Ok("Release 1.4"));
    assert!(call_about(&"ü".repeat(CALL_ABOUT_MAX)).is_ok());
    assert!(call_about(&"ü".repeat(CALL_ABOUT_MAX + 1)).is_err());
    assert!(call_about("a\tb").is_err());
}

#[test]
fn a_channel_says_how_many_fit_into_its_call() {
    assert_eq!(call_places(None), VOICE_MAX);
    assert_eq!(call_places(Some(2)), 2);
    // What the table cannot hold still never opens a call wider.
    assert_eq!(call_places(Some(200)), VOICE_MAX);
    assert!(can_limit_call(2) && can_limit_call(25));
    assert!(!can_limit_call(0) && !can_limit_call(1) && !can_limit_call(26));
}

#[test]
fn a_call_shows_two_screens_and_nine_cameras() {
    for (show, most) in [(Show::Screen, 2), (Show::Camera, 9)] {
        for others in 0..=VOICE_MAX {
            assert_eq!(show.has_room(others), others < most, "{show:?} {others}");
        }
    }
    let none = Shows::default();
    assert!(none.is_empty() && !none.has(Show::Screen) && !none.has(Show::Camera));
    let screen = none.with(Show::Screen, true);
    assert!(screen.has(Show::Screen) && !screen.has(Show::Camera) && !screen.is_empty());
    let both = screen.with(Show::Camera, true);
    assert_eq!(
        both.with(Show::Screen, false),
        none.with(Show::Camera, true)
    );
}
