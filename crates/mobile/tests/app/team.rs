//! The people of a workspace: their roles and teams, who is asked to join, and the roles.
use super::{tasks::phone, *};

#[sqlx::test(migrations = "../../migrations")]
async fn people_are_managed_invited_and_given_roles(pool: PgPool) {
    let (workspace, ada) = bootstrap(&pool, "ada@acme.studio", "acme", "Acme")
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
        let screens = |of: &Device, screens: Value| {
            of.phone.forget();
            of.ok(&json!({"t": "Watch", "screens": screens}));
        };
        let of = |event: &str, what: &str, seen: &dyn Fn(&Value) -> bool| {
            hers.phone.sees(what, |e| e["t"] == event && seen(e))
        };
        let named = |list: &Value, name: &str| -> Value {
            let mut all = list.as_array().unwrap().iter();
            all.find(|one| one["name"] == name)
                .cloned()
                .unwrap_or_default()
        };
        screens(
            &hers,
            json!([{"t": "People"}, {"t": "Member", "user": ben}, {"t": "Roles"}]),
        );
        let people = of("People", "everyone", &|e| {
            e["members"].as_array().unwrap().len() == 3
        });
        let roles = people["inviting"]["roles"].clone();
        assert_eq!(named(&roles, "Owner"), Value::Null);
        let [plain, admin, guest] =
            ["Member", "Admin", "Guest"].map(|name| named(&roles, name)["id"].clone());
        assert_eq!(people["inviting"]["usual"], plain);
        assert_eq!(people["inviting"]["byLink"], "Member");
        assert_eq!(people["inviting"]["projects"][0]["id"], project);

        let all = of("Roles", "the roles", &|e| {
            e["roles"].as_array().unwrap().len() >= 5
        });

        // Another role, a team, finance access, a project: each comes back with Undo.
        let page = of("Member", "Ben", &|e| e["role"] == plain);
        assert_eq!(page["financeFixed"], Value::Null);
        assert_eq!(page["projects"][0]["canLead"], true);
        assert!(
            page["leads"]
                .as_array()
                .unwrap()
                .iter()
                .all(|one| one["id"] != json!(gus))
        );
        for call in [
            json!({"t": "SetFinance", "user": ben, "on": true}),
            json!({"t": "SetTeamLead", "user": ben, "lead": ada}),
            json!({"t": "SetRole", "user": ben, "role": admin}),
        ] {
            assert_eq!(hers.ok(&call)["undo"], true);
        }
        of("Member", "all three", &|e| {
            e["role"] == admin
                && e["member"]["lead"]["id"] == json!(ada)
                && e["member"]["finance"] == true
        });
        hers.ok(&json!({"t": "Undo"}));
        of("Member", "his role back", &|e| {
            e["role"] == plain && e["member"]["lead"]["id"] == json!(ada)
        });
        let own = hers.call(&json!({"t": "SetRole", "user": ada, "role": plain}));
        assert!(own["error"].is_string());
        assert!(
            hers.call(&json!({"t": "SetTeamLead", "user": ben, "lead": gus}))["error"].is_string()
        );
        hers.phone.sees("everything sent", |e| e["waiting"] == 0);

        // A pasted list, with what is wrong in it.
        let (mail, name) = (
            page["member"]["email"].as_str().unwrap(),
            page["member"]["person"]["name"].as_str().unwrap(),
        );
        let text = format!("Mina Tamang <Mina@acme.studio>, dev@other.org; {mail} half@");
        let found = hers.ok(&json!({"t": "CheckAddresses", "text": text}))["value"].clone();
        assert_eq!(
            found["emails"],
            json!(["mina@acme.studio", "dev@other.org", mail, "half@"])
        );
        assert_eq!(
            found["wrong"],
            json!([
                format!("{name} is already here."),
                "half@ isn\u{2019}t a complete email address."
            ])
        );
        assert_eq!(found["outside"], json!(["dev@other.org", mail]));
        let invite = |emails: &[&str], role: &Value, projects: Value| {
            hers.call(&json!({"t": "Invite", "emails": emails, "role": role, "projects": projects}))
        };
        assert_eq!(
            invite(&[], &plain, json!([]))["error"],
            "Add at least one email address."
        );
        assert_eq!(
            invite(&["mina@acme.studio"], &guest, json!([]))["error"],
            "Choose at least one project for a guest."
        );
        assert_eq!(
            invite(
                &["mina@acme.studio", "dev@other.org"],
                &plain,
                json!([project])
            )["error"],
            Value::Null
        );
        assert_eq!(
            invite(&["mina@acme.studio"], &plain, json!([]))["error"],
            "mina@acme.studio already has an invitation. Send it again instead."
        );
        let asked = of("People", "both invited by her", &|e| {
            let all = e["invitations"].as_array().unwrap();
            all.len() == 2 && all.iter().all(|one| one["by"]["id"] == json!(ada))
        });
        hers.phone.sees("both sent", |e| e["waiting"] == 0);
        let first = asked["invitations"][0]["id"].clone();
        hers.ok(&json!({"t": "ResendInvitation", "id": first}));
        hers.phone.forget();
        assert_eq!(
            hers.ok(&json!({"t": "CancelInvitation", "id": first}))["undo"],
            true
        );
        of("People", "one left", &|e| {
            e["invitations"].as_array().unwrap().len() == 1
        });

        // The link for everyone of the company.
        let link = hers.ok(&json!({"t": "InviteLink"}))["value"].clone();
        assert_eq!(
            (&link["domain"], &link["url"]),
            (&json!("acme.studio"), &Value::Null)
        );
        let on = hers.ok(&json!({"t": "ChangeInviteLink", "change": "on"}))["value"].clone();
        assert!(on["url"].is_string() && on["expires_ms"].is_i64());

        // A role of one's own, from another; Ben may change none.
        let (owner, from) = (
            named(&all["roles"], "Owner"),
            named(&all["roles"], "Member"),
        );
        assert_eq!(
            (&owner["canEdit"], &from["canEdit"]),
            (&json!(false), &json!(true))
        );
        let save = |id: &Value, copy: &Value, name: &str, level: &str| {
            hers.call(
                &json!({"t": "SaveRole", "id": id, "copyOf": copy, "name": name, "about": "",
                "rights": [{"permission": "SeeProjects", "level": level}]}),
            )
        };
        let none = Value::Null;
        assert_eq!(
            save(&none, &from["id"], "admin", "All")["error"],
            "Another role has this name."
        );
        assert_eq!(
            save(&from["id"], &none, "Staff", "All")["error"],
            "Only the roles you made can be named."
        );
        let made = save(&none, &from["id"], "Freelancer", "Team")["value"].clone();
        assert!(made.is_string());
        assert_eq!(save(&made, &none, "Contractor", "No")["undo"], true);
        let all = of("Roles", "the new role", &|e| {
            named(&e["roles"], "Contractor") != Value::Null
        });
        let mine = named(&all["roles"], "Contractor");
        assert_eq!(
            (&mine["custom"], &mine["rights"][0]["level"]),
            (&json!(true), &json!("No"))
        );

        screens(
            &his,
            json!([{"t": "Roles"}, {"t": "People"}, {"t": "Member", "user": gus}]),
        );
        his.phone.sees("the roles, read only", |e| {
            let fixed = |role: &Value| role["canEdit"] == false && role["canCopy"] == false;
            e["t"] == "Roles" && e["roles"].as_array().unwrap().iter().all(fixed)
        });
        let people = his.phone.sees("people, read only", |e| {
            e["t"] == "People" && e["inviting"].is_null()
        });
        let members = people["members"].as_array().unwrap();
        assert!(members.iter().all(|one| one["finance"].is_null()));
        his.phone.sees("a person, without money", |e| {
            e["t"] == "Member" && e["member"]["finance"].is_null()
        });
        assert!(his.call(&json!({"t": "SignOutMember", "user": gus}))["error"].is_string());
        assert_eq!(
            his.call(&json!({"t": "InviteLink"}))["error"],
            "Your role can\u{2019}t invite people."
        );
        assert_eq!(
            hers.ok(&json!({"t": "SignOutMember", "user": gus}))["error"],
            Value::Null
        );

        // Whoever invites touches no invitation to a role above their own.
        let mut rights = from["rights"].clone();
        let mut all = rights.as_array_mut().unwrap().iter_mut();
        all.find(|right| right["permission"] == "ManageMembers")
            .unwrap()["level"] = json!("All");
        let office = hers.ok(
            &json!({"t": "SaveRole", "id": null, "copyOf": from["id"], "name": "Office",
            "about": "", "rights": rights}),
        )["value"]
            .clone();
        assert_eq!(
            invite(&["pia@acme.studio"], &admin, json!([]))["error"],
            Value::Null
        );
        his.phone.forget();
        hers.ok(&json!({"t": "SetRole", "user": ben, "role": office}));
        let asked = his.phone.sees("the invitations", |e| {
            let all = e["invitations"].as_array();
            e["t"] == "People" && all.is_some_and(|all| all.len() == 2) && !e["inviting"].is_null()
        });
        let one = |email: &str| {
            let mut all = asked["invitations"].as_array().unwrap().iter();
            all.find(|one| one["email"] == email).unwrap().clone()
        };
        let mut others = asked["invitations"].as_array().unwrap().iter();
        let equal = others
            .find(|one| one["email"] != "pia@acme.studio")
            .unwrap();
        let above = one("pia@acme.studio");
        assert_eq!(
            [&above["canChange"], &equal["canChange"]],
            [&json!(false), &json!(true)]
        );
        for call in ["ResendInvitation", "CancelInvitation"] {
            assert!(his.call(&json!({"t": call, "id": above["id"]}))["error"].is_string());
        }
    })
    .await
    .unwrap();
}
