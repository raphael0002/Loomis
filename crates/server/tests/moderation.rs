//! Time outs, bans, channel managers and the rights behind them over the real server: who may, what
//! it stops, what reaches whom, and how each ends. What happens inside calls is in `voice.rs`.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "integration tests"
)]

mod common;

use std::time::Duration;

use common::{Client, Server, member, open, scoped_exec, session, start};
use domain::{
    ChannelId, ChannelKind, InvitationId, Level, MessageId, Permission, REASON_MAX, RoleId,
    RoleKind, UserId, WorkspaceId, direct_channel,
};
use protocol::{
    Change, ChannelBanRow, ClientMessage, Me, MessageScope, Op, RejectCode, RoleRow, Row,
    ServerMessage, TimeOutRow, WorkspaceBanRow, encode_row,
};
use server::{bootstrap, run_due_jobs};
use sqlx::PgPool;
use uuid::Uuid;

const HOUR_MS: i64 = 3_600_000;

struct Fixture {
    pool: PgPool,
    server: Server,
    workspace: WorkspaceId,
    ada: UserId,
    /// Ada, who owns the workspace.
    owner: Client,
    roles: Vec<RoleRow>,
}

async fn fixture(pool: PgPool) -> Fixture {
    let (workspace, ada) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let server = start(pool.clone()).await;
    let mut owner = Client::connect(&server, workspace, &session(&pool, ada).await).await;
    let rows = owner.hello(0).await.rows;
    let roles = rows.into_iter().filter_map(|row| match row {
        Row::Role(role) => Some(role),
        _ => None,
    });
    Fixture {
        pool,
        server,
        workspace,
        ada,
        owner,
        roles: roles.collect(),
    }
}

impl Fixture {
    fn role(&self, kind: RoleKind) -> RoleId {
        self.roles.iter().find(|role| role.kind == kind).unwrap().id
    }

    async fn person(&mut self, name: &str, kind: RoleKind) -> (UserId, Client) {
        let user = member(&self.pool, self.workspace, name, "member").await;
        let role = self.role(kind);
        self.owner.ack(Op::AssignRole { user, role }).await;
        (user, self.connect(user).await.0)
    }

    async fn connect(&self, user: UserId) -> (Client, Vec<Row>) {
        let token = session(&self.pool, user).await;
        let mut client = Client::connect(&self.server, self.workspace, &token).await;
        let rows = client.hello(0).await.rows;
        (client, rows)
    }

    async fn rows(&self, user: UserId) -> Vec<Row> {
        self.connect(user).await.1
    }

    async fn channel(&mut self, kind: ChannelKind, members: &[UserId]) -> ChannelId {
        let id = ChannelId::from_uuid(Uuid::now_v7());
        self.owner.ack(create(id, kind, members)).await;
        id
    }

    async fn me(&self, user: UserId) -> Me {
        let token = session(&self.pool, user).await;
        let request = reqwest::Client::new()
            .get(format!("{}/auth/me", self.server.http))
            .bearer_auth(token);
        request.send().await.unwrap().json().await.unwrap()
    }

    /// Sends a file for a message in `channel`; the answer's status.
    async fn upload(&self, user: UserId, channel: ChannelId) -> u16 {
        let params = [
            ("workspace", self.workspace.to_string()),
            ("channel", channel.to_string()),
            ("id", Uuid::now_v7().to_string()),
            ("name", "notes.txt".to_owned()),
        ];
        let url = format!("{}/attachments", self.server.http);
        let request = reqwest::Client::new()
            .post(reqwest::Url::parse_with_params(&url, &params).unwrap())
            .bearer_auth(session(&self.pool, user).await)
            .body("notes");
        request.send().await.unwrap().status().as_u16()
    }

    /// Whether `user` can open a connection to the workspace at all.
    async fn lets_in(&self, user: UserId) -> bool {
        let token = session(&self.pool, user).await;
        open(&self.server, self.workspace, Some(&token))
            .await
            .is_ok()
    }

    async fn audit(&self) -> Vec<String> {
        let mut tx = self.pool.begin().await.unwrap();
        sqlx::query("SELECT set_config('app.workspace_id', $1, true)")
            .bind(self.workspace.to_string())
            .execute(&mut *tx)
            .await
            .unwrap();
        sqlx::query_scalar("SELECT what FROM audit_log ORDER BY at, id")
            .fetch_all(&mut *tx)
            .await
            .unwrap()
    }
}

fn create(id: ChannelId, kind: ChannelKind, members: &[UserId]) -> Op {
    Op::CreateChannel {
        id,
        kind,
        name: format!("room-{}", id.as_uuid().simple()),
        topic: String::new(),
        members: members.to_vec(),
        voice: false,
    }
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

async fn say(client: &mut Client, channel: ChannelId, text: &str) -> MessageId {
    let id = MessageId::from_uuid(Uuid::now_v7());
    client.ack(post(id, channel, text)).await;
    id
}

fn now_ms() -> i64 {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    i64::try_from(now.unwrap().as_millis()).unwrap()
}

fn time_out(user: UserId, ms: i64) -> Op {
    Op::TimeOut {
        user,
        until_ms: Some(now_ms() + ms),
        reason: "too loud".into(),
    }
}

fn end_time_out(user: UserId) -> Op {
    Op::TimeOut {
        user,
        until_ms: None,
        reason: String::new(),
    }
}

fn ban(channel: ChannelId, user: UserId, on: bool) -> Op {
    Op::BanFromChannel {
        channel,
        user,
        on,
        reason: if on { "spam".into() } else { String::new() },
    }
}

fn ban_all(user: UserId, on: bool, until_ms: Option<i64>) -> Op {
    Op::BanFromWorkspace {
        user,
        on,
        until_ms,
        reason: if on { "left us".into() } else { String::new() },
    }
}

fn seat(channel: ChannelId, user: UserId, on: bool) -> Op {
    Op::SetChannelMember { channel, user, on }
}

/// Whether the server did it; a refusal must be the one for a missing right.
async fn may(client: &mut Client, op: Op) -> bool {
    let what = format!("{op:?}");
    match client.mutate(op).await {
        ServerMessage::Ack { .. } => true,
        ServerMessage::Reject { code, .. } => {
            assert!(
                matches!(code, RejectCode::Forbidden | RejectCode::NotFound),
                "{code:?} for {what}"
            );
            false
        }
        other => panic!("{other:?}"),
    }
}

/// All that arrives while nothing happens any more.
async fn overheard(client: &mut Client) -> (Vec<Change>, Vec<ServerMessage>) {
    let until = tokio::time::Instant::now() + Duration::from_millis(400);
    let (mut changes, mut others) = (Vec::new(), Vec::new());
    let mut messages: Vec<_> = client.inbox.drain(..).collect();
    while let Ok(Some(message)) = tokio::time::timeout_at(until, client.read()).await {
        messages.push(message);
    }
    for message in messages {
        match message {
            ServerMessage::Delta { changes: more, .. } => changes.extend(more),
            other => others.push(other),
        }
    }
    (changes, others)
}

/// The rows that arrive, one by one or as a whole new picture.
async fn rows_heard(client: &mut Client) -> Vec<Row> {
    let (changes, others) = overheard(client).await;
    let mut rows: Vec<Row> = changes.into_iter().map(|change| change.row).collect();
    for message in others {
        if let ServerMessage::Snapshot { rows: more, .. } = message {
            rows.extend(more);
        }
    }
    rows
}

/// What arrives until `done` holds for it, and what comes right after.
async fn rows_until(client: &mut Client, done: impl Fn(&[Row]) -> bool) -> Vec<Row> {
    let mut rows = Vec::new();
    for _ in 0..25 {
        rows.extend(rows_heard(client).await);
        if done(&rows) {
            break;
        }
    }
    rows
}

/// Whether any of `rows` names `channel`.
fn tells_of(rows: &[Row], channel: ChannelId) -> bool {
    let id = channel.as_uuid().into_bytes();
    let says = |row: &Row| encode_row(row).unwrap().windows(16).any(|part| part == id);
    rows.iter().any(says)
}

fn time_out_in(rows: &[Row], user: UserId) -> Option<&TimeOutRow> {
    rows.iter().find_map(|row| match row {
        Row::TimeOut(out) if out.user == user => Some(out),
        _ => None,
    })
}

fn channel_bans_in(rows: &[Row]) -> Vec<&ChannelBanRow> {
    let bans = rows.iter().filter_map(|row| match row {
        Row::ChannelBan(ban) => Some(ban),
        _ => None,
    });
    bans.collect()
}

fn workspace_bans_in(rows: &[Row]) -> Vec<&WorkspaceBanRow> {
    let bans = rows.iter().filter_map(|row| match row {
        Row::WorkspaceBan(ban) => Some(ban),
        _ => None,
    });
    bans.collect()
}

/// Section 7's table: each role against a member, in each kind of channel, written out.
#[sqlx::test(migrations = "../../migrations")]
async fn each_role_may_in_each_kind_of_channel_what_the_table_says(pool: PgPool) {
    let mut f = fixture(pool).await;
    let (tom, mut toms) = f.person("tom", RoleKind::Member).await;
    let kinds = [
        ChannelKind::Public,
        ChannelKind::Private,
        ChannelKind::Client,
    ];
    let people = [
        (RoleKind::Admin, true),
        (RoleKind::TeamLead, false),
        (RoleKind::Member, false),
        (RoleKind::Guest, false),
    ];
    for (role, moderates) in people {
        let (user, mut client) = f.person(&format!("{role:?}").to_lowercase(), role).await;
        assert_eq!(may(&mut client, time_out(tom, HOUR_MS)).await, moderates);
        assert_eq!(may(&mut client, end_time_out(tom)).await, moderates);
        assert_eq!(
            may(&mut client, ban_all(tom, true, None)).await,
            moderates,
            "{role:?}"
        );
        if moderates {
            client.ack(ban_all(tom, false, None)).await;
            toms = f.connect(tom).await.0;
        }
        for kind in kinds {
            if role == RoleKind::Guest && kind != ChannelKind::Client {
                continue;
            }
            let room = f.channel(kind, &[user, tom]).await;
            let said = say(&mut toms, room, "hello").await;
            let delete = Op::DeleteMessage {
                id: said,
                deleted: true,
            };
            let place = format!("{role:?} in {kind:?}");
            assert_eq!(may(&mut client, delete).await, moderates, "{place}");
            let bans = may(&mut client, ban(room, tom, true)).await;
            assert_eq!(bans, moderates, "{place}");
            if !bans {
                f.owner.ack(ban(room, tom, true)).await;
            }
            let lifts = may(&mut client, ban(room, tom, false)).await;
            assert_eq!(lifts, moderates, "{place}");
            if !lifts {
                f.owner.ack(ban(room, tom, false)).await;
            }
            f.owner.ack(seat(room, tom, true)).await;
            let removes = may(&mut client, seat(room, tom, false)).await;
            assert_eq!(removes, moderates, "{place}");
        }
        // Between two people nobody moderates.
        if role != RoleKind::Guest {
            client.ack(Op::OpenDirect { user: tom }).await;
            let direct = direct_channel(user, tom);
            let said = say(&mut toms, direct, "hello").await;
            let delete = Op::DeleteMessage {
                id: said,
                deleted: true,
            };
            assert!(!may(&mut client, delete).await, "{role:?}");
            let refused = client.mutate(ban(direct, tom, true)).await;
            assert!(matches!(refused, ServerMessage::Reject { .. }), "{role:?}");
        }
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn nobody_acts_on_owners_equals_with_more_or_themselves(pool: PgPool) {
    let mut f = fixture(pool).await;
    let (amy, mut amys) = f.person("amy", RoleKind::Admin).await;
    let (bea, _) = f.person("bea", RoleKind::Admin).await;
    let (tom, mut toms) = f.person("tom", RoleKind::Member).await;
    let room = f.channel(ChannelKind::Public, &[amy, bea, tom]).await;
    for user in [f.ada, amy] {
        for op in [
            time_out(user, HOUR_MS),
            ban(room, user, true),
            ban_all(user, true, None),
        ] {
            assert!(!may(&mut amys, op).await, "{user}");
        }
    }
    let to_self = f.owner.reject(time_out(f.ada, HOUR_MS)).await;
    assert_eq!(to_self, RejectCode::Forbidden);

    // Who may time people out, but manages no members, does not reach an admin.
    let warden = RoleId::from_uuid(Uuid::now_v7());
    let rights = RoleKind::Member
        .rights()
        .with(Permission::ModeratePeople, Level::All);
    f.owner
        .ack(Op::SaveRole {
            id: warden,
            copy_of: Some(f.role(RoleKind::Member)),
            name: "Warden".into(),
            description: String::new(),
            rights,
            known: Some(Permission::COUNT),
        })
        .await;
    f.owner
        .ack(Op::AssignRole {
            user: tom,
            role: warden,
        })
        .await;
    assert!(!may(&mut toms, time_out(amy, HOUR_MS)).await);
    assert!(!may(&mut toms, ban(room, amy, true)).await);
    let (ned, _) = f.person("ned", RoleKind::Member).await;
    assert!(may(&mut toms, time_out(ned, HOUR_MS)).await);
    assert!(may(&mut toms, ban(room, ned, true)).await);
    assert!(!may(&mut toms, ban_all(ned, true, None)).await);

    // Someone timed out moderates nothing meanwhile, and does not end their own.
    f.owner.ack(time_out(tom, HOUR_MS)).await;
    assert!(!may(&mut toms, end_time_out(ned)).await);
    assert!(!may(&mut toms, end_time_out(tom)).await);
    assert!(!may(&mut toms, ban(room, ned, false)).await);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_time_out_stops_writing_everywhere_until_the_clock_ends_it(pool: PgPool) {
    let mut f = fixture(pool).await;
    let (tom, mut toms) = f.person("tom", RoleKind::Member).await;
    let (amy, mut amys) = f.person("amy", RoleKind::Admin).await;
    let (_, mut bobs) = f.person("bob", RoleKind::Member).await;
    let room = f.channel(ChannelKind::Public, &[tom, amy]).await;
    let said = say(&mut toms, room, "before").await;
    toms.ack(Op::OpenDirect { user: amy }).await;
    f.owner.ack(time_out(tom, HOUR_MS)).await;

    let is_out = |c: &Change| matches!(&c.row, Row::TimeOut(o) if o.user == tom);
    for client in [&mut toms, &mut amys] {
        let seen = client.changes_until(is_out).await;
        let Row::TimeOut(out) = &seen.last().unwrap().row else {
            panic!()
        };
        assert_eq!((out.by, out.reason.as_str()), (f.ada, "too loud"));
        assert!(out.until_ms.is_some_and(|until| until > now_ms()));
    }
    let hello = || MessageId::from_uuid(Uuid::now_v7());
    let mut answer = post(hello(), room, "an answer");
    if let Op::PostMessage { thread, .. } = &mut answer {
        *thread = Some(said);
    }
    let edit = Op::EditMessage {
        id: said,
        text: "after".into(),
        mentions: Vec::new(),
    };
    let react = Op::ReactToMessage {
        id: said,
        emoji: "\u{1f44d}".into(),
        on: true,
    };
    let stopped = [
        post(hello(), room, "hello"),
        post(hello(), direct_channel(tom, amy), "hello"),
        answer,
        edit,
        react,
    ];
    for op in stopped.clone() {
        let what = format!("{op:?}");
        assert_eq!(toms.reject(op).await, RejectCode::Forbidden, "{what}");
    }
    assert!(matches!(f.upload(tom, room).await, 403 | 404));
    assert!(matches!(f.upload(amy, room).await, 200 | 201));
    // Reading and work go on.
    let ask = ClientMessage::LoadMessages {
        scope: MessageScope::Channel { channel: room },
        before: None,
    };
    toms.send(Uuid::now_v7(), ask).await;
    loop {
        if let ServerMessage::Messages { rows, .. } = toms.recv().await {
            assert_eq!(rows.len(), 1);
            break;
        }
    }
    toms.ack(Op::ReadChannel {
        channel: room,
        up_to: 1,
    })
    .await;

    // Only the person and moderators know of it, now and after connecting anew.
    let (heard, _) = overheard(&mut bobs).await;
    assert!(!heard.iter().any(is_out), "{heard:?}");
    let (_, bob_rows) = {
        let user = bob_of(&f).await;
        f.connect(user).await
    };
    assert!(time_out_in(&bob_rows, tom).is_none());
    assert!(time_out_in(&f.rows(tom).await, tom).is_some());
    assert!(time_out_in(&f.rows(amy).await, tom).is_some());

    // Its end comes by the server's clock, on the same connection and with nothing sent.
    let over = "UPDATE time_outs SET until = now() WHERE user_id = $1";
    scoped_exec(&f.pool, f.workspace, over, &[tom.as_uuid()]).await;
    for op in stopped {
        toms.ack(op).await;
    }
    assert!(time_out_in(&f.rows(tom).await, tom).is_none());

    // Or by hand, which both are told.
    f.owner.ack(time_out(tom, HOUR_MS)).await;
    amys.ack(end_time_out(tom)).await;
    let lifted =
        |c: &Change| matches!(&c.row, Row::TimeOut(o) if o.user == tom && o.until_ms.is_none());
    toms.changes_until(lifted).await;
    say(&mut toms, room, "again").await;

    let said = f.audit().await;
    assert!(
        said.iter()
            .any(|what| what.starts_with("Timed tom out for") && what.ends_with(": too loud")),
        "{said:?}"
    );
    assert!(said.iter().any(|what| what == "Ended the time out of tom"));
}

async fn bob_of(f: &Fixture) -> UserId {
    let found: Uuid = sqlx::query_scalar("SELECT id FROM users WHERE name = 'bob'")
        .fetch_one(&f.pool)
        .await
        .unwrap();
    UserId::from_uuid(found)
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_time_out_has_an_end_within_reach_and_a_short_reason(pool: PgPool) {
    let mut f = fixture(pool).await;
    let (tom, _) = f.person("tom", RoleKind::Member).await;
    let week = 7 * 24 * HOUR_MS;
    for ms in [-1_000, 0, week + HOUR_MS] {
        assert_eq!(f.owner.reject(time_out(tom, ms)).await, RejectCode::Invalid);
    }
    f.owner.ack(time_out(tom, week)).await;
    let with = |reason: String| Op::TimeOut {
        user: tom,
        until_ms: Some(now_ms() + HOUR_MS),
        reason,
    };
    f.owner.ack(with("x".repeat(REASON_MAX))).await;
    for reason in ["x".repeat(REASON_MAX + 1), "two\nlines".into()] {
        assert_eq!(f.owner.reject(with(reason)).await, RejectCode::Invalid);
    }
    let nobody = UserId::from_uuid(Uuid::now_v7());
    let refused = f.owner.reject(time_out(nobody, HOUR_MS)).await;
    assert_eq!(refused, RejectCode::NotFound);
}

#[sqlx::test(migrations = "../../migrations")]
async fn who_is_banned_from_a_channel_gets_nothing_of_it(pool: PgPool) {
    let mut f = fixture(pool).await;
    let (tom, mut toms) = f.person("tom", RoleKind::Member).await;
    let (_, mut bobs) = f.person("bob", RoleKind::Member).await;
    for kind in [ChannelKind::Public, ChannelKind::Private] {
        let room = f.channel(kind, &[tom]).await;
        let said = say(&mut toms, room, "before").await;
        f.owner.ack(ban(room, tom, true)).await;
        let banned = |rows: &[Row]| channel_bans_in(rows).iter().any(|ban| ban.channel == room);
        let told = rows_until(&mut toms, banned).await;
        let bans = channel_bans_in(&told);
        let row = bans.iter().find(|ban| ban.channel == room).unwrap();
        assert_eq!((row.user, row.reason.as_str()), (tom, "spam"));
        assert!(row.name.starts_with("room-") && !row.lifted);

        // Whatever a changed app sends.
        let react = Op::ReactToMessage {
            id: said,
            emoji: "\u{1f44d}".into(),
            on: true,
        };
        let edit = Op::EditMessage {
            id: said,
            text: "after".into(),
            mentions: Vec::new(),
        };
        let read = Op::ReadChannel {
            channel: room,
            up_to: 1,
        };
        let tries = [
            post(MessageId::from_uuid(Uuid::now_v7()), room, "hello"),
            react,
            edit,
            read,
            seat(room, tom, true),
            ban(room, tom, false),
        ];
        for op in tries {
            let what = format!("{op:?}");
            let refused = toms.reject(op).await;
            assert!(
                matches!(refused, RejectCode::NotFound | RejectCode::Forbidden),
                "{refused:?} for {what}"
            );
        }
        assert!(matches!(f.upload(tom, room).await, 403 | 404));
        // What others say there no longer arrives, and cannot be asked for.
        overheard(&mut toms).await;
        say(&mut f.owner, room, "secret").await;
        let heard = rows_heard(&mut toms).await;
        assert!(!tells_of(&heard, room), "{kind:?} {heard:?}");
        let ask = ClientMessage::LoadMessages {
            scope: MessageScope::Channel { channel: room },
            before: None,
        };
        toms.send(Uuid::now_v7(), ask).await;
        let got = overheard(&mut toms).await.1.into_iter().any(
            |message| matches!(message, ServerMessage::Messages { rows, .. } if !rows.is_empty()),
        );
        assert!(!got, "{kind:?}");
        let mut rows = f.rows(tom).await;
        assert_eq!(
            channel_bans_in(&rows)
                .iter()
                .filter(|b| b.channel == room)
                .count(),
            1
        );
        rows.retain(|row| !matches!(row, Row::ChannelBan(_)));
        assert!(!tells_of(&rows, room), "{kind:?}");

        // Nobody can add them back before it is lifted.
        assert_eq!(
            f.owner.reject(seat(room, tom, true)).await,
            RejectCode::Forbidden
        );
        f.owner.ack(ban(room, tom, false)).await;
        // An open channel is there again; of a private one they only hear that the ban is over.
        let public = kind == ChannelKind::Public;
        let over = |row: &Row| match row {
            Row::Channel(channel) => public && channel.id == room,
            Row::ChannelBan(ban) => !public && ban.channel == room && ban.lifted,
            _ => false,
        };
        let told = rows_until(&mut toms, |rows| rows.iter().any(over)).await;
        let holds = |ban: &&ChannelBanRow| ban.channel == room && !ban.lifted;
        assert!(!told.is_empty() && !channel_bans_in(&told).iter().any(holds));
        let channels = told
            .iter()
            .any(|row| matches!(row, Row::Channel(c) if c.id == room));
        assert_eq!(channels, public, "an open one is there again");
        f.owner.ack(seat(room, tom, true)).await;
        say(&mut toms, room, "back").await;
    }
    // Someone who moderates nothing hears of none of it.
    let bans = |c: &Change| matches!(c.row, Row::ChannelBan(_));
    assert!(!overheard(&mut bobs).await.0.iter().any(bans));
    let user = bob_of(&f).await;
    assert_eq!(channel_bans_in(&f.rows(user).await).len(), 0);
}

/// Being banned must not tell someone of a private channel they never knew.
#[sqlx::test(migrations = "../../migrations")]
async fn nobody_learns_of_a_private_channel_by_a_ban(pool: PgPool) {
    let mut f = fixture(pool).await;
    let (tom, mut toms) = f.person("tom", RoleKind::Member).await;
    let room = f.channel(ChannelKind::Private, &[]).await;
    let refused = f.owner.reject(ban(room, tom, true)).await;
    assert_eq!(refused, RejectCode::Invalid);
    let heard = rows_heard(&mut toms).await;
    assert!(!tells_of(&heard, room));
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_manager_moderates_their_channel_and_no_other(pool: PgPool) {
    let mut f = fixture(pool).await;
    let (lee, mut lees) = f.person("lee", RoleKind::Member).await;
    let (dev, mut devs) = f.person("dev", RoleKind::Member).await;
    let (tom, mut toms) = f.person("tom", RoleKind::Member).await;
    let (gus, _) = f.person("gus", RoleKind::Guest).await;
    let room = ChannelId::from_uuid(Uuid::now_v7());
    lees.ack(create(room, ChannelKind::Client, &[dev, tom, gus, f.ada]))
        .await;
    let other = f.channel(ChannelKind::Public, &[lee, dev, tom]).await;
    let manager = |channel, user, on| Op::SetChannelManager { channel, user, on };
    assert!(!may(&mut devs, manager(room, dev, true)).await);
    assert!(!may(&mut lees, manager(room, gus, true)).await, "a guest");
    assert!(!may(&mut lees, manager(other, lee, true)).await);
    let stranger = member(&f.pool, f.workspace, "eve", "member").await;
    let refused = lees.reject(manager(room, stranger, true)).await;
    assert_eq!(refused, RejectCode::Invalid, "not in the channel");

    let spam = say(&mut toms, room, "spam").await;
    let delete = |id| Op::DeleteMessage { id, deleted: true };
    assert!(!may(&mut devs, delete(spam)).await);
    f.owner.ack(ban(room, tom, true)).await;
    lees.ack(manager(room, dev, true)).await;
    // The new manager is sent who is banned there.
    let (_, rows) = f.connect(dev).await;
    assert_eq!(channel_bans_in(&rows).len(), 1);
    assert!(may(&mut devs, delete(spam)).await);
    // They bring back what they took down, not what others did, their own words included.
    let restore = |id| Op::DeleteMessage { id, deleted: false };
    assert!(!may(&mut lees, restore(spam)).await);
    assert!(may(&mut devs, restore(spam)).await);
    let rant = say(&mut lees, room, "a rant").await;
    f.owner.ack(delete(rant)).await;
    assert!(!may(&mut lees, restore(rant)).await);
    let secret = say(&mut f.owner, room, "a secret").await;
    f.owner.ack(delete(secret)).await;
    assert!(!may(&mut lees, restore(secret)).await);
    assert!(!may(&mut devs, restore(secret)).await);
    f.owner.ack(restore(secret)).await;
    assert!(may(&mut devs, ban(room, tom, false)).await);
    assert!(may(&mut devs, seat(room, tom, true)).await);
    assert!(may(&mut devs, ban(room, tom, true)).await);
    assert!(!may(&mut devs, ban(room, lee, true)).await, "who made it");
    assert!(!may(&mut devs, ban(other, tom, true)).await);
    assert!(!may(&mut devs, time_out(tom, HOUR_MS)).await);
    assert!(!may(&mut devs, manager(room, tom, true)).await);

    // Choosing who writes keeps who manages; taking it away ends all of it.
    lees.ack(Op::SetChannelWriters {
        channel: room,
        writers: domain::Writers::Chosen,
        people: vec![dev],
    })
    .await;
    assert!(may(&mut devs, ban(room, tom, false)).await);
    lees.ack(manager(room, dev, false)).await;
    assert!(!may(&mut devs, ban(room, tom, true)).await);
    assert_eq!(channel_bans_in(&f.rows(dev).await).len(), 0);
    let said = f.audit().await;
    assert!(
        said.iter()
            .any(|what| what.starts_with("Made dev a manager of"))
    );
    assert!(
        said.iter()
            .any(|what| what.starts_with("dev no longer manages"))
    );
}

fn invite(id: InvitationId, email: &str, role: RoleId) -> Op {
    Op::Invite {
        id,
        email: email.into(),
        role,
        projects: Vec::new(),
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_ban_from_the_workspace_closes_every_way_in(pool: PgPool) {
    let mut f = fixture(pool).await;
    let role = f.role(RoleKind::Member);
    let (tom, mut toms) = f.person("tom", RoleKind::Member).await;
    let (amy, _) = f.person("amy", RoleKind::Admin).await;
    let (bob, _) = f.person("bob", RoleKind::Member).await;
    assert!(f.lets_in(tom).await);
    f.owner.ack(ban_all(tom, true, None)).await;
    assert!(toms.close_code().await.is_some(), "signed out at once");
    assert!(!f.lets_in(tom).await);
    let me = f.me(tom).await;
    assert_eq!(me.workspaces, []);
    let closed = &me.closed[..];
    assert_eq!(closed.len(), 1);
    assert_eq!(
        (closed[0].name.as_str(), closed[0].reason.as_str()),
        ("Acme", "left us")
    );
    assert!(closed[0].banned && closed[0].until_ms.is_none());

    let id = InvitationId::from_uuid(Uuid::now_v7());
    for email in ["tom@example.com", "Tom@Example.com"] {
        assert_eq!(
            f.owner.reject(invite(id, email, role)).await,
            RejectCode::Conflict
        );
    }
    assert_eq!(workspace_bans_in(&f.rows(amy).await).len(), 1);
    assert_eq!(workspace_bans_in(&f.rows(bob).await).len(), 0);

    f.owner.ack(ban_all(tom, false, None)).await;
    assert!(f.lets_in(tom).await);
    assert_eq!(f.me(tom).await.closed, []);
    let refused = f.owner.reject(ban_all(tom, false, None)).await;
    assert_eq!(refused, RejectCode::NotFound, "there is none");
    let said = f.audit().await;
    let has = |line: &str| said.iter().any(|what| what == line);
    assert!(has("Banned tom from the workspace: left us"), "{said:?}");
    assert!(has("Lifted the ban of tom from the workspace"), "{said:?}");
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_ban_with_an_end_lets_them_in_again_by_itself(pool: PgPool) {
    let mut f = fixture(pool).await;
    let (tom, _) = f.person("tom", RoleKind::Member).await;
    let (sue, _) = f.person("sue", RoleKind::Member).await;
    assert_eq!(
        f.owner.reject(ban_all(tom, true, Some(now_ms() - 1))).await,
        RejectCode::Invalid
    );
    // Sue was suspended before: the end of her ban does not let her in.
    let suspend = Op::ArchiveMember {
        user: sue,
        archived: true,
        reason: "on leave".into(),
    };
    f.owner.ack(suspend).await;
    assert_eq!(f.me(sue).await.closed[0].reason, "on leave");
    let until = now_ms() + HOUR_MS;
    f.owner.ack(ban_all(tom, true, Some(until))).await;
    f.owner.ack(ban_all(sue, true, Some(until))).await;
    let closed = f.me(tom).await.closed;
    assert!(closed[0].until_ms.is_some_and(|ms| (ms - until).abs() < 5));
    run_due_jobs(&f.pool).await.unwrap();
    assert!(!f.lets_in(tom).await, "not yet");

    let over = "UPDATE workspace_bans SET until = now()";
    scoped_exec(&f.pool, f.workspace, over, &[]).await;
    let due = "UPDATE jobs SET run_at = now() WHERE kind = 'bans'";
    scoped_exec(&f.pool, f.workspace, due, &[]).await;
    run_due_jobs(&f.pool).await.unwrap();
    assert!(f.lets_in(tom).await);
    assert!(!f.lets_in(sue).await);
    assert_eq!(workspace_bans_in(&f.rows(f.ada).await).len(), 0);
    let said = f.audit().await;
    let banned = |what: &String| what == "Banned tom from the workspace for 1h: left us";
    assert!(said.iter().any(banned), "{said:?}");
    let line = "The ban of tom from the workspace ended";
    assert!(said.iter().any(|what| what == line), "{said:?}");
}

/// Version 0.2 knows fifteen rights, 0.3's first apps sixteen: what neither sees stays as it is.
#[sqlx::test(migrations = "../../migrations")]
async fn a_role_saved_by_an_older_app_keeps_the_new_rights(pool: PgPool) {
    let mut f = fixture(pool).await;
    let new = [
        Permission::CallPeople,
        Permission::ShareScreen,
        Permission::ModerateCalls,
        Permission::ModeratePeople,
    ];
    let admin = f.role(RoleKind::Admin);
    for known in [None, Some(Permission::COUNT - new.len())] {
        let seen = new.iter().fold(RoleKind::Admin.rights(), |rights, right| {
            rights.with(*right, Level::No)
        });
        f.owner
            .ack(Op::SaveRole {
                id: admin,
                copy_of: None,
                name: "Admin".into(),
                description: String::new(),
                rights: seen,
                known,
            })
            .await;
        let rows = f.rows(f.ada).await;
        let saved = rows.iter().find_map(|row| match row {
            Row::Role(role) if role.id == admin => Some(role.rights),
            _ => None,
        });
        for right in new {
            assert!(saved.unwrap().has(right), "{right:?} with {known:?}");
        }
    }
}

fn wipe(user: UserId, channel: Option<ChannelId>, days: Option<u8>) -> Op {
    Op::WipeMessages {
        user,
        channel,
        days,
    }
}

/// Which of `ids` can be read.
async fn there(f: &Fixture, user: UserId, ids: &[MessageId]) -> Vec<bool> {
    let rows = f.rows(user).await;
    let is = |id: &MessageId| {
        rows.iter().any(|row| {
            matches!(row, Row::Message(row) if row.id == *id && !row.deleted && !row.text.is_empty())
        })
    };
    ids.iter().map(is).collect()
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_banned_persons_messages_go_and_come_back(pool: PgPool) {
    let mut f = fixture(pool).await;
    let (mia, mut mia_app) = f.person("mia", RoleKind::Admin).await;
    let (dev, mut dev_app) = f.person("dev", RoleKind::Member).await;
    let (eva, mut eva_app) = f.person("eva", RoleKind::Member).await;
    let room = f.channel(ChannelKind::Public, &[]).await;
    let other = f.channel(ChannelKind::Public, &[eva]).await;
    let secret = f.channel(ChannelKind::Private, &[dev]).await;
    let mut ids = Vec::new();
    for (channel, text) in [
        (room, "ten days ago"),
        (room, "three days ago"),
        (room, "now"),
        (other, "elsewhere"),
        (secret, "in private"),
        (room, "gone before"),
    ] {
        ids.push(say(&mut dev_app, channel, text).await);
    }
    let evas = say(&mut eva_app, room, "mine stays").await;
    for (id, days) in [(ids[0], 10), (ids[1], 3)] {
        let sql = format!(
            "UPDATE messages SET created_at = now() - interval '{days} days' WHERE id = $1"
        );
        scoped_exec(&f.pool, f.workspace, &sql, &[id.as_uuid()]).await;
    }
    dev_app
        .ack(Op::DeleteMessage {
            id: ids[5],
            deleted: true,
        })
        .await;

    // Nobody but who may ban them, and only the days there are.
    let refused = eva_app.reject(wipe(dev, Some(room), Some(1))).await;
    assert_eq!(refused, RejectCode::Forbidden);
    let refused = mia_app.reject(wipe(f.ada, None, Some(1))).await;
    assert_eq!(refused, RejectCode::Forbidden);
    let refused = mia_app.reject(wipe(dev, None, Some(2))).await;
    assert_eq!(refused, RejectCode::Invalid);

    mia_app.ack(wipe(dev, Some(room), Some(1))).await;
    let all = [true, true, false, true, true, false];
    assert_eq!(there(&f, dev, &ids).await, all);
    // Banned first, then a week of all that Mia moderates: she is not in the private one.
    let ban = Op::BanFromWorkspace {
        user: dev,
        on: true,
        until_ms: None,
        reason: String::new(),
    };
    mia_app.ack(ban.clone()).await;
    mia_app.ack(wipe(dev, None, Some(7))).await;
    let left = [true, false, false, false];
    assert_eq!(there(&f, eva, &ids[..4]).await, left);
    assert_eq!(there(&f, f.ada, &ids[4..5]).await, [true]);
    assert_eq!(there(&f, eva, &[evas]).await, [true]);
    // Whoever was connected saw them go.
    let gone = |change: &Change| {
        matches!(&change.row, Row::Message(row)
            if row.id == ids[1] && row.deleted && row.text.is_empty())
    };
    eva_app.changes_until(gone).await;

    // All of it comes back, but not what they deleted themselves.
    mia_app.ack(wipe(dev, None, None)).await;
    assert_eq!(
        there(&f, eva, &[ids[0], ids[1], ids[2], ids[3], ids[5]]).await,
        [true, true, true, true, false]
    );
    // After thirty days it does not.
    mia_app.ack(wipe(dev, Some(room), Some(7))).await;
    scoped_exec(
        &f.pool,
        f.workspace,
        "UPDATE messages SET deleted_at = now() - interval '31 days' WHERE wiped",
        &[],
    )
    .await;
    mia_app.ack(wipe(dev, Some(room), None)).await;
    assert_eq!(there(&f, eva, &ids[1..3]).await, [false, false]);
    let _ = mia;
}
