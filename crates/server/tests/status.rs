//! Statuses over the real server: what others are told, end times, when someone was last here, and
//! that nothing of it is in the change log.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "integration tests"
)]

mod common;

use std::time::{Duration, UNIX_EPOCH};

use common::{Client, Server, member, scoped_exec, session, start};
use domain::{
    ChannelKind, Choice, ChosenStatus, Online, Presence, Shown, UserId, WorkspaceId, direct_channel,
};
use protocol::{ClientMessage, Here, Op, Row, ServerMessage};
use server::bootstrap;
use sqlx::PgPool;
use tokio::net::TcpListener;
use uuid::Uuid;

struct Fixture {
    pool: PgPool,
    server: Server,
    workspace: WorkspaceId,
    ada: UserId,
    /// Ada's, who owns the workspace.
    owner: Client,
}

async fn fixture(pool: PgPool) -> Fixture {
    let (workspace, ada) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let server = start(pool.clone()).await;
    let owner = connect(&pool, &server, workspace, ada).await;
    Fixture {
        pool,
        server,
        workspace,
        ada,
        owner,
    }
}

async fn connect(pool: &PgPool, server: &Server, workspace: WorkspaceId, user: UserId) -> Client {
    let mut client = Client::connect(server, workspace, &session(pool, user).await).await;
    client.hello_from(0, Some(Here::ACTIVE)).await;
    client
}

impl Fixture {
    async fn person(&self, name: &str) -> (UserId, Client) {
        let user = member(&self.pool, self.workspace, name, "member").await;
        let client = connect(&self.pool, &self.server, self.workspace, user).await;
        (user, client)
    }

    /// How far Ada is told that `user` read, by a device that has everything up to `cursor`.
    async fn seen(&self, user: UserId, cursor: i64) -> Vec<i64> {
        let token = session(&self.pool, self.ada).await;
        let mut again = Client::connect(&self.server, self.workspace, &token).await;
        let missed = again.hello_from(cursor, Some(Here::ACTIVE)).await;
        let changes = missed.changes.into_iter().map(|change| change.row);
        let rows = missed.rows.into_iter().chain(changes);
        let read = rows.filter_map(|row| match row {
            Row::ChannelRead(read) if read.user == user => Some(read.up_to),
            _ => None,
        });
        read.collect()
    }
}

fn now_ms() -> i64 {
    i64::try_from(UNIX_EPOCH.elapsed().unwrap().as_millis()).unwrap()
}

fn choice(choice: Choice) -> ChosenStatus {
    ChosenStatus {
        choice,
        ..ChosenStatus::default()
    }
}

async fn set(client: &mut Client, status: ChosenStatus) {
    let message = ClientMessage::SetStatus { status, age_ms: 0 };
    client.send(Uuid::now_v7(), message).await;
}

async fn here(client: &mut Client, here: Here) {
    client.send(Uuid::now_v7(), ClientMessage::Here(here)).await;
}

async fn live(client: &mut Client) -> ServerMessage {
    loop {
        if let Some(message) = client.live.pop_front() {
            return message;
        }
        client.pump().await;
    }
}

/// The next thing said about `user`'s status.
async fn told(client: &mut Client, user: UserId) -> Shown {
    loop {
        if let ServerMessage::Statuses { people, .. } = live(client).await
            && let Some(of) = people.into_iter().find(|of| of.user == user)
        {
            return of.status;
        }
    }
}

async fn until(client: &mut Client, user: UserId, presence: Presence) -> Shown {
    loop {
        let shown = told(client, user).await;
        if shown.presence == presence {
            return shown;
        }
    }
}

async fn chosen(client: &mut Client) -> ChosenStatus {
    loop {
        if let ServerMessage::Chosen { status } = live(client).await {
            return status;
        }
    }
}

/// What an app of before is told next of `user` that is not what it was `last` told: the server
/// repeats the whole list once, 20 s after its start.
async fn news(old: &mut Client, user: UserId, last: Online) -> Online {
    loop {
        if let ServerMessage::Online { user: of, online } = live(old).await
            && of == user
            && online != last
        {
            return online;
        }
    }
}

#[derive(Debug, sqlx::FromRow)]
struct Stored {
    user_id: Uuid,
    choice: String,
    note: String,
    last_seen_ms: Option<i64>,
}

async fn stored(pool: &PgPool, workspace: WorkspaceId) -> Vec<Stored> {
    let mut tx = pool.begin().await.unwrap();
    sqlx::query("SELECT set_config('app.workspace_id', $1, true)")
        .bind(workspace.to_string())
        .execute(&mut *tx)
        .await
        .unwrap();
    sqlx::query_as(
        "SELECT user_id, choice, note, (extract(epoch FROM last_seen) * 1000)::bigint AS last_seen_ms \
         FROM member_status ORDER BY user_id",
    )
    .fetch_all(&mut *tx)
    .await
    .unwrap()
}

async fn changes(pool: &PgPool) -> i64 {
    let seq = "SELECT count(*) FROM change_log";
    sqlx::query_scalar(seq).fetch_one(pool).await.unwrap()
}

#[sqlx::test(migrations = "../../migrations")]
async fn others_see_a_status_and_apps_of_before_something_sensible(pool: PgPool) {
    let mut f = fixture(pool).await;
    let (dev, mut devs) = f.person("dev").await;
    until(&mut f.owner, dev, Presence::Online).await;
    let bob = member(&f.pool, f.workspace, "bob", "member").await;
    let token = session(&f.pool, bob).await;
    let mut old = Client::connect(&f.server, f.workspace, &token).await;
    old.hello(0).await;
    let is = |online| ServerMessage::Online { user: dev, online };
    while live(&mut old).await != is(Online::Active) {}
    let before = changes(&f.pool).await;

    let busy = ChosenStatus {
        until_ms: Some(now_ms() + 3_600_000),
        text: "  In a meeting ".into(),
        ..choice(Choice::DoNotDisturb)
    };
    set(&mut devs, busy.clone()).await;
    let shown = until(&mut f.owner, dev, Presence::DoNotDisturb).await;
    assert_eq!(shown.until_ms, busy.until_ms);
    assert_eq!(shown.text, "In a meeting");
    // Their own devices hear of the choice first, then of what others see.
    let kept = loop {
        let kept = chosen(&mut devs).await;
        if kept != ChosenStatus::default() {
            break kept;
        }
    };
    assert_eq!(kept.text, "In a meeting");
    assert_eq!(until(&mut devs, dev, Presence::DoNotDisturb).await, shown);
    // What the server cannot take leaves it as it was.
    for refused in [
        choice(Choice::DoNotDisturb),
        ChosenStatus {
            text: "x".repeat(81),
            ..ChosenStatus::default()
        },
    ] {
        devs.live.clear();
        set(&mut devs, refused).await;
        assert_eq!(chosen(&mut devs).await, kept);
    }

    set(&mut devs, choice(Choice::AppearOffline)).await;
    let shown = until(&mut f.owner, dev, Presence::Offline).await;
    assert!(
        shown
            .last_seen_ms
            .is_some_and(|seen| now_ms() - seen < 60_000)
    );
    // The old app heard nothing of do not disturb, for which they were there as before.
    let told = news(&mut old, dev, Online::Active).await;
    assert_eq!(told, Online::Offline);
    set(&mut devs, ChosenStatus::default()).await;
    assert_eq!(news(&mut old, dev, told).await, Online::Active);
    here(&mut devs, Here::IDLE).await;
    let told = news(&mut old, dev, Online::Active).await;
    assert_eq!(told, Online::Away);
    // Its own way to say so still counts.
    here(&mut old, Here::LOCKED).await;
    until(&mut f.owner, bob, Presence::Away).await;
    assert_eq!(changes(&f.pool).await, before, "nothing in the change log");
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_end_time_comes_while_nobody_is_there(pool: PgPool) {
    let mut f = fixture(pool).await;
    let (dev, mut devs) = f.person("dev").await;
    let end = now_ms() + 3_000;
    let status = ChosenStatus {
        until_ms: Some(end),
        text: "Lunch".into(),
        text_until_ms: Some(end),
        ..choice(Choice::DoNotDisturb)
    };
    set(&mut devs, status).await;
    until(&mut f.owner, dev, Presence::DoNotDisturb).await;
    here(&mut devs, Here::ASLEEP).await;
    // Its answer says the server read that too.
    devs.ack(Op::OpenDirect { user: f.ada }).await;
    drop(devs);
    let shown = until(&mut f.owner, dev, Presence::Offline).await;
    assert!((0..1_500).contains(&(now_ms() - end)), "on time");
    assert_eq!((shown.text.as_str(), shown.until_ms), ("", None));
}

/// Someone who appears offline does everything a person can do live. A person who is offline is
/// what the others hear of: nothing.
#[sqlx::test(migrations = "../../migrations")]
async fn appearing_offline_is_not_told_apart_from_being_so(pool: PgPool) {
    let mut f = fixture(pool).await;
    let (dev, mut devs) = f.person("dev").await;
    f.owner.ack(Op::OpenDirect { user: dev }).await;
    let direct = direct_channel(f.ada, dev);
    let id = domain::MessageId::from_uuid(Uuid::now_v7());
    f.owner.ack(common_post(id, direct, "are you there?")).await;
    set(&mut devs, choice(Choice::AppearOffline)).await;
    let gone = until(&mut f.owner, dev, Presence::Offline).await;
    f.owner.live.clear();
    f.owner.inbox.clear();

    devs.send(
        Uuid::now_v7(),
        ClientMessage::Typing {
            channel: direct,
            thread: None,
        },
    )
    .await;
    devs.ack(Op::ReadChannel {
        channel: direct,
        up_to: 1,
    })
    .await;
    here(&mut devs, Here::IDLE).await;
    here(&mut devs, Here::ACTIVE).await;
    let second = connect(&f.pool, &f.server, f.workspace, dev).await;
    drop(second);
    here(&mut devs, Here::ASLEEP).await;
    assert!(f.owner.quiet(Duration::from_millis(1_500)).await);
    assert_eq!(f.owner.live.len(), 0, "{:?}", f.owner.live);
    assert_eq!(f.owner.inbox.len(), 0, "{:?}", f.owner.inbox);

    // Nor is it in what someone who comes now gets.
    let mut again = Client::connect(&f.server, f.workspace, &session(&f.pool, f.ada).await).await;
    let rows = again.hello_from(0, Some(Here::ACTIVE)).await.rows;
    let read =
        |row: &Row| matches!(row, Row::ChannelRead(read) if read.user == dev && read.up_to > 0);
    assert!(!rows.iter().any(read));
    // They themself see all of it.
    let mut own = Client::connect(&f.server, f.workspace, &session(&f.pool, dev).await).await;
    let rows = own.hello_from(0, Some(Here::ACTIVE)).await.rows;
    assert!(rows.iter().any(read));
    assert_eq!(chosen(&mut own).await.choice, Choice::AppearOffline);

    // Seen again, with nothing said of the time between.
    set(&mut own, ChosenStatus::default()).await;
    assert_eq!(told(&mut f.owner, dev).await, Presence::Online.into());
    assert!(gone.last_seen_ms.is_some());
}

fn common_post(id: domain::MessageId, channel: domain::ChannelId, text: &str) -> Op {
    Op::PostMessage {
        id,
        channel,
        thread: None,
        reply_to: None,
        text: text.into(),
        mentions: Vec::new(),
        shout: None,
        card: None,
        share: None,
        quiet: false,
        files: Vec::new(),
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn one_person_is_one_in_all_their_workspaces(pool: PgPool) {
    let mut f = fixture(pool).await;
    let (dev, mut devs) = f.person("dev").await;
    let (beta, bo) = bootstrap(&f.pool, "bo@example.com", "beta", "Beta")
        .await
        .unwrap();
    let mut bos = connect(&f.pool, &f.server, beta, bo).await;
    scoped_exec(
        &f.pool,
        beta,
        "INSERT INTO memberships (workspace_id, user_id, role) VALUES ($1, $2, 'member')",
        &[beta.as_uuid(), dev.as_uuid()],
    )
    .await;
    let mut there = connect(&f.pool, &f.server, beta, dev).await;
    until(&mut bos, dev, Presence::Online).await;
    let busy = ChosenStatus {
        until_ms: Some(now_ms() + 60_000),
        ..choice(Choice::DoNotDisturb)
    };
    there.live.clear();
    set(&mut devs, busy.clone()).await;
    until(&mut bos, dev, Presence::DoNotDisturb).await;
    until(&mut f.owner, dev, Presence::DoNotDisturb).await;
    assert_eq!(chosen(&mut there).await, busy);
    // Each workspace holds its own people, and one cannot read the other's.
    let ids = |rows: Vec<Stored>| rows.into_iter().map(|row| row.user_id).collect::<Vec<_>>();
    assert_eq!(ids(stored(&f.pool, beta).await), [dev.as_uuid()]);
    assert_eq!(ids(stored(&f.pool, f.workspace).await), [dev.as_uuid()]);
}

#[sqlx::test(migrations = "../../migrations")]
async fn last_seen_is_stored_once_as_the_last_device_leaves(pool: PgPool) {
    let mut f = fixture(pool).await;
    let (dev, mut devs) = f.person("dev").await;
    let mut phone = connect(&f.pool, &f.server, f.workspace, dev).await;
    until(&mut f.owner, dev, Presence::Online).await;
    here(&mut devs, Here::ASLEEP).await;
    assert!(f.owner.quiet(Duration::from_millis(1_200)).await);
    assert!(
        stored(&f.pool, f.workspace).await.is_empty(),
        "the phone is there"
    );
    here(&mut phone, Here::ASLEEP).await;
    let shown = until(&mut f.owner, dev, Presence::Offline).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    let rows = stored(&f.pool, f.workspace).await;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].last_seen_ms, shown.last_seen_ms);
    assert_eq!(
        (rows[0].choice.as_str(), rows[0].note.as_str()),
        ("automatic", "")
    );
    // Whoever hides it is offline and no more.
    here(&mut devs, Here::ACTIVE).await;
    let hides = ChosenStatus {
        hides_last_seen: true,
        ..ChosenStatus::default()
    };
    set(&mut devs, hides).await;
    until(&mut f.owner, dev, Presence::Online).await;
    here(&mut devs, Here::ASLEEP).await;
    let shown = until(&mut f.owner, dev, Presence::Offline).await;
    assert_eq!(shown, Shown::default());
}

/// Takes the 20 seconds that a server gives apps to come back, and those a lost connection has.
#[sqlx::test(migrations = "../../migrations")]
async fn a_new_server_calls_nobody_offline_too_early(pool: PgPool) {
    let (workspace, ada) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let dev = member(&pool, workspace, "dev", "member").await;
    let cleo = member(&pool, workspace, "cleo", "member").await;
    let run = async |stop: tokio::sync::oneshot::Receiver<()>| {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let stopped = async {
            let _ = stop.await;
        };
        let running = server::serve(listener, pool.clone(), None, None, None, stopped);
        let server = Server {
            http: format!("http://{addr}"),
            ws: format!("ws://{addr}"),
        };
        (server, tokio::spawn(running))
    };
    let (stop, stopped) = tokio::sync::oneshot::channel();
    let (server, running) = run(stopped).await;
    let devs = connect(&pool, &server, workspace, dev).await;
    stop.send(()).unwrap();
    tokio::time::timeout(Duration::from_secs(20), running)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    drop(devs);
    let rows = stored(&pool, workspace).await;
    assert_eq!(rows.len(), 1, "whoever was here as it stopped");
    let seen = rows[0].last_seen_ms;
    assert!(seen.is_some_and(|seen| now_ms() - seen < 20_000));

    let (_stop, stopped) = tokio::sync::oneshot::channel();
    let started = std::time::Instant::now();
    let (server, _running) = run(stopped).await;
    let mut adas = connect(&pool, &server, workspace, ada).await;
    let cleos = connect(&pool, &server, workspace, cleo).await;
    until(&mut adas, cleo, Presence::Online).await;
    drop(cleos);
    let left = std::time::Instant::now();
    let mut heard = Vec::new();
    let (mut whole, mut gone) = (None, None);
    while whole.is_none() || gone.is_none() {
        let message = tokio::time::timeout(Duration::from_secs(25), async {
            loop {
                if let Some(message) = adas.live.pop_front() {
                    return message;
                }
                if !adas.quiet(Duration::from_millis(200)).await {
                    adas.inbox.clear();
                }
            }
        })
        .await
        .unwrap();
        if let ServerMessage::Statuses { people, whole: all } = message {
            for of in &people {
                if of.user == cleo && of.status.presence == Presence::Offline {
                    gone.get_or_insert(left.elapsed());
                }
            }
            if all {
                whole = Some(started.elapsed());
                heard = people;
            } else {
                assert!(!people.iter().any(|of| of.user == dev), "not known yet");
            }
        }
    }
    let twenty = Duration::from_secs(20)..Duration::from_secs(23);
    assert!(twenty.contains(&whole.unwrap()), "{whole:?}");
    assert!(twenty.contains(&gone.unwrap()), "{gone:?}");
    let devs = heard.iter().find(|of| of.user == dev).unwrap();
    assert_eq!(devs.status.last_seen_ms, seen);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_guest_is_told_only_of_whom_they_share_a_channel_with(pool: PgPool) {
    let mut f = fixture(pool).await;
    let gus = member(&f.pool, f.workspace, "gus", "guest").await;
    let mut guest = connect(&f.pool, &f.server, f.workspace, gus).await;
    assert!(guest.quiet(Duration::from_millis(1_200)).await);
    let of_ada = |message: &ServerMessage| match message {
        ServerMessage::Statuses { people, .. } => people.iter().any(|of| of.user != gus),
        _ => false,
    };
    assert!(!guest.live.iter().any(of_ada));
    f.owner
        .ack(Op::CreateChannel {
            id: domain::ChannelId::from_uuid(Uuid::now_v7()),
            kind: ChannelKind::Client,
            name: "himal".into(),
            topic: String::new(),
            members: vec![gus],
            voice: false,
        })
        .await;
    until(&mut guest, f.ada, Presence::Online).await;
}

/// What a snapshot holds of someone's reading must not tell that they appear offline: not less than
/// before, and nothing of what they read since.
#[sqlx::test(migrations = "../../migrations")]
async fn reading_while_appearing_offline_is_told_with_the_next_read(pool: PgPool) {
    let mut f = fixture(pool).await;
    let (dev, mut devs) = f.person("dev").await;
    f.owner.ack(Op::OpenDirect { user: dev }).await;
    let direct = direct_channel(f.ada, dev);
    let mut cursor = 0;
    for text in ["one", "two", "three"] {
        let id = domain::MessageId::from_uuid(Uuid::now_v7());
        cursor = f.owner.ack(common_post(id, direct, text)).await;
    }
    let read = |up_to| Op::ReadChannel {
        channel: direct,
        up_to,
    };
    devs.ack(read(1)).await;
    set(&mut devs, choice(Choice::AppearOffline)).await;
    until(&mut f.owner, dev, Presence::Offline).await;
    devs.ack(read(2)).await;
    assert_eq!(f.seen(dev, 0).await, [1], "as it was in a new copy");
    assert_eq!(f.seen(dev, cursor).await, [1], "and in what was missed");
    set(&mut devs, ChosenStatus::default()).await;
    until(&mut f.owner, dev, Presence::Online).await;
    assert_eq!(f.seen(dev, 0).await, [1], "nor later that they read then");
    assert_eq!(f.seen(dev, cursor).await, [1]);
    devs.ack(read(3)).await;
    assert_eq!(f.seen(dev, 0).await, [3]);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_status_comes_along_into_a_new_workspace(pool: PgPool) {
    let f = fixture(pool).await;
    let (dev, mut devs) = f.person("dev").await;
    set(&mut devs, choice(Choice::AppearOffline)).await;
    while chosen(&mut devs).await.choice != Choice::AppearOffline {}
    let (beta, bo) = bootstrap(&f.pool, "bo@example.com", "beta", "Beta")
        .await
        .unwrap();
    let mut bos = connect(&f.pool, &f.server, beta, bo).await;
    scoped_exec(
        &f.pool,
        beta,
        "INSERT INTO memberships (workspace_id, user_id, role) VALUES ($1, $2, 'member')",
        &[beta.as_uuid(), dev.as_uuid()],
    )
    .await;
    let mut there = connect(&f.pool, &f.server, beta, dev).await;
    assert_eq!(chosen(&mut there).await.choice, Choice::AppearOffline);
    bos.live.clear();
    assert!(bos.quiet(Duration::from_millis(1_500)).await);
    let of_dev = |m: &ServerMessage| {
        matches!(m, ServerMessage::Statuses { people, .. }
            if people.iter().any(|of| of.user == dev && of.status.presence != Presence::Offline))
    };
    assert!(!bos.live.iter().any(of_dev), "{:?}", bos.live);
}
