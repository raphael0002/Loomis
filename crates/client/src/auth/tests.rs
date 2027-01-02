use std::time::Duration;

use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::oneshot,
    task::JoinHandle,
};

use super::*;

#[test]
fn pkce_challenge_matches_an_independent_sha256() {
    // Computed with: printf %s VERIFIER | sha256sum | xxd -r -p | base64 | tr '+/' '-_' | tr -d =
    assert_eq!(
        challenge("dBjftJeZ4CVP-mJ92K9qkGU3vHMh8ziPEpuEYP6VE0iA"),
        "AuGmZpzkGXY6ezAFK-c6bpQggJ_2F7kbBZjEHvv7toY"
    );
}

#[test]
fn secrets_are_random_and_url_safe() {
    let (a, b) = (random_secret().unwrap(), random_secret().unwrap());
    assert_ne!(a, b);
    assert_eq!(a.len(), 43, "RFC 7636 verifier length 43..=128");
    assert!(
        a.bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
    );
}

#[test]
fn authorize_url_carries_every_parameter() {
    let config = AuthConfig {
        provider: protocol::Provider::Google,
        authorize_url: "https://accounts.example/auth".into(),
        client_id: "client 1".into(),
        available: Vec::new(),
        redirect: None,
        app_client_id: None,
        bound: true,
    };
    let page = Url::parse(&config.authorize_url).unwrap();
    let url = authorize_url(
        page,
        &config,
        "http://127.0.0.1:5000/callback",
        "ch",
        "st",
        "no",
    );
    assert!(url.as_str().starts_with("https://accounts.example/auth?"));
    let query: std::collections::HashMap<_, _> = url.query_pairs().into_owned().collect();
    for (key, value) in [
        ("client_id", "client 1"),
        ("redirect_uri", "http://127.0.0.1:5000/callback"),
        ("response_type", "code"),
        ("scope", "openid email profile"),
        ("code_challenge", "ch"),
        ("code_challenge_method", "S256"),
        ("state", "st"),
        ("nonce", "no"),
    ] {
        assert_eq!(query.get(key).map(String::as_str), Some(value), "{key}");
    }
}

async fn browser(addr: std::net::SocketAddr, path: &str) -> String {
    let mut stream = TcpStream::connect(addr).await.unwrap();
    let request = format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n");
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).await.unwrap();
    response
}

fn signed(name: &str) -> Ending {
    Ending::SignedIn {
        name: name.into(),
        email: "aisha@acme.studio".into(),
    }
}

/// The code a sign-in gets from these requests, and what the browser is told once it ended so.
async fn callback_after(
    paths: &'static [&'static str],
    ending: Ending,
) -> (Result<String, AuthError>, Vec<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let pages = tokio::spawn(async move {
        let mut pages = Vec::new();
        for path in paths {
            pages.push(browser(addr, path).await);
        }
        pages
    });
    let result = wait_for_callback(&listener, "s-1", Duration::from_secs(5), ANSWER_WITHIN).await;
    let result = result.map(|(code, tell)| {
        tell.send(ending).unwrap();
        code
    });
    (result, pages.await.unwrap())
}

const CALLBACK: &str = "/callback?code=c-1&state=s-1";

#[tokio::test]
async fn ignores_other_requests_then_returns_the_code() {
    let paths = &["/favicon.ico", CALLBACK];
    let (code, pages) = callback_after(paths, signed("Aisha Khan")).await;
    assert_eq!(code.unwrap(), "c-1");
    assert!(pages[0].starts_with("HTTP/1.1 404"), "{}", pages[0]);
    assert!(pages[1].starts_with("HTTP/1.1 200"), "{}", pages[1]);
    assert!(
        pages[1].contains("You\u{2019}re signed in, Aisha<"),
        "{}",
        pages[1]
    );
    assert!(pages[1].contains("You can close this tab"), "{}", pages[1]);
}

#[tokio::test]
async fn a_wrong_state_is_refused_without_ending_sign_in() {
    let paths = &["/callback?code=forged&state=forged", CALLBACK];
    let (code, pages) = callback_after(paths, Ending::NotInvited).await;
    assert_eq!(code.unwrap(), "c-1");
    assert!(pages[0].starts_with("HTTP/1.1 400"), "{}", pages[0]);
    assert!(
        pages[0].contains("Sign-in didn\u{2019}t work"),
        "{}",
        pages[0]
    );
    assert!(
        pages[1].contains("isn\u{2019}t invited yet"),
        "{}",
        pages[1]
    );
}

#[tokio::test]
async fn an_idle_connection_does_not_hold_up_the_callback() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let _idle = TcpStream::connect(addr).await.unwrap();
    let browser = tokio::spawn(async move { browser(addr, CALLBACK).await });
    let started = std::time::Instant::now();
    let (code, tell) = wait_for_callback(&listener, "s-1", Duration::from_secs(30), ANSWER_WITHIN)
        .await
        .unwrap();
    assert_eq!(code, "c-1");
    assert!(
        started.elapsed() < READ_TIMEOUT,
        "waited {:?}",
        started.elapsed()
    );
    tell.send(Ending::Failed).unwrap();
    assert!(browser.await.unwrap().contains("nosniff"));
}

/// A browser waiting for its page, and the hand that decides what the page says.
async fn waiting_page(answer_within: Duration) -> (JoinHandle<String>, oneshot::Sender<Ending>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let page = tokio::spawn(async move { browser(addr, CALLBACK).await });
    let (_, tell) = wait_for_callback(&listener, "s-1", Duration::from_secs(5), answer_within)
        .await
        .unwrap();
    (page, tell)
}

#[tokio::test]
async fn the_page_says_nothing_before_the_server_did() {
    let (page, tell) = waiting_page(ANSWER_WITHIN).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(!page.is_finished(), "answered before the server");
    tell.send(Ending::NotInvited).unwrap();
    let page = page.await.unwrap();
    assert!(page.contains("isn\u{2019}t invited yet"), "{page}");
    assert!(!page.contains("signed in"), "{page}");
}

#[tokio::test]
async fn a_slow_server_sends_the_person_back_to_the_app() {
    assert_eq!(ANSWER_WITHIN, Duration::from_secs(10));
    let (page, tell) = waiting_page(Duration::from_millis(50)).await;
    let page = page.await.unwrap();
    assert!(page.contains("Almost done"), "{page}");
    assert!(page.contains("Finish in Loomis"), "{page}");
    assert!(tell.send(Ending::Failed).is_err(), "it has answered");
}

#[tokio::test]
async fn a_sign_in_given_up_in_the_app_reads_as_cancelled() {
    let (page, tell) = waiting_page(ANSWER_WITHIN).await;
    drop(tell);
    assert!(page.await.unwrap().contains("Sign-in was cancelled"));
}

fn me(spaces: usize) -> Me {
    let space = || protocol::MyWorkspace {
        id: WorkspaceId::from_uuid(Uuid::now_v7()),
        name: "Acme".into(),
        slug: "acme".into(),
        role: domain::WorkspaceRole::Member,
        picture: None,
        look: None,
        needs: None,
    };
    Me {
        user: UserId::from_uuid(Uuid::now_v7()),
        name: "Aisha Khan".into(),
        email: "aisha@acme.studio".into(),
        workspaces: std::iter::repeat_with(space).take(spaces).collect(),
        closed: Vec::new(),
    }
}

#[test]
fn only_someone_with_a_workspace_reads_that_they_are_signed_in() {
    let of = |me| Ending::of(Ok(&me));
    assert_eq!(of(me(1)), signed("Aisha Khan"));
    assert_eq!(of(me(0)), Ending::NotInvited);
    for (error, says) in [
        (AuthError::Server(403), Ending::NotInvited),
        (AuthError::Server(401), Ending::Failed),
        (AuthError::Server(502), Ending::Failed),
        (AuthError::Timeout, Ending::Failed),
    ] {
        assert_eq!(Ending::of(Err(&error)), says);
    }
}

#[test]
fn every_finish_page_stands_alone_and_leads_back_to_loomis() {
    let endings = [
        signed("Aisha"),
        Ending::NotInvited,
        Ending::Cancelled,
        Ending::Failed,
        Ending::Slow,
    ];
    for ending in endings {
        let page = finish::page(&ending);
        assert!(page.contains(r#"href="loomis://open""#), "{ending:?}");
        assert!(page.contains("prefers-color-scheme:dark"), "{ending:?}");
        assert!(page.contains(r#"history.replaceState(null,"","/")"#));
        for elsewhere in ["src=", "url(", "@import", "http:", "https:", "<link"] {
            assert!(!page.contains(elsewhere), "{ending:?} has {elsewhere}");
        }
        let signed_in = page.contains("signed in");
        assert_eq!(signed_in, matches!(ending, Ending::SignedIn { .. }));
    }
}

#[test]
fn only_the_pages_own_script_may_run() {
    let page = finish::page(&Ending::Slow);
    let script = page.split_once("<script>").unwrap().1;
    let script = script.split_once("</script>").unwrap().0;
    let hash = base64::engine::general_purpose::STANDARD.encode(Sha256::digest(script));
    let policy = finish::policy();
    assert!(policy.contains("default-src 'none'"), "{policy}");
    let script = format!("script-src 'sha256-{hash}'");
    assert!(policy.contains(&script), "{policy}");
}

#[test]
fn a_name_is_shown_as_text() {
    let page = finish::page(&signed("<b>\"A&B"));
    assert!(page.contains("&lt;b&gt;&quot;A&amp;B"), "{page}");
    assert!(!page.contains("<b>"), "{page}");
    let page = finish::page(&signed("  "));
    assert!(page.contains("You\u{2019}re signed in<"), "{page}");
}

#[test]
fn server_must_be_https_unless_local() {
    for ok in [
        "https://loomis.example",
        "http://127.0.0.1:8080",
        "http://localhost:8080",
    ] {
        assert!(Auth::new(ok).is_ok(), "{ok}");
    }
    for bad in ["http://loomis.example", "ftp://loomis.example", "not a url"] {
        assert!(matches!(Auth::new(bad), Err(AuthError::BadUrl)), "{bad}");
    }
}

#[test]
fn paths_join_under_a_prefix() {
    let auth = Auth::new("https://example.com/loomis").unwrap();
    assert_eq!(
        auth.url("auth/config").unwrap().as_str(),
        "https://example.com/loomis/auth/config"
    );
}

#[tokio::test]
async fn reports_a_provider_error() {
    let paths = &["/callback?error=access_denied&state=s-1"];
    let (code, pages) = callback_after(paths, Ending::Slow).await;
    assert!(pages[0].contains("Sign-in was cancelled"), "{}", pages[0]);
    assert!(
        matches!(code, Err(AuthError::Denied(ref e)) if e == "access_denied"),
        "{code:?}"
    );
}

#[tokio::test]
async fn gives_up_after_the_timeout() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let result =
        wait_for_callback(&listener, "s-1", Duration::from_millis(50), ANSWER_WITHIN).await;
    assert!(matches!(result, Err(AuthError::Timeout)), "{result:?}");
}

/// Reads one HTTP request (headers, then `content-length` bytes) and returns its first line.
async fn read_request(socket: &mut TcpStream) -> String {
    let mut seen = Vec::new();
    let mut chunk = [0u8; 8192];
    loop {
        let n = socket.read(&mut chunk).await.unwrap();
        assert!(n > 0, "the client hung up mid-request");
        seen.extend_from_slice(&chunk[..n]);
        let text = String::from_utf8_lossy(&seen);
        if let Some(end) = text.find("\r\n\r\n") {
            let length = text[..end]
                .lines()
                .find_map(|line| {
                    line.to_ascii_lowercase()
                        .strip_prefix("content-length: ")
                        .map(str::to_owned)
                })
                .map_or(0, |n| n.trim().parse::<usize>().unwrap());
            if seen.len() >= end + 4 + length {
                return text.lines().next().unwrap().to_owned();
            }
        }
    }
}

#[tokio::test]
async fn an_upload_whose_answer_is_lost_is_resent_with_the_same_id() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move {
        // The first send is stored but its answer never arrives.
        let (mut first, _) = listener.accept().await.unwrap();
        let sent = read_request(&mut first).await;
        drop(first);
        // The resend finds that id taken: the file is already there.
        let (mut second, _) = listener.accept().await.unwrap();
        let resent = read_request(&mut second).await;
        second
            .write_all(b"HTTP/1.1 409 Conflict\r\ncontent-length: 0\r\nconnection: close\r\n\r\n")
            .await
            .unwrap();
        (sent, resent)
    });
    let auth = Auth::new(&base).unwrap();
    let workspace = WorkspaceId::from_uuid(Uuid::now_v7());
    let issue = domain::IssueId::from_uuid(Uuid::now_v7());
    let id = tokio::time::timeout(
        Duration::from_secs(10),
        auth.upload(
            "token",
            workspace,
            protocol::AttachTo::Issue(issue),
            "a.txt",
            b"hello".to_vec(),
        ),
    )
    .await
    .unwrap()
    .unwrap();
    let (sent, resent) = server.await.unwrap();
    assert_eq!(sent, resent, "one id across sends");
    assert!(sent.contains(&format!("id={id}")), "{sent}");
}

async fn answer(socket: &mut TcpStream, body: &str) {
    let head = "HTTP/1.1 200 OK\r\ncontent-type: application/json";
    let length = body.len();
    let whole = format!("{head}\r\ncontent-length: {length}\r\n\r\n{body}");
    socket.write_all(whole.as_bytes()).await.unwrap();
}

/// Behind the browser a phone may cut an app off: its open connection dies and new ones fail.
#[tokio::test]
async fn sign_in_waits_until_the_server_can_be_reached_again() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let user = UserId::from_uuid(Uuid::now_v7());
    let server = tokio::spawn(async move {
        let (mut first, _) = listener.accept().await.unwrap();
        read_request(&mut first).await;
        let config =
            r#"{"provider":"google","authorize_url":"https://example.com/a","client_id":"c"}"#;
        answer(&mut first, config).await;
        // The code arrives over the kept connection, which dies; so do the next two.
        read_request(&mut first).await;
        drop(first);
        for _ in 0..2 {
            drop(listener.accept().await.unwrap());
        }
        let (mut last, _) = listener.accept().await.unwrap();
        let sent = read_request(&mut last).await;
        let tokens = format!(
            r#"{{"user":"{user}","access_token":"a","refresh_token":"r","access_expires_in":900}}"#
        );
        answer(&mut last, &tokens).await;
        read_request(&mut last).await;
        let me = format!(
            r#"{{"user":"{user}","name":"Aisha","email":"a@example.com","workspaces":[]}}"#
        );
        answer(&mut last, &me).await;
        sent
    });
    let auth = Auth::new(&base).unwrap();
    let open = |url: &str| {
        let url = Url::parse(url).unwrap();
        let query: HashMap<String, String> = url.query_pairs().into_owned().collect();
        let back = format!(
            "{}?code=c-1&state={}",
            query["redirect_uri"], query["state"]
        );
        tokio::spawn(async move { reqwest::get(back).await });
        Ok(())
    };
    let signed = auth.sign_in(Provider::Google, "Phone", open);
    let (tokens, me) = tokio::time::timeout(Duration::from_secs(20), signed)
        .await
        .unwrap()
        .unwrap();
    assert_eq!((tokens.user, me.name.as_str()), (user, "Aisha"));
    assert!(server.await.unwrap().starts_with("POST /auth/sign-in "));
}

/// The page a sign-in ends on shows at once that it goes on, long before the servers answered.
#[tokio::test]
async fn the_browser_shows_at_once_that_the_sign_in_goes_on() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let mut stream = TcpStream::connect(addr).await.unwrap();
    let request = format!("GET {CALLBACK} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n");
    stream.write_all(request.as_bytes()).await.unwrap();
    let (_, tell) = wait_for_callback(&listener, "s-1", Duration::from_secs(5), ANSWER_WITHIN)
        .await
        .unwrap();
    let mut seen = String::new();
    while !seen.contains("</main>") {
        let mut chunk = vec![0; 4096];
        let read = stream.read(&mut chunk).await.unwrap();
        assert!(read > 0, "{seen}");
        seen.push_str(&String::from_utf8_lossy(&chunk[..read]));
    }
    assert!(
        seen.contains("Signing you in") && !seen.contains("signed in"),
        "{seen}"
    );
    tell.send(signed("Aisha Khan")).unwrap();
    let mut rest = String::new();
    stream.read_to_string(&mut rest).await.unwrap();
    assert!(
        rest.contains("signed in, Aisha") && rest.contains("aisha@acme.studio"),
        "{rest}"
    );
}

#[test]
fn a_far_server_cannot_send_people_to_a_page_of_its_own() {
    let page = |server: &str, provider, url: &str| {
        let config = AuthConfig {
            provider,
            authorize_url: url.into(),
            client_id: "client-1".into(),
            available: Vec::new(),
            redirect: None,
            app_client_id: None,
            bound: true,
        };
        let page = Auth::new(server).unwrap().page(&config);
        page.map(String::from)
    };
    let far = "https://loomis.example.com";
    let google = "https://accounts.google.com/o/oauth2/v2/auth";
    assert_eq!(page(far, Provider::Google, google).unwrap(), google);
    let with_more = format!("{google}?code_challenge=mine&state=mine");
    assert_eq!(page(far, Provider::Google, &with_more).unwrap(), google);
    let microsoft = "https://login.microsoftonline.com/common/oauth2/v2.0/authorize";
    assert!(page(far, Provider::Microsoft, microsoft).is_ok());
    assert!(
        page(
            far,
            Provider::GitHub,
            "https://github.com/login/oauth/authorize"
        )
        .is_ok()
    );
    for other in [
        "https://evil.example.com/o/oauth2/v2/auth",
        "https://accounts.google.com.evil.example.com/o/oauth2/v2/auth",
        "https://accounts.google.com@evil.example.com/",
        "https://accounts.google.com:8443/",
        "http://accounts.google.com/o/oauth2/v2/auth",
        microsoft,
    ] {
        let refused = page(far, Provider::Google, other);
        assert!(
            matches!(refused, Err(AuthError::WrongPage("Google"))),
            "{other}"
        );
    }
    let near = "http://127.0.0.1:9000/authorize";
    assert_eq!(
        page("http://127.0.0.1:8080", Provider::Google, near).unwrap(),
        near
    );
}

#[test]
fn a_secret_is_meant_for_one_server() {
    let meant = |server: &str| Auth::new(server).unwrap().meant("seed-1", "number-1");
    let one = meant("https://loomis.example.com");
    assert!(
        one.starts_with(MEANT) && (43..=128).contains(&one.len()),
        "{one}"
    );
    assert_eq!(one, meant("https://LOOMIS.example.com:443/team/"));
    assert_ne!(one, meant("https://loomis.example.com:8443"));
    assert_ne!(one, meant("https://evil.example.com"));
}
