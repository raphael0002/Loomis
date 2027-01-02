//! What is done to a single task: its comments, labels, points, and the tasks it is tied to.
use super::*;

pub(crate) fn phone(server: &str, workspace: WorkspaceId, user: UserId, refresh: &str) -> Device {
    let device = Device::signed_in(server, workspace, user, refresh);
    device.phone.sees("the workspace", |e| {
        e["link"] == "Online" && e["loaded"] == true
    });
    device
}

pub(crate) fn task(device: &Device, project: &Value, title: &str) -> Value {
    let made = json!({"t": "CreateTask", "project": project, "title": title});
    device.ok(&made)["value"].clone()
}

fn open(device: &Device, what: &str, holds: impl Fn(&Value) -> bool) -> Value {
    device.phone.sees(what, |e| {
        e["t"] == "Task" && !e["comments"].is_null() && holds(e)
    })
}

fn titles(found: &Value) -> Vec<&str> {
    let found = found["value"].as_array().unwrap().iter();
    found.map(|one| one["title"].as_str().unwrap()).collect()
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_task_is_changed_and_tied_to_others(pool: PgPool) {
    let (workspace, owner) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let ben = member(&pool, workspace, "ben", "member").await;
    let address = start(pool.clone()).await;
    let (_, adas) = session(&pool, owner).await;
    let (_, bens) = session(&pool, ben).await;
    let server = format!("http://{address}");
    tokio::task::spawn_blocking(move || {
        let ada = phone(&server, workspace, owner, &adas);
        let made = json!({"t": "CreateProject", "name": "Website", "color": "#5E6AD2"});
        let project = ada.ok(&made)["value"].clone();
        let login = task(&ada, &project, "Fix login");
        let shop = task(&ada, &project, "Open the shop");
        let pay = task(&ada, &project, "Take payments");
        let watch = |device: &Device, id: &Value| {
            device.ok(&json!({"t": "Watch", "screens": [{"t": "Task", "id": id}]}));
        };
        watch(&ada, &login);

        // Points, and a label that was not there before.
        let edit = |change: Value| json!({"t": "EditTask", "id": login, "change": change});
        ada.ok(&edit(json!({"t": "Estimate", "value": 5})));
        open(&ada, "the points", |e| e["task"]["estimate"] == 5);
        let many = ada.call(&edit(json!({"t": "Estimate", "value": 1001})));
        assert_ne!(many["error"], Value::Null);
        let label = |name: &str| {
            json!({"t": "MakeLabel", "project": project, "name": name, "color": "#0D9488"})
        };
        assert_ne!(ada.call(&label("  "))["error"], Value::Null);
        let bug = ada.ok(&label("Bug"))["value"].clone();
        assert_eq!(ada.call(&label("bug"))["error"], "There is a label “Bug” already.");
        ada.ok(&edit(json!({"t": "Labels", "value": [bug]})));
        open(&ada, "the label", |e| e["task"]["labels"][0]["name"] == "Bug");

        // What it waits for, both ways round, and never in a circle.
        let ties = |task: &Value, tie: &str, query: &str| {
            ada.ok(&json!({"t": "TiesFor", "task": task, "tie": tie, "query": query}))
        };
        assert_eq!(
            titles(&ties(&login, "WaitsFor", "")),
            ["Take payments", "Open the shop"]
        );
        assert_eq!(titles(&ties(&login, "WaitsFor", "shop")), ["Open the shop"]);
        let wait = |task: &Value, other: &Value, on: bool| {
            json!({"t": "WaitFor", "task": task, "other": other, "on": on})
        };
        ada.ok(&wait(&login, &shop, true));
        open(&ada, "what it waits for", |e| {
            e["blockedBy"][0]["title"] == "Open the shop"
        });
        assert_eq!(titles(&ties(&login, "WaitsFor", "")), ["Take payments"]);
        assert_eq!(titles(&ties(&shop, "WaitsFor", "")), ["Take payments"]);
        assert_eq!(
            ada.call(&wait(&shop, &login, true))["error"],
            "These two would wait for each other."
        );
        ada.ok(&wait(&pay, &login, true));
        open(&ada, "what waits for it", |e| {
            e["blocking"][0]["title"] == "Take payments"
        });
        ada.phone.forget();
        ada.ok(&wait(&login, &shop, false));
        open(&ada, "it free", |e| e["blockedBy"] == json!([]));

        // What happened to it, newest first, in words.
        ada.ok(&edit(json!({"t": "Title", "value": "Sign in"})));
        let told = open(&ada, "the new name in its history", |e| {
            e["changes"][0]["did"] == "renamed it to “Sign in”"
        });
        assert_eq!(told["changes"][0]["name"], told["changes"][0]["who"]["name"]);
        assert!(told["changes"][0]["atMs"].as_i64().unwrap() > 0);
        let all = told["changes"].as_array().unwrap();
        assert_eq!(all.last().unwrap()["did"], "created this task");
        assert_eq!(told["olderChanges"], false);
        ada.ok(&edit(json!({"t": "Title", "value": "Fix login"})));

        // What it is part of. A step cannot hold the task it is a step of.
        ada.ok(&edit(json!({"t": "Parent", "value": shop})));
        open(&ada, "the parent", |e| e["parent"]["title"] == "Open the shop");
        assert_eq!(titles(&ties(&shop, "Parent", "")), ["Take payments"]);
        let circle = json!({"t": "EditTask", "id": shop, "change": {"t": "Parent", "value": login}});
        assert_eq!(
            ada.call(&circle)["error"],
            "That task is a step of this one."
        );
        ada.phone.forget();
        ada.ok(&edit(json!({"t": "Parent"})));
        open(&ada, "it alone", |e| e["parent"].is_null());

        // One's own words can be changed and taken back; those of others only the admin removes.
        let op = json!({"t": "Comment", "task": login, "body": "On it"});
        ada.ok(&op);
        let said = open(&ada, "the comment", |e| e["comments"][0]["body"] == "On it");
        let comment = said["comments"][0].clone();
        assert_eq!((&comment["canEdit"], &comment["canDelete"]), (&json!(true), &json!(true)));
        let change = |id: &Value, body: &str| json!({"t": "EditComment", "id": id, "body": body});
        ada.ok(&change(&comment["id"], "On it today"));
        open(&ada, "the new words", |e| {
            e["comments"][0]["body"] == "On it today" && e["comments"][0]["edited"] == true
        });
        assert_ne!(ada.call(&change(&comment["id"], " "))["error"], Value::Null);

        ada.phone.sees("everything sent", |e| e["waiting"] == 0);
        let ben_phone = phone(&server, workspace, ben, &bens);
        watch(&ben_phone, &login);
        let gone = ben_phone.phone.sees("it is not for Ben", |e| e["t"] == "Gone");
        assert_eq!(gone["screen"]["id"], login);
        let refused = ben_phone.call(&json!({"t": "DeleteComment", "id": comment["id"]}));
        assert_ne!(refused["error"], Value::Null);

        ada.phone.forget();
        assert_eq!(
            ada.ok(&json!({"t": "DeleteComment", "id": comment["id"]}))["undo"],
            true
        );
        open(&ada, "it gone", |e| e["comments"][0]["deleted"] == true);
        ada.phone.forget();
        ada.ok(&json!({"t": "Undo"}));
        open(&ada, "it back", |e| e["comments"][0]["deleted"] == false);
        for device in [ada, ben_phone] {
            device.ok(&json!({"t": "SignOut"}));
            std::fs::remove_dir_all(&device.dir).unwrap();
        }
    })
    .await
    .unwrap();
}

const PICTURE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../installer/art/disk.png");

#[sqlx::test(migrations = "../../migrations")]
async fn files_go_on_a_task_are_seen_and_come_back_from_the_trash(pool: PgPool) {
    let (workspace, owner) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let address = start(pool.clone()).await;
    let (_, refresh) = session(&pool, owner).await;
    let server = format!("http://{address}");
    tokio::task::spawn_blocking(move || {
        let ada = phone(&server, workspace, owner, &refresh);
        let made = json!({"t": "CreateProject", "name": "Website", "color": "#5E6AD2"});
        let project = ada.ok(&made)["value"].clone();
        let login = task(&ada, &project, "Fix login");
        ada.ok(&json!({"t": "Watch", "screens": [{"t": "Task", "id": login}]}));
        let add = |name: &str, bytes: &[u8]| {
            let path = ada.dir.join("picked");
            std::fs::write(&path, bytes).unwrap();
            ada.call(&json!({"t": "AddFile", "task": login, "name": name, "path": path}))
        };
        assert_eq!(
            add("run.exe", b"MZ")["error"],
            "“run.exe” was not added: programs cannot be sent."
        );
        assert_eq!(
            add("notes.txt", "Größe\nzwei".as_bytes())["error"],
            Value::Null
        );
        assert_eq!(
            add("disk.png", &std::fs::read(PICTURE).unwrap())["error"],
            Value::Null
        );
        let there = open(&ada, "both files", |e| {
            e["files"].as_array().is_some_and(|all| all.len() == 2) && e["going"] == json!([])
        });
        let (notes, disk) = (there["files"][0].clone(), there["files"][1].clone());
        assert_eq!(
            [
                &notes["name"],
                &notes["kind"],
                &notes["pictured"],
                &notes["opens"]
            ],
            [
                &json!("notes.txt"),
                &json!("text"),
                &json!(false),
                &json!(true)
            ]
        );
        assert_eq!(notes["by"]["id"], json!(owner));
        assert_eq!(
            [&disk["kind"], &disk["pictured"]],
            [&json!("picture"), &json!(true)]
        );
        assert_eq!(disk["canChange"], true);

        // Its words, its picture, and the file itself.
        let text = ada.ok(&json!({"t": "ReadFile", "id": notes["id"]}));
        assert_eq!(text["value"], json!({"text": "Größe\nzwei", "cut": false}));
        let show = json!({"t": "ShowFile", "id": disk["id"], "small": true, "itself": true});
        let place = ada.ok(&show)["value"].clone();
        assert!(std::fs::metadata(place.as_str().unwrap()).unwrap().len() > 0);
        assert_eq!(ada.ok(&show)["value"], place);
        let none = ada.call(&json!({"t": "ShowFile", "id": notes["id"], "small": true}));
        assert_eq!(
            none["error"],
            "The file did not open: there is no preview of this file."
        );
        let folder = ada.dir.join("out");
        let save = |file: &Value, name: &str, outside: bool| {
            ada.call(
                &json!({"t": "SaveFile", "id": file["id"], "name": name, "folder": folder,
                "outside": outside}),
            )
        };
        let saved = save(&notes, "notes.txt", true)["value"].clone();
        assert_eq!(
            std::fs::read_to_string(saved.as_str().unwrap()).unwrap(),
            "Größe\nzwei"
        );
        assert_eq!(
            save(&notes, "notes.html", true)["error"],
            "The file did not open: Loomis does not open programs or web pages."
        );
        // Nor by a name that is a page's only once it is fit for the disk.
        assert_eq!(
            save(&notes, "notes.ht\u{200e}ml", true)["error"],
            "The file did not open: Loomis does not open programs or web pages."
        );
        assert_eq!(save(&notes, "notes.html", false)["error"], Value::Null);
        // Kept on the phone, a program's name does not stay one.
        let kept = save(&notes, "notes.js\u{200e}", false)["value"].clone();
        assert!(kept.as_str().unwrap().ends_with("notes.js.txt"), "{kept}");

        // A new name keeps its ending; the trash gives back what went there.
        let rename = |name: &str| json!({"t": "RenameFile", "id": notes["id"], "name": name});
        ada.ok(&rename("plan"));
        open(&ada, "the new name", |e| {
            e["files"][0]["name"] == "plan.txt"
        });
        assert_eq!(
            ada.call(&rename("plan.exe"))["error"],
            "Not a name a file can have here. Programs are refused."
        );
        let trash = |on: bool| json!({"t": "TrashFile", "id": notes["id"], "on": on});
        assert_eq!(ada.ok(&trash(true))["undo"], true);
        open(&ada, "the trash", |e| {
            e["trashed"][0]["name"] == "plan.txt" && e["files"][0]["name"] == "disk.png"
        });
        ada.phone.forget();
        ada.ok(&trash(false));
        open(&ada, "it back", |e| {
            e["trashed"] == json!([]) && e["files"][0]["name"] == "plan.txt"
        });
        ada.phone.sees("everything sent", |e| e["waiting"] == 0);
        std::fs::remove_dir_all(&folder).unwrap();
        ada.ok(&json!({"t": "SignOut"}));
        let left: Vec<_> = std::fs::read_dir(&ada.dir).unwrap().flatten().collect();
        assert_eq!(left.len(), 1, "{left:?}");
        std::fs::remove_dir_all(&ada.dir).unwrap();
    })
    .await
    .unwrap();
}

/// A file never overtakes the task it goes on.
#[sqlx::test(migrations = "../../migrations")]
async fn a_file_waits_for_its_new_task(pool: PgPool) {
    let (workspace, owner) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let address = start(pool.clone()).await;
    let (_, refresh) = session(&pool, owner).await;
    let server = format!("http://{address}");
    tokio::task::spawn_blocking(move || {
        let ada = phone(&server, workspace, owner, &refresh);
        for round in 0..6 {
            let made =
                json!({"t": "CreateProject", "name": format!("Site {round}"), "color": "#5E6AD2"});
            let project = ada.ok(&made)["value"].clone();
            let new = task(&ada, &project, "Fix login");
            let path = ada.dir.join("picked");
            std::fs::write(&path, "text").unwrap();
            ada.ok(&json!({"t": "AddFile", "task": new, "name": "notes.txt", "path": path}));
            ada.ok(&json!({"t": "Watch", "screens": [{"t": "Task", "id": new}]}));
            let there = ada.phone.sees("the file or why not", |e| {
                e["t"] == "Task"
                    && e["task"]["id"] == new
                    && (e["files"].as_array().is_some_and(|all| all.len() == 1)
                        || e["going"][0]["error"].is_string())
            });
            assert_eq!(there["files"][0]["name"], "notes.txt", "{}", there["going"]);
        }
        ada.ok(&json!({"t": "SignOut"}));
        std::fs::remove_dir_all(&ada.dir).unwrap();
    })
    .await
    .unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn only_who_plans_says_what_waits_for_what(pool: PgPool) {
    let (workspace, owner) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let ben = member(&pool, workspace, "ben", "member").await;
    let address = start(pool.clone()).await;
    let (_, adas) = session(&pool, owner).await;
    let (_, bens) = session(&pool, ben).await;
    let server = format!("http://{address}");
    tokio::task::spawn_blocking(move || {
        let ada = phone(&server, workspace, owner, &adas);
        let made = json!({"t": "CreateProject", "name": "Website", "color": "#5E6AD2"});
        let project = ada.ok(&made)["value"].clone();
        let login = task(&ada, &project, "Fix login");
        let shop = task(&ada, &project, "Open the shop");
        ada.ok(&json!({"t": "SetProjectRole", "project": project, "user": ben, "role": "Member"}));
        ada.phone.sees("it sent", |e| e["waiting"] == 0);
        let his = phone(&server, workspace, ben, &bens);
        his.ok(&json!({"t": "Watch", "screens": [{"t": "Task", "id": login}]}));
        open(&his, "a plan he may change", |e| {
            e["task"]["canPlan"] == true
        });
        let wait = json!({"t": "WaitFor", "task": login, "other": shop, "on": true});
        his.ok(&wait);
        open(&his, "what it waits for", |e| {
            e["blockedBy"][0]["title"] == "Open the shop"
        });

        ada.ok(&json!({"t": "Watch", "screens": [{"t": "Roles"}]}));
        let roles = ada.phone.sees("the roles", |e| e["t"] == "Roles");
        let mut all = roles["roles"].as_array().unwrap().iter();
        let from = all.find(|role| role["name"] == "Member").unwrap();
        let mut rights = from["rights"].clone();
        let mut all = rights.as_array_mut().unwrap().iter_mut();
        all.find(|right| right["permission"] == "PlanTimeline")
            .unwrap()["level"] = json!("No");
        let writer = json!({"t": "SaveRole", "id": null, "copyOf": from["id"], "name": "Writer",
            "about": "", "rights": rights});
        let role = ada.ok(&writer)["value"].clone();
        his.phone.forget();
        ada.ok(&json!({"t": "SetRole", "user": ben, "role": role}));
        open(&his, "a task he may edit and not plan", |e| {
            e["task"]["canEdit"] == true && e["task"]["canPlan"] == false
        });
        let off = json!({"t": "WaitFor", "task": login, "other": shop, "on": false});
        for call in [&wait, &off] {
            assert!(his.call(call)["error"].is_string(), "{call}");
        }
    })
    .await
    .unwrap();
}
