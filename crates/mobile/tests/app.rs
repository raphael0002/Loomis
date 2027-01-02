//! The phone core against a real server: JSON in, JSON out, as Kotlin uses it.
#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "integration-test helpers; clippy only exempts #[test] fns"
)]

#[path = "../../client/tests/common/mod.rs"]
mod common;

#[path = "app/calls.rs"]
mod calls;
#[path = "app/channels.rs"]
mod channels;
#[path = "app/chat.rs"]
mod chat;
#[path = "app/documents.rs"]
mod documents;
#[path = "app/entry.rs"]
mod entry;
#[path = "app/github.rs"]
mod github;
#[path = "app/listing.rs"]
mod listing;
#[path = "app/money.rs"]
mod money;
#[path = "app/notices.rs"]
mod notices;
#[path = "app/pictures.rs"]
mod pictures;
#[path = "app/plans.rs"]
mod plans;
#[path = "app/project.rs"]
mod project;
#[path = "app/push.rs"]
mod push;
#[path = "app/safe.rs"]
mod safe;
#[path = "app/schedule.rs"]
mod schedule;
#[path = "app/settings.rs"]
mod settings;
#[path = "app/sprints.rs"]
mod sprints;
#[path = "app/subscriptions.rs"]
mod subscriptions;
#[path = "app/tasks.rs"]
mod tasks;
#[path = "app/team.rs"]
mod team;
#[path = "app/triage.rs"]
mod triage;
#[path = "app/updates.rs"]
mod updates;
#[path = "app/voice.rs"]
mod voice;
#[path = "app/work.rs"]
mod work;

use std::{
    collections::HashMap,
    io::Write as _,
    path::PathBuf,
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use client::{GitHub, LastSession, cache_path};
use common::{TempCache, engine, member, session, start, wait_for};
use domain::{IssueId, UserId, WorkspaceId};
use loomis::{App, Host, NoAnswer};
use protocol::{IssuePatch, Op};
use serde_json::{Value, json};
use server::bootstrap;
use sqlx::PgPool;
use uuid::Uuid;

const WAIT: Duration = Duration::from_secs(10);
/// What opens the offline copies: it stays when someone signs out, and says nothing of them.
const OFFLINE_KEY: &str = "Loomis:offline:default";

#[derive(Default)]
struct Phone {
    /// The safe does not open for the key of the offline copy.
    shut: AtomicBool,
    said: Mutex<(HashMap<i64, Value>, Vec<Value>)>,
    news: Condvar,
    secrets: Mutex<HashMap<String, String>>,
}

impl Host for Phone {
    fn reply(&self, id: i64, reply: &[u8]) {
        let reply = serde_json::from_slice(reply).unwrap();
        self.said.lock().unwrap().0.insert(id, reply);
        self.news.notify_all();
    }

    fn event(&self, event: &[u8]) {
        // Real messages for the Kotlin test, which reads every line.
        if let Ok(path) = std::env::var("LOOMIS_SAMPLES") {
            let mut file = std::fs::File::options()
                .append(true)
                .create(true)
                .open(path)
                .unwrap();
            file.write_all(&[event, b"\n"].concat()).unwrap();
        }
        let event = serde_json::from_slice(event).unwrap();
        self.said.lock().unwrap().1.push(event);
        self.news.notify_all();
    }

    fn browse(&self, _: &str) -> bool {
        false
    }

    fn secret(&self, key: &str) -> Result<Option<String>, NoAnswer> {
        if self.shut.load(Ordering::Relaxed) && key.contains("offline:") {
            return Err(NoAnswer);
        }
        Ok(self.secrets.lock().unwrap().get(key).cloned())
    }

    fn keep(&self, key: &str, value: Option<&str>) -> bool {
        let mut secrets = self.secrets.lock().unwrap();
        match value {
            Some(value) => secrets.insert(key.into(), value.into()),
            None => secrets.remove(key),
        };
        true
    }
}

impl Phone {
    /// The names of what the safe holds.
    fn kept(&self) -> Vec<String> {
        self.secrets.lock().unwrap().keys().cloned().collect()
    }

    /// The newest event for which `holds`, waiting for it.
    fn sees(&self, what: &str, holds: impl Fn(&Value) -> bool) -> Value {
        let until = Instant::now() + WAIT;
        let mut said = self.said.lock().unwrap();
        loop {
            if let Some(event) = said.1.iter().rev().find(|event| holds(event)) {
                return event.clone();
            }
            let left = until.saturating_duration_since(Instant::now());
            assert!(!left.is_zero(), "never saw {what}: {:#?}", said.1.last());
            said = self.news.wait_timeout(said, left).unwrap().0;
        }
    }

    fn forget(&self) {
        self.said.lock().unwrap().1.clear();
    }
}

struct Device {
    app: App,
    phone: Arc<Phone>,
    dir: PathBuf,
    calls: Mutex<i64>,
}

impl Device {
    /// A phone someone signed in on before.
    fn signed_in(server: &str, workspace: WorkspaceId, user: UserId, refresh: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("loomis-phone-{}", Uuid::now_v7()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("server"), server).unwrap();
        let last = LastSession {
            workspace,
            user,
            workspace_name: "Acme".into(),
            user_name: "Ada".into(),
        };
        last.save(&dir).unwrap();
        let phone = Arc::new(Phone::default());
        phone.keep(&format!("Loomis:default@{server}"), Some(refresh));
        let host: Arc<dyn Host> = Arc::<Phone>::clone(&phone);
        Self {
            app: App::open(dir.clone(), "Test phone".into(), host).unwrap(),
            phone,
            dir,
            calls: Mutex::new(0),
        }
    }

    fn call(&self, call: &Value) -> Value {
        let id = {
            let mut calls = self.calls.lock().unwrap();
            *calls += 1;
            *calls
        };
        self.app.call(id, call.to_string().as_bytes());
        let until = Instant::now() + WAIT;
        let mut said = self.phone.said.lock().unwrap();
        loop {
            if let Some(reply) = said.0.remove(&id) {
                return reply;
            }
            let left = until.saturating_duration_since(Instant::now());
            assert!(!left.is_zero(), "no reply to {call}");
            said = self.phone.news.wait_timeout(said, left).unwrap().0;
        }
    }

    fn ok(&self, call: &Value) -> Value {
        let reply = self.call(call);
        assert_eq!(reply["error"], Value::Null, "{call}");
        reply
    }
}

fn tasks(event: &Value) -> Vec<&Value> {
    let columns = event["columns"].as_array().into_iter().flatten();
    columns
        .flat_map(|column| column["tasks"].as_array().into_iter().flatten())
        .collect()
}

fn titled<'a>(event: &'a Value, title: &str) -> Option<&'a Value> {
    tasks(event).into_iter().find(|task| task["title"] == title)
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_phone_and_a_desktop_see_each_others_changes(pool: PgPool) {
    let (workspace, owner) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let address = start(pool.clone()).await;
    let (_, refresh) = session(&pool, owner).await;
    let server = format!("http://{address}");
    let (token, _) = session(&pool, owner).await;
    let cache = TempCache::new();
    let desktop = engine(address, workspace, owner, &token, &cache);

    let device = tokio::task::spawn_blocking(move || {
        let device = Device::signed_in(&server, workspace, owner, &refresh);
        device.phone.sees("the workspace", |e| {
            e["link"] == "Online" && e["loaded"] == true
        });

        let reply =
            device.ok(&json!({"t": "CreateProject", "name": "Website", "color": "#5E6AD2"}));
        let project = reply["value"].as_str().unwrap().to_owned();
        let watched = json!([{"t": "Project", "id": project}, {"t": "Tasks"}, {"t": "Home"},
            {"t": "Projects"}, {"t": "Inbox"}, {"t": "Time"}, {"t": "Compose"}]);
        device.ok(&json!({"t": "Watch", "screens": watched}));
        let me = device.phone.sees("the session", |e| e["t"] == "Session")["me"]["id"].clone();
        let task = device.ok(
            &json!({"t": "CreateTask", "project": project, "title": "Fix login",
            "priority": "High", "assignee": me, "due": 20_000}),
        );
        device.phone.sees("its number", |e| {
            titled(e, "Fix login").is_some_and(|t| t["key"].as_str().unwrap().ends_with("-1"))
        });
        device.phone.sees("it on Tasks", |e| {
            e["t"] == "Tasks" && e["groups"][0]["group"] == "Overdue"
        });
        // The same work as a board, whatever the statuses of its projects are called.
        device.phone.sees("its columns", |e| {
            e["t"] == "Tasks" && {
                let stages = e["stages"].as_array().unwrap();
                let names: Vec<_> = stages.iter().map(|s| s["name"].as_str().unwrap()).collect();
                names == ["Backlog", "To do", "In progress", "In review", "Done"]
                    && stages
                        .iter()
                        .all(|s| s["states"][0]["project"] == project.as_str())
                    && stages[3]["states"][0]["state"]["name"] == "In review"
            }
        });
        (device, task["value"].as_str().unwrap().to_owned(), project)
    });
    let (device, task, project) = device.await.unwrap();
    let id: IssueId = task.parse().unwrap();
    wait_for(&desktop, "the phone's task", |m| m.issue(id).is_some()).await;

    device.phone.forget();
    let renamed = Instant::now();
    desktop
        .mutate(Op::UpdateIssue {
            id,
            patch: IssuePatch {
                title: Some("Fix the login".into()),
                ..IssuePatch::default()
            },
        })
        .unwrap();
    tokio::task::spawn_blocking(move || {
        device.phone.sees("the desktop's change", |e| {
            titled(e, "Fix the login").is_some()
        });
        // The budget is 300 ms; a loaded test machine gets room.
        let took = renamed.elapsed();
        assert!(took < Duration::from_secs(1), "{took:?}");

        // Finishing it goes to a done status; Undo puts it back where it was.
        let watch = json!([{"t": "Project", "id": project}, {"t": "Task", "id": task}]);
        device.ok(&json!({"t": "Watch", "screens": watch}));
        assert_eq!(
            device.ok(&json!({"t": "ToggleDone", "id": task}))["undo"],
            true
        );
        let done = |e: &Value| e["t"] == "Task" && e["task"]["state"]["category"] == "Done";
        device.phone.sees("it done", done);
        device.phone.forget();
        device.ok(&json!({"t": "Undo"}));
        device
            .phone
            .sees("it open", |e| e["t"] == "Task" && !done(e));

        // A time goes with its day, and comes back with Undo.
        let due = |e: &Value| (e["task"]["due"].clone(), e["task"]["dueMinute"].clone());
        let at = json!({"t": "DueAt", "day": 40_000, "minute": 1_020});
        device.ok(&json!({"t": "EditTask", "id": task, "change": at}));
        device.phone.sees("the due time", |e| {
            e["t"] == "Task" && due(e) == (json!(40_000), json!(1_020))
        });
        device.phone.forget();
        device.ok(&json!({"t": "Undo"}));
        device.phone.sees("the day it had", |e| {
            e["t"] == "Task" && due(e) == (json!(20_000), Value::Null)
        });

        device.ok(&json!({"t": "Comment", "task": task, "body": "On it"}));
        device
            .phone
            .sees("the comment", |e| e["comments"][0]["body"] == "On it");
        device.ok(&json!({"t": "StartTimer", "task": task}));
        device
            .phone
            .sees("the timer", |e| e["task"]["timing"] == true);
        let today = domain::Day::from_ms(client::now_ms());
        device.ok(&json!({"t": "LogMinutes", "task": task, "minutes": 90, "day": today, "note": "pairing"}));
        device.phone.sees("the time", |e| e["loggedMinutes"] == 90);
        let hits = device.ok(&json!({"t": "Search", "query": "login"}));
        assert_eq!(hits["value"]["tasks"][0]["title"], "Fix the login");

        // Signing out leaves nothing of the account on the phone.
        device.ok(&json!({"t": "SignOut"}));
        device
            .phone
            .sees("signed out", |e| e["state"] == "SignedOut");
        assert_eq!(device.phone.kept(), [OFFLINE_KEY]);
        let left: Vec<_> = std::fs::read_dir(&device.dir).unwrap().flatten().collect();
        assert_eq!(left.len(), 1, "{left:?}");
        std::fs::remove_dir_all(&device.dir).unwrap();
    })
    .await
    .unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_guest_is_told_no_before_anything_is_sent(pool: PgPool) {
    let (workspace, owner) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let guest = member(&pool, workspace, "gus", "guest").await;
    let address = start(pool.clone()).await;
    let (token, _) = session(&pool, owner).await;
    let (_, refresh) = session(&pool, guest).await;
    let cache = TempCache::new();
    let desktop = engine(address, workspace, owner, &token, &cache);
    let server = format!("http://{address}");
    tokio::task::spawn_blocking(move || {
        let device = Device::signed_in(&server, workspace, guest, &refresh);
        device.phone.sees("the workspace", |e| {
            e["link"] == "Online" && e["loaded"] == true
        });
        let made = json!({"t": "CreateProject", "name": "Mine", "color": "#5E6AD2"});
        let reply = device.call(&made);
        assert_eq!(reply["error"], "You're not allowed to do that here.");
        device.ok(&json!({"t": "Watch", "screens": [{"t": "Projects"}, {"t": "Compose"}]}));
        let page = device.phone.sees("projects", |e| e["t"] == "Projects");
        assert_eq!(page["canCreate"], false);
        let nonsense = device.call(&json!({"t": "Nope"}));
        assert!(
            nonsense["error"]
                .as_str()
                .unwrap()
                .starts_with("Loomis did not understand")
        );
        std::fs::remove_dir_all(&device.dir).ok();
    })
    .await
    .unwrap();
    drop(desktop);
}

#[sqlx::test(migrations = "../../migrations")]
async fn switching_offline_goes_both_ways_and_sign_out_forgets_both(pool: PgPool) {
    let (first, owner) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let (second, same) = bootstrap(&pool, "ada@example.com", "beta", "Beta")
        .await
        .unwrap();
    assert_eq!(owner, same);
    let proxy = common::Proxy::start(start(pool.clone()).await).await;
    let (_, refresh) = session(&pool, owner).await;
    let server = format!("http://{}", proxy.addr);
    let device = tokio::task::spawn_blocking(move || {
        let device = Device::signed_in(&server, first, owner, &refresh);
        device.phone.sees("both workspaces", |e| {
            e["link"] == "Online" && e["loaded"] == true && e["workspaces"][1].is_object()
        });
        device.ok(&json!({"t": "Watch", "screens": [{"t": "Projects"}]}));
        device
    })
    .await
    .unwrap();
    let kept = |device: &Device| device.phone.secrets.lock().unwrap().clone();
    let before = kept(&device);

    proxy.refuse(true);
    proxy.cut();
    let device = tokio::task::spawn_blocking(move || {
        device
            .phone
            .sees("no connection", |e| e["link"] == "Offline");
        let made = json!({"t": "CreateProject", "name": "Website", "color": "#5E6AD2"});
        device.ok(&made);
        for (to, name) in [(second, "Beta"), (first, "Acme")] {
            device.phone.forget();
            device.ok(&json!({"t": "SwitchWorkspace", "id": to}));
            let session = device.phone.sees("the other workspace", |e| {
                e["workspaceName"] == name && e["workspace"] == json!(to)
            });
            assert_eq!(session["workspaces"].as_array().unwrap().len(), 2);
            // What was on screen is filled again without asking.
            device.phone.sees("projects", |e| e["t"] == "Projects");
        }
        device.phone.sees("the unsent project", |e| {
            e["t"] == "Projects" && e["projects"][0]["project"]["name"] == "Website"
        });
        device
    })
    .await
    .unwrap();
    // A switch leaves the sign-in alone.
    assert_eq!(before, kept(&device));

    proxy.refuse(false);
    let server = format!("http://{}", proxy.addr);
    tokio::task::spawn_blocking(move || {
        device.ok(&json!({"t": "Retry"}));
        device
            .phone
            .sees("it sent", |e| e["link"] == "Online" && e["waiting"] == 0);
        device.ok(&json!({"t": "SignOut"}));
        for workspace in [first, second] {
            assert!(!cache_path(&device.dir, &server, workspace, owner).exists());
        }
        assert_eq!(device.phone.kept(), [OFFLINE_KEY]);
        std::fs::remove_dir_all(&device.dir).unwrap();
    })
    .await
    .unwrap();
}

/// A workspace that is no longer in the list, because the person left it or no list came yet.
#[sqlx::test(migrations = "../../migrations")]
async fn sign_out_forgets_the_workspaces_that_are_not_in_the_list(pool: PgPool) {
    let (workspace, owner) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let address = start(pool.clone()).await;
    let (_, refresh) = session(&pool, owner).await;
    let server = format!("http://{address}");
    tokio::task::spawn_blocking(move || {
        let device = Device::signed_in(&server, workspace, owner, &refresh);
        let cache = |user| {
            let workspace = WorkspaceId::from_uuid(Uuid::now_v7());
            let path = cache_path(&device.dir, &server, workspace, user);
            let config = client::Config {
                server: "http://127.0.0.1:9".into(),
                workspace,
                user,
                token: String::new(),
            };
            let cache = client::Cache::open(&path).unwrap();
            drop(client::Engine::start(config, cache).unwrap());
            assert!(path.exists());
            path
        };
        let (left, theirs) = (cache(owner), cache(UserId::from_uuid(Uuid::now_v7())));
        device.phone.sees("the workspace", |e| {
            e["link"] == "Online" && e["loaded"] == true
        });
        device.ok(&json!({"t": "SignOut"}));
        assert!(!left.exists());
        assert!(theirs.exists());
        std::fs::remove_dir_all(&device.dir).unwrap();
    })
    .await
    .unwrap();
}

/// The link on the page of an invitation opens a workspace this phone has not heard of.
#[sqlx::test(migrations = "../../migrations")]
async fn a_workspace_joined_elsewhere_opens_at_once(pool: PgPool) {
    let (first, owner) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let proxy = common::Proxy::start(start(pool.clone()).await).await;
    let (_, refresh) = session(&pool, owner).await;
    let server = format!("http://{}", proxy.addr);
    let device = tokio::task::spawn_blocking(move || {
        let device = Device::signed_in(&server, first, owner, &refresh);
        device.phone.sees("the only workspace", |e| {
            e["link"] == "Online" && e["loaded"] == true
        });
        device
    })
    .await
    .unwrap();

    let (second, _) = bootstrap(&pool, "ada@example.com", "beta", "Beta")
        .await
        .unwrap();
    let device = tokio::task::spawn_blocking(move || {
        device.ok(&json!({"t": "SwitchWorkspace", "id": second}));
        device.phone.sees("the new workspace", |e| {
            e["workspaceName"] == "Beta" && e["workspaces"][1].is_object()
        });
        let unknown = device.call(&json!({"t": "SwitchWorkspace", "id": Uuid::now_v7()}));
        assert_eq!(unknown["error"], "You are not in that workspace.");
        device
    })
    .await
    .unwrap();

    proxy.refuse(true);
    proxy.cut();
    tokio::task::spawn_blocking(move || {
        let unknown = device.call(&json!({"t": "SwitchWorkspace", "id": Uuid::now_v7()}));
        let said = "Loomis could not look for that workspace. Check your connection and try again.";
        assert_eq!(unknown["error"], said);
        device.ok(&json!({"t": "SignOut"}));
        std::fs::remove_dir_all(&device.dir).unwrap();
    })
    .await
    .unwrap();
}

#[test]
fn a_new_phone_starts_with_the_hosted_server() {
    let dir = std::env::temp_dir().join(format!("loomis-phone-{}", Uuid::now_v7()));
    std::fs::create_dir_all(&dir).unwrap();
    let phone = Arc::new(Phone::default());
    let host: Arc<dyn Host> = Arc::<Phone>::clone(&phone);
    let app = App::open(dir.clone(), "Test phone".into(), host).unwrap();
    let out = phone.sees("signed out", |e| e["state"] == "SignedOut");
    assert_eq!(out["server"], client::HOSTED_SERVER);
    assert_eq!(out["hosted"], client::HOSTED_SERVER);
    drop(app);
    std::fs::remove_dir_all(dir).unwrap();
}
