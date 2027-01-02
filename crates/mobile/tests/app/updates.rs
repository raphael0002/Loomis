//! A newer version is told once the app is in front, and never when only a notification woke it.
use tokio::{
    io::{AsyncReadExt as _, AsyncWriteExt as _},
    net::TcpListener,
};

use super::*;

/// GitHub's word for the newest release: a page that names it. `signed` is the answer when the
/// release's signed file is asked for.
async fn releases(tag: &'static str, signed: &'static str) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/releases", listener.local_addr().unwrap());
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let mut asked = [0; 2048];
            let read = stream.read(&mut asked).await.unwrap_or(0);
            let asked = String::from_utf8_lossy(&asked[..read]);
            let head = if asked.contains("/latest") {
                format!("302 Found\r\nLocation: /releases/tag/{tag}")
            } else if asked.contains("/download/") {
                signed.to_owned()
            } else {
                "200 OK".to_owned()
            };
            let answer =
                format!("HTTP/1.1 {head}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            stream.write_all(answer.as_bytes()).await.ok();
        }
    });
    base
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_newer_version_is_told_in_front(pool: PgPool) {
    let (workspace, user) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let (_, refresh) = session(&pool, user).await;
    let server = format!("http://{}", start(pool.clone()).await);
    let base = releases("v99.0.0", "404 Not Found").await;
    let updates = client::Updates::at(&base, "", "0.6.0".parse().unwrap()).unwrap();
    tokio::task::spawn_blocking(move || {
        let device = Device::signed_in(&server, workspace, user, &refresh);
        device.app.follow_updates(updates);
        device.phone.sees("the workspace", |e| e["loaded"] == true);
        let told = |phone: &Phone| {
            let said = phone.said.lock().unwrap();
            said.1.iter().any(|e| e["t"] == "Update")
        };
        assert!(!told(&device.phone), "away: nobody looks");
        device.ok(&json!({"t": "Away", "away": false}));
        let event = device.phone.sees("the update", |e| e["t"] == "Update");
        assert_eq!(event["version"], "99.0.0");
        assert_eq!(event["page"], format!("{base}/tag/v99.0.0"));
        // This build trusts nobody: there is the page, and no file to fetch.
        assert!(event["file"].is_null());
        assert_eq!(event["asks"], true);
        // Asked for: the answer has it, and nothing asks a second time.
        device.phone.said.lock().unwrap().1.clear();
        let looked = &device.ok(&json!({"t": "LookForUpdate"}))["value"];
        assert_eq!(looked["running"], "0.6.0");
        assert_eq!(looked["newer"]["version"], "99.0.0");
        assert!(looked["newer"]["file"].is_null());
        let event = device.phone.sees("it again", |e| e["t"] == "Update");
        assert_eq!(event["asks"], false);
        device.ok(&json!({"t": "PutOffUpdate", "version": "99.0.0"}));
    })
    .await
    .unwrap();
}

/// What the phone says to someone who looks while a release's signed file is answered so.
async fn looked(pool: PgPool, signed: &'static str) -> String {
    let (workspace, user) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let (_, refresh) = session(&pool, user).await;
    let server = format!("http://{}", start(pool.clone()).await);
    let base = releases("v99.0.0", signed).await;
    let key = format!("MCowBQYDK2VwAyEA{}=", "A".repeat(43));
    let updates = client::Updates::at(&base, &key, "0.6.0".parse().unwrap()).unwrap();
    tokio::task::spawn_blocking(move || {
        let device = Device::signed_in(&server, workspace, user, &refresh);
        device.app.follow_updates(updates.for_phones());
        device.phone.sees("the workspace", |e| e["loaded"] == true);
        let said = device.call(&json!({"t": "LookForUpdate"}))["error"].clone();
        let told = device.phone.said.lock().unwrap();
        assert!(
            !told.1.iter().any(|e| e["t"] == "Update"),
            "nothing to offer"
        );
        said.as_str().unwrap().to_owned()
    })
    .await
    .unwrap()
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_release_not_signed_for_this_loomis_says_so(pool: PgPool) {
    let said = looked(pool, "200 OK").await;
    assert!(
        said.contains("not signed with a key this Loomis knows"),
        "{said}"
    );
    assert!(said.contains("Nothing was installed"), "{said}");
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_release_whose_phone_file_is_still_to_come_says_so(pool: PgPool) {
    let said = looked(pool, "404 Not Found").await;
    assert!(said.contains("not for phones yet"), "{said}");
}
