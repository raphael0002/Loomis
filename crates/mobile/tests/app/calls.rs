//! Calls that ring, as the phone apps get them.
use std::time::Duration;

use domain::{ChannelId, RingsFrom, direct_channel};
use protocol::CallState;

use super::*;

#[sqlx::test(migrations = "../../migrations")]
async fn a_phone_rings_answers_and_calls(pool: PgPool) {
    let (workspace, ada) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let ben = member(&pool, workspace, "ben", "member").await;
    let secret = "a secret of at least thirty-two characters".to_owned();
    let livekit = server::LiveKit::new("wss://v.example", "http://127.0.0.1:9", "k".into(), secret);
    let address = common::start_with(pool.clone(), Some(livekit.unwrap())).await;
    let (_, refresh) = session(&pool, ada).await;
    let (token, _) = session(&pool, ben).await;
    let cache = TempCache::new();
    let desktop = engine(address, workspace, ben, &token, &cache);
    wait_for(&desktop, "everyone", |m| m.member(ada).is_some()).await;
    let server = format!("http://{address}");
    let direct = direct_channel(ada, ben);
    let device = tokio::task::spawn_blocking(move || {
        let device = Device::signed_in(&server, workspace, ada, &refresh);
        device.phone.sees("the workspace", |e| e["loaded"] == true);
        device.ok(&json!({"t": "Watch", "screens": [{"t": "Calls"}]}));
        let calls = device.phone.sees("no calls", |e| e["t"] == "Calls");
        assert_eq!(calls["coming"], json!([]));
        assert_eq!(calls["ringsFrom"], "All");
        assert_eq!(calls["answers"].as_array().unwrap().len(), 3);
        device
    })
    .await
    .unwrap();

    // Ben calls; she declines with a word, then he is called.
    let refused = desktop.ring(direct, vec![ada]).await.unwrap().unwrap();
    assert_eq!(refused, []);
    let device = tokio::task::spawn_blocking(move || {
        let calls = device.phone.sees("the card", |e| {
            e["t"] == "Calls" && !e["coming"].as_array().unwrap().is_empty()
        });
        let card = &calls["coming"][0];
        assert!(card["by"]["name"].as_str().unwrap().starts_with("ben"));
        assert_eq!(card["name"], card["by"]["name"]);
        assert_eq!(card["channel"], json!(direct));
        assert_eq!(card["soft"], false);
        assert!(card["untilMs"].is_i64());
        // The server runs on this computer.
        assert!(calls["aheadMs"].as_i64().unwrap().abs() < 2_000);
        device.ok(&json!({
            "t": "AnswerRing", "channel": direct, "accept": false, "said": "In a meeting",
        }));
        let gone = device.call(&json!({"t": "AnswerRing", "channel": direct, "accept": true}));
        assert_eq!(gone["error"], "That call is over.");
        device
    })
    .await
    .unwrap();
    wait_for(&desktop, "that she declined", |m| {
        let going = m.rings_going(direct);
        going.iter().any(|ring| {
            ring.state
                == protocol::RingState::Declined {
                    said: "In a meeting".into(),
                }
        })
    })
    .await;
    desktop.close_ring(direct, ada);
    assert_eq!(desktop.model().rings_going(direct), []);
    // Ben hangs up, so that hers is a call of its own.
    desktop.stop_ringing(direct, None).await.unwrap().unwrap();

    let device = tokio::task::spawn_blocking(move || {
        device.phone.forget();
        let refused = device.ok(&json!({"t": "Ring", "channel": direct, "users": [ben]}));
        assert_eq!(refused["value"], json!([]));
        let calls = device.phone.sees("him being rung", |e| {
            e["t"] == "Calls" && !e["going"].as_array().unwrap().is_empty()
        });
        assert_eq!(calls["going"][0]["went"], "Rings");
        assert_eq!(calls["going"][0]["person"]["id"], json!(ben));
        device
    })
    .await
    .unwrap();
    wait_for(&desktop, "her call", |m| !m.rings_coming().is_empty()).await;
    let device = tokio::task::spawn_blocking(move || {
        device.ok(&json!({"t": "StopRing", "channel": direct}));
        device.phone.sees("nobody rung", |e| {
            e["t"] == "Calls" && e["going"].as_array().unwrap().is_empty()
        });
        device
    })
    .await
    .unwrap();
    wait_for(&desktop, "a missed call", |m| {
        m.rings_coming().is_empty()
            && m.messages(direct).iter().any(|row| {
                row.call
                    .as_ref()
                    .is_some_and(|call| call.state == CallState::Missed)
            })
    })
    .await;

    let room = tokio::task::spawn_blocking(move || {
        let shown = json!([{"t": "Chat", "channel": direct}, {"t": "Calls"}, {"t": "Inbox"}]);
        device.ok(&json!({"t": "Watch", "screens": shown}));
        device.phone.sees("the line of his call", |e| {
            e["t"] == "Chat"
                && e["messages"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|m| m["call"]["went"] == "Missed" && m["event"] == "Missed call")
        });
        device.ok(&json!({"t": "SetRingsFrom", "from": "Shared"}));
        device.ok(&json!({"t": "SetChatRings", "channel": direct, "on": false}));
        device.phone.sees("what she chose", |e| {
            e["t"] == "Calls" && e["ringsFrom"] == "Shared"
        });
        device.phone.sees("this chat silent", |e| {
            e["t"] == "Chat" && e["chat"]["rings"] == false && e["chat"]["calls"] == true
        });
        let nobody = json!({"t": "CallPeople", "name": " ", "users": []});
        assert_eq!(device.call(&nobody)["error"], "Choose whom to call.");
        let called = device.ok(&json!({"t": "CallPeople", "name": "Standup", "users": [ben]}));
        assert_eq!(called["value"]["refused"], json!([]));
        serde_json::from_value::<ChannelId>(called["value"]["channel"].clone()).unwrap()
    })
    .await
    .unwrap();
    wait_for(&desktop, "the new channel's call", |m| {
        let rings = m.rings_coming();
        rings.iter().any(|ring| ring.channel == room)
            && m.channel(room).is_some_and(|row| row.voice)
    })
    .await;
    assert_eq!(desktop.model().rings_from(), RingsFrom::All, "hers alone");
    // It ends by itself, also on the desktop.
    let start = std::time::Instant::now();
    while !desktop.model().rings_coming().is_empty() {
        assert!(start.elapsed() < Duration::from_secs(33));
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}
