//! The offline copy on the phone: sealed, with its key in the phone's own safe.
use super::*;

fn kept_files(device: &Device, workspace: WorkspaceId, server: &str, user: UserId) -> Vec<u8> {
    let cache = cache_path(&device.dir, server, workspace, user);
    let wal = PathBuf::from(format!("{}-wal", cache.display()));
    let mut bytes = std::fs::read(cache).unwrap();
    bytes.extend(std::fs::read(wal).unwrap_or_default());
    bytes
}

fn holds(bytes: &[u8], text: &str) -> bool {
    bytes
        .windows(text.len())
        .any(|part| part == text.as_bytes())
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_offline_copy_says_nothing_without_the_key(pool: PgPool) {
    let (workspace, ada) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let address = start(pool.clone()).await;
    let (_, refresh) = session(&pool, ada).await;
    let server = format!("http://{address}");
    tokio::task::spawn_blocking(move || {
        let phone = tasks::phone(&server, workspace, ada, &refresh);
        let made = json!({"t": "CreateProject", "name": "Website", "color": "#5E6AD2"});
        let project = phone.ok(&made)["value"].clone();
        tasks::task(&phone, &project, "Zebra crossing");
        phone
            .phone
            .sees("it sent", |e| e["t"] == "Session" && e["waiting"] == 0);
        let bytes = kept_files(&phone, workspace, &server, ada);
        assert!(holds(&bytes, "SQLite format 3"));
        assert!(!holds(&bytes, "Zebra crossing"));

        let sign_in = format!("Loomis:default@{server}");
        let kept = |key: &str| phone.phone.secrets.lock().unwrap().contains_key(key);
        assert!(kept(OFFLINE_KEY) && kept(&sign_in));
        phone.ok(&json!({"t": "SignOut"}));
        phone
            .phone
            .sees("where to sign in", |e| e["state"] == "SignedOut");
        assert!(
            kept(OFFLINE_KEY) && !kept(&sign_in),
            "the key serves the other workspaces too"
        );
    })
    .await
    .unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_safe_that_does_not_open_costs_nothing(pool: PgPool) {
    let (workspace, ada) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let address = start(pool.clone()).await;
    let (_, refresh) = session(&pool, ada).await;
    let server = format!("http://{address}");
    tokio::task::spawn_blocking(move || {
        let mut device = tasks::phone(&server, workspace, ada, &refresh);
        let key = device.phone.secret(OFFLINE_KEY).unwrap().unwrap();
        device.phone.shut.store(true, Ordering::Relaxed);
        device.phone.forget();
        let host: Arc<dyn Host> = Arc::<Phone>::clone(&device.phone);
        device.app = App::open(device.dir.clone(), "Test phone".into(), host).unwrap();
        device.phone.sees("why it is shut", |e| {
            e["reason"]
                .as_str()
                .is_some_and(|why| why.contains("cannot open its local copy"))
        });
        device.phone.shut.store(false, Ordering::Relaxed);
        assert_eq!(
            device.phone.secret(OFFLINE_KEY).unwrap(),
            Some(key),
            "no new key took its place"
        );
        let host: Arc<dyn Host> = Arc::<Phone>::clone(&device.phone);
        device.app = App::open(device.dir.clone(), "Test phone".into(), host).unwrap();
        device
            .phone
            .sees("the workspace again", |e| e["link"] == "Online");
    })
    .await
    .unwrap();
}
