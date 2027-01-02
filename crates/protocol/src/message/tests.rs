use domain::{Choice, Presence};

use super::*;
use crate::{Envelope, PROTOCOL_VERSION, decode, encode};

/// What an app of version 0.2 says, field for field.
#[derive(Serialize)]
#[serde(tag = "t")]
enum OldApp {
    Hello { last_sync_id: i64 },
    Here { away: bool },
}

/// What it reads, and what a server of then read: messages it does not know are `Unknown`.
#[derive(Debug, PartialEq, Deserialize)]
#[serde(tag = "t")]
enum OldEars {
    Online {
        user: UserId,
        online: OldOnline,
    },
    Hello {
        last_sync_id: i64,
    },
    Here {
        away: bool,
    },
    #[serde(other)]
    Unknown,
}

#[derive(Debug, PartialEq, Deserialize)]
enum OldOnline {
    Offline,
    Away,
    Active,
}

fn frame(body: impl Serialize) -> Vec<u8> {
    let envelope = Envelope {
        v: PROTOCOL_VERSION,
        id: Uuid::nil(),
        body,
    };
    encode(&envelope).unwrap()
}

#[test]
fn an_app_of_version_0_2_says_the_same_as_ever() {
    let read = |said: OldApp| decode::<ClientMessage>(&frame(said)).unwrap().body;
    assert_eq!(
        read(OldApp::Hello { last_sync_id: 7 }),
        ClientMessage::Hello {
            last_sync_id: 7,
            here: None
        }
    );
    let here = |away| read(OldApp::Here { away });
    assert_eq!(here(true), ClientMessage::Here(Here::LOCKED));
    assert_eq!(here(false), ClientMessage::Here(Here::ACTIVE));
}

#[test]
fn an_older_side_reads_what_it_knows_and_skips_the_rest() {
    use OldOnline::{Active, Away, Offline};

    let user = UserId::from_uuid(Uuid::nil());
    let hears = |frame: Vec<u8>| decode::<OldEars>(&frame).unwrap().body;
    let told = Presence::ALL.map(|presence| {
        let online = presence.plain();
        hears(frame(ServerMessage::Online { user, online }))
    });
    let expected = [Active, Away, Active, Active, Offline];
    assert_eq!(
        told,
        expected.map(|online| OldEars::Online { user, online })
    );
    let statuses = ServerMessage::Statuses {
        people: Vec::new(),
        whole: true,
    };
    assert_eq!(hears(frame(statuses)), OldEars::Unknown);
    let status = ChosenStatus::default();
    let set = ClientMessage::SetStatus { status, age_ms: 0 };
    assert_eq!(hears(frame(set)), OldEars::Unknown);
    let pocket = ClientMessage::Here(Here::IN_POCKET);
    assert_eq!(hears(frame(pocket)), OldEars::Here { away: true });
    let hello = ClientMessage::Hello {
        last_sync_id: 7,
        here: Some(Here::IDLE),
    };
    assert_eq!(hears(frame(hello)), OldEars::Hello { last_sync_id: 7 });
}

#[test]
fn statuses_make_the_way_there_and_back() {
    let user = UserId::from_uuid(Uuid::from_u128(3));
    let status = Shown {
        presence: Presence::DoNotDisturb,
        until_ms: Some(5),
        text: "In a meeting".into(),
        last_seen_ms: None,
    };
    for message in [
        ServerMessage::Statuses {
            people: vec![
                StatusOf { user, status },
                StatusOf {
                    user,
                    status: Shown::default(),
                },
            ],
            whole: true,
        },
        ServerMessage::Chosen {
            status: ChosenStatus {
                choice: Choice::Away,
                ..ChosenStatus::default()
            },
        },
    ] {
        let back = decode::<ServerMessage>(&frame(message.clone())).unwrap();
        assert_eq!(back.body, message);
    }
}
