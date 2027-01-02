//! GitHub on the phone: signing in, connecting repositories, linking tasks. GitHub itself is a
//! stand-in on this computer.
use std::{
    io::{BufRead as _, BufReader, Read as _},
    net::TcpListener,
};

use super::{tasks::phone, tasks::task, *};

type Heard = Arc<Mutex<Vec<String>>>;

/// What the stand-in answers: a status and a body.
fn said(asked: &str, token: &str) -> (u16, Value) {
    if asked.starts_with("POST /login/device/code") {
        let code = json!({"device_code": "d", "user_code": "ABCD-1234", "interval": 1,
            "verification_uri": "https://github.com/login/device", "expires_in": 900});
        return (200, code);
    }
    if asked.starts_with("POST /login/oauth/access_token") {
        return (200, json!({"access_token": "good"}));
    }
    if token != "Bearer good" {
        return (401, Value::Null);
    }
    let path = asked.split(' ').take(2).collect::<Vec<_>>().join(" ");
    match path.split('?').next().unwrap() {
        "GET /user/repos" => (
            200,
            json!([
                {"full_name": "acme/web", "private": true, "description": "The site", "permissions": {"admin": true}},
                {"full_name": "acme/theirs", "permissions": {"admin": false}},
                {"full_name": "acme/shy", "permissions": {"admin": true}},
            ]),
        ),
        "POST /repos/acme/web/hooks" | "POST /repos/acme/web/git/refs" => (201, json!({})),
        "GET /repos/acme/web/hooks" => (200, json!([{"id": 7, "config": {"url": "none"}}])),
        "GET /repos/acme/web" => (200, json!({"default_branch": "main"})),
        "GET /repos/acme/web/pulls" => (
            200,
            json!([
                {"number": 48, "title": "Add login", "state": "open"},
                {"number": 47, "title": "Fix menu", "state": "closed", "merged_at": "2026-12-01"},
            ]),
        ),
        "GET /repos/acme/web/pulls/50" => (
            200,
            json!({"number": 50, "title": "Trim the email", "state": "open", "draft": true}),
        ),
        "GET /repos/acme/web/branches" => (200, json!([{"name": "main"}])),
        "GET /repos/acme/web/git/ref/heads/main" => (200, json!({"object": {"sha": "abc"}})),
        _ => (404, Value::Null),
    }
}

fn stand_in() -> (GitHub, Heard) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}/", listener.local_addr().unwrap());
    let heard = Heard::default();
    let kept = Arc::clone(&heard);
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut read = BufReader::new(stream.try_clone().unwrap());
            let (mut asked, mut token, mut long) = (String::new(), String::new(), 0);
            read.read_line(&mut asked).unwrap();
            loop {
                let mut line = String::new();
                read.read_line(&mut line).unwrap();
                let Some((name, value)) = line.trim().split_once(": ") else {
                    break;
                };
                match name.to_ascii_lowercase().as_str() {
                    "content-length" => long = value.parse().unwrap(),
                    "authorization" => value.clone_into(&mut token),
                    _ => {}
                }
            }
            let mut body = vec![0; long];
            read.read_exact(&mut body).unwrap();
            let (status, answer) = said(&asked, &token);
            let line = format!("{} {}", asked.trim(), String::from_utf8_lossy(&body));
            kept.lock().unwrap().push(line);
            let answer = answer.to_string();
            let top = format!(
                "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                answer.len()
            );
            stream.write_all((top + &answer).as_bytes()).unwrap();
        }
    });
    (GitHub::with_bases(&base, &base).unwrap(), heard)
}

fn git<'a>(event: &'a Value, list: &str) -> Vec<&'a str> {
    let lines = event[list].as_array().into_iter().flatten();
    lines
        .map(|line| line["external"].as_str().unwrap())
        .collect()
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_task_and_a_project_on_github(pool: PgPool) {
    let (workspace, owner) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let ben = member(&pool, workspace, "ben", "member").await;
    let gus = member(&pool, workspace, "gus", "guest").await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let app = server::OidcProvider::github("gh-client".into(), None, None);
    let forever = std::future::pending();
    tokio::spawn(server::serve(
        listener,
        pool.clone(),
        Some(app),
        None,
        None,
        forever,
    ));
    let (_, adas) = session(&pool, owner).await;
    let (_, bens) = session(&pool, ben).await;
    let (_, guss) = session(&pool, gus).await;
    let proxy = common::Proxy::start(address).await;
    let here = format!("http://{}", proxy.addr);
    // The same place by a name that GitHub could reach, as far as Loomis can tell.
    let server = format!("http://127.1:{}", address.port());
    tokio::task::spawn_blocking(move || {
        let no = |device: &Device, call: &Value, why: &str| assert_eq!(device.call(call)["error"], why, "{call}");
        let refused = "You're not allowed to do that here.";
        let (github, heard) = stand_in();
        let ada = phone(&server, workspace, owner, &adas);
        ada.app.use_github(github);
        let made = json!({"t": "CreateProject", "name": "Website", "color": "#5E6AD2"});
        let project = ada.ok(&made)["value"].clone();
        for (user, role) in [(ben, "Member"), (gus, "Viewer")] {
            ada.ok(&json!({"t": "SetProjectRole", "project": project, "user": user, "role": role}));
        }
        let login = task(&ada, &project, "Fix login");
        let watch = json!({"t": "Watch", "screens": [{"t": "TaskGit", "id": login}, {"t": "GitHub", "id": project}]});
        ada.ok(&watch);
        let ben = phone(&here, workspace, ben, &bens);
        // Never the real one, from any phone here.
        ben.app.use_github(stand_in().0);
        let gus = phone(&here, workspace, gus, &guss);
        gus.app.use_github(stand_in().0);
        ben.ok(&watch);
        gus.ok(&watch);

        // Nothing to ask GitHub with, before someone signs in there.
        assert_eq!(ada.ok(&json!({"t": "GitHubAccount"}))["value"], false);
        let connect = json!({"t": "ConnectRepo", "project": project, "name": "acme/web"});
        no(&ada, &connect, "Connect GitHub first.");
        no(&ada, &json!({"t": "GitHubWait"}), "Connect GitHub first.");
        let code = ada.ok(&json!({"t": "GitHubSignIn"}))["value"].clone();
        assert_eq!(code, json!({"code": "ABCD-1234", "page": "https://github.com/login/device"}));
        ada.ok(&json!({"t": "GitHubWait"}));
        let key = |server: &str| format!("Loomis:github@{server}");
        assert_eq!(ada.phone.secret(&key(&server)).unwrap().as_deref(), Some("good"));
        ben.phone.keep(&key(&here), Some("good"));
        assert_eq!(ada.ok(&json!({"t": "GitHubAccount"}))["value"], true);

        // A lead connects a repository, and the webhook goes to its address.
        let repos = json!({"t": "GitHubRepos", "project": project});
        no(&ben, &repos, refused);
        no(&gus, &connect, refused);
        let found = ada.ok(&repos)["value"].clone();
        assert_eq!((&found[0]["admin"], &found[1]["admin"]), (&json!(true), &json!(false)));
        no(&ada, &json!({"t": "ConnectRepo", "project": project, "name": "web"}), "Type it as owner/name, such as acme/website.");
        ada.ok(&connect);
        no(&ada, &connect, "acme/web is connected already.");
        let seen = ben.phone.sees("the repository", |e| e["t"] == "GitHub" && !e["repos"].as_array().unwrap().is_empty());
        assert_eq!((&seen["repos"][0]["name"], &seen["canConnect"]), (&json!("acme/web"), &json!(false)));
        let repo = seen["repos"][0]["id"].clone();
        let hook = heard.lock().unwrap().iter().find(|line| line.starts_with("POST /repos/acme/web/hooks")).cloned().unwrap();
        assert!(hook.contains(&format!("{server}/github/{}", repo.as_str().unwrap())), "{hook}");

        // A member links what is there, by hand or by its address, and makes a branch.
        ben.phone.sees("where a branch goes", |e| {
            e["t"] == "TaskGit" && e["repos"][0]["name"] == "acme/web" && e["branch"] == "web-1-fix-login" && e["canLink"] == true
        });
        let address = |text: &str| json!({"t": "LinkAddress", "task": login, "address": text});
        no(&ben, &address("hello"), "That is not the address of a pull request, branch or commit on GitHub.");
        no(&ben, &address("https://github.com/acme/other/pull/3"), "acme/other is not connected to this project.");
        assert_eq!(ben.ok(&address("https://github.com/acme/web/pull/3"))["undo"], true);
        ben.ok(&address("https://github.com/acme/web/pull/50"));
        let find = json!({"t": "FindGit", "task": login});
        let found = ben.ok(&find)["value"].clone();
        assert_eq!((&found[0]["title"], &found[1]["state"], &found[2]["kind"]), (&json!("Add login"), &json!("Merged"), &json!("Branch")));
        let link = json!({"t": "LinkGit", "task": login, "found": found[0]});
        ben.ok(&link);
        no(&ben, &link, "That is linked already.");
        let branch = json!({"t": "MakeBranch", "task": login, "repo": repo});
        assert_eq!(ben.ok(&branch)["value"], "web-1-fix-login");
        let seen = gus.phone.sees("four links", |e| e["t"] == "TaskGit" && git(e, "links").len() == 4);
        assert_eq!(seen["canLink"], false);
        assert_eq!(git(&seen, "links")[3], "web-1-fix-login");
        let draft = seen["links"].as_array().unwrap().iter().find(|line| line["external"] == "50").unwrap();
        assert_eq!((&draft["title"], &draft["state"], &draft["key"]), (&json!("Trim the email"), &json!("Draft"), &json!("WEB-1")));
        let unlink = json!({"t": "UnlinkGit", "task": login, "id": draft["id"]});
        for call in [&find, &link, &branch, &unlink, &address("https://github.com/acme/web/pull/3")] {
            no(&gus, call, refused);
        }
        assert_eq!(ben.ok(&unlink)["undo"], true);
        ada.phone.sees("three are left", |e| e["t"] == "GitHub" && git(e, "lines").len() == 3);

        // Disconnected at once; what is linked stays.
        let disconnect = json!({"t": "DisconnectRepo", "id": repo});
        no(&ben, &disconnect, refused);
        assert_eq!(ada.ok(&disconnect)["value"], Value::Null);
        ben.phone.sees("no repository", |e| {
            e["t"] == "GitHub" && e["repos"].as_array().unwrap().is_empty() && git(e, "lines").len() == 3
        });
        no(&ben, &branch, "Somebody disconnected that repository.");

        // Ben's server is one GitHub could never reach.
        ada.ok(&json!({"t": "SetProjectRole", "project": project, "user": ben_id(&ben), "role": "Lead"}));
        ben.phone.sees("a lead", |e| e["t"] == "GitHub" && e["canConnect"] == true);
        assert!(ben.call(&connect)["error"].as_str().unwrap().starts_with("GitHub cannot reach this Loomis server"));
        // Without the server nothing is put on GitHub.
        proxy.refuse(true);
        proxy.cut();
        ben.phone.sees("no connection", |e| e["link"] == "Offline");
        no(&ben, &connect, "You\u{2019}re offline. Try again when you are connected.");

        // A sign-in that GitHub took back is forgotten, and so is one when its owner signs out.
        ben.phone.keep(&key(&here), Some("old"));
        assert!(ben.call(&repos)["error"].is_string());
        assert_eq!(ben.ok(&json!({"t": "GitHubAccount"}))["value"], false);
        ada.ok(&json!({"t": "SignOut"}));
        assert_eq!(ada.phone.kept(), [OFFLINE_KEY]);
        for device in [ada, ben, gus] {
            std::fs::remove_dir_all(&device.dir).ok();
        }
    })
    .await
    .unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_webhook_only_follows_a_repository_that_the_server_has(pool: PgPool) {
    let (workspace, owner) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let (second, _) = bootstrap(&pool, "ada@example.com", "beta", "Beta")
        .await
        .unwrap();
    let address = start(pool.clone()).await;
    let proxy = common::Proxy::start(address).await;
    let server = format!("http://127.1:{}", proxy.addr.port());
    let (_, adas) = session(&pool, owner).await;
    let asking = tokio::runtime::Handle::current();
    tokio::task::spawn_blocking(move || {
        let (github, heard) = stand_in();
        let ada = phone(&server, workspace, owner, &adas);
        ada.app.use_github(github);
        ada.phone.keep(&format!("Loomis:github@{server}"), Some("good"));
        let made = json!({"t": "CreateProject", "name": "Website", "color": "#5E6AD2"});
        let project = ada.ok(&made)["value"].clone();
        ada.ok(&json!({"t": "Watch", "screens": [{"t": "GitHub", "id": project}]}));
        let hooks = |name: &str| {
            let line = format!("POST /repos/{name}/hooks");
            heard.lock().unwrap().iter().filter(|heard| heard.starts_with(&line)).count()
        };
        let rows = |name: &str| {
            let count = sqlx::query_scalar::<_, i64>("SELECT count(*) FROM github_repos WHERE full_name = $1").bind(name.to_owned());
            asking.block_on(count.fetch_one(&pool)).unwrap()
        };
        let connect = |name: &str| json!({"t": "ConnectRepo", "project": project, "name": name});

        // The server has the repository, and then GitHub the webhook.
        ada.ok(&connect("acme/web"));
        assert_eq!((rows("acme/web"), hooks("acme/web")), (1, 1));

        // Connected, but GitHub took no webhook: said so, and only that is tried again.
        for tries in 1..=2 {
            let said = ada.call(&connect("acme/shy"))["error"].as_str().unwrap().to_owned();
            assert!(said.starts_with("acme/shy is connected, but its webhook on GitHub is missing."), "{said}");
            assert_eq!((rows("acme/shy"), hooks("acme/shy")), (1, tries));
        }
        let found = ada.ok(&json!({"t": "GitHubRepos", "project": project}))["value"].clone();
        assert_eq!((&found[0]["connected"], &found[2]["connected"]), (&json!(true), &json!(false)));

        // A colleague was first, which this phone has not heard: refused, and nothing on GitHub.
        let taken = sqlx::query("INSERT INTO github_repos (id, workspace_id, project_id, full_name, secret, created_by) SELECT gen_random_uuid(), workspace_id, project_id, 'acme/taken', secret, created_by FROM github_repos WHERE full_name = 'acme/web'");
        asking.block_on(taken.execute(&pool)).unwrap();
        assert_eq!(ada.call(&connect("acme/taken"))["error"], "The server did not connect acme/taken. Nothing was added on GitHub.");
        assert_eq!(hooks("acme/taken"), 0);

        // Gone to another workspace before the server had it: no webhook either.
        proxy.swallow(true);
        ada.app.call(9_999, connect("acme/late").to_string().as_bytes());
        ada.phone.sees("it waiting", |e| e["waiting"] == 1);
        ada.ok(&json!({"t": "SwitchWorkspace", "id": second}));
        let said = ada.phone.said.lock().unwrap().0.remove(&9_999).unwrap();
        assert!(said["error"].as_str().unwrap().starts_with("You left before acme/late got its webhook"), "{said}");
        assert_eq!((rows("acme/late"), hooks("acme/late")), (0, 0));
        std::fs::remove_dir_all(&ada.dir).ok();
    })
    .await
    .unwrap();
}

/// Who is signed in on `device`.
fn ben_id(device: &Device) -> Value {
    device
        .phone
        .sees("who it is", |e| e["t"] == "Session" && e["me"].is_object())["me"]["id"]
        .clone()
}
