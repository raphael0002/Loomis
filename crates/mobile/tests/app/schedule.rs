//! What waits for what in a plan: rules and gaps, conflicts and how they are put right, locks.
use super::{tasks::phone, tasks::task, *};

fn plan(device: &Device, what: &str, holds: impl Fn(&Value) -> bool) -> Value {
    device
        .phone
        .sees(what, |e| e["t"] == "Schedule" && holds(e))
}

fn line<'a>(event: &'a Value, id: &Value) -> &'a Value {
    let mut lines = event["items"].as_array().unwrap().iter();
    lines.find(|line| line["id"] == *id).unwrap_or(&Value::Null)
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_plan_is_linked_moved_and_locked(pool: PgPool) {
    let (workspace, owner) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let ben = member(&pool, workspace, "ben", "member").await;
    let gus = member(&pool, workspace, "gus", "guest").await;
    let address = start(pool.clone()).await;
    let (_, adas) = session(&pool, owner).await;
    let (_, bens) = session(&pool, ben).await;
    let (_, guss) = session(&pool, gus).await;
    let server = format!("http://{address}");
    let proxy = common::Proxy::start(address).await;
    tokio::task::spawn_blocking(move || {
        let ada = phone(&server, workspace, owner, &adas);
        let made = json!({"t": "CreateProject", "name": "Website", "color": "#5E6AD2"});
        let project = ada.ok(&made)["value"].clone();
        let role = |user: UserId, role: &str| {
            ada.ok(&json!({"t": "SetProjectRole", "project": project, "user": user, "role": role}))
        };
        role(ben, "Member");
        role(gus, "Viewer");
        let design = task(&ada, &project, "Design");
        let build = task(&ada, &project, "Build");
        let plan_of = |release: bool, name: &str, day: i64| {
            json!({"t": "MakePlan", "project": project, "release": release, "name": name, "about": "", "day": day})
        };
        // A Monday, so that a week holds five working days.
        let monday = 21_914;
        let beta = ada.ok(&plan_of(false, "Beta", monday + 11))["value"].clone();
        let public = ada.ok(&plan_of(false, "Public", monday + 30))["value"].clone();
        let ben = phone(&format!("http://{}", proxy.addr), workspace, ben, &bens);
        let gus = phone(&server, workspace, gus, &guss);
        let watch = json!({"t": "Watch", "screens": [{"t": "Schedule", "id": project}]});
        for device in [&ada, &ben, &gus] {
            device.ok(&watch);
        }
        let to = |id: &Value, start: i64, end: i64| json!({"t": "MovePlan", "id": id, "start": start, "end": end});
        assert_eq!(ben.ok(&to(&design, monday, monday + 4))["value"], 0);
        assert_eq!(ben.ok(&to(&build, monday, monday + 1))["undo"], true);
        plan(&ben, "both have dates", |e| line(e, &build)["dates"]["end"] == monday + 1);

        // A link moves what it has to, and says how many that were.
        let link = |before: &Value, after: &Value, rule: &str, gap: i64| {
            json!({"t": "LinkPlan", "before": before, "after": after, "rule": rule, "gap": gap})
        };
        assert_eq!(ben.ok(&link(&design, &build, "FinishStart", 0))["value"], 1);
        let seen = plan(&gus, "the later one moved", |e| {
            line(e, &build)["dates"] == json!({"start": monday + 7, "end": monday + 8}) && e["links"][0]["fix"].is_null()
        });
        assert_eq!(seen["canPlan"], false);
        assert_eq!(seen["links"][0]["rule"], "FinishStart");
        assert_eq!(line(&seen, &build)["first"], json!({"start": monday, "end": monday + 1}));
        assert_eq!(line(&seen, &build)["late"], 5);
        ben.ok(&link(&design, &build, "StartStart", 2));
        plan(&ada, "another rule and a wait", |e| e["links"][0]["rule"] == "StartStart" && e["links"][0]["gap"] == 2);
        assert_eq!(ben.ok(&link(&build, &beta, "FinishStart", 0))["undo"], true);

        // What cannot be, in words.
        let no = |device: &Device, call: &Value, why: &str| assert_eq!(device.call(call)["error"], why);
        no(&ben, &link(&build, &design, "FinishStart", 0), "These two would wait for each other.");
        no(&ben, &link(&beta, &public, "FinishStart", 0), "A milestone waits for tasks, never for another milestone.");
        assert!(ben.call(&link(&design, &build, "FinishStart", 31))["error"].is_string());
        let lock = |on: bool| json!({"t": "LockPlan", "id": build, "locked": on});
        let cut = json!({"t": "UnlinkPlan", "before": design, "after": build});
        for call in [&lock(true), &cut, &to(&design, monday, monday + 1), &link(&design, &beta, "FinishStart", 0)] {
            no(&gus, call, "You're not allowed to do that here.");
        }

        // Locked dates stay, so the link breaks and says where it would hold.
        ben.ok(&link(&design, &build, "FinishStart", 0));
        assert_eq!(ben.ok(&lock(true))["undo"], true);
        assert_eq!(ada.phone.sees("it is locked", |e| e["t"] == "Schedule" && line(e, &build)["locked"] == true)["t"], "Schedule");
        ben.ok(&to(&design, monday, monday + 9));
        let seen = plan(&ada, "a broken link", |e| {
            e["links"].as_array().unwrap().iter().any(|link| link["after"] == build && !link["fix"].is_null())
        });
        let broken = seen["links"].as_array().unwrap().iter().find(|link| link["after"] == build).unwrap();
        assert_eq!(broken["fix"]["start"], monday + 10);
        ben.ok(&to(&build, monday + 10, monday + 11));
        plan(&ada, "it holds again", |e| {
            e["links"].as_array().unwrap().iter().all(|link| link["fix"].is_null())
        });
        ada.phone.forget();
        assert_eq!(ben.ok(&cut)["undo"], true);
        plan(&ada, "one link is left", |e| e["links"].as_array().unwrap().len() == 1);
        no(&ben, &cut, "That item no longer exists.");
        ada.phone.forget();
        ben.ok(&json!({"t": "Undo"}));
        plan(&ada, "it is back", |e| e["links"].as_array().unwrap().len() == 2);
        // What is planned offline goes out later.
        proxy.refuse(true);
        proxy.cut();
        ben.phone.sees("no connection", |e| e["link"] == "Offline");
        ada.phone.forget();
        assert_eq!(ben.ok(&lock(false))["undo"], true);
        ben.ok(&to(&design, monday + 14, monday + 15));
        plan(&ben, "it moved here", |e| line(e, &design)["dates"]["start"] == monday + 14);
        proxy.refuse(false);
        plan(&ada, "it moved for all", |e| {
            line(e, &design)["dates"]["start"] == monday + 14 && line(e, &build)["locked"] == false
        });
        for device in [ada, ben, gus] {
            std::fs::remove_dir_all(&device.dir).ok();
        }
    })
    .await
    .unwrap();
}
