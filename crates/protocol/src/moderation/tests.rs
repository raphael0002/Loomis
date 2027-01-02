use domain::{Permission, Rights, RoleKind, Show, Shows};
use serde::de::DeserializeOwned;
use uuid::Uuid;

use super::*;
use crate::*;

fn id(n: u128) -> Uuid {
    Uuid::from_u128(0x0190_0000_0000_7000_8000_0000_0000_0000 | n)
}

fn user(n: u128) -> UserId {
    UserId::from_uuid(id(n))
}

fn channel() -> ChannelId {
    ChannelId::from_uuid(id(1))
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

fn rows() -> Vec<Row> {
    vec![
        Row::TimeOut(TimeOutRow {
            user: user(9),
            until_ms: Some(5),
            by: user(8),
            reason: "Too loud".into(),
        }),
        Row::ChannelBan(ChannelBanRow {
            channel: channel(),
            user: user(9),
            name: "design".into(),
            by: user(8),
            at_ms: 4,
            reason: String::new(),
            lifted: false,
        }),
        Row::WorkspaceBan(WorkspaceBanRow {
            user: user(9),
            email: "kim@example.com".into(),
            by: user(8),
            at_ms: 4,
            until_ms: None,
            reason: "Spam".into(),
            lifted: true,
        }),
    ]
}

fn live() -> Vec<ServerMessage> {
    vec![
        ServerMessage::InCall(InCall {
            user: user(9),
            channel: channel(),
            since_ms: 3,
            muted: true,
            sound_off: false,
            muted_by: Some(user(8)),
            sound_off_by: None,
            shows: Shows::default().with(Show::Screen, true),
        }),
        ServerMessage::Call(CallNow {
            channel: channel(),
            began_ms: Some(2),
            about: "Release 1.4".into(),
        }),
        ServerMessage::Moved {
            from: channel(),
            to: ChannelId::from_uuid(id(2)),
            by: user(8),
        },
    ]
}

fn ops() -> Vec<Op> {
    let (user, channel) = (user(9), channel());
    vec![
        Op::TimeOut {
            user,
            until_ms: Some(5),
            reason: "Too loud".into(),
        },
        Op::BanFromChannel {
            channel,
            user,
            on: true,
            reason: String::new(),
        },
        Op::BanFromWorkspace {
            user,
            on: true,
            until_ms: None,
            reason: "Spam".into(),
        },
        Op::SetChannelManager {
            channel,
            user,
            on: true,
        },
        Op::SetCallPlaces {
            channel,
            most: Some(10),
        },
        Op::ArchiveMember {
            user,
            archived: true,
            reason: "Left".into(),
        },
    ]
}

#[test]
fn moderation_survives_the_wire() {
    round(ServerMessage::Snapshot {
        rows: rows(),
        up_to: 1,
        last: true,
    });
    for message in live() {
        round(message);
    }
    for op in ops() {
        round(ClientMessage::Mutate(Mutation { id: id(5), op }));
    }
    round(ClientMessage::CallState {
        muted: true,
        sound_off: true,
    });
    round(ClientMessage::CallAbout {
        channel: channel(),
        about: "Release 1.4".into(),
    });
    for action in [
        CallAction::Mute { on: true },
        CallAction::SoundOff { on: false },
        CallAction::Move { to: channel() },
        CallAction::Disconnect,
    ] {
        round(ModerateCall {
            workspace: WorkspaceId::from_uuid(id(3)),
            channel: channel(),
            user: user(9),
            action,
        });
    }
}

/// The enums as the released app 0.2.1 has them, as far as this needs them: each ends in a variant
/// for whatever it does not know.
#[test]
fn the_released_app_and_an_older_server_pass_over_all_of_it() {
    #[derive(Debug, PartialEq, Deserialize)]
    #[serde(tag = "t")]
    enum Older {
        Typing {},
        #[serde(other)]
        Unknown,
    }
    fn passes(sent: &impl Serialize) {
        let bytes = rmp_serde::to_vec_named(sent).unwrap();
        let read: Older = rmp_serde::from_slice(&bytes).unwrap();
        assert_eq!(read, Older::Unknown);
    }
    rows().iter().for_each(passes);
    live().iter().for_each(passes);
    ops().iter().for_each(passes);
    passes(&ClientMessage::CallState {
        muted: true,
        sound_off: false,
    });
    passes(&ClientMessage::CallAbout {
        channel: channel(),
        about: String::new(),
    });
    passes(&CallAction::Disconnect);
}

#[derive(Serialize)]
#[serde(tag = "t")]
enum OldOp {
    ArchiveMember { user: UserId, archived: bool },
}

#[derive(Serialize)]
struct OldMe {
    user: UserId,
    name: &'static str,
    email: &'static str,
}

/// What the released app sends and stores has none of the new fields, and what it reads has them
/// only where they say something.
#[test]
fn rows_and_writes_from_before_moderation_still_read() {
    #[derive(Serialize)]
    struct Member {
        channel: ChannelId,
        user: UserId,
    }
    let old = Member {
        channel: channel(),
        user: user(9),
    };
    let bytes = rmp_serde::to_vec_named(&old).unwrap();
    let row: ChannelMemberRow = rmp_serde::from_slice(&bytes).unwrap();
    assert!(!row.manager);
    let holds = |bytes: &[u8], name: &str| bytes.windows(name.len()).any(|w| w == name.as_bytes());
    assert!(!holds(&rmp_serde::to_vec_named(&row).unwrap(), "manager"));

    let old = OldOp::ArchiveMember {
        user: user(9),
        archived: true,
    };
    let op: Op = rmp_serde::from_slice(&rmp_serde::to_vec_named(&old).unwrap()).unwrap();
    let plain = Op::ArchiveMember {
        user: user(9),
        archived: true,
        reason: String::new(),
    };
    assert_eq!(op, plain);
    assert!(!holds(&rmp_serde::to_vec_named(&plain).unwrap(), "reason"));

    let old = OldMe {
        user: user(9),
        name: "Kim",
        email: "kim@example.com",
    };
    let me: Me = rmp_serde::from_slice(&rmp_serde::to_vec_named(&old).unwrap()).unwrap();
    assert_eq!(me.closed, Vec::new());
}

/// The released app stores a role as fifteen permissions it knows and reads the rest as nothing.
#[test]
fn a_role_with_the_new_rights_reads_in_the_released_app() {
    #[derive(Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
    enum Old {
        SeeProjects,
        #[serde(other)]
        Unknown,
    }
    let bytes = rmp_serde::to_vec_named(&RoleKind::Owner.rights()).unwrap();
    let old: std::collections::BTreeMap<Old, domain::Level> =
        rmp_serde::from_slice(&bytes).unwrap();
    assert!(old.contains_key(&Old::SeeProjects) && old.contains_key(&Old::Unknown));
    let rights: Rights = rmp_serde::from_slice(&bytes).unwrap();
    assert!(rights.has(Permission::ModeratePeople));
}

/// What an app of before screens says and reads of someone in a call.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Before {
    user: UserId,
    channel: ChannelId,
    since_ms: i64,
    #[serde(default)]
    muted: bool,
}

#[test]
fn an_app_from_before_screens_reads_who_shows_one_and_is_read() {
    let now = InCall {
        user: user(9),
        channel: channel(),
        since_ms: 3,
        muted: true,
        sound_off: false,
        muted_by: None,
        sound_off_by: None,
        shows: Shows::default().with(Show::Camera, true),
    };
    let old = Before {
        user: user(9),
        channel: channel(),
        since_ms: 3,
        muted: true,
    };
    let read: Before = rmp_serde::from_slice(&rmp_serde::to_vec_named(&now).unwrap()).unwrap();
    assert_eq!(read, old);
    let read: InCall = rmp_serde::from_slice(&rmp_serde::to_vec_named(&old).unwrap()).unwrap();
    assert_eq!(
        read,
        InCall {
            shows: Shows::default(),
            ..now
        }
    );
}
