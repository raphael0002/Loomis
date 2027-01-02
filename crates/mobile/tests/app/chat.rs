//! Chats on the phone: messages, mentions, threads, files, and what tells of them.
use domain::{ChannelId, ChannelKind, MessageId};
use protocol::MessageRow;

use super::*;

#[path = "extras.rs"]
mod extras;

/// Ada's phone, and the desktops of two people called Rohan, each with their id.
struct Office {
    device: Device,
    ada: UserId,
    rohans: [(UserId, client::Engine); 2],
    _caches: [TempCache; 2],
}

async fn rename(pool: &PgPool, user: UserId, name: &str) {
    sqlx::query("UPDATE users SET name = $2 WHERE id = $1")
        .bind(user.as_uuid())
        .bind(name)
        .execute(pool)
        .await
        .unwrap();
}

async fn office(pool: &PgPool) -> Office {
    let (workspace, ada) = bootstrap(pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let first = member(pool, workspace, "karki", "member").await;
    let second = member(pool, workspace, "shah", "member").await;
    rename(pool, ada, "Ada Shrestha").await;
    rename(pool, first, "Rohan Karki").await;
    rename(pool, second, "Rohan Shah").await;
    let address = start(pool.clone()).await;
    let (_, refresh) = session(pool, ada).await;
    let caches = [TempCache::new(), TempCache::new()];
    let (one, _) = session(pool, first).await;
    let (two, _) = session(pool, second).await;
    let rohans = [
        (first, engine(address, workspace, first, &one, &caches[0])),
        (second, engine(address, workspace, second, &two, &caches[1])),
    ];
    let server = format!("http://{address}");
    let device = tokio::task::spawn_blocking(move || {
        let device = Device::signed_in(&server, workspace, ada, &refresh);
        device.phone.sees("the workspace", |e| {
            e["link"] == "Online" && e["loaded"] == true
        });
        device
    })
    .await
    .unwrap();
    Office {
        device,
        ada,
        rohans,
        _caches: caches,
    }
}

fn post(
    channel: ChannelId,
    text: &str,
    thread: Option<MessageId>,
    to: &[UserId],
) -> (MessageId, Op) {
    let id = MessageId::from_uuid(Uuid::now_v7());
    let op = Op::PostMessage {
        id,
        channel,
        thread,
        text: text.into(),
        mentions: to.to_vec(),
        files: Vec::new(),
        card: None,
        share: None,
        reply_to: None,
        quiet: false,
        shout: None,
    };
    (id, op)
}

/// The newest message of a chat, once `holds` is true of it.
fn newest(device: &Device, what: &str, holds: impl Fn(&Value) -> bool) -> Value {
    let event = device.phone.sees(what, |e| {
        e["t"] == "Chat"
            && e["messages"]
                .as_array()
                .and_then(|all| all.last())
                .is_some_and(&holds)
    });
    event["messages"]
        .as_array()
        .unwrap()
        .last()
        .unwrap()
        .clone()
}

fn row(engine: &client::Engine, id: MessageId) -> MessageRow {
    engine.model().message(id).unwrap().clone()
}

fn id_of(value: &Value) -> MessageId {
    value["id"].as_str().unwrap().parse().unwrap()
}

#[sqlx::test(migrations = "../../migrations")]
async fn first_names_go_out_as_handles_and_come_back(pool: PgPool) {
    let Office {
        device,
        ada,
        rohans: [(karki, one), (shah, two)],
        _caches,
    } = office(&pool).await;
    let made = json!({"t": "CreateChannel", "name": "Launch plan", "private": true,
        "members": [karki, shah]});
    let (device, channel, sent) = tokio::task::spawn_blocking(move || {
        let reply = device.ok(&made);
        assert_eq!(reply["undo"], true);
        let channel = reply["value"].as_str().unwrap().to_owned();
        let again = device.call(&made);
        assert_eq!(
            again["error"],
            "There is a channel called launch-plan already."
        );
        let screens = json!([{"t": "Chats"}, {"t": "Chat", "channel": channel}]);
        device.ok(&json!({"t": "Watch", "screens": screens}));
        let open = device
            .phone
            .sees("it loaded", |e| e["t"] == "Chat" && e["loaded"] == true);
        assert_eq!(open["thread"], Value::Null);
        assert_eq!(open["canPost"], true);
        assert_eq!(open["people"].as_array().unwrap().len(), 2);
        // The second Rohan is meant first.
        device.ok(&json!({"t": "SendMessage", "channel": channel,
            "text": "@Rohan and @Rohan, look", "mentions": [shah, karki]}));
        let sent = newest(&device, "the message", |m| m["sending"] == false);
        assert_eq!(sent["text"], "@Rohan and @Rohan, look");
        assert_eq!(sent["mentions"], json!([shah, karki]));
        assert_eq!(
            (&sent["mine"], &sent["canEdit"]),
            (&json!(true), &json!(true))
        );
        (device, channel, sent)
    })
    .await
    .unwrap();
    let id = id_of(&sent);
    wait_for(&one, "it on a desktop", |m| m.message(id).is_some()).await;
    let there = row(&one, id);
    assert_eq!(there.text, format!("@shah-{shah} and @karki-{karki}, look"));
    let mut both = there.mentions;
    both.sort_unstable();
    assert_eq!(both, [karki, shah]);
    wait_for(&two, "word of it", |m| m.unread_chat_notices() == 1).await;

    let device = tokio::task::spawn_blocking(move || {
        // Only the first is meant now, then the same one without saying so again.
        let edit =
            json!({"t": "EditMessage", "id": id, "text": "@Rohan only", "mentions": [karki]});
        assert_eq!(device.ok(&edit)["undo"], true);
        newest(&device, "the edit", |m| m["mentions"] == json!([karki]));
        let edit = json!({"t": "EditMessage", "id": id, "text": "Just @Rohan"});
        device.ok(&edit);
        let edited = newest(&device, "the second edit", |m| m["text"] == "Just @Rohan");
        assert_eq!(edited["mentions"], json!([karki]));
        device
    })
    .await
    .unwrap();
    wait_for(&one, "the edits", |m| {
        m.message(id)
            .is_some_and(|m| m.text == format!("Just @karki-{karki}"))
    })
    .await;
    assert_eq!(row(&one, id).mentions, [karki]);

    // A name in code is only a word: it tells nobody.
    let into = channel.clone();
    let (device, quiet) = tokio::task::spawn_blocking(move || {
        device.ok(&json!({"t": "SendMessage", "channel": into,
            "text": "Run `greet @Rohan` for @Rohan", "mentions": [karki, shah]}));
        let sent = newest(&device, "the code", |m| {
            m["sending"] == false && m["id"] != json!(id)
        });
        (device, id_of(&sent))
    })
    .await
    .unwrap();
    wait_for(&one, "the code on a desktop", |m| {
        m.message(quiet).is_some()
    })
    .await;
    assert_eq!(row(&one, quiet).mentions, [shah]);

    // Someone else names Ada by her handle.
    let channel: ChannelId = channel.parse().unwrap();
    let (_, op) = post(channel, "Ask @ada.", None, &[ada]);
    one.mutate(op).unwrap();
    tokio::task::spawn_blocking(move || {
        let said = newest(&device, "their message", |m| m["mine"] == false);
        assert_eq!(said["text"], "Ask @Ada.");
        assert_eq!(said["mentions"], json!([ada]));
        assert_eq!(
            (&said["canEdit"], &said["canDelete"]),
            (&json!(false), &json!(true))
        );
        let long = "a".repeat(10_001);
        let reply = device.call(&json!({"t": "SendMessage", "channel": channel, "text": long}));
        assert_eq!(
            reply["error"],
            "A message can have at most 10000 characters."
        );
        let reply = device.call(&json!({"t": "SendMessage", "channel": channel, "text": " "}));
        assert_eq!(reply["error"], "A message needs text.");
        std::fs::remove_dir_all(&device.dir).ok();
    })
    .await
    .unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_chat_tells_what_is_new_until_it_is_read(pool: PgPool) {
    let Office {
        device,
        ada,
        rohans: [(karki, one), (_shah, _two)],
        _caches,
    } = office(&pool).await;
    let (device, channel) = tokio::task::spawn_blocking(move || {
        let made = json!({"t": "CreateChannel", "name": "design", "private": false,
            "members": [karki]});
        let channel = device.ok(&made)["value"].as_str().unwrap().to_owned();
        let screens = json!([{"t": "Chats"}, {"t": "Inbox"}, {"t": "Home"}]);
        device.ok(&json!({"t": "Watch", "screens": screens}));
        (device, channel)
    })
    .await
    .unwrap();
    let channel: ChannelId = channel.parse().unwrap();
    wait_for(&one, "the channel", |m| {
        m.room(channel).is_some_and(|room| room.member)
    })
    .await;
    let (word, op) = post(channel, "Look at this, @ada", None, &[ada]);
    one.mutate(op).unwrap();
    let device = tokio::task::spawn_blocking(move || {
        let chats = device.phone.sees("it unread", |e| {
            e["t"] == "Chats" && e["chats"][0]["unread"] == 1
        });
        let last = &chats["chats"][0]["last"];
        assert_eq!(last["author"], "Rohan");
        assert_eq!(last["text"], "Look at this, @Ada");
        assert_eq!(last["mine"], false);
        let session = device
            .phone
            .sees("the counts", |e| e["chats"] == 1 && e["unread"] == 1);
        assert_eq!(session["approvals"], 0);
        let named = |e: &Value| {
            e["t"] == "Inbox" && e["items"][0]["kind"] == "Named" && e["items"][0]["text"] != ""
        };
        let item = device.phone.sees("the inbox", named)["items"][0].clone();
        assert_eq!(item["message"]["channel"], json!(channel));
        assert_eq!(item["message"]["name"], "design");
        assert_eq!(item["task"], Value::Null);
        assert_eq!(item["read"], false);
        let need = device
            .phone
            .sees("Home", |e| e["t"] == "Home" && e["needs"][0]["t"] == "Word");
        assert_eq!(need["needs"][0]["item"]["text"], "Look at this, @Ada");

        // Looking at the chat and saying so reads it.
        let screens = json!([{"t": "Chats"}, {"t": "Inbox"}, {"t": "Chat", "channel": channel}]);
        device.ok(&json!({"t": "Watch", "screens": screens}));
        device.phone.forget();
        assert_eq!(
            device.ok(&json!({"t": "ReadChat", "channel": channel}))["undo"],
            false
        );
        device.phone.sees("it read", |e| {
            e["t"] == "Chats" && e["chats"][0]["unread"] == 0
        });
        device
            .phone
            .sees("no counts", |e| e["chats"] == 0 && e["unread"] == 0);

        // An answer, a mark, a reaction, and all of it back.
        device.ok(&json!({"t": "SendMessage", "channel": channel, "thread": word, "text": "Nice"}));
        for call in [
            json!({"t": "ReactMessage", "id": word, "emoji": "🎉", "on": true}),
            json!({"t": "DecideMessage", "id": word, "on": true}),
        ] {
            assert_eq!(device.ok(&call)["undo"], true, "{call}");
        }
        let said = newest(&device, "all three", |m| {
            m["replies"] == 1 && m["decided"] == true && m["reactions"][0]["mine"] == true
        });
        assert_eq!(
            said["reactions"][0],
            json!({"emoji": "🎉", "count": 1, "mine": true})
        );
        device.ok(&json!({"t": "Undo"}));
        newest(&device, "no mark", |m| m["decided"] == false);
        let odd = json!({"t": "ReactMessage", "id": word, "emoji": "x", "on": true});
        assert_eq!(
            device.call(&odd)["error"],
            "Loomis does not have that emoji."
        );
        device
    })
    .await
    .unwrap();

    // An answer to Ada's own message waits in its thread.
    let (device, mine) = tokio::task::spawn_blocking(move || {
        device.ok(&json!({"t": "SendMessage", "channel": channel, "text": "Shall we?"}));
        let mine = newest(&device, "her message", |m| {
            m["mine"] == true && m["sending"] == false
        });
        (device, id_of(&mine))
    })
    .await
    .unwrap();
    wait_for(&one, "her message", |m| m.message(mine).is_some()).await;
    let (_, op) = post(channel, "Yes", Some(mine), &[]);
    one.mutate(op).unwrap();
    let device = tokio::task::spawn_blocking(move || {
        let answered = |e: &Value| e["t"] == "Inbox" && e["items"][0]["kind"] == "Answered";
        let item = device.phone.sees("the answer", answered)["items"][0].clone();
        assert_eq!(item["message"]["thread"], json!(mine));
        assert_eq!(item["text"], "Yes");
        let thread = json!({"t": "Chat", "channel": channel, "thread": mine});
        device.ok(&json!({"t": "Watch", "screens": [{"t": "Inbox"}, thread]}));
        let open = device.phone.sees("the thread", |e| {
            e["t"] == "Chat" && e["thread"] == json!(mine) && e["loaded"] == true
        });
        assert_eq!(open["root"]["text"], "Shall we?");
        assert_eq!(open["messages"][0]["text"], "Yes");
        assert_eq!(open["news"], 1);
        device.ok(&json!({"t": "ReadChat", "channel": channel, "thread": mine}));
        device.phone.sees("nothing new in it", |e| {
            e["t"] == "Chat" && e["thread"] == json!(mine) && e["news"] == 0
        });
        device.phone.sees("the answer read", |e| {
            answered(e) && e["items"][0]["read"] == true && e["unread"] == 0
        });
        // One nobody has is gone, not loading for ever.
        let lost = json!({"t": "Chat", "channel": channel, "thread": Uuid::now_v7()});
        device.ok(&json!({"t": "Watch", "screens": [lost]}));
        device.phone.sees("the thread gone", |e| {
            e["t"] == "Gone" && e["screen"] == lost
        });
        device
    })
    .await
    .unwrap();

    // Typing shows, and stops by itself.
    let device = tokio::task::spawn_blocking(move || {
        let open = json!([{"t": "Chat", "channel": channel}]);
        device.ok(&json!({"t": "Watch", "screens": open}));
        device
    })
    .await
    .unwrap();
    let (_, mut op) = post(channel, "", None, &[]);
    if let Op::PostMessage { share, .. } = &mut op {
        *share = Some(mine);
    }
    one.mutate(op).unwrap();
    let device = tokio::task::spawn_blocking(move || {
        let passed = newest(&device, "her words again", |m| m["shared"].is_object());
        let shared = &passed["shared"];
        assert_eq!(
            (&shared["author"], &shared["text"], &passed["text"]),
            (&json!("Ada Shrestha"), &json!("Shall we?"), &json!(""))
        );
        assert_eq!(shared["id"], json!(mine));
        assert_eq!(shared["place"]["channel"], json!(channel));
        device
    })
    .await
    .unwrap();
    one.typing(channel, None);
    tokio::task::spawn_blocking(move || {
        let writes = |e: &Value| e["typing"] == json!(["Rohan"]);
        device.phone.sees("them typing", writes);
        device.phone.forget();
        device.phone.sees("them stop", |e| {
            e["t"] == "Chat" && e["typing"] == json!([])
        });
        std::fs::remove_dir_all(&device.dir).ok();
    })
    .await
    .unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn people_files_and_tasks_in_chats(pool: PgPool) {
    let Office {
        device,
        rohans: [(karki, one), _other],
        _caches,
        ..
    } = office(&pool).await;
    let (device, message) = tokio::task::spawn_blocking(move || {
        device.ok(&json!({"t": "Watch", "screens": [{"t": "Chats"}]}));
        let chats = device.phone.sees("the people", |e| {
            e["t"] == "Chats" && e["people"][1].is_object()
        });
        assert_eq!(chats["people"][0]["person"]["name"], "Rohan Karki");
        assert_eq!(chats["people"][0]["role"], "Member");
        assert_eq!(chats["canCreate"], true);
        let hits = device.ok(&json!({"t": "Search", "query": "karki"}));
        assert_eq!(hits["value"]["people"][0]["person"]["id"], json!(karki));

        let open = json!({"t": "OpenDirect", "user": karki});
        let direct = device.ok(&open)["value"].clone();
        assert_eq!(device.ok(&open)["value"], direct, "the same one again");
        let screens = json!([{"t": "Chats"}, {"t": "Chat", "channel": direct}]);
        device.ok(&json!({"t": "Watch", "screens": screens}));
        let chat = device
            .phone
            .sees("it", |e| e["t"] == "Chat" && e["loaded"] == true)["chat"]
            .clone();
        assert_eq!(
            (&chat["kind"], &chat["name"]),
            (&json!("Direct"), &json!("Rohan Karki"))
        );
        assert_eq!(chat["person"]["id"], json!(karki));

        let path = device.dir.join("picked");
        std::fs::write(&path, b"notes").unwrap();
        let send = |name: &str| {
            device.call(&json!({"t": "SendFile", "channel": direct, "name": name, "path": path}))
        };
        assert_eq!(
            send("run.exe")["error"],
            "“run.exe” was not added: programs cannot be sent."
        );
        assert_eq!(send("notes.txt")["error"], Value::Null);
        assert!(!path.exists(), "the copy moved");
        let sent = newest(&device, "the file", |m| m["sending"] == false);
        assert_eq!(sent["files"].as_array().unwrap().len(), 1);
        let file = sent["files"][0].clone();
        assert_eq!(
            (&file["name"], &file["size"]),
            (&json!("notes.txt"), &json!(5))
        );
        assert_eq!(sent["reply"], Value::Null);
        device.phone.sees("a line for it", |e| {
            e["t"] == "Chats" && e["chats"][0]["last"]["text"] == "Sent a file"
        });
        let words = device.ok(&json!({"t": "ReadFile", "id": file["id"]}));
        assert_eq!(words["value"]["cut"], false, "{words}");

        // A task made of a message carries its words, and the message its card.
        let made = json!({"t": "CreateProject", "name": "Website", "color": "#5E6AD2"});
        let project = device.ok(&made)["value"].clone();
        device.ok(&json!({"t": "SendMessage", "channel": direct,
            "text": "\nFix the footer\nIt overlaps", "mentions": []}));
        let said = newest(&device, "the words", |m| {
            m["sending"] == false && m["text"] != ""
        });
        let make = json!({"t": "TaskFromMessage", "id": said["id"], "project": project});
        let reply = device.ok(&make);
        assert_eq!(reply["undo"], false);
        let card = newest(&device, "the card", |m| m["task"].is_object())["task"].clone();
        assert_eq!(card["id"], reply["value"]);
        assert_eq!(card["title"], "Fix the footer");
        assert_eq!(
            device.call(&make)["error"],
            "That message has a task already."
        );
        let hush = json!({"t": "NotifyChat", "channel": direct, "notify": "Nothing"});
        assert_eq!(device.ok(&hush)["undo"], true);
        device.phone.sees("it quiet", |e| {
            e["t"] == "Chats" && e["chats"][0]["notify"] == "Nothing"
        });
        let delete = json!({"t": "DeleteMessage", "id": said["id"]});
        assert_eq!(device.ok(&delete)["undo"], true);
        device.ok(&json!({"t": "Undo"}));
        let task = json!({"t": "Task", "id": reply["value"]});
        device.ok(&json!({"t": "Watch", "screens": [{"t": "Chat", "channel": direct}, task]}));
        let made = device.phone.sees("the task", |e| {
            e["t"] == "Task" && !e["task"]["key"].as_str().unwrap().ends_with("WEB")
        });
        assert_eq!(made["description"], "Fix the footer\nIt overlaps");
        newest(&device, "the message back", |m| m["deleted"] == false);
        (device, id_of(&said))
    })
    .await
    .unwrap();
    wait_for(&one, "the words on a desktop", |m| {
        m.message(message)
            .is_some_and(|m| !m.deleted && m.text == "Fix the footer\nIt overlaps")
    })
    .await;
    std::fs::remove_dir_all(&device.dir).ok();
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_guest_sees_and_writes_only_where_they_were_added(pool: PgPool) {
    let (workspace, owner) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let guest = member(&pool, workspace, "gus", "guest").await;
    let address = start(pool.clone()).await;
    let (token, _) = session(&pool, owner).await;
    let (_, refresh) = session(&pool, guest).await;
    let cache = TempCache::new();
    let desktop = engine(address, workspace, owner, &token, &cache);
    let [open, theirs] = [(); 2].map(|()| ChannelId::from_uuid(Uuid::now_v7()));
    for (id, kind, name, members) in [
        (open, ChannelKind::Public, "general", vec![]),
        (theirs, ChannelKind::Client, "client", vec![guest]),
    ] {
        desktop
            .mutate(Op::CreateChannel {
                id,
                kind,
                name: name.into(),
                topic: String::new(),
                members,
                voice: false,
            })
            .unwrap();
    }
    let (word, op) = post(theirs, "Welcome", None, &[]);
    desktop.mutate(op).unwrap();
    wait_for(&desktop, "all sent", |m| m.pending() == 0).await;
    let server = format!("http://{address}");
    tokio::task::spawn_blocking(move || {
        let device = Device::signed_in(&server, workspace, guest, &refresh);
        let screens = json!([{"t": "Chats"}, {"t": "Chat", "channel": open}]);
        device.ok(&json!({"t": "Watch", "screens": screens}));
        device.phone.sees("no general", |e| {
            e["t"] == "Gone" && e["screen"]["channel"] == json!(open)
        });
        let chats = device.phone.sees("their channel", |e| {
            e["t"] == "Chats" && e["chats"][0].is_object()
        });
        assert_eq!(chats["chats"].as_array().unwrap().len(), 1);
        assert_eq!(chats["canCreate"], false);
        assert_eq!(chats["people"], json!([]));
        device.ok(&json!({"t": "SendMessage", "channel": theirs, "text": "Hello"}));
        let no = "You're not allowed to do that here.";
        for call in [
            json!({"t": "CreateChannel", "name": "mine", "private": true, "members": []}),
            json!({"t": "CreateChannel", "name": "mine", "private": false, "client": true, "members": []}),
            json!({"t": "OpenDirect", "user": owner}),
            json!({"t": "DecideMessage", "id": word, "on": true}),
            json!({"t": "DeleteMessage", "id": word}),
            json!({"t": "EditMessage", "id": word, "text": "Bye"}),
        ] {
            assert_eq!(device.call(&call)["error"], no, "{call}");
        }
        let hidden = json!({"t": "SendMessage", "channel": open, "text": "Hello"});
        assert_eq!(device.call(&hidden)["error"], "That item no longer exists.");
        std::fs::remove_dir_all(&device.dir).ok();
    })
    .await
    .unwrap();
}

/// A chat event in which some message satisfies `holds`, and that message.
fn has(device: &Device, what: &str, holds: impl Fn(&Value) -> bool) -> Value {
    let event = device.phone.sees(what, |e| {
        e["t"] == "Chat"
            && e["messages"]
                .as_array()
                .is_some_and(|all| all.iter().any(&holds))
    });
    let all = event["messages"].as_array().unwrap();
    all.iter().find(|m| holds(m)).unwrap().clone()
}

/// A channel of Ada and both Rohans, open on her phone.
async fn open_channel(device: Device, people: [UserId; 2]) -> (Device, ChannelId) {
    tokio::task::spawn_blocking(move || {
        let made = json!({"t": "CreateChannel", "name": "talk", "private": false,
            "members": people});
        let channel = device.ok(&made)["value"].as_str().unwrap().to_owned();
        let screens = json!([{"t": "Chats"}, {"t": "Inbox"}, {"t": "Chat", "channel": channel}]);
        device.ok(&json!({"t": "Watch", "screens": screens}));
        device
            .phone
            .sees("it loaded", |e| e["t"] == "Chat" && e["loaded"] == true);
        let channel = channel.parse().unwrap();
        (device, channel)
    })
    .await
    .unwrap()
}

#[sqlx::test(migrations = "../../migrations")]
async fn replies_pins_and_reactions(pool: PgPool) {
    let Office {
        device,
        rohans: [(karki, one), (shah, _two)],
        _caches,
        ..
    } = office(&pool).await;
    let (device, channel) = open_channel(device, [karki, shah]).await;
    wait_for(&one, "the channel", |m| {
        m.room(channel).is_some_and(|room| room.member)
    })
    .await;
    let (word, op) = post(channel, "**Shall** we ship?", None, &[]);
    one.mutate(op).unwrap();
    let device = tokio::task::spawn_blocking(move || {
        let said = has(&device, "their words", |m| m["id"] == json!(word));
        assert_eq!(
            said["body"][0]["spans"][0],
            json!({"text": "Shall", "bold": true})
        );
        for right in ["canAnswer", "canMark", "canForward"] {
            assert_eq!(said[right], true, "{right}");
        }

        // A reply says what it is about, follows edits, and has the original's fate.
        device.ok(
            &json!({"t": "SendMessage", "channel": channel, "text": "🚀🎉",
            "replyTo": word, "quiet": true}),
        );
        let reply = newest(&device, "the reply", |m| {
            m["sending"] == false && m["reply"].is_object()
        });
        assert_eq!(reply["large"], true);
        assert_eq!(reply["reply"]["id"], json!(word));
        assert_eq!(reply["reply"]["state"], "Here");
        assert_eq!(reply["reply"]["text"], "Shall we ship?");
        assert_eq!(reply["reply"]["author"]["name"], "Rohan Karki");

        // Pinning adds a line that nobody can answer; the pin shows with its place.
        let pin = json!({"t": "PinMessage", "id": word, "on": true});
        assert_eq!(device.ok(&pin)["undo"], true);
        let line = newest(&device, "the line", |m| m["event"].is_string());
        assert_eq!(line["event"], "You pinned a message");
        assert_eq!(line["reply"]["id"], json!(word));
        assert_eq!(
            (&line["canAnswer"], &line["canDelete"]),
            (&json!(false), &json!(true))
        );
        let no = "You're not allowed to do that here.";
        for call in [
            json!({"t": "ReactMessage", "id": line["id"], "emoji": "🎉", "on": true}),
            json!({"t": "PinMessage", "id": line["id"], "on": true}),
            json!({"t": "ForwardMessage", "id": line["id"], "chats": [channel]}),
        ] {
            assert_eq!(device.call(&call)["error"], no, "{call}");
        }
        let screens = json!([{"t": "Chat", "channel": channel}, {"t": "Pins", "channel": channel}]);
        device.ok(&json!({"t": "Watch", "screens": screens}));
        let pins = device.phone.sees("the pins", |e| {
            e["t"] == "Kept" && e["items"][0].is_object()
        });
        assert_eq!(pins["channel"], json!(channel));
        assert_eq!(pins["items"][0]["message"]["id"], json!(word));
        assert_eq!(pins["items"][0]["place"]["name"], "talk");

        // The chat names the one pinned last, which is not the newest of them.
        let opened = |why: &str, said: &str| {
            device
                .phone
                .sees(why, |e| e["t"] == "Chat" && e["pin"] == said);
        };
        opened("their pin", "Shall we ship?");
        device.ok(&json!({"t": "PinMessage", "id": reply["id"], "on": true}));
        opened("the newer pin", "🚀🎉");
        device.ok(&json!({"t": "PinMessage", "id": word, "on": false}));
        device.ok(&json!({"t": "PinMessage", "id": word, "on": true}));
        opened("the last pin", "Shall we ship?");

        // Any emoji counts, and says who; the ones used come first in the list of them.
        device.ok(&json!({"t": "ReactMessage", "id": word, "emoji": "🚀", "on": true}));
        device.ok(&json!({"t": "ReactMessage", "id": word, "emoji": "🦑", "on": true}));
        let who = device.ok(&json!({"t": "WhoReacted", "id": word}))["value"].clone();
        assert_eq!(who.as_array().unwrap().len(), 2);
        assert_eq!(who[0]["people"][0]["name"], "Ada Shrestha");
        let often = device.ok(&json!({"t": "OftenUsed"}))["value"].clone();
        let two: Vec<_> = often.as_array().unwrap()[..2].iter().collect();
        assert!(
            two.contains(&&json!("🚀")) && two.contains(&&json!("🦑")),
            "{often}"
        );
        device
    })
    .await
    .unwrap();
    one.mutate(Op::DeleteMessage {
        id: word,
        deleted: true,
    })
    .unwrap();
    tokio::task::spawn_blocking(move || {
        has(&device, "the reply to nothing", |m| {
            m["large"] == true && m["reply"]["state"] == "Deleted" && m["reply"]["text"] == ""
        });
        std::fs::remove_dir_all(&device.dir).ok();
    })
    .await
    .unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn forwarding_muting_writers_and_telling_everyone(pool: PgPool) {
    let Office {
        device,
        rohans: [(karki, one), (shah, two)],
        _caches,
        ..
    } = office(&pool).await;
    let (device, channel) = open_channel(device, [karki, shah]).await;
    for desk in [&one, &two] {
        wait_for(desk, "the channel", |m| {
            m.room(channel).is_some_and(|room| room.member)
        })
        .await;
    }
    let (word, op) = post(channel, "Read this", None, &[]);
    one.mutate(op).unwrap();
    let device = tokio::task::spawn_blocking(move || {
        has(&device, "their words", |m| m["id"] == json!(word));
        // To a person without a chat yet, and to no more than five places.
        let forward = json!({"t": "ForwardMessage", "id": word, "people": [shah], "note": "FYI"});
        device.ok(&forward);
        let chats = device.phone.sees("the new chat", |e| {
            e["t"] == "Chats" && e["chats"].as_array().is_some_and(|all| all.len() == 2)
        });
        let direct = chats["chats"].as_array().unwrap().iter();
        let direct = direct
            .clone()
            .find(|chat| chat["kind"] == "Direct")
            .unwrap();
        assert_eq!(direct["last"]["text"], "FYI");
        let nowhere = json!({"t": "ForwardMessage", "id": word});
        assert_eq!(device.call(&nowhere)["error"], "Choose where to send it.");

        // Passed on without a word, and that passed on again, it is still what was said first.
        let forward = |id: &Value| json!({"t": "ForwardMessage", "id": id, "chats": [channel]});
        device.ok(&forward(&json!(word)));
        let passed = has(&device, "it passed on", |m| {
            m["sending"] == false && m["shared"]["id"] == json!(word)
        });
        device.ok(&forward(&passed["id"]));
        let again = has(&device, "it passed on again", |m| {
            m["sending"] == false && m["shared"].is_object() && m["id"] != passed["id"]
        });
        assert_eq!(again["shared"]["id"], json!(word));
        assert_eq!(again["shared"]["text"], "Read this");

        // Muted for an hour, then not.
        let hour = client::now_ms() + 3_600_000;
        let mute = json!({"t": "MuteChat", "channel": channel, "untilMs": hour});
        device.ok(&mute);
        device.phone.sees("it muted", |e| {
            e["t"] == "Chat" && e["chat"]["quiet"] == true && e["chat"]["mutedUntil"] == hour
        });
        let past = json!({"t": "MuteChat", "channel": channel, "untilMs": 5});
        assert_eq!(device.call(&past)["error"], "Choose a time within a year.");
        device.ok(&json!({"t": "MuteChat", "channel": channel}));
        device.phone.forget();
        device.ok(&json!({"t": "ReadChat", "channel": channel}));

        // Everyone is told, and how many that is stands beside it.
        let open = device.phone.sees("the channel", |e| {
            e["t"] == "Chat" && e["chat"]["quiet"] == false
        });
        assert_eq!(open["shout"]["everyone"], 2);
        assert_eq!(open["writers"]["everyone"], true);
        assert_eq!(open["writers"]["members"].as_array().unwrap().len(), 3);
        device.ok(&json!({"t": "SendMessage", "channel": channel,
            "text": "@everyone, read it", "shout": "Everyone"}));
        let told = newest(&device, "the shout", |m| {
            m["sending"] == false && m["text"] == "@everyone, read it"
        });
        assert_eq!(told["body"][0]["spans"][0]["person"], true);

        // Unread from their message on.
        device.ok(&json!({"t": "UnreadFrom", "id": word}));
        device.phone.sees("it new again", |e| {
            e["t"] == "Chat" && e["news"] == 1 && e["firstNew"] == json!(word)
        });
        let chosen = json!({"t": "SetWriters", "channel": channel, "everyone": false,
            "people": [karki]});
        device.ok(&chosen);
        device.phone.sees("fewer writers", |e| {
            e["t"] == "Chat" && e["chosen"] == true && e["canPost"] == true
        });
        device
    })
    .await
    .unwrap();
    wait_for(&two, "word of the shout", |m| m.unread_chat_notices() >= 1).await;
    wait_for(&two, "no more writing there", |m| {
        m.room(channel).is_some_and(|room| !room.writes)
    })
    .await;
    tokio::task::spawn_blocking(move || std::fs::remove_dir_all(&device.dir).ok())
        .await
        .unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn what_was_not_sent_stays_and_emoji_keep_their_tone(pool: PgPool) {
    let Office {
        device,
        rohans: [(karki, _one), (shah, _two)],
        _caches,
        ..
    } = office(&pool).await;
    let (device, channel) = open_channel(device, [karki, shah]).await;
    tokio::task::spawn_blocking(move || {
        let at = json!({"t": "Draft", "channel": channel});
        assert_eq!(device.ok(&at)["value"], Value::Null);
        let kept = json!({"text": "Ask @Rohan and @Rohan", "mentions": [shah, karki],
            "replyTo": null, "quiet": false});
        device.ok(&json!({"t": "SaveDraft", "channel": channel, "draft": kept}));
        assert_eq!(device.ok(&at)["value"], kept);
        let drafted = |on: bool| {
            move |e: &Value| {
                let chats = e["chats"].as_array();
                e["t"] == "Chats" && chats.is_some_and(|all| all[0]["draft"] == on)
            }
        };
        device.phone.sees("a pencil", drafted(true));
        device.phone.forget();
        device.ok(&json!({"t": "SaveDraft", "channel": channel, "draft": {}}));
        device.phone.sees("no pencil", drafted(false));
        assert_eq!(device.ok(&at)["value"], Value::Null);

        let book = device.ok(&json!({"t": "Emoji"}))["value"].clone();
        assert_eq!(book["tone"], "None");
        assert!(book["groups"].as_array().unwrap().len() >= 8);
        assert_ne!(book["often"], json!([]));
        let dark = device.ok(&json!({"t": "Emoji", "tone": "Dark"}))["value"].clone();
        assert_eq!(dark["tone"], "Dark");
        let thumbs = device.ok(&json!({"t": "FindEmoji", "query": "thumbs"}))["value"].clone();
        assert_eq!(thumbs[0]["glyph"], "👍🏿");
        let rocket = device.ok(&json!({"t": "FindEmoji", "query": "roc"}))["value"].clone();
        assert_eq!(
            (&rocket[0]["glyph"], &rocket[0]["code"]),
            (&json!("🚀"), &json!("rocket"))
        );

        // One that this phone does not have is asked for, and then known not to be there.
        let find = json!({"t": "FindMessage", "id": Uuid::now_v7()});
        assert_eq!(device.ok(&find)["value"], Value::Null);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            let reply = device.call(&find);
            if reply["error"] == "That message is no longer here, or not for you." {
                break;
            }
            assert!(std::time::Instant::now() < deadline, "{reply}");
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        std::fs::remove_dir_all(&device.dir).ok();
    })
    .await
    .unwrap();
}

/// Whether the open chat shows one file on its way, and its error is as `holds` says.
fn going(device: &Device, what: &str, holds: impl Fn(&Value) -> bool) -> Value {
    let event = device.phone.sees(what, |e| {
        e["t"] == "Chat"
            && e["going"]
                .as_array()
                .is_some_and(|all| all.len() == 1 && holds(&all[0]["error"]))
    });
    event["going"][0].clone()
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_file_carries_its_reply_however_long_it_takes(pool: PgPool) {
    let (first, ada) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let (second, _) = bootstrap(&pool, "ada@example.com", "beta", "Beta")
        .await
        .unwrap();
    let karki = member(&pool, first, "karki", "member").await;
    let address = start(pool.clone()).await;
    let proxy = common::Proxy::start(address).await;
    let (_, refresh) = session(&pool, ada).await;
    let (token, _) = session(&pool, karki).await;
    let cache = TempCache::new();
    let desk = engine(address, first, karki, &token, &cache);
    let server = format!("http://{}", proxy.addr);
    let device = tokio::task::spawn_blocking(move || {
        let device = Device::signed_in(&server, first, ada, &refresh);
        device.phone.sees("both workspaces", |e| {
            e["link"] == "Online" && e["loaded"] == true && e["workspaces"][1].is_object()
        });
        device
    })
    .await
    .unwrap();
    let (device, channel) = open_channel(device, [karki, karki]).await;
    wait_for(&desk, "the channel", |m| {
        m.room(channel).is_some_and(|room| room.member)
    })
    .await;
    let (word, op) = post(channel, "Got the **photo**? ||No||", None, &[]);
    desk.mutate(op).unwrap();
    let send = move |device: &Device, name: &str| {
        let path = device.dir.join("picked");
        std::fs::write(&path, name).unwrap();
        device.ok(
            &json!({"t": "SendFile", "channel": channel, "name": name, "path": path,
            "replyTo": word, "quiet": true}),
        );
    };
    let device = tokio::task::spawn_blocking(move || {
        let words = has(&device, "their words", |m| m["id"] == json!(word));
        assert_eq!(words["said"], "Got the photo? Hidden text");
        device
    })
    .await
    .unwrap();

    // Without a connection it waits, and the workspace is closed and opened meanwhile.
    proxy.refuse(true);
    proxy.cut();
    let device = tokio::task::spawn_blocking(move || {
        device
            .phone
            .sees("no connection", |e| e["link"] == "Offline");
        send(&device, "late.txt");
        going(&device, "it waiting", Value::is_null);
        device.phone.sees("it counted", |e| e["waiting"] == 1);
        for (to, name) in [(second, "Beta"), (first, "Acme")] {
            device.phone.forget();
            device.ok(&json!({"t": "SwitchWorkspace", "id": to}));
            device
                .phone
                .sees("the other workspace", |e| e["workspaceName"] == name);
        }
        going(&device, "it still waiting", Value::is_null);
        device
    })
    .await
    .unwrap();
    proxy.refuse(false);
    let device = tokio::task::spawn_blocking(move || {
        device.ok(&json!({"t": "Retry"}));
        let sent = has(&device, "the late file", |m| {
            m["files"][0]["name"] == "late.txt" && m["sending"] == false
        });
        assert_eq!(sent["reply"]["id"], json!(word));
        assert_eq!(sent["said"], "Sent a file");
        device.phone.sees("nothing on its way", |e| {
            e["t"] == "Chat" && e["going"] == json!([]) && e["messages"][1].is_object()
        });
        device
    })
    .await
    .unwrap();

    // The server does not take it: it stays, and goes out when it is tried again.
    let archive = async |on: bool| {
        let mut tx = pool.begin().await.unwrap();
        sqlx::query("SELECT set_config('app.workspace_id', $1, true)")
            .bind(first.to_string())
            .execute(&mut *tx)
            .await
            .unwrap();
        let done = sqlx::query(
            "UPDATE channels SET archived_at = CASE WHEN $2 THEN now() END WHERE id = $1",
        )
        .bind(channel.as_uuid())
        .bind(on)
        .execute(&mut *tx)
        .await
        .unwrap();
        assert_eq!(done.rows_affected(), 1);
        tx.commit().await.unwrap();
    };
    archive(true).await;
    let (device, failed) = tokio::task::spawn_blocking(move || {
        device.phone.forget();
        send(&device, "again.txt");
        let failed = going(&device, "it refused", Value::is_string);
        assert!(
            failed["error"]
                .as_str()
                .unwrap()
                .starts_with("“again.txt” was not sent: ")
        );
        (device, failed)
    })
    .await
    .unwrap();
    archive(false).await;
    let device = tokio::task::spawn_blocking(move || {
        device.phone.forget();
        device.ok(&json!({"t": "RetryFile", "id": failed["id"]}));
        let sent = has(&device, "the file tried again", |m| {
            m["files"][0]["name"] == "again.txt" && m["sending"] == false
        });
        assert_eq!(sent["reply"]["id"], json!(word));
        device
    })
    .await
    .unwrap();
    wait_for(&desk, "both files", |m| {
        let files = |m: &&&MessageRow| !m.files.is_empty() && m.reply_to == Some(word);
        m.messages(channel).iter().filter(files).count() == 2
    })
    .await;
    assert_eq!(desk.model().unread_chat_notices(), 0, "both were quiet");

    // Canceled, it hands back what it replied to, and nothing of it stays.
    archive(true).await;
    tokio::task::spawn_blocking(move || {
        device.phone.forget();
        send(&device, "never.txt");
        let failed = going(&device, "the last one refused", Value::is_string);
        device.phone.forget();
        let cancel = json!({"t": "CancelFile", "id": failed["id"]});
        let back = device.ok(&cancel)["value"].clone();
        assert_eq!(back["replyTo"], json!(word));
        assert_eq!(back["quiet"], true);
        device
            .phone
            .sees("it gone", |e| e["t"] == "Chat" && e["going"] == json!([]));
        assert_eq!(device.call(&cancel)["error"], "That file is already sent.");
        device.ok(&json!({"t": "SignOut"}));
        let left = std::fs::read_dir(&device.dir).unwrap();
        let left = left.filter(|one| one.as_ref().unwrap().path().is_dir());
        assert_eq!(left.count(), 0, "no files stay after signing out");
        std::fs::remove_dir_all(&device.dir).ok();
    })
    .await
    .unwrap();
}
