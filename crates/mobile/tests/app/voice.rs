//! The call of a channel and the sheet on a person, as the phone apps get them.
use std::io::{Read as _, Write as _};

use domain::{ChannelId, direct_channel};

use super::*;

/// A stand-in for `LiveKit` where nobody is in any room yet.
fn empty_livekit() -> String {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut buffer = [0; 4096];
            let _ = stream.read(&mut buffer);
            let body = r#"{"code":"not_found","msg":"room does not exist"}"#;
            let _ = write!(
                stream,
                "HTTP/1.1 404 Not Found\r\ncontent-type: application/json\r\ncontent-length: \
                 {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    address
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_phone_joins_a_call_and_moderates_it(pool: PgPool) {
    let (workspace, ada) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let ben = member(&pool, workspace, "ben", "member").await;
    let cleo = member(&pool, workspace, "cleo", "member").await;
    let secret = "a secret of at least thirty-two characters".to_owned();
    let livekit = server::LiveKit::new("wss://v.example", &empty_livekit(), "k".into(), secret);
    let address = common::start_with(pool.clone(), Some(livekit.unwrap())).await;
    let (_, refresh) = session(&pool, ada).await;
    let (token, _) = session(&pool, ben).await;
    let cache = TempCache::new();
    let desktop = engine(address, workspace, ben, &token, &cache);
    wait_for(&desktop, "everyone", |m| m.member(cleo).is_some()).await;
    let server = format!("http://{address}");

    let (device, standup, other) = tokio::task::spawn_blocking(move || {
        let device = Device::signed_in(&server, workspace, ada, &refresh);
        device.phone.sees("the workspace", |e| e["loaded"] == true);
        device.ok(&json!({"t": "Watch", "screens": [{"t": "Chats"}]}));
        device.phone.sees("that there are calls", |e| {
            e["t"] == "Chats" && e["voice"] == true
        });
        let make = |name: &str| {
            let call = json!({
                "t": "CreateChannel", "name": name, "private": true, "members": [ben], "voice": true,
            });
            serde_json::from_value::<ChannelId>(device.ok(&call)["value"].clone()).unwrap()
        };
        let (standup, other) = (make("standup"), make("later"));
        device.phone.sees("a channel to talk in", |e| {
            let chats = e["chats"].as_array().into_iter().flatten();
            let mut chats = chats.filter(|chat| chat["id"] == json!(standup));
            chats.any(|chat| chat["voice"] == true && chat["inCall"] == json!([]))
        });
        (device, standup, other)
    })
    .await
    .unwrap();
    wait_for(&desktop, "both channels", |m| {
        m.channel(standup).is_some() && m.channel(other).is_some()
    })
    .await;

    let device = tokio::task::spawn_blocking(move || {
        let voice = json!({"t": "Voice", "channel": standup});
        device.ok(&json!({"t": "Watch", "screens": [voice, {"t": "Chats"}]}));
        let empty = device.phone.sees("an empty call", |e| e["t"] == "Voice");
        assert_eq!(empty["name"], "standup");
        assert_eq!(empty["direct"], false);
        assert_eq!(empty["maySpeak"], true);
        assert_eq!(empty["mayShow"], true);
        let show = json!({"t": "Show", "channel": standup, "show": "Camera", "on": true});
        let refused = device.call(&show)["error"].clone();
        assert_eq!(refused, "The call did not take it. Try again in a moment.");
        assert_eq!(empty["seats"], json!([]));
        assert_eq!(empty["places"], json!(domain::VOICE_MAX));
        assert_eq!(empty["aloneAsksMs"], json!(domain::WAITS_ASKS_MS));
        let invite = empty["invite"].as_array().unwrap();
        let joins: Vec<_> = (invite.iter())
            .map(|one| (one["person"]["id"].clone(), one["joins"].clone()))
            .collect();
        let expected = [(json!(ben), json!(false)), (json!(cleo), json!(true))];
        assert_eq!(joins, expected, "those of the channel first");

        let door = device.ok(&json!({"t": "JoinCall", "channel": standup}));
        assert_eq!(door["value"]["t"], "Open");
        assert_eq!(door["value"]["url"], "wss://v.example");
        assert!(door["value"]["pass"].as_str().unwrap().len() > 20);
        let nowhere = ChannelId::from_uuid(Uuid::now_v7());
        let door = device.ok(&json!({"t": "JoinCall", "channel": nowhere}));
        assert_eq!(door["value"], json!({"t": "NoAccess"}));

        device.ok(&json!({
            "t": "InCall", "channel": standup, "muted": true, "soundOff": false,
        }));
        let alone = device.phone.sees("herself in it", |e| {
            // The server says when it began a moment after she is in.
            e["t"] == "Voice" && e["seats"][0]["muted"] == true && e["beganMs"].is_i64()
        });
        assert_eq!(alone["seats"][0]["me"], true);
        assert_eq!(alone["seats"][0]["shows"], json!({}));
        device
    })
    .await
    .unwrap();
    wait_for(&desktop, "Ada, muted", |m| {
        m.in_voice(standup) == [ada] && m.in_call(ada).is_some_and(|call| call.muted)
    })
    .await;
    desktop.set_voice(Some(standup));
    desktop.set_call_state(false, false);

    let device = tokio::task::spawn_blocking(move || {
        let both = device.phone.sees("both of them", |e| {
            e["t"] == "Voice" && e["seats"].as_array().unwrap().len() == 2
        });
        assert_eq!(both["seats"][0]["person"]["id"], json!(ada), "first in");
        device.phone.sees("faces in the list", |e| {
            let chats = e["chats"].as_array().into_iter().flatten();
            let mut chats = chats.filter(|chat| chat["id"] == json!(standup));
            chats.any(|chat| chat["inCall"].as_array().unwrap().len() == 2)
        });

        let sheet = json!({"t": "Person", "user": ben, "channel": standup});
        device.ok(&json!({"t": "Watch", "screens": [{"t": "Voice", "channel": standup}, sheet]}));
        let person = device.phone.sees("Ben's sheet", |e| e["t"] == "Person");
        assert_eq!(person["direct"], json!(direct_channel(ada, ben)));
        assert_eq!(person["mayCall"], true);
        assert_eq!(person["mayMessage"], true);
        assert_eq!(person["manager"], false);
        assert_eq!(person["mayRemove"], true);
        assert_eq!(person["mayTimeOut"], true);
        assert_eq!(person["inCall"]["muted"], false);
        assert_eq!(person["inCall"]["moves"][0]["name"], "later");
        assert_eq!(person["timeOutsMs"], json!(domain::TIME_OUTS_MS));

        let act = |action: Value| {
            device.call(&json!({
                "t": "ModerateCall", "channel": standup, "user": ben, "action": action,
            }))
        };
        assert_eq!(act(json!({"t": "Mute", "on": true}))["error"], Value::Null);
        device.phone.sees("him muted", |e| {
            e["t"] == "Voice" && e["seats"][1]["mutedBy"].is_string()
        });
        device.phone.sees("that in his sheet", |e| {
            e["t"] == "Person" && e["inCall"]["muted"] == true
        });
        let absent = json!({
            "t": "ModerateCall", "channel": standup, "user": cleo, "action": {"t": "Disconnect"},
        });
        assert_eq!(
            device.call(&absent)["error"],
            "They are not in the call any more."
        );
        assert_eq!(act(json!({"t": "Move", "to": other}))["error"], Value::Null);
        device
    })
    .await
    .unwrap();
    wait_for(&desktop, "that he is moved", |m| {
        m.moved()
            .is_some_and(|moved| (moved.to, moved.by) == (other, ada))
    })
    .await;

    tokio::task::spawn_blocking(move || {
        device.ok(&json!({"t": "SetManager", "channel": standup, "user": ben, "on": true}));
        device
            .phone
            .sees("a manager", |e| e["t"] == "Person" && e["manager"] == true);
        let keep =
            |what: Value| json!({"t": "KeepOut", "user": ben, "what": what, "reason": "Rest"});
        let odd = device.call(&keep(json!({"t": "TimeOut", "lengthMs": 7})));
        assert!(odd["error"].is_string(), "only the lengths offered");
        let out = device.ok(&keep(json!({"t": "TimeOut", "lengthMs": 300_000})));
        assert_eq!(out["undo"], true);
        device.phone.sees("his time out", |e| {
            e["t"] == "Person" && e["timedOutUntil"].is_i64()
        });
        device.ok(&json!({"t": "LetIn", "user": ben, "what": {"t": "TimeOut"}}));
        device.phone.sees("its end", |e| {
            e["t"] == "Person" && e["timedOutUntil"].is_null()
        });
        let ban = json!({"t": "Channel", "channel": standup, "wipeDays": 1});
        device.ok(&keep(ban));
        device.phone.sees("him out", |e| {
            e["t"] == "Person" && e["mayRemove"] == false && e["inCall"].is_null()
        });
        device.ok(&json!({"t": "SetChannelMember", "channel": standup, "user": cleo, "on": true}));
        device.phone.sees("Cleo in the channel", |e| {
            let invite = e["invite"].as_array().into_iter().flatten();
            let mut invite = invite.filter(|one| one["person"]["id"] == json!(cleo));
            invite.any(|one| one["joins"] == false)
        });
        let elsewhere = json!({
            "t": "DeclineElsewhere", "workspace": Uuid::now_v7(), "channel": standup,
        });
        assert!(device.call(&elsewhere)["error"].is_string(), "not theirs");
        let myself = json!({"t": "KeepOut", "user": ada, "what": {"t": "Suspend"}});
        assert!(device.call(&myself)["error"].is_string());
        device.ok(&json!({"t": "InCall", "muted": false, "soundOff": false}));
        device.phone.sees("the call over", |e| {
            e["t"] == "Voice" && e["seats"] == json!([]) && e["beganMs"].is_null()
        });
    })
    .await
    .unwrap();
}
