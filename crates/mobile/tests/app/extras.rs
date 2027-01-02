//! What came to the chats later: searching them, polls, and more.
use super::*;

#[sqlx::test(migrations = "../../migrations")]
async fn messages_are_found_by_word_writer_and_file(pool: PgPool) {
    let Office {
        device,
        ada,
        rohans: [(karki, one), (shah, _two)],
        _caches,
    } = office(&pool).await;
    let (device, channel) = open_channel(device, [karki, shah]).await;
    wait_for(&one, "the channel", |m| {
        m.room(channel).is_some_and(|room| room.member)
    })
    .await;
    let (word, op) = post(channel, "The invoice for @ada is ready", None, &[ada]);
    one.mutate(op).unwrap();
    let (answer, op) = post(channel, "Which invoice?", Some(word), &[]);
    one.mutate(op).unwrap();
    tokio::task::spawn_blocking(move || {
        has(&device, "both", |m| {
            m["id"] == json!(word) && m["replies"] == 1
        });
        let ask = |more: Value| {
            let mut call = json!({"t": "SearchMessages"});
            call.as_object_mut()
                .unwrap()
                .extend(more.as_object().unwrap().clone());
            device.ok(&call)["value"].clone()
        };
        let found = ask(json!({"text": "inv"}));
        assert_eq!(found["offline"], false);
        assert_eq!(found["more"], false);
        let items = found["items"].as_array().unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0]["place"]["message"], json!(answer));
        assert_eq!(items[0]["place"]["thread"], json!(word));
        assert_eq!(items[1]["author"]["name"], "Rohan Karki");
        assert_eq!(items[1]["place"]["name"], "talk");
        assert_eq!(
            items[1]["text"],
            json!([{"text": "The ", "hit": false}, {"text": "invoice", "hit": true},
                {"text": " for @Ada is ready", "hit": false}])
        );
        let count = |found: Value| found["items"].as_array().unwrap().len();
        assert_eq!(count(ask(json!({"text": "invoice", "from": karki}))), 2);
        assert_eq!(count(ask(json!({"text": "invoice", "from": shah}))), 0);
        assert_eq!(
            count(ask(json!({"text": "invoice", "channel": channel}))),
            2
        );
        assert_eq!(count(ask(json!({"text": "invoice", "files": true}))), 0);
        assert_eq!(count(ask(json!({"text": "invoice", "beforeMs": 1000}))), 0);
        assert_eq!(count(ask(json!({"text": "invoice", "skip": 1}))), 1);
        assert_eq!(ask(json!({"text": "i"}))["idle"], true);
        std::fs::remove_dir_all(&device.dir).ok();
    })
    .await
    .unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_poll_is_asked_answered_and_ended(pool: PgPool) {
    let Office {
        device,
        ada: _,
        rohans: [(karki, one), (shah, _two)],
        _caches,
    } = office(&pool).await;
    let (device, channel) = open_channel(device, [karki, shah]).await;
    wait_for(&one, "the channel", |m| {
        m.room(channel).is_some_and(|room| room.member)
    })
    .await;
    let device = tokio::task::spawn_blocking(move || {
        let ask = |options: Value| {
            device.call(
                &json!({"t": "PostPoll", "channel": channel, "question": "Lunch?",
                "options": options}),
            )
        };
        assert_eq!(
            ask(json!(["Rice", ""]))["error"],
            "Write at least two options."
        );
        assert_eq!(ask(json!(["Rice", "Noodles", ""]))["error"], Value::Null);
        device
    })
    .await
    .unwrap();
    wait_for(&one, "the poll", |m| {
        m.messages(channel).iter().any(|row| row.poll.is_some())
    })
    .await;
    let id = one
        .model()
        .messages(channel)
        .iter()
        .find(|row| row.poll.is_some())
        .unwrap()
        .id;
    one.mutate(Op::Vote {
        id,
        chosen: vec![1],
    })
    .unwrap();
    tokio::task::spawn_blocking(move || {
        let is = |m: &Value| m["id"] == json!(id);
        let poll = has(&device, "the vote", |m| is(m) && m["poll"]["voters"] == 1)["poll"].clone();
        assert_eq!(poll["choices"][1]["names"], json!(["Rohan"]));
        assert_eq!(poll["choices"][1]["mine"], false);
        assert_eq!(
            [
                &poll["open"],
                &poll["canVote"],
                &poll["canEnd"],
                &poll["many"]
            ],
            [true, true, true, false]
        );
        let vote = |option| device.ok(&json!({"t": "Vote", "id": id, "option": option}));
        vote(0);
        let both = has(&device, "both votes", |m| is(m) && m["poll"]["voters"] == 2);
        assert_eq!(both["canEdit"], false);
        assert_eq!(both["poll"]["choices"][0]["names"], json!(["You"]));
        vote(1);
        has(&device, "the other choice", |m| {
            is(m) && m["poll"]["choices"][1]["votes"] == 2 && m["poll"]["choices"][0]["votes"] == 0
        });
        vote(1);
        has(&device, "no choice", |m| is(m) && m["poll"]["voters"] == 1);
        let far = device.call(&json!({"t": "Vote", "id": id, "option": 7}));
        assert_eq!(far["error"], "Loomis did not expect that here.");
        device.ok(&json!({"t": "ClosePoll", "id": id}));
        has(&device, "the end", |m| is(m) && m["poll"]["open"] == false);
        let late = device.call(&json!({"t": "Vote", "id": id, "option": 0}));
        assert_eq!(late["error"], "This poll has ended.");
        std::fs::remove_dir_all(&device.dir).ok();
    })
    .await
    .unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn words_wait_and_messages_come_back(pool: PgPool) {
    let Office {
        device,
        ada: _,
        rohans: [(karki, one), (shah, _two)],
        _caches,
    } = office(&pool).await;
    let (device, channel) = open_channel(device, [karki, shah]).await;
    wait_for(&one, "the channel", |m| {
        m.room(channel).is_some_and(|room| room.member)
    })
    .await;
    let (word, op) = post(channel, "Look at this", None, &[]);
    one.mutate(op).unwrap();
    tokio::task::spawn_blocking(move || {
        let hour = client::now_ms() + 3_600_000;
        let later = |text: &str, at: i64| {
            device.call(&json!({"t": "SendLater", "channel": channel, "text": text,
                "mentions": [], "atMs": at}))
        };
        assert_eq!(
            later("Late", 1)["error"],
            "Choose a time that is still to come."
        );
        assert_eq!(later("Good morning", hour)["error"], Value::Null);
        assert_eq!(later("See you", hour + 1000)["error"], Value::Null);
        device
            .phone
            .sees("both wait", |e| e["t"] == "Chat" && e["waiting"] == 2);
        device.ok(&json!({"t": "Watch", "screens": [{"t": "Saved"},
            {"t": "Chat", "channel": channel}]}));
        let kept = |what: &str, holds: &dyn Fn(&Value) -> bool| {
            device.phone.sees(what, |e| e["t"] == "Kept" && holds(e))
        };
        let both = kept("the list", &|e| e["waiting"][1]["said"] == "See you");
        assert_eq!(both["waiting"][0]["place"]["name"], "talk");
        let (first, second) = (&both["waiting"][0]["id"], &both["waiting"][1]["id"]);

        let moved = device.ok(&json!({"t": "MoveLater", "id": first, "atMs": hour + 5000}));
        assert_eq!(moved["undo"], true);
        kept("the new time", &|e| e["waiting"][1]["atMs"] == hour + 5000);
        let words = device.ok(&json!({"t": "DropLater", "id": first}));
        assert_eq!(words["value"]["text"], "Good morning");
        device.ok(&json!({"t": "SendWaiting", "id": second}));
        has(&device, "the message", |m| m["text"] == "See you");
        kept("nothing waits", &|e| e.get("waiting").is_none());
        let gone = device.call(&json!({"t": "SendWaiting", "id": second}));
        assert_eq!(gone["error"], "That item no longer exists.");

        has(&device, "the message", |m| m["id"] == json!(word));
        device.ok(&json!({"t": "Remind", "id": word, "atMs": hour}));
        has(&device, "the time", |m| m["remindMs"] == hour);
        kept("the reminder", &|e| {
            e["reminders"][0]["message"]["id"] == json!(word)
        });
        device.ok(&json!({"t": "Remind", "id": word}));
        kept("no reminder", &|e| e.get("reminders").is_none());
        std::fs::remove_dir_all(&device.dir).ok();
    })
    .await
    .unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_spoken_message_is_made_sent_and_heard(pool: PgPool) {
    let Office {
        device,
        ada: _,
        rohans: [(karki, one), (shah, _two)],
        _caches,
    } = office(&pool).await;
    let (device, channel) = open_channel(device, [karki, shah]).await;
    tokio::task::spawn_blocking(move || {
        // Two seconds of a tone, as the phone's microphone gives them.
        let raw = device.dir.join("voice.pcm");
        let samples = (0..32_000_i16).map(|at| if at % 80 < 40 { 9000 } else { -9000 });
        let bytes: Vec<u8> = samples.flat_map(i16::to_le_bytes).collect();
        std::fs::write(&raw, bytes).unwrap();
        let made = device.ok(&json!({"t": "FinishVoice", "path": raw}))["value"].take();
        assert_eq!(made["ms"], 2000);
        assert!(!raw.exists(), "what the microphone gave goes");
        device.ok(&json!({"t": "SendMessage", "channel": channel, "text": "Call me?"}));
        let asked = has(&device, "the question", |m| m["said"] == "Call me?");
        let sent = json!({"t": "SendVoice", "channel": channel, "path": made["path"],
            "replyTo": asked["id"]});
        device.ok(&sent);
        let message = has(&device, "the message", |m| {
            m["files"][0]["voice"]["ms"] == 2000
        });
        assert_eq!(message["said"], "Voice message, 0:02");
        assert_eq!(message["files"][0]["voice"]["bars"], made["bars"]);
        let hear = json!({"t": "HearVoice", "id": message["files"][0]["id"]});
        let place = device.ok(&hear)["value"].take();
        let heard = std::fs::read(place.as_str().unwrap()).unwrap();
        assert_eq!(domain::voice_note_samples(&heard).unwrap().len(), 32_000);
        assert_eq!(device.ok(&hear)["value"], place, "it is here now");

        std::fs::write(&raw, [0; 64]).unwrap();
        let short = device.call(&json!({"t": "FinishVoice", "path": raw}));
        assert!(short["error"].is_string());
        std::fs::remove_dir_all(&device.dir).ok();
    })
    .await
    .unwrap();
    wait_for(&one, "the message", |m| {
        let mut all = m.messages(channel).into_iter();
        all.any(|row| row.files.len() == 1 && row.reply_to.is_some())
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn chats_are_kept_in_groups(pool: PgPool) {
    let Office {
        device,
        ada: _,
        rohans: [(karki, _one), (shah, _two)],
        _caches,
    } = office(&pool).await;
    let (device, channel) = open_channel(device, [karki, shah]).await;
    tokio::task::spawn_blocking(move || {
        let sees = |what: &str, holds: &dyn Fn(&Value) -> bool| {
            let shown = |e: &Value| e["t"] == "Chats" && holds(&e["groups"]);
            device.phone.sees(what, shown)["groups"].clone()
        };
        device.ok(&json!({"t": "Favour", "channel": channel, "on": true}));
        let groups = sees("a favourite", &|g| g[0]["chats"][0] == json!(channel));
        assert_eq!(groups[0]["name"], "Favourites");
        assert_eq!(groups[0]["id"], Value::Null);
        let nameless = device.call(&json!({"t": "MakeGroup", "name": " "}));
        assert_eq!(nameless["error"], "Give the group a name first.");
        let made = json!({"t": "MakeGroup", "name": "Clients", "channel": channel});
        assert_eq!(device.ok(&made)["undo"], true);
        let groups = sees("the group", &|g| g[0]["name"] == "Clients");
        assert_eq!(groups.as_array().unwrap().len(), 1, "it is in one of them");
        assert_eq!(groups[0]["chats"], json!([channel]));
        let id = &groups[0]["id"];
        device.ok(&json!({"t": "NameGroup", "id": id, "name": "Work"}));
        sees("the name", &|g| g[0]["name"] == "Work");
        device.ok(&json!({"t": "MoveToGroup", "channel": channel}));
        sees("it is empty", &|g| g[0]["chats"] == json!([]));
        device.ok(&json!({"t": "MoveToGroup", "channel": channel, "group": id}));
        sees("it is back", &|g| g[0]["chats"] == json!([channel]));
        device.ok(&json!({"t": "RemoveGroup", "id": id}));
        sees("no group", &|g| g == &json!([]));
        let gone = device.call(&json!({"t": "NameGroup", "id": id, "name": "Work"}));
        assert_eq!(gone["error"], "That item no longer exists.");
        std::fs::remove_dir_all(&device.dir).ok();
    })
    .await
    .unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_workspace_has_emoji_of_its_own(pool: PgPool) {
    const PICTURE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../installer/art/disk.png");
    let Office {
        device,
        ada: _,
        rohans: [(karki, _one), (shah, _two)],
        _caches,
    } = office(&pool).await;
    let (device, channel) = open_channel(device, [karki, shah]).await;
    tokio::task::spawn_blocking(move || {
        let add = |name: &str| json!({"t": "AddEmoji", "name": name, "path": PICTURE});
        assert_eq!(
            device.call(&add("tada"))["error"],
            "There is an emoji with that name. Choose another one."
        );
        device.ok(&add("Party cat"));
        let session = device
            .phone
            .sees("the emoji", |e| e["emoji"][0]["name"] == "party_cat");
        assert_eq!(session["addsEmoji"], true);
        assert!(session["emoji"][0]["by"].is_string());
        let picture = json!({"t": "Picture", "id": session["emoji"][0]["picture"]});
        assert!(device.ok(&picture)["value"].is_string());
        let found = device.ok(&json!({"t": "FindEmoji", "query": "party"}))["value"].take();
        assert_eq!(found[0]["glyph"], ":party_cat:");

        let post =
            json!({"t": "SendMessage", "channel": channel, "text": ":party_cat:", "mentions": []});
        device.ok(&post);
        let message = has(&device, "the message", |m| m["text"] == ":party_cat:");
        assert_eq!(message["large"], true);
        let react = |emoji: &str, on: bool| {
            device
                .call(&json!({"t": "ReactMessage", "id": message["id"], "emoji": emoji, "on": on}))
        };
        assert_eq!(react(":party_cat:", true)["error"], Value::Null);
        has(&device, "the reaction", |m| {
            m["reactions"][0]["emoji"] == ":party_cat:"
        });
        assert!(react(":no_such:", true)["error"].is_string());
        device.phone.forget();
        device.ok(&json!({"t": "RemoveEmoji", "name": "party_cat"}));
        device.phone.sees("it is gone", |e| e["emoji"] == json!([]));
        assert!(react(":party_cat:", true)["error"].is_string());
        assert_eq!(react(":party_cat:", false)["error"], Value::Null);
        std::fs::remove_dir_all(&device.dir).ok();
    })
    .await
    .unwrap();
}

/// Reading the answers to a message leaves what is new in its channel for later.
#[sqlx::test(migrations = "../../migrations")]
async fn a_thread_is_read_by_itself(pool: PgPool) {
    let Office {
        device,
        ada: _,
        rohans: [(karki, one), (shah, _two)],
        _caches,
    } = office(&pool).await;
    let (device, channel) = open_channel(device, [karki, shah]).await;
    let (device, mine) = tokio::task::spawn_blocking(move || {
        device.ok(&json!({"t": "SendMessage", "channel": channel, "text": "Shall we?"}));
        let mine = has(&device, "her message", |m| m["sending"] == false);
        (device, id_of(&mine))
    })
    .await
    .unwrap();
    wait_for(&one, "her message", |m| m.message(mine).is_some()).await;
    for thread in [Some(mine), None, None] {
        one.mutate(post(channel, "Yes", thread, &[]).1).unwrap();
    }
    tokio::task::spawn_blocking(move || {
        let chat = json!({"t": "Chat", "channel": channel, "thread": mine});
        let screens = json!([{"t": "Inbox"}, {"t": "Chats"}, chat]);
        device.ok(&json!({"t": "Watch", "screens": screens}));
        device.phone.sees("news in the channel", |e| {
            e["t"] == "Chats" && e["chats"][0]["unread"] == 2
        });
        device.phone.sees("the answer", |e| {
            e["t"] == "Chat" && e["thread"] == json!(mine) && e["news"] == 1
        });
        device.phone.forget();
        device.ok(&json!({"t": "ReadChat", "channel": channel, "thread": mine}));
        device
            .phone
            .sees("the answer read", |e| e["t"] == "Inbox" && e["unread"] == 0);
        device.phone.sees("everything sent", |e| e["waiting"] == 0);
        device.ok(&json!({"t": "Watch", "screens": []}));
        device.phone.forget();
        device.ok(&json!({"t": "Watch", "screens": [{"t": "Chats"}]}));
        let chats = device.phone.sees("the chats", |e| e["t"] == "Chats");
        assert_eq!(chats["chats"][0]["unread"], 2);
        std::fs::remove_dir_all(&device.dir).ok();
    })
    .await
    .unwrap();
}
