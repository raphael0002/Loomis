//! A project's milestones and releases on the phone.
use super::*;

/// The milestone or release named `name` on the page.
fn plan<'a>(event: &'a Value, list: &str, name: &str) -> Option<&'a Value> {
    let mut plans = event[list].as_array()?.iter();
    plans.find(|plan| event["t"] == "Plans" && plan["name"] == name)
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_release_is_planned_filled_and_shipped(pool: PgPool) {
    let (workspace, owner) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let address = start(pool.clone()).await;
    let (_, refresh) = session(&pool, owner).await;
    let server = format!("http://{address}");
    tokio::task::spawn_blocking(move || {
        let device = Device::signed_in(&server, workspace, owner, &refresh);
        device.phone.sees("the workspace", |e| {
            e["link"] == "Online" && e["loaded"] == true
        });
        let made = json!({"t": "CreateProject", "name": "Website", "color": "#5E6AD2"});
        let project = device.ok(&made)["value"].clone();
        let task = json!({"t": "CreateTask", "project": project, "title": "Fix login"});
        let task = device.ok(&task)["value"].clone();
        let screens = json!([{"t": "Plans", "id": project}, {"t": "Task", "id": task}]);
        device.ok(&json!({"t": "Watch", "screens": screens}));

        let make = |name: &str, release: bool, day: Value| {
            json!({"t": "MakePlan", "project": project, "release": release, "name": name,
                "about": " Friends\ncan try it ", "day": day})
        };
        let refused = device.call(&make("  ", false, Value::Null));
        assert!(refused["error"].is_string(), "{refused}");
        let made = device.ok(&make("Beta", false, json!(40_000)))["value"].clone();
        device.ok(&make("1.0", true, Value::Null));
        device.ok(&make("1.1", true, Value::Null));
        let page = device
            .phone
            .sees("both kinds", |e| plan(e, "releases", "1.1").is_some());
        assert_eq!(page["canPlan"], true);
        let beta = plan(&page, "milestones", "Beta").unwrap();
        assert_eq!(beta["id"], made);
        assert_eq!(beta["about"], "Friends can try it");
        assert_eq!(
            (&beta["day"], &beta["reach"]),
            (&json!(40_000), &json!("Upcoming"))
        );
        let slip = device.call(&make("Slip", false, Value::Null));
        assert_eq!(slip["undo"], true);
        device
            .phone
            .sees("a slip", |e| plan(e, "milestones", "Slip").is_some());
        device.phone.forget();
        device.ok(&json!({"t": "Undo"}));
        device.phone.sees("it taken back", |e| {
            e["t"] == "Plans" && plan(e, "milestones", "Slip").is_none()
        });
        let id = |list, name| plan(&page, list, name).unwrap()["id"].clone();
        let (beta, first, second) = (
            id("milestones", "Beta"),
            id("releases", "1.0"),
            id("releases", "1.1"),
        );

        for (kind, value) in [("Milestone", &beta), ("Release", &first)] {
            let change = json!({"t": kind, "value": value});
            device.ok(&json!({"t": "EditTask", "id": task, "change": change}));
        }
        device.phone.sees("both on the task", |e| {
            e["milestone"]["name"] == "Beta" && e["release"]["name"] == "1.0"
        });
        device.phone.sees("the task on the page", |e| {
            plan(e, "releases", "1.0").is_some_and(|plan| plan["tasks"][0]["title"] == "Fix login")
        });

        // What is not done goes along to the next release, and all of it comes back at once.
        device.ok(&json!({"t": "Ship", "id": first, "rest": second}));
        device.phone.sees("it out", |e| {
            plan(e, "releases", "1.0").is_some_and(|p| p["reach"] == "Reached" && p["total"] == 0)
                && plan(e, "releases", "1.1").is_some_and(|p| p["total"] == 1)
        });
        device.phone.forget();
        device.ok(&json!({"t": "Undo"}));
        device.phone.sees("it planned again", |e| {
            plan(e, "releases", "1.0").is_some_and(|p| p["released"].is_null() && p["total"] == 1)
        });

        let edit = json!({"t": "EditPlan", "id": beta, "name": "Beta 2", "about": "",
            "day": null});
        device.ok(&edit);
        device.phone.sees("its new name", |e| {
            plan(e, "milestones", "Beta 2").is_some_and(|plan| plan["day"].is_null())
        });
        device.phone.forget();
        device.ok(&json!({"t": "RemovePlan", "id": beta}));
        device.phone.sees("it gone", |e| {
            e["t"] == "Plans" && e["milestones"] == json!([])
        });
        device.phone.sees("the task without it", |e| {
            e["t"] == "Task" && e["milestone"].is_null() && e["release"]["name"] == "1.0"
        });
    })
    .await
    .unwrap();
}
