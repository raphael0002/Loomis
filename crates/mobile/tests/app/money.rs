//! A project's budget, expenses and billing, what an hour of someone costs, Insights and the
//! reports to share: for those who may see money, and nothing of it for anyone else.
use super::{
    tasks::{phone, task},
    *,
};

fn watch(device: &Device, screens: &Value) {
    device.phone.forget();
    device.ok(&json!({"t": "Watch", "screens": screens}));
}

fn page(device: &Device, t: &str, what: &str, holds: impl Fn(&Value) -> bool) -> Value {
    device.phone.sees(what, |e| e["t"] == t && holds(e))
}

fn project(device: &Device, name: &str) -> Value {
    let made = json!({"t": "CreateProject", "name": name, "color": "#5E6AD2"});
    device.ok(&made)["value"].clone()
}

fn all_of(calls: &[Value], device: &Device, why: &str) {
    for call in calls {
        assert_eq!(device.call(call)["error"], why, "{call}");
    }
}

const NO: &str = "You're not allowed to do that here.";

#[sqlx::test(migrations = "../../migrations")]
async fn a_budget_is_set_spent_and_followed(pool: PgPool) {
    let (workspace, ada) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let address = start(pool.clone()).await;
    let (_, hers) = session(&pool, ada).await;
    let server = format!("http://{address}");
    tokio::task::spawn_blocking(move || {
        let ada_phone = phone(&server, workspace, ada, &hers);
        let start = ada_phone.phone.sees("the session", |e| {
            e["t"] == "Session" && e["loaded"] == true
        });
        assert_eq!(start["seesMoney"], true);
        assert_eq!(start["setsRates"], true);
        let id = project(&ada_phone, "Website");
        let job = task(&ada_phone, &id, "Fix login");
        let today = i64::from(domain::Day::from_ms(client::now_ms()).days());
        watch(&ada_phone, &json!([{"t": "Budget", "id": id}, {"t": "Rates"}]));
        let empty = page(&ada_phone, "Budget", "an empty budget", |_| true);
        assert_eq!(empty["currency"], "USD");
        assert_eq!(empty["hours"]["budget"], Value::Null);
        assert_eq!(empty["billing"], "NonBillable");
        for may in ["canBudget", "canSpend", "canRate"] {
            assert_eq!(empty[may], true, "{may}");
        }

        // An hour costs $50 and is billed at $80; two hours went.
        let rate = |cost: &str, bill: &str| json!({"t": "SaveRate", "user": ada, "cost": cost, "bill": bill, "from": today});
        assert_eq!(ada_phone.call(&rate("", "80"))["error"], "Type what an hour costs, like 60 or 75.50.");
        assert_eq!(ada_phone.call(&rate("50", "0"))["error"], "Type an amount over 0, or leave it empty.");
        assert_eq!(ada_phone.ok(&rate("40", ""))["undo"], true);
        page(&ada_phone, "Rates", "a rate", |e| e["people"][0]["now"]["cost"]["shown"] == "$40.00");
        // The same day again takes its place, and the same amounts send nothing.
        ada_phone.ok(&rate("50", "80"));
        page(&ada_phone, "Rates", "it replaced", |e| {
            e["people"][0]["now"]["cost"]["shown"] == "$50.00"
        });
        ada_phone.phone.forget();
        ada_phone.ok(&json!({"t": "Undo"}));
        page(&ada_phone, "Rates", "the first one back", |e| {
            e["people"][0]["now"]["cost"]["shown"] == "$40.00"
                && e["people"][0]["rates"][1].is_null()
        });
        ada_phone.ok(&rate("50", "80"));
        let rates = page(&ada_phone, "Rates", "the better rate", |e| {
            e["people"][0]["now"]["bill"]["shown"] == "$80.00"
        });
        let first = &rates["people"][0];
        assert_eq!(first["rates"].as_array().unwrap().len(), 1);
        assert_eq!((&first["now"]["margin"], &first["now"]["cost"]["typed"]), (&json!(38), &json!("50")));
        assert_eq!(ada_phone.ok(&rate("50", "80"))["undo"], false);
        ada_phone.ok(&json!({"t": "LogMinutes", "task": job, "minutes": 120, "day": today}));
        page(&ada_phone, "Budget", "what it cost", |e| {
            e["money"]["used"] == "$100" && e["hours"]["used"] == "2h"
        });

        // Both budgets and a fee in one step, and one Undo takes them back.
        let set = |rest: Value| {
            let mut call = json!({"t": "SetBudget", "project": id});
            call.as_object_mut().unwrap().extend(rest.as_object().unwrap().clone());
            ada_phone.phone.forget();
            ada_phone.call(&call)
        };
        assert_eq!(
            set(json!({"hours": "many"}))["error"],
            "Type hours like 40 or 37h 30m, or leave it empty."
        );
        assert_eq!(
            set(json!({"money": "0"}))["error"],
            "Type an amount over 0, like 5,000, or leave it empty."
        );
        assert_eq!(
            set(json!({"billed": {"billing": "FixedFee", "fee": ""}}))["error"],
            "Type the fee, like 12,000."
        );
        let both = json!({"hours": "40", "money": "105", "billed": {"billing": "FixedFee", "fee": "1,000"}});
        assert_eq!(set(both)["undo"], true);
        let near = page(&ada_phone, "Budget", "the budgets", |e| {
            e["money"]["budget"]["typed"] == "105" && e["billing"] == "FixedFee" && e["money"]["outlook"].is_object()
        });
        assert_eq!((&near["hours"]["percent"], &near["money"]["percent"]), (&json!(5), &json!(95)));
        assert_eq!((&near["hours"]["strain"], &near["money"]["strain"]), (&json!("Fine"), &json!("Near")));
        assert_eq!(near["fee"]["shown"], "$1,000.00");
        ada_phone.phone.forget();
        ada_phone.ok(&json!({"t": "Undo"}));
        page(&ada_phone, "Budget", "no budgets again", |e| {
            e["money"]["budget"].is_null() && e["hours"]["budget"].is_null() && e["billing"] == "NonBillable"
        });
        set(json!({"money": "90", "billed": {"billing": "TimeMaterials"}}));
        let over = page(&ada_phone, "Budget", "it over", |e| {
            e["money"]["strain"] == "Over" && e["gain"]["revenue"] == "$160"
        });
        assert_eq!((&over["gain"]["profit"], &over["gain"]["loss"]), (&json!("$60"), &json!(false)));
        // An empty field takes a budget away, and one that is not given stays.
        set(json!({"hours": ""}));
        set(json!({"money": ""}));
        page(&ada_phone, "Budget", "none", |e| e["money"]["budget"].is_null());

        expenses(&ada_phone, &id, today);

        // The rate goes, and Undo brings it back.
        let rate = rates["people"][0]["now"]["id"].clone();
        ada_phone.phone.forget();
        assert_eq!(ada_phone.ok(&json!({"t": "RemoveRate", "id": rate}))["undo"], true);
        page(&ada_phone, "Rates", "no rate", |e| e["people"][0]["now"].is_null());
        assert!(ada_phone.call(&json!({"t": "RemoveRate", "id": rate}))["error"].is_string());
        ada_phone.phone.forget();
        ada_phone.ok(&json!({"t": "Undo"}));
        page(&ada_phone, "Rates", "the rate back", |e| e["people"][0]["now"].is_object());

        // Of an archived project everything stays to read, and nothing can be changed.
        ada_phone.phone.forget();
        ada_phone.ok(&json!({"t": "EditProject", "id": id, "change": {"t": "Archived", "value": true}}));
        page(&ada_phone, "Budget", "it read only", |e| e["canBudget"] == false && e["canSpend"] == false);
        assert_eq!(set(json!({"money": "10"}))["error"], NO);
        std::fs::remove_dir_all(&ada_phone.dir).ok();
    })
    .await
    .unwrap();
}

/// Writing one down, changing it, moving its day, and taking it away.
fn expenses(ada: &Device, id: &Value, today: i64) {
    let write = |of: Option<&Value>, day: i64, amount: &str, what: &str| {
        ada.phone.forget();
        ada.call(
            &json!({"t": "SaveExpense", "project": id, "id": of, "day": day, "amount": amount,
            "category": what, "note": " For the year ", "billable": true}),
        )
    };
    for (day, amount, what, why) in [
        (today, "", "Software", "Type what it cost, like 125.50."),
        (today, "12", " ", "Say what it was for, like Software."),
        (today + 1, "12", "Software", "Pick today or an earlier day."),
    ] {
        assert_eq!(write(None, day, amount, what)["error"], why);
    }
    assert_eq!(write(None, today, "125.50", "Software")["undo"], true);
    let one = page(ada, "Budget", "the expense", |e| {
        e["expenses"][0]["amount"]["shown"] == "$125.50"
    });
    let first = &one["expenses"][0];
    assert_eq!(first["note"], "For the year");
    assert_eq!(one["spent"], "$125.50");
    assert_eq!(one["categories"], json!(["Software"]));

    write(Some(&first["id"]), today, "200", "Fonts");
    let same = page(ada, "Budget", "it changed", |e| {
        e["expenses"][0]["category"] == "Fonts"
    });
    assert_eq!(same["expenses"][0]["id"], first["id"]);
    // Another day is another expense, in one step.
    write(Some(&first["id"]), today - 3, "200", "Fonts");
    let moved = page(ada, "Budget", "its new day", |e| {
        e["expenses"][0]["day"] == today - 3 && e["expenses"][1].is_null()
    });
    ada.phone.forget();
    ada.ok(&json!({"t": "Undo"}));
    page(ada, "Budget", "the old day", |e| {
        e["expenses"][0]["day"] == today && e["expenses"][1].is_null()
    });
    let gone = write(Some(&moved["expenses"][0]["id"]), today, "1", "Fonts");
    assert_eq!(gone["error"], "That item no longer exists.");
    ada.phone.forget();
    let remove = json!({"t": "RemoveExpense", "id": first["id"]});
    assert_eq!(ada.ok(&remove)["undo"], true);
    page(ada, "Budget", "no expense", |e| e["expenses"] == json!([]));
}

#[sqlx::test(migrations = "../../migrations")]
async fn insights_and_reports_leave_money_out_for_those_who_may_not_see_it(pool: PgPool) {
    let (workspace, ada) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let ben = member(&pool, workspace, "ben", "member").await;
    let proxy = common::Proxy::start(start(pool.clone()).await).await;
    let (_, hers) = session(&pool, ada).await;
    let (_, his) = session(&pool, ben).await;
    let cy = member(&pool, workspace, "cy", "member").await;
    let (_, theirs) = session(&pool, cy).await;
    let server = format!("http://{}", proxy.addr);
    let (ada_phone, id) = tokio::task::spawn_blocking(move || {
        let today = i64::from(domain::Day::from_ms(client::now_ms()).days());
        let ada_phone = phone(&server, workspace, ada, &hers);
        let id = project(&ada_phone, "Website, new");
        let job = task(&ada_phone, &id, "Fix login");
        for call in [
            json!({"t": "SaveRate", "user": ada, "cost": "50", "bill": "80", "from": today}),
            json!({"t": "LogMinutes", "task": job, "minutes": 120, "day": today}),
            json!({"t": "SetBudget", "project": id, "money": "90", "billed": {"billing": "TimeMaterials"}}),
            json!({"t": "SaveExpense", "project": id, "day": today, "amount": "31.07", "category": "Fonts", "note": "", "billable": false}),
            json!({"t": "SetProjectRole", "project": id, "user": ben, "role": "Member"}),
            json!({"t": "ToggleDone", "id": job}),
        ] {
            ada_phone.ok(&call);
        }
        let share = |device: &Device, of: Value| device.call(&json!({"t": "ShareReport", "of": of}));
        let every = json!({"t": "Insights", "project": null, "weeks": 4});
        let mine = json!({"t": "Insights", "project": id, "weeks": 8});
        watch(&ada_phone, &json!([every, mine, {"t": "Reports"}]));
        let one = page(&ada_phone, "Insights", "the project's figures", |e| {
            e["project"]["id"] == id && e["burns"][1]["shown"][7] == "$100" && e["trends"][0]["values"][7] == 10
        });
        assert_eq!(one["weeks"].as_array().unwrap().len(), 8);
        assert_eq!(one["flow"][7], json!([1, 0, 0]));
        assert_eq!(one["parts"][0]["percent"], 100);
        assert_eq!(one["parts"][0]["person"]["id"], json!(ada));
        // $160 billed, $100 of time and $31.07 of expenses.
        assert_eq!((&one["gains"][0]["profit"], &one["gains"][0]["loss"]), (&json!("$29"), &json!(false)));
        let all = page(&ada_phone, "Insights", "all of them", |e| {
            e["project"].is_null() && e["findings"][0].is_object()
        });
        assert_eq!(all["weeks"].as_array().unwrap().len(), 4);
        assert_eq!(all["findings"][0]["title"], "Website, new is over budget");
        assert_eq!(all["findings"][0]["project"]["id"], id);

        let profit = share(&ada_phone, json!({"t": "Profit"}))["value"].clone();
        assert!(profit["name"].as_str().unwrap().starts_with("loomis-profitability-"));
        let text = profit["text"].as_str().unwrap();
        assert!(text.contains("Website, new\",2.00,100.00,31.07,160.00,28.93,18,"), "{text}");
        let time = share(&ada_phone, json!({"t": "Time"}))["value"]["text"].clone();
        assert!(time.as_str().unwrap().contains("\"Website, new\",2.00,111"), "{time}");
        let weeks = share(&ada_phone, mine.clone())["value"].clone();
        assert!(weeks["name"].as_str().unwrap().ends_with("-8-weeks.csv"), "{weeks}");
        assert_eq!(weeks["text"].as_str().unwrap().lines().count(), 9);

        // Ben is in the project and sees its hours; money is nowhere.
        let ben_phone = phone(&server, workspace, ben, &his);
        let start = ben_phone.phone.sees("their session", |e| e["t"] == "Session" && e["loaded"] == true);
        assert_eq!((&start["seesMoney"], &start["setsRates"]), (&json!(false), &json!(false)));
        watch(&ben_phone, &json!([{"t": "Budget", "id": id}, {"t": "Rates"}, {"t": "Reports"}, every, mine,
            {"t": "Project", "id": id, "facts": true}]));
        ben_phone.phone.sees("no budget page", |e| e["t"] == "Gone" && e["screen"]["t"] == "Budget");
        ben_phone.phone.sees("no rates page", |e| e["t"] == "Gone" && e["screen"]["t"] == "Rates");
        let his = page(&ben_phone, "Insights", "the hours", |e| {
            e["project"]["id"] == id && e["burns"][0]["shown"][7] == "2h"
        });
        assert_eq!(his["burns"].as_array().unwrap().len(), 1);
        assert_eq!((&his["gains"], &his["findings"], &his["parts"]), (&json!([]), &json!([]), &Value::Null));
        page(&ben_phone, "Insights", "all their figures", |e| e["project"].is_null() && e["state"] == "Ready");
        page(&ben_phone, "Reports", "their reports", |e| e["measures"][0].is_object());
        all_of(&[
            json!({"t": "ShareReport", "of": {"t": "Profit"}}),
            json!({"t": "SetBudget", "project": id, "hours": "10"}),
            json!({"t": "SaveExpense", "project": id, "day": today, "amount": "1", "category": "Fonts", "note": "", "billable": false}),
            json!({"t": "SaveRate", "user": ben, "cost": "1", "bill": "", "from": today}),
        ], &ben_phone, NO);
        let time = share(&ben_phone, json!({"t": "Time"}))["value"]["text"].clone();
        assert!(time.as_str().unwrap().ends_with("\"Website, new\",2.00,\r\n"), "{time}");
        for event in &ben_phone.phone.said.lock().unwrap().1 {
            let text = event.to_string();
            assert!(!text.contains('$') && !text.contains("Fonts") && !text.contains("USD"), "{text}");
        }
        std::fs::remove_dir_all(&ben_phone.dir).ok();

        // Cy leads the project in a role that sees budgets but no rates: its hours open to them,
        // and nothing else.
        watch(&ada_phone, &json!([mine, {"t": "Roles"}]));
        let roles = page(&ada_phone, "Roles", "the roles", |e| e["roles"][0].is_object());
        let from = roles["roles"].as_array().unwrap().iter().find(|role| role["name"] == "Member").unwrap();
        let planner = ada_phone.ok(&json!({"t": "SaveRole", "id": null, "copyOf": from["id"], "name": "Planner", "about": "",
            "rights": [{"permission": "SeeProjects", "level": "Team"}, {"permission": "EditTasks", "level": "Team"},
                {"permission": "SeeBudgets", "level": "All"}]}))["value"].clone();
        ada_phone.ok(&json!({"t": "SetRole", "user": cy, "role": planner}));
        ada_phone.ok(&json!({"t": "SetProjectRole", "project": id, "user": cy, "role": "Lead"}));
        ada_phone.phone.sees("it all sent", |e| e["t"] == "Session" && e["waiting"] == 0);
        let cy_phone = phone(&server, workspace, cy, &theirs);
        let start = cy_phone.phone.sees("their session", |e| e["t"] == "Session" && e["loaded"] == true);
        assert_eq!((&start["seesMoney"], &start["setsRates"]), (&json!(false), &json!(false)));
        watch(&cy_phone, &json!([{"t": "Budget", "id": id}, {"t": "Rates"}, {"t": "Projects"}, {"t": "Reports"}, every, mine]));
        page(&cy_phone, "Projects", "a budget that opens", |e| e["projects"][0]["budget"] == true);
        cy_phone.phone.sees("no rates page", |e| e["t"] == "Gone" && e["screen"]["t"] == "Rates");
        page(&cy_phone, "Budget", "the hours", |e| e["hours"]["used"] == "2h" && e["canBudget"] == true);
        assert_eq!(cy_phone.ok(&json!({"t": "SetBudget", "project": id, "hours": "1h 30m"}))["undo"], true);
        let hours = page(&cy_phone, "Budget", "their budget", |e| {
            e["hours"]["budget"]["shown"] == "1h 30m" && e["hours"]["strain"] == "Over"
        });
        let mut parts: Vec<_> = hours.as_object().unwrap().keys().map(String::as_str).collect();
        parts.sort_unstable();
        assert_eq!(parts, ["canBudget", "hours", "project", "t", "today"], "no place for money");
        page(&cy_phone, "Insights", "the budget to open", |e| {
            e["project"]["id"] == id && e["findings"][0]["project"]["id"] == id
        });
        page(&ada_phone, "Insights", "the same", |e| e["findings"][0]["project"]["id"] == id);
        all_of(&[
            json!({"t": "ShareReport", "of": {"t": "Profit"}}),
            json!({"t": "SetBudget", "project": id, "money": "10"}),
            json!({"t": "SetBudget", "project": id, "hours": "3", "money": ""}),
            json!({"t": "SetBudget", "project": id, "billed": {"billing": "TimeMaterials"}}),
            json!({"t": "SaveExpense", "project": id, "day": today, "amount": "1", "category": "Fonts", "note": "", "billable": false}),
            json!({"t": "SaveRate", "user": ben, "cost": "1", "bill": "", "from": today}),
        ], &cy_phone, NO);
        cy_phone.ok(&json!({"t": "SetBudget", "project": id, "hours": ""}));
        page(&cy_phone, "Budget", "no budget", |e| e["hours"]["budget"].is_null());
        for event in &cy_phone.phone.said.lock().unwrap().1 {
            let text = event.to_string();
            assert!(!text.contains('$') && !text.contains("Fonts") && !text.contains("USD"), "{text}");
        }
        std::fs::remove_dir_all(&cy_phone.dir).ok();
        (ada_phone, id)
    })
    .await
    .unwrap();

    // What is written down without a connection waits, and arrives.
    proxy.refuse(true);
    proxy.cut();
    let ada_phone = tokio::task::spawn_blocking(move || {
        ada_phone.phone.sees("no connection", |e| e["link"] == "Offline");
        watch(&ada_phone, &json!([{"t": "Budget", "id": id}]));
        let today = domain::Day::from_ms(client::now_ms());
        ada_phone.ok(&json!({"t": "SaveExpense", "project": id, "day": today, "amount": "8", "category": "Train", "note": "", "billable": true}));
        page(&ada_phone, "Budget", "the expense at once", |e| e["spent"] == "$39.07");
        ada_phone
    })
    .await
    .unwrap();
    proxy.refuse(false);
    tokio::task::spawn_blocking(move || {
        ada_phone.ok(&json!({"t": "Retry"}));
        ada_phone
            .phone
            .sees("it sent", |e| e["link"] == "Online" && e["waiting"] == 0);
        std::fs::remove_dir_all(&ada_phone.dir).ok();
    })
    .await
    .unwrap();
}
