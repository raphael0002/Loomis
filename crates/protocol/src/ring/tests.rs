use domain::{ChannelId, UserId, WorkspaceId};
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
    assert_eq!(decode::<T>(&encode(&sent).unwrap()).unwrap(), sent);
}

fn rings() -> Rings {
    let state = [
        RingState::Ringing,
        RingState::Accepted,
        RingState::Declined {
            said: "In a meeting".into(),
        },
        RingState::NoAnswer,
        RingState::Quiet { until_ms: Some(9) },
    ];
    let going = state.into_iter().enumerate().map(|(at, state)| RingGoing {
        channel: channel(),
        user: user(at as u128 + 10),
        until_ms: 7,
        state,
        in_call: at == 0,
    });
    Rings {
        now_ms: 5,
        coming: vec![RingComing {
            channel: channel(),
            by: user(8),
            until_ms: 7,
            soft: true,
        }],
        going: going.collect(),
    }
}

fn ops() -> [Op; 4] {
    [
        Op::SetRingsFrom {
            from: RingsFrom::Shared,
        },
        Op::SetChannelRings {
            channel: channel(),
            on: false,
        },
        Op::WipeMessages {
            user: user(9),
            channel: Some(channel()),
            days: Some(7),
        },
        Op::WipeMessages {
            user: user(9),
            channel: None,
            days: None,
        },
    ]
}

fn row() -> Row {
    Row::RingsFrom(RingsFromRow {
        user: user(9),
        from: RingsFrom::Nobody,
    })
}

#[test]
fn ringing_survives_the_wire() {
    round(ServerMessage::Rings(rings()));
    round(ServerMessage::Rings(Rings::default()));
    round(ServerMessage::Snapshot {
        rows: vec![row()],
        up_to: 1,
        last: true,
    });
    for op in ops() {
        round(ClientMessage::Mutate(Mutation { id: id(5), op }));
    }
    let why = [
        WhyNotRung::TooOften { again_ms: 4 },
        WhyNotRung::NotInChannel,
        WhyNotRung::InThisCall,
    ];
    let refused = why.map(|why| NotRung { user: user(9), why });
    let answer = Rung {
        rings: rings(),
        refused: refused.to_vec(),
    };
    round(answer);
    let workspace = WorkspaceId::from_uuid(id(3));
    for name in [None, Some("Launch".into())] {
        round(RingPeople {
            workspace,
            channel: channel(),
            users: vec![user(9)],
            name,
        });
    }
    round(StopRing {
        workspace,
        channel: channel(),
        user: None,
    });
    round(AnswerRing {
        workspace,
        channel: channel(),
        accept: false,
        said: "In a meeting".into(),
    });
}

/// The released app 0.2.1 passes over what it does not know: each of its enums ends in a variant
/// for that, and it skips fields.
#[test]
fn the_released_app_passes_over_all_of_it() {
    // Not tagged, so only a bare name may stand here: a map would break the whole frame.
    #[derive(Debug, PartialEq, Deserialize)]
    enum OlderName {
        Mention,
        #[serde(other)]
        Unknown,
    }
    #[derive(Debug, PartialEq, Deserialize)]
    #[serde(tag = "t")]
    enum Older {
        Typing {},
        #[serde(other)]
        Unknown,
    }
    fn passes(sent: &impl Serialize) {
        let bytes = rmp_serde::to_vec_named(sent).unwrap();
        assert_eq!(
            rmp_serde::from_slice::<Older>(&bytes).unwrap(),
            Older::Unknown
        );
    }
    passes(&ServerMessage::Rings(rings()));
    passes(&row());
    ops().iter().for_each(passes);

    let named = [
        rmp_serde::to_vec_named(&ChatNoticeKind::MissedCall).unwrap(),
        rmp_serde::to_vec_named(&MessageEvent::Call).unwrap(),
        rmp_serde::to_vec_named(&CallState::Missed).unwrap(),
    ];
    for bytes in named {
        assert_eq!(
            rmp_serde::from_slice::<OlderName>(&bytes).unwrap(),
            OlderName::Unknown
        );
    }
}

/// An app from before ringing says nothing about it, and is told only what is not as usual.
#[test]
fn what_an_older_app_stored_reads_as_ringing() {
    #[derive(Serialize)]
    struct Older {
        channel: ChannelId,
        user: UserId,
        notify: domain::Notify,
    }
    let older = Older {
        channel: channel(),
        user: user(9),
        notify: domain::Notify::All,
    };
    let bytes = rmp_serde::to_vec_named(&older).unwrap();
    let row: ChannelNotifyRow = rmp_serde::from_slice(&bytes).unwrap();
    assert!(!row.rings_off);
    assert_eq!(rmp_serde::to_vec_named(&row).unwrap(), bytes);
}
