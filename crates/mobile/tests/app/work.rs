//! Time, approvals, Reports, a project's standing and its Timeline.
use domain::{Day, MilestoneId, ProjectId, RateId, SortKey};
use protocol::BudgetKind;

use super::*;

/// Someone signed in on a phone, online with everything here.
fn phone(server: &str, workspace: WorkspaceId, user: UserId, refresh: &str) -> Device {
    let device = Device::signed_in(server, workspace, user, refresh);
    device.phone.sees("the workspace", |e| {
        e["link"] == "Online" && e["loaded"] == true
    });
    device
}

fn project(device: &Device) -> Value {
    let made = json!({"t": "CreateProject", "name": "Website", "color": "#5E6AD2"});
    device.ok(&made)["value"].clone()
}

/// Members see only the projects they are in.
fn join(desktop: &client::Engine, project: &Value, user: UserId) {
    let op = Op::SetProjectRole {
        project: project.as_str().unwrap().parse().unwrap(),
        user,
        role: Some(domain::ProjectRole::Member),
    };
    desktop.mutate(op).unwrap();
}

fn watch(device: &Device, screens: &Value) {
    device.ok(&json!({"t": "Watch", "screens": screens}));
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_week_is_logged_sent_and_decided(pool: PgPool) {
    let (workspace, owner) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let ben = member(&pool, workspace, "ben", "member").await;
    let address = start(pool.clone()).await;
    let (_, adas) = session(&pool, owner).await;
    let (_, bens) = session(&pool, ben).await;
    let (token, _) = session(&pool, owner).await;
    let cache = TempCache::new();
    let desktop = engine(address, workspace, owner, &token, &cache);
    let server = format!("http://{address}");
    let there = server.clone();
    let (ada, project) = tokio::task::spawn_blocking(move || {
        let ada = phone(&there, workspace, owner, &adas);
        let project = project(&ada);
        (ada, project)
    })
    .await
    .unwrap();
    let id: ProjectId = project.as_str().unwrap().parse().unwrap();
    wait_for(&desktop, "the project", |m| m.project(id).is_some()).await;
    join(&desktop, &project, ben);
    tokio::task::spawn_blocking(move || {
        let task = ada.ok(
            &json!({"t": "CreateTask", "project": project, "title": "Fix login",
            "assignee": ben}),
        )["value"]
            .clone();
        // A step is a task under a task.
        let step = json!({"t": "CreateTask", "project": project, "title": "Try Safari",
            "parent": task});
        let step = ada.ok(&step)["value"].clone();
        watch(&ada, &json!([{"t": "Task", "id": task}]));
        let open = ada
            .phone
            .sees("the step", |e| e["subtasks"][0]["id"] == step);
        assert_eq!(
            open["task"]["subtasks"],
            json!({"done": 0, "total": 1, "percent": 0})
        );
        watch(&ada, &json!([{"t": "Reports"}, {"t": "Home"}]));

        let ben_phone = phone(&server, workspace, ben, &bens);
        let screens = json!([{"t": "Time"}, {"t": "Home"}, {"t": "Tasks"}, {"t": "Inbox"}]);
        watch(&ben_phone, &screens);
        ben_phone.phone.sees("the task", |e| {
            e["t"] == "Tasks" && e["groups"][0]["tasks"][0]["id"] == task
        });
        let told = ben_phone
            .phone
            .sees("word of it", |e| e["items"][0]["kind"] == "Assigned");
        assert_eq!(told["items"][0]["task"]["id"], task);
        assert_eq!(told["items"][0]["message"], Value::Null);
        let word = format!("## @ben-{ben}\nlook");
        ada.ok(&json!({"t": "Comment", "task": task, "body": word}));
        ben_phone
            .phone
            .sees("a mention", |e| e["items"][0]["kind"] == "Mention");
        let time = ben_phone.phone.sees("Time", |e| e["t"] == "Time");
        let today = time["today"].as_i64().unwrap();
        let monday = time["weeks"][0]["monday"].as_i64().unwrap();
        let weeks = time["weeks"].as_array().unwrap();
        assert_eq!(weeks.len(), 5);
        for (back, week) in (0..).zip(weeks) {
            assert_eq!(week["monday"], monday - 7 * back);
            assert_eq!(week["days"].as_array().unwrap().len(), 7);
            assert_eq!(
                (&week["approval"], &week["canSubmit"]),
                (&json!("Open"), &json!(true))
            );
        }
        assert_eq!(weeks[0]["target"], 2400);

        let log = |minutes: i64, day: i64| {
            ben_phone.call(&json!({"t": "LogMinutes", "task": task, "minutes": minutes,
                "day": day, "note": " pairing "}))
        };
        assert_eq!(log(90, today)["undo"], true);
        let at = usize::try_from(today - monday).unwrap();
        let entry = ben_phone.phone.sees("the entry", |e| {
            e["t"] == "Time" && e["weeks"][0]["days"][at]["minutes"] == 90
        })["weeks"][0]["days"][at]
            .clone();
        assert_eq!(entry["split"][0]["minutes"], 90);
        assert_eq!(entry["split"][0]["project"]["id"], project);
        let entry = entry["entries"][0].clone();
        assert_eq!(
            (&entry["note"], &entry["locked"]),
            (&json!("pairing"), &json!(false))
        );
        ben_phone.phone.sees("it on Home", |e| {
            e["t"] == "Home" && e["split"][0]["minutes"] == 90 && e["week"]["total"] == 90
        });
        for (minutes, day, why) in [
            (0, today, "Time is between 1 minute and 24 hours."),
            (70_000, today, "Time is between 1 minute and 24 hours."),
            (1400, today, "A day holds 24 hours at most."),
            (
                60,
                today + 30,
                "Time can be logged from 1 year back to 1 week ahead.",
            ),
        ] {
            assert_eq!(log(minutes, day)["error"], why);
        }
        // Undo takes logged time out again.
        assert_eq!(log(30, today)["undo"], true);
        ben_phone.ok(&json!({"t": "Undo"}));
        ben_phone.phone.sees("only the first", |e| {
            e["t"] == "Time" && e["weeks"][0]["total"] == 90
        });
        let edit = json!({"t": "EditEntry", "id": entry["id"], "minutes": 120, "note": "more"});
        assert_eq!(ben_phone.ok(&edit)["undo"], true);
        // It moves to another day, but not to one that no time can stand on.
        let moved = |day: i64| {
            json!({"t": "EditEntry", "id": entry["id"], "minutes": 120, "note": "more", "day": day})
        };
        assert_eq!(
            ben_phone.call(&moved(today + 30))["error"],
            "Time can be logged from 1 year back to 1 week ahead."
        );
        ben_phone.phone.forget();
        assert_eq!(ben_phone.ok(&moved(today - 30))["undo"], true);
        ben_phone.phone.sees("it on another day", |e| {
            e["t"] == "Time" && e["weeks"][0]["total"] == 0
        });
        ben_phone.phone.forget();
        ben_phone.ok(&json!({"t": "Undo"}));
        ben_phone.phone.sees("it back", |e| {
            e["t"] == "Time" && e["weeks"][0]["total"] == 120
        });

        // Sent, taken back by Undo, and sent again.
        let submit = json!({"t": "SubmitWeek", "monday": monday});
        let state = |approval: &'static str| {
            move |e: &Value| e["t"] == "Time" && e["weeks"][0]["approval"] == approval
        };
        assert_eq!(ben_phone.ok(&submit)["undo"], true);
        let sent = ben_phone.phone.sees("it sent", state("Sent"));
        assert_eq!(sent["weeks"][0]["canSubmit"], false);
        assert_eq!(sent["weeks"][0]["days"][at]["entries"][0]["locked"], true);
        assert_eq!(
            ben_phone.call(&edit)["error"],
            "That week was sent for approval, so its time stands."
        );
        assert_eq!(
            ben_phone.call(&json!({"t": "StartTimer", "task": task}))["error"],
            "That week was sent for approval, so its time stands."
        );
        ada.phone.sees("the first try", |e| {
            e["t"] == "Reports" && e["approvals"][0].is_object()
        });
        ada.phone.forget();
        ben_phone.phone.forget();
        ben_phone.ok(&json!({"t": "Undo"}));
        ben_phone.phone.sees("it open", state("Open"));
        ada.phone.sees("it taken back", |e| {
            e["t"] == "Reports" && e["approvals"] == json!([])
        });
        ada.phone.forget();
        let tuesday = json!({"t": "SubmitWeek", "monday": monday + 1});
        assert_eq!(
            ben_phone.call(&tuesday)["error"],
            "Loomis did not expect that here."
        );
        ben_phone.ok(&submit);

        let waits = ada.phone.sees("the week", |e| {
            e["t"] == "Reports" && e["approvals"][0].is_object()
        });
        assert_eq!(waits["canApprove"], true);
        let week = &waits["approvals"][0];
        assert_eq!(
            (&week["user"]["id"], &week["monday"]),
            (&json!(ben), &json!(monday))
        );
        assert_eq!((&week["note"], &week["minutes"]), (&json!(""), &json!(120)));
        ada.phone.sees("the count", |e| e["approvals"] == 1);
        ada.phone.sees("it on Home", |e| {
            e["needs"][0]["t"] == "Weeks" && e["needs"][0]["people"][0]["id"] == json!(ben)
        });
        let decide = |device: &Device| {
            device.call(&json!({"t": "DecideWeek", "user": ben, "monday": monday,
                "approve": false, "note": "Friday is missing"}))
        };
        // Nobody decides their own.
        assert_eq!(
            decide(&ben_phone)["error"],
            "That week no longer waits for you."
        );
        let reply = decide(&ada);
        assert_eq!(
            (&reply["error"], &reply["undo"]),
            (&Value::Null, &json!(false))
        );
        let back = ben_phone.phone.sees("it back", state("Returned"));
        assert_eq!(back["weeks"][0]["note"], "Friday is missing");
        assert_eq!(back["weeks"][0]["canSubmit"], true);
        ada.phone.sees("nothing waiting", |e| {
            e["t"] == "Reports" && e["approvals"] == json!([])
        });
        // Taking it back again would lose what was said about it.
        assert_eq!(ben_phone.ok(&submit)["undo"], false);
        for device in [ada, ben_phone] {
            std::fs::remove_dir_all(&device.dir).ok();
        }
    })
    .await
    .unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn budgets_and_plans_show_to_those_who_may_see_them(pool: PgPool) {
    let (workspace, owner) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let ben = member(&pool, workspace, "ben", "member").await;
    let address = start(pool.clone()).await;
    let (token, _) = session(&pool, owner).await;
    let (_, adas) = session(&pool, owner).await;
    let (_, bens) = session(&pool, ben).await;
    let cache = TempCache::new();
    let desktop = engine(address, workspace, owner, &token, &cache);
    let server = format!("http://{address}");
    let there = server.clone();
    let (ada, project, task, today) = tokio::task::spawn_blocking(move || {
        let ada = phone(&there, workspace, owner, &adas);
        let project = project(&ada);
        watch(
            &ada,
            &json!([{"t": "Project", "id": project, "facts": true}]),
        );
        let open = ada.phone.sees("it", |e| e["t"] == "Project");
        let today = open["today"].as_i64().unwrap();
        assert_eq!(open["standing"]["used"], Value::Null);
        assert_eq!(open["standing"]["budget"], Value::Null);
        let task = ada.ok(
            &json!({"t": "CreateTask", "project": project, "title": "Fix login",
            "due": today + 9}),
        )["value"]
            .clone();
        (ada, project, task, today)
    })
    .await
    .unwrap();

    let id: ProjectId = project.as_str().unwrap().parse().unwrap();
    let issue: IssueId = task.as_str().unwrap().parse().unwrap();
    let day = |n: i64| Day::from_days(i32::try_from(today + n).unwrap());
    let goal = MilestoneId::from_uuid(Uuid::now_v7());
    wait_for(&desktop, "the task", |m| m.issue(issue).is_some()).await;
    let ops = [
        Op::SetRate {
            id: RateId::from_uuid(Uuid::now_v7()),
            user: owner,
            project: None,
            cost_minor: 60_000,
            bill_minor: None,
            from: Day::from_days(20_000),
        },
        Op::SetBudget {
            project: id,
            kind: BudgetKind::Money,
            amount: Some(100_000),
        },
        Op::CreateMilestone {
            id: goal,
            project: id,
            name: "Beta".into(),
            target: Some(day(5)),
            sort_key: SortKey::spread(1).unwrap().remove(0),
            description: String::new(),
            kind: domain::MilestoneKind::Goal,
        },
        Op::UpdateIssue {
            id: issue,
            patch: IssuePatch {
                milestone: Some(protocol::Set::To(goal)),
                ..IssuePatch::default()
            },
        },
    ];
    for op in ops {
        desktop.mutate(op).unwrap();
    }
    join(&desktop, &project, ben);
    tokio::task::spawn_blocking(move || {
        // Two hours at $600 against $1,000.
        ada.ok(&json!({"t": "LogMinutes", "task": task, "minutes": 120, "day": today}));
        let open = ada.phone.sees("the budget", |e| {
            e["standing"]["used"] == 120 && e["standing"]["next"].is_object()
        });
        let standing = &open["standing"];
        assert_eq!(standing["budget"], "$1,200 of $1,000");
        assert_eq!(standing["lasts"], json!({"t": "UsedUp"}));
        assert_eq!(standing["next"]["name"], "Beta");
        // $10,000 lasts at the pace of the project's own report: $300 a week.
        let budget = |amount| Op::SetBudget {
            project: id,
            kind: BudgetKind::Money,
            amount: Some(amount),
        };
        ada.phone.forget();
        desktop.mutate(budget(1_000_000)).unwrap();
        let open = ada.phone.sees("a day it lasts to", |e| {
            e["standing"]["lasts"]["t"] == "Until"
        });
        assert_eq!(open["standing"]["used"], 12);
        assert_eq!(open["standing"]["budget"], "$1,200 of $10,000");
        // 8,800 left at 300 a week.
        assert_eq!(open["standing"]["lasts"]["day"], today + 205);
        desktop.mutate(budget(100_000)).unwrap();

        watch(
            &ada,
            &json!([{"t": "Home"}, {"t": "Reports"}, {"t": "Timeline", "id": project}]),
        );
        let home = ada.phone.sees("both needs", |e| {
            e["t"] == "Home" && e["needs"].as_array().is_some_and(|needs| needs.len() == 2)
        });
        let (late, over) = (&home["needs"][0], &home["needs"][1]);
        assert_eq!(
            (&late["t"], &late["project"]["id"]),
            (&json!("Late"), &project)
        );
        assert_eq!(late["risk"]["task"], task);
        assert_eq!(
            (&over["t"], &over["standing"]["used"]),
            (&json!("Budget"), &json!(120))
        );

        let plan = ada.phone.sees("the plan", |e| {
            e["t"] == "Timeline" && e["risk"].is_object()
        });
        let risk = &plan["risk"];
        assert_eq!(
            (&risk["title"], &risk["count"]),
            (&json!("Fix login"), &json!(1))
        );
        assert_eq!(risk["ends"], today + 9);
        assert_eq!(risk["milestone"]["day"], today + 5);
        assert_eq!(plan["bars"][0]["task"]["id"], task);
        assert_eq!(
            (&plan["bars"][0]["end"], &plan["bars"][0]["percent"]),
            (&json!(today + 9), &json!(0))
        );
        assert_eq!(plan["canPlan"], true);
        ada.phone.forget();
        let later = json!({"t": "MoveMilestone", "id": goal, "day": today + 10});
        assert_eq!(ada.ok(&later)["undo"], true);
        ada.phone.sees("it fits", |e| {
            e["t"] == "Timeline" && e["risk"].is_null() && e["milestones"][0]["day"] == today + 10
        });
        ada.phone.forget();
        ada.ok(&json!({"t": "Undo"}));
        ada.phone.sees("the risk again", |e| {
            e["t"] == "Timeline" && e["risk"].is_object()
        });

        let reports = ada.phone.sees("the figures", |e| {
            e["t"] == "Reports" && e["measures"][2]["values"][7] == 120_000
        });
        let weeks = reports["weeks"].as_array().unwrap();
        assert_eq!((weeks.len(), &weeks[7]), (8, &json!(today - 6)));
        let kinds: Vec<_> = reports["measures"]
            .as_array()
            .unwrap()
            .iter()
            .map(|measure| measure["kind"].clone())
            .collect();
        assert_eq!(kinds, ["Finished", "Hours", "Spent"]);
        assert_eq!(reports["measures"][1]["shown"][7], "2h");
        assert_eq!(reports["measures"][2]["shown"][7], "$1.2k");
        assert_eq!(
            reports["measures"][0]["values"].as_array().unwrap().len(),
            8
        );
        assert_eq!(reports["projects"][0]["used"], 120);

        // A member without a view of money sees the plan and nothing of the budget.
        let ben = phone(&server, workspace, ben, &bens);
        watch(
            &ben,
            &json!([{"t": "Home"}, {"t": "Reports"}, {"t": "Projects"}]),
        );
        let reports = ben.phone.sees("their figures", |e| {
            e["t"] == "Reports" && e["projects"][0].is_object() && e["measures"][0].is_object()
        });
        let standing = &reports["projects"][0];
        assert_eq!(standing["used"], Value::Null);
        assert_eq!(standing["budget"], Value::Null);
        assert_eq!(standing["lasts"], Value::Null);
        assert_eq!(standing["next"]["name"], "Beta");
        assert_eq!(reports["measures"].as_array().unwrap().len(), 2);
        assert_eq!(reports["canApprove"], false);
        let home = ben.phone.sees("Home", |e| e["t"] == "Home");
        let needs = home["needs"].as_array().unwrap();
        assert!(needs.iter().all(|need| need["t"] != "Budget"), "{needs:?}");
        for device in [ada, ben] {
            std::fs::remove_dir_all(&device.dir).ok();
        }
    })
    .await
    .unwrap();
}
