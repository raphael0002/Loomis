//! Chat through the whole client: sending offline, older messages, and what is only live.
#![allow(
    clippy::unwrap_used,
    clippy::panic,
    clippy::print_stdout,
    reason = "integration-test helpers; clippy only exempts #[test] fns"
)]

mod common;

use std::time::Duration;

use client::{Connection, Delivery, Draft, Engine, Model, Replied, now_ms};
use common::{Proxy, TempCache, WAIT, engine, member, session, start, start_with, wait_for};
use domain::{
    ChannelId, ChannelKind, Choice, ChosenStatus, MESSAGE_PAGE, MessageId, Presence, WorkspaceId,
    Writers,
};
use protocol::{AttachTo, Here, MessageScope, Op};
use server::bootstrap;
use sqlx::PgPool;
use uuid::Uuid;

async fn connection(engine: &Engine, want: Connection) {
    let mut status = engine.watch();
    tokio::time::timeout(WAIT, status.wait_for(|s| s.connection == want))
        .await
        .unwrap_or_else(|_| panic!("never reached {want:?}"))
        .unwrap();
}

fn new_message() -> MessageId {
    MessageId::from_uuid(Uuid::now_v7())
}

fn post(id: MessageId, channel: ChannelId, text: &str) -> Op {
    Op::PostMessage {
        id,
        channel,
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

fn texts(engine: &Engine, channel: ChannelId) -> Vec<String> {
    let model = engine.model();
    let messages = model.messages(channel);
    messages.into_iter().map(|m| m.text.clone()).collect()
}

async fn stored(pool: &PgPool, workspace: WorkspaceId) -> i64 {
    let mut tx = pool.begin().await.unwrap();
    sqlx::query("SELECT set_config('app.workspace_id', $1, true)")
        .bind(workspace.to_string())
        .execute(&mut *tx)
        .await
        .unwrap();
    sqlx::query_scalar("SELECT count(*) FROM messages")
        .fetch_one(&mut *tx)
        .await
        .unwrap()
}

/// Makes a public channel with `people` in it.
async fn with_channel(engine: &Engine, people: Vec<domain::UserId>) -> ChannelId {
    let channel = ChannelId::from_uuid(Uuid::now_v7());
    engine
        .mutate(Op::CreateChannel {
            id: channel,
            kind: ChannelKind::Public,
            name: "general".into(),
            topic: String::new(),
            members: people,
            voice: false,
        })
        .unwrap();
    wait_for(engine, "the channel to be made", |m| m.pending() == 0).await;
    channel
}

#[sqlx::test(migrations = "../../migrations")]
async fn messages_written_offline_arrive_once_and_in_order(pool: PgPool) {
    let (workspace, ada) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let dev = member(&pool, workspace, "dev", "member").await;
    let server = start(pool.clone()).await;
    let proxy = Proxy::start(server).await;
    let (cache_a, cache_b) = (TempCache::new(), TempCache::new());
    let (adas, _) = session(&pool, ada).await;
    let (devs, _) = session(&pool, dev).await;
    let a = engine(proxy.addr, workspace, ada, &adas, &cache_a);
    let channel = with_channel(&a, vec![dev]).await;
    let b = engine(server, workspace, dev, &devs, &cache_b);
    wait_for(&b, "the channel on B", |m| m.channel(channel).is_some()).await;

    proxy.refuse(true);
    proxy.cut();
    connection(&a, Connection::Offline).await;
    let written: Vec<String> = (1..=20).map(|n| format!("message {n}")).collect();
    for text in &written[..10] {
        a.mutate(post(new_message(), channel, text)).unwrap();
    }
    // Loomis is closed and opened again before there is a connection.
    drop(a);
    let a = engine(proxy.addr, workspace, ada, &adas, &cache_a);
    for text in &written[10..] {
        a.mutate(post(new_message(), channel, text)).unwrap();
    }
    assert_eq!(texts(&a, channel), written, "shown while they wait");
    assert_eq!(a.model().pending(), 20);

    // The connection breaks twice while they are being sent, inside a message.
    let mut arrived = 0;
    for _ in 0..2 {
        proxy.cut_after(1_500);
        proxy.refuse(false);
        let deadline = tokio::time::Instant::now() + 3 * WAIT;
        loop {
            if stored(&pool, workspace).await > arrived {
                break;
            }
            assert!(tokio::time::Instant::now() < deadline, "nothing came");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        proxy.refuse(true);
        connection(&a, Connection::Offline).await;
        arrived = stored(&pool, workspace).await;
        assert!((1..20).contains(&arrived), "cut in the middle: {arrived}");
        println!("cut with {arrived} of 20 sent");
    }
    proxy.cut_after(usize::MAX);
    proxy.refuse(false);
    let settled = async {
        while a.model().pending() > 0 {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    tokio::time::timeout(3 * WAIT, settled).await.unwrap();
    wait_for(&b, "all on B", |m| m.messages(channel).len() >= 20).await;
    assert_eq!(texts(&b, channel), written);
    assert_eq!(texts(&a, channel), written);
    let numbers: Vec<i64> = b
        .model()
        .messages(channel)
        .iter()
        .map(|m| m.number)
        .collect();
    assert_eq!(numbers, (1..=20).collect::<Vec<_>>());
    assert_eq!(stored(&pool, workspace).await, 20, "none twice");
    let model = a.model();
    let sent = |m: &&protocol::MessageRow| model.delivery(m) == Delivery::Sent;
    assert_eq!(
        model.messages(channel).iter().filter(|m| sent(m)).count(),
        20
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn scrolling_back_loads_everything_and_the_cache_has_no_gap(pool: PgPool) {
    let (workspace, ada) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let dev = member(&pool, workspace, "dev", "member").await;
    let server = start(pool.clone()).await;
    let (cache_a, cache_b) = (TempCache::new(), TempCache::new());
    let (adas, _) = session(&pool, ada).await;
    let (devs, _) = session(&pool, dev).await;
    let a = engine(server, workspace, ada, &adas, &cache_a);
    let channel = with_channel(&a, vec![dev]).await;
    let total = 2 * MESSAGE_PAGE + 40;
    let mut written: Vec<String> = (1..=total).map(|n| format!("m{n}")).collect();
    let mut ids = Vec::new();
    for text in &written {
        let id = new_message();
        ids.push(id);
        a.mutate(post(id, channel, text)).unwrap();
    }
    a.mutate(Op::PinMessage {
        id: ids[2],
        on: true,
    })
    .unwrap();
    // The channel says so in a line of its own.
    written.push("Pinned a message".into());
    let total = written.len();
    let answer = new_message();
    let mut op = post(answer, channel, "an answer");
    if let Op::PostMessage { thread, .. } = &mut op {
        *thread = Some(ids[4]);
    }
    a.mutate(op).unwrap();
    // In steps: a busy computer takes a while to store so many.
    for left in [100, 50, 0] {
        wait_for(&a, "all sent", |m| m.pending() <= left).await;
    }

    let b = engine(server, workspace, dev, &devs, &cache_b);
    wait_for(&b, "the newest on B", |m| !m.messages(channel).is_empty()).await;
    connection(&b, Connection::Online).await;
    let first = b.model().messages(channel).len();
    assert!(first < total / 2, "a start is small: {first}");
    b.open_chat(Some(channel), Some(ids[4]));
    wait_for(&b, "the pin and the thread", |m| {
        m.marked_messages(channel).len() == 1 && m.thread(ids[4]).len() == 1
    })
    .await;
    assert_eq!(
        b.model().messages(channel).len(),
        first,
        "listed without gaps"
    );
    // The decision log, and what is decided while it is open.
    b.open_decisions();
    wait_for(&b, "the decision log", Model::has_decisions).await;
    assert_eq!(b.model().decisions().len(), 0);
    let decide = Op::DecideMessage {
        id: ids[1],
        on: true,
    };
    a.mutate(decide).unwrap();
    wait_for(&b, "a decision", |m| m.decisions().len() == 1).await;
    let scope = MessageScope::Channel { channel };
    while b.model().has_older_messages(&scope) {
        let before = b.model().messages(channel).len();
        b.load_older_messages(&scope);
        // Asking again while one is on its way changes nothing.
        b.load_older_messages(&scope);
        wait_for(&b, "an older page", |m| {
            m.messages(channel).len() > before || !m.has_older_messages(&scope)
        })
        .await;
    }
    assert_eq!(texts(&b, channel), written);

    // A message from long ago, saved on this device, is there on the next one by itself.
    b.mutate(Op::SaveMessage {
        id: ids[0],
        on: true,
    })
    .unwrap();
    a.mutate(post(new_message(), channel, "the last")).unwrap();
    wait_for(&b, "the last", |m| {
        m.pending() == 0 && m.messages(channel).len() == total + 1
    })
    .await;
    drop(b);
    let again = client::Cache::open(&cache_b.0).unwrap();
    let nowhere = client::Config {
        server: "http://127.0.0.1:1".into(),
        workspace,
        user: dev,
        token: String::new(),
    };
    let offline = Engine::start(nowhere, again).unwrap();
    let kept = texts(&offline, channel);
    assert_eq!(kept.last().unwrap(), "the last");
    assert_eq!(kept[..kept.len() - 1], written[total + 1 - kept.len()..]);
    drop(offline);
    let other = TempCache::new();
    let c = engine(server, workspace, dev, &devs, &other);
    wait_for(&c, "the saved message", |m| {
        m.is_saved(ids[0]) && m.message(ids[0]).is_some()
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn files_rings_typing_and_presence_reach_the_other_person(pool: PgPool) {
    let (workspace, ada) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let dev = member(&pool, workspace, "dev", "member").await;
    let server = start(pool.clone()).await;
    let (cache_a, cache_b) = (TempCache::new(), TempCache::new());
    let (adas, _) = session(&pool, ada).await;
    let (devs, _) = session(&pool, dev).await;
    let a = engine(server, workspace, ada, &adas, &cache_a);
    let channel = with_channel(&a, vec![dev]).await;
    let mut b = engine(server, workspace, dev, &devs, &cache_b);
    wait_for(&b, "ada online on B", |m| {
        m.presence(ada) == Presence::Online
    })
    .await;
    a.set_here(Here::LOCKED);
    wait_for(&b, "ada away", |m| m.presence(ada) == Presence::Away).await;
    a.typing(channel, None);
    let now = now_ms();
    wait_for(&b, "ada typing", |m| m.typing(channel, None, now) == [ada]).await;

    let to = AttachTo::Channel(channel);
    let (one, two) = tokio::join!(
        a.upload(to, "one.txt".into(), b"1".to_vec()),
        a.upload(to, "two.pdf".into(), b"22".to_vec()),
    );
    let files = vec![one.unwrap().unwrap(), two.unwrap().unwrap()];
    let id = new_message();
    let mut op = post(id, channel, "");
    if let Op::PostMessage { files: on, .. } = &mut op {
        on.clone_from(&files);
    }
    a.mutate(op).unwrap();
    let names = |e: &Engine| -> Vec<String> {
        let model = e.model();
        let files = &model.message(id).unwrap().files;
        files.iter().map(|file| file.name.clone()).collect()
    };
    assert_eq!(names(&a), ["one.txt", "two.pdf"], "before the server's row");
    let rang = tokio::time::timeout(WAIT, b.rings().recv()).await.unwrap();
    assert_eq!(rang.unwrap().id, id);
    wait_for(&b, "the files", |m| m.message(id).is_some()).await;
    assert_eq!(names(&b), ["one.txt", "two.pdf"]);
    assert_eq!(b.model().typing(channel, None, now).len(), 0, "it was sent");
    assert_eq!(b.model().unread_channels()[&channel].messages, 1);
    let read = b.model().read_channel(channel).unwrap();
    b.mutate(read).unwrap();
    assert_eq!(b.model().unread_channels().len(), 0);
    a.set_here(Here::ASLEEP);
    wait_for(&b, "ada offline", |m| m.presence(ada) == Presence::Offline).await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_status_reaches_others_also_when_it_was_chosen_offline(pool: PgPool) {
    let (workspace, ada) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let dev = member(&pool, workspace, "dev", "member").await;
    let server = start(pool.clone()).await;
    let proxy = Proxy::start(server).await;
    let (cache_a, cache_b) = (TempCache::new(), TempCache::new());
    let (adas, _) = session(&pool, ada).await;
    let (devs, _) = session(&pool, dev).await;
    let a = engine(proxy.addr, workspace, ada, &adas, &cache_a);
    let b = engine(server, workspace, dev, &devs, &cache_b);
    wait_for(&b, "ada online", |m| m.presence(ada) == Presence::Online).await;
    assert_eq!(a.model().presence(ada), Presence::Online);

    let until = client::now_ms() + 3_600_000;
    let busy = ChosenStatus {
        choice: Choice::DoNotDisturb,
        until_ms: Some(until),
        text: "In a meeting".into(),
        ..ChosenStatus::default()
    };
    a.set_status(busy.clone());
    assert_eq!(a.model().presence(ada), Presence::DoNotDisturb, "at once");
    wait_for(&b, "ada busy", |m| {
        let status = m.status(ada);
        status.presence == Presence::DoNotDisturb
            && status.until_ms == Some(until)
            && status.text == "In a meeting"
    })
    .await;
    wait_for(&a, "the server's word", |m| {
        m.chosen_status() == busy && m.status(ada).until_ms == Some(until)
    })
    .await;
    // What the server would refuse goes back to what it was.
    let endless = ChosenStatus {
        until_ms: None,
        ..busy.clone()
    };
    a.set_status(endless);
    wait_for(&a, "taken back", |m| m.chosen_status() == busy).await;

    proxy.refuse(true);
    proxy.cut();
    connection(&a, Connection::Offline).await;
    let hidden = ChosenStatus {
        choice: Choice::AppearOffline,
        ..ChosenStatus::default()
    };
    a.set_status(hidden.clone());
    proxy.refuse(false);
    a.retry();
    wait_for(&b, "ada gone", |m| m.presence(ada) == Presence::Offline).await;
    wait_for(&a, "kept", |m| m.chosen_status() == hidden).await;
    assert_eq!(
        a.model().presence(ada),
        Presence::Offline,
        "as the others see it"
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_channel_not_joined_has_no_gap_after_a_restart(pool: PgPool) {
    let (workspace, ada) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let dev = member(&pool, workspace, "dev", "member").await;
    let server = start(pool.clone()).await;
    let (cache_a, cache_b) = (TempCache::new(), TempCache::new());
    let (adas, _) = session(&pool, ada).await;
    let (devs, _) = session(&pool, dev).await;
    let a = engine(server, workspace, ada, &adas, &cache_a);
    let channel = with_channel(&a, Vec::new()).await;
    let ids: Vec<MessageId> = (0..60).map(|_| new_message()).collect();
    let written: Vec<String> = (1..=62).map(|n| format!("m{n}")).collect();
    for (&id, text) in ids.iter().zip(&written) {
        a.mutate(post(id, channel, text)).unwrap();
    }
    wait_for(&a, "all sent", |m| m.pending() == 0).await;

    let b = engine(server, workspace, dev, &devs, &cache_b);
    wait_for(&b, "the channel on B", |m| m.channel(channel).is_some()).await;
    connection(&b, Connection::Online).await;
    // The first message changes, and two more come, while B only listens.
    a.mutate(Op::ReactToMessage {
        id: ids[0],
        emoji: "👍".into(),
        on: true,
    })
    .unwrap();
    let last = new_message();
    a.mutate(post(new_message(), channel, &written[60]))
        .unwrap();
    a.mutate(post(last, channel, &written[61])).unwrap();
    wait_for(&b, "the last on B", |m| m.message(last).is_some()).await;
    drop(b);
    let b = engine(server, workspace, dev, &devs, &cache_b);
    connection(&b, Connection::Online).await;
    b.open_chat(Some(channel), None);
    let scope = MessageScope::Channel { channel };
    wait_for(&b, "the newest page", |m| m.messages(channel).len() >= 50).await;
    b.load_older_messages(&scope);
    wait_for(&b, "the rest", |m| !m.has_older_messages(&scope)).await;
    assert_eq!(texts(&b, channel), written);
}

#[sqlx::test(migrations = "../../migrations")]
async fn unread_messages_of_a_channel_joined_since_survive_a_restart(pool: PgPool) {
    let (workspace, ada) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let dev = member(&pool, workspace, "dev", "member").await;
    let server = start(pool.clone()).await;
    let (cache_a, cache_b) = (TempCache::new(), TempCache::new());
    let (adas, _) = session(&pool, ada).await;
    let (devs, _) = session(&pool, dev).await;
    let a = engine(server, workspace, ada, &adas, &cache_a);
    let channel = with_channel(&a, Vec::new()).await;
    a.mutate(post(new_message(), channel, "before")).unwrap();
    let b = engine(server, workspace, dev, &devs, &cache_b);
    wait_for(&b, "the channel on B", |m| m.channel(channel).is_some()).await;
    a.mutate(Op::SetChannelMember {
        channel,
        user: dev,
        on: true,
    })
    .unwrap();
    for text in ["one", "two"] {
        a.mutate(post(new_message(), channel, text)).unwrap();
    }
    let unread = |m: &client::Model| m.unread_channels().get(&channel).map(|u| u.messages);
    wait_for(&b, "two unread", |m| unread(m) == Some(2)).await;
    drop(b);
    let b = engine(server, workspace, dev, &devs, &cache_b);
    wait_for(&b, "two unread again", |m| unread(m) == Some(2)).await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn replies_mutes_and_marks_hold_on_every_device_and_after_a_restart(pool: PgPool) {
    let (workspace, ada) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let dev = member(&pool, workspace, "dev", "member").await;
    let server = start(pool.clone()).await;
    let caches = [TempCache::new(), TempCache::new(), TempCache::new()];
    let (adas, _) = session(&pool, ada).await;
    let (devs, _) = session(&pool, dev).await;
    let a = engine(server, workspace, ada, &adas, &caches[0]);
    let channel = with_channel(&a, vec![dev]).await;
    let to = AttachTo::Channel(channel);
    let file = a.upload(to, "plan.txt".into(), b"1".to_vec()).await;
    let ids: Vec<MessageId> = (0..3).map(|_| new_message()).collect();
    for (&id, text) in ids.iter().zip(["one", "two", "three"]) {
        a.mutate(post(id, channel, text)).unwrap();
    }
    let (reply, forward) = (new_message(), new_message());
    let mut op = post(reply, channel, "with a file");
    if let Op::PostMessage {
        reply_to, files, ..
    } = &mut op
    {
        *reply_to = Some(ids[0]);
        files.push(file.unwrap().unwrap());
    }
    a.mutate(op).unwrap();
    wait_for(&a, "the reply to be sent", |m| m.pending() == 0).await;
    let mut op = post(forward, channel, "look");
    if let Op::PostMessage { share, .. } = &mut op {
        *share = Some(reply);
    }
    a.mutate(op).unwrap();
    // The row the server sends in its place is the same to look at.
    let carried = |m: &Model| m.message(forward).unwrap().shared.clone().unwrap();
    let before = carried(&a.model());
    wait_for(&a, "the forward to be sent", |m| m.pending() == 0).await;
    let after = carried(&a.model());
    assert_eq!((before.id, &before.text), (after.id, &after.text));
    assert_eq!(after.files.len(), 1);
    assert_eq!(before.files, after.files);
    assert_eq!(before.created_ms.is_some(), after.created_ms.is_some());

    let phone = engine(server, workspace, dev, &devs, &caches[1]);
    let desk = engine(server, workspace, dev, &devs, &caches[2]);
    for b in [&phone, &desk] {
        b.open_chat(Some(channel), None);
        wait_for(b, "every message", |m| m.message(forward).is_some()).await;
        let model = b.model();
        let shown = model.message(reply).unwrap();
        assert!(matches!(model.replied(shown), Replied::Here(first) if first.id == ids[0]));
    }
    let read = desk.model().read_channel(channel).unwrap();
    desk.mutate(read).unwrap();
    let unread = |m: &Model| m.unread_channels().get(&channel).map_or(0, |u| u.messages);
    wait_for(&phone, "all read on the phone", |m| unread(m) == 0).await;
    desk.mutate(Op::UnreadFrom { id: ids[2] }).unwrap();
    assert_eq!(unread(&desk.model()), 3);
    wait_for(&phone, "unread on the phone too", |m| unread(m) == 3).await;
    assert_eq!(
        phone.model().first_unread(channel).map(|m| m.id),
        Some(ids[2])
    );

    // A muted channel counts for nothing, but still knows where the new ones begin.
    let begins = |m: &Model| m.first_unread(channel).map(|row| row.id);
    let until = client::now_ms() + 3_600_000;
    desk.mutate(Op::MuteChannel {
        channel,
        until_ms: Some(until),
    })
    .unwrap();
    wait_for(&phone, "muted on the phone too", |m| m.is_quiet(channel)).await;
    a.mutate(Op::SetChannelWriters {
        channel,
        writers: Writers::Chosen,
        people: Vec::new(),
    })
    .unwrap();
    let writes = |m: &Model| {
        let room = m.actor(None).zip(m.room(channel));
        room.is_some_and(|(actor, room)| domain::can_post(&actor, room))
    };
    wait_for(&phone, "only some may write", |m| !writes(m)).await;
    assert!(writes(&a.model()), "who runs the workspace still may");
    a.mutate(Op::PinMessage {
        id: ids[1],
        on: true,
    })
    .unwrap();
    wait_for(&phone, "the pin", |m| {
        m.messages(channel).iter().any(|row| row.event.is_some())
    })
    .await;

    let draft = Draft {
        text: "not yet".into(),
        ..Draft::default()
    };
    phone.save_draft(channel, None, Some(draft.clone()));
    drop(phone);
    let phone = engine(server, workspace, dev, &devs, &caches[1]);
    assert_eq!(phone.draft(channel, None), Some(draft));
    let check = |m: &Model| {
        assert_eq!((unread(m), begins(m)), (0, Some(ids[2])));
        assert_eq!(m.muted_until(channel), Some(until));
        assert!(m.is_quiet(channel) && !writes(m));
        assert_eq!(m.pins(channel).len(), 1);
    };
    check(&phone.model());
    connection(&phone, Connection::Online).await;
    check(&phone.model());
    let unmute = Op::MuteChannel {
        channel,
        until_ms: None,
    };
    desk.mutate(unmute).unwrap();
    wait_for(&phone, "three again: the pin's line is not new", |m| {
        unread(m) == 3
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn who_is_in_a_call_returns_after_a_lost_connection_and_ends_with_access(pool: PgPool) {
    let (workspace, ada) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let dev = member(&pool, workspace, "dev", "member").await;
    let (adas, _) = session(&pool, ada).await;
    let (devs, _) = session(&pool, dev).await;
    // Nothing answers there: a call that cannot be looked at is left alone.
    let livekit = server::LiveKit::new(
        "wss://voice.example",
        "http://127.0.0.1:9",
        "key".into(),
        "secret".into(),
    );
    let server = start_with(pool.clone(), livekit).await;
    let proxy = Proxy::start(server).await;
    let (cache_a, cache_b) = (TempCache::new(), TempCache::new());
    let a = engine(server, workspace, ada, &adas, &cache_a);
    let b = engine(proxy.addr, workspace, dev, &devs, &cache_b);
    wait_for(&a, "voice on A", Model::voice_offered).await;
    wait_for(&b, "voice on B", Model::voice_offered).await;
    let room = ChannelId::from_uuid(Uuid::now_v7());
    a.mutate(Op::CreateChannel {
        id: room,
        kind: ChannelKind::Private,
        name: "standup".into(),
        topic: String::new(),
        members: vec![dev],
        voice: true,
    })
    .unwrap();
    wait_for(&b, "the channel", |m| {
        m.channel(room).is_some_and(|channel| channel.voice)
    })
    .await;
    a.set_voice(Some(room));
    b.set_voice(Some(room));
    wait_for(&a, "both on A", |m| m.in_voice(room).len() == 2).await;
    wait_for(&b, "both on B", |m| m.in_voice(room).len() == 2).await;

    proxy.refuse(true);
    proxy.cut();
    wait_for(&a, "dev gone", |m| m.in_voice(room) == [ada]).await;
    connection(&b, Connection::Offline).await;
    assert_eq!(b.model().in_voice(room).len(), 0);
    proxy.refuse(false);
    wait_for(&a, "dev back by itself", |m| m.in_voice(room).len() == 2).await;
    wait_for(&b, "both again", |m| m.in_voice(room).len() == 2).await;

    a.mutate(Op::SetChannelMember {
        channel: room,
        user: dev,
        on: false,
    })
    .unwrap();
    wait_for(&b, "nobody to be seen", |m| m.in_voice(room).is_empty()).await;
    wait_for(&a, "dev out", |m| m.in_voice(room) == [ada]).await;
    a.set_voice(None);
    wait_for(&a, "nobody", |m| m.in_voice(room).is_empty()).await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_status_chosen_offline_does_not_undo_a_newer_one(pool: PgPool) {
    let (workspace, ada) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let server = start(pool.clone()).await;
    let proxy = Proxy::start(server).await;
    let (cache_a, cache_b) = (TempCache::new(), TempCache::new());
    let (laptop, _) = session(&pool, ada).await;
    let (phone, _) = session(&pool, ada).await;
    let laptop = engine(proxy.addr, workspace, ada, &laptop, &cache_a);
    let phone = engine(server, workspace, ada, &phone, &cache_b);
    connection(&phone, Connection::Online).await;
    let hidden = ChosenStatus {
        choice: Choice::AppearOffline,
        ..ChosenStatus::default()
    };
    // Over by the time the laptop is back, then still standing.
    for lasts_ms in [1_000, 3_600_000] {
        phone.set_status(ChosenStatus::default());
        wait_for(&laptop, "automatic", |m| {
            m.chosen_status() == ChosenStatus::default()
        })
        .await;
        proxy.refuse(true);
        proxy.cut();
        connection(&laptop, Connection::Offline).await;
        laptop.set_status(ChosenStatus {
            choice: Choice::DoNotDisturb,
            until_ms: Some(now_ms() + lasts_ms),
            ..ChosenStatus::default()
        });
        tokio::time::sleep(Duration::from_millis(1_100)).await;
        phone.set_status(hidden.clone());
        wait_for(&phone, "taken", |m| m.presence(ada) == Presence::Offline).await;
        tokio::time::sleep(Duration::from_millis(200)).await;
        proxy.refuse(false);
        laptop.retry();
        connection(&laptop, Connection::Online).await;
        wait_for(&laptop, "the phone's choice", |m| {
            m.chosen_status() == hidden
        })
        .await;
        assert_eq!(phone.model().chosen_status(), hidden, "lasts {lasts_ms} ms");
    }
}

#[tokio::test]
async fn a_server_of_version_0_2_hears_again_that_nobody_is_there() {
    use futures_util::StreamExt;
    use protocol::{ClientMessage, Envelope, decode};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let server = listener.local_addr().unwrap();
    let (tells, mut heard) = tokio::sync::mpsc::unbounded_channel();
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
            // Each connection ends once it said that nobody is there.
            while let Some(Ok(message)) = socket.next().await {
                if !message.is_binary() {
                    continue;
                }
                let said: Envelope<ClientMessage> = decode(&message.into_data()).unwrap();
                let left = matches!(said.body, ClientMessage::Here(_));
                tells.send(said.body).unwrap();
                if left {
                    break;
                }
            }
        }
    });
    let cache = TempCache::new();
    let (workspace, user) = (Uuid::now_v7(), Uuid::now_v7());
    let a = engine(
        server,
        WorkspaceId::from_uuid(workspace),
        domain::UserId::from_uuid(user),
        "token",
        &cache,
    );
    a.set_here(Here::IDLE);
    let mut last = Vec::new();
    let both = async {
        for _ in 0..2 {
            last.clear();
            loop {
                let said = heard.recv().await.unwrap();
                let left = matches!(said, ClientMessage::Here(_));
                last.push(said);
                if left {
                    break;
                }
            }
        }
    };
    tokio::time::timeout(WAIT, both).await.unwrap();
    assert!(matches!(last[0], ClientMessage::Hello { .. }), "{last:?}");
    assert_eq!(last[1], ClientMessage::Here(Here::IDLE));
}
