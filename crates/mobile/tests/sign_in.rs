//! Which way a phone signs in: Google's sheet over the app where it can be shown, else the browser.
#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "integration-test helpers; clippy only exempts #[test] fns"
)]
use std::{
    collections::HashMap,
    io::{Read as _, Write as _},
    net::TcpListener,
    path::PathBuf,
    sync::{Arc, Condvar, Mutex},
    time::Duration,
};

use loomis::{App, GoogleSheet, Host, NoAnswer};
use serde_json::{Value, json};
use uuid::Uuid;

const WAIT: Duration = Duration::from_secs(10);

/// A phone whose person does `sheet` when Google's sheet is asked for.
struct Phone {
    /// The browser opens, and nobody signs in there.
    opens: bool,
    sheet: fn() -> GoogleSheet,
    /// What the sheet was asked with, and what the browser was sent to.
    asked: Mutex<Vec<(String, String)>>,
    browsed: Mutex<Vec<String>>,
    replies: Mutex<HashMap<i64, Value>>,
    news: Condvar,
}

impl Host for Phone {
    fn reply(&self, id: i64, reply: &[u8]) {
        let reply = serde_json::from_slice(reply).unwrap();
        self.replies.lock().unwrap().insert(id, reply);
        self.news.notify_all();
    }

    fn event(&self, _: &[u8]) {}

    fn browse(&self, url: &str) -> bool {
        self.browsed.lock().unwrap().push(url.into());
        self.news.notify_all();
        self.opens
    }

    fn google_sheet(&self, client_id: &str, nonce: &str) -> GoogleSheet {
        let asked = (client_id.into(), nonce.into());
        self.asked.lock().unwrap().push(asked);
        (self.sheet)()
    }

    fn secret(&self, _: &str) -> Result<Option<String>, NoAnswer> {
        Ok(None)
    }

    fn keep(&self, _: &str, _: Option<&str>) -> bool {
        true
    }
}

/// Answers a request line, such as `POST /auth/google`, with a status and JSON; else with 404.
type Answers = Vec<(&'static str, u16, Value)>;

/// A server that only knows `answers`, and every request it got.
fn serve(answers: Answers) -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&seen);
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut request = Vec::new();
            let mut chunk = [0; 4096];
            loop {
                let read = stream.read(&mut chunk).unwrap_or(0);
                request.extend_from_slice(&chunk[..read]);
                let text = String::from_utf8_lossy(&request);
                let whole = text.split_once("\r\n\r\n").is_some_and(|(head, body)| {
                    let length = head.lines().find_map(|line| {
                        let line = line.to_ascii_lowercase();
                        line.strip_prefix("content-length: ")?.parse().ok()
                    });
                    body.len() >= length.unwrap_or(0)
                });
                if whole || read == 0 {
                    break;
                }
            }
            let request = String::from_utf8_lossy(&request).into_owned();
            let answer = answers
                .iter()
                .find(|(line, ..)| request.starts_with(&format!("{line} ")));
            let (status, body) = answer.map_or((404, Value::Null), |(_, s, b)| (*s, b.clone()));
            let body = body.to_string();
            let head = "content-type: application/json\r\nconnection: close";
            let length = body.len();
            log.lock().unwrap().push(request);
            let _ = write!(
                stream,
                "HTTP/1.1 {status} X\r\n{head}\r\ncontent-length: {length}\r\n\r\n{body}"
            );
        }
    });
    (address, seen)
}

fn config(provider: &str, app: Option<&str>) -> Value {
    json!({
        "provider": provider, "authorize_url": "https://example.com/authorize",
        "client_id": "browser", "available": ["google", "github"], "app_client_id": app,
        "bound": true,
    })
}

fn google(app: Option<&str>, signed: u16) -> Answers {
    let user = Uuid::now_v7();
    vec![
        (
            "GET /auth/config?provider=google",
            200,
            config("google", app),
        ),
        (
            "GET /auth/config?provider=github",
            200,
            config("github", None),
        ),
        (
            "POST /auth/google/number",
            200,
            json!({"nonce": "number-1"}),
        ),
        (
            "POST /auth/google",
            signed,
            json!({"user": user, "access_token": "a", "refresh_token": "r", "access_expires_in": 900}),
        ),
        (
            "GET /auth/me",
            200,
            json!({"user": user, "name": "Ada", "email": "ada@example.com", "workspaces": [
                {"id": Uuid::now_v7(), "name": "Acme", "slug": "acme", "role": "Owner"},
            ]}),
        ),
    ]
}

struct Tried {
    error: Option<String>,
    asked: Vec<(String, String)>,
    browsed: Vec<String>,
    seen: Vec<String>,
    dir: PathBuf,
}

impl Drop for Tried {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn sign_in(provider: &str, answers: Answers, sheet: fn() -> GoogleSheet) -> Tried {
    let (server, seen) = serve(answers);
    let phone = Arc::new(Phone {
        opens: false,
        sheet,
        asked: Mutex::default(),
        browsed: Mutex::default(),
        replies: Mutex::default(),
        news: Condvar::new(),
    });
    let dir = std::env::temp_dir().join(format!("loomis-sign-in-{}", Uuid::now_v7()));
    let host: Arc<dyn Host> = Arc::<Phone>::clone(&phone);
    let app = App::open(dir.clone(), "Pixel".into(), host).unwrap();
    let call = json!({"t": "SignIn", "server": server, "provider": provider});
    app.call(1, call.to_string().as_bytes());
    let replies = phone.replies.lock().unwrap();
    let (mut replies, waited) = phone
        .news
        .wait_timeout_while(replies, WAIT, |replies| !replies.contains_key(&1))
        .unwrap();
    assert!(!waited.timed_out(), "no answer to the sign-in");
    let reply = replies.remove(&1).unwrap();
    Tried {
        error: reply["error"].as_str().map(Into::into),
        asked: phone.asked.lock().unwrap().clone(),
        browsed: phone.browsed.lock().unwrap().clone(),
        seen: seen.lock().unwrap().clone(),
        dir,
    }
}

#[test]
fn googles_sheet_signs_in_without_a_browser() {
    let statement = || GoogleSheet::Statement("google-says-ada".into());
    let tried = sign_in("google", google(Some("app-1"), 200), statement);
    assert_eq!(tried.error, None);
    let [(client, nonce)] = &tried.asked[..] else {
        panic!("{:?}", tried.asked);
    };
    assert_eq!(client, "app-1");
    // Not the number as it came: that one may be another server's.
    assert!(nonce.starts_with("loomis-2."), "{nonce}");
    assert!(tried.browsed.is_empty(), "{:?}", tried.browsed);
    let sent = tried
        .seen
        .iter()
        .find(|r| r.starts_with("POST /auth/google "));
    let sent = sent.unwrap();
    assert!(sent.contains("google-says-ada"), "{sent}");
    assert!(sent.contains(r#""device_name":"Pixel""#), "{sent}");
    assert!(sent.contains(r#""number":"number-1""#), "{sent}");
}

#[test]
fn a_closed_sheet_ends_the_sign_in_and_opens_nothing_else() {
    let tried = sign_in("google", google(Some("app-1"), 200), || GoogleSheet::Closed);
    assert_eq!(tried.error.as_deref(), Some("Sign-in canceled."));
    assert!(tried.browsed.is_empty(), "{:?}", tried.browsed);
}

#[test]
fn a_refused_account_is_not_sent_on_to_the_browser() {
    let statement = || GoogleSheet::Statement("google-says-bob".into());
    let tried = sign_in("google", google(Some("app-1"), 403), statement);
    let error = tried.error.as_deref().unwrap();
    assert!(error.contains("not in Loomis yet"), "{error}");
    assert!(tried.browsed.is_empty(), "{:?}", tried.browsed);
}

#[test]
fn without_the_sheet_google_opens_in_the_browser() {
    let to = "https://example.com/authorize?client_id=browser&";
    let tried = sign_in("google", google(Some("app-1"), 200), || {
        GoogleSheet::Unavailable
    });
    assert_eq!(tried.asked.len(), 1);
    assert!(tried.browsed[0].starts_with(to), "{:?}", tried.browsed);

    // An older server, or one without the setting.
    let tried = sign_in("google", google(None, 200), || GoogleSheet::Closed);
    assert!(tried.asked.is_empty(), "{:?}", tried.asked);
    assert!(tried.browsed[0].starts_with(to), "{:?}", tried.browsed);

    let tried = sign_in("github", google(Some("app-1"), 200), || GoogleSheet::Closed);
    assert!(tried.asked.is_empty(), "{:?}", tried.asked);
    assert!(tried.browsed[0].starts_with(to), "{:?}", tried.browsed);
}

/// The app can be drawn anew while the browser is open, which leaves the first try behind.
#[test]
fn another_try_takes_the_place_of_the_one_before_it() {
    let (server, _) = serve(google(None, 200));
    let phone = Arc::new(Phone {
        opens: true,
        sheet: || GoogleSheet::Unavailable,
        asked: Mutex::default(),
        browsed: Mutex::default(),
        replies: Mutex::default(),
        news: Condvar::new(),
    });
    let dir = std::env::temp_dir().join(format!("loomis-sign-in-{}", Uuid::now_v7()));
    let host: Arc<dyn Host> = Arc::<Phone>::clone(&phone);
    let app = App::open(dir.clone(), "Pixel".into(), host).unwrap();
    let call = json!({"t": "SignIn", "server": server, "provider": "github"}).to_string();
    for id in [1, 2] {
        app.call(id, call.as_bytes());
        let browsed = phone.browsed.lock().unwrap();
        let tries = usize::try_from(id).unwrap();
        let waited = phone
            .news
            .wait_timeout_while(browsed, WAIT, |browsed| browsed.len() < tries)
            .unwrap()
            .1;
        assert!(!waited.timed_out(), "try {id} opened no browser");
    }
    let replies = phone.replies.lock().unwrap();
    assert_eq!(replies[&1]["error"], "Sign-in canceled.");
    assert!(!replies.contains_key(&2), "{replies:?}");
    drop(replies);
    drop(app);
    let _ = std::fs::remove_dir_all(&dir);
}
