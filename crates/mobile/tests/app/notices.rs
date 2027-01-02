//! What happened on one's tasks and weeks, links to a task by its key, and choices for email.
use domain::{CommentId, Day, TimeEntryId, week_start};

use super::*;

async fn on_phone<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> T {
    tokio::task::spawn_blocking(work).await.unwrap()
}

fn has(event: &Value, kind: &str, read: bool) -> bool {
    let items = event["items"].as_array();
    event["t"] == "Inbox"
        && items.is_some_and(|i| i.iter().any(|i| i["kind"] == kind && i["read"] == read))
}

fn item(event: &Value, kind: &str) -> Value {
    let items = event["items"].as_array().unwrap();
    items.iter().find(|i| i["kind"] == kind).unwrap().clone()
}

#[sqlx::test(migrations = "../../migrations")]
async fn what_happens_on_a_task_or_week_is_told(pool: PgPool) {
    let (workspace, ada) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    // Admins decide on each other's weeks.
    let ben = member(&pool, workspace, "ben", "admin").await;
    let address = start(pool.clone()).await;
    let (_, refresh) = session(&pool, ada).await;
    let (token, _) = session(&pool, ben).await;
    let cache = TempCache::new();
    let desktop = engine(address, workspace, ben, &token, &cache);
    let server = format!("http://{address}");
    let (device, task) = on_phone(move || {
        let device = Device::signed_in(&server, workspace, ada, &refresh);
        device.phone.sees("the workspace", |e| {
            e["link"] == "Online" && e["loaded"] == true
        });
        device.ok(&json!({"t": "Away", "away": false}));
        let made = json!({"t": "CreateProject", "name": "Website", "color": "#5E6AD2"});
        let project = device.ok(&made)["value"].clone();
        let made = json!({"t": "CreateTask", "project": project, "title": "Fix login",
            "assignee": ada});
        let task = device.ok(&made)["value"].clone();
        device.ok(&json!({"t": "Watch", "screens": [{"t": "Inbox"}]}));
        (device, task)
    })
    .await;
    let issue: IssueId = task.as_str().unwrap().parse().unwrap();
    wait_for(&desktop, "the task", |m| {
        m.issue(issue).is_some_and(|i| i.number > 0)
    })
    .await;
    let monday = week_start(Day::from_ms(client::now_ms()));
    let done = {
        let model = desktop.model();
        let project = model.issue(issue).unwrap().project;
        let mut states = model.states().filter(|state| state.project == project);
        states
            .find(|state| state.category == domain::StatusCategory::Done)
            .unwrap()
            .id
    };
    let ops = [
        Op::CreateComment {
            id: CommentId::from_uuid(Uuid::now_v7()),
            issue,
            parent: None,
            body_md: "Works now".into(),
        },
        Op::MoveIssue {
            id: issue,
            state: done,
            sort_key: domain::SortKey::between(None, None).unwrap(),
        },
        Op::LogTime {
            id: TimeEntryId::from_uuid(Uuid::now_v7()),
            issue,
            day: monday,
            minutes: 60,
            note: String::new(),
            billable: false,
            started_ms: None,
        },
        Op::SubmitWeek {
            week_start: monday,
            note: String::new(),
        },
    ];
    for op in ops {
        desktop.mutate(op).unwrap();
    }
    let days = monday.days();
    let device = on_phone(move || {
        let told = device.phone.sees("all three", |e| {
            ["Commented", "Moved", "WeekSent"]
                .iter()
                .all(|kind| has(e, kind, false))
        });
        assert_eq!(told["unread"], 3);
        device
            .phone
            .sees("the counts", |e| e["chats"] == 3 && e["unread"] == 3);
        assert_eq!(item(&told, "Moved")["task"]["state"]["category"], "Done");
        let week = item(&told, "WeekSent");
        assert_eq!(week["week"], json!({"monday": days, "approval": "Sent"}));
        assert_eq!(week["task"], Value::Null);

        // A sheet of the task is not its page, where news is read.
        let screens = json!([{"t": "Inbox"}, {"t": "Task", "id": task}]);
        device.ok(&json!({"t": "Watch", "screens": screens}));
        device
            .phone
            .sees("its news", |e| e["t"] == "Task" && e["news"] == true);
        device.ok(&json!({"t": "ReadTask", "task": task}));
        device.phone.sees("those of the task read", |e| {
            has(e, "Commented", true) && has(e, "Moved", true) && has(e, "WeekSent", false)
        });
        // Its comments come with the task.
        device.phone.sees("what was said", |e| {
            has(e, "Commented", true) && item(e, "Commented")["text"] == "Works now"
        });
        let decided = json!({"t": "DecideWeek", "user": ben, "monday": days, "approve": true});
        device.ok(&decided);
        let told = device.phone.sees("the week decided", |e| {
            has(e, "WeekSent", false) && item(e, "WeekSent")["week"]["approval"] == "Approved"
        });
        let id = item(&told, "WeekSent")["id"].clone();
        device.ok(&json!({"t": "ReadInbox", "ids": [id], "read": true}));
        device
            .phone
            .sees("nothing new", |e| e["t"] == "Inbox" && e["unread"] == 0);

        let log = json!({"t": "LogMinutes", "task": task, "day": days, "minutes": 30,
            "note": "", "billable": false});
        device.ok(&log);
        device.ok(&json!({"t": "SubmitWeek", "monday": days}));
        device
    })
    .await;
    wait_for(&desktop, "Ada's week", |m| {
        m.week_approval(ada, monday).is_some()
    })
    .await;
    let back = Op::DecideWeek {
        user: ada,
        week_start: monday,
        approved: false,
        note: "Friday is missing".into(),
        minutes: None,
    };
    desktop.mutate(back).unwrap();
    on_phone(move || {
        let told = device
            .phone
            .sees("it sent back", |e| has(e, "WeekReturned", false));
        assert_eq!(item(&told, "WeekReturned")["text"], "Friday is missing");
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_key_finds_its_task_and_email_is_chosen(pool: PgPool) {
    let (workspace, ada) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let address = start(pool.clone()).await;
    let (_, refresh) = session(&pool, ada).await;
    on_phone(move || {
        let find = json!({"t": "FindTask", "key": "WEB-1"});
        let offline = Device::signed_in("http://127.0.0.1:9", workspace, ada, "none");
        assert_eq!(offline.ok(&find)["value"], Value::Null, "nobody knows yet");

        let device = Device::signed_in(&format!("http://{address}"), workspace, ada, &refresh);
        device.phone.sees("the workspace", |e| {
            e["link"] == "Online" && e["loaded"] == true
        });
        let made = json!({"t": "CreateProject", "name": "Website", "color": "#5E6AD2"});
        let project = device.ok(&made)["value"].clone();
        let made = json!({"t": "CreateTask", "project": project, "title": "Fix login"});
        let task = device.ok(&made)["value"].clone();
        device.ok(&json!({"t": "Watch", "screens": [{"t": "Task", "id": task}]}));
        let page = device.phone.sees("its number", |e| {
            e["t"] == "Task" && e["task"]["key"].as_str().is_some_and(|k| k.ends_with("-1"))
        });
        let key = page["task"]["key"].clone();
        assert_eq!(
            device.ok(&json!({"t": "FindTask", "key": key}))["value"],
            task
        );
        std::thread::sleep(std::time::Duration::from_secs(2));
        let none = device.call(&json!({"t": "FindTask", "key": "NOPE-7"}));
        assert_eq!(none["error"], "That task is no longer here.");

        let choices = device.ok(&json!({"t": "Email"}))["value"].clone();
        let all = json!({"tasks": true, "chat": true, "github": true, "timesheets": true});
        assert_eq!(choices, all);
        let fewer = json!({"tasks": true, "chat": false, "github": true, "timesheets": false});
        let saved = device.ok(&json!({"t": "Email", "choices": fewer}));
        assert_eq!(saved["value"], fewer);
        assert_eq!(device.ok(&json!({"t": "Email"}))["value"], fewer);
    })
    .await;
}
