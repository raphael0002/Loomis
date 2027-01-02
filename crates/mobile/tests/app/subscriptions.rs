//! What a project pays for again and again: added up, renewed once however often it is pressed, and
//! nowhere for who may not see money.
use super::{tasks::phone, *};

fn watch(device: &Device, project: &Value) {
    device.phone.forget();
    let screens = json!([{"t": "Subscriptions", "id": project}, {"t": "Budget", "id": project}, {"t": "Projects"}]);
    device.ok(&json!({"t": "Watch", "screens": screens}));
}

fn page(device: &Device, what: &str, holds: impl Fn(&Value) -> bool) -> Value {
    (device.phone).sees(what, |e| e["t"] == "Subscriptions" && holds(e))
}

fn project(device: &Device) -> Value {
    let made = json!({"t": "CreateProject", "name": "Website", "color": "#5E6AD2"});
    device.ok(&made)["value"].clone()
}

fn save(project: &Value, id: &Value, change: &Value) -> Value {
    let mut draft = json!({
        "name": "example.com", "provider": "Namecheap", "kind": "Domain", "amount": "12",
        "every": 1, "unit": "Year", "next": today() + 10, "auto": true, "url": "namecheap.com",
        "note": "The office account",
    });
    draft
        .as_object_mut()
        .unwrap()
        .extend(change.as_object().unwrap().clone());
    json!({"t": "SaveSubscription", "project": project, "id": id, "draft": draft})
}

/// `save` of one that `id` names, from a sheet that opened with `opened`.
fn change(project: &Value, id: &Value, opened: &Value, change: &Value) -> Value {
    let mut call = save(project, id, change);
    call["opened"] = save(project, id, opened)["draft"].clone();
    call
}

fn today() -> i32 {
    domain::Day::from_ms(client::now_ms()).days()
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_subscription_is_kept_renewed_and_put_away(pool: PgPool) {
    let (workspace, ada) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let address = start(pool.clone()).await;
    let (_, hers) = session(&pool, ada).await;
    let server = format!("http://{address}");
    tokio::task::spawn_blocking(move || {
        let phone = phone(&server, workspace, ada, &hers);
        (phone.phone).sees("the session", |e| {
            e["t"] == "Session" && e["loaded"] == true
        });
        let id = project(&phone);
        watch(&phone, &id);
        let none = page(&phone, "an empty page", |e| e["canChange"] == true);
        assert_eq!(
            (&none["subscriptions"], &none["costs"]),
            (&json!([]), &json!([]))
        );
        assert_eq!(none["people"][0]["id"], json!(ada));

        let new = |change: Value| phone.call(&save(&id, &Value::Null, &change));
        for (change, why) in [
            (json!({"name": " "}), "Say what it is, like example.com."),
            (json!({"amount": "0"}), "Type what it costs, like 12.99."),
            (
                json!({"every": 0}),
                "Type a number from 1 to 120 for how often.",
            ),
            (
                json!({"url": "javascript:alert(1)"}),
                "Type a web address, like https://example.com.",
            ),
            (
                json!({"started": today() + 20}),
                "It renews on the day it started or later.",
            ),
        ] {
            assert_eq!(new(change.clone())["error"], why, "{change}");
        }
        assert_eq!(new(json!({"person": ada}))["undo"], true);
        let seen = page(&phone, "the domain", |e| e["active"] == 1);
        assert_eq!(
            seen["costs"],
            json!([{
                "month": "$1", "year": "$12",
                "kinds": [{"kind": "Domain", "month": 100, "shown": "$1"}],
            }])
        );
        let domain = seen["subscriptions"][0].clone();
        assert_eq!(domain["price"], json!({"shown": "$12.00", "typed": "12"}));
        assert_eq!(
            (&domain["due"], &domain["rhythm"]),
            (&json!("Soon"), &json!("Yearly"))
        );
        assert_eq!(domain["url"], "https://namecheap.com");
        assert_eq!(domain["person"]["id"], json!(ada));

        // The same again sends nothing; one change sends that one.
        let own = domain["id"].clone();
        let keep = json!({"person": ada, "next": domain["next"]});
        assert_eq!(phone.ok(&change(&id, &own, &keep, &keep))["undo"], false);
        let dearer = json!({"person": ada, "next": domain["next"], "amount": "24"});
        phone.ok(&change(&id, &own, &keep, &dearer));
        page(&phone, "the new price", |e| e["costs"][0]["year"] == "$24");

        // Two presses on one page are one renewal and one expense.
        let renew = json!({"t": "RenewSubscription", "id": own, "due": domain["next"]});
        assert_eq!(phone.ok(&renew)["undo"], true);
        assert_eq!(phone.ok(&renew)["undo"], false);
        page(&phone, "the next year", |e| {
            e["subscriptions"][0]["due"] == "Later"
        });
        let spent = |what: &str, spent: &str| {
            (phone.phone).sees(what, |e| e["t"] == "Budget" && e["spent"] == spent);
        };
        spent("one expense", "$24.00");
        // A sheet from before the renewal changes its note and nothing else.
        let noted = json!({"person": ada, "next": domain["next"], "note": "Ask Cy"});
        phone.ok(&change(&id, &own, &keep, &noted));
        page(&phone, "the note, not the old day or price", |e| {
            let one = &e["subscriptions"][0];
            one["note"] == "Ask Cy" && one["due"] == "Later" && one["price"]["typed"] == "24"
        });
        let odd = json!({"t": "RenewSubscription", "id": own, "due": today() + 40});
        assert_eq!(
            phone.call(&odd)["error"],
            "That renewal is no longer the next one."
        );

        let turn = |state: &str| json!({"t": "TurnSubscription", "id": own, "state": state});
        assert_eq!(phone.ok(&turn("Paused"))["undo"], true);
        page(&phone, "nothing active", |e| {
            e["active"] == 0 && e["costs"] == json!([]) && e["subscriptions"][0]["due"] == "Stopped"
        });
        assert_eq!(phone.ok(&turn("Paused"))["undo"], false);
        phone.ok(&turn("Active"));
        phone.ok(&json!({"t": "ArchiveSubscription", "id": own, "archived": true}));
        page(&phone, "put away", |e| {
            e["subscriptions"][0]["due"] == "Archived"
        });
        assert_eq!(
            phone.call(&turn("Paused"))["error"],
            "That item no longer exists."
        );
        phone.phone.forget();
        phone.ok(&json!({"t": "Undo"}));
        page(&phone, "back", |e| e["subscriptions"][0]["due"] == "Later");
    })
    .await
    .unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn who_sees_no_money_finds_no_subscription(pool: PgPool) {
    let (workspace, ada) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let ben = member(&pool, workspace, "ben", "member").await;
    let address = start(pool.clone()).await;
    let ((_, hers), (_, his)) = (session(&pool, ada).await, session(&pool, ben).await);
    let server = format!("http://{address}");
    tokio::task::spawn_blocking(move || {
        let loaded = |e: &Value| e["t"] == "Session" && e["loaded"] == true;
        let (id, own) = {
            let phone = phone(&server, workspace, ada, &hers);
            phone.phone.sees("the session", loaded);
            let id = project(&phone);
            phone.ok(&json!({"t": "SetProjectRole", "project": id, "user": ben, "role": "Member"}));
            watch(&phone, &id);
            phone.ok(&save(&id, &Value::Null, &json!({"name": "Hidden hosting"})));
            let seen = page(&phone, "the row", |e| e["active"] == 1);
            (phone.phone).sees("its card", |e| {
                e["t"] == "Projects" && e["projects"][0]["subscriptions"] == true
            });
            (id, seen["subscriptions"][0]["id"].clone())
        };
        let phone = phone(&server, workspace, ben, &his);
        phone.phone.sees("their session", loaded);
        watch(&phone, &id);
        (phone.phone).sees("no page", |e| {
            e["t"] == "Gone" && e["screen"]["t"] == "Subscriptions"
        });
        (phone.phone).sees("no way to it", |e| {
            e["t"] == "Projects" && e["projects"][0]["subscriptions"] == false
        });
        let no = "You're not allowed to do that here.";
        assert_eq!(
            phone.call(&save(&id, &Value::Null, &json!({})))["error"],
            no
        );
        // Nothing tells them that it exists.
        for call in [
            json!({"t": "RenewSubscription", "id": own, "due": today() + 10}),
            json!({"t": "ArchiveSubscription", "id": own, "archived": true}),
        ] {
            assert_eq!(
                phone.call(&call)["error"],
                "That item no longer exists.",
                "{call}"
            );
        }
    })
    .await
    .unwrap();
}
