//! A channel's own page: what it is, what is kept in it, who is there, and the decision log.
use super::{tasks::phone, *};

#[sqlx::test(migrations = "../../migrations")]
async fn a_channel_is_known_changed_left_and_archived(pool: PgPool) {
    let (workspace, ada) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let ben = member(&pool, workspace, "ben", "member").await;
    let cleo = member(&pool, workspace, "cleo", "member").await;
    let address = start(pool.clone()).await;
    let (_, refresh) = session(&pool, ada).await;
    let (_, his) = session(&pool, ben).await;
    let server = format!("http://{address}");
    tokio::task::spawn_blocking(move || {
        let hers = phone(&server, workspace, ada, &refresh);
        let his = phone(&server, workspace, ben, &his);
        let make = |name: &str, private: bool| {
            let call = json!({"t": "CreateChannel", "name": name, "private": private,
                "members": [ben], "voice": false});
            hers.ok(&call)["value"].clone()
        };
        let (general, plans) = (make("general", false), make("plans", true));
        let made = json!({"t": "CreateProject", "name": "Website", "color": "#5E6AD2"});
        let project = hers.ok(&made)["value"].clone();
        let new = json!({"t": "CreateTask", "project": project, "title": "Ship it"});
        let task = hers.ok(&new)["value"].clone();
        hers.ok(&json!({"t": "Watch", "screens": [{"t": "Chat", "channel": general}, {"t": "Channel", "id": general}]}));
        let page = |what: &str, seen: &dyn Fn(&Value) -> bool| {
            hers.phone.sees(what, |e| e["t"] == "Channel" && seen(e))
        };
        let first = page("the channel", &|e| {
            e["people"].as_array().unwrap().len() == 2
        });
        assert_eq!(first["canManage"], true);
        assert_eq!(first["people"][0]["person"]["id"], json!(ada));
        assert_eq!(first["people"][0]["moderates"], true);
        assert_eq!(first["others"][0]["id"], json!(cleo));

        // Its name is nobody else's, and its topic one line.
        let edit = |name: &str, topic: &str| {
            hers.call(
                &json!({"t": "EditChannel", "channel": general, "name": name, "topic": topic}),
            )
        };
        assert_eq!(
            edit("Plans", "")["error"],
            "There is already a channel called plans."
        );
        assert_eq!(edit(" ", "")["error"], "Give the channel a name first.");
        assert_eq!(edit("Team talk", "Everything else")["error"], Value::Null);
        page("the new name", &|e| {
            e["chat"]["name"] == "team-talk" && e["chat"]["topic"] == "Everything else"
        });

        // What is said there is found there.
        let said = json!({"t": "SendMessage", "channel": general, "text": "We do WEB-1 on Friday"});
        hers.ok(&said);
        let chat = hers.phone.sees("it said", |e| {
            e["t"] == "Chat" && e["messages"].as_array().unwrap().iter().any(|m| m["text"] == said["text"])
        });
        let message = chat["messages"].as_array().unwrap().last().unwrap()["id"].clone();
        page("the task it names", &|e| e["tasks"][0]["id"] == task);
        hers.phone.sees("everything sent", |e| e["waiting"] == 0);
        hers.ok(&json!({"t": "DecideMessage", "id": message, "on": true}));
        let decided = page("the decision", &|e| {
            e["decisions"][0]["message"]["id"] == message
        });
        assert_eq!(decided["decisions"][0]["by"]["id"], json!(ada));
        his.ok(&json!({"t": "Watch", "screens": [{"t": "Decisions"}]}));
        let log = his.phone.sees("the log", |e| {
            e["t"] == "Decisions"
                && e["loaded"] == true
                && e["items"][0]["message"]["id"] == message
        });
        assert_eq!(log["items"][0]["place"]["name"], "team-talk");

        // Who is banned stands apart until the ban is lifted.
        let ban = json!({"t": "Channel", "channel": general});
        hers.ok(&json!({"t": "KeepOut", "user": ben, "what": ban, "reason": "Spam"}));
        let banned = page("the ban", &|e| e["banned"][0]["user"] == json!(ben));
        assert_eq!(banned["banned"][0]["reason"], "Spam");
        assert_eq!(banned["people"].as_array().unwrap().len(), 1);
        assert_eq!(banned["others"].as_array().unwrap().len(), 1);
        assert_eq!(banned["others"][0]["id"], json!(cleo));
        let add = json!({"t": "SetChannelMember", "channel": general, "user": ben, "on": true});
        assert_eq!(
            hers.call(&add)["error"],
            "They are banned from this channel. Lift the ban first."
        );
        hers.phone.forget();
        hers.ok(&json!({"t": "LetIn", "user": ben, "what": ban}));
        page("nobody banned", &|e| e["banned"] == json!([]));

        // Ben may not manage a channel of Ada's, but leave it.
        let archive = |channel: &Value| json!({"t": "ArchiveChannel", "channel": channel});
        assert!(his.call(&archive(&plans))["error"].is_string());
        his.ok(&json!({"t": "Watch", "screens": [{"t": "Channel", "id": plans}]}));
        his.phone.sees("the private channel", |e| {
            e["t"] == "Channel" && e["canLeave"] == true && e["canManage"] == false
        });
        let left = his.ok(&json!({"t": "LeaveChannel", "channel": plans}));
        assert_eq!(left["undo"], false);
        his.phone.sees("it gone", |e| {
            e["t"] == "Gone" && e["screen"]["id"] == plans
        });

        assert_eq!(hers.ok(&archive(&general))["undo"], true);
        hers.phone.sees("it archived", |e| {
            e["t"] == "Gone" && e["screen"]["id"] == general
        });
        // Its messages can still be kept, and nothing else.
        hers.ok(&json!({"t": "SaveMessage", "id": message, "on": true}));
        hers.ok(&json!({"t": "Undo"}));
        assert!(hers.call(&json!({"t": "PinMessage", "id": message, "on": true}))["error"].is_string());
        hers.phone.forget();
        hers.ok(&json!({"t": "Undo"}));
        page("it back", &|e| e["chat"]["name"] == "team-talk");
        for device in [hers, his] {
            device.phone.sees("everything sent", |e| e["waiting"] == 0);
            device.ok(&json!({"t": "SignOut"}));
            std::fs::remove_dir_all(&device.dir).unwrap();
        }
    })
    .await
    .unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_channel_for_a_client_takes_guests_and_has_its_topic(pool: PgPool) {
    let (workspace, ada) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let gus = member(&pool, workspace, "gus", "guest").await;
    let address = start(pool.clone()).await;
    let (_, refresh) = session(&pool, ada).await;
    let (_, his) = session(&pool, gus).await;
    tokio::task::spawn_blocking(move || {
        let server = format!("http://{address}");
        let hers = phone(&server, workspace, ada, &refresh);
        let his = phone(&server, workspace, gus, &his);
        for one in [&hers, &his] {
            one.ok(&json!({"t": "Watch", "screens": [{"t": "Chats"}]}));
        }
        hers.phone.sees("a guest among the people", |e| {
            e["t"] == "Chats" && e["people"][0]["guest"] == true
        });
        let make = |client: bool, topic: &str| {
            json!({"t": "CreateChannel", "name": "launch", "private": false, "client": client,
                "topic": topic, "members": [gus]})
        };
        assert_eq!(
            hers.call(&make(false, ""))["error"],
            "Someone you chose cannot be added to a channel."
        );
        assert!(hers.call(&make(true, &"a".repeat(251)))["error"].is_string());
        hers.ok(&make(true, "  What we ship in May "));
        his.phone.sees("it on his phone", |e| {
            let chat = &e["chats"][0];
            e["t"] == "Chats"
                && chat["name"] == "launch"
                && chat["kind"] == "Client"
                && chat["topic"] == "What we ship in May"
        });
    })
    .await
    .unwrap();
}
