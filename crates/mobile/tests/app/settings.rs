//! The settings: one's own, the workspace's, sign-in, devices, the audit log, chat apps, and
//! making a workspace.
use super::{tasks::phone, *};

const ADDRESS: &str = "https://hooks.slack.com/services/T1/B2/averysecretpart";

fn watch(of: &Device, screens: &[&str]) {
    of.phone.forget();
    let screens: Vec<_> = screens.iter().map(|name| json!({"t": name})).collect();
    // Shown again even when nothing changed since.
    of.ok(&json!({"t": "Watch", "screens": []}));
    of.ok(&json!({"t": "Watch", "screens": screens}));
}

fn sees(of: &Device, screen: &str, what: &str, holds: impl Fn(&Value) -> bool) -> Value {
    of.phone.sees(what, |e| e["t"] == screen && holds(e))
}

fn refused(of: &Device, call: &Value) -> String {
    let reply = of.call(call);
    reply["error"]
        .as_str()
        .unwrap_or_else(|| panic!("taken: {call}"))
        .to_owned()
}

fn offers(of: &Device) -> Value {
    of.phone.sees("the session", |e| {
        e["t"] == "Session" && e["loaded"] == true && e["workspaces"][0]["role"].is_string()
    })["offers"]
        .clone()
}

/// Every change of the workspace as a whole: only whoever runs it makes them.
fn changes() -> Vec<Value> {
    vec![
        json!({"t": "RenameWorkspace", "name": "Acme Studio"}),
        json!({"t": "SetTimeZone", "name": "Asia/Kathmandu"}),
        json!({"t": "SetWorkWeek", "week": [true, true, true, true, false, false, true], "dayMinutes": 420}),
        json!({"t": "SetDayOff", "day": 21_000, "name": "Office closed"}),
        json!({"t": "SetIdle", "days": 7}),
        json!({"t": "SetSignIn", "provider": "microsoft", "on": false}),
    ]
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_workspace_is_changed_by_whoever_runs_it(pool: PgPool) {
    let (workspace, ada) = bootstrap(&pool, "ada@acme.studio", "acme", "Acme")
        .await
        .unwrap();
    let google = "INSERT INTO identities (provider, subject, user_id) VALUES ('google', 'ada', $1)";
    sqlx::query(google)
        .bind(ada.as_uuid())
        .execute(&pool)
        .await
        .unwrap();
    let address = start(pool.clone()).await;
    let server = format!("http://{address}");
    let mut tokens = Vec::new();
    for role in ["admin", "member", "guest"] {
        let user = member(&pool, workspace, role, role).await;
        tokens.push((user, session(&pool, user).await.1));
    }
    let lead = member(&pool, workspace, "lead", "member").await;
    let sql = "UPDATE memberships SET role_id = \
               (SELECT id FROM roles WHERE kind = 'team_lead') WHERE user_id = $1";
    common::scoped_exec(&pool, workspace, sql, &[lead.as_uuid()]).await;
    tokens.push((lead, session(&pool, lead).await.1));
    let (_, hers) = session(&pool, ada).await;
    sqlx::query("UPDATE sessions SET provider = 'google'")
        .execute(&pool)
        .await
        .unwrap();
    tokio::task::spawn_blocking(move || {
        let hers = phone(&server, workspace, ada, &hers);
        let others: Vec<_> = (tokens.iter())
            .map(|(user, token)| phone(&server, workspace, *user, token))
            .collect();
        assert_eq!(
            offers(&hers),
            json!(["Workspace", "Security", "Audit", "NewWorkspace"])
        );
        watch(&hers, &["Workspace", "Security"]);
        let page = sees(&hers, "Workspace", "the workspace", |e| e["name"] == "Acme");
        assert_eq!((&page["canRun"], &page["canSetMakers"]), (&json!(true), &json!(true)));
        assert_eq!(page["money"]["canChange"], true);
        assert_eq!(page["dayMinutes"], 480);

        // Each comes back with Undo, and none is lost on the way to the server.
        for change in changes() {
            assert_eq!(hers.ok(&change)["undo"], true, "{change}");
        }
        sees(&hers, "Workspace", "all of it", |e| {
            e["name"] == "Acme Studio"
                && e["zone"] == "Asia/Kathmandu"
                && e["dayMinutes"] == 420
                && e["daysOff"] == json!([{"day": 21_000, "name": "Office closed"}])
        });
        let safe = sees(&hers, "Security", "the rules", |e| {
            e["idleDays"] == 7 && e["ways"][1]["on"] == false
        });
        assert_eq!(safe["idleChoices"], json!([1, 7, 30]));
        hers.phone.sees("everything sent", |e| {
            e["t"] == "Session" && e["waiting"] == 0 && e["workspaceName"] == "Acme Studio"
        });
        assert!(hers.phone.said.lock().unwrap().1.iter().all(|e| e["t"] != "Notice"));

        let taken = json!({"t": "SetDayOff", "day": 21_000, "name": "Again"});
        assert_eq!(refused(&hers, &taken), "That day is off already.");
        hers.phone.forget();
        assert_eq!(hers.ok(&json!({"t": "SetDayOff", "day": 21_000}))["undo"], true);
        sees(&hers, "Workspace", "a normal day", |e| e["daysOff"] == json!([]));
        hers.ok(&json!({"t": "Undo"}));
        sees(&hers, "Workspace", "the day off again", |e| {
            e["daysOff"][0]["name"] == "Office closed"
        });
        for (call, why) in [
            (
                json!({"t": "RenameWorkspace", "name": " "}),
                "A workspace name is 1 to 100 characters.",
            ),
            (
                json!({"t": "SetWorkWeek", "week": [false, false, false, false, false, false, false], "dayMinutes": 480}),
                "A week needs a working day.",
            ),
            (
                json!({"t": "SetCurrency", "code": "euros"}),
                "Type a three-letter currency code such as EUR.",
            ),
        ] {
            assert_eq!(refused(&hers, &call), why);
        }
        // The last way in stays.
        hers.phone.forget();
        hers.ok(&json!({"t": "SetSignIn", "provider": "github", "on": false}));
        sees(&hers, "Security", "one way left", |e| e["ways"][0]["last"] == true);
        let last = json!({"t": "SetSignIn", "provider": "google", "on": false});
        assert_eq!(refused(&hers, &last), "Keep at least one way to sign in.");

        hers.phone.forget();
        assert_eq!(hers.ok(&json!({"t": "SetCurrency", "code": "eur"}))["undo"], false);
        sees(&hers, "Workspace", "the currency", |e| e["money"]["code"] == "EUR");
        hers.ok(&json!({"t": "SetMakers", "makers": "Admins"}));
        sees(&hers, "Workspace", "who makes projects", |e| e["makers"] == "Admins");
        // Money is hidden from the admins from now on.
        watch(&hers, &["Roles"]);
        let roles = sees(&hers, "Roles", "the roles", |e| e["roles"].is_array());
        let admins = (roles["roles"].as_array().unwrap().iter())
            .find(|role| role["name"] == "Admin")
            .unwrap();
        let no = |permission: &str| json!({"permission": permission, "level": "No"});
        hers.ok(&json!({
            "t": "SaveRole", "id": admins["id"], "copyOf": null, "name": "Admin",
            "about": admins["about"], "rights": [no("SeeBudgets"), no("SeeRates")]
        }));
        hers.phone.sees("everything sent", |e| e["waiting"] == 0);

        let zones = hers.ok(&json!({"t": "TimeZones"}))["value"].clone();
        assert!(zones.as_array().unwrap().contains(&json!("Europe/Berlin")));

        // An admin runs the workspace as well, and sees nothing of money.
        let [admin, plain, guest, lead] = &others[..] else {
            panic!("four of them");
        };
        assert_eq!(
            offers(admin),
            json!(["Workspace", "Security", "Audit", "NewWorkspace"])
        );
        watch(admin, &["Workspace"]);
        let page = sees(admin, "Workspace", "the admin's page", |e| {
            e["makers"] == "Admins" && e["name"] == "Acme Studio" && e["money"].is_null()
        });
        assert_eq!(page["canRun"], true);
        assert!(!page.to_string().contains("EUR"));
        assert_eq!(
            refused(admin, &json!({"t": "SetCurrency", "code": "USD"})),
            "You're not allowed to do that here."
        );
        admin.ok(&json!({"t": "SetIdle"}));
        admin.phone.sees("it sent", |e| e["waiting"] == 0);

        assert_eq!(offers(plain), json!(["NewWorkspace"]));
        assert_eq!(offers(lead), json!(["NewWorkspace"]));
        assert_eq!(offers(guest), json!([]));
        for one in [plain, guest, lead] {
            watch(one, &["Workspace", "Security"]);
            for screen in ["Workspace", "Security"] {
                one.phone.sees("no such page", |e| {
                    e["t"] == "Gone" && e["screen"]["t"] == screen
                });
            }
            let mut calls = changes();
            calls.push(json!({"t": "SetCurrency", "code": "USD"}));
            calls.push(json!({"t": "SetMakers", "makers": "Everyone"}));
            for call in calls {
                assert_eq!(refused(one, &call), "You're not allowed to do that here.");
            }
            assert!(refused(one, &json!({"t": "Audit"})).starts_with("The audit log did not load"));
        }
    })
    .await
    .unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_person_changes_their_own_profile_hours_and_devices(pool: PgPool) {
    let (workspace, ada) = bootstrap(&pool, "ada@acme.studio", "acme", "Acme")
        .await
        .unwrap();
    let ben = member(&pool, workspace, "ben", "member").await;
    let proxy = common::Proxy::start(start(pool.clone()).await).await;
    let server = format!("http://{}", proxy.addr);
    let (_, hers) = session(&pool, ada).await;
    let (_, his) = session(&pool, ben).await;
    let _laptop = session(&pool, ben).await;
    let (hers, his) = tokio::task::spawn_blocking(move || {
        let hers = phone(&server, workspace, ada, &hers);
        let his = phone(&server, workspace, ben, &his);
        watch(&his, &["Profile"]);
        let page = sees(&his, "Profile", "his profile", |e| {
            e["name"]
                .as_str()
                .is_some_and(|name| name.starts_with("ben"))
        });
        assert_eq!(
            (&page["weekMinutes"], &page["canSetWeek"]),
            (&json!(2_400), &json!(false))
        );
        let edit = |change: Value| json!({"t": "EditProfile", "change": change});
        for change in [
            json!({"t": "Name", "value": " Ben Okri "}),
            json!({"t": "Title", "value": "Designer"}),
            json!({"t": "Day", "starts": 540, "ends": 1_080}),
        ] {
            assert_eq!(his.ok(&edit(change))["undo"], true);
        }
        sees(&his, "Profile", "all three", |e| {
            e["name"] == "Ben Okri" && e["title"] == "Designer" && e["ends"] == 1_080
        });
        his.phone.forget();
        his.ok(&edit(json!({"t": "Day", "starts": null, "ends": null})));
        sees(&his, "Profile", "no usual day", |e| {
            e["starts"].is_null() && e["title"] == "Designer"
        });
        his.ok(&json!({"t": "Undo"}));
        sees(&his, "Profile", "it again", |e| e["starts"] == 540);
        his.phone.sees("it sent", |e| e["waiting"] == 0);
        assert_eq!(
            refused(&his, &edit(json!({"t": "Name", "value": "  "}))),
            "A name is 1 to 100 characters."
        );
        assert_eq!(
            refused(&his, &edit(json!({"t": "Day", "starts": 540, "ends": 540}))),
            "A day cannot end when it starts."
        );
        assert_eq!(
            refused(&his, &json!({"t": "SetHours", "text": "30"})),
            "You're not allowed to do that here."
        );

        // Her own hours are hers to set, as she manages members.
        watch(&hers, &["Profile"]);
        sees(&hers, "Profile", "her profile", |e| e["canSetWeek"] == true);
        hers.ok(&json!({"t": "SetHours", "text": "37h 30m"}));
        sees(&hers, "Profile", "her week", |e| e["weekMinutes"] == 2_250);
        // As the phone writes its own choices.
        hers.ok(&json!({"t": "SetHours", "text": "40h 00m"}));
        sees(&hers, "Profile", "forty again", |e| {
            e["weekMinutes"] == 2_400
        });
        hers.phone.sees("it sent", |e| e["waiting"] == 0);
        assert_eq!(
            refused(&hers, &json!({"t": "SetHours", "text": "200h"})),
            "Type the hours of a week, such as 38 or 37h 30m."
        );

        // His other device goes; the phone he holds stays.
        let devices = his.ok(&json!({"t": "Devices"}))["value"].clone();
        let all = devices.as_array().unwrap();
        assert_eq!(all.len(), 2);
        let other = all.iter().find(|one| one["here"] == false).unwrap();
        his.ok(&json!({"t": "EndDevice", "id": other["id"]}));
        let left = his.ok(&json!({"t": "Devices"}))["value"].clone();
        assert_eq!(
            (left.as_array().unwrap().len(), &left[0]["here"]),
            (1, &json!(true))
        );
        // Nobody ends the device of someone else.
        let mine = hers.ok(&json!({"t": "Devices"}))["value"][0]["id"].clone();
        his.call(&json!({"t": "EndDevice", "id": mine}));
        assert_eq!(hers.ok(&json!({"t": "Devices"}))["value"][0]["id"], mine);
        (hers, his)
    })
    .await
    .unwrap();

    proxy.refuse(true);
    proxy.cut();
    tokio::task::spawn_blocking(move || {
        his.phone.sees("no connection", |e| e["link"] == "Offline");
        assert_eq!(
            refused(&his, &json!({"t": "Devices"})),
            "Your devices did not load: the server could not be reached."
        );
        // What is his own is kept until he is online again.
        his.ok(&json!({"t": "EditProfile", "change": {"t": "Title", "value": "Writer"}}));
        his.phone.sees("it waits", |e| e["waiting"] == 1);
        drop(hers);
    })
    .await
    .unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_project_posts_to_a_chat_app_and_its_address_stays_unshown(pool: PgPool) {
    let (workspace, ada) = bootstrap(&pool, "ada@acme.studio", "acme", "Acme")
        .await
        .unwrap();
    let ben = member(&pool, workspace, "ben", "member").await;
    let address = start(pool.clone()).await;
    let server = format!("http://{address}");
    let (_, hers) = session(&pool, ada).await;
    let (_, his) = session(&pool, ben).await;
    tokio::task::spawn_blocking(move || {
        let hers = phone(&server, workspace, ada, &hers);
        let his = phone(&server, workspace, ben, &his);
        let made = json!({"t": "CreateProject", "name": "Website", "color": "#5E6AD2"});
        let project = hers.ok(&made)["value"].clone();
        hers.phone.sees("a project to connect", |e| {
            e["offers"].as_array().is_some_and(|all| all.contains(&json!("Connections")))
        });
        watch(&hers, &["Connections"]);
        let connect = |url: &str| {
            json!({"t": "ConnectHook", "project": project, "kind": "Slack", "url": url})
        };
        assert!(refused(&hers, &connect("http://hooks.slack.com/x")).starts_with("Paste the full"));
        assert_eq!(hers.ok(&connect(ADDRESS))["undo"], true);
        let page = sees(&hers, "Connections", "it connected", |e| {
            e["hooks"][0]["host"] == "hooks.slack.com"
        });
        assert_eq!(page["projects"][0]["name"], "Website");
        assert_eq!(
            refused(&hers, &connect(ADDRESS)),
            "Website sends its updates to this address already."
        );
        hers.phone.sees("it sent", |e| e["waiting"] == 0);
        let hook = page["hooks"][0]["id"].clone();
        let remove = json!({"t": "RemoveHook", "id": hook});

        his.phone.sees("the project", |e| e["loaded"] == true);
        assert!(refused(&his, &connect("https://example.com/hook")).contains("not allowed"));
        his.call(&remove);

        hers.phone.forget();
        assert_eq!(hers.ok(&remove)["undo"], true);
        sees(&hers, "Connections", "it gone", |e| e["hooks"] == json!([]));
        hers.ok(&json!({"t": "Undo"}));
        sees(&hers, "Connections", "it back", |e| e["hooks"][0]["id"] == hook);
        for one in [&hers, &his] {
            let said = one.phone.said.lock().unwrap();
            assert!(said.1.iter().all(|e| !e.to_string().contains("averysecretpart")));
        }

        // The log: what was done, by whom, filtered and searched.
        let audit = |ask: Value| hers.ok(&ask)["value"].clone();
        hers.ok(&json!({"t": "RenameWorkspace", "name": "Acme Two"}));
        hers.phone.sees("it sent", |e| e["waiting"] == 0 && e["workspaceName"] == "Acme Two");
        let all = audit(json!({"t": "Audit"}));
        let first = &all["entries"][0];
        assert_eq!(first["what"], "Renamed the workspace to Acme Two");
        assert_eq!((&first["by"]["id"], &first["left"]), (&json!(ada), &json!(false)));
        let found = audit(json!({"t": "Audit", "kind": "security", "text": "acme two"}));
        assert_eq!(found["entries"].as_array().unwrap().len(), 1);
        let none = audit(json!({"t": "Audit", "kind": "private"}));
        assert_eq!(none["entries"], json!([]));
        // With where it came from, and only one person's, or only the last days'.
        assert_eq!((&first["kind"], &first["ip"]), (&json!("security"), &json!("127.0.0.1")));
        let counts = all["counts"].as_array().unwrap();
        assert!(counts.iter().any(|c| c["kind"] == "security"), "{counts:?}");
        let by = |who: Value, from: i64| {
            let page = audit(json!({"t": "Audit", "person": who, "ip": "127.0.0.1", "fromMs": from}));
            page["entries"].as_array().unwrap().len()
        };
        let at = first["atMs"].as_i64().unwrap();
        assert!(by(json!(ada), 0) > 0);
        assert_eq!((by(json!(ada), at + 60_000), by(json!(Uuid::nil()), 0)), (0, 0));
        let older = audit(json!({"t": "Audit", "before": first["id"]}));
        assert!(older["entries"].as_array().unwrap().iter().all(|e| e["id"] != first["id"]));
    })
    .await
    .unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_new_workspace_opens_at_once_and_guests_make_none(pool: PgPool) {
    let (workspace, ada) = bootstrap(&pool, "ada@acme.studio", "acme", "Acme")
        .await
        .unwrap();
    let gus = member(&pool, workspace, "gus", "guest").await;
    let address = start(pool.clone()).await;
    let server = format!("http://{address}");
    let (_, hers) = session(&pool, ada).await;
    let (_, his) = session(&pool, gus).await;
    tokio::task::spawn_blocking(move || {
        let hers = phone(&server, workspace, ada, &hers);
        let his = phone(&server, workspace, gus, &his);
        assert_eq!(
            refused(&hers, &json!({"t": "MakeWorkspace", "name": " "})),
            "A workspace name is 1 to 100 characters."
        );
        hers.ok(&json!({"t": "MakeWorkspace", "name": "Beta"}));
        let session = hers.phone.sees("the new one open", |e| {
            e["workspaceName"] == "Beta" && e["loaded"] == true
        });
        assert_eq!(session["workspaces"].as_array().unwrap().len(), 2);
        assert!(
            refused(&his, &json!({"t": "MakeWorkspace", "name": "Mine"}))
                .starts_with("You cannot create a workspace.")
        );
    })
    .await
    .unwrap();
}
