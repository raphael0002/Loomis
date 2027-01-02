//! Sprints from the first to the next: made, planned, started, completed, removed.
use super::{
    tasks::{phone, task},
    *,
};

#[sqlx::test(migrations = "../../migrations")]
async fn a_sprint_is_planned_started_and_completed(pool: PgPool) {
    let (workspace, owner) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let address = start(pool.clone()).await;
    let (_, refresh) = session(&pool, owner).await;
    let server = format!("http://{address}");
    tokio::task::spawn_blocking(move || {
        let ada = phone(&server, workspace, owner, &refresh);
        let made = json!({"t": "CreateProject", "name": "Site", "color": "#5E6AD2"});
        let project = ada.ok(&made)["value"].clone();
        let [fix, write, sub] = ["Fix login", "Write the guide", "Pictures"].map(|title| task(&ada, &project, title));
        ada.ok(&json!({"t": "EditTask", "id": sub, "change": {"t": "Parent", "value": write}}));
        ada.ok(&json!({"t": "EditTask", "id": fix, "change": {"t": "Estimate", "value": 3}}));
        ada.ok(&json!({"t": "EditTask", "id": write, "change": {"t": "Estimate", "value": 5}}));
        ada.ok(&json!({"t": "EditTask", "id": write, "change": {"t": "Priority", "value": "High"}}));
        let no = |call: &Value, why: &str| assert_eq!(ada.call(call)["error"], why);
        let watch = |order: &str| {
            ada.phone.forget();
            ada.ok(&json!({"t": "Watch", "screens": [{"t": "Sprints", "id": project, "order": order}]}));
        };
        let titles = |event: &Value| -> Vec<String> {
            let all = event["backlog"].as_array().unwrap();
            all.iter().map(|one| one["task"]["title"].as_str().unwrap().to_owned()).collect()
        };
        watch("Smallest");
        ada.phone.sees("the backlog, smallest first, without sub-tasks", |e| {
            e["t"] == "Sprints" && titles(e) == ["Fix login", "Write the guide"]
        });
        watch("Priority");
        ada.phone.sees("the backlog by priority", |e| {
            e["t"] == "Sprints" && titles(e) == ["Write the guide", "Fix login"]
        });

        let first = ada.ok(&json!({"t": "MakeSprint", "project": project}))["value"].clone();
        ada.ok(&json!({"t": "EditTasks", "ids": [fix, write], "change": {"t": "Sprint", "value": first}}));
        let planned = ada.phone.sees("both tasks planned", |e| {
            e["t"] == "Sprints" && e["open"][0]["work"]["all"] == 8 && e["backlog"] == json!([])
                && e["open"][0]["numbered"] == "Sprint 1"
        });
        assert_eq!(planned["target"], first);
        assert_eq!(planned["open"][0]["running"], false);
        let today = planned["today"].as_i64().unwrap();
        assert_eq!(planned["open"][0]["length"], 14);

        let begin = |id: &Value, name: &str, ends: i64| {
            json!({"t": "StartSprint", "id": id, "name": name, "goal": "People can sign in", "ends": ends})
        };
        no(&begin(&first, "Launch", today + 56), "A sprint runs 1 to 56 days.");
        no(&begin(&first, &"x".repeat(61), today + 13), "Keep the name to 60 characters.");
        ada.ok(&begin(&first, "Launch", today + 13));
        let second = ada.ok(&json!({"t": "MakeSprint", "project": project}))["value"].clone();
        ada.ok(&json!({"t": "ToggleDone", "id": fix}));
        let running = ada.phone.sees("it runs, with how it goes", |e| {
            e["t"] == "Sprints" && e["open"][0]["running"] == true
                && e["open"][0]["work"]["done"] == 3
                && e["open"][0]["burn"]["days"].as_array().is_some_and(|days| !days.is_empty())
        });
        assert_eq!(running["open"][0]["name"], "Launch");
        assert_eq!(running["open"][0]["day"], 1);
        assert_eq!(running["open"][0]["work"]["percent"], 38);
        assert_eq!(running["open"][1]["starts"], today + 14);
        no(&begin(&second, "", today + 20), "A sprint is running. Complete it before the next one starts.");
        no(
            &json!({"t": "EditSprint", "id": second, "name": "", "goal": "", "starts": today + 5, "ends": today + 9}),
            "Those days overlap Launch.",
        );

        // Nobody completed it on its last day: it runs on, and the next one waits.
        ada.phone.forget();
        ada.ok(&json!({"t": "EditSprint", "id": first, "name": "Launch", "goal": "People can sign in", "starts": today - 15, "ends": today - 2}));
        ada.ok(&json!({"t": "EditSprint", "id": second, "name": "", "goal": "", "starts": today - 1, "ends": today + 12}));
        ada.phone.sees("it is two days over", |e| {
            e["t"] == "Sprints" && e["open"][0]["running"] == true && e["open"][0]["ends"] == today - 2
                && e["open"][0]["day"] == 14 && e["open"][1]["running"] == false
        });
        no(&begin(&second, "", today + 20), "A sprint is running. Complete it before the next one starts.");
        ada.phone.forget();
        let ended = json!({"t": "CompleteSprint", "id": first, "to": {"t": "Sprint", "id": second}});
        assert_eq!(ada.ok(&ended)["undo"], true);
        let after = ada.phone.sees("what was open moved on", |e| {
            e["t"] == "Sprints" && e["past"][0]["name"] == "Launch" && e["open"][0]["work"]["all"] == 5
        });
        assert_eq!(after["past"][0]["work"]["done"], 3);
        assert_eq!(after["usual"], 3);
        assert_eq!(after["open"][0]["over"], 2);
        ada.phone.forget();
        ada.ok(&json!({"t": "Undo"}));
        ada.phone.sees("it runs again", |e| {
            e["t"] == "Sprints" && e["open"][0]["name"] == "Launch" && e["open"][0]["work"]["all"] == 8
        });
        ada.ok(&json!({"t": "RemoveSprint", "id": second}));
        ada.ok(&json!({"t": "CompleteSprint", "id": first, "to": {"t": "New"}}));
        ada.phone.sees("a new sprint took the rest", |e| {
            e["t"] == "Sprints" && e["open"].as_array().is_some_and(|all| all.len() == 1)
                && e["open"][0]["id"] != second && e["open"][0]["work"]["unfinished"] == 1
        });
        ada.ok(&json!({"t": "SignOut"}));
        std::fs::remove_dir_all(&ada.dir).unwrap();
    })
    .await
    .unwrap();
}
