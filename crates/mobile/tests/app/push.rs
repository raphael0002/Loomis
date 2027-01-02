//! What notifications need of the core: where to reach the phone, when it counts as away, and
//! pages opened before their rows are here.
use domain::Presence;

use super::*;

async fn on_phone<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> T {
    tokio::task::spawn_blocking(work).await.unwrap()
}

fn opened(server: &str, workspace: WorkspaceId, user: UserId, refresh: &str) -> Device {
    let device = Device::signed_in(server, workspace, user, refresh);
    device.phone.sees("the workspace", |e| {
        e["link"] == "Online" && e["loaded"] == true
    });
    device
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_phone_is_away_until_its_window_shows(pool: PgPool) {
    let (workspace, ada) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let ben = member(&pool, workspace, "ben", "member").await;
    let address = start(pool.clone()).await;
    let (_, refresh) = session(&pool, ada).await;
    let (token, _) = session(&pool, ben).await;
    let cache = TempCache::new();
    let desktop = engine(address, workspace, ben, &token, &cache);
    let server = format!("http://{address}");
    let device = on_phone(move || opened(&server, workspace, ada, &refresh)).await;
    wait_for(&desktop, "her phone, away", |m| {
        m.presence(ada) == Presence::Away
    })
    .await;

    let device = on_phone(move || {
        device.ok(&json!({"t": "Away", "away": false}));
        device
    })
    .await;
    wait_for(&desktop, "her, here", |m| {
        m.presence(ada) == Presence::Online
    })
    .await;
    on_phone(move || device.ok(&json!({"t": "Away", "away": true}))).await;
    wait_for(&desktop, "her gone again", |m| {
        m.presence(ada) == Presence::Away
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_page_is_gone_only_once_the_server_has_answered(pool: PgPool) {
    let (workspace, ada) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let address = start(pool.clone()).await;
    let (_, refresh) = session(&pool, ada).await;
    let missing = json!({"t": "Task", "id": Uuid::now_v7()});
    let gone = {
        let missing = missing.clone();
        move |e: &Value| e["t"] == "Gone" && e["screen"] == missing
    };
    on_phone(move || {
        let watch = json!({"t": "Watch", "screens": [missing]});
        // Nobody listens at that port, as when the phone wakes up without a network.
        let offline = Device::signed_in("http://127.0.0.1:9", workspace, ada, "none");
        offline.ok(&watch);
        std::thread::sleep(Duration::from_millis(700));
        let said = offline.phone.said.lock().unwrap();
        assert!(!said.1.iter().any(&gone), "said before anyone could know");
        drop(said);

        let device = opened(&format!("http://{address}"), workspace, ada, &refresh);
        device.ok(&watch);
        // The rest of a long catch-up may still hold it.
        std::thread::sleep(Duration::from_millis(700));
        let said = device.phone.said.lock().unwrap();
        assert!(!said.1.iter().any(&gone), "said at once");
        drop(said);
        device.phone.sees("that it is gone", gone);
    })
    .await;
}

async fn addresses(pool: &PgPool) -> Vec<String> {
    sqlx::query_scalar("SELECT token FROM push_devices ORDER BY token")
        .fetch_all(pool)
        .await
        .unwrap()
}

async fn reached_at(pool: &PgPool, expected: &[&str]) {
    let until = Instant::now() + WAIT;
    while addresses(pool).await != expected {
        assert!(Instant::now() < until, "{:?}", addresses(pool).await);
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_server_learns_where_to_reach_the_phone(pool: PgPool) {
    let (workspace, ada) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let address = start(pool.clone()).await;
    let (_, refresh) = session(&pool, ada).await;
    let server = format!("http://{address}");
    let device = on_phone(move || {
        // Before the first access token is here: kept until then.
        let device = Device::signed_in(&server, workspace, ada, &refresh);
        device.ok(&json!({"t": "Push", "token": "one"}));
        device
    })
    .await;
    reached_at(&pool, &["one"]).await;
    let device = on_phone(move || {
        device.ok(&json!({"t": "Push", "token": "two"}));
        device
    })
    .await;
    reached_at(&pool, &["two"]).await;
    let device = on_phone(move || {
        device.ok(&json!({"t": "Push", "token": null}));
        device
    })
    .await;
    reached_at(&pool, &[]).await;
    drop(device);
}

/// Section 6 of P6 on the phone: the choice under the own picture, and what it shows of others.
#[sqlx::test(migrations = "../../migrations")]
async fn a_status_set_on_the_phone_shows_to_others_and_theirs_shows_there(pool: PgPool) {
    let (workspace, ada) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let ben = member(&pool, workspace, "ben", "member").await;
    let address = start(pool.clone()).await;
    let (_, refresh) = session(&pool, ada).await;
    let (token, _) = session(&pool, ben).await;
    let cache = TempCache::new();
    let desktop = engine(address, workspace, ben, &token, &cache);
    let server = format!("http://{address}");
    let end = client::now_ms() + 3_600_000;
    let device = on_phone(move || {
        let device = opened(&server, workspace, ada, &refresh);
        device.ok(&json!({"t": "Away", "away": false}));
        let endless = json!({"t": "SetStatus", "status": {"choice": "DoNotDisturb"}});
        let refused = device.call(&endless);
        assert!(refused["error"].is_string(), "{refused}");
        device.ok(&json!({"t": "SetStatus", "status": {
            "choice": "DoNotDisturb", "untilMs": end, "text": "Lunch", "textUntilMs": end,
        }}));
        device.phone.sees("the own status", |e| {
            e["me"]["presence"] == "DoNotDisturb"
                && e["status"]["untilMs"] == end
                && e["status"]["text"] == "Lunch"
                && e["statusTexts"]["longest"] == domain::STATUS_TEXT_MAX
                && e["statusTexts"]["quick"][0]["text"] == domain::QUICK_STATUS[0].0
                && e["statusTexts"]["quick"][0]["minutes"] == domain::QUICK_STATUS[0].1.unwrap()
        });
        device
    })
    .await;
    wait_for(&desktop, "her at lunch", |m| {
        let shown = m.status(ada);
        shown.presence == Presence::DoNotDisturb
            && shown.until_ms == Some(end)
            && shown.text == "Lunch"
    })
    .await;

    desktop.set_status(domain::ChosenStatus {
        choice: domain::Choice::Away,
        text: "In a meeting".into(),
        ..Default::default()
    });
    on_phone(move || {
        device.ok(&json!({"t": "Watch", "screens": [{"t": "Chats"}]}));
        device.phone.sees("what he set", |e| {
            e["people"].as_array().is_some_and(|people| {
                people.iter().any(|one| {
                    one["person"]["presence"] == "Away"
                        && one["status"]["presence"] == "Away"
                        && one["status"]["text"] == "In a meeting"
                })
            })
        });
    })
    .await;
}
