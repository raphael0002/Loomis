use std::collections::HashSet;

use domain::{MembershipStatus, NotificationId, WorkspaceRole};
use protocol::{Change, ChannelMemberRow, ChannelNotifyRow, MemberRow, MessageEvent, Mutation};
use uuid::Uuid;

use super::*;

const ME: UserId = UserId::from_uuid(Uuid::from_u128(1));
const OTHER: UserId = UserId::from_uuid(Uuid::from_u128(2));
const ROOM: ChannelId = ChannelId::from_uuid(Uuid::from_u128(50));

fn mid(n: u128) -> MessageId {
    MessageId::from_uuid(Uuid::from_u128(
        0x0190_0000_0000_7000_8000_0000_0000_0000 | n,
    ))
}

fn channel(id: ChannelId, kind: ChannelKind) -> Row {
    Row::Channel(ChannelRow {
        id,
        kind,
        name: "design".into(),
        topic: String::new(),
        creator: None,
        created_ms: 0,
        archived: false,
        writers: Writers::Everyone,
        voice: false,
        call_places: None,
    })
}

fn joined(channel: ChannelId, user: UserId) -> Row {
    Row::ChannelMember(ChannelMemberRow {
        channel,
        user,
        removed: false,
        writes: false,
        manager: false,
    })
}

/// Message `n`, numbered `n`, by the other person.
fn said(n: i64) -> MessageRow {
    MessageRow {
        id: mid(u128::try_from(n).unwrap()),
        channel: ROOM,
        author: OTHER,
        number: n,
        text: format!("m{n}"),
        thread: None,
        reply_to: None,
        shout: None,
        event: None,
        call: None,
        poll: None,
        created_ms: n,
        edited_ms: None,
        deleted: false,
        mentions: Vec::new(),
        files: Vec::new(),
        card: None,
        shared: None,
        pinned: None,
        decided: None,
        reactions: Vec::new(),
        replies: 0,
        repliers: Vec::new(),
        last_reply_ms: None,
    }
}

fn answer(n: i64, root: i64) -> MessageRow {
    MessageRow {
        thread: Some(said(root).id),
        ..said(n)
    }
}

fn model(messages: impl IntoIterator<Item = i64>) -> Model {
    let mut rows = vec![channel(ROOM, ChannelKind::Public), joined(ROOM, ME)];
    rows.extend(messages.into_iter().map(|n| Row::Message(said(n))));
    Model::new(ME, rows, 1)
}

fn stream(model: &mut Model, row: Row) {
    let sync_id = model.cursor() + 1;
    model.apply(&[Change { sync_id, row }], sync_id);
}

fn push(model: &mut Model, op: Op) -> Uuid {
    let id = Uuid::now_v7();
    model.push(Mutation { id, op });
    id
}

fn post(id: MessageId, text: &str) -> Op {
    Op::PostMessage {
        id,
        channel: ROOM,
        thread: None,
        text: text.into(),
        mentions: Vec::new(),
        files: Vec::new(),
        card: None,
        share: None,
        reply_to: None,
        quiet: false,
        shout: None,
    }
}

fn numbers(messages: &[&MessageRow]) -> Vec<i64> {
    messages.iter().map(|m| m.number).collect()
}

fn page(model: &mut Model, before: Option<i64>, rows: Vec<MessageRow>, older: Option<i64>) {
    model.load_messages(
        &MessageScope::Channel { channel: ROOM },
        before,
        rows,
        older,
    );
}

#[test]
fn the_servers_number_orders_messages_and_waiting_ones_come_last() {
    let mut model = model([5, 3, 4]);
    let (first, second) = (mid(1_000), mid(1_001));
    push(&mut model, post(first, "one"));
    push(&mut model, post(second, "two"));
    // Made after ours, numbered before them.
    stream(&mut model, Row::Message(said(6)));
    let shown = model.messages(ROOM);
    assert_eq!(numbers(&shown), [3, 4, 5, 6, 0, 0]);
    assert_eq!((shown[4].id, shown[5].id), (first, second));
    assert_eq!(model.delivery(shown[4]), Delivery::Sending);
    // The server's row takes the place of the one being sent.
    let mine = MessageRow {
        id: first,
        author: ME,
        ..said(7)
    };
    stream(&mut model, Row::Message(mine));
    let shown = model.messages(ROOM);
    assert_eq!(numbers(&shown), [3, 4, 5, 6, 7, 0]);
    assert_eq!(model.delivery(shown[4]), Delivery::Sent);
}

#[test]
fn a_refused_message_goes_and_a_deleted_one_comes_back_with_undo() {
    let mut model = model([1]);
    let refused = push(&mut model, post(mid(1_000), "no"));
    assert!(model.reject(refused));
    assert_eq!(numbers(&model.messages(ROOM)), [1]);
    let delete = |deleted| Op::DeleteMessage {
        id: mid(1),
        deleted,
    };
    assert_eq!(model.inverse(&delete(true)), Some(delete(false)));
    push(&mut model, delete(true));
    assert_eq!(model.messages(ROOM).len(), 0);
    push(&mut model, delete(false));
    assert_eq!(model.messages(ROOM)[0].text, "m1");
}

#[test]
fn a_deleted_message_shows_only_while_it_has_answers() {
    let mut model = model([1, 2]);
    let gone = |n, replies| Row::Message(MessageRow { replies, ..said(n) }.emptied());
    stream(&mut model, gone(1, 0));
    stream(&mut model, gone(2, 1));
    let shown = model.messages(ROOM);
    assert_eq!(numbers(&shown), [2]);
    assert_eq!(shown[0].text.len(), 0);
}

#[test]
fn older_pages_join_without_a_gap() {
    let scope = MessageScope::Channel { channel: ROOM };
    let mut model = model(31..=60);
    assert!(model.has_older_messages(&scope));
    assert_eq!(model.ask_older_messages(&scope), Some(31));
    // Once at a time.
    assert_eq!(model.ask_older_messages(&scope), None);
    page(
        &mut model,
        Some(31),
        (11..=30).map(said).collect(),
        Some(11),
    );
    assert_eq!(
        numbers(&model.messages(ROOM)),
        (11..=60).collect::<Vec<_>>()
    );
    // An answer to a question asked before the rows were replaced.
    page(&mut model, Some(31), vec![said(2)], Some(2));
    assert_eq!(model.messages(ROOM).len(), 50);
    // A change to one still on the server does not make a hole.
    stream(&mut model, Row::Message(said(4)));
    assert_eq!(model.messages(ROOM).len(), 50);
    assert_eq!(model.ask_older_messages(&scope), Some(11));
    page(&mut model, Some(11), (1..=10).map(said).collect(), None);
    assert_eq!(numbers(&model.messages(ROOM)), (1..=60).collect::<Vec<_>>());
    assert!(!model.has_older_messages(&scope));
}

#[test]
fn only_what_leaves_no_gap_goes_to_the_cache() {
    let mut model = model([10, 11]);
    assert!(model.caches(&Row::Message(said(12))));
    assert!(!model.caches(&Row::Message(said(4))));
    assert!(!model.caches(&Row::Message(answer(12, 10))));
    // Older ones that were only loaded do not count: they are not in the cache.
    page(&mut model, Some(10), vec![said(3), said(4)], None);
    assert!(!model.caches(&Row::Message(said(4))));
}

#[test]
fn a_marked_message_from_long_ago_is_not_in_the_list() {
    let mut model = model([10]);
    let pinned = MessageRow {
        pinned: Some(Mark { by: ME, at_ms: 0 }),
        ..said(2)
    };
    let details = MessageScope::Details { channel: ROOM };
    model.load_messages(&details, None, vec![pinned], None);
    assert_eq!(numbers(&model.messages(ROOM)), [10]);
    assert_eq!(numbers(&model.marked_messages(ROOM)), [2]);
}

#[test]
fn unread_counts_follow_reading_and_the_channels_setting() {
    let mut model = model([1, 2, 3]);
    let count = |model: &Model| model.unread_channels().get(&ROOM).copied();
    assert_eq!(count(&model).unwrap().messages, 3);
    let notice = ChatNoticeRow {
        id: NotificationId::from_uuid(Uuid::from_u128(9)),
        user: ME,
        kind: ChatNoticeKind::Mention,
        channel: ROOM,
        message: mid(3),
        number: 3,
        thread: None,
        actor: OTHER,
        created_ms: 3,
        read: false,
    };
    stream(&mut model, Row::ChatNotice(notice));
    assert_eq!(count(&model).unwrap().to_me, 1);
    assert_eq!(model.unread_chat_notices(), 1);
    let notify = Notify::Nothing;
    let muted = push(
        &mut model,
        Op::SetChannelNotify {
            channel: ROOM,
            notify,
        },
    );
    assert_eq!(count(&model), None);
    model.reject(muted);
    let read = model.read_channel(ROOM).unwrap();
    assert_eq!(
        read,
        Op::ReadChannel {
            channel: ROOM,
            up_to: 3
        }
    );
    push(&mut model, read);
    assert_eq!(count(&model), None);
    assert_eq!(model.unread_chat_notices(), 0);
    assert_eq!(model.read_channel(ROOM), None);
    // Another device that read less does not take it back.
    let less = ChannelReadRow {
        channel: ROOM,
        user: ME,
        up_to: 2,
        back: false,
    };
    stream(&mut model, Row::ChannelRead(less));
    assert_eq!(model.read_up_to(ROOM), 3);
}

#[test]
fn a_direct_message_is_seen_once_the_other_person_read_it() {
    let direct = direct_channel(ME, OTHER);
    let mut model = Model::new(ME, Vec::new(), 1);
    push(&mut model, Op::OpenDirect { user: OTHER });
    assert_eq!(model.direct_with(direct), Some(OTHER));
    let mine = MessageRow {
        channel: direct,
        author: ME,
        ..said(1)
    };
    stream(&mut model, Row::Message(mine));
    assert_eq!(
        model.delivery(model.message(mid(1)).unwrap()),
        Delivery::Sent
    );
    let seen = ChannelReadRow {
        channel: direct,
        user: OTHER,
        up_to: 1,
        back: false,
    };
    stream(&mut model, Row::ChannelRead(seen));
    assert_eq!(
        model.delivery(model.message(mid(1)).unwrap()),
        Delivery::Seen
    );
}

#[test]
fn what_rings() {
    let mut model = model([1]);
    let mention = MessageRow {
        mentions: vec![ME],
        ..said(2)
    };
    assert!(model.rings(&said(2), false) && model.rings(&mention, false));
    let mine = MessageRow {
        author: ME,
        ..said(2)
    };
    assert!(!model.rings(&mine, false) && !model.rings(&said(1), false));
    // An answer to someone else is no news.
    assert!(!model.rings(&answer(2, 1), false));
    let notify = Notify::Mentions;
    push(
        &mut model,
        Op::SetChannelNotify {
            channel: ROOM,
            notify,
        },
    );
    assert!(!model.rings(&said(2), false) && model.rings(&mention, false));
}

#[test]
fn typing_ends_with_the_message_or_with_time() {
    let mut model = model([1]);
    model.hear_typing(ROOM, None, OTHER, 1_000);
    assert_eq!(model.typing(ROOM, None, 1_500), [OTHER]);
    assert_eq!(model.typing(ROOM, Some(mid(1)), 1_500).len(), 0);
    assert_eq!(model.typing(ROOM, None, 1_000 + TYPING_MS).len(), 0);
    stream(&mut model, Row::Message(said(2)));
    assert_eq!(model.typing(ROOM, None, 1_500).len(), 0);
}

#[test]
fn reactions_marks_and_saves_show_at_once_and_undo() {
    let mut model = model([1]);
    let emoji = "🎉".to_owned();
    let react = Op::ReactToMessage {
        id: mid(1),
        emoji,
        on: true,
    };
    for op in [
        react,
        Op::PinMessage {
            id: mid(1),
            on: true,
        },
        Op::DecideMessage {
            id: mid(1),
            on: true,
        },
        Op::SaveMessage {
            id: mid(1),
            on: true,
        },
    ] {
        let undo = model.inverse(&op).unwrap();
        push(&mut model, op);
        assert_ne!(model.inverse(&undo), Some(undo.clone()));
        let message = model.message(mid(1)).unwrap();
        let changed = !message.reactions.is_empty()
            || message.pinned.is_some()
            || message.decided.is_some()
            || model.is_saved(mid(1));
        assert!(changed);
        push(&mut model, undo);
        assert_eq!(model.message(mid(1)), Some(&said(1)));
        assert!(!model.is_saved(mid(1)));
    }
}

#[test]
fn saved_and_mentioned_messages_that_are_not_here_are_asked_for() {
    let mut model = model([10]);
    let saved = |n| {
        Row::SavedMessage(SavedMessageRow {
            message: mid(n),
            channel: ROOM,
            user: ME,
            saved_ms: 0,
            removed: false,
        })
    };
    stream(&mut model, saved(10));
    stream(&mut model, saved(3));
    let missing = model.missing_messages(&HashSet::new());
    assert_eq!(missing, [mid(3)]);
    assert_eq!(
        model
            .missing_messages(&missing.iter().copied().collect())
            .len(),
        0
    );
    let scope = MessageScope::Exactly { ids: missing };
    model.load_messages(&scope, None, vec![said(3).emptied()], None);
    assert_eq!(model.saved_messages().len(), 1);
}

#[test]
fn who_can_be_mentioned_reads_the_channel() {
    let member = |user, role| {
        Row::Member(MemberRow {
            user,
            role,
            name: String::new(),
            status: MembershipStatus::Active,
            email: String::new(),
            invited: false,
            finance: false,
            role_id: None,
            lead: None,
            title: String::new(),
            starts: None,
            ends: None,
            week_minutes: 2400,
            picture: None,
        })
    };
    let guest = UserId::from_uuid(Uuid::from_u128(3));
    let private = ChannelId::from_uuid(Uuid::from_u128(51));
    let model = Model::new(
        ME,
        vec![
            member(ME, WorkspaceRole::Member),
            member(OTHER, WorkspaceRole::Member),
            member(guest, WorkspaceRole::Guest),
            channel(ROOM, ChannelKind::Public),
            channel(private, ChannelKind::Private),
            joined(private, ME),
        ],
        1,
    );
    assert_eq!(model.channel_readers(ROOM), [OTHER]);
    assert_eq!(model.channel_readers(private).len(), 0);
}

#[test]
fn a_change_to_an_old_message_does_not_pass_for_history() {
    let scope = MessageScope::Channel { channel: ROOM };
    let mut model = model([]);
    // The first message ever got a reaction: it streams again, long after the rest.
    stream(&mut model, Row::Message(said(1)));
    stream(&mut model, Row::Message(said(90)));
    assert!(!model.caches(&Row::Message(said(1))));
    assert!(!model.caches(&Row::Message(said(91))));
    assert!(model.lacks_messages(ROOM));
    assert_eq!(model.missing_channels(&HashSet::new()), [ROOM]);
    page(&mut model, None, (41..=90).map(said).collect(), Some(41));
    assert_eq!(numbers(&model.messages(ROOM))[0], 41);
    assert!(model.has_older_messages(&scope));
    // The newest page is what the cache may go on from.
    assert!(model.caches(&Row::Message(said(91))));
    assert!(!model.caches(&Row::Message(said(1))));
    assert_eq!(model.missing_channels(&HashSet::new()), []);
}

#[test]
fn opening_a_channel_asks_however_many_messages_came_live() {
    let mut model = model([]);
    for n in 100..=140 {
        stream(&mut model, Row::Message(said(n)));
    }
    assert!(model.lacks_messages(ROOM));
    page(&mut model, None, (91..=140).map(said).collect(), Some(91));
    assert!(!model.lacks_messages(ROOM));
    assert!(model.has_older_messages(&MessageScope::Channel { channel: ROOM }));
}

#[test]
fn a_channel_is_loaded_once_its_newest_page_came() {
    let scope = MessageScope::Channel { channel: ROOM };
    let mut model = model([]);
    assert!(!model.is_loaded(&scope));
    let decision = MessageRow {
        decided: Some(Mark { by: ME, at_ms: 0 }),
        ..said(4)
    };
    let details = MessageScope::Details { channel: ROOM };
    model.load_messages(&details, None, vec![decision], None);
    assert_eq!(model.messages(ROOM).len(), 1);
    assert!(!model.is_loaded(&scope), "one row is not the history");
    page(&mut model, None, Vec::new(), None);
    assert!(model.is_loaded(&scope), "an empty channel is loaded too");
}

#[test]
fn a_message_is_absent_only_once_the_server_answered_without_it() {
    let mut model = model([1]);
    let ids = vec![mid(7), mid(8)];
    let asked = MessageScope::Exactly { ids: ids.clone() };
    assert!(!model.is_absent(mid(7)));
    model.load_messages(&asked, None, vec![said(8)], Some(8));
    assert!(!model.is_absent(mid(7)), "the answer was cut");
    model.load_messages(&asked, None, vec![said(8)], None);
    assert!(model.is_absent(mid(7)));
    assert!(!model.is_absent(mid(8)));
    model.expect_messages(&ids);
    assert!(!model.is_absent(mid(7)), "asked again");
}

#[test]
fn the_decision_log_is_the_last_decided_first_and_stays_current() {
    let mut model = model([10]);
    let decided = |number: i64, at_ms: i64| MessageRow {
        decided: Some(Mark { by: ME, at_ms }),
        ..said(number)
    };
    assert!(!model.has_decisions());
    // Out of reach and unopened: not kept until the log is asked for.
    assert!(!model.keeps_message(&decided(4, 1)));
    let page = vec![decided(3, 5), decided(2, 9)];
    model.load_messages(&MessageScope::Decisions, None, page, None);
    assert!(model.has_decisions() && !model.has_more_decisions());
    assert_eq!(numbers(&model.decisions()), [2, 3]);
    assert_eq!(numbers(&model.messages(ROOM)), [10], "no gap opens");
    assert!(model.keeps_message(&decided(4, 1)));
    let gone = MessageRow {
        deleted: true,
        ..decided(2, 9)
    };
    model.load_messages(&MessageScope::Decisions, None, vec![gone], None);
    assert_eq!(numbers(&model.decisions()), [3]);
    model.load_messages(&MessageScope::Decisions, None, vec![decided(3, 5)], Some(3));
    assert!(model.has_decisions() && model.has_more_decisions());
}

#[test]
fn the_last_message_of_a_channel_may_be_an_answer_but_not_a_deleted_one() {
    let at = |n: i64, created_ms| MessageRow {
        created_ms,
        ..said(n)
    };
    let mut model = Model::new(
        ME,
        vec![
            channel(ROOM, ChannelKind::Public),
            joined(ROOM, ME),
            Row::Message(at(1, 10)),
            Row::Message(MessageRow {
                thread: Some(mid(1)),
                ..at(2, 30)
            }),
            Row::Message(at(3, 20)),
            Row::Message(MessageRow {
                deleted: true,
                ..at(4, 40)
            }),
        ],
        1,
    );
    let last = |model: &Model| model.last_messages().get(&ROOM).map(|m| m.id);
    assert_eq!(last(&model), Some(mid(2)));
    let new = MessageId::from_uuid(Uuid::now_v7());
    push(&mut model, post(new, "now"));
    assert_eq!(last(&model), Some(new));
}

fn stored_file(n: u128) -> MessageFile {
    MessageFile {
        id: AttachmentId::from_uuid(Uuid::from_u128(n)),
        name: "plan.pdf".into(),
        mime: "application/pdf".into(),
        voice: None,
        size: 3,
    }
}

fn replying(n: i64, to: i64) -> MessageRow {
    MessageRow {
        reply_to: Some(said(to).id),
        ..said(n)
    }
}

/// The rows a restart takes from the cache, or a snapshot brings.
fn restarted(rows: Vec<Row>) -> Model {
    let mut model = Model::new(ME, Vec::new(), 1);
    model.replace(rows.clone(), 2);
    let cached = Model::new(ME, rows, 2);
    for m in [&model, &cached] {
        assert_eq!(m.read_up_to(ROOM), model.read_up_to(ROOM));
    }
    cached
}

#[test]
fn a_reply_shows_at_once_and_its_line_follows_the_original() {
    let mut model = model([81, 82, 83]);
    let id = mid(1_000);
    let mut op = post(id, "yes");
    if let Op::PostMessage {
        reply_to, shout, ..
    } = &mut op
    {
        (*reply_to, *shout) = (Some(mid(81)), Some(Shout::Here));
    }
    let sent = push(&mut model, op);
    let text = |model: &Model| match model.replied(model.message(id).unwrap()) {
        Replied::Here(original) => original.text.clone(),
        other => format!("{other:?}"),
    };
    assert_eq!(text(&model), "m81");
    assert_eq!(model.message(id).unwrap().shout, Some(Shout::Here));
    let edited = MessageRow {
        text: "m81, better".into(),
        ..said(81)
    };
    stream(&mut model, Row::Message(edited));
    assert_eq!(text(&model), "m81, better");
    stream(&mut model, Row::Message(said(81).emptied()));
    assert_eq!(text(&model), "Deleted");
    assert!(model.reject(sent));
    assert_eq!(model.message(id), None);

    // One from long ago is asked for; if the server has not got it, it was deleted.
    let old = replying(84, 77);
    assert_eq!(model.replied(&old), Replied::Unknown);
    let scope = MessageScope::Exactly { ids: vec![mid(77)] };
    model.load_messages(&scope, None, Vec::new(), None);
    assert_eq!(model.replied(&old), Replied::Deleted);
    model.load_messages(&scope, None, vec![said(77)], None);
    assert_eq!(model.replied(&old), Replied::Here(&said(77)));
    assert_eq!(model.replied(&said(84)), Replied::None);
    assert_eq!(
        numbers(&model.messages(ROOM)),
        [82, 83],
        "it is no part of the list"
    );
}

#[test]
fn a_message_passed_on_carries_its_files_and_when_it_was_written() {
    let first = MessageRow {
        files: vec![stored_file(7)],
        ..said(1)
    };
    let rows = vec![channel(ROOM, ChannelKind::Public), Row::Message(first)];
    let mut model = Model::new(ME, rows, 1);
    let share = |id, of| {
        let mut op = post(id, "");
        if let Op::PostMessage { share, .. } = &mut op {
            *share = Some(of);
        }
        op
    };
    push(&mut model, share(mid(1_000), mid(1)));
    let expected = SharedMessage {
        id: mid(1),
        channel: ROOM,
        author: OTHER,
        text: "m1".into(),
        created_ms: Some(1),
        files: vec![stored_file(7)],
    };
    let shared = |model: &Model, id| model.message(id).unwrap().shared.clone();
    assert_eq!(shared(&model, mid(1_000)), Some(expected.clone()));

    // One that is only here inside another, as someone passed it on from another channel.
    let carried = MessageRow {
        shared: Some(SharedMessage {
            id: mid(50),
            ..expected.clone()
        }),
        ..said(2)
    };
    stream(&mut model, Row::Message(carried));
    push(&mut model, share(mid(1_001), mid(50)));
    let expected = SharedMessage {
        id: mid(50),
        ..expected
    };
    assert_eq!(shared(&model, mid(1_001)), Some(expected));
}

#[test]
fn muting_ends_by_itself_and_keeps_the_choice_before_it() {
    let mut model = model([1]);
    let now = crate::now_ms();
    let notify = Notify::Mentions;
    push(
        &mut model,
        Op::SetChannelNotify {
            channel: ROOM,
            notify,
        },
    );
    let mute = |until_ms| Op::MuteChannel {
        channel: ROOM,
        until_ms,
    };
    let hour = mute(Some(now + 3_600_000));
    assert_eq!(model.inverse(&hour), Some(mute(None)));
    let muted = push(&mut model, hour);
    let mention = MessageRow {
        mentions: vec![ME],
        ..said(2)
    };
    assert!(model.is_quiet(ROOM) && !model.rings(&mention, true));
    assert_eq!(model.muted_until(ROOM), Some(now + 3_600_000));
    assert_eq!(model.channel_notify(ROOM), Notify::Mentions);
    assert_eq!(model.unread_channels().len(), 0);
    model.reject(muted);
    assert!(!model.is_quiet(ROOM));

    let row = |until| ChannelNotifyRow {
        channel: ROOM,
        user: ME,
        notify,
        muted_until_ms: Some(until),
        rings_off: false,
    };
    stream(&mut model, Row::ChannelNotify(row(now - 1)));
    assert_eq!(model.muted_until(ROOM), None, "it is over");
    assert!(!model.is_quiet(ROOM) && model.rings(&mention, false));
    assert_eq!(model.unread_channels()[&ROOM].messages, 1);

    let rows = vec![
        channel(ROOM, ChannelKind::Public),
        joined(ROOM, ME),
        Row::ChannelNotify(row(now + 60_000)),
    ];
    assert!(restarted(rows).is_quiet(ROOM));
}

#[test]
fn only_the_chosen_write_where_that_is_set() {
    let me = Row::Member(MemberRow {
        user: ME,
        role: WorkspaceRole::Member,
        name: String::new(),
        status: MembershipStatus::Active,
        email: String::new(),
        invited: false,
        finance: false,
        role_id: None,
        lead: None,
        title: String::new(),
        starts: None,
        ends: None,
        week_minutes: 2400,
        picture: None,
    });
    let rows = |mine: bool, creator| {
        vec![
            me.clone(),
            Row::Channel(ChannelRow {
                id: ROOM,
                kind: ChannelKind::Public,
                name: "news".into(),
                topic: String::new(),
                creator,
                created_ms: 0,
                archived: false,
                writers: Writers::Chosen,
                voice: false,
                call_places: None,
            }),
            joined(ROOM, OTHER),
            Row::ChannelMember(ChannelMemberRow {
                channel: ROOM,
                user: ME,
                removed: false,
                writes: mine,
                manager: false,
            }),
        ]
    };
    let may = |model: &Model| {
        let me = model.member(ME).unwrap();
        domain::can_post(&model.acting(me, None), model.room(ROOM).unwrap())
    };
    assert!(may(&restarted(rows(true, None))));
    assert!(may(&restarted(rows(false, Some(ME)))));
    let mut model = restarted(rows(false, None));
    assert!(!may(&model));
    assert_eq!(model.chosen_writers(ROOM), []);

    let allow = |writers, people| Op::SetChannelWriters {
        channel: ROOM,
        writers,
        people,
    };
    let both = allow(Writers::Chosen, vec![OTHER, ME]);
    let before = allow(Writers::Chosen, Vec::new());
    assert_eq!(model.inverse(&both), Some(before));
    let sent = push(&mut model, both);
    assert_eq!(model.chosen_writers(ROOM), [ME, OTHER]);
    assert!(may(&model));
    // A change to the channel meanwhile does not take it back.
    stream(&mut model, joined(ROOM, OTHER));
    assert!(may(&model));
    model.reject(sent);
    assert!(!may(&model));
    push(&mut model, allow(Writers::Everyone, Vec::new()));
    assert!(may(&model));
}

#[test]
fn marking_unread_goes_back_and_reading_on_goes_forward() {
    let mut model = model([1, 2, 3, 4]);
    let read = |up_to| Op::ReadChannel {
        channel: ROOM,
        up_to,
    };
    let unread = |id| Op::UnreadFrom { id };
    let count = |model: &Model| model.unread_channels().get(&ROOM).map_or(0, |u| u.messages);
    push(&mut model, read(4));
    assert_eq!((count(&model), model.first_unread(ROOM)), (0, None));
    assert_eq!(model.inverse(&unread(mid(3))), None);
    let marked = push(&mut model, unread(mid(3)));
    assert_eq!((model.read_up_to(ROOM), count(&model)), (2, 2));
    assert_eq!(model.first_unread(ROOM).unwrap().number, 3);
    // Whatever else comes in meanwhile.
    stream(&mut model, Row::Message(said(5)));
    page(&mut model, None, (1..=5).map(said).collect(), None);
    assert_eq!((model.read_up_to(ROOM), count(&model)), (2, 3));
    model.reject(marked);
    assert_eq!(model.read_up_to(ROOM), 4);

    push(&mut model, unread(mid(3)));
    push(&mut model, read(5));
    stream(&mut model, joined(ROOM, OTHER));
    page(&mut model, None, (1..=5).map(said).collect(), None);
    assert_eq!(model.read_up_to(ROOM), 5, "in the order they were made");
    // An answer, one still being sent and one that is not here mark nothing.
    stream(&mut model, Row::Message(answer(6, 1)));
    push(&mut model, post(mid(1_000), "mine"));
    for id in [mid(6), mid(1_000), mid(99)] {
        push(&mut model, unread(id));
        assert_eq!(model.read_up_to(ROOM), 5);
    }
}

#[test]
fn the_servers_word_on_going_back_counts_and_lasts() {
    let mut model = model([1, 2, 3, 4]);
    let row = |up_to, back| {
        Row::ChannelRead(ChannelReadRow {
            channel: ROOM,
            user: ME,
            up_to,
            back,
        })
    };
    stream(&mut model, row(4, false));
    stream(&mut model, row(1, true));
    assert_eq!(model.read_up_to(ROOM), 1);
    stream(&mut model, row(0, false));
    assert_eq!(model.read_up_to(ROOM), 1);
    stream(&mut model, row(3, false));
    assert_eq!(model.read_up_to(ROOM), 3);
    let rows = vec![
        channel(ROOM, ChannelKind::Public),
        joined(ROOM, ME),
        row(1, true),
    ];
    assert_eq!(restarted(rows).read_up_to(ROOM), 1);
}

#[test]
fn an_event_is_no_news() {
    let mut model = model([1]);
    let event = MessageRow {
        event: Some(MessageEvent::Pin),
        ..replying(2, 1)
    };
    assert!(!model.rings(&event, false));
    stream(&mut model, Row::Message(event));
    assert_eq!(numbers(&model.messages(ROOM)), [1, 2]);
    assert_eq!(model.unread_channels()[&ROOM].messages, 1);
    push(
        &mut model,
        Op::ReadChannel {
            channel: ROOM,
            up_to: 1,
        },
    );
    assert_eq!(model.unread_channels().len(), 0);
    assert_eq!(model.first_unread(ROOM), None);
}

#[test]
fn what_tells_this_person_rings_though_only_mentions_do() {
    let mut model = model([1]);
    let notify = Notify::Mentions;
    push(
        &mut model,
        Op::SetChannelNotify {
            channel: ROOM,
            notify,
        },
    );
    let shout = |to| MessageRow {
        shout: Some(to),
        ..said(2)
    };
    assert!(model.rings(&shout(Shout::Everyone), false));
    // Whom the server counts as online, and which reply is quiet, only its notice says.
    assert!(!model.rings(&shout(Shout::Here), false));
    assert!(model.rings(&shout(Shout::Here), true));
    assert!(!model.rings(&replying(2, 1), false));
    assert!(model.rings(&replying(2, 1), true));
    // An answer in a thread that somebody else began.
    assert!(model.rings(&answer(2, 1), true));
}

#[test]
fn the_last_pinned_comes_first() {
    let mut model = model([1, 2, 3]);
    let pinned = |n, at_ms| {
        Row::Message(MessageRow {
            pinned: Some(Mark { by: ME, at_ms }),
            ..said(n)
        })
    };
    for row in [pinned(1, 30), pinned(2, 10), pinned(3, 20)] {
        stream(&mut model, row);
    }
    assert_eq!(numbers(&model.pins(ROOM)), [1, 3, 2]);
    push(
        &mut model,
        Op::DeleteMessage {
            id: mid(3),
            deleted: true,
        },
    );
    assert_eq!(numbers(&model.pins(ROOM)), [1, 2]);
}

#[test]
fn any_emoji_answers_a_message_however_it_was_typed() {
    let mut model = model([1]);
    // A heart without the sign that asks for its colours.
    for emoji in ["\u{2764}", "\u{2764}\u{FE0F}", "🦩"] {
        push(
            &mut model,
            Op::ReactToMessage {
                id: mid(1),
                emoji: emoji.into(),
                on: true,
            },
        );
    }
    let shown = &model.message(mid(1)).unwrap().reactions;
    let shown: Vec<&str> = shown.iter().map(|r| r.emoji.as_str()).collect();
    assert_eq!(shown, ["❤️", "🦩"]);
}

#[test]
fn a_quiet_reply_in_a_thread_does_not_ring_for_who_began_it() {
    let mut model = model([1]);
    let began = MessageRow {
        author: ME,
        ..said(2)
    };
    stream(&mut model, Row::Message(began));
    assert!(model.rings(&answer(3, 2), false));
    let reply = MessageRow {
        reply_to: Some(mid(2)),
        ..answer(3, 2)
    };
    assert!(!model.rings(&reply, false), "it was sent quietly");
    assert!(model.rings(&reply, true));
}

#[test]
fn who_is_in_a_call_outlives_a_snapshot_and_ends_offline() {
    let mut model = model([1]);
    let other = ChannelId::from_uuid(Uuid::from_u128(51));
    assert!(!model.voice_offered());
    model.offer_voice();
    model.see_voice(OTHER, Some(ROOM));
    model.see_voice(ME, Some(ROOM));
    assert_eq!(model.in_voice(ROOM), [ME, OTHER]);
    let rows = vec![channel(ROOM, ChannelKind::Public), joined(ROOM, ME)];
    model.replace(rows, 2);
    assert_eq!(model.in_voice(ROOM), [ME, OTHER]);
    assert!(model.voice_offered());
    model.see_voice(OTHER, Some(other));
    assert_eq!(model.in_voice(ROOM), [ME], "in one call at a time");
    model.see_voice(ME, None);
    assert_eq!(model.in_voice(ROOM).len(), 0);
    model.forget_presence(0);
    assert_eq!(model.in_voice(other).len(), 0);
    assert!(!model.voice_offered());
}

#[test]
fn a_voice_channel_shows_as_one_before_the_server_answers() {
    let mut model = model([]);
    let id = ChannelId::from_uuid(mid(60).as_uuid());
    let op = Op::CreateChannel {
        id,
        kind: ChannelKind::Public,
        name: "standup".into(),
        topic: String::new(),
        members: Vec::new(),
        voice: true,
    };
    push(&mut model, op);
    assert!(model.channel(id).unwrap().voice);
}

/// The line of a call is written when it begins, and may be read long before a ring is missed.
#[test]
fn a_missed_call_waits_until_it_is_marked_read() {
    let mut model = model([1, 2]);
    let id = NotificationId::from_uuid(Uuid::from_u128(77));
    push(
        &mut model,
        Op::ReadChannel {
            channel: ROOM,
            up_to: 2,
        },
    );
    stream(
        &mut model,
        Row::ChatNotice(ChatNoticeRow {
            id,
            user: ME,
            kind: ChatNoticeKind::MissedCall,
            message: mid(2),
            channel: ROOM,
            thread: None,
            number: 2,
            actor: OTHER,
            created_ms: 5,
            read: false,
        }),
    );
    assert_eq!(model.unread_chat_notices(), 1);
    assert_eq!(model.missed_calls(ROOM), [id]);
    let ids = vec![id];
    push(&mut model, Op::ReadNotifications { ids, read: true });
    assert_eq!(model.unread_chat_notices(), 0);
    assert_eq!(model.missed_calls(ROOM).len(), 0);
}
