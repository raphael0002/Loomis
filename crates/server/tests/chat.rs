//! Chat over the real server: who may do and read what, order, deleting, files, live signals and
//! the size of a snapshot.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::print_stdout,
    reason = "integration tests"
)]

mod common;

use std::{
    collections::HashSet,
    time::{Duration, Instant},
};

use common::{Client, Server, WAIT, member, scoped_exec, session, start};
use domain::{
    AttachmentId, ChannelId, ChannelKind, Choice, ChosenStatus, IssueId, MESSAGE_PAGE, MUTE_MAX_MS,
    MessageId, Notify, Online, PINS_MAX, REACTIONS_PER_MESSAGE_MAX, RECENT_MESSAGES, Shout, UserId,
    VOICE_NOTE_NAME, WorkspaceId, Writers, direct_channel, voice_bars, voice_note_wav,
};
use protocol::{
    Change, ChannelGroup, ChannelLayout, ChatNoticeKind, ChatNoticeRow, ClientMessage,
    MessageEvent, MessageRow, MessageScope, MessageSearch, MessagesFound, Op, RejectCode, Row,
    ServerMessage, VoiceNote, encode_row,
};
use server::{bootstrap, run_due_jobs};
use sqlx::PgPool;
use uuid::Uuid;

struct Fixture {
    pool: PgPool,
    server: Server,
    workspace: WorkspaceId,
    ada: UserId,
    /// Ada, who owns the workspace.
    owner: Client,
}

async fn fixture(pool: PgPool) -> Fixture {
    let (workspace, ada) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let server = start(pool.clone()).await;
    let mut owner = Client::connect(&server, workspace, &session(&pool, ada).await).await;
    owner.hello(0).await;
    Fixture {
        pool,
        server,
        workspace,
        ada,
        owner,
    }
}

impl Fixture {
    async fn person(&self, name: &str, role: &str) -> (UserId, Client) {
        let user = member(&self.pool, self.workspace, name, role).await;
        (user, self.connect(user).await.0)
    }

    async fn connect(&self, user: UserId) -> (Client, Vec<Row>, i64) {
        let token = session(&self.pool, user).await;
        let mut client = Client::connect(&self.server, self.workspace, &token).await;
        let caught_up = client.hello(0).await;
        (client, caught_up.rows, caught_up.up_to)
    }

    /// What a device of `user` that was away since `cursor` is sent.
    async fn return_from(&self, user: UserId, cursor: i64) -> common::CatchUp {
        let token = session(&self.pool, user).await;
        let mut client = Client::connect(&self.server, self.workspace, &token).await;
        client.hello(cursor).await
    }

    async fn upload(
        &self,
        token: &str,
        channel: ChannelId,
        name: &str,
        bytes: Vec<u8>,
    ) -> (u16, AttachmentId) {
        let id = AttachmentId::from_uuid(Uuid::now_v7());
        let params = [
            ("workspace", self.workspace.to_string()),
            ("channel", channel.to_string()),
            ("id", id.to_string()),
            ("name", name.to_owned()),
        ];
        let url = format!("{}/attachments", self.server.http);
        let status = reqwest::Client::new()
            .post(reqwest::Url::parse_with_params(&url, &params).unwrap())
            .bearer_auth(token)
            .body(bytes)
            .send()
            .await
            .map_or(0, |response| response.status().as_u16());
        (status, id)
    }

    async fn link(&self, token: &str, id: AttachmentId) -> Result<String, u16> {
        let url = format!(
            "{}/attachments/{id}/link?workspace={}",
            self.server.http, self.workspace
        );
        let request = reqwest::Client::new().get(url).bearer_auth(token);
        let response = request.send().await.unwrap();
        if response.status() != 200 {
            return Err(response.status().as_u16());
        }
        let body: serde_json::Value = response.json().await.unwrap();
        Ok(body["path"].as_str().unwrap().to_owned())
    }

    async fn download(&self, path: &str) -> (u16, Vec<u8>) {
        let url = format!("{}{path}", self.server.http);
        let response = reqwest::get(url).await.unwrap();
        let status = response.status().as_u16();
        (status, response.bytes().await.unwrap().to_vec())
    }

    async fn exec(&self, sql: &str) {
        scoped_exec(&self.pool, self.workspace, sql, &[]).await;
    }

    async fn count(&self, sql: &str) -> i64 {
        let mut tx = self.pool.begin().await.unwrap();
        sqlx::query("SELECT set_config('app.workspace_id', $1, true)")
            .bind(self.workspace.to_string())
            .execute(&mut *tx)
            .await
            .unwrap();
        sqlx::query_scalar(sqlx::AssertSqlSafe(sql.to_owned()))
            .fetch_one(&mut *tx)
            .await
            .unwrap()
    }

    async fn run_nightly(&self) {
        self.exec("UPDATE jobs SET run_at = now() - interval '1 second' WHERE kind = 'nightly'")
            .await;
        run_due_jobs(&self.pool).await.unwrap();
    }
}

fn new_channel() -> ChannelId {
    ChannelId::from_uuid(Uuid::now_v7())
}

fn new_message() -> MessageId {
    MessageId::from_uuid(Uuid::now_v7())
}

fn create(id: ChannelId, kind: ChannelKind, name: &str, members: &[UserId]) -> Op {
    Op::CreateChannel {
        id,
        kind,
        name: name.into(),
        topic: String::new(),
        members: members.to_vec(),
        voice: false,
    }
}

#[derive(Default)]
struct With {
    thread: Option<MessageId>,
    mentions: Vec<UserId>,
    files: Vec<AttachmentId>,
    share: Option<MessageId>,
    reply_to: Option<MessageId>,
    quiet: bool,
    shout: Option<Shout>,
}

fn replies(to: MessageId) -> With {
    With {
        reply_to: Some(to),
        ..With::default()
    }
}

fn shouts(shout: Shout) -> With {
    With {
        shout: Some(shout),
        ..With::default()
    }
}

fn post(id: MessageId, channel: ChannelId, text: &str, with: With) -> Op {
    Op::PostMessage {
        id,
        channel,
        thread: with.thread,
        text: text.into(),
        mentions: with.mentions,
        files: with.files,
        card: None,
        share: with.share,
        reply_to: with.reply_to,
        quiet: with.quiet,
        shout: with.shout,
    }
}

async fn say(client: &mut Client, channel: ChannelId, text: &str) -> MessageId {
    let id = new_message();
    client.ack(post(id, channel, text, With::default())).await;
    id
}

/// The next change that shows message `id`.
async fn shown(client: &mut Client, id: MessageId) -> MessageRow {
    let changes = client
        .changes_until(|c| matches!(&c.row, Row::Message(m) if m.id == id))
        .await;
    let row = changes.into_iter().rev().find_map(|c| match c.row {
        Row::Message(m) if m.id == id => Some(m),
        _ => None,
    });
    row.unwrap()
}

async fn load(
    client: &mut Client,
    scope: MessageScope,
    before: Option<i64>,
) -> (Vec<MessageRow>, Option<i64>) {
    let ask = ClientMessage::LoadMessages { scope, before };
    client.send(Uuid::now_v7(), ask).await;
    loop {
        if let ServerMessage::Messages { rows, older, .. } = client.recv().await {
            return (rows, older);
        }
    }
}

fn channel_of(row: &Row) -> Option<ChannelId> {
    match row {
        Row::Channel(row) => Some(row.id),
        Row::ChannelMember(row) => Some(row.channel),
        Row::ChannelRead(row) => Some(row.channel),
        Row::ChannelNotify(row) => Some(row.channel),
        Row::Message(row) => Some(row.channel),
        Row::SavedMessage(row) => Some(row.channel),
        Row::ChatNotice(row) => Some(row.channel),
        _ => None,
    }
}

fn channels_in(rows: &[Row]) -> HashSet<ChannelId> {
    rows.iter().filter_map(channel_of).collect()
}

fn rows_of(changes: Vec<Change>) -> Vec<Row> {
    changes.into_iter().map(|change| change.row).collect()
}

fn messages_in(rows: &[Row]) -> Vec<&MessageRow> {
    let messages = rows.iter().filter_map(|row| match row {
        Row::Message(message) => Some(message),
        _ => None,
    });
    messages.collect()
}

fn notices_in(rows: &[Row]) -> Vec<ChatNoticeRow> {
    let notices = rows.iter().filter_map(|row| match row {
        Row::ChatNotice(notice) => Some(*notice),
        _ => None,
    });
    notices.collect()
}

fn holds(rows: &[Row], text: &str) -> bool {
    let has = |bytes: &[u8]| {
        bytes
            .windows(text.len())
            .any(|part| part == text.as_bytes())
    };
    rows.iter().any(|row| has(&encode_row(row).unwrap()))
}

/// Every write chat has, aimed at one channel, one message in it and one person.
fn every_write(channel: ChannelId, message: MessageId, person: UserId) -> Vec<Op> {
    let id = message;
    vec![
        Op::UpdateChannel {
            id: channel,
            name: Some("taken-over".into()),
            topic: None,
            archived: Some(true),
        },
        Op::SetChannelMember {
            channel,
            user: person,
            on: true,
        },
        Op::SetChannelMember {
            channel,
            user: person,
            on: false,
        },
        Op::ReadChannel { channel, up_to: 1 },
        Op::SetChannelNotify {
            channel,
            notify: Notify::Nothing,
        },
        Op::MuteChannel {
            channel,
            until_ms: None,
        },
        Op::SetChannelWriters {
            channel,
            writers: Writers::Everyone,
            people: Vec::new(),
        },
        Op::UnreadFrom { id },
        post(new_message(), channel, "hello", With::default()),
        post(new_message(), channel, "a reply", replies(id)),
        post(
            new_message(),
            channel,
            "an answer",
            With {
                thread: Some(id),
                ..With::default()
            },
        ),
        Op::EditMessage {
            id,
            text: "changed".into(),
            mentions: Vec::new(),
        },
        Op::DeleteMessage { id, deleted: true },
        Op::DeleteMessage { id, deleted: false },
        Op::PinMessage { id, on: true },
        Op::DecideMessage { id, on: true },
        Op::SetMessageCard { id, card: None },
        Op::ReactToMessage {
            id,
            emoji: "👍".into(),
            on: true,
        },
        Op::SaveMessage { id, on: true },
        ask(new_message(), channel, &["yes", "no"]),
        voice(
            new_message(),
            channel,
            AttachmentId::from_uuid(Uuid::now_v7()),
        ),
        Op::Vote {
            id,
            chosen: vec![0],
        },
        Op::ClosePoll { id },
        later(new_message(), channel, "later", server_now_ms() + HOUR_MS),
        Op::RemindOfMessage {
            id,
            at_ms: Some(server_now_ms() + HOUR_MS),
        },
    ]
}

#[sqlx::test(migrations = "../../migrations")]
async fn whoever_does_not_read_a_channel_can_do_nothing_in_it(pool: PgPool) {
    let f = fixture(pool).await;
    let (bob, mut bobs) = f.person("bob", "member").await;
    let (_, admin) = f.person("cleo", "admin").await;
    let (_, outsider) = f.person("dev", "member").await;
    let (gus, guest) = f.person("gus", "guest").await;
    let owner = f.connect(f.ada).await.0;
    let (public, private, client) = (new_channel(), new_channel(), new_channel());
    bobs.ack(create(public, ChannelKind::Public, "general", &[]))
        .await;
    bobs.ack(create(private, ChannelKind::Private, "plans", &[]))
        .await;
    bobs.ack(create(client, ChannelKind::Client, "himal", &[]))
        .await;
    bobs.ack(Op::OpenDirect { user: f.ada }).await;
    let direct = direct_channel(bob, f.ada);
    let mut said = Vec::new();
    for channel in [public, private, client, direct] {
        said.push((
            channel,
            say(&mut bobs, channel, "for the people here").await,
        ));
    }
    let refused = [
        ("owner", owner, vec![private, client]),
        ("admin", admin, vec![private, client, direct]),
        ("member", outsider, vec![private, client, direct]),
        ("guest", guest, vec![public, private, client, direct]),
    ];
    for (role, mut person, closed) in refused {
        for &(channel, message) in said.iter().filter(|(channel, _)| closed.contains(channel)) {
            for op in every_write(channel, message, gus) {
                let name = format!("{role}: {op:?}");
                assert_eq!(person.reject(op).await, RejectCode::NotFound, "{name}");
            }
            let share = With {
                share: Some(message),
                ..With::default()
            };
            if role != "guest" {
                let op = post(new_message(), public, "", share);
                assert_eq!(
                    person.reject(op).await,
                    RejectCode::NotFound,
                    "{role} shares"
                );
            }
        }
    }
    assert_eq!(f.count("SELECT count(*) FROM messages").await, 4);
    assert_eq!(
        f.count("SELECT count(*) FROM messages WHERE body = 'for the people here'")
            .await,
        4
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn whoever_reads_a_channel_still_does_only_what_is_theirs(pool: PgPool) {
    let f = fixture(pool).await;
    let (bob, mut bobs) = f.person("bob", "member").await;
    let (dev, mut devs) = f.person("dev", "member").await;
    let (gus, mut guest) = f.person("gus", "guest").await;
    let client = new_channel();
    bobs.ack(create(client, ChannelKind::Client, "himal", &[dev, gus]))
        .await;
    let id = say(&mut bobs, client, "bob's").await;
    let own = |op: &Op| {
        matches!(
            op,
            Op::ReadChannel { .. }
                | Op::SetChannelNotify { .. }
                | Op::MuteChannel { .. }
                | Op::UnreadFrom { .. }
                | Op::PostMessage { .. }
                | Op::ReactToMessage { .. }
                | Op::SaveMessage { .. }
                | Op::PostPoll { .. }
                | Op::ScheduleMessage { .. }
                | Op::RemindOfMessage { .. }
        )
    };
    let marks = |op: &Op| {
        matches!(
            op,
            Op::PinMessage { .. } | Op::DecideMessage { .. } | Op::SetMessageCard { .. }
        )
    };
    let writes = |person| every_write(client, id, person).into_iter();
    // Restoring one that is not deleted changes nothing for anyone. The message is no poll, and
    // nobody uploaded what the spoken one names.
    let writes = |person| {
        writes(person).filter(|op| {
            !matches!(
                op,
                Op::DeleteMessage { deleted: false, .. }
                    | Op::Vote { .. }
                    | Op::ClosePoll { .. }
                    | Op::PostVoice { .. }
            )
        })
    };
    for op in writes(bob) {
        let name = format!("{op:?}");
        match guest.mutate(op.clone()).await {
            ServerMessage::Ack { .. } => assert!(own(&op), "a guest may not: {name}"),
            ServerMessage::Reject { code, .. } => {
                assert!(!own(&op), "a guest may: {name}");
                assert_eq!(code, RejectCode::Forbidden, "{name}");
            }
            other => panic!("{other:?}"),
        }
    }
    for op in writes(bob) {
        let name = format!("{op:?}");
        let adds = matches!(op, Op::SetChannelMember { on: true, .. });
        let may = own(&op) || marks(&op) || adds;
        let done = matches!(devs.mutate(op).await, ServerMessage::Ack { .. });
        assert_eq!(done, may, "a member: {name}");
    }
    // Guests make no channels and begin no conversations.
    for kind in [
        ChannelKind::Public,
        ChannelKind::Private,
        ChannelKind::Client,
    ] {
        let op = create(new_channel(), kind, "mine", &[]);
        assert_eq!(guest.reject(op).await, RejectCode::Forbidden);
    }
    let op = Op::OpenDirect { user: bob };
    assert_eq!(guest.reject(op).await, RejectCode::Forbidden);
    // Nobody makes a direct channel as if it were another, or puts a guest among members.
    let op = create(new_channel(), ChannelKind::Direct, "x", &[dev]);
    assert_eq!(bobs.reject(op).await, RejectCode::Forbidden);
    let op = create(direct_channel(bob, dev), ChannelKind::Private, "x", &[]);
    assert_eq!(bobs.reject(op).await, RejectCode::Invalid);
    for kind in [ChannelKind::Public, ChannelKind::Private] {
        let op = create(new_channel(), kind, "with-gus", &[gus]);
        assert_eq!(bobs.reject(op).await, RejectCode::Forbidden);
    }
    let op = Op::OpenDirect { user: bob };
    assert_eq!(bobs.reject(op).await, RejectCode::Forbidden);
}

#[sqlx::test(migrations = "../../migrations")]
async fn each_role_is_sent_only_the_channels_it_reads(pool: PgPool) {
    let f = fixture(pool).await;
    let (bob, mut bobs) = f.person("bob", "member").await;
    let (cleo, _) = f.person("cleo", "admin").await;
    let (dev, _) = f.person("dev", "member").await;
    let (gus, _) = f.person("gus", "guest").await;
    let (_, _, before) = f.connect(bob).await;
    let everyone = [f.ada, bob, cleo, dev, gus];
    // Online while it all happens.
    let mut online = Vec::new();
    for user in everyone {
        online.push(f.connect(user).await.0);
    }
    let (public, private, client) = (new_channel(), new_channel(), new_channel());
    let direct = direct_channel(bob, dev);
    bobs.ack(create(public, ChannelKind::Public, "general", &[]))
        .await;
    bobs.ack(create(private, ChannelKind::Private, "plans", &[cleo]))
        .await;
    bobs.ack(create(client, ChannelKind::Client, "himal", &[gus]))
        .await;
    bobs.ack(Op::OpenDirect { user: dev }).await;
    let all = [public, private, client, direct];
    let mut said = Vec::new();
    for channel in all {
        let id = say(&mut bobs, channel, "hi").await;
        bobs.ack(Op::PinMessage { id, on: true }).await;
        bobs.ack(Op::DecideMessage { id, on: true }).await;
        bobs.ack(Op::SaveMessage { id, on: true }).await;
        bobs.ack(Op::ReadChannel { channel, up_to: 1 }).await;
        let with = With {
            thread: Some(id),
            mentions: vec![f.ada, cleo, dev, gus],
            ..With::default()
        };
        bobs.ack(post(new_message(), channel, "an answer", with))
            .await;
        said.push(id);
    }
    let last = say(&mut bobs, public, "last").await;
    // Only its two people get this one, so everyone has a last thing to wait for.
    let mut guests_last = None;
    for id in [client] {
        guests_last = Some(say(&mut bobs, id, "last").await);
    }
    let reads: [&[ChannelId]; 5] = [
        &[public],
        &all,
        &[public, private],
        &[public, direct],
        &[client],
    ];
    for ((user, reads), mut live) in everyone.into_iter().zip(reads).zip(online) {
        let reads: HashSet<ChannelId> = reads.iter().copied().collect();
        let end = if user == gus {
            guests_last.unwrap()
        } else {
            last
        };
        let streamed = live
            .changes_until(|c| matches!(&c.row, Row::Message(m) if m.id == end))
            .await;
        let streamed = rows_of(streamed);
        let (mut fresh, snapshot, _) = f.connect(user).await;
        let missed = f.return_from(user, before).await;
        assert!(!missed.snapshot, "new channels stream to who was away");
        let missed = rows_of(missed.changes);
        for (how, rows) in [
            ("live", &streamed),
            ("snapshot", &snapshot),
            ("missed", &missed),
        ] {
            assert_eq!(channels_in(rows), reads, "{how}");
            for row in rows {
                let private_to = match row {
                    Row::ChannelNotify(row) => row.user,
                    Row::SavedMessage(row) => row.user,
                    Row::ChatNotice(row) => row.user,
                    Row::ChannelRead(row) if row.channel != direct => row.user,
                    _ => user,
                };
                assert_eq!(private_to, user, "{how}: {row:?}");
            }
        }
        for (&channel, &root) in all.iter().zip(&said) {
            let scopes = [
                MessageScope::Channel { channel },
                MessageScope::Details { channel },
                MessageScope::Thread { root },
                MessageScope::Exactly { ids: vec![root] },
            ];
            for scope in scopes {
                let name = format!("{scope:?}");
                let (rows, _) = load(&mut fresh, scope, None).await;
                assert_eq!(rows.is_empty(), !reads.contains(&channel), "{name}");
            }
        }
        let (decided, _) = load(&mut fresh, MessageScope::Decisions, None).await;
        let decided: HashSet<ChannelId> = decided.iter().map(|row| row.channel).collect();
        assert_eq!(decided, reads, "decisions");
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_message_shows_on_another_device_within_a_second(pool: PgPool) {
    let mut f = fixture(pool).await;
    let (dev, mut devs) = f.person("dev", "member").await;
    f.owner.ack(Op::OpenDirect { user: dev }).await;
    let direct = direct_channel(f.ada, dev);
    let (mut second, _, _) = f.connect(f.ada).await;
    let began = Instant::now();
    let id = new_message();
    let sent = Uuid::now_v7();
    let op = post(id, direct, "नमस्ते", With::default());
    let first = f.owner.mutate_with(sent, op.clone()).await;
    let there = shown(&mut devs, id).await;
    let here = shown(&mut second, id).await;
    let took = began.elapsed();
    println!("shown on both other devices after {took:?}");
    assert!(took < Duration::from_secs(1), "{took:?}");
    assert_eq!((there.text.as_str(), there.number), ("नमस्ते", 1));
    assert_eq!(there, here);
    // The answer was lost and the app sends it again: still one message.
    assert_eq!(f.owner.mutate_with(sent, op).await, first);
    assert_eq!(f.count("SELECT count(*) FROM messages").await, 1);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_deleted_message_says_nothing_to_anyone(pool: PgPool) {
    const SECRET: &str = "the launch code is 4711";
    let mut f = fixture(pool).await;
    let (dev, mut devs) = f.person("dev", "member").await;
    let (_, mut bobs) = f.person("bob", "member").await;
    let (general, other) = (new_channel(), new_channel());
    f.owner
        .ack(create(general, ChannelKind::Public, "general", &[dev]))
        .await;
    f.owner
        .ack(create(other, ChannelKind::Public, "other", &[dev]))
        .await;
    let (_, _, before) = f.connect(dev).await;
    let ada = session(&f.pool, f.ada).await;
    let (status, file) = f.upload(&ada, general, "code.txt", b"4711".to_vec()).await;
    assert_eq!(status, 201);
    let id = new_message();
    let with = With {
        files: vec![file],
        mentions: vec![dev],
        ..With::default()
    };
    f.owner.ack(post(id, general, SECRET, with)).await;
    f.owner.ack(Op::DecideMessage { id, on: true }).await;
    devs.ack(Op::SaveMessage { id, on: true }).await;
    let answer = new_message();
    let with = With {
        thread: Some(id),
        ..With::default()
    };
    devs.ack(post(answer, general, "noted", with)).await;
    let passed_on = new_message();
    let with = With {
        share: Some(id),
        ..With::default()
    };
    devs.ack(post(passed_on, other, "look", with)).await;
    let link = f.link(&ada, file).await.unwrap();
    assert_eq!(f.download(&link).await, (200, b"4711".to_vec()));
    // It is really there, so what follows means something.
    let (rows, _) = load(
        &mut bobs,
        MessageScope::Exactly {
            ids: vec![id, passed_on],
        },
        None,
    )
    .await;
    let rows: Vec<Row> = rows.into_iter().map(Row::Message).collect();
    assert!(holds(&rows[..1], SECRET) && holds(&rows[1..], SECRET));

    let not_hers = Op::DeleteMessage { id, deleted: true };
    assert_eq!(devs.reject(not_hers).await, RejectCode::Forbidden);
    f.owner.ack(Op::DeleteMessage { id, deleted: true }).await;

    let missed = f.return_from(dev, before).await;
    assert!(!missed.snapshot);
    let missed = rows_of(missed.changes);
    let gone = messages_in(&missed)
        .into_iter()
        .find(|m| m.id == id)
        .unwrap();
    assert!(gone.deleted && gone.files.is_empty() && gone.decided.is_none());
    assert_eq!(gone.replies, 1, "its answers stay");
    let (mut fresh, snapshot, _) = f.connect(dev).await;
    let mut loaded = Vec::new();
    for scope in [
        MessageScope::Channel { channel: general },
        MessageScope::Channel { channel: other },
        MessageScope::Details { channel: general },
        MessageScope::Thread { root: id },
        MessageScope::Exactly {
            ids: vec![id, passed_on],
        },
    ] {
        loaded.extend(load(&mut fresh, scope, None).await.0);
    }
    let loaded: Vec<Row> = loaded.into_iter().map(Row::Message).collect();
    for (how, rows) in [
        ("missed", &missed),
        ("snapshot", &snapshot),
        ("loaded", &loaded),
    ] {
        assert!(!holds(rows, SECRET), "{how} has its text");
        assert!(!holds(rows, "code.txt"), "{how} has its file");
    }
    assert_eq!(notices_in(&snapshot).len(), 0, "it left Activity");
    let kept = "SELECT count(*) FROM change_log WHERE position('4711'::bytea IN payload) > 0";
    assert_eq!(f.count(kept).await, 0, "nor is it in the log");
    assert_eq!(f.download(&link).await.0, 404, "a link from before is dead");
    assert_eq!(f.link(&ada, file).await, Err(404));
    let edit = Op::EditMessage {
        id,
        text: "again".into(),
        mentions: Vec::new(),
    };
    assert_eq!(f.owner.reject(edit).await, RejectCode::NotFound);

    // Undo brings all of it back.
    let restore = Op::DeleteMessage { id, deleted: false };
    assert_eq!(devs.reject(restore.clone()).await, RejectCode::Forbidden);
    f.owner.ack(restore.clone()).await;
    let ids = vec![id, passed_on];
    let (back, _) = load(&mut fresh, MessageScope::Exactly { ids }, None).await;
    assert!(back[0].text == SECRET && back[0].files.len() == 1 && back[0].decided.is_some());
    assert_eq!(back[1].shared.as_ref().unwrap().text, SECRET);

    // After 30 days it is gone for good; its answers keep their place.
    f.owner.ack(Op::DeleteMessage { id, deleted: true }).await;
    devs.ack(Op::DeleteMessage {
        id: passed_on,
        deleted: true,
    })
    .await;
    f.exec(
        "UPDATE messages SET deleted_at = now() - interval '29 days' WHERE deleted_at IS NOT NULL",
    )
    .await;
    f.run_nightly().await;
    let left = "SELECT count(*) FROM messages WHERE position('4711' IN body) > 0";
    assert_eq!(f.count(left).await, 1, "not a day early");
    f.exec(
        "UPDATE messages SET deleted_at = now() - interval '31 days' WHERE deleted_at IS NOT NULL",
    )
    .await;
    assert_eq!(f.owner.reject(restore).await, RejectCode::NotFound);
    f.run_nightly().await;
    assert_eq!(f.count(left).await, 0);
    for table in ["attachments", "attachment_blobs", "saved_messages"] {
        let sql = format!("SELECT count(*) FROM {table}");
        assert_eq!(f.count(&sql).await, 0, "{table}");
    }
    assert_eq!(f.count("SELECT count(*) FROM messages").await, 2);
    let (thread, _) = load(&mut fresh, MessageScope::Thread { root: id }, None).await;
    assert_eq!(thread.len(), 1);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_file_is_only_for_who_reads_its_channel(pool: PgPool) {
    let mut f = fixture(pool).await;
    let (dev, mut devs) = f.person("dev", "member").await;
    let (cleo, mut cleos) = f.person("cleo", "admin").await;
    let (gus, _) = f.person("gus", "guest").await;
    let (public, private) = (new_channel(), new_channel());
    f.owner
        .ack(create(public, ChannelKind::Public, "general", &[]))
        .await;
    f.owner
        .ack(create(private, ChannelKind::Private, "plans", &[dev]))
        .await;
    let ada = session(&f.pool, f.ada).await;
    let devs_token = session(&f.pool, dev).await;
    let cleos_token = session(&f.pool, cleo).await;
    let guests_token = session(&f.pool, gus).await;

    for (name, bytes) in [
        ("setup.exe", b"anything".to_vec()),
        ("photo.png", [b"MZ".as_slice(), &[0; 80]].concat()),
        ("notes.txt", b"\x7fELF\x02\x01".to_vec()),
        ("setup.e\u{1}xe", b"anything".to_vec()),
    ] {
        assert_eq!(f.upload(&ada, private, name, bytes).await.0, 400, "{name}");
    }
    let (status, _) = f
        .upload(&cleos_token, private, "a.txt", b"a".to_vec())
        .await;
    assert_eq!(status, 404, "not a member");
    let (status, _) = f
        .upload(&guests_token, public, "a.txt", b"a".to_vec())
        .await;
    assert_eq!(status, 404, "a guest");
    // More than an issue's file may be.
    let large = vec![b'x'; 26 * 1024 * 1024];
    assert_eq!(f.upload(&ada, private, "large.bin", large).await.0, 201);
    let larger = vec![b'x'; 50 * 1024 * 1024 + 1];
    let (status, _) = f.upload(&ada, private, "larger.bin", larger).await;
    assert!(status == 413 || status == 0, "{status}");

    let (_, one) = f.upload(&ada, private, "one.txt", b"1".to_vec()).await;
    let (_, two) = f.upload(&ada, private, "two.txt", b"2".to_vec()).await;
    assert!(f.link(&ada, one).await.is_ok(), "her own before it is sent");
    assert_eq!(f.link(&devs_token, one).await, Err(404), "not theirs yet");
    let with = |files: Vec<AttachmentId>| With {
        files,
        ..With::default()
    };
    let stolen = post(new_message(), private, "", with(vec![one]));
    assert_eq!(devs.reject(stolen).await, RejectCode::Invalid);
    let elsewhere = post(new_message(), public, "", with(vec![one]));
    assert_eq!(f.owner.reject(elsewhere).await, RejectCode::Invalid);
    let id = new_message();
    f.owner
        .ack(post(id, private, "", with(vec![two, one])))
        .await;
    let files = shown(&mut devs, id).await.files;
    assert_eq!(
        files.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(),
        ["two.txt", "one.txt"],
        "in the order they were put"
    );
    let twice = post(new_message(), private, "", with(vec![one]));
    assert_eq!(f.owner.reject(twice).await, RejectCode::Invalid);

    let link = f.link(&devs_token, one).await.unwrap();
    assert_eq!(f.download(&link).await, (200, b"1".to_vec()));
    assert_eq!(f.link(&cleos_token, one).await, Err(404), "an admin");
    assert_eq!(f.link(&guests_token, one).await, Err(404), "a guest");
    let forged = link.replace(&dev.to_string(), &cleo.to_string());
    assert_eq!(f.download(&forged).await.0, 403);
    // Taken out of the channel: the link they still have no longer works.
    f.owner
        .ack(Op::SetChannelMember {
            channel: private,
            user: dev,
            on: false,
        })
        .await;
    assert_eq!(f.download(&link).await.0, 404);
    assert_eq!(f.link(&devs_token, one).await, Err(404));
    assert_eq!(
        cleos.reject(Op::SaveMessage { id, on: true }).await,
        RejectCode::NotFound
    );
    // An upload whose message never came is removed.
    f.exec("UPDATE attachments SET created_at = now() - interval '8 days'")
        .await;
    f.run_nightly().await;
    assert_eq!(f.count("SELECT count(*) FROM attachments").await, 2);
}

#[sqlx::test(migrations = "../../migrations")]
async fn mentions_and_answers_follow_each_persons_setting(pool: PgPool) {
    let mut f = fixture(pool).await;
    let (dev, mut devs) = f.person("dev", "member").await;
    let (bob, mut bobs) = f.person("bob", "member").await;
    let (cleo, _) = f.person("cleo", "admin").await;
    let private = new_channel();
    f.owner
        .ack(create(private, ChannelKind::Private, "plans", &[dev, bob]))
        .await;
    bobs.ack(Op::SetChannelNotify {
        channel: private,
        notify: Notify::Nothing,
    })
    .await;
    devs.ack(Op::SetChannelNotify {
        channel: private,
        notify: Notify::Mentions,
    })
    .await;
    let id = new_message();
    let everyone = With {
        mentions: vec![dev, bob, cleo, f.ada],
        ..With::default()
    };
    f.owner.ack(post(id, private, "@all", everyone)).await;
    let row = shown(&mut devs, id).await;
    let mut listed = vec![dev, bob, f.ada];
    listed.sort_unstable();
    assert_eq!(row.mentions, listed, "not who cannot read it");
    let answer = new_message();
    let with = With {
        thread: Some(id),
        ..With::default()
    };
    devs.ack(post(answer, private, "yes", with)).await;

    let notices = |rows: Vec<Row>| notices_in(&rows);
    let devs_own = notices(f.connect(dev).await.1);
    assert_eq!(devs_own.len(), 1);
    let mention = devs_own[0];
    assert_eq!(
        (mention.kind, mention.message, mention.actor, mention.read),
        (ChatNoticeKind::Mention, id, f.ada, false)
    );
    assert_eq!(notices(f.connect(bob).await.1).len(), 0, "muted");
    assert_eq!(notices(f.connect(cleo).await.1).len(), 0, "not in it");
    let adas = notices(f.connect(f.ada).await.1);
    assert_eq!(adas.len(), 1, "not for mentioning herself");
    assert_eq!(
        (adas[0].kind, adas[0].message, adas[0].thread),
        (ChatNoticeKind::Reply, answer, Some(id))
    );
    let read = |ids, read| Op::ReadNotifications { ids, read };
    let not_theirs = read(vec![mention.id], true);
    assert_eq!(bobs.reject(not_theirs).await, RejectCode::NotFound);
    // Twice, as from two devices; and unread again.
    for (to, again) in [(true, false), (true, true), (false, false)] {
        devs.ack(read(vec![mention.id], to)).await;
        let now = notices(f.connect(dev).await.1);
        assert_eq!(now[0].read, to, "again: {again}");
    }
    // An edit only reaches who it newly mentions.
    let edit = Op::EditMessage {
        id: answer,
        text: "yes @ada".into(),
        mentions: vec![f.ada, dev],
    };
    devs.ack(edit).await;
    assert_eq!(notices(f.connect(f.ada).await.1).len(), 1);
}

#[sqlx::test(migrations = "../../migrations")]
async fn reading_goes_forward_and_only_a_direct_channel_tells(pool: PgPool) {
    let mut f = fixture(pool).await;
    let (dev, mut devs) = f.person("dev", "member").await;
    let public = new_channel();
    f.owner
        .ack(create(public, ChannelKind::Public, "general", &[dev]))
        .await;
    f.owner.ack(Op::OpenDirect { user: dev }).await;
    let direct = direct_channel(f.ada, dev);
    for channel in [public, direct] {
        for text in ["one", "two", "three"] {
            say(&mut f.owner, channel, text).await;
        }
    }
    let up_to = |rows: &[Row], channel, user| {
        rows.iter().find_map(|row| match row {
            Row::ChannelRead(read) if read.channel == channel && read.user == user => {
                Some(read.up_to)
            }
            _ => None,
        })
    };
    for (asked, kept) in [(2, 2), (1, 2), (99, 3)] {
        for channel in [public, direct] {
            let up_to = asked;
            devs.ack(Op::ReadChannel { channel, up_to }).await;
        }
        let rows = f.connect(dev).await.1;
        assert_eq!(up_to(&rows, public, dev), Some(kept));
        let adas = f.connect(f.ada).await.1;
        assert_eq!(up_to(&adas, direct, dev), Some(kept), "Seen");
        assert_eq!(up_to(&adas, public, dev), None);
    }
    // Someone who joins later has nothing unread.
    let (bob, mut bobs) = f.person("bob", "member").await;
    let joins = Op::SetChannelMember {
        channel: public,
        user: bob,
        on: true,
    };
    bobs.ack(joins).await;
    assert_eq!(up_to(&f.connect(bob).await.1, public, bob), Some(3));
    // Writing joins too.
    let (cleo, mut cleos) = f.person("cleo", "member").await;
    say(&mut cleos, public, "hi all").await;
    let rows = f.connect(cleo).await.1;
    assert!(
        rows.iter().any(
            |row| matches!(row, Row::ChannelMember(m) if m.channel == public && m.user == cleo)
        )
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn coming_and_going_changes_what_a_device_holds(pool: PgPool) {
    let mut f = fixture(pool).await;
    let (dev, mut devs) = f.person("dev", "member").await;
    let private = new_channel();
    f.owner
        .ack(create(private, ChannelKind::Private, "plans", &[]))
        .await;
    say(&mut f.owner, private, "before dev came").await;
    let (_, _, before) = f.connect(dev).await;
    let set = |on| Op::SetChannelMember {
        channel: private,
        user: dev,
        on,
    };
    for on in [true, false] {
        let (_, _, away) = f.connect(dev).await;
        f.owner.ack(set(on)).await;
        // Online: a new snapshot, as what is older does not stream.
        let rows = loop {
            if let ServerMessage::Snapshot { rows, .. } = devs.recv().await {
                break rows;
            }
        };
        assert_eq!(channels_in(&rows).contains(&private), on);
        assert_eq!(holds(&rows, "before dev came"), on);
        let back = f.return_from(dev, away).await;
        assert!(back.snapshot);
        assert_eq!(channels_in(&back.rows).contains(&private), on);
    }
    let back = f.return_from(dev, before).await;
    assert!(back.snapshot && !channels_in(&back.rows).contains(&private));
}

#[sqlx::test(migrations = "../../migrations")]
async fn older_messages_come_in_pages(pool: PgPool) {
    let mut f = fixture(pool).await;
    let channel = new_channel();
    f.owner
        .ack(create(channel, ChannelKind::Public, "general", &[]))
        .await;
    let total = 2 * i64::try_from(MESSAGE_PAGE).unwrap() + 5;
    for n in 1..=total {
        say(&mut f.owner, channel, &format!("m{n}")).await;
    }
    let (mut fresh, rows, _) = f.connect(f.ada).await;
    let recent: Vec<i64> = messages_in(&rows).iter().map(|m| m.number).collect();
    let first = total - RECENT_MESSAGES + 1;
    assert_eq!(recent, (first..=total).collect::<Vec<_>>());
    let scope = MessageScope::Channel { channel };
    let mut all = Vec::new();
    let mut before = None;
    loop {
        let (page, older) = load(&mut fresh, scope.clone(), before).await;
        assert!(page.len() <= MESSAGE_PAGE);
        all.splice(0..0, page.into_iter().map(|m| m.number));
        before = older;
        if older.is_none() {
            break;
        }
    }
    assert_eq!(all, (1..=total).collect::<Vec<_>>(), "no gap, none twice");
    // Long ones are cut by size, so a page always fits a frame.
    let long = "ञ".repeat(10_000);
    for _ in 0..MESSAGE_PAGE {
        say(&mut f.owner, channel, &long).await;
    }
    let (page, older) = load(&mut fresh, scope, None).await;
    assert!(!page.is_empty() && page.len() < MESSAGE_PAGE && older.is_some());
}

#[sqlx::test(migrations = "../../migrations")]
async fn two_people_share_one_direct_channel(pool: PgPool) {
    let mut f = fixture(pool).await;
    let (dev, mut devs) = f.person("dev", "member").await;
    // Both at once, each without having heard of the other's.
    let (one, two) = tokio::join!(
        f.owner.mutate(Op::OpenDirect { user: dev }),
        devs.mutate(Op::OpenDirect { user: f.ada }),
    );
    for answer in [one, two] {
        assert!(matches!(answer, ServerMessage::Ack { .. }), "{answer:?}");
    }
    assert_eq!(f.count("SELECT count(*) FROM channels").await, 1);
    let direct = direct_channel(dev, f.ada);
    // Two people, always.
    for user in [dev, f.ada] {
        let leave = Op::SetChannelMember {
            channel: direct,
            user,
            on: false,
        };
        assert_eq!(devs.reject(leave).await, RejectCode::Forbidden);
    }
    let (bob, _) = f.person("bob", "member").await;
    let third = Op::SetChannelMember {
        channel: direct,
        user: bob,
        on: true,
    };
    assert_eq!(devs.reject(third).await, RejectCode::Forbidden);
    // A suspended person's messages stay; nobody new writes to them.
    say(&mut devs, direct, "still here").await;
    f.owner
        .ack(Op::ArchiveMember {
            user: dev,
            archived: true,
            reason: String::new(),
        })
        .await;
    let rows = f.connect(f.ada).await.1;
    assert!(holds(&rows, "still here"));
    let (_, mut cleos) = f.person("cleo", "member").await;
    let op = Op::OpenDirect { user: dev };
    assert_eq!(cleos.reject(op).await, RejectCode::Forbidden);
}

fn server_now_ms() -> i64 {
    let now = std::time::SystemTime::now();
    let since = now.duration_since(std::time::UNIX_EPOCH).unwrap();
    i64::try_from(since.as_millis()).unwrap()
}

async fn next_live(client: &mut Client) -> ServerMessage {
    loop {
        if let Some(message) = client.live.pop_front() {
            return message;
        }
        client.pump().await;
    }
}

/// The next that is not the presence of somebody other than `user`, who may be told of late.
async fn next_live_of(client: &mut Client, user: UserId) -> ServerMessage {
    loop {
        match next_live(client).await {
            ServerMessage::Online { user: other, .. } if other != user => {}
            message => return message,
        }
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn typing_and_presence_are_live_and_never_stored(pool: PgPool) {
    let mut f = fixture(pool).await;
    let private = new_channel();
    let (dev, mut devs) = f.person("dev", "member").await;
    let here = ServerMessage::Online {
        user: dev,
        online: Online::Active,
    };
    assert_eq!(next_live(&mut f.owner).await, here);
    let ada = ServerMessage::Online {
        user: f.ada,
        online: Online::Active,
    };
    assert_eq!(next_live(&mut devs).await, ada, "told on arrival");
    let (gus, mut guest) = f.person("gus", "guest").await;
    assert!(guest.quiet(Duration::from_millis(200)).await);
    assert_eq!(guest.live.len(), 0, "a guest shares no channel with them");
    let (_, mut bobs) = f.person("bob", "member").await;
    f.owner
        .ack(create(private, ChannelKind::Client, "himal", &[dev, gus]))
        .await;
    // Now they do, so the guest learns who is here.
    let mut seen = HashSet::new();
    while seen.len() < 2 {
        if let ServerMessage::Online { user, online } = next_live(&mut guest).await {
            assert_eq!(online, Online::Active);
            seen.insert(user);
        }
    }
    assert_eq!(seen, HashSet::from([f.ada, dev]));

    let typing = ClientMessage::Typing {
        channel: private,
        thread: None,
    };
    let before = f.count("SELECT count(*) FROM change_log").await;
    f.owner.send(Uuid::now_v7(), typing.clone()).await;
    let heard = ServerMessage::Typing {
        channel: private,
        thread: None,
        user: f.ada,
    };
    loop {
        if next_live(&mut devs).await == heard {
            break;
        }
    }
    // Someone who is not in it neither hears nor is heard.
    bobs.send(Uuid::now_v7(), typing).await;
    assert!(bobs.quiet(Duration::from_millis(300)).await);
    let typed = |m: &ServerMessage| matches!(m, ServerMessage::Typing { .. });
    assert!(!bobs.live.iter().any(typed));

    let is = |online| ServerMessage::Online {
        user: f.ada,
        online,
    };
    let away = |away| {
        ClientMessage::Here(protocol::Here {
            away,
            ..protocol::Here::ACTIVE
        })
    };
    f.owner.send(Uuid::now_v7(), away(true)).await;
    let mut told = Vec::new();
    while told.last() != Some(&is(Online::Away)) {
        told.push(next_live(&mut devs).await);
    }
    assert!(!told.iter().any(typed), "only ada typed, and once");
    // On a second device they are active, away or not on the first.
    let asleep = ClientMessage::Here(protocol::Here::ASLEEP);
    let (mut second, _, _) = f.connect(f.ada).await;
    assert_eq!(next_live_of(&mut devs, f.ada).await, is(Online::Active));
    second.send(Uuid::now_v7(), asleep.clone()).await;
    assert_eq!(next_live_of(&mut devs, f.ada).await, is(Online::Away));
    f.owner.send(Uuid::now_v7(), asleep).await;
    assert_eq!(next_live_of(&mut devs, f.ada).await, is(Online::Offline));
    let mut tx = f.pool.begin().await.unwrap();
    sqlx::query("SELECT set_config('app.workspace_id', $1, true)")
        .bind(f.workspace.to_string())
        .execute(&mut *tx)
        .await
        .unwrap();
    let after: i64 = sqlx::query_scalar("SELECT count(*) FROM change_log")
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    assert_eq!(after, before);
}

#[sqlx::test(migrations = "../../migrations")]
async fn channels_keep_their_names_and_archives_only_read(pool: PgPool) {
    let mut f = fixture(pool).await;
    let (dev, mut devs) = f.person("dev", "member").await;
    let id = new_channel();
    f.owner
        .ack(create(id, ChannelKind::Public, " Q3 Launch! ", &[]))
        .await;
    let taken = create(new_channel(), ChannelKind::Public, "q3-launch", &[]);
    assert_eq!(devs.reject(taken).await, RejectCode::Conflict);
    let unseen = create(new_channel(), ChannelKind::Private, "q3-launch", &[]);
    devs.ack(unseen).await;
    let message = say(&mut f.owner, id, "hello").await;
    let archive = |archived| Op::UpdateChannel {
        id,
        name: None,
        topic: None,
        archived: Some(archived),
    };
    assert_eq!(devs.reject(archive(true)).await, RejectCode::Forbidden);
    f.owner.ack(archive(true)).await;
    let late = post(new_message(), id, "late", With::default());
    assert_eq!(devs.reject(late).await, RejectCode::NotFound);
    let (page, _) = load(&mut devs, MessageScope::Channel { channel: id }, None).await;
    assert_eq!(page.len(), 1, "it can still be read");
    f.owner.ack(archive(false)).await;
    // A card needs a task its writer can see.
    let card = Some(IssueId::from_uuid(Uuid::now_v7()));
    let op = Op::SetMessageCard { id: message, card };
    assert_eq!(devs.reject(op).await, RejectCode::NotFound);
    let unknown = Op::ReactToMessage {
        id: message,
        emoji: "not one".into(),
        on: true,
    };
    assert_eq!(devs.reject(unknown).await, RejectCode::Invalid);
    let react = |on| Op::ReactToMessage {
        id: message,
        emoji: "🎉".into(),
        on,
    };
    devs.ack(react(true)).await;
    devs.ack(react(true)).await;
    let scope = || MessageScope::Exactly { ids: vec![message] };
    let (rows, _) = load(&mut devs, scope(), None).await;
    assert_eq!(rows[0].reactions[0].users, [dev]);
    devs.ack(react(false)).await;
    let (rows, _) = load(&mut devs, scope(), None).await;
    assert_eq!(rows[0].reactions.len(), 0);
}

/// A busy workspace: 60 people, 40 channels they are all in, 200 messages in each.
#[sqlx::test(migrations = "../../migrations")]
async fn a_snapshot_stays_small(pool: PgPool) {
    let f = fixture(pool).await;
    for n in 0..59 {
        member(&f.pool, f.workspace, &format!("p{n}"), "member").await;
    }
    let ws = "NULLIF(current_setting('app.workspace_id', true), '')::uuid";
    f.exec(&format!(
        "INSERT INTO channels (workspace_id, id, kind, name, creator_id, message_counter) \
         SELECT {ws}, gen_random_uuid(), 'public', 'channel-' || n, \
             (SELECT user_id FROM memberships ORDER BY user_id LIMIT 1), 200 \
         FROM generate_series(1, 40) n"
    ))
    .await;
    f.exec(
        "INSERT INTO channel_members (workspace_id, channel_id, user_id) \
         SELECT c.workspace_id, c.id, m.user_id FROM channels c, memberships m",
    )
    .await;
    f.exec(
        "INSERT INTO messages (id, workspace_id, channel_id, author_id, number, body) \
         SELECT gen_random_uuid(), c.workspace_id, c.id, \
             (SELECT user_id FROM memberships ORDER BY user_id LIMIT 1), n, repeat('word ', 24) \
         FROM channels c, generate_series(1, 200) n",
    )
    .await;
    let began = Instant::now();
    let (_, rows, _) = f.connect(f.ada).await;
    let took = began.elapsed();
    let size = |pick: fn(&Row) -> bool| -> usize {
        let picked = rows.iter().filter(|row| pick(row));
        picked.map(|row| encode_row(row).unwrap().len()).sum()
    };
    let messages = size(|row| matches!(row, Row::Message(_)));
    let people = size(|row| matches!(row, Row::ChannelMember(_)));
    let all = size(|row| channel_of(row).is_some());
    println!(
        "snapshot in {took:?}: chat {all} bytes, of it {} messages {messages} bytes, people \
         {people} bytes",
        messages_in(&rows).len()
    );
    let expected = 40 * usize::try_from(RECENT_MESSAGES).unwrap();
    assert_eq!(messages_in(&rows).len(), expected);
    assert!(all < 1024 * 1024, "{all}");
    assert!(took < WAIT, "{took:?}");
}

fn passed_on(text: &str, share: MessageId, channel: ChannelId) -> (MessageId, Op) {
    let id = new_message();
    let with = With {
        share: Some(share),
        ..With::default()
    };
    (id, post(id, channel, text, with))
}

#[sqlx::test(migrations = "../../migrations")]
async fn what_was_passed_on_stays_as_it_was_and_tells_no_source(pool: PgPool) {
    let mut f = fixture(pool).await;
    let (dev, mut devs) = f.person("dev", "member").await;
    let (bob, mut bobs) = f.person("bob", "member").await;
    let general = new_channel();
    f.owner
        .ack(create(general, ChannelKind::Public, "general", &[bob]))
        .await;
    f.owner.ack(Op::OpenDirect { user: dev }).await;
    let direct = direct_channel(f.ada, dev);
    let (_, _, before) = f.connect(bob).await;
    let source = say(&mut devs, direct, "agreed on Friday").await;
    let (copy, op) = passed_on("see below", source, general);
    f.owner.ack(op).await;
    let live = shown(&mut bobs, copy).await;
    let (again, op) = passed_on("", copy, general);
    bobs.ack(op).await;

    // Everywhere bob gets it: the words and who said them, not where.
    let away = rows_of(f.return_from(bob, before).await.changes);
    let (mut fresh, snapshot, _) = f.connect(bob).await;
    let exactly = || MessageScope::Exactly { ids: vec![copy] };
    let (loaded, _) = load(&mut fresh, exactly(), None).await;
    let find = |rows: &[Row]| {
        let found = messages_in(rows).into_iter().find(|m| m.id == copy);
        found.unwrap().clone()
    };
    let gets = [live, find(&away), find(&snapshot), loaded[0].clone()];
    for (how, row) in ["live", "away", "snapshot", "loaded"].into_iter().zip(gets) {
        let quote = row.shared.unwrap();
        assert_eq!(
            (quote.text.as_str(), quote.author),
            ("agreed on Friday", dev)
        );
        assert!(quote.channel.as_uuid().is_nil(), "{how}: {quote:?}");
    }
    let (mut adas, _, _) = f.connect(f.ada).await;
    let (hers, _) = load(&mut adas, exactly(), None).await;
    assert_eq!(
        hers[0].shared.as_ref().unwrap().channel,
        direct,
        "she reads it"
    );

    // What dev changes later among the two of them reaches nobody else.
    let edit = Op::EditMessage {
        id: source,
        text: "no, she is being let go".into(),
        mentions: Vec::new(),
    };
    devs.ack(edit).await;
    let last = say(&mut f.owner, general, "last").await;
    let since = bobs
        .changes_until(|c| matches!(&c.row, Row::Message(m) if m.id == last))
        .await;
    let since = rows_of(since);
    assert_eq!(
        messages_in(&since).iter().filter(|m| m.id == copy).count(),
        0
    );
    let ids = vec![copy, again];
    let (rows, _) = load(&mut fresh, MessageScope::Exactly { ids }, None).await;
    let quotes = |row: &MessageRow| row.shared.as_ref().map(|quote| quote.text.clone());
    assert_eq!(quotes(&rows[0]).as_deref(), Some("agreed on Friday"));
    // Passing on a copy passes on its own words, not what it quoted.
    assert_eq!(quotes(&rows[1]).as_deref(), Some("see below"));

    // Deleting it takes the quote with it, for good after 30 days.
    let deleted = true;
    devs.ack(Op::DeleteMessage {
        id: source,
        deleted,
    })
    .await;
    let (rows, _) = load(&mut fresh, exactly(), None).await;
    assert_eq!(quotes(&rows[0]), None);
    f.exec(
        "UPDATE messages SET deleted_at = now() - interval '31 days' WHERE deleted_at IS NOT NULL",
    )
    .await;
    f.run_nightly().await;
    let kept = "SELECT count(*) FROM messages WHERE position('agreed' IN messages::text) > 0";
    assert_eq!(f.count(kept).await, 0);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_removal_holds_before_the_socket_hears_of_it(pool: PgPool) {
    let mut f = fixture(pool).await;
    let (dev, mut devs) = f.person("dev", "member").await;
    let private = new_channel();
    f.owner
        .ack(create(private, ChannelKind::Private, "plans", &[dev]))
        .await;
    let id = say(&mut f.owner, private, "for us").await;
    shown(&mut devs, id).await;
    let visibility = domain::Visibility::Private;
    let (hidden, issue) = common::new_ids();
    let owner = &mut f.owner;
    owner
        .ack(common::project_op(hidden, "SEC", visibility))
        .await;
    let todo = domain::StatusCategory::Todo;
    let made = owner
        .changes_until(|c| matches!(&c.row, Row::State(s) if s.category == todo))
        .await;
    let state = common::state_in(&made, todo).id;
    owner
        .ack(common::issue_op(issue, hidden, state, "Quiet"))
        .await;
    owner
        .ack(Op::SetProjectRole {
            project: hidden,
            user: dev,
            role: Some(domain::ProjectRole::Member),
        })
        .await;
    owner
        .ack(Op::CreateComment {
            id: domain::CommentId::from_uuid(Uuid::now_v7()),
            issue,
            parent: None,
            body_md: "between us".into(),
        })
        .await;
    let (mut devs, _, _) = f.connect(dev).await;
    let ask = ClientMessage::LoadHistory {
        issue,
        before: None,
    };
    let mut comments = Vec::new();
    for removed in [false, true] {
        if removed {
            // As a removal whose news is still on its way to this socket.
            for table in ["channel_members", "project_members"] {
                let sql = format!("DELETE FROM {table} WHERE user_id = '{dev}'");
                f.exec(&sql).await;
            }
        }
        for scope in [
            MessageScope::Channel { channel: private },
            MessageScope::Exactly { ids: vec![id] },
        ] {
            let (rows, _) = load(&mut devs, scope, None).await;
            assert_eq!(rows.is_empty(), removed);
        }
        devs.send(Uuid::now_v7(), ask.clone()).await;
        loop {
            if let ServerMessage::History { comments: got, .. } = devs.recv().await {
                comments.push(got.len());
                break;
            }
        }
    }
    assert_eq!(comments, [1, 0]);
}

#[sqlx::test(migrations = "../../migrations")]
async fn what_is_already_so_writes_nothing(pool: PgPool) {
    let mut f = fixture(pool).await;
    let (dev, mut devs) = f.person("dev", "member").await;
    let general = new_channel();
    f.owner
        .ack(create(general, ChannelKind::Public, "general", &[dev]))
        .await;
    let id = say(&mut f.owner, general, "hello").await;
    let opened = f.owner.ack(Op::OpenDirect { user: dev }).await;
    let (mut other, _, up_to) = f.connect(dev).await;
    let log = "SELECT count(*) FROM change_log";
    let before = f.count(log).await;
    // Restoring what is not deleted, by someone who could not delete it.
    let restore = Op::DeleteMessage { id, deleted: false };
    assert!(devs.ack(restore).await <= up_to);
    // Both of them opening what they have; acknowledged by the change that made it.
    let again = f.owner.ack(Op::OpenDirect { user: dev }).await;
    assert!(again <= opened);
    let again = devs.ack(Op::OpenDirect { user: f.ada }).await;
    assert!(again <= opened);
    // Adding who is there.
    let join = Op::SetChannelMember {
        channel: general,
        user: dev,
        on: true,
    };
    assert!(f.owner.ack(join).await <= up_to);
    assert_eq!(f.count(log).await, before);
    assert!(other.quiet(Duration::from_millis(300)).await);
}

#[sqlx::test(migrations = "../../migrations")]
async fn many_long_copies_change_without_breaking_the_connection(pool: PgPool) {
    let mut f = fixture(pool).await;
    let (_, mut bobs) = f.person("bob", "member").await;
    let general = new_channel();
    f.owner
        .ack(create(general, ChannelKind::Public, "general", &[]))
        .await;
    let source = say(&mut f.owner, general, "short").await;
    let long = "ञ".repeat(10_000);
    let mut last = source;
    for _ in 0..45 {
        let (id, op) = passed_on(&long, source, general);
        f.owner.ack(op).await;
        last = id;
    }
    shown(&mut bobs, last).await;
    // More than 1 MiB of copies change in one write.
    let deleted = true;
    f.owner
        .ack(Op::DeleteMessage {
            id: source,
            deleted,
        })
        .await;
    let mut changed = 0;
    while changed < 46 {
        match bobs.recv().await {
            ServerMessage::Delta { changes, .. } => changed += changes.len(),
            other => panic!("{other:?}"),
        }
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_private_channels_changes_cost_outsiders_nothing(pool: PgPool) {
    let mut f = fixture(pool).await;
    let (dev, mut devs) = f.person("dev", "member").await;
    let private = new_channel();
    f.owner
        .ack(create(private, ChannelKind::Private, "plans", &[]))
        .await;
    assert!(devs.quiet(Duration::from_millis(200)).await);
    // Nobody told dev's socket about this one: it would notice if it looked.
    let sql = format!(
        "INSERT INTO channel_members (workspace_id, channel_id, user_id) \
         SELECT workspace_id, id, '{dev}' FROM channels WHERE id = '{private}'"
    );
    f.exec(&sql).await;
    let topic = Some("Q3".into());
    f.owner
        .ack(Op::UpdateChannel {
            id: private,
            name: None,
            topic,
            archived: None,
        })
        .await;
    assert!(devs.quiet(Duration::from_millis(400)).await);
}

#[sqlx::test(migrations = "../../migrations")]
async fn files_that_wait_for_a_message_are_limited(pool: PgPool) {
    let mut f = fixture(pool).await;
    let (dev, _) = f.person("dev", "member").await;
    let general = new_channel();
    f.owner
        .ack(create(general, ChannelKind::Public, "general", &[dev]))
        .await;
    let adas = session(&f.pool, f.ada).await;
    let waits = |count: i64, size: i64| {
        format!(
            "INSERT INTO attachments (id, workspace_id, channel_id, filename, size, mime, \
                 uploader_id) \
             SELECT gen_random_uuid(), workspace_id, id, 'a.bin', {size}, 'x/y', '{}' \
             FROM channels, generate_series(1, {count})",
            f.ada
        )
    };
    let (few_large, many_small) = (waits(20, 50 * 1024 * 1024), waits(100, 0));
    for sql in [few_large, many_small] {
        f.exec(&sql).await;
        let bytes = vec![b'x'; 30 * 1024 * 1024];
        let (status, _) = f.upload(&adas, general, "more.bin", bytes).await;
        assert_eq!(status, 400, "over the limit");
        // Only their own count, and only while they wait.
        let devs = session(&f.pool, dev).await;
        let (status, _) = f.upload(&devs, general, "b.txt", b"b".to_vec()).await;
        assert_eq!(status, 201);
        let id = say(&mut f.owner, general, "sent").await;
        f.exec(&format!(
            "UPDATE attachments SET message_id = '{id}' WHERE uploader_id = '{}'",
            f.ada
        ))
        .await;
        let (status, _) = f.upload(&adas, general, "a.txt", b"a".to_vec()).await;
        assert_eq!(status, 201);
    }
}

/// Marked messages and those with files, each once; and found by index, not by reading them all.
#[sqlx::test(migrations = "../../migrations")]
async fn details_list_each_message_once_and_quickly(pool: PgPool) {
    let mut f = fixture(pool).await;
    let general = new_channel();
    f.owner
        .ack(create(general, ChannelKind::Public, "general", &[]))
        .await;
    let token = session(&f.pool, f.ada).await;
    let (_, one) = f.upload(&token, general, "1.txt", b"1".to_vec()).await;
    let (_, two) = f.upload(&token, general, "2.txt", b"2".to_vec()).await;
    let both = new_message();
    let files = With {
        files: vec![one, two],
        ..With::default()
    };
    f.owner.ack(post(both, general, "files", files)).await;
    f.owner.ack(Op::PinMessage { id: both, on: true }).await;
    say(&mut f.owner, general, "neither").await;
    let decided = say(&mut f.owner, general, "we ship").await;
    f.owner
        .ack(Op::DecideMessage {
            id: decided,
            on: true,
        })
        .await;
    f.exec(&format!(
        "INSERT INTO messages (id, workspace_id, channel_id, author_id, number, body) \
         SELECT gen_random_uuid(), workspace_id, id, creator_id, n, 'x' \
         FROM channels, generate_series(100, 100000) n WHERE id = '{general}'"
    ))
    .await;
    sqlx::query("ANALYZE messages").execute(&f.pool).await.ok();
    let began = Instant::now();
    let scope = MessageScope::Details { channel: general };
    let (rows, _) = load(&mut f.owner, scope, None).await;
    println!("details among 100 000 messages in {:?}", began.elapsed());
    let ids: Vec<MessageId> = rows.iter().map(|row| row.id).collect();
    assert_eq!(ids, [both, decided]);

    // The decision log goes across channels, the last decided last, without what was deleted.
    let other = new_channel();
    f.owner
        .ack(create(other, ChannelKind::Public, "other", &[]))
        .await;
    let elsewhere = say(&mut f.owner, other, "in blue").await;
    let gone = say(&mut f.owner, other, "in red").await;
    for id in [gone, elsewhere] {
        f.owner.ack(Op::DecideMessage { id, on: true }).await;
    }
    f.owner
        .ack(Op::DeleteMessage {
            id: gone,
            deleted: true,
        })
        .await;
    let began = Instant::now();
    let (rows, older) = load(&mut f.owner, MessageScope::Decisions, None).await;
    println!("decisions among 100 000 messages in {:?}", began.elapsed());
    let ids: Vec<MessageId> = rows.iter().map(|row| row.id).collect();
    assert_eq!((ids, older), (vec![decided, elsewhere], None));
}

/// Every notice `user` has, by message.
async fn notices_of(f: &Fixture, user: UserId) -> Vec<(ChatNoticeKind, MessageId)> {
    let rows = f.connect(user).await.1;
    let mut found: Vec<_> = notices_in(&rows)
        .into_iter()
        .map(|notice| (notice.kind, notice.message))
        .collect();
    found.sort_unstable_by_key(|&(_, message)| message);
    found
}

async fn one(client: &mut Client, id: MessageId) -> MessageRow {
    let scope = MessageScope::Exactly { ids: vec![id] };
    load(client, scope, None).await.0.remove(0)
}

fn now_ms() -> i64 {
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    i64::try_from(since.unwrap().as_millis()).unwrap()
}

/// Someone who runs another workspace, connected to that one.
async fn stranger(f: &Fixture) -> Client {
    let (workspace, eve) = bootstrap(&f.pool, "eve@example.com", "other", "Other")
        .await
        .unwrap();
    let token = session(&f.pool, eve).await;
    let mut client = Client::connect(&f.server, workspace, &token).await;
    client.hello(0).await;
    client
}

#[sqlx::test(migrations = "../../migrations")]
async fn another_workspace_reaches_nothing_here(pool: PgPool) {
    let mut f = fixture(pool).await;
    let general = new_channel();
    f.owner
        .ack(create(general, ChannelKind::Public, "general", &[]))
        .await;
    let id = say(&mut f.owner, general, "ours").await;
    let token = session(&f.pool, f.ada).await;
    let (_, file) = f.upload(&token, general, "a.txt", b"a".to_vec()).await;
    let with = With {
        files: vec![file],
        ..With::default()
    };
    let carries = new_message();
    f.owner.ack(post(carries, general, "", with)).await;
    let mut eve = stranger(&f).await;
    for op in every_write(general, id, f.ada) {
        let name = format!("{op:?}");
        assert_eq!(eve.reject(op).await, RejectCode::NotFound, "{name}");
    }
    let theirs = new_channel();
    eve.ack(create(theirs, ChannelKind::Public, "general", &[]))
        .await;
    for with in [
        replies(id),
        With {
            share: Some(carries),
            ..With::default()
        },
    ] {
        let op = post(new_message(), theirs, "x", with);
        assert_eq!(eve.reject(op).await, RejectCode::NotFound);
    }
    let scope = MessageScope::Exactly {
        ids: vec![id, carries],
    };
    assert_eq!(load(&mut eve, scope, None).await.0, []);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_reply_stays_in_the_place_of_what_it_answers(pool: PgPool) {
    let mut f = fixture(pool).await;
    let (dev, mut devs) = f.person("dev", "member").await;
    let (general, other) = (new_channel(), new_channel());
    for (channel, name) in [(general, "general"), (other, "other")] {
        f.owner
            .ack(create(channel, ChannelKind::Public, name, &[dev]))
            .await;
    }
    let root = say(&mut f.owner, general, "who is in?").await;
    let aside = say(&mut f.owner, general, "aside").await;
    let elsewhere = say(&mut f.owner, other, "elsewhere").await;
    let in_thread = |thread, reply_to| With {
        thread: Some(thread),
        reply_to,
        ..With::default()
    };
    let answer = new_message();
    let with = in_thread(root, Some(root));
    devs.ack(post(answer, general, "me", with)).await;
    let id = new_message();
    devs.ack(post(id, general, "me too", replies(root))).await;
    let row = shown(&mut f.owner, id).await;
    assert_eq!((row.reply_to, row.thread), (Some(root), None));
    assert_eq!(one(&mut devs, root).await.replies, 1, "not a thread answer");
    let nested = new_message();
    let with = in_thread(root, Some(answer));
    f.owner.ack(post(nested, general, "great", with)).await;
    assert_eq!(one(&mut devs, nested).await.reply_to, Some(answer));

    for (what, with, code) in [
        ("another channel", replies(elsewhere), RejectCode::NotFound),
        ("nothing", replies(new_message()), RejectCode::NotFound),
        ("out of a thread", replies(answer), RejectCode::Invalid),
        (
            "into one",
            in_thread(root, Some(aside)),
            RejectCode::Invalid,
        ),
        (
            "across",
            in_thread(aside, Some(answer)),
            RejectCode::Invalid,
        ),
    ] {
        let op = post(new_message(), general, "x", with);
        assert_eq!(devs.reject(op).await, code, "{what}");
    }

    // Once it is deleted nobody replies to it, and those who did still say to what.
    f.owner
        .ack(Op::DeleteMessage {
            id: root,
            deleted: true,
        })
        .await;
    let late = post(new_message(), general, "late", replies(root));
    assert_eq!(devs.reject(late).await, RejectCode::NotFound);
    assert_eq!(one(&mut devs, id).await.reply_to, Some(root));
    // After it is gone for good the reply is an ordinary message.
    f.owner
        .ack(Op::DeleteMessage {
            id: aside,
            deleted: true,
        })
        .await;
    f.exec(&format!(
        "UPDATE messages SET reply_to = '{aside}' WHERE id = '{id}'; "
    ))
    .await;
    f.exec(
        "UPDATE messages SET deleted_at = now() - interval '31 days' WHERE deleted_at IS NOT NULL",
    )
    .await;
    f.run_nightly().await;
    let row = one(&mut devs, id).await;
    assert_eq!((row.reply_to, row.text.as_str()), (None, "me too"));
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_reply_tells_its_author_once_unless_it_is_quiet(pool: PgPool) {
    let mut f = fixture(pool).await;
    let (dev, mut devs) = f.person("dev", "member").await;
    let (bob, mut bobs) = f.person("bob", "member").await;
    let general = new_channel();
    f.owner
        .ack(create(general, ChannelKind::Public, "general", &[dev, bob]))
        .await;
    let devs_word = say(&mut devs, general, "ready").await;
    let with = |thread, quiet, mentions: &[UserId]| With {
        thread,
        quiet,
        mentions: mentions.to_vec(),
        ..replies(devs_word)
    };
    let mut told = Vec::new();
    let loud = new_message();
    bobs.ack(post(loud, general, "good", with(None, false, &[])))
        .await;
    told.push((ChatNoticeKind::Reply, loud));
    bobs.ack(post(new_message(), general, "ok", with(None, true, &[])))
        .await;
    // Quiet is about the reply; a mention is still one.
    let named = new_message();
    bobs.ack(post(named, general, "@dev", with(None, true, &[dev])))
        .await;
    told.push((ChatNoticeKind::Mention, named));
    // Named, answered in a thread and replied to at once.
    let all = new_message();
    let everything = with(Some(devs_word), false, &[dev]);
    bobs.ack(post(all, general, "@dev", everything)).await;
    told.push((ChatNoticeKind::Mention, all));
    // In a thread of theirs, quietly.
    let hushed = with(Some(devs_word), true, &[]);
    bobs.ack(post(new_message(), general, "psst", hushed)).await;
    // To oneself.
    devs.ack(post(new_message(), general, "me", with(None, false, &[])))
        .await;
    assert_eq!(notices_of(&f, dev).await, told);
    assert_eq!(notices_of(&f, bob).await, []);

    // Who began the thread hears of an answer to someone else in it, and so does that one.
    let answer = new_message();
    let threaded = |reply_to, quiet| With {
        thread: Some(devs_word),
        reply_to,
        quiet,
        ..With::default()
    };
    bobs.ack(post(answer, general, "one", threaded(None, false)))
        .await;
    told.push((ChatNoticeKind::Reply, answer));
    for quiet in [false, true] {
        let id = new_message();
        let with = threaded(Some(answer), quiet);
        f.owner.ack(post(id, general, "two", with)).await;
        told.push((ChatNoticeKind::Reply, id));
        if !quiet {
            assert_eq!(notices_of(&f, bob).await, [(ChatNoticeKind::Reply, id)]);
        }
    }
    assert_eq!(notices_of(&f, dev).await, told);
    assert_eq!(notices_of(&f, bob).await.len(), 1);
}

#[sqlx::test(migrations = "../../migrations")]
async fn telling_everyone_reaches_who_listens_once(pool: PgPool) {
    let mut f = fixture(pool).await;
    let mut people = Vec::new();
    for name in ["all", "mentions", "nothing", "muted", "named", "outside"] {
        people.push(f.person(name, "member").await);
    }
    let (gus, _guest) = f.person("gus", "guest").await;
    let mut inside: Vec<UserId> = people[..5].iter().map(|(user, _)| *user).collect();
    inside.push(gus);
    let client = new_channel();
    f.owner
        .ack(create(client, ChannelKind::Client, "himal", &inside))
        .await;
    for (at, notify) in [(1, Notify::Mentions), (2, Notify::Nothing)] {
        let op = Op::SetChannelNotify {
            channel: client,
            notify,
        };
        people[at].1.ack(op).await;
    }
    let mute = Op::MuteChannel {
        channel: client,
        until_ms: Some(now_ms() + 3_600_000),
    };
    people[3].1.ack(mute).await;
    let id = new_message();
    let with = With {
        mentions: vec![people[4].0],
        ..shouts(Shout::Everyone)
    };
    f.owner.ack(post(id, client, "lunch", with)).await;
    assert_eq!(
        shown(&mut people[0].1, id).await.shout,
        Some(Shout::Everyone)
    );
    let shout = vec![(ChatNoticeKind::Shout, id)];
    let expected = [
        shout.clone(),
        shout.clone(),
        vec![],
        vec![],
        vec![(ChatNoticeKind::Mention, id)],
        vec![],
    ];
    for ((user, _), expected) in people.iter().zip(expected) {
        assert_eq!(notices_of(&f, *user).await, expected);
    }
    assert_eq!(notices_of(&f, gus).await, shout, "a guest who reads it");
    assert_eq!(notices_of(&f, f.ada).await, [], "not who wrote it");
    // Someone who only may read a public channel is not told.
    let public = new_channel();
    f.owner
        .ack(create(
            public,
            ChannelKind::Public,
            "general",
            &[people[0].0],
        ))
        .await;
    let op = post(new_message(), public, "news", shouts(Shout::Everyone));
    f.owner.ack(op).await;
    assert_eq!(notices_of(&f, people[5].0).await, []);
}

#[sqlx::test(migrations = "../../migrations")]
async fn here_is_who_is_present(pool: PgPool) {
    let mut f = fixture(pool).await;
    let (active, _devs) = f.person("active", "member").await;
    let (away, mut aways) = f.person("away", "member").await;
    let offline = member(&f.pool, f.workspace, "offline", "member").await;
    let general = new_channel();
    let (busy, mut busys) = f.person("busy", "member").await;
    let (hidden, mut hiddens) = f.person("hidden", "member").await;
    let people = [active, away, offline, busy, hidden];
    let came = ServerMessage::Online {
        user: hidden,
        online: Online::Active,
    };
    while next_live(&mut f.owner).await != came {}
    for (client, choice) in [
        (&mut busys, Choice::DoNotDisturb),
        (&mut hiddens, Choice::AppearOffline),
    ] {
        let status = ChosenStatus {
            choice,
            until_ms: Some(server_now_ms() + 3_600_000),
            ..ChosenStatus::default()
        };
        let set = ClientMessage::SetStatus { status, age_ms: 0 };
        client.send(Uuid::now_v7(), set).await;
    }
    f.owner
        .ack(create(general, ChannelKind::Public, "general", &people))
        .await;
    aways
        .send(Uuid::now_v7(), ClientMessage::Here(protocol::Here::LOCKED))
        .await;
    let gone = ServerMessage::Online {
        user: away,
        online: Online::Away,
    };
    let hides = ServerMessage::Online {
        user: hidden,
        online: Online::Offline,
    };
    let mut told = Vec::new();
    while !(told.contains(&gone) && told.contains(&hides)) {
        told.push(next_live(&mut f.owner).await);
    }
    let id = new_message();
    f.owner
        .ack(post(id, general, "quick one", shouts(Shout::Here)))
        .await;
    assert_eq!(one(&mut f.owner, id).await.shout, Some(Shout::Here));
    let hears = vec![(ChatNoticeKind::Shout, id)];
    let told = [hears.clone(), vec![], vec![], hears, vec![]];
    for (user, told) in people.into_iter().zip(told) {
        assert_eq!(notices_of(&f, user).await, told);
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn only_who_has_the_right_tells_everyone(pool: PgPool) {
    let mut f = fixture(pool).await;
    let (dev, mut devs) = f.person("dev", "member").await;
    let (cleo, mut cleos) = f.person("cleo", "admin").await;
    let (gus, mut guest) = f.person("gus", "guest").await;
    let client = new_channel();
    let inside = [dev, cleo, gus];
    f.owner
        .ack(create(client, ChannelKind::Client, "himal", &inside))
        .await;
    for shout in [Shout::Everyone, Shout::Here] {
        for (who, person) in [("member", &mut devs), ("guest", &mut guest)] {
            let op = post(new_message(), client, "hey", shouts(shout));
            assert_eq!(person.reject(op).await, RejectCode::Forbidden, "{who}");
        }
        cleos
            .ack(post(new_message(), client, "hey", shouts(shout)))
            .await;
    }
    f.owner.ack(Op::OpenDirect { user: dev }).await;
    let direct = direct_channel(f.ada, dev);
    let op = post(new_message(), direct, "hey", shouts(Shout::Everyone));
    assert_eq!(f.owner.reject(op).await, RejectCode::Forbidden);
    assert_eq!(f.count("SELECT count(*) FROM messages").await, 2);

    // A role that gets the right has it from then on.
    let roles = f.connect(f.ada).await.1;
    let member = roles.iter().find_map(|row| match row {
        Row::Role(role) if role.kind == domain::RoleKind::Member => Some(role.clone()),
        _ => None,
    });
    let member = member.unwrap();
    f.owner
        .ack(Op::SaveRole {
            id: member.id,
            copy_of: None,
            name: member.name,
            description: member.description,
            rights: member
                .rights
                .with(domain::Permission::TellEveryone, domain::Level::All),
            known: Some(domain::Permission::COUNT),
        })
        .await;
    devs.ack(post(new_message(), client, "hey", shouts(Shout::Everyone)))
        .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_pin_is_told_once_where_it_was_said(pool: PgPool) {
    let mut f = fixture(pool).await;
    let (dev, mut devs) = f.person("dev", "member").await;
    let general = new_channel();
    f.owner
        .ack(create(general, ChannelKind::Public, "general", &[dev]))
        .await;
    let id = say(&mut f.owner, general, "the address").await;
    let lines = "SELECT count(*) FROM messages WHERE event = 'pin'";
    for (on, count) in [(false, 0), (true, 1), (true, 1), (false, 1), (true, 1)] {
        devs.ack(Op::PinMessage { id, on }).await;
        assert_eq!(f.count(lines).await, count, "pinned: {on}");
        assert_eq!(one(&mut devs, id).await.pinned.is_some(), on);
    }
    let scope = || MessageScope::Channel { channel: general };
    let (rows, _) = load(&mut f.owner, scope(), None).await;
    let line = rows.iter().find(|row| row.id != id).unwrap();
    assert_eq!(
        (line.event, line.reply_to, line.author, line.text.as_str()),
        (Some(MessageEvent::Pin), Some(id), dev, "Pinned a message")
    );
    assert_eq!((line.number, line.thread), (2, None));
    assert_eq!(notices_of(&f, f.ada).await, [], "a pin is no notice");

    // One in a thread is told there, and is no answer in it.
    let answer = new_message();
    let with = With {
        thread: Some(id),
        ..With::default()
    };
    devs.ack(post(answer, general, "found it", with)).await;
    let before = one(&mut devs, id).await;
    f.owner
        .ack(Op::PinMessage {
            id: answer,
            on: true,
        })
        .await;
    let after = one(&mut devs, id).await;
    assert_eq!(
        (after.replies, after.last_reply_ms, &after.repliers),
        (1, before.last_reply_ms, &before.repliers)
    );
    let (rows, _) = load(&mut devs, scope(), None).await;
    assert_eq!(rows.len(), 2, "not in the channel itself");
    let (rows, _) = load(&mut devs, MessageScope::Thread { root: id }, None).await;
    let told = rows.iter().filter(|row| row.event.is_some());
    assert_eq!(told.filter(|row| row.reply_to == Some(answer)).count(), 1);

    // A channel holds only so many.
    f.exec(&format!(
        "INSERT INTO messages (id, workspace_id, channel_id, author_id, number, body, pinned_at, \
             pinned_by) \
         SELECT gen_random_uuid(), workspace_id, id, creator_id, n, 'x', now(), creator_id \
         FROM channels, generate_series(1000, {}) n WHERE id = '{general}'",
        1000 + PINS_MAX - 3
    ))
    .await;
    let extra = say(&mut devs, general, "one more").await;
    let pin = |on| Op::PinMessage { id: extra, on };
    assert_eq!(devs.reject(pin(true)).await, RejectCode::Conflict);
    assert_eq!(f.count(lines).await, 2, "nothing is told of it");
    // One that is pinned stays so, and room made is room.
    f.owner.ack(Op::PinMessage { id, on: true }).await;
    f.owner.ack(Op::PinMessage { id, on: false }).await;
    devs.ack(pin(true)).await;
    // Every one of them is listed, whatever else there is.
    let scope = MessageScope::Details { channel: general };
    let (rows, _) = load(&mut devs, scope, None).await;
    let pinned = rows.iter().filter(|row| row.pinned.is_some()).count();
    assert_eq!(i64::try_from(pinned).unwrap(), PINS_MAX);
}

#[sqlx::test(migrations = "../../migrations")]
async fn nobody_does_anything_with_a_line_but_take_it_away(pool: PgPool) {
    let mut f = fixture(pool).await;
    let (dev, mut devs) = f.person("dev", "member").await;
    let (_, mut bobs) = f.person("bob", "member").await;
    let general = new_channel();
    f.owner
        .ack(create(general, ChannelKind::Public, "general", &[dev]))
        .await;
    let id = say(&mut f.owner, general, "the address").await;
    devs.ack(Op::PinMessage { id, on: true }).await;
    let scope = MessageScope::Channel { channel: general };
    let (rows, _) = load(&mut devs, scope, None).await;
    let line = rows.iter().find(|row| row.event.is_some()).unwrap().id;
    for op in [
        post(new_message(), general, "x", replies(line)),
        passed_on("", line, general).1,
        Op::EditMessage {
            id: line,
            text: "changed".into(),
            mentions: Vec::new(),
        },
        Op::ReactToMessage {
            id: line,
            emoji: "👍".into(),
            on: true,
        },
        Op::PinMessage { id: line, on: true },
        Op::DecideMessage { id: line, on: true },
        Op::SetMessageCard {
            id: line,
            card: None,
        },
        Op::SaveMessage { id: line, on: true },
        Op::UnreadFrom { id: line },
    ] {
        let name = format!("{op:?}");
        assert_eq!(devs.reject(op).await, RejectCode::Invalid, "{name}");
    }
    let with = With {
        thread: Some(line),
        ..With::default()
    };
    let op = post(new_message(), general, "x", with);
    assert_eq!(devs.reject(op).await, RejectCode::NotFound, "no thread");
    let delete = |deleted| Op::DeleteMessage { id: line, deleted };
    assert_eq!(bobs.reject(delete(true)).await, RejectCode::Forbidden);
    devs.ack(delete(true)).await;
    devs.ack(delete(false)).await;
    f.owner.ack(delete(true)).await;
    assert!(one(&mut devs, line).await.deleted);
}

#[sqlx::test(migrations = "../../migrations")]
async fn any_emoji_answers_a_message_up_to_a_number(pool: PgPool) {
    let mut f = fixture(pool).await;
    let (dev, mut devs) = f.person("dev", "member").await;
    let general = new_channel();
    f.owner
        .ack(create(general, ChannelKind::Public, "general", &[dev]))
        .await;
    let id = say(&mut f.owner, general, "news").await;
    let react = |emoji: &str, on| Op::ReactToMessage {
        id,
        emoji: emoji.into(),
        on,
    };
    for emoji in ["", "no", ":rocket:", "🚀🚀"] {
        let refused = devs.reject(react(emoji, true)).await;
        assert_eq!(refused, RejectCode::Invalid, "{emoji}");
    }
    // The longest ones there are, joined and with tones.
    let mut emoji = vec![
        "👩🏻\u{200D}❤\u{FE0F}\u{200D}💋\u{200D}👩🏿",
        "🏴\u{E0067}\u{E0062}\u{E0073}\u{E0063}\u{E0074}\u{E007F}",
    ];
    let more = "🦄 🚀 🍕 🌍 🎉 🔥 🥳 🐙 🌵 🍉 🎸 🚲 ⛵ 🏔️ 🧭 🔭 🧵 🎯";
    emoji.extend(more.split(' '));
    assert_eq!(emoji.len(), REACTIONS_PER_MESSAGE_MAX);
    for emoji in &emoji {
        devs.ack(react(emoji, true)).await;
    }
    assert_eq!(one(&mut devs, id).await.reactions.len(), emoji.len());
    let refused = f.owner.reject(react("🧀", true)).await;
    assert_eq!(refused, RejectCode::Conflict);
    f.owner.ack(react("🦄", true)).await;
    devs.ack(react("🔥", false)).await;
    f.owner.ack(react("🧀", true)).await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_file_goes_where_its_message_is_passed_on(pool: PgPool) {
    let mut f = fixture(pool).await;
    let (dev, mut devs) = f.person("dev", "member").await;
    let (bob, _bobs) = f.person("bob", "member").await;
    let (cleo, _) = f.person("cleo", "admin").await;
    let (gus, _) = f.person("gus", "guest").await;
    let (plans, team) = (new_channel(), new_channel());
    f.owner
        .ack(create(plans, ChannelKind::Private, "plans", &[dev]))
        .await;
    f.owner
        .ack(create(team, ChannelKind::Private, "team", &[bob]))
        .await;
    let ada = session(&f.pool, f.ada).await;
    let (_, file) = f.upload(&ada, plans, "plan.txt", b"plan".to_vec()).await;
    let source = new_message();
    let with = With {
        files: vec![file],
        ..With::default()
    };
    f.owner.ack(post(source, plans, "the plan", with)).await;
    let mut tokens = Vec::new();
    for user in [bob, cleo, gus] {
        tokens.push(session(&f.pool, user).await);
    }
    let [bobs, cleos, guests] = &tokens[..] else {
        unreachable!()
    };
    assert_eq!(f.link(bobs, file).await, Err(404), "before");
    // Who cannot read the source passes nothing on.
    let (copy, op) = passed_on("see this", source, team);
    assert_eq!(devs.reject(op.clone()).await, RejectCode::NotFound);
    f.owner.ack(op).await;
    let (mut fresh, _, _) = f.connect(bob).await;
    let row = one(&mut fresh, copy).await;
    assert_eq!(row.files, [], "not its own");
    let shared = row.shared.unwrap();
    assert_eq!(shared.files.len(), 1);
    assert_eq!(
        (shared.files[0].id, shared.files[0].name.as_str()),
        (file, "plan.txt")
    );
    let original = one(&mut f.owner, source).await;
    assert_eq!(shared.created_ms, Some(original.created_ms));
    assert_eq!(original.files, shared.files, "both show it");
    let link = f.link(bobs, file).await.unwrap();
    assert_eq!(f.download(&link).await, (200, b"plan".to_vec()));
    assert_eq!(f.link(cleos, file).await, Err(404), "an admin outside");
    assert_eq!(f.link(guests, file).await, Err(404), "a guest");

    // Gone with the copy, back with it, and gone with the original.
    for (id, deleted, opens) in [
        (copy, true, false),
        (copy, false, true),
        (source, true, false),
    ] {
        f.owner.ack(Op::DeleteMessage { id, deleted }).await;
        let status = f.download(&link).await.0;
        assert_eq!(status, if opens { 200 } else { 404 }, "deleted: {deleted}");
        assert_eq!(f.link(bobs, file).await.is_ok(), opens);
    }
    assert_eq!(one(&mut fresh, copy).await.shared, None);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_channel_may_be_for_chosen_writers(pool: PgPool) {
    let f = fixture(pool).await;
    let (dev, mut devs) = f.person("dev", "member").await;
    let (bob, mut bobs) = f.person("bob", "member").await;
    let (cleo, mut cleos) = f.person("cleo", "admin").await;
    let (gus, mut guest) = f.person("gus", "guest").await;
    let (eli, mut elis) = f.person("eli", "member").await;
    let news = new_channel();
    let inside = [bob, cleo, gus, eli];
    devs.ack(create(news, ChannelKind::Client, "news", &inside))
        .await;
    let old = say(&mut bobs, news, "before").await;
    let set = |writers, people: &[UserId]| Op::SetChannelWriters {
        channel: news,
        writers,
        people: people.to_vec(),
    };
    for (who, person) in [("member", &mut bobs), ("guest", &mut guest)] {
        let refused = person.reject(set(Writers::Everyone, &[])).await;
        assert_eq!(refused, RejectCode::Forbidden, "{who}");
    }
    let refused = devs.reject(set(Writers::Chosen, &[f.ada])).await;
    assert_eq!(refused, RejectCode::Invalid, "not in it");
    devs.ack(set(Writers::Chosen, &[eli, gus, eli])).await;
    let rows = f.connect(bob).await.1;
    let channel = rows.iter().find_map(|row| match row {
        Row::Channel(channel) if channel.id == news => Some(channel.writers),
        _ => None,
    });
    assert_eq!(channel, Some(Writers::Chosen));
    let chosen = |rows: &[Row]| {
        let members = rows.iter().filter_map(|row| match row {
            Row::ChannelMember(member) if member.channel == news && member.writes => {
                Some(member.user)
            }
            _ => None,
        });
        members.collect::<HashSet<_>>()
    };
    assert_eq!(chosen(&rows), HashSet::from([eli, gus]));

    say(&mut devs, news, "whoever made it").await;
    say(&mut cleos, news, "whoever runs the workspace").await;
    say(&mut elis, news, "chosen").await;
    say(&mut guest, news, "a chosen guest").await;
    for op in [
        post(new_message(), news, "x", With::default()),
        post(new_message(), news, "x", replies(old)),
        Op::EditMessage {
            id: old,
            text: "changed".into(),
            mentions: Vec::new(),
        },
        Op::ReactToMessage {
            id: old,
            emoji: "👍".into(),
            on: true,
        },
        Op::PinMessage { id: old, on: true },
    ] {
        let name = format!("{op:?}");
        assert_eq!(bobs.reject(op).await, RejectCode::Forbidden, "{name}");
    }
    let token = session(&f.pool, bob).await;
    let (status, _) = f.upload(&token, news, "a.txt", b"a".to_vec()).await;
    assert_eq!(status, 403);
    // Reading, muting and taking back one's own word stay.
    bobs.ack(Op::ReadChannel {
        channel: news,
        up_to: 5,
    })
    .await;
    bobs.ack(Op::DeleteMessage {
        id: old,
        deleted: true,
    })
    .await;

    // A second answer says it all: only who changed is sent again.
    let (_, _, before) = f.connect(cleo).await;
    cleos.ack(set(Writers::Chosen, &[bob, gus])).await;
    let sent = rows_of(f.return_from(cleo, before).await.changes);
    let changed = sent.iter().filter_map(|row| match row {
        Row::ChannelMember(member) => Some((member.user, member.writes)),
        _ => None,
    });
    let changed: HashSet<_> = changed.collect();
    assert_eq!(changed, HashSet::from([(eli, false), (bob, true)]));
    say(&mut bobs, news, "my turn").await;
    let refused = post(new_message(), news, "x", With::default());
    assert_eq!(elis.reject(refused).await, RejectCode::Forbidden);
    // Whoever leaves is no longer chosen when they come back.
    for on in [false, true] {
        let op = Op::SetChannelMember {
            channel: news,
            user: bob,
            on,
        };
        devs.ack(op).await;
    }
    let refused = post(new_message(), news, "x", With::default());
    assert_eq!(bobs.reject(refused.clone()).await, RejectCode::Forbidden);
    devs.ack(set(Writers::Everyone, &[])).await;
    bobs.ack(refused).await;

    devs.ack(Op::OpenDirect { user: bob }).await;
    let direct = Op::SetChannelWriters {
        channel: direct_channel(dev, bob),
        writers: Writers::Chosen,
        people: vec![dev],
    };
    assert_eq!(devs.reject(direct).await, RejectCode::Forbidden);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_muted_channel_is_quiet_until_the_time_is_over(pool: PgPool) {
    let mut f = fixture(pool).await;
    let (dev, mut devs) = f.person("dev", "member").await;
    let (bob, mut bobs) = f.person("bob", "member").await;
    let general = new_channel();
    f.owner
        .ack(create(general, ChannelKind::Public, "general", &[dev]))
        .await;
    let mute = |until_ms| Op::MuteChannel {
        channel: general,
        until_ms,
    };
    let state = |rows: &[Row], user| {
        rows.iter().find_map(|row| match row {
            Row::ChannelNotify(row) if row.user == user => Some((row.notify, row.muted_until_ms)),
            _ => None,
        })
    };
    let now = now_ms();
    let far = devs.reject(mute(Some(now + MUTE_MAX_MS + 60_000))).await;
    assert_eq!(far, RejectCode::Invalid);
    assert_eq!(devs.reject(mute(Some(i64::MAX))).await, RejectCode::Invalid);
    let not_in = bobs.reject(mute(None)).await;
    assert_eq!(not_in, RejectCode::NotFound, "reads it, but is not in it");
    let until = now + MUTE_MAX_MS - 60_001;
    devs.ack(mute(Some(until))).await;
    assert_eq!(
        state(&f.connect(dev).await.1, dev),
        Some((Notify::All, Some(until))),
        "to the millisecond"
    );
    assert_eq!(state(&f.connect(f.ada).await.1, dev), None, "their own");
    // How they hear of it otherwise is a second thing.
    let choose = Op::SetChannelNotify {
        channel: general,
        notify: Notify::Mentions,
    };
    devs.ack(choose).await;
    let rows = f.connect(dev).await.1;
    assert_eq!(state(&rows, dev), Some((Notify::Mentions, Some(until))));

    let own = say(&mut devs, general, "mine").await;
    let name = |mentions: &[UserId]| With {
        mentions: mentions.to_vec(),
        ..replies(own)
    };
    f.owner
        .ack(post(new_message(), general, "@dev", name(&[dev])))
        .await;
    assert_eq!(notices_of(&f, dev).await, []);
    f.exec("UPDATE channel_members SET muted_until = now() - interval '1 second' WHERE muted_until IS NOT NULL")
        .await;
    let heard = new_message();
    f.owner
        .ack(post(heard, general, "@dev", name(&[dev])))
        .await;
    let mut told = vec![(ChatNoticeKind::Mention, heard)];
    assert_eq!(notices_of(&f, dev).await, told);
    // Unmuted by hand, or with a time that is over already.
    for over in [None, Some(5), Some(i64::MIN)] {
        devs.ack(mute(Some(now + 3_600_000))).await;
        devs.ack(mute(over)).await;
        assert_eq!(
            state(&f.connect(dev).await.1, dev),
            Some((Notify::Mentions, None))
        );
        let id = new_message();
        f.owner.ack(post(id, general, "@dev", name(&[]))).await;
        told.push((ChatNoticeKind::Reply, id));
        assert_eq!(notices_of(&f, dev).await, told);
    }
    assert_eq!(notices_of(&f, bob).await, []);
}

#[sqlx::test(migrations = "../../migrations")]
async fn marking_unread_is_between_someone_and_their_devices(pool: PgPool) {
    let mut f = fixture(pool).await;
    let (dev, mut devs) = f.person("dev", "member").await;
    let (_, mut bobs) = f.person("bob", "member").await;
    let general = new_channel();
    f.owner
        .ack(create(general, ChannelKind::Public, "general", &[dev]))
        .await;
    f.owner.ack(Op::OpenDirect { user: dev }).await;
    let direct = direct_channel(f.ada, dev);
    let mut said = Vec::new();
    for channel in [general, direct] {
        for text in ["one", "two", "three"] {
            said.push(say(&mut f.owner, channel, text).await);
        }
        devs.ack(Op::ReadChannel { channel, up_to: 3 }).await;
    }
    let answer = new_message();
    let with = With {
        thread: Some(said[0]),
        ..With::default()
    };
    f.owner.ack(post(answer, general, "x", with)).await;
    let reads = |rows: &[Row], channel| {
        let reads = rows.iter().filter_map(|row| match row {
            Row::ChannelRead(read) if read.channel == channel && read.user == dev => {
                Some((read.up_to, read.back))
            }
            _ => None,
        });
        reads.collect::<Vec<_>>()
    };
    let (_, _, before) = f.connect(f.ada).await;
    let (_, _, since) = f.connect(dev).await;
    for id in [said[1], said[4]] {
        devs.ack(Op::UnreadFrom { id }).await;
    }
    let sent = rows_of(f.return_from(dev, since).await.changes);
    let own = f.connect(dev).await.1;
    for channel in [general, direct] {
        assert_eq!(reads(&sent, channel), [(1, true)], "their other device");
        assert_eq!(reads(&own, channel), [(1, false)]);
    }
    let sent = rows_of(f.return_from(f.ada, before).await.changes);
    assert_eq!(reads(&sent, direct), [], "Seen stays");
    assert_eq!(reads(&f.connect(f.ada).await.1, direct), [(3, false)]);
    // Reading goes on from there.
    devs.ack(Op::ReadChannel {
        channel: direct,
        up_to: 2,
    })
    .await;
    assert_eq!(reads(&f.connect(dev).await.1, direct), [(2, false)]);

    let unread = |id| Op::UnreadFrom { id };
    let refused = devs.reject(unread(answer)).await;
    assert_eq!(refused, RejectCode::Invalid, "in a thread");
    let refused = bobs.reject(unread(said[0])).await;
    assert_eq!(refused, RejectCode::NotFound, "not in it");
    f.owner
        .ack(Op::DeleteMessage {
            id: said[2],
            deleted: true,
        })
        .await;
    assert_eq!(devs.reject(unread(said[2])).await, RejectCode::NotFound);
}

/// Words find messages, whole or half typed, only in channels one reads, and never what was
/// deleted or said before an edit.
#[sqlx::test(migrations = "../../migrations")]
async fn messages_are_found_by_their_words(pool: PgPool) {
    let mut f = fixture(pool).await;
    let (bob, mut bobs) = f.person("bob", "member").await;
    let (public, private) = (new_channel(), new_channel());
    let everyone = create(public, ChannelKind::Public, "general", &[]);
    f.owner.ack(everyone).await;
    let hers = create(private, ChannelKind::Private, "plans", &[]);
    f.owner.ack(hers).await;
    let first = say(&mut f.owner, public, "The harbour opens at nine").await;
    let secret = say(&mut f.owner, private, "The harbour is for sale").await;
    let edited = say(&mut f.owner, public, "Nothing about boats").await;
    let gone = say(&mut f.owner, public, "Another harbour").await;
    let bobs_own = say(&mut bobs, public, "Which harbours, please?").await;
    let edit = Op::EditMessage {
        id: edited,
        text: "The harbour closes at ten".into(),
        mentions: Vec::new(),
    };
    f.owner.ack(edit).await;
    let delete = Op::DeleteMessage {
        id: gone,
        deleted: true,
    };
    f.owner.ack(delete).await;

    let (ada, bob_token) = (session(&f.pool, f.ada).await, session(&f.pool, bob).await);
    let url = format!(
        "{}/workspaces/{}/message-search",
        f.server.http, f.workspace
    );
    let found = async |token: &str, asked: MessageSearch| {
        let sent = reqwest::Client::new().post(&url).bearer_auth(token);
        let answer = sent.json(&asked).send().await.unwrap();
        let found: MessagesFound = answer.json().await.unwrap();
        found
            .messages
            .iter()
            .map(|m| m.id)
            .collect::<Vec<MessageId>>()
    };
    let words = |text: &str| MessageSearch {
        text: text.into(),
        ..MessageSearch::default()
    };
    assert_eq!(
        found(&ada, words("harbour")).await,
        [bobs_own, edited, secret, first],
        "the newest first"
    );
    assert_eq!(
        found(&bob_token, words("harb")).await,
        [bobs_own, edited, first]
    );
    assert_eq!(found(&ada, words("boats")).await, [], "before the edit");
    // A forward is found by both texts, and by its own alone once the other is deleted.
    let share = With {
        share: Some(first),
        ..With::default()
    };
    let forward = new_message();
    let op = post(forward, private, "Look at this", share);
    f.owner.ack(op).await;
    assert_eq!(found(&ada, words("nine")).await, [forward, first]);
    let removed = |deleted| Op::DeleteMessage { id: first, deleted };
    f.owner.ack(removed(true)).await;
    assert_eq!(found(&ada, words("nine")).await, []);
    assert_eq!(found(&ada, words("look")).await, [forward]);
    f.owner.ack(removed(false)).await;
    let undo = Op::DeleteMessage {
        id: forward,
        deleted: true,
    };
    f.owner.ack(undo).await;
    assert_eq!(found(&ada, words("")).await, []);
    let only = MessageSearch {
        channel: Some(private),
        ..words("harbour")
    };
    assert_eq!(found(&ada, only.clone()).await, [secret]);
    assert_eq!(found(&bob_token, only).await, [], "not his channel");
    let from = MessageSearch {
        from: Some(bob),
        ..words("")
    };
    assert_eq!(found(&ada, from).await, [bobs_own], "without words");
    let files = MessageSearch {
        files: true,
        ..words("harbour")
    };
    assert_eq!(found(&ada, files).await, []);
    let skipped = MessageSearch {
        skip: 3,
        ..words("harbour")
    };
    assert_eq!(found(&ada, skipped).await, [first]);
}

const HOUR_MS: i64 = 60 * 60 * 1000;

fn ask(id: MessageId, channel: ChannelId, options: &[&str]) -> Op {
    Op::PostPoll {
        id,
        channel,
        thread: None,
        question: "Lunch?".into(),
        options: options.iter().map(|o| (*o).to_owned()).collect(),
        many: false,
        secret: false,
        ends_ms: None,
    }
}

fn later(id: MessageId, channel: ChannelId, text: &str, send_ms: i64) -> Op {
    Op::ScheduleMessage {
        id,
        channel,
        thread: None,
        text: text.into(),
        mentions: Vec::new(),
        send_ms,
    }
}

/// How often each option was chosen, and by whom as `client` is told.
async fn votes(client: &mut Client, id: MessageId) -> (Vec<(u32, Vec<UserId>)>, u32) {
    let (rows, _) = load(client, MessageScope::Exactly { ids: vec![id] }, None).await;
    let poll = rows.into_iter().next().unwrap().poll.unwrap();
    let options = poll.options.into_iter().map(|o| (o.votes, o.users));
    (options.collect(), poll.voters)
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_poll_counts_each_person_once_until_it_ends(pool: PgPool) {
    let mut f = fixture(pool).await;
    let (bob, mut bobs) = f.person("bob", "member").await;
    let channel = new_channel();
    let made = create(channel, ChannelKind::Public, "general", &[]);
    f.owner.ack(made).await;
    let poll = new_message();
    f.owner.ack(ask(poll, channel, &["Pizza", " Soup "])).await;
    let vote = |chosen: &[u8]| Op::Vote {
        id: poll,
        chosen: chosen.to_vec(),
    };
    f.owner.ack(vote(&[0])).await;
    bobs.ack(vote(&[0])).await;
    bobs.ack(vote(&[1])).await;
    let ada = f.ada;
    let counted = (vec![(1, vec![ada]), (1, vec![bob])], 2);
    assert_eq!(votes(&mut f.owner, poll).await, counted);
    assert_eq!(bobs.reject(vote(&[0, 1])).await, RejectCode::Invalid);
    assert_eq!(bobs.reject(vote(&[2])).await, RejectCode::Invalid);
    let changed = Op::EditMessage {
        id: poll,
        text: "Dinner?".into(),
        mentions: Vec::new(),
    };
    assert_eq!(f.owner.reject(changed).await, RejectCode::Invalid);
    bobs.ack(vote(&[])).await;
    assert_eq!(
        votes(&mut bobs, poll).await,
        (vec![(1, vec![ada]), (0, vec![])], 1)
    );

    let close = Op::ClosePoll { id: poll };
    assert_eq!(bobs.reject(close.clone()).await, RejectCode::Forbidden);
    f.owner.ack(close).await;
    assert_eq!(bobs.reject(vote(&[0])).await, RejectCode::Conflict);
    let one = ask(new_message(), channel, &["Pizza"]);
    assert_eq!(f.owner.reject(one).await, RejectCode::Invalid);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_secret_poll_tells_nobody_who_chose_what(pool: PgPool) {
    let mut f = fixture(pool).await;
    let (bob, mut bobs) = f.person("bob", "member").await;
    let channel = new_channel();
    let made = create(channel, ChannelKind::Public, "general", &[]);
    f.owner.ack(made).await;
    let poll = new_message();
    let mut op = ask(poll, channel, &["Yes", "No"]);
    if let Op::PostPoll { secret, .. } = &mut op {
        *secret = true;
    }
    f.owner.ack(op).await;
    let vote = Op::Vote {
        id: poll,
        chosen: vec![1],
    };
    bobs.ack(vote).await;
    // Not even one who is online while it happens is told.
    loop {
        let row = shown(&mut f.owner, poll).await.poll.unwrap();
        assert!(row.options.iter().all(|option| option.users.is_empty()));
        if row.voters == 1 {
            break;
        }
    }
    let none = (vec![(0, vec![]), (1, vec![])], 1);
    assert_eq!(votes(&mut f.owner, poll).await, none);
    let own = (vec![(0, vec![]), (1, vec![bob])], 1);
    assert_eq!(votes(&mut bobs, poll).await, own);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_message_is_sent_when_its_time_comes(pool: PgPool) {
    let mut f = fixture(pool).await;
    let (bob, mut bobs) = f.person("bob", "member").await;
    let (channel, closed) = (new_channel(), new_channel());
    let made = create(channel, ChannelKind::Public, "general", &[]);
    f.owner.ack(made).await;
    let made = create(closed, ChannelKind::Private, "plans", &[bob]);
    f.owner.ack(made).await;
    let (first, lost, taken_back) = (new_message(), new_message(), new_message());
    let at = server_now_ms() + HOUR_MS;
    bobs.ack(later(first, channel, "Good morning", at)).await;
    bobs.ack(later(first, channel, "Good morning, all", at))
        .await;
    bobs.ack(later(lost, closed, "Too late", at)).await;
    bobs.ack(later(taken_back, channel, "Never mind", at)).await;
    bobs.ack(Op::UnscheduleMessage { id: taken_back }).await;
    let past = later(new_message(), channel, "Back then", server_now_ms() - 1);
    assert_eq!(bobs.reject(past).await, RejectCode::Invalid);
    let not_his = Op::UnscheduleMessage { id: first };
    assert_eq!(f.owner.reject(not_his).await, RejectCode::NotFound);
    let waiting = |rows: Vec<Row>| {
        let waiting = rows.into_iter().filter_map(|row| match row {
            Row::ScheduledMessage(row) => Some((row.id, row.text, row.failed)),
            _ => None,
        });
        waiting.collect::<Vec<_>>()
    };
    let (_, rows, _) = f.connect(bob).await;
    assert_eq!(waiting(rows).len(), 2);
    let (_, rows, _) = f.connect(f.ada).await;
    assert_eq!(waiting(rows), [], "only its author knows of it");

    let leave = Op::SetChannelMember {
        channel: closed,
        user: bob,
        on: false,
    };
    f.owner.ack(leave).await;
    f.exec("UPDATE scheduled_messages SET send_at = now()")
        .await;
    f.exec("UPDATE jobs SET run_at = now() WHERE kind = 'later'")
        .await;
    assert_eq!(run_due_jobs(&f.pool).await.unwrap(), 1);
    assert_eq!(
        run_due_jobs(&f.pool).await.unwrap(),
        0,
        "it is not sent twice"
    );
    let (_, rows, _) = f.connect(bob).await;
    assert_eq!(
        waiting(rows),
        [(lost, "Too late".to_owned(), true)],
        "what he wrote comes back to him"
    );
    let left = "SELECT count(*) FROM scheduled_messages WHERE failed";
    assert_eq!(f.count(left).await, 1);
    let (rows, _) = load(&mut f.owner, MessageScope::Channel { channel }, None).await;
    let sent = rows.into_iter().find(|row| row.id == first).unwrap();
    assert_eq!(
        (sent.author, sent.text.as_str()),
        (bob, "Good morning, all")
    );
    let texts = f.count("SELECT count(*) FROM messages WHERE body = 'Too late'");
    assert_eq!(texts.await, 0);
    bobs.ack(Op::UnscheduleMessage { id: lost }).await;
    assert_eq!(f.count("SELECT count(*) FROM scheduled_messages").await, 0);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_message_sent_at_once_waits_no_longer(pool: PgPool) {
    let mut f = fixture(pool).await;
    let channel = new_channel();
    let made = create(channel, ChannelKind::Public, "general", &[]);
    f.owner.ack(made).await;
    let id = new_message();
    let at = server_now_ms() + HOUR_MS;
    f.owner.ack(later(id, channel, "Hello", at)).await;
    f.owner
        .ack(post(id, channel, "Hello", With::default()))
        .await;
    let left = f.count("SELECT count(*) FROM scheduled_messages").await;
    assert_eq!(left, 0);
    let again = later(id, channel, "Hello", at);
    assert_eq!(f.owner.reject(again).await, RejectCode::Conflict);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_reminder_comes_back_as_unread_activity(pool: PgPool) {
    let mut f = fixture(pool).await;
    let (bob, mut bobs) = f.person("bob", "member").await;
    let channel = new_channel();
    let made = create(channel, ChannelKind::Public, "general", &[]);
    f.owner.ack(made).await;
    let id = say(&mut f.owner, channel, "The invoice is due").await;
    let remind = |at_ms| Op::RemindOfMessage { id, at_ms };
    let at = server_now_ms() + HOUR_MS;
    bobs.ack(remind(Some(at))).await;
    f.exec("UPDATE channels SET archived_at = now()").await;
    assert_eq!(
        bobs.reject(remind(Some(at + 1))).await,
        RejectCode::NotFound
    );
    bobs.ack(remind(None)).await;
    f.exec("UPDATE channels SET archived_at = NULL").await;
    bobs.ack(remind(Some(at + 1))).await;
    let (_, rows, _) = f.connect(bob).await;
    let kept = rows.iter().filter_map(|row| match row {
        Row::Reminder(row) => Some(row.at_ms),
        _ => None,
    });
    assert_eq!(kept.collect::<Vec<_>>(), [at + 1]);

    f.exec("UPDATE reminders SET remind_at = now()").await;
    f.exec("UPDATE jobs SET run_at = now() WHERE kind = 'later'")
        .await;
    run_due_jobs(&f.pool).await.unwrap();
    let (_, rows, _) = f.connect(bob).await;
    let notices = notices_in(&rows);
    let told: Vec<_> = notices
        .iter()
        .map(|n| (n.message, n.kind, n.read))
        .collect();
    assert_eq!(told, [(id, ChatNoticeKind::Reminder, false)]);
    assert!(!rows.iter().any(|row| matches!(row, Row::Reminder(_))));
    let (_, rows, _) = f.connect(f.ada).await;
    assert_eq!(notices_in(&rows).len(), 0);
}

#[sqlx::test(migrations = "../../migrations")]
async fn each_person_sorts_their_own_channels(pool: PgPool) {
    let mut f = fixture(pool).await;
    let (bob, mut bobs) = f.person("bob", "member").await;
    let (first, second) = (new_channel(), new_channel());
    for (id, name) in [(first, "general"), (second, "design")] {
        f.owner
            .ack(create(id, ChannelKind::Public, name, &[]))
            .await;
    }
    let group = |name: &str, channels: &[ChannelId]| ChannelGroup {
        id: Uuid::now_v7(),
        name: name.into(),
        channels: channels.to_vec(),
    };
    let sorted = |favourites: &[ChannelId], groups: Vec<ChannelGroup>| Op::SortChannels {
        layout: ChannelLayout {
            favourites: favourites.to_vec(),
            groups,
        },
    };
    bobs.ack(sorted(&[first], vec![group(" Work ", &[second])]))
        .await;
    let twice = sorted(&[first], vec![group("Work", &[first])]);
    assert_eq!(bobs.reject(twice).await, RejectCode::Invalid);
    let nameless = sorted(&[], vec![group("  ", &[])]);
    assert_eq!(bobs.reject(nameless).await, RejectCode::Invalid);
    let layout = |rows: Vec<Row>| {
        rows.into_iter().find_map(|row| match row {
            Row::ChannelLayout(row) => Some(row.layout),
            _ => None,
        })
    };
    let (_, rows, _) = f.connect(bob).await;
    let kept = layout(rows).unwrap();
    assert_eq!(kept.favourites, [first]);
    assert_eq!(kept.groups[0].name, "Work");
    let (_, rows, _) = f.connect(f.ada).await;
    assert_eq!(layout(rows), None);
}

fn voice(id: MessageId, channel: ChannelId, file: AttachmentId) -> Op {
    Op::PostVoice {
        id,
        channel,
        thread: None,
        file,
        voice: VoiceNote {
            ms: 2000,
            bars: voice_bars(&vec![9000; 32_000]),
        },
        reply_to: None,
        quiet: false,
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_voice_message_is_told_from_a_file(pool: PgPool) {
    let mut f = fixture(pool).await;
    let (bob, mut bobs) = f.person("bob", "member").await;
    let channel = new_channel();
    let made = create(channel, ChannelKind::Public, "general", &[]);
    f.owner.ack(made).await;
    let (ada, his) = (session(&f.pool, f.ada).await, session(&f.pool, bob).await);
    let sound = || voice_note_wav(&vec![9000; 32_000]);

    let (status, file) = f.upload(&ada, channel, VOICE_NOTE_NAME, sound()).await;
    assert_eq!(status, 201);
    // Nobody speaks with the file of another, and text is no sound.
    let op = voice(new_message(), channel, file);
    assert_eq!(bobs.reject(op).await, RejectCode::Invalid);
    let (_, text) = f.upload(&his, channel, "a.txt", b"hello".to_vec()).await;
    let op = voice(new_message(), channel, text);
    assert_eq!(bobs.reject(op).await, RejectCode::Invalid);
    for wrong in [
        VoiceNote {
            ms: 2000,
            bars: vec![1],
        },
        VoiceNote {
            ms: 0,
            bars: vec![1; 48],
        },
        VoiceNote {
            ms: u32::MAX,
            bars: vec![1; 48],
        },
    ] {
        let mut op = voice(new_message(), channel, file);
        if let Op::PostVoice { voice, .. } = &mut op {
            *voice = wrong;
        }
        assert_eq!(f.owner.reject(op).await, RejectCode::Invalid);
    }

    let said = new_message();
    f.owner.ack(voice(said, channel, file)).await;
    let seen = shown(&mut bobs, said).await;
    assert_eq!((seen.files.len(), seen.text.as_str()), (1, ""));
    let note = seen.files[0].voice.as_ref().unwrap();
    assert_eq!((note.ms, note.bars.len()), (2000, 48));
    // A file sent as a file stays one, whatever its name.
    let (_, plain) = f.upload(&ada, channel, VOICE_NOTE_NAME, sound()).await;
    let with = With {
        files: vec![plain],
        ..With::default()
    };
    let sent = new_message();
    f.owner.ack(post(sent, channel, "", with)).await;
    assert_eq!(shown(&mut bobs, sent).await.files[0].voice, None);

    // A spoken message replies as a written one does.
    let (_, file) = f.upload(&ada, channel, VOICE_NOTE_NAME, sound()).await;
    let answer = new_message();
    let mut op = voice(answer, channel, file);
    if let Op::PostVoice {
        reply_to, quiet, ..
    } = &mut op
    {
        (*reply_to, *quiet) = (Some(said), true);
    }
    f.owner.ack(op).await;
    assert_eq!(shown(&mut bobs, answer).await.reply_to, Some(said));
}

#[sqlx::test(migrations = "../../migrations")]
async fn one_message_is_passed_on_two_hundred_times_at_most(pool: PgPool) {
    let mut f = fixture(pool).await;
    let general = new_channel();
    f.owner
        .ack(create(general, ChannelKind::Public, "general", &[]))
        .await;
    let source = say(&mut f.owner, general, "short").await;
    for _ in 0..domain::FORWARDS_MAX {
        f.owner.ack(passed_on("", source, general).1).await;
    }
    let one_more = passed_on("", source, general).1;
    assert_eq!(f.owner.reject(one_more).await, RejectCode::Invalid);
}

#[sqlx::test(migrations = "../../migrations")]
async fn who_lets_someone_into_a_private_channel_is_written_down(pool: PgPool) {
    let mut f = fixture(pool).await;
    let (kim, _) = f.person("kim", "member").await;
    let (lee, _) = f.person("lee", "member").await;
    let channel = new_channel();
    f.owner
        .ack(create(channel, ChannelKind::Private, "deals", &[kim]))
        .await;
    f.owner
        .ack(Op::SetChannelMember {
            channel,
            user: lee,
            on: true,
        })
        .await;
    let told = "SELECT count(*) FROM audit_log WHERE what LIKE 'Added % to a private channel'";
    assert_eq!(f.count(told).await, 2);
}
