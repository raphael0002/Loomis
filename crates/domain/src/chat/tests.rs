use super::*;
use crate::{Level, Rights};

const ME: UserId = UserId::from_uuid(Uuid::from_u128(1));
const OTHER: UserId = UserId::from_uuid(Uuid::from_u128(2));
const ACTIVE: MembershipStatus = MembershipStatus::Active;
const KINDS: [ChannelKind; 4] = [
    ChannelKind::Public,
    ChannelKind::Private,
    ChannelKind::Client,
    ChannelKind::Direct,
];
const ROLES: [RoleKind; 7] = [
    RoleKind::Owner,
    RoleKind::Admin,
    RoleKind::TeamLead,
    RoleKind::Member,
    RoleKind::Guest,
    RoleKind::Custom,
    RoleKind::CustomGuest,
];

fn holding(kind: RoleKind, rights: Rights) -> Actor {
    Actor {
        user: ME,
        kind,
        rights,
        project_role: None,
        status: ACTIVE,
        timed_out: false,
    }
}

fn actor(kind: RoleKind) -> Actor {
    let rights = match kind {
        RoleKind::Custom => RoleKind::Member.rights(),
        RoleKind::CustomGuest => RoleKind::Guest.rights(),
        kind => kind.rights(),
    };
    holding(kind, rights)
}

const fn room(kind: ChannelKind, member: bool) -> Room {
    Room::new(kind, member)
}

#[test]
fn who_reads_each_kind_of_channel() {
    for role in ROLES {
        let actor = actor(role);
        for kind in KINDS {
            let outside = can_read_channel(&actor, room(kind, false));
            let inside = can_read_channel(&actor, room(kind, true));
            assert_eq!(outside, kind == ChannelKind::Public && !role.guest());
            let for_guests = matches!(kind, ChannelKind::Client | ChannelKind::Direct);
            assert_eq!(inside, !role.guest() || for_guests, "{role:?} in {kind:?}");
        }
    }
}

#[test]
fn a_right_to_post_publicly_is_about_public_channels_only() {
    let rights = RoleKind::Member
        .rights()
        .with(Permission::PostPublicly, Level::No);
    let quiet = holding(RoleKind::Custom, rights);
    assert!(can_read_channel(&quiet, room(ChannelKind::Public, true)));
    assert!(!can_post(&quiet, room(ChannelKind::Public, true)));
    assert!(can_post(&quiet, room(ChannelKind::Private, true)));
    assert!(can_post(&quiet, room(ChannelKind::Direct, true)));
    // Nothing a custom guest role allows opens a public channel.
    let rights = RoleKind::Guest
        .rights()
        .with(Permission::PostPublicly, Level::All)
        .with(Permission::CreateChannels, Level::All);
    let guest = holding(RoleKind::CustomGuest, rights);
    for kind in KINDS {
        assert!(!can_create_channel(&guest, kind));
        assert!(!can_post(&guest, room(kind, false)));
    }
    assert!(!can_post(&guest, room(ChannelKind::Public, true)));
    assert!(can_post(&guest, room(ChannelKind::Client, true)));
}

#[test]
fn channels_are_made_and_filled_by_colleagues() {
    let member = actor(RoleKind::Member);
    assert!(can_create_channel(&member, ChannelKind::Client));
    assert!(!can_create_channel(&member, ChannelKind::Direct));
    let add = |actor: &Actor, kind, inside, person, status| {
        can_add_to_channel(actor, room(kind, inside), person, status)
    };
    let guest = RoleKind::Guest;
    assert!(add(
        &member,
        ChannelKind::Public,
        false,
        member.kind,
        ACTIVE
    ));
    assert!(!add(
        &member,
        ChannelKind::Private,
        false,
        member.kind,
        ACTIVE
    ));
    assert!(add(
        &member,
        ChannelKind::Private,
        true,
        member.kind,
        ACTIVE
    ));
    assert!(!add(&member, ChannelKind::Public, true, guest, ACTIVE));
    assert!(!add(&member, ChannelKind::Private, true, guest, ACTIVE));
    assert!(add(&member, ChannelKind::Client, true, guest, ACTIVE));
    assert!(!add(
        &member,
        ChannelKind::Direct,
        true,
        member.kind,
        ACTIVE
    ));
    let suspended = MembershipStatus::Archived;
    assert!(!add(
        &member,
        ChannelKind::Public,
        true,
        member.kind,
        suspended
    ));
    assert!(!add(
        &actor(guest),
        ChannelKind::Client,
        true,
        guest,
        ACTIVE
    ));

    assert!(can_open_direct(&member, OTHER, ACTIVE));
    assert!(!can_open_direct(&member, ME, ACTIVE));
    assert!(!can_open_direct(&member, OTHER, suspended));
    assert!(!can_open_direct(&actor(guest), OTHER, ACTIVE));
}

#[test]
fn managing_needs_the_maker_or_someone_who_runs_the_workspace() {
    let (member, admin) = (actor(RoleKind::Member), actor(RoleKind::Admin));
    let private = room(ChannelKind::Private, true);
    assert!(can_manage_channel(&member, private, Some(ME)));
    assert!(!can_manage_channel(&member, private, Some(OTHER)));
    assert!(can_manage_channel(&admin, private, Some(OTHER)));
    // An admin outside a private channel does not even see it.
    let outside = room(ChannelKind::Private, false);
    assert!(!can_manage_channel(&admin, outside, Some(ME)));
    assert!(!can_manage_channel(
        &admin,
        room(ChannelKind::Direct, true),
        Some(ME)
    ));
    // Anyone leaves, only managers take others out, and nobody leaves a direct channel.
    assert!(can_remove_from_channel(&member, private, Some(OTHER), ME));
    assert!(!can_remove_from_channel(
        &member,
        private,
        Some(OTHER),
        OTHER
    ));
    assert!(can_remove_from_channel(&admin, private, None, OTHER));
    let direct = room(ChannelKind::Direct, true);
    assert!(!can_remove_from_channel(&member, direct, None, ME));
}

#[test]
fn messages_change_through_their_author_and_go_through_managers_too() {
    let (member, admin) = (actor(RoleKind::Member), actor(RoleKind::Admin));
    let public = room(ChannelKind::Public, true);
    assert!(can_edit_message(&member, public, ME));
    assert!(!can_edit_message(&admin, public, OTHER));
    assert!(can_delete_message(&member, public, ME));
    assert!(!can_delete_message(&member, public, OTHER));
    assert!(can_delete_message(&admin, public, OTHER));
    let elsewhere = room(ChannelKind::Private, false);
    assert!(!can_delete_message(&admin, elsewhere, OTHER));
    assert!(!can_edit_message(&member, elsewhere, ME));
    // What a manager took down stays down for its author.
    assert!(!can_restore_message(&member, public, OTHER));
    assert!(can_restore_message(&member, public, ME));
    assert!(can_restore_message(&admin, public, OTHER));
    let mine = Room {
        manages: true,
        ..public
    };
    assert!(can_moderate_channel(&member, mine));
    assert!(!can_restore_message(&member, mine, OTHER), "of an admin");
    assert!(can_mark_message(&member, public));
    assert!(!can_mark_message(
        &actor(RoleKind::Guest),
        room(ChannelKind::Client, true)
    ));
    for role in ROLES {
        let gone = Actor {
            status: MembershipStatus::Archived,
            ..actor(role)
        };
        for kind in KINDS {
            let room = room(kind, true);
            assert!(!can_read_channel(&gone, room) && !can_post(&gone, room));
            assert!(!can_edit_message(&gone, room, ME) && !can_delete_message(&gone, room, ME));
        }
    }
}

#[test]
fn a_pair_has_one_direct_channel() {
    let id = |n: u128| {
        UserId::from_uuid(Uuid::from_u128(
            0x0190_0000_0000_7000_8000_0000_0000_0000 | n,
        ))
    };
    let mut seen = std::collections::HashSet::new();
    assert!(!is_direct(ChannelId::from_uuid(id(1).as_uuid())));
    for a in 0..60 {
        for b in 0..a {
            let channel = direct_channel(id(a), id(b));
            assert_eq!(channel, direct_channel(id(b), id(a)));
            assert_eq!(channel.to_string().parse(), Ok(channel));
            assert!(seen.insert(channel) && is_direct(channel));
        }
    }
}

#[test]
fn text_names_and_topics_have_limits() {
    assert_eq!(message_text("  hi ", false), Ok("hi"));
    assert_eq!(message_text("  ", false), Err(DomainError::EmptyMessage));
    assert_eq!(message_text("  ", true), Ok(""));
    let long = "न".repeat(MESSAGE_MAX + 1);
    assert_eq!(message_text(&long, true), Err(DomainError::MessageTooLong));
    assert_eq!(channel_name(" Finance, Q1! ").as_deref(), Ok("finance-q1"));
    assert_eq!(channel_name("काठमाडौं टोली").as_deref(), Ok("काठमाडौं-टोली"));
    assert_eq!(channel_name("--"), Err(DomainError::EmptyName));
    let long = "a".repeat(CHANNEL_NAME_MAX + 1);
    assert_eq!(channel_name(&long), Err(DomainError::NameTooLong));
    assert_eq!(channel_topic(" News "), Ok("News"));
    assert_eq!(channel_topic("a\nb"), Err(DomainError::InvalidName));
}

#[test]
fn settings_say_what_rings() {
    assert!(Notify::All.rings(false) && Notify::All.rings(true));
    assert!(!Notify::Mentions.rings(false) && Notify::Mentions.rings(true));
    assert!(!Notify::Nothing.rings(true));
}

#[test]
fn programs_are_known_by_name_and_by_content() {
    for name in [
        "a.exe",
        "a.EXE",
        "a.exe. .",
        "report.pdf.scr",
        "run.ps1",
        "a.exe::$DATA",
        "x.jar",
    ] {
        assert!(is_program(name, b"hello"), "{name}");
    }
    let mut windows = b"MZ\x90\0\x03".to_vec();
    windows.resize(200, 0);
    let heads: [&[u8]; 4] = [
        &windows,
        b"\x7fELF\x02",
        b"#!/bin/sh\n",
        b"\xcf\xfa\xed\xfe\x07",
    ];
    for head in heads {
        assert!(is_program("holiday.jpg", head));
    }
    for (name, head) in [
        ("holiday.jpg", b"\xff\xd8\xff\xe0".as_slice()),
        (
            "MZ notes.txt",
            b"MZ is a region of the country and a fine one",
        ),
        ("exe", b""),
        ("notes about .exe files.txt", b"text"),
        ("plan.pdf", b"%PDF-1.7"),
    ] {
        assert!(!is_program(name, head), "{name}");
    }
}

#[test]
fn a_program_is_known_by_the_name_it_gets_on_a_disk() {
    let long = format!("notes.bat{}", " and more words".repeat(3));
    let cut = format!("{}.hta{}", "x".repeat(116), "y".repeat(40));
    for name in [
        "invoice.bat\u{200e}",
        "invoice.b\u{202e}at",
        "invoice.\u{2066}hta",
        &cut,
    ] {
        let kept = crate::disk_name(name);
        assert!(is_program(name, b"words"), "{name:?} is kept as {kept}");
    }
    assert!(!is_program(&long, b"words"));
}

#[test]
fn files_wait_up_to_a_number_and_a_size() {
    let largest = i64::try_from(CHAT_FILE_MAX_BYTES).unwrap();
    // Two messages full of the largest files.
    assert!(may_wait(19, 19 * largest, largest));
    assert!(!may_wait(20, 20 * largest, largest));
    assert!(may_wait(UNSENT_FILES_MAX - 1, 0, 0));
    assert!(!may_wait(UNSENT_FILES_MAX, 0, 0));
}

#[test]
fn guests_answer_but_begin_nothing_and_bring_nobody() {
    for role in ROLES {
        let actor = actor(role);
        assert_eq!(can_start_chats(&actor), !role.guest(), "{role:?}");
        assert_eq!(can_open_direct(&actor, OTHER, ACTIVE), !role.guest());
        for kind in KINDS {
            for member in [false, true] {
                let room = room(kind, member);
                let someone = ROLES
                    .into_iter()
                    .any(|person| can_add_to_channel(&actor, room, person, ACTIVE));
                assert_eq!(
                    can_add_people(&actor, room),
                    someone,
                    "{role:?} in {room:?}"
                );
                assert!(!(role.guest() && someone));
            }
        }
    }
    let gone = Actor {
        status: MembershipStatus::Archived,
        ..actor(RoleKind::Member)
    };
    assert!(!can_start_chats(&gone));
    assert!(!can_add_people(&gone, room(ChannelKind::Public, true)));
}

#[test]
fn any_emoji_answers_a_message_and_nothing_else_does() {
    // What older apps send and what is stored since then stays the same text.
    for emoji in MESSAGE_EMOJI {
        assert_eq!(message_emoji(emoji), Some(emoji));
    }
    for emoji in ["🦄", "👍🏽", "👩🏻\u{200D}💻", "🏳️\u{200D}🌈", "🇳🇵", "1️⃣"]
    {
        assert_eq!(message_emoji(emoji), Some(emoji), "{emoji}");
    }
    // One written without the sign that makes it colourful is the same one.
    assert_eq!(message_emoji("\u{2764}"), Some("\u{2764}\u{FE0F}"));
    for other in [
        "", "no", ":rocket:", "rocket", "a", "1", "🚀🚀", " 🚀", "🚀 ", "\u{200D}",
    ] {
        assert_eq!(message_emoji(other), None, "{other:?}");
    }
}

/// The database takes up to 16 characters for one.
#[test]
fn the_longest_emoji_fits_where_it_is_stored() {
    let tones = emojis::iter().flat_map(|emoji| emoji.skin_tones().into_iter().flatten());
    let all = emojis::iter().chain(tones);
    let longest = all.map(|emoji| emoji.as_str().chars().count()).max();
    assert!(
        longest.is_some_and(|longest| (9..=16).contains(&longest)),
        "{longest:?}"
    );
}

#[test]
fn a_channel_may_be_written_by_chosen_people_only() {
    for role in ROLES {
        let actor = actor(role);
        for kind in KINDS {
            let open = room(kind, true);
            assert_eq!(open.written_by(Writers::Everyone, false), open);
            assert_eq!(open.written_by(Writers::Chosen, true), open);
            let closed = open.written_by(Writers::Chosen, false);
            let runs = matches!(role, RoleKind::Owner | RoleKind::Admin);
            let reads = can_read_channel(&actor, open);
            assert_eq!(can_read_channel(&actor, closed), reads);
            assert_eq!(
                can_post(&actor, closed),
                runs && can_post(&actor, open),
                "{role:?} in {kind:?}"
            );
            assert!(!can_edit_message(&actor, closed, ME) || runs);
            assert!(!can_mark_message(&actor, closed) || runs);
            // What they wrote before goes on being theirs to take back.
            assert_eq!(can_delete_message(&actor, closed, ME), reads);
        }
    }
    // Being chosen opens nothing else.
    let guest = actor(RoleKind::Guest);
    let chosen = room(ChannelKind::Public, true).written_by(Writers::Chosen, true);
    assert!(!can_post(&guest, chosen));
    let outside = room(ChannelKind::Private, false).written_by(Writers::Chosen, true);
    assert!(!can_post(&actor(RoleKind::Admin), outside));
}

#[test]
fn telling_everyone_needs_the_right_and_a_place_to_write() {
    for role in ROLES {
        let actor = actor(role);
        for kind in KINDS {
            for member in [false, true] {
                let open = room(kind, member);
                let loud = matches!(role, RoleKind::Owner | RoleKind::Admin | RoleKind::TeamLead);
                let expected = loud && kind != ChannelKind::Direct && can_post(&actor, open);
                assert_eq!(can_shout(&actor, open), expected, "{role:?} in {open:?}");
                let closed = open.written_by(Writers::Chosen, false);
                let expected = expected && can_post(&actor, closed);
                assert_eq!(can_shout(&actor, closed), expected);
            }
        }
    }
    let rights = RoleKind::Member
        .rights()
        .with(Permission::TellEveryone, Level::All);
    let loud = holding(RoleKind::Custom, rights);
    assert!(can_shout(&loud, room(ChannelKind::Private, true)));
    let guest = holding(
        RoleKind::CustomGuest,
        rights.held(RoleKind::CustomGuest, false),
    );
    assert!(!can_shout(&guest, room(ChannelKind::Client, true)));
}

#[test]
fn a_reply_stays_where_the_message_is() {
    let id = |n| MessageId::from_uuid(Uuid::from_u128(n));
    let (root, answer) = (id(1), id(2));
    assert!(can_reply(None, root, None));
    assert!(can_reply(Some(root), root, None));
    assert!(can_reply(Some(root), answer, Some(root)));
    // Out of a thread, into one, and across two.
    assert!(!can_reply(None, answer, Some(root)));
    assert!(!can_reply(Some(root), id(3), None));
    assert!(!can_reply(Some(root), answer, Some(id(3))));
}

#[test]
fn a_channel_is_muted_for_a_year_at_most() {
    let now = 1_800_000_000_000;
    assert!(can_mute(now + MUTE_MAX_MS, now) && can_mute(0, now) && can_mute(i64::MIN, now));
    assert!(!can_mute(now + MUTE_MAX_MS + 1, now) && !can_mute(i64::MAX, now));
}

#[test]
fn who_writes_is_everyone_where_a_newer_answer_is_not_known() {
    let read = |raw: &str| {
        let value = serde::de::value::StrDeserializer::<serde::de::value::Error>::new(raw);
        Writers::deserialize(value).ok()
    };
    assert_eq!(read("Chosen"), Some(Writers::Chosen));
    assert_eq!(read("Leads"), Some(Writers::Everyone));
}

#[test]
fn only_a_conversation_of_two_has_no_voice_and_twenty_five_fit() {
    for kind in KINDS {
        assert_eq!(can_have_voice(kind), kind != ChannelKind::Direct);
    }
    assert!(voice_has_room(0, None) && voice_has_room(VOICE_MAX - 1, None));
    assert!(!voice_has_room(VOICE_MAX, None) && !voice_has_room(VOICE_MAX + 1, None));
    assert!(voice_has_room(1, Some(2)) && !voice_has_room(2, Some(2)));
}

/// Listening is reading, speaking is writing: no role hears a channel it may not read, and no
/// role speaks where it does not hear.
#[test]
fn who_listens_and_who_speaks() {
    for role in ROLES {
        for kind in KINDS.into_iter().filter(|&kind| can_have_voice(kind)) {
            for member in [false, true] {
                let place = room(kind, member);
                let actor = actor(role);
                assert!(!can_post(&actor, place) || can_read_channel(&actor, place));
                let mut gone = actor;
                gone.status = MembershipStatus::Archived;
                assert!(!can_read_channel(&gone, place) && !can_post(&gone, place));
            }
        }
    }
}
