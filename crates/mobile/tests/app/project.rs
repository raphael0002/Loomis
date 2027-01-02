//! A project's settings: its name, lead, dates and people, and putting it away.
use super::{tasks::phone, *};

#[sqlx::test(migrations = "../../migrations")]
async fn a_project_is_changed_and_put_away(pool: PgPool) {
    let (workspace, ada) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let ben = member(&pool, workspace, "ben", "member").await;
    let gus = member(&pool, workspace, "gus", "guest").await;
    let address = start(pool.clone()).await;
    let (_, hers) = session(&pool, ada).await;
    let (_, his) = session(&pool, ben).await;
    let server = format!("http://{address}");
    tokio::task::spawn_blocking(move || {
        let hers = phone(&server, workspace, ada, &hers);
        let his = phone(&server, workspace, ben, &his);
        let made = json!({"t": "CreateProject", "name": "Website", "color": "#5E6AD2"});
        let project = hers.ok(&made)["value"].clone();
        let watch =
            json!({"t": "Watch", "screens": [{"t": "Settings", "id": project}, {"t": "Projects"}]});
        let page = |of: &Device, what: &str, seen: &dyn Fn(&Value) -> bool| {
            of.phone.sees(what, |e| e["t"] == "Settings" && seen(e))
        };
        let edit = |of: &Device, change: Value| {
            of.phone.forget();
            of.call(&json!({"t": "EditProject", "id": project, "change": change}))
        };
        hers.ok(&watch);
        let first = page(&hers, "the project", &|e| e["canManage"] == true);
        assert_eq!(first["healthSet"], false);
        let today = first["today"].as_i64().unwrap();

        assert_eq!(
            edit(&hers, json!({"t": "Name", "value": "New site"}))["undo"],
            true
        );
        page(&hers, "the new name", &|e| {
            e["project"]["name"] == "New site"
        });
        assert!(edit(&hers, json!({"t": "Name", "value": " "}))["error"].is_string());
        let dates =
            |start: i64, target: i64| json!({"t": "Dates", "start": start, "target": target});
        assert_eq!(
            edit(&hers, dates(today, today - 1))["error"],
            "The target has to be on or after the start."
        );
        assert_eq!(edit(&hers, dates(today, today + 30))["error"], Value::Null);
        page(&hers, "its dates", &|e| e["target"] == today + 30);
        edit(&hers, json!({"t": "Health", "value": "AtRisk"}));
        page(&hers, "its health", &|e| {
            e["health"] == "AtRisk" && e["healthSet"] == true
        });

        // A guest cannot lead; whoever does gets the role, and one Undo takes both back.
        assert!(edit(&hers, json!({"t": "Lead", "value": gus}))["error"].is_string());
        edit(&hers, json!({"t": "Lead", "value": ben}));
        let role = |e: &Value, user: UserId| {
            let team = e["team"].as_array().unwrap().iter();
            team.clone()
                .find(|one| one["person"]["id"] == json!(user))
                .map(|one| one["role"].clone())
        };
        page(&hers, "Ben leads", &|e| {
            e["lead"]["id"] == json!(ben) && role(e, ben) == Some(json!("Lead"))
        });
        hers.phone.forget();
        hers.ok(&json!({"t": "Undo"}));
        page(&hers, "the lead from before", &|e| {
            e["lead"] == first["lead"] && role(e, ben).is_none()
        });

        // Ben reads it and changes nothing until he leads it.
        let give = |user: UserId, role: Value| {
            hers.call(
                &json!({"t": "SetProjectRole", "project": project, "user": user, "role": role}),
            )
        };
        assert_eq!(give(ben, json!("Viewer"))["error"], Value::Null);
        his.ok(&watch);
        page(&his, "it read only", &|e| {
            e["canManage"] == false && e["canImport"] == false
        });
        assert_eq!(
            edit(&his, json!({"t": "Archived", "value": true}))["error"],
            "Only admins and the lead can change New site."
        );
        assert!(give(gus, json!("Lead"))["error"].is_string());
        assert_eq!(give(gus, json!("Viewer"))["error"], Value::Null);
        assert_eq!(give(ben, json!("Lead"))["error"], Value::Null);
        let led = page(&his, "it to change", &|e| {
            e["canManage"] == true && role(e, gus).is_some()
        });
        assert_eq!(
            led["team"]
                .as_array()
                .unwrap()
                .iter()
                .find(|one| one["person"]["id"] == json!(gus))
                .unwrap()["canLead"],
            false
        );

        edit(&his, json!({"t": "Archived", "value": true}));
        let shelf = |of: &Device, what: &str, seen: &dyn Fn(&Value) -> bool| {
            of.phone.sees(what, |e| e["t"] == "Projects" && seen(e));
        };
        shelf(&hers, "it put away", &|e| {
            e["projects"] == json!([]) && e["archived"][0]["id"] == project
        });
        assert!(edit(&hers, json!({"t": "Name", "value": "Other"}))["error"].is_string());
        edit(&hers, json!({"t": "Archived", "value": false}));
        shelf(&hers, "it back", &|e| {
            e["archived"] == json!([]) && e["projects"][0]["project"]["id"] == project
        });

        // Tasks from another tracker: read first, then made, and none twice.
        page(&hers, "it open to an import", &|e| e["canImport"] == true);
        let path = std::env::temp_dir().join(format!("{}-export.csv", uuid::Uuid::now_v7()));
        std::fs::write(&path, "Title,Status\nPaint,Done\n,Todo\nSweep,Todo\n").unwrap();
        let read = hers.ok(&json!({"t": "ReadImport", "project": project, "path": path}));
        let seen = &read["value"];
        assert_eq!(seen["format"], "csv");
        assert_eq!(seen["tasks"], 2);
        assert_eq!(seen["first"], json!(["Paint", "Sweep"]));
        assert_eq!(seen["leftOut"], "Row 3 has no title and will be left out.");
        assert_eq!(seen["problem"], Value::Null);
        let lands = seen["lands"].as_array().unwrap();
        assert!(
            lands
                .iter()
                .all(|to| to["tasks"] == 1 && to["name"].is_string())
                && lands.len() == 2,
            "{lands:?}"
        );
        let jira = json!({"t": "ReadImport", "project": project, "path": path, "format": "jira"});
        let none = &hers.ok(&jira)["value"];
        assert!(
            none["problem"].as_str().unwrap().contains("Summary"),
            "{none}"
        );
        let import = json!({"t": "Import", "project": project, "path": path, "format": "csv"});
        assert_eq!(hers.ok(&import)["value"], "Imported 2 tasks into New site");
        assert_eq!(
            hers.ok(&import)["value"],
            "All 2 tasks were already here, so nothing changed"
        );
        std::fs::remove_file(&path).unwrap();
        assert_eq!(
            hers.call(&import)["error"],
            "This file could not be read. Choose another."
        );
    })
    .await
    .unwrap();
}
