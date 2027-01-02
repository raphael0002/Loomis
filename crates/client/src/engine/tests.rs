use std::time::Duration;

use domain::ProjectId;

use super::*;

#[test]
fn backoff_is_full_jitter_and_capped() {
    assert_eq!(
        backoff(0, 0),
        Duration::ZERO,
        "full jitter can retry at once"
    );
    assert_eq!(backoff(0, u64::MAX), Duration::from_millis(250));
    assert_eq!(backoff(3, u64::MAX), Duration::from_secs(2));
    for attempt in [7, 8, 20, 63, 64, u32::MAX] {
        assert_eq!(
            backoff(attempt, u64::MAX),
            Duration::from_secs(30),
            "attempt {attempt}"
        );
    }
    for random in [1, 12_345, 1 << 40, u64::MAX / 3] {
        let delay = backoff(5, random);
        assert!(delay <= Duration::from_secs(8), "{delay:?}");
    }
}

#[test]
fn close_codes_decide_what_happens_next() {
    assert_eq!(
        after_close(Some(1013)),
        Next::Now,
        "server asked for a resync"
    );
    assert_eq!(
        after_close(Some(1001)),
        Next::Now,
        "server going away or idle"
    );
    assert_eq!(
        after_close(Some(1008)),
        Next::NeedsAuth,
        "signed out or membership ended"
    );
    for other in [None, Some(1000), Some(1002), Some(1003), Some(1011)] {
        assert_eq!(after_close(other), Next::Backoff, "{other:?}");
    }
}

#[test]
fn sync_urls_follow_the_server_scheme() {
    let workspace = domain::WorkspaceId::from_uuid(uuid::Uuid::from_u128(7));
    let url = |server: &str| sync_url(server, workspace).map(|u| u.to_string());
    assert_eq!(
        url("https://loomis.example.com").unwrap(),
        format!("wss://loomis.example.com/sync?workspace={workspace}")
    );
    assert_eq!(
        url("http://127.0.0.1:8080/base/").unwrap(),
        format!("ws://127.0.0.1:8080/base/sync?workspace={workspace}")
    );
    assert!(
        url("http://loomis.example.com").is_err(),
        "plain http only for this machine"
    );
    assert!(url("ftp://localhost").is_err());
    assert!(
        url("https://me:secret@loomis.example.com").is_err(),
        "no credentials in the URL"
    );
}

#[test]
fn a_read_inside_a_read_never_waits_for_a_write() {
    let (done, finished) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let shared = Arc::new(Shared {
            device: Arc::default(),
            model: RwLock::new(Model::new(UserId::from_uuid(Uuid::nil()), Vec::new(), 0)),
            status: watch::channel(Status {
                connection: Connection::Offline,
                trouble: None,
                unsaved: false,
                current: false,
                version: 0,
            })
            .0,
            heard_ms: AtomicI64::new(0),
        });
        let outer = shared.read();
        let writer = std::thread::spawn({
            let shared = Arc::clone(&shared);
            move || shared.model().watch(None)
        });
        // Long enough for the writer to be waiting, as a sync landing mid-draw does.
        std::thread::sleep(Duration::from_millis(100));
        let inner = shared.read();
        assert_eq!(outer.cursor(), inner.cursor());
        drop((outer, inner));
        writer.join().unwrap();
        done.send(()).unwrap();
    });
    let ended = finished.recv_timeout(Duration::from_secs(5));
    assert!(
        ended.is_ok(),
        "the reader and the writer wait for each other"
    );
}

fn create(name: &str) -> Mutation {
    Mutation {
        id: Uuid::now_v7(),
        op: Op::CreateProject {
            id: ProjectId::from_uuid(Uuid::now_v7()),
            key: "WEB".into(),
            name: name.into(),
            color: "#5E6AD2".into(),
            visibility: domain::Visibility::Public,
            states: Vec::new(),
        },
    }
}

/// A write that just fits the outbox, so its message is too large.
fn largest() -> Mutation {
    let sample = protocol::encode_mutation(&create(&"x".repeat(100_000))).unwrap();
    create(&"x".repeat(MAX_FRAME - (sample.len() - 100_000)))
}

fn config(server: std::net::SocketAddr, user: UserId) -> Config {
    Config {
        server: format!("http://{server}"),
        workspace: WorkspaceId::from_uuid(Uuid::now_v7()),
        user,
        token: "token".into(),
    }
}

fn cache_path() -> std::path::PathBuf {
    std::env::temp_dir().join(format!("loomis-engine-{}.sqlite", Uuid::now_v7()))
}

#[tokio::test]
async fn a_queued_change_too_large_to_send_does_not_block_the_next_one() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let server = listener.local_addr().unwrap();
    let (tell, mut told) = mpsc::unbounded_channel();
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
            while let Some(Ok(message)) = socket.next().await {
                if let Message::Binary(bytes) = message
                    && let ClientMessage::Mutate(mutation) =
                        decode::<ClientMessage>(&bytes).unwrap().body
                {
                    tell.send(mutation.id).unwrap();
                }
            }
        }
    });
    let (user, path) = (UserId::from_uuid(Uuid::now_v7()), cache_path());
    let (huge, small) = (largest(), create("Small"));
    let mut cache = Cache::open(&path).unwrap();
    cache.claim(user).unwrap();
    // As an older Loomis left them: the first fits the outbox but not a message.
    cache.queue(&huge).unwrap();
    cache.queue(&small).unwrap();
    let mut engine = Engine::start(config(server, user), cache).unwrap();
    let limit = Duration::from_secs(5);
    let sent = timeout(limit, told.recv()).await.unwrap();
    assert_eq!(sent, Some(small.id));
    let refused = timeout(limit, engine.rejections().recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!((refused.mutation, &refused.op), (huge.id, &huge.op));
    drop(engine);
    let left = Cache::open(&path).unwrap().queued().unwrap().0;
    assert_eq!(left, [small]);
    Cache::remove(&path).unwrap();
}

#[tokio::test]
async fn a_disk_that_cannot_save_is_reported() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let server = listener.local_addr().unwrap();
    drop(listener);
    let (user, path) = (UserId::from_uuid(Uuid::now_v7()), cache_path());
    let engine = Engine::start(config(server, user), Cache::open(&path).unwrap()).unwrap();
    assert!(!engine.watch().borrow().unsaved);
    let other = rusqlite::Connection::open(&path).unwrap();
    other
        .execute_batch("ALTER TABLE outbox RENAME TO gone")
        .unwrap();
    engine.mutate(create("Web").op).unwrap();
    let mut status = engine.watch();
    let limit = Duration::from_secs(5);
    timeout(limit, status.wait_for(|s| s.unsaved))
        .await
        .unwrap()
        .unwrap();
    // Once there is room, the change that was not saved is saved with the next one.
    other
        .execute_batch("ALTER TABLE gone RENAME TO outbox")
        .unwrap();
    drop(other);
    engine.mutate(create("App").op).unwrap();
    timeout(limit, status.wait_for(|s| !s.unsaved))
        .await
        .unwrap()
        .unwrap();
    drop(engine);
    let kept = Cache::open(&path).unwrap().queued().unwrap().0;
    assert_eq!(kept.len(), 2);
    Cache::remove(&path).unwrap();
}

#[test]
fn any_save_after_a_failed_one_takes_the_waiting_changes_along() {
    let (user, path) = (UserId::from_uuid(Uuid::now_v7()), cache_path());
    let shared = Arc::new(Shared {
        device: Arc::default(),
        model: RwLock::new(Model::new(user, Vec::new(), 0)),
        status: watch::channel(Status {
            connection: Connection::Offline,
            trouble: None,
            unsaved: false,
            current: false,
            version: 0,
        })
        .0,
        heard_ms: AtomicI64::new(0),
    });
    let (server, workspace) = ("http://127.0.0.1:1", WorkspaceId::from_uuid(Uuid::now_v7()));
    let mut task = SyncTask {
        shared: Arc::clone(&shared),
        cache: Cache::open(&path).unwrap(),
        books: Shelf::beside(None),
        url: sync_url(server, workspace).unwrap(),
        token: String::new(),
        inbox: mpsc::unbounded_channel().1,
        rejected: mpsc::unbounded_channel().0,
        arrived: mpsc::unbounded_channel().0,
        rang: mpsc::unbounded_channel().0,
        watching: None,
        chat: OpenChat::default(),
        here: protocol::Here::ACTIVE,
        voice: None,
        call: None,
        typed: None,
        asked: HashSet::new(),
        paged: HashSet::new(),
        look: false,
        told: false,
        insights: Watch::default(),
        greeted: HashSet::new(),
    };
    let waiting = create("Web");
    shared.model().push(waiting.clone());
    let disk = rusqlite::Connection::open(&path).unwrap();
    disk.execute_batch(
        "CREATE TRIGGER full BEFORE INSERT ON outbox BEGIN SELECT RAISE(ABORT, 'full'); END",
    )
    .unwrap();
    task.keep(&waiting);
    assert!(shared.status.borrow().unsaved);
    // Removing an answered change works on a full disk; what waits is still not saved.
    task.answered(Uuid::now_v7());
    assert!(shared.status.borrow().unsaved);
    disk.execute_batch("DROP TRIGGER full").unwrap();
    drop(disk);
    let later = create("App");
    shared.model().push(later.clone());
    task.keep(&later);
    assert!(!shared.status.borrow().unsaved);
    assert_eq!(
        task.cache.queued().unwrap().0,
        [waiting, later],
        "in the order they were made"
    );
    drop(task);
    Cache::remove(&path).unwrap();
}

#[tokio::test]
async fn writes_that_cannot_be_read_back_are_reported_once() {
    let (user, path) = (UserId::from_uuid(Uuid::now_v7()), cache_path());
    let address = "127.0.0.1:1".parse().unwrap();
    for (damage, lost) in [
        ("SELECT 1", false),
        ("UPDATE outbox SET payload = x'00'", true),
        ("SELECT 1", false),
        ("DROP TABLE outbox; CREATE TABLE outbox (seq TEXT)", true),
    ] {
        let mut cache = Cache::open(&path).unwrap();
        cache.claim(user).unwrap();
        cache.queue(&create("Kept")).unwrap();
        drop(cache);
        rusqlite::Connection::open(&path)
            .unwrap()
            .execute_batch(damage)
            .unwrap();
        let mut engine = Engine::start(config(address, user), Cache::open(&path).unwrap()).unwrap();
        assert_eq!(engine.take_lost(), lost, "{damage}");
        assert!(!engine.take_lost(), "told once");
    }
    Cache::remove(&path).unwrap();
}

#[test]
fn watched_insights_are_asked_for_one_at_a_time() {
    let one = InsightsOf::Project(ProjectId::from_uuid(uuid::Uuid::from_u128(1)));
    let two = InsightsOf::Project(ProjectId::from_uuid(uuid::Uuid::from_u128(2)));
    let mut watch = Watch::default();
    watch.watch(vec![InsightsOf::Workspace, one]);
    assert_eq!(watch.next(), Some(InsightsOf::Workspace));
    assert_eq!(watch.next(), None, "an answer is due");
    watch.mark(InsightsOf::Workspace);
    watch.asked = false;
    assert_eq!(watch.next(), Some(one), "the longest waiting goes first");
    watch.asked = false;
    assert_eq!(watch.next(), Some(InsightsOf::Workspace));
    watch.asked = false;
    assert_eq!(watch.next(), None, "all are current");
    watch.watch(vec![two, one]);
    assert_eq!(watch.stale, [two], "the others are current already");
    watch.watch(vec![one]);
    assert_eq!(
        watch.next(),
        None,
        "nothing is asked for what is not watched"
    );
}

#[test]
fn a_long_silence_makes_nothing_current() {
    let status = Status {
        connection: Connection::Online,
        trouble: None,
        unsaved: false,
        current: true,
        version: 0,
    };
    let shared = Shared {
        device: Arc::default(),
        model: RwLock::new(Model::new(UserId::from_uuid(Uuid::nil()), Vec::new(), 0)),
        status: watch::channel(status).0,
        heard_ms: AtomicI64::new(crate::now_ms() - 30_000),
    };
    assert!(!shared.doubt(), "between two pings");
    assert!(shared.status.borrow().current);
    shared
        .heard_ms
        .store(crate::now_ms() - 60_000, Ordering::Relaxed);
    assert!(shared.doubt(), "a ping never came");
    assert!(!shared.status.borrow().current);
    shared.connection(Connection::Connecting, None);
    assert!(!shared.doubt(), "there is no connection to doubt");
}

#[test]
fn what_someone_began_to_write_is_there_after_a_restart() {
    let path = std::env::temp_dir().join(format!("loomis-drafts-{}.sqlite", Uuid::now_v7()));
    let user = UserId::from_uuid(Uuid::from_u128(1));
    let channel = ChannelId::from_uuid(Uuid::from_u128(50));
    let open = || {
        let config = Config {
            server: "http://127.0.0.1:1".into(),
            workspace: WorkspaceId::from_uuid(Uuid::from_u128(7)),
            user,
            token: String::new(),
        };
        Engine::start(config, Cache::open(&path).unwrap()).unwrap()
    };
    let engine = open();
    let version = || engine.watch().borrow().version;
    let text = "a long message, typed letter by letter. ".repeat(100);
    let mut started = 0;
    for (at, _) in text.char_indices().skip(1) {
        let before = version();
        let draft = Draft {
            text: text[..at].into(),
            ..Draft::default()
        };
        engine.save_draft(channel, None, Some(draft));
        started += u64::from(engine.model().has_draft(channel) && version() > before);
    }
    assert!(started >= 1, "the list of channels shows it");
    engine.used_emoji("🦩");
    engine.set_tone(Tone::Medium);
    drop(engine);

    let engine = open();
    let kept = engine.draft(channel, None).unwrap();
    assert_eq!(kept.text, text[..text.len() - 1]);
    assert!(engine.model().has_draft(channel));
    assert_eq!(engine.often_used()[..2], ["🦩", "👍🏽"]);
    assert_eq!(engine.tone(), Tone::Medium);
    engine.save_draft(channel, None, None);
    assert!(!engine.model().has_draft(channel));
    drop(engine);
    let engine = open();
    assert_eq!(engine.draft(channel, None), None);
    drop(engine);
    Cache::remove(&path).unwrap();
}
