use domain::Online;
use serde::de::DeserializeOwned;
use uuid::Uuid;

use super::*;
use crate::*;

fn id(n: u128) -> Uuid {
    Uuid::from_u128(0x0190_0000_0000_7000_8000_0000_0000_0000 | n)
}

fn channel() -> ChannelId {
    ChannelId::from_uuid(id(1))
}

fn message(n: u128) -> MessageId {
    MessageId::from_uuid(id(n))
}

fn full() -> MessageRow {
    let by = UserId::from_uuid(id(9));
    let mark = Some(Mark { by, at_ms: 7 });
    MessageRow {
        id: message(2),
        channel: channel(),
        author: by,
        number: 12,
        text: "नमस्ते @dana".into(),
        thread: Some(message(1)),
        reply_to: Some(message(6)),
        shout: Some(Shout::Here),
        event: Some(MessageEvent::Pin),
        call: Some(Box::new(crate::CallRecord {
            state: crate::CallState::Over,
            began_ms: 1,
            met_ms: Some(2),
            ended_ms: Some(3),
            people: vec![by],
        })),
        poll: Some(Box::new(Poll {
            options: vec![PollOption {
                text: "Friday".into(),
                votes: 1,
                users: vec![by],
            }],
            many: true,
            secret: true,
            ends_ms: Some(9),
            closed: true,
            voters: 1,
        })),
        created_ms: 5,
        edited_ms: Some(6),
        deleted: false,
        mentions: vec![by],
        files: vec![MessageFile {
            id: AttachmentId::from_uuid(id(3)),
            name: "a.pdf".into(),
            size: 3,
            mime: "application/pdf".into(),
            voice: Some(VoiceNote {
                ms: 1200,
                bars: vec![0, 100],
            }),
        }],
        card: Some(IssueId::from_uuid(id(4))),
        shared: Some(SharedMessage {
            id: message(5),
            channel: channel(),
            author: by,
            text: "hi".into(),
            created_ms: Some(4),
            files: vec![MessageFile {
                id: AttachmentId::from_uuid(id(10)),
                name: "passed-on.png".into(),
                size: 4,
                mime: "image/png".into(),
                voice: None,
            }],
        }),
        pinned: mark,
        decided: mark,
        reactions: vec![MessageReaction {
            emoji: "👍".into(),
            users: vec![by],
        }],
        replies: 2,
        repliers: vec![by],
        last_reply_ms: Some(8),
    }
}

fn round<T: Serialize + DeserializeOwned + PartialEq + std::fmt::Debug>(body: T) {
    let sent = Envelope {
        v: PROTOCOL_VERSION,
        id: id(0),
        body,
    };
    let bytes = encode(&sent).unwrap();
    assert_eq!(decode::<T>(&bytes).unwrap(), sent);
}

#[test]
#[expect(clippy::too_many_lines, reason = "one of each row")]
fn chat_survives_the_wire() {
    let user = UserId::from_uuid(id(9));
    let channel = channel();
    let rows = vec![
        Row::Channel(ChannelRow {
            id: channel,
            kind: ChannelKind::Client,
            name: "himal-foods".into(),
            topic: "Shared".into(),
            creator: Some(user),
            created_ms: 1,
            archived: false,
            writers: Writers::Chosen,
            voice: true,
            call_places: Some(10),
        }),
        Row::ChannelMember(ChannelMemberRow {
            channel,
            user,
            removed: true,
            writes: true,
            manager: true,
        }),
        Row::ChannelRead(ChannelReadRow {
            channel,
            user,
            up_to: 4,
            back: true,
        }),
        Row::ChannelNotify(ChannelNotifyRow {
            channel,
            user,
            notify: Notify::Mentions,
            muted_until_ms: Some(9),
            rings_off: false,
        }),
        Row::Message(full()),
        Row::SavedMessage(SavedMessageRow {
            message: message(2),
            channel,
            user,
            saved_ms: 3,
            removed: false,
        }),
        Row::ScheduledMessage(ScheduledMessageRow {
            id: message(3),
            user,
            channel,
            thread: None,
            text: "Later".into(),
            mentions: vec![user],
            send_ms: 10,
            failed: true,
            removed: false,
        }),
        Row::Reminder(ReminderRow {
            message: message(2),
            channel,
            user,
            at_ms: 11,
            removed: false,
        }),
        Row::ChatNotice(ChatNoticeRow {
            id: NotificationId::from_uuid(id(8)),
            user,
            kind: ChatNoticeKind::Reply,
            channel,
            message: message(2),
            number: 12,
            thread: Some(message(1)),
            actor: user,
            created_ms: 4,
            read: false,
        }),
    ];
    round(ServerMessage::Snapshot {
        rows,
        up_to: 1,
        last: true,
    });
    let scope = MessageScope::Thread { root: message(1) };
    round(ServerMessage::Messages {
        scope: scope.clone(),
        before: Some(3),
        rows: vec![full()],
        older: Some(1),
    });
    round(ServerMessage::Typing {
        channel,
        thread: None,
        user,
    });
    round(ServerMessage::Online {
        user,
        online: Online::Away,
    });
    round(ClientMessage::LoadMessages {
        scope,
        before: None,
    });
    round(ClientMessage::Typing {
        channel,
        thread: Some(message(1)),
    });
    round(ClientMessage::Here(crate::Here::LOCKED));
}

#[test]
fn what_people_do_in_chat_survives_the_wire() {
    let user = UserId::from_uuid(id(9));
    let channel = channel();
    let op = Op::PostMessage {
        id: message(2),
        channel,
        thread: None,
        text: "hi".into(),
        mentions: vec![user],
        files: Vec::new(),
        card: None,
        share: Some(message(5)),
        reply_to: Some(message(6)),
        quiet: true,
        shout: Some(Shout::Everyone),
    };
    let mute = |until_ms| Op::MuteChannel { channel, until_ms };
    let writers = Op::SetChannelWriters {
        channel,
        writers: Writers::Chosen,
        people: vec![user],
    };
    let unread = Op::UnreadFrom { id: message(2) };
    for op in [op, mute(Some(9)), mute(None), writers, unread] {
        round(ClientMessage::Mutate(Mutation { id: id(7), op }));
    }
}

/// Fields and kinds a newer peer adds must not break this one.
#[test]
fn what_is_not_known_yet_is_left_out() {
    #[derive(Serialize)]
    #[serde(tag = "t")]
    enum Newer {
        Poll { channel: ChannelId },
    }
    let bytes = rmp_serde::to_vec_named(&Newer::Poll { channel: channel() }).unwrap();
    let scope: MessageScope = rmp_serde::from_slice(&bytes).unwrap();
    assert_eq!(scope, MessageScope::Unknown);
    assert_eq!(decode_row(&bytes).unwrap(), Row::Unknown);
}

#[test]
fn a_deleted_message_keeps_its_place_and_nothing_it_said() {
    let gone = full().emptied();
    let bytes = encode_row(&Row::Message(gone.clone())).unwrap();
    let text = String::from_utf8_lossy(&bytes);
    for said in ["नमस्ते", "a.pdf", "👍", "passed-on.png", "reply_to", "Here"] {
        assert!(!text.contains(said), "{said}");
    }
    assert!(gone.deleted && gone.shared.is_none() && gone.pinned.is_none());
    assert_eq!((gone.number, gone.replies), (12, 2));
}

/// The rows and writes of version 0.2, before replies, writers and muting.
mod before {
    use super::*;

    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    #[serde(tag = "t")]
    pub(super) enum OldRow {
        Channel {
            id: ChannelId,
            kind: ChannelKind,
            name: String,
            topic: String,
            creator: Option<UserId>,
            created_ms: i64,
            archived: bool,
        },
        ChannelMember {
            channel: ChannelId,
            user: UserId,
            removed: bool,
        },
        ChannelRead {
            channel: ChannelId,
            user: UserId,
            up_to: i64,
        },
        ChannelNotify {
            channel: ChannelId,
            user: UserId,
            notify: Notify,
        },
        Message {
            id: MessageId,
            channel: ChannelId,
            author: UserId,
            number: i64,
            text: String,
            created_ms: i64,
            shared: Option<OldShared>,
        },
        ChatNotice {
            id: NotificationId,
            kind: OldNotice,
        },
    }

    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    pub(super) struct OldShared {
        pub(super) id: MessageId,
        pub(super) channel: ChannelId,
        pub(super) author: UserId,
        pub(super) text: String,
    }

    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    pub(super) enum OldNotice {
        Mention,
        Reply,
        #[serde(other)]
        Unknown,
    }

    #[derive(Serialize)]
    #[serde(tag = "t")]
    pub(super) enum OldOp {
        PostMessage {
            id: MessageId,
            channel: ChannelId,
            text: String,
        },
        SaveRole {
            id: domain::RoleId,
            copy_of: Option<domain::RoleId>,
            name: String,
            description: String,
            rights: std::collections::BTreeMap<String, domain::Level>,
        },
    }
}

#[test]
fn rows_from_before_replies_still_read() {
    use before::{OldRow, OldShared};
    let user = UserId::from_uuid(id(9));
    let channel = channel();
    let read = |row: &OldRow| decode_row(&rmp_serde::to_vec_named(row).unwrap()).unwrap();
    let old = OldRow::Channel {
        id: channel,
        kind: ChannelKind::Public,
        name: "general".into(),
        topic: String::new(),
        creator: None,
        created_ms: 1,
        archived: false,
    };
    assert!(matches!(read(&old), Row::Channel(row) if row.writers == Writers::Everyone));
    let old = OldRow::ChannelMember {
        channel,
        user,
        removed: false,
    };
    assert!(matches!(read(&old), Row::ChannelMember(row) if !row.writes));
    let old = OldRow::ChannelRead {
        channel,
        user,
        up_to: 3,
    };
    assert!(matches!(read(&old), Row::ChannelRead(row) if !row.back && row.up_to == 3));
    let old = OldRow::ChannelNotify {
        channel,
        user,
        notify: Notify::Nothing,
    };
    assert!(matches!(read(&old), Row::ChannelNotify(row) if row.muted_until_ms.is_none()));
    let old = OldRow::Message {
        id: message(2),
        channel,
        author: user,
        number: 1,
        text: "hi".into(),
        created_ms: 1,
        shared: Some(OldShared {
            id: message(5),
            channel,
            author: user,
            text: "there".into(),
        }),
    };
    let Row::Message(row) = read(&old) else {
        panic!("not a message")
    };
    assert_eq!((row.reply_to, row.shout, row.event), (None, None, None));
    let shared = row.shared.unwrap();
    assert!(shared.created_ms.is_none() && shared.files.is_empty());
}

#[test]
fn writes_from_version_0_2_still_read() {
    use before::OldOp;
    let read = |op: &OldOp| -> Op {
        rmp_serde::from_slice(&rmp_serde::to_vec_named(op).unwrap()).unwrap()
    };
    let post = OldOp::PostMessage {
        id: message(2),
        channel: channel(),
        text: "hi".into(),
    };
    let plain = matches!(
        read(&post),
        Op::PostMessage {
            reply_to: None,
            quiet: false,
            shout: None,
            ..
        }
    );
    assert!(plain);
    let save = OldOp::SaveRole {
        id: domain::RoleId::from_uuid(id(11)),
        copy_of: None,
        name: "Lead".into(),
        description: String::new(),
        rights: [("CreateChannels".to_owned(), domain::Level::All)].into(),
    };
    assert!(matches!(read(&save), Op::SaveRole { known: None, .. }));
}

#[test]
fn version_0_2_reads_the_new_rows_as_what_it_knows() {
    use before::{OldNotice, OldRow};
    let user = UserId::from_uuid(id(9));
    let channel = channel();
    let read = |row: Row| -> OldRow {
        rmp_serde::from_slice(&rmp_serde::to_vec_named(&row).unwrap()).unwrap()
    };
    let OldRow::Message { text, shared, .. } = read(Row::Message(full())) else {
        panic!("not a message")
    };
    assert_eq!(text, "नमस्ते @dana");
    assert_eq!(shared.unwrap().text, "hi");
    let row = read(Row::Channel(ChannelRow {
        id: channel,
        kind: ChannelKind::Public,
        name: "news".into(),
        topic: String::new(),
        creator: Some(user),
        created_ms: 1,
        archived: false,
        writers: Writers::Chosen,
        voice: false,
        call_places: None,
    }));
    assert!(matches!(row, OldRow::Channel { name, .. } if name == "news"));
    let row = read(Row::ChannelMember(ChannelMemberRow {
        channel,
        user,
        removed: false,
        writes: true,
        manager: true,
    }));
    assert!(matches!(row, OldRow::ChannelMember { removed: false, .. }));
    let row = read(Row::ChannelRead(ChannelReadRow {
        channel,
        user,
        up_to: 2,
        back: true,
    }));
    assert!(matches!(row, OldRow::ChannelRead { up_to: 2, .. }));
    let row = read(Row::ChannelNotify(ChannelNotifyRow {
        channel,
        user,
        notify: Notify::Mentions,
        muted_until_ms: Some(9),
        rings_off: false,
    }));
    assert!(matches!(row, OldRow::ChannelNotify { notify, .. } if notify == Notify::Mentions));
    let row = read(Row::ChatNotice(ChatNoticeRow {
        id: NotificationId::from_uuid(id(8)),
        user,
        kind: ChatNoticeKind::Shout,
        channel,
        message: message(2),
        number: 12,
        thread: None,
        actor: user,
        created_ms: 4,
        read: false,
    }));
    assert!(matches!(row, OldRow::ChatNotice { kind, .. } if kind == OldNotice::Unknown));
}

/// As version 0.2 reads `TellEveryone`: a permission it does not know grants nothing.
#[test]
fn a_role_with_a_permission_nobody_knows_yet_still_reads() {
    let all = domain::Level::All;
    let names = [
        "CreateChannels",
        "FlyToTheMoon",
        "SwimToTheMoon",
        "TellEveryone",
    ];
    let levels = std::collections::BTreeMap::from(names.map(|name| (name, all)));
    let bytes = rmp_serde::to_vec_named(&levels).unwrap();
    let rights: domain::Rights = rmp_serde::from_slice(&bytes).unwrap();
    assert!(rights.has(domain::Permission::TellEveryone));
    assert!(rights.has(domain::Permission::CreateChannels));
    assert_eq!(
        rights.grants().filter(|&(_, level)| level == all).count(),
        2
    );
}

/// An older app or server never sees the new field where there is no voice, and leaves it out where
/// it was not sent.
#[test]
fn voice_is_added_without_breaking_older_peers() {
    #[derive(Serialize, Deserialize)]
    struct Older {
        id: ChannelId,
        kind: ChannelKind,
        name: String,
        topic: String,
        creator: Option<UserId>,
        created_ms: i64,
        archived: bool,
        writers: Writers,
    }
    let older = Older {
        id: channel(),
        kind: ChannelKind::Public,
        name: "general".into(),
        topic: String::new(),
        creator: None,
        created_ms: 1,
        archived: false,
        writers: Writers::Everyone,
    };
    let bytes = rmp_serde::to_vec_named(&older).unwrap();
    let row: ChannelRow = rmp_serde::from_slice(&bytes).unwrap();
    assert!(!row.voice && row.call_places.is_none());
    assert_eq!(rmp_serde::to_vec_named(&row).unwrap(), bytes);
    let talking = ChannelRow {
        voice: true,
        call_places: Some(10),
        ..row
    };
    let bytes = rmp_serde::to_vec_named(&talking).unwrap();
    let read: Older = rmp_serde::from_slice(&bytes).unwrap();
    assert_eq!(read.name, "general");
}

#[test]
fn a_pass_is_never_printed() {
    let pass = VoicePass {
        url: "wss://voice.example".into(),
        pass: Secret::new("eyJ-the-pass".into()),
    };
    assert!(!format!("{pass:?}").contains("eyJ"));
}
