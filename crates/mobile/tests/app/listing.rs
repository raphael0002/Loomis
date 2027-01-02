//! The tasks of a project as a list: filters, groups, order, saved views and several at once.
use super::{
    tasks::{phone, task},
    *,
};

#[sqlx::test(migrations = "../../migrations")]
async fn a_list_is_filtered_grouped_saved_and_changed_at_once(pool: PgPool) {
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
        let add = |title: &str, priority: &str| {
            let new = json!({"t": "CreateTask", "project": project, "title": title,
                "priority": priority});
            ada.ok(&new)["value"].clone()
        };
        let (one, two, three) = (add("One", "Low"), add("Two", "Urgent"), add("Three", "Low"));
        ada.ok(&json!({"t": "Watch", "screens": [{"t": "List", "id": project}]}));
        let names = |e: &Value| -> Vec<(String, Vec<String>)> {
            let word = |v: &Value| v.as_str().unwrap().to_owned();
            let groups = e["groups"].as_array().unwrap().iter();
            groups
                .map(|group| {
                    let tasks = group["tasks"].as_array().unwrap().iter();
                    (word(&group["name"]), tasks.map(|t| word(&t["title"])).collect())
                })
                .collect()
        };
        let list = |what: &str, seen: &dyn Fn(&Value) -> bool| {
            ada.phone.sees(what, |e| e["t"] == "List" && seen(e))
        };
        // Only what is said after a step counts as its answer.
        let step = |call: Value| {
            ada.phone.forget();
            ada.ok(&call)
        };
        let all = |titles: &[&str]| titles.iter().map(|t| (*t).to_owned()).collect::<Vec<_>>();
        let first = list("three tasks", &|e| names(e).iter().map(|g| g.1.len()).sum::<usize>() == 3);
        assert_eq!(names(&first).len(), 1);
        assert_eq!(first["showing"]["group"], "Status");

        // Filters combine, and what is chosen within one of them are alternatives.
        let show = |showing: Value| {
            step(json!({"t": "ShowAs", "project": project, "showing": showing}));
        };
        show(json!({"priorities": ["Low", "High"], "assignees": [null], "order": "Newest", "group": "None"}));
        let low = list("two of them", &|e| e["showing"]["order"] == "Newest");
        assert_eq!(names(&low), [(String::new(), all(&["Three", "One"]))]);
        show(json!({"due": ["Overdue"]}));
        list("none of them", &|e| e["groups"] == json!([]));
        show(json!({"due": ["Undated"], "sprints": [null], "milestones": [null], "releases": [null], "group": "Milestone"}));
        let undated = list("all of them", &|e| e["showing"]["group"] == "Milestone");
        assert_eq!(names(&undated)[0].0, "No milestone");
        show(json!({"group": "Release"}));
        let released = list("all of them", &|e| e["showing"]["group"] == "Release");
        assert_eq!(names(&released)[0].0, "No release");

        // One month or week shows only what is due in it, or was made in it.
        ada.ok(&json!({"t": "EditTask", "id": one, "change": {"t": "Due", "value": 21_914}}));
        let month = json!({"every": "Month", "first": 21_914});
        show(json!({"group": "None", "period": month}));
        let due = list("one of them", &|e| e["showing"]["period"]["every"] == "Month");
        assert_eq!(names(&due), [(String::new(), all(&["One"]))]);
        show(json!({"group": "None", "period": month, "countBy": "Made"}));
        list("none of them", &|e| {
            e["showing"]["countBy"] == "Made" && e["groups"] == json!([])
        });
        ada.ok(&json!({"t": "EditTask", "id": one, "change": {"t": "Due", "value": null}}));

        // A saved view keeps its filter, group and order under a name.
        let showing = json!({"priorities": ["Low"], "milestones": [null], "releases": [null],
            "group": "Priority", "order": "Newest"});
        let save = |id: &Value, name: &str| {
            ada.call(&json!({"t": "SaveView", "project": project, "id": id, "name": name,
                "showing": showing, "layout": "List"}))
        };
        assert_eq!(save(&Value::Null, " ")["error"], "Give the view a name first.");
        let view = save(&Value::Null, "Small things")["value"].clone();
        let saved = list("the view", &|e| e["views"][0]["name"] == "Small things");
        assert_eq!(saved["views"][0]["id"], view);
        assert_eq!(saved["views"][0]["showing"]["priorities"], json!(["Low"]));
        assert_eq!(saved["views"][0]["showing"]["milestones"], json!([null]));
        assert_eq!(saved["views"][0]["showing"]["releases"], json!([null]));
        assert_eq!(saved["views"][0]["showing"]["saved"], view);
        assert_eq!(save(&view, "Quick wins")["value"], view);
        list("its new name", &|e| e["views"][0]["name"] == "Quick wins");
        assert_eq!(step(json!({"t": "RemoveView", "id": view}))["undo"], true);
        list("it gone", &|e| e["views"] == json!([]));
        step(json!({"t": "Undo"}));
        list("it back", &|e| e["views"][0]["id"] == view);

        // Several at once are one step to take back.
        show(json!({"group": "Priority"}));
        let ids = json!([one, two]);
        step(json!({"t": "EditTasks", "ids": ids, "change": {"t": "Priority", "value": "High"}}));
        let changed = list("both changed", &|e| names(e)[0].1.len() == 2);
        assert_eq!(changed["groups"][0]["priority"], "High");
        step(json!({"t": "Undo"}));
        list("both back", &|e| e["groups"][0]["priority"] == "Urgent");
        show(json!({}));
        let done = json!({"t": "MoveTasks", "ids": [one, three], "to": {"t": "Done"}});
        step(done.clone());
        let moved = list("two done", &|e| {
            names(e).last().is_some_and(|g| g.1 == all(&["One", "Three"]))
        });
        assert_eq!(names(&moved)[0].1, all(&["Two"]));
        assert_eq!(ada.call(&done)["error"], "They are already done.");
        ada.phone.sees("everything sent", |e| e["waiting"] == 0);
        ada.ok(&json!({"t": "SignOut"}));
        std::fs::remove_dir_all(&ada.dir).unwrap();
    })
    .await
    .unwrap();
}

/// A role can change tasks and not their dates.
#[sqlx::test(migrations = "../../migrations")]
async fn dates_need_the_timeline(pool: PgPool) {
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
        let role = json!({"t": "SetProjectRole", "project": project, "user": ben, "role": "Member"});
        ada.ok(&role);
        ada.ok(&json!({"t": "Watch", "screens": [{"t": "Roles"}]}));
        let roles = ada.phone.sees("the roles", |e| e["t"] == "Roles");
        let mut roles = roles["roles"].as_array().unwrap().iter();
        let plain = roles.find(|role| role["name"] == "Member").unwrap();
        let save = json!({"t": "SaveRole", "id": plain["id"], "copyOf": null, "name": "Member",
            "about": plain["about"], "rights": [{"permission": "PlanTimeline", "level": "No"}]});
        ada.ok(&save);
        let (one, two) = (task(&ada, &project, "One"), task(&ada, &project, "Two"));
        let his = phone(&server, workspace, ben, &bens);
        let list = json!({"t": "Watch", "screens": [{"t": "List", "id": project}]});
        let plans = [(&ada, true), (&his, false)];
        for (device, may) in plans {
            device.ok(&list);
            let shown = device.phone.sees("both tasks", |e| {
                e["t"] == "List" && e["groups"][0]["tasks"][1].is_object()
            });
            assert_eq!(shown["options"]["canPlan"], may);
            assert_eq!(shown["groups"][0]["tasks"][0]["canPlan"], may);
            assert_eq!(shown["groups"][0]["tasks"][0]["canEdit"], true);
        }
        let no = "You can't change dates in this project.";
        let ids = json!([one, two]);
        for change in [
            json!({"t": "Due", "value": 21_914}),
            json!({"t": "DueAt", "day": 21_914, "minute": 600}),
            json!({"t": "Start", "value": 21_914}),
        ] {
            for call in [
                json!({"t": "EditTask", "id": one, "change": change}),
                json!({"t": "EditTasks", "ids": ids, "change": change}),
            ] {
                assert_eq!(his.call(&call)["error"], no, "{call}");
            }
        }
        let new = json!({"t": "CreateTask", "project": project, "title": "Three", "due": 21_914});
        assert_eq!(his.call(&new)["error"], no);

        // How many were changed is told, without those that are like that already.
        let urgent = |ids: &Value| {
            his.call(&json!({"t": "EditTasks", "ids": ids, "change": {"t": "Priority", "value": "High"}}))
        };
        assert_eq!(urgent(&json!([one]))["value"], 1);
        assert_eq!(urgent(&ids)["value"], 1);
        assert_eq!(urgent(&ids)["error"], "They are already like that.");
        let done = |ids: Value| his.ok(&json!({"t": "MoveTasks", "ids": ids, "to": {"t": "Done"}}));
        assert_eq!(done(json!([one]))["value"], 1);
        assert_eq!(done(ids.clone())["value"], 1);
        for device in [ada, his] {
            device.phone.sees("everything sent", |e| e["waiting"] == 0);
            device.ok(&json!({"t": "SignOut"}));
            std::fs::remove_dir_all(&device.dir).unwrap();
        }
    })
    .await
    .unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn milestones_of_one_name_are_groups_apart(pool: PgPool) {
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
        let betas = [21_914, 21_950].map(|day| {
            let plan = json!({"t": "MakePlan", "project": project, "release": false,
                "name": "Beta", "about": "", "day": day});
            ada.ok(&plan)["value"].clone()
        });
        for (title, beta) in ["One", "Two"].into_iter().zip(&betas) {
            let id = task(&ada, &project, title);
            let change = json!({"t": "Milestone", "value": beta});
            ada.ok(&json!({"t": "EditTask", "id": id, "change": change}));
        }
        task(&ada, &project, "Three");
        ada.ok(&json!({"t": "ShowAs", "project": project, "showing": {"group": "Milestone"}}));
        ada.ok(&json!({"t": "Watch", "screens": [{"t": "List", "id": project}]}));
        let shown = ada.phone.sees("three groups", |e| {
            e["t"] == "List" && e["groups"].as_array().is_some_and(|all| all.len() == 3)
        });
        let plans: Vec<_> = (0..3)
            .map(|at| shown["groups"][at]["plan"].clone())
            .collect();
        assert_eq!(plans, [betas[0].clone(), betas[1].clone(), Value::Null]);
        ada.phone.sees("everything sent", |e| e["waiting"] == 0);
        ada.ok(&json!({"t": "SignOut"}));
        std::fs::remove_dir_all(&ada.dir).unwrap();
    })
    .await
    .unwrap();
}
