//! Triage, templates and tasks that repeat, for a lead, a member and a guest.
use super::{tasks::phone, tasks::task, *};

fn page(device: &Device, what: &str, holds: impl Fn(&Value) -> bool) -> Value {
    device.phone.sees(what, |e| e["t"] == "Triage" && holds(e))
}

fn len(event: &Value, list: &str) -> usize {
    event[list].as_array().map_or(0, Vec::len)
}

#[sqlx::test(migrations = "../../migrations")]
async fn triage_templates_and_repeats(pool: PgPool) {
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
    tokio::task::spawn_blocking(move || {
        let ada = phone(&server, workspace, owner, &adas);
        let made = json!({"t": "CreateProject", "name": "Website", "color": "#5E6AD2"});
        let project = ada.ok(&made)["value"].clone();
        let role = |user: UserId, role: &str| {
            ada.ok(&json!({"t": "SetProjectRole", "project": project, "user": user, "role": role}))
        };
        role(ben, "Member");
        role(gus, "Viewer");
        let shop = task(&ada, &project, "Open the shop");
        let spam = task(&ada, &project, "Buy cheap watches");
        let ben = phone(&server, workspace, ben, &bens);
        let gus = phone(&server, workspace, gus, &guss);
        let watch = json!({"t": "Watch", "screens": [{"t": "Triage", "id": project}, {"t": "Task", "id": shop}]});
        for device in [&ada, &ben, &gus] {
            device.ok(&watch);
            device.phone.sees("the task", |e| e["t"] == "Task" && e["task"]["id"] == shop);
        }
        let today = page(&ada, "an empty page", |e| len(e, "waiting") == 0)["today"]
            .as_i64()
            .unwrap();

        // Onto triage, and from there into the project or away.
        let triage = |task: &Value, action: &str| json!({"t": "TriageTask", "task": task, "action": action});
        ben.ok(&triage(&shop, "Send"));
        ben.ok(&triage(&spam, "Send"));
        let seen = page(&gus, "both wait", |e| len(e, "waiting") == 2);
        assert_eq!(seen["waiting"][0]["canDecide"], false);
        assert_eq!((&seen["canMake"], &seen["canRepeat"]), (&json!(false), &json!(false)));
        assert_eq!(gus.call(&triage(&shop, "Accept"))["error"], "You're not allowed to do that here.");
        let seen = page(&ben, "both wait", |e| len(e, "waiting") == 2);
        assert_eq!(seen["waiting"][0]["canDecide"], true);
        assert_eq!((&seen["canMake"], &seen["canRepeat"]), (&json!(true), &json!(false)));
        ben.phone.sees("it says so on the task", |e| e["t"] == "Task" && e["triage"] == true);
        ben.ok(&triage(&shop, "Accept"));
        assert_eq!(ben.call(&triage(&shop, "Accept"))["error"], "Someone was quicker: that is done already.");
        assert_eq!(ben.ok(&triage(&spam, "Decline"))["undo"], true);
        page(&ada, "nothing waits", |e| len(e, "waiting") == 0);
        ada.phone.forget();
        ben.ok(&json!({"t": "Undo"}));
        page(&ada, "the declined one is back", |e| len(e, "waiting") == 1);

        // A template from a task, and a task from the template.
        ben.ok(&json!({"t": "EditTask", "id": shop, "change": {"t": "Estimate", "value": 3}}));
        let save = json!({"t": "SaveTemplate", "task": shop});
        assert_eq!(gus.call(&save)["error"], "You're not allowed to do that here.");
        assert_eq!(ben.ok(&save)["undo"], true);
        let seen = page(&ada, "the template", |e| len(e, "templates") == 1);
        assert_eq!(seen["templates"][0]["name"], "Open the shop");
        assert_eq!(seen["templates"][0]["title"], "Open the shop");
        let template = seen["templates"][0]["id"].clone();
        let start = json!({"t": "StartTemplate", "id": template});
        page(&gus, "the template", |e| len(e, "templates") == 1);
        assert_eq!(gus.call(&start)["error"], "You're not allowed to do that here.");
        let second = ben.ok(&start)["value"].clone();
        ben.ok(&json!({"t": "Watch", "screens": [{"t": "Triage", "id": project}, {"t": "Task", "id": second}]}));
        ben.phone.sees("a task like it, from the server", |e| {
            e["t"] == "Task" && e["task"]["id"] == second && e["task"]["estimate"] == 3
                && e["task"]["key"] == "WEB-3"
        });

        // It repeats when a lead says so.
        let repeat = |days: i64, starts: i64| {
            json!({"t": "RepeatTemplate", "id": template, "everyDays": days, "starts": starts})
        };
        assert_eq!(ben.call(&repeat(7, today))["error"], "You're not allowed to do that here.");
        assert_eq!(ada.call(&repeat(366, today))["error"], "Choose a number of days, 1 to 365.");
        assert_eq!(ada.call(&repeat(7, today - 1))["error"], "Choose today or a later day.");
        assert_eq!(ada.ok(&repeat(7, today + 3))["undo"], true);
        let seen = page(&ben, "it repeats", |e| len(e, "repeats") == 1);
        assert_eq!(seen["repeats"][0]["everyDays"], 7);
        assert_eq!(seen["repeats"][0]["next"], today + 3);
        assert_eq!(seen["repeats"][0]["name"], "Open the shop");
        let stop = json!({"t": "StopRepeat", "id": seen["repeats"][0]["id"]});
        assert_eq!(ben.call(&stop)["error"], "You're not allowed to do that here.");

        // One that starts today is there at once, and the server goes on with the next.
        ada.phone.forget();
        assert_eq!(ada.ok(&repeat(2, today))["undo"], true);
        let seen = page(&ada, "a second one", |e| len(e, "repeats") == 2);
        let next = |one: &Value| one["next"] == today + 2 && one["everyDays"] == 2;
        assert!(seen["repeats"].as_array().unwrap().iter().any(next), "{seen}");
        ada.ok(&json!({"t": "Undo"}));
        page(&ada, "taken back", |e| len(e, "repeats") == 1);

        // Without its template a repeat makes nothing, and says so.
        assert_eq!(ben.ok(&json!({"t": "RemoveTemplate", "id": template}))["undo"], true);
        page(&ada, "the template is gone", |e| {
            len(e, "templates") == 0 && e["repeats"][0]["name"].is_null() && len(e, "repeats") == 1
        });
        assert_eq!(ben.call(&start)["error"], "That item no longer exists.");
        ada.phone.forget();
        ada.ok(&stop);
        page(&ada, "it stopped", |e| len(e, "repeats") == 0);
        for device in [ada, ben, gus] {
            std::fs::remove_dir_all(&device.dir).ok();
        }
    })
    .await
    .unwrap();
}
