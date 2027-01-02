use std::net::SocketAddr;

use domain::{ChannelId, ChannelKind, MessageId, UserId, direct_channel};
use protocol::Op;
use sqlx::PgPool;
use tokio::net::TcpListener;

use crate::{
    tests::{Ui, World},
    views::{Workspace, inbox::Told, tests::with_owner},
};

const NAMES: [&str; 3] = ["launch", "acme", "plans"];

fn ready(ui: &mut Ui) {
    ui.until("online", Ui::online);
    ui.until("the members", |ui| {
        let members = |root: &crate::views::Workspace, _: &gpui::App| {
            root.engine().model().members().next().is_some()
        };
        ui.root.read_with(&ui.app, members).unwrap()
    });
}

/// Opens the Inbox and makes a channel from the keyboard; the cursor is in its composer.
fn new_channel(ui: &mut Ui, name: &str) {
    ready(ui);
    ui.keys("g c shift-n");
    assert_eq!(ui.focused(), "Name", "{:#?}", ui.nodes());
    ui.type_text(name);
    ui.keys("enter");
    assert_eq!(
        ui.focused(),
        format!("Message #{name}"),
        "{:#?}",
        ui.nodes()
    );
}

/// Makes and opens a channel from the keyboard, online or not.
fn channel_with_name(ui: &mut Ui, name: &str) {
    on(ui, Workspace::new_channel);
    ui.type_text(name);
    ui.keys("enter");
}

fn say(ui: &mut Ui, text: &str) {
    ui.type_text(text);
    ui.keys("enter");
    assert!(ui.shows("Article", text), "{:#?}", ui.nodes());
}

fn saved(ui: &mut Ui) {
    ui.until("the server to confirm", |ui| ui.pending() == 0);
}

fn send(ui: &mut Ui, op: Op) {
    let root = ui.root;
    root.update(&mut ui.cx, |this, _, cx| this.mutate(op, cx))
        .unwrap();
    saved(ui);
}

/// `kind` channel `name` made by `ui`'s person with `people` in it.
fn channel_with(ui: &mut Ui, name: &str, kind: domain::ChannelKind, people: Vec<UserId>) {
    let id = domain::ChannelId::from_uuid(uuid::Uuid::now_v7());
    let op = Op::CreateChannel {
        id,
        kind,
        name: name.to_owned(),
        topic: String::new(),
        members: people,
        voice: false,
    };
    send(ui, op);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_conversation_from_the_keyboard_alone(pool: PgPool) {
    with_owner(pool, |ui| {
        ready(ui);
        ui.keys("ctrl-shift-n");
        ui.type_text("Website");
        ui.keys("enter");
        saved(ui);
        new_channel(ui, "launch");
        ui.keys("enter");
        assert!(!ui.shows("Article", ""), "an empty message is not sent");

        ui.type_text("First line");
        ui.keys("shift-enter");
        ui.type_text("second line");
        ui.keys("enter");
        ui.until("the message", |ui| {
            ui.shows("Article", "First line second line")
                || ui.shows("Article", "First line\nsecond line")
        });
        saved(ui);
        ui.until("it is sent", |ui| ui.shows("Article", ". Sent"));

        // ↑ changes the last message, and Esc leaves it as it was.
        ui.keys("up");
        assert_eq!(ui.focused(), "Edit message");
        ui.keys("escape");
        assert_eq!(ui.focused(), "Message #launch");
        ui.keys("up ctrl-a");
        ui.type_text("Ship it");
        ui.keys("enter");
        assert!(ui.shows("Article", "edited: Ship it"), "{:#?}", ui.nodes());
        saved(ui);

        // Out of the composer onto the message: save it, pin it, decide it, react to it.
        ui.keys("escape");
        assert!(ui.focused().contains("Ship it"), "{}", ui.focused());
        ui.keys("s");
        assert!(ui.shows("Alert", "Saved for later"));
        ui.keys("p d");
        assert!(ui.shows("Article", "Decision"), "{:#?}", ui.nodes());
        assert!(ui.shows("Article", "Pinned"));
        ui.keys("shift-r");
        assert!(ui.shows("Dialog", "Emoji"), "{:#?}", ui.nodes());
        assert_eq!(ui.focused(), "Find an emoji");
        ui.type_text("✅");
        ui.keys("enter");
        assert!(ui.shows("Button", "✅ 1, You"), "{:#?}", ui.nodes());
        saved(ui);

        // A reply, in the thread beside it.
        assert!(ui.focused().contains("Ship it"), "{}", ui.focused());
        ui.keys("h");
        assert_eq!(ui.focused(), "Reply in thread");
        say(ui, "On it");
        ui.until("the count", |ui| ui.shows("Button", "1 reply"));
        ui.keys("escape");
        assert!(!ui.shows("Complementary", "Thread"));
        saved(ui);

        // A task: the one project is taken without asking, and its card goes on the message.
        ui.until("the message again", |ui| ui.focused().contains("Ship it"));
        ui.keys("t");
        assert!(
            ui.shows("Alert", "“Ship it” created from this message"),
            "{:#?}",
            ui.nodes()
        );
        ui.until("the card", |ui| ui.shows("Button", "Open WEB-1, Ship it"));

        // `#` names a task in the text, and only where a word starts.
        ui.keys("m");
        ui.type_text("See issue#ship");
        assert!(ui.maybe_bounds("mention-menu").is_none());
        ui.keys("ctrl-a");
        ui.type_text("See #ship");
        assert!(
            ui.maybe_bounds("mention-menu").is_some(),
            "{:#?}",
            ui.nodes()
        );
        ui.keys("enter");
        ui.type_text("today");
        ui.keys("enter");
        assert!(ui.shows("Article", "See WEB-1 today"), "{:#?}", ui.nodes());
        saved(ui);

        // The saved message waits on its own tab.
        ui.click("inbox-entry");
        ui.click("inbox-tab-Saved");
        assert!(ui.shows("ListItem", "Ship it"), "{:#?}", ui.nodes());
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn mentions_unread_counts_and_what_the_other_person_hears(pool: PgPool) {
    let world = World::start(pool).await;
    let bob = world.member("member").await;
    let (owners, bobs) = (world.token(world.owner).await, world.token(bob).await);
    let (server, workspace, owner) = (world.server, world.workspace, world.owner);
    tokio::task::spawn_blocking(move || {
        let ada = &mut Ui::open(server, workspace, owner, &owners);
        ready(ada);
        channel_with(ada, "launch", domain::ChannelKind::Public, vec![bob]);
        let bobs_ui = &mut Ui::open(server, workspace, bob, &bobs);
        ready(bobs_ui);

        ada.keys("g c");
        assert!(ada.shows("ListItem", "launch"), "{:#?}", ada.nodes());
        ada.press("enter");
        assert_eq!(ada.focused(), "Message #launch");
        ada.type_text("Hello @mem");
        assert!(ada.shows("Menu", "Mention someone") || ada.maybe_bounds("mention-menu").is_some());
        ada.keys("enter");
        ada.type_text("look");
        ada.keys("enter");
        saved(ada);

        bobs_ui.until("the count", |ui| {
            ui.shows("Button", "Notifications, 1 unread, G then I")
        });
        assert!(
            bobs_ui.shows("Alert", "ada in launch: Hello @member"),
            "{:#?}",
            bobs_ui.nodes()
        );
        bobs_ui.keys("g c");
        bobs_ui.until("the message", |ui| ui.shows("Article", "Hello @member"));
        // On the screen, it is read.
        bobs_ui.until("it is read", |ui| {
            ui.shows("Button", "Notifications, G then I")
        });
        saved(bobs_ui);

        // The mention stays in Activity, and leads back to where it was said.
        bobs_ui.click("inbox-entry");
        assert!(
            bobs_ui.shows("ListItem", "ada mentioned you in launch"),
            "{:#?}",
            bobs_ui.nodes()
        );
        bobs_ui.click("inbox-go-to-message");
        assert!(bobs_ui.shows("Article", "Hello @member"));

        // A direct conversation says when it was seen.
        let root = ada.root;
        root.update(&mut ada.cx, |this, window, cx| {
            this.message_person(bob, window, cx);
        })
        .unwrap();
        ada.frame();
        say(ada, "Lunch?");
        saved(ada);
        bobs_ui.until("the direct message", |ui| {
            ui.shows("Button", "Chat, 1 unread, G then C")
        });
        bobs_ui
            .root
            .update(&mut bobs_ui.cx, |this, window, cx| {
                this.open_channel(direct_channel(owner, bob), window, cx);
            })
            .unwrap();
        bobs_ui.until("Lunch", |ui| ui.shows("Article", "Lunch?"));
        ada.until("it is seen", |ui| ui.shows("Article", "Lunch?. Seen"));
        // Typing shows to the other person.
        bobs_ui.type_text("Yes");
        ada.until("typing", |ui| ui.shows("Status", "is typing"));
    })
    .await
    .unwrap();
}

/// A network between the app and its server: dropping the runtime pulls the plug.
fn wire(address: SocketAddr, server: SocketAddr) -> tokio::runtime::Runtime {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let listener = runtime.block_on(TcpListener::bind(address)).unwrap();
    runtime.spawn(async move {
        while let Ok((mut app, _)) = listener.accept().await {
            tokio::spawn(async move {
                let mut end = tokio::net::TcpStream::connect(server).await.unwrap();
                let _ = tokio::io::copy_bidirectional(&mut app, &mut end).await;
            });
        }
    });
    runtime
}

#[sqlx::test(migrations = "../../migrations")]
async fn messages_wait_offline_and_go_in_order(pool: PgPool) {
    let world = World::start(pool).await;
    let token = world.token(world.owner).await;
    let (server, workspace, owner) = (world.server, world.workspace, world.owner);
    let spare = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address: SocketAddr = spare.local_addr().unwrap();
    drop(spare);
    tokio::task::spawn_blocking(move || {
        let network = wire(address, server);
        let ui = &mut Ui::open(address, workspace, owner, &token);
        new_channel(ui, "launch");
        say(ui, "zero");
        saved(ui);
        network.shutdown_background();
        ui.until("the offline banner", |ui| ui.shows("Status", "Offline"));

        let texts = ["zero", "one", "two", "three", "to three"];
        for text in &texts[1..4] {
            say(ui, text);
        }
        assert!(
            ui.shows("Article", "three. Waiting for a connection"),
            "{:#?}",
            ui.nodes()
        );
        assert_eq!(ui.pending(), 3);
        // One that waits itself can be answered; both go in order.
        let launch = channel_id(ui, "launch");
        let three = newest(ui, launch).id;
        ui.keys("escape r");
        say(ui, "to three");
        assert_eq!(ui.pending(), 4);
        // A channel whose first page never came does not pass for an empty one.
        channel_with_name(ui, "later");
        assert!(ui.shows("Label", "You are offline"), "{:#?}", ui.nodes());
        ui.click("channel-launch");
        let network = wire(address, server);
        ui.click("strip-sync-now");
        saved(ui);
        ui.until("sent", |ui| ui.shows("Article", "three. Sent"));
        let said = |this: &crate::views::Workspace, _: &gpui::App| {
            let model = this.engine().model();
            let channel = model.channels().into_iter().find(|c| c.name == "launch");
            let mut messages = model.messages(channel.unwrap().id);
            assert!(messages.iter().all(|m| m.number > 0), "the server has them");
            messages.sort_by_key(|m| m.number);
            messages.iter().map(|m| m.text.clone()).collect::<Vec<_>>()
        };
        assert_eq!(ui.root.read_with(&ui.app, said).unwrap(), texts);
        assert_eq!(newest(ui, launch).reply_to, Some(three));
        network.shutdown_background();
    })
    .await
    .unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_guest_sees_only_the_client_channel_and_sharing_there_asks_first(pool: PgPool) {
    let world = World::start(pool).await;
    let guest = world.member("guest").await;
    let (owners, guests) = (world.token(world.owner).await, world.token(guest).await);
    let (server, workspace, owner) = (world.server, world.workspace, world.owner);
    tokio::task::spawn_blocking(move || {
        let ada = &mut Ui::open(server, workspace, owner, &owners);
        ready(ada);
        channel_with(ada, NAMES[0], domain::ChannelKind::Public, Vec::new());
        channel_with(ada, NAMES[1], domain::ChannelKind::Client, vec![guest]);
        channel_with(ada, NAMES[2], domain::ChannelKind::Private, Vec::new());
        ada.keys("g c");
        assert!(
            ada.shows("ListItem", "acme, a client can see this channel"),
            "{:#?}",
            ada.nodes()
        );
        ada.click("channel-launch");
        say(ada, "Margin is thin");
        saved(ada);
        ada.keys("escape shift-s");
        assert!(
            ada.shows("CheckBox", ", private"),
            "a private channel says so: {:#?}",
            ada.nodes()
        );
        ada.type_text("acme");
        ada.keys("enter");
        assert!(ada.shows("CheckBox", "acme"), "{:#?}", ada.nodes());
        ada.click("forward-send");
        assert!(
            ada.shows("Alert", "Forward to #acme?")
                || ada.shows("Dialog", "Forward to #acme?")
                || ada.shows("AlertDialog", "Forward to #acme?"),
            "{:#?}",
            ada.nodes()
        );
        // Esc leaves the question, then the choice of places.
        ada.keys("escape escape");
        assert!(!ada.shows("Dialog", "Forward message"));
        saved(ada);
        let shared = |ui: &mut Ui| {
            ui.root
                .read_with(&ui.app, |this, _| {
                    let model = this.engine().model();
                    let rows = model.channels();
                    let id = rows.iter().find(|row| row.name == "acme").unwrap().id;
                    model.messages(id).len()
                })
                .unwrap()
        };
        assert_eq!(shared(ada), 0, "nothing went without an answer");
        ada.keys("shift-s");
        ada.type_text("acme");
        ada.keys("enter");
        ada.click("forward-send");
        ada.confirm();
        assert_eq!(shared(ada), 1);
        saved(ada);

        let sita = &mut Ui::open(server, workspace, guest, &guests);
        ready(sita);
        sita.keys("g c");
        sita.until("the shared message", |ui| {
            ui.shows("Article", "Margin is thin")
        });
        assert!(!sita.shows("ListItem", "launch"), "{:#?}", sita.nodes());
        assert!(!sita.shows("ListItem", "plans"));
        assert!(!sita.shows("Button", "New channel"));
        assert!(!sita.shows("Button", "New message or channel"));
        sita.keys("shift-n");
        assert!(sita.shows("Alert", "Your role cannot make channels."));
        // A guest may answer.
        sita.keys("m");
        say(sita, "Thank you");
        saved(sita);
    })
    .await
    .unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn deleting_asks_and_undo_brings_it_back(pool: PgPool) {
    with_owner(pool, |ui| {
        new_channel(ui, "launch");
        say(ui, "Oops");
        saved(ui);
        ui.keys("escape shift-delete");
        assert!(ui.shows("Article", "Oops"), "it asks first");
        ui.confirm();
        assert!(!ui.shows("Article", "Oops"), "{:#?}", ui.nodes());
        assert!(ui.shows("Alert", "Message deleted"));
        ui.click("chat-log");
        ui.keys("ctrl-z");
        ui.until("the message is back", |ui| ui.shows("Article", "Oops"));
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn every_part_of_the_page_has_a_name_and_drafts_stay(pool: PgPool) {
    with_owner(pool, |ui| {
        ui.cx.update(|_, cx| cx.set_reduce_motion(true));
        new_channel(ui, "launch");
        say(ui, "Hello");
        ui.type_text("a draft");
        let root = ui.root;
        root.update(&mut ui.cx, crate::views::Workspace::new_channel)
            .unwrap();
        ui.frame();
        assert_eq!(ui.focused(), "Name");
        ui.type_text("launch");
        ui.keys("enter");
        assert!(
            ui.shows("Alert", "There is already a channel called launch"),
            "{:#?}",
            ui.nodes()
        );
        ui.keys("ctrl-a");
        ui.type_text("plans");
        ui.keys("enter");
        assert_eq!(ui.focused(), "Message #plans");
        ui.click("channel-launch");
        let draft = ui
            .root
            .update(&mut ui.cx, |this, window, cx| {
                let place = this.writing_place(super::Side::Log).unwrap();
                this.composer(place, window, cx).input.read(cx).value()
            })
            .unwrap();
        assert_eq!(draft, "a draft");
        for size in [1440., 820., 420.] {
            ui.cx
                .simulate_resize(gpui::size(gpui::px(size), gpui::px(900.)));
            ui.frame();
            let tree = ui.tree();
            for node in tree["nodes"].as_object().unwrap().values() {
                let aria = &node["aria"];
                let actions = aria["on_action"].to_string();
                if !(actions.contains("Focus") || actions.contains("Click")) {
                    continue;
                }
                let role = aria["role"].as_str().unwrap_or_default();
                let label = aria["label"].as_str().unwrap_or_default();
                assert!(
                    !matches!(role, "" | "Unknown" | "GenericContainer")
                        && !label.trim().is_empty(),
                    "{size}: a control without a name: {node:#}"
                );
            }
        }
        // One pane at a time: Esc goes back to the list.
        assert!(!ui.shows("List", "Channels and people"));
        ui.keys("escape");
        assert!(ui.shows("List", "Channels and people"), "{:#?}", ui.nodes());
    })
    .await;
}

fn post(channel: ChannelId, thread: Option<MessageId>, text: &str) -> (MessageId, Op) {
    let id = MessageId::from_uuid(uuid::Uuid::now_v7());
    let op = Op::PostMessage {
        id,
        channel,
        thread,
        text: text.to_owned(),
        mentions: Vec::new(),
        files: Vec::new(),
        card: None,
        share: None,
        reply_to: None,
        quiet: false,
        shout: None,
    };
    (id, op)
}

fn mentioning(user: UserId, (id, mut op): (MessageId, Op)) -> (MessageId, Op) {
    if let Op::PostMessage { mentions, .. } = &mut op {
        mentions.push(user);
    }
    (id, op)
}

/// Sends `op` without waiting for the server.
fn put(ui: &mut Ui, (id, op): (MessageId, Op)) -> MessageId {
    let sent = ui
        .root
        .update(&mut ui.cx, |this, _, cx| this.mutate(op, cx));
    assert!(sent.unwrap());
    id
}

fn on<T>(
    ui: &mut Ui,
    run: impl FnOnce(&mut Workspace, &mut gpui::Window, &mut gpui::Context<Workspace>) -> T,
) -> T {
    let got = ui.root.update(&mut ui.cx, run).unwrap();
    ui.frame();
    got
}

fn channel_id(ui: &mut Ui, name: &str) -> ChannelId {
    on(ui, |this, _, _| {
        let model = this.engine().model();
        let rows = model.channels();
        rows.iter().find(|row| row.name == name).unwrap().id
    })
}

fn held(ui: &mut Ui, id: MessageId) -> bool {
    on(ui, |this, _, _| this.engine().model().message(id).is_some())
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_message_that_is_not_here_yet_is_waited_for(pool: PgPool) {
    let world = World::start(pool).await;
    let bob = world.member("member").await;
    let (owners, bobs) = (world.token(world.owner).await, world.token(bob).await);
    let (server, workspace, owner) = (world.server, world.workspace, world.owner);
    tokio::task::spawn_blocking(move || {
        let ada = &mut Ui::open(server, workspace, owner, &owners);
        ready(ada);
        channel_with(ada, "launch", ChannelKind::Public, vec![bob]);
        let room = channel_id(ada, "launch");
        let first = put(ada, post(room, None, "The very first word"));
        let root = put(ada, post(room, None, "Where do we meet?"));
        let answer = put(ada, mentioning(bob, post(room, Some(root), "At noon")));
        for n in 0..140 {
            put(ada, post(room, None, &format!("filler {n}")));
        }
        saved(ada);

        let ui = &mut Ui::open(server, workspace, bob, &bobs);
        ready(ui);
        ui.keys("g c");
        ui.until("the answer", |ui| held(ui, answer));
        assert!(!held(ui, root), "its thread is not here");
        let notice = on(ui, |this, _, _| {
            let model = this.engine().model();
            let notices = model.chat_notices();
            notices.iter().find(|n| n.message == answer).unwrap().id
        });
        ui.click("inbox-entry");
        on(ui, |this, window, cx| {
            this.open_notification(notice, window, cx);
        });
        ui.until("the thread", |ui| ui.shows("Complementary", "Thread"));
        ui.until("the answer in it", |ui| ui.shows("Article", "At noon"));
        assert_eq!(ui.focused(), "Reply in thread");
        ui.wait(300);
        let count = |ui: &mut Ui| on(ui, |this, _, _| this.engine().model().messages(room).len());
        assert!(count(ui) < 100, "a thread does not page the channel");

        // At the very top one page comes, not all of them.
        let before = count(ui);
        on(ui, |this, _, _| {
            let top = gpui::ListOffset {
                item_ix: 0,
                offset_in_item: gpui::px(0.),
            };
            this.chat.as_ref().unwrap().log.scroll.scroll_to(top);
        });
        ui.frame();
        ui.until("an older page", |ui| count(ui) > before);
        for _ in 0..5 {
            ui.frame();
            ui.wait(100);
        }
        assert!(count(ui) <= before + 50, "{before}, then {}", count(ui));

        // One that is not here is asked for, and only then said to be gone.
        on(ui, |this, window, cx| this.go_to_message(first, window, cx));
        assert!(!ui.shows("Alert", "deleted"), "{:#?}", ui.nodes());
        ui.until("the first word", |ui| {
            ui.shows("Article", "The very first word")
        });
        let nowhere = MessageId::from_uuid(uuid::Uuid::now_v7());
        on(ui, |this, window, cx| {
            this.go_to_message(nowhere, window, cx);
        });
        ui.until("the answer to that", |ui| {
            ui.shows("Alert", "It may have been deleted")
        });
    })
    .await
    .unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_answer_in_a_direct_thread_counts_and_is_not_said_to_be_seen(pool: PgPool) {
    let world = World::start(pool).await;
    let bob = world.member("member").await;
    let (owners, bobs) = (world.token(world.owner).await, world.token(bob).await);
    let (server, workspace, owner) = (world.server, world.workspace, world.owner);
    tokio::task::spawn_blocking(move || {
        let ada = &mut Ui::open(server, workspace, owner, &owners);
        ready(ada);
        on(ada, |this, window, cx| this.message_person(bob, window, cx));
        let room = direct_channel(owner, bob);
        let root = put(ada, post(room, None, "Lunch?"));
        saved(ada);
        let ui = &mut Ui::open(server, workspace, bob, &bobs);
        ready(ui);
        ui.keys("g c");
        on(ui, |this, window, cx| this.open_channel(room, window, cx));
        ui.until("it is read", |ui| {
            ui.shows("Button", "Notifications, G then I")
        });

        // Bob looks elsewhere: an answer to him waits, though the log has nothing new.
        ui.keys("g m");
        put(ada, mentioning(bob, post(room, Some(root), "At noon")));
        saved(ada);
        ui.until("the badge", |ui| {
            ui.shows("Button", "Notifications, 1 unread")
        });

        // He reads on in the log, past the answer's number, and never opens the thread.
        put(ada, post(room, None, "Or at one?"));
        saved(ada);
        ui.keys("g c");
        on(ui, |this, window, cx| this.open_channel(room, window, cx));
        ada.until("the log is seen", |ui| {
            ui.shows("Article", "Or at one?. Seen")
        });
        on(ada, |this, window, cx| this.open_answers(root, window, cx));
        ada.until("the answer", |ui| ui.shows("Article", "At noon"));
        assert!(ada.shows("Article", "At noon. Sent"), "{:#?}", ada.nodes());
    })
    .await
    .unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn what_covers_the_messages_keeps_them_unread(pool: PgPool) {
    let world = World::start(pool).await;
    let bob = world.member("member").await;
    let (owners, bobs) = (world.token(world.owner).await, world.token(bob).await);
    let (server, workspace, owner) = (world.server, world.workspace, world.owner);
    tokio::task::spawn_blocking(move || {
        let ada = &mut Ui::open(server, workspace, owner, &owners);
        ready(ada);
        channel_with(ada, "launch", ChannelKind::Public, vec![bob]);
        channel_with(ada, "plans", ChannelKind::Public, Vec::new());
        let room = channel_id(ada, "launch");
        let ui = &mut Ui::open(server, workspace, bob, &bobs);
        ready(ui);
        ui.keys("g c");
        // Not in this one: there is no composer to put the cursor in.
        let plans = channel_id(ui, "plans");
        let there = put(ada, post(plans, None, "Only for members"));
        saved(ada);
        on(ui, |this, window, cx| this.open_channel(plans, window, cx));
        assert!(ui.focused().starts_with("plans"), "{}", ui.focused());
        // He joins before he answers there: nothing offers a reply that would not come.
        ui.until("the message", |ui| {
            ui.maybe_bounds(&format!("message-log-{there}")).is_some()
        });
        on(ui, |this, window, cx| {
            this.focus_last_message(super::Side::Log, window, cx);
        });
        assert!(ui.shows("Toolbar", "Message actions"), "{:#?}", ui.nodes());
        assert!(ui.shows("Button", "Forward, Shift+S"));
        assert!(!ui.shows("Button", "Reply, R"), "{:#?}", ui.nodes());
        ui.keys("shift-f10");
        assert!(ui.maybe_bounds("chat-act-reply").is_none());
        ui.keys("escape");

        on(ui, |this, window, cx| this.open_channel(room, window, cx));
        ui.cx
            .simulate_resize(gpui::size(gpui::px(420.), gpui::px(900.)));
        on(ui, Workspace::toggle_details);
        assert!(ui.shows("Complementary", "Details"), "{:#?}", ui.nodes());
        let said = put(ada, post(room, None, "Hello"));
        saved(ada);
        ui.until("the message", |ui| held(ui, said));
        ui.wait(300);
        ui.frame();
        let unread = |ui: &mut Ui| {
            on(ui, |this, _, _| {
                this.engine().model().unread_channels().contains_key(&room)
            })
        };
        assert!(unread(ui), "the details cover it");
        on(ui, |this, window, cx| this.go_to_message(said, window, cx));
        assert!(!ui.shows("Complementary", "Details"));
        ui.until("it is read", |ui| !unread(ui));
    })
    .await
    .unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn nothing_written_is_lost(pool: PgPool) {
    with_owner(pool, |ui| {
        new_channel(ui, "launch");
        say(ui, "Hello");
        saved(ui);
        let room = channel_id(ui, "launch");
        channel_with(ui, "plans", ChannelKind::Public, Vec::new());

        // A change to a message waits like a draft while another channel is open.
        ui.keys("up ctrl-a");
        ui.type_text("Hello there");
        ui.click("channel-plans");
        ui.until("its first page", |ui| {
            ui.shows("Label", "Welcome to #plans")
        });
        ui.click("channel-launch");
        assert!(ui.maybe_bounds("chat-edit").is_some(), "{:#?}", ui.nodes());
        on(ui, |this, window, cx| {
            this.edit_last(window, cx);
        });
        assert_eq!(ui.focused(), "Edit message");
        ui.keys("enter");
        assert!(ui.shows("Article", "Hello there"), "{:#?}", ui.nodes());
        saved(ui);

        // The server refuses a message whose task it does not know.
        let (id, mut op) = post(room, None, "Keep these words");
        if let Op::PostMessage { card, .. } = &mut op {
            *card = Some(domain::IssueId::from_uuid(uuid::Uuid::now_v7()));
        }
        put(ui, (id, op));
        ui.type_text("newer");
        ui.until("the refusal", |ui| {
            ui.shows("Alert", "Your message in launch")
        });
        let draft = on(ui, |this, window, cx| {
            let composer = this.composer((room, None), window, cx);
            composer.input.read(cx).value().to_string()
        });
        assert_eq!(draft, "Keep these words\nnewer");

        // The note of a forward goes back too; one without a note leaves nothing behind.
        let forwards = ["", "Look at this"].map(|note| {
            let mut op = post(room, None, note).1;
            if let Op::PostMessage { share, .. } = &mut op {
                *share = Some(id);
            }
            client::Rejection {
                mutation: uuid::Uuid::now_v7(),
                code: protocol::RejectCode::NotFound,
                op,
            }
        });
        on(ui, |this, window, cx| {
            this.put_back(&forwards, window, cx);
        });
        assert_eq!(written(ui, room), "Look at this\nKeep these words\nnewer");

        // So do one that was to be sent later, and a poll.
        let refused = [
            Op::ScheduleMessage {
                id: super::super::chat::message_id(),
                channel: room,
                thread: None,
                text: "Good morning".to_owned(),
                mentions: Vec::new(),
                send_ms: 1,
            },
            Op::PostPoll {
                id: super::super::chat::message_id(),
                channel: room,
                thread: None,
                question: "Lunch?".to_owned(),
                options: vec!["Pizza".to_owned(), "Soup".to_owned()],
                many: false,
                secret: false,
                ends_ms: None,
            },
        ];
        let refused = refused.map(|op| client::Rejection {
            mutation: uuid::Uuid::now_v7(),
            code: protocol::RejectCode::Invalid,
            op,
        });
        on(ui, |this, window, cx| this.put_back(&refused, window, cx));
        assert_eq!(
            written(ui, room),
            "Good morning\nLunch?\n- Pizza\n- Soup\nLook at this\nKeep these words\nnewer"
        );

        // Out of the channel meanwhile: the words go where they can be pasted from.
        let gone = ChannelId::from_uuid(uuid::Uuid::now_v7());
        let lost = ["First", "second"].map(|text| client::Rejection {
            mutation: uuid::Uuid::now_v7(),
            code: protocol::RejectCode::NotFound,
            op: post(gone, None, text).1,
        });
        on(ui, |this, window, cx| this.put_back(&lost, window, cx));
        assert!(ui.shows("Alert", "What you wrote is copied"));
        let kept = ui.cx.read_from_clipboard().and_then(|item| item.text());
        assert_eq!(kept.as_deref(), Some("First\nsecond"));
        // One of files alone has no words to copy: what was copied stays.
        let bare = client::Rejection {
            mutation: uuid::Uuid::now_v7(),
            code: protocol::RejectCode::NotFound,
            op: post(gone, None, "").1,
        };
        on(ui, |this, window, cx| this.put_back(&[bare], window, cx));
        let kept = ui.cx.read_from_clipboard().and_then(|item| item.text());
        assert_eq!(kept.as_deref(), Some("First\nsecond"));
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn leaving_a_message_goes_back_to_where_it_was(pool: PgPool) {
    with_owner(pool, |ui| {
        ready(ui);
        ui.keys("ctrl-shift-n");
        ui.type_text("Website");
        ui.keys("enter");
        saved(ui);
        ui.keys("g c");
        channel_with(ui, "plans", ChannelKind::Private, Vec::new());
        channel_with(ui, "launch", ChannelKind::Public, Vec::new());
        let (plans, launch) = (channel_id(ui, "plans"), channel_id(ui, "launch"));
        on(ui, |this, window, cx| this.open_channel(plans, window, cx));
        say(ui, "Raise the price");
        saved(ui);

        // A task shows a private channel's words to a whole project: that is asked first.
        ui.keys("escape t");
        assert!(!ui.shows("Alert", "created from this message"));
        ui.confirm();
        assert!(
            ui.shows("Alert", "“Raise the price” created from this message"),
            "{:#?}",
            ui.nodes()
        );
        saved(ui);

        // Deleting an answer stays in its thread.
        let said = on(ui, |this, _, _| this.engine().model().messages(plans)[0].id);
        on(ui, |this, window, cx| this.open_answers(said, window, cx));
        say(ui, "Not yet");
        saved(ui);
        on(ui, |this, window, cx| {
            this.focus_last_message(super::Side::Thread, window, cx);
        });
        ui.keys("shift-delete");
        ui.confirm();
        assert_eq!(ui.focused(), "Reply in thread");
        saved(ui);

        // The same message passed on twice is two blocks, each with its own name.
        for _ in 0..2 {
            let (_, mut op) = post(launch, None, "");
            if let Op::PostMessage { share, .. } = &mut op {
                *share = Some(said);
            }
            send(ui, op);
        }
        saved(ui);
        on(ui, |this, window, cx| this.open_channel(launch, window, cx));
        let blocks = |ui: &mut Ui| {
            let nodes = ui.nodes();
            let shared = nodes.iter().filter(|n| n.1.contains("Go to the message"));
            shared.count()
        };
        ui.until("both", |ui| blocks(ui) == 2);

        // Passing one of those on passes on what it carries.
        let carrier = newest(ui, launch).id;
        on(ui, |this, window, cx| {
            this.open_forward(carrier, window, cx);
        });
        ui.type_text("plans");
        ui.keys("enter");
        ui.click("forward-send");
        saved(ui);
        let carried = newest(ui, plans).shared.map(|shared| shared.id);
        assert_eq!(carried, Some(said));

        // One in an archived channel says where it is, and nothing else opens.
        let archive = Op::UpdateChannel {
            id: plans,
            name: None,
            topic: None,
            archived: Some(true),
        };
        send(ui, archive);
        on(ui, |this, window, cx| this.go_to_message(said, window, cx));
        assert!(ui.shows("Alert", "archived"), "{:#?}", ui.nodes());
        assert!(ui.shows("Heading", "launch"));
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_decision_log_lists_every_channel_and_leads_back_to_the_message(pool: PgPool) {
    with_owner(pool, |ui| {
        ready(ui);
        ui.keys("g l");
        ui.until("an empty log", |ui| ui.shows("Label", "No decisions yet"));
        ui.keys("escape");

        new_channel(ui, "launch");
        say(ui, "We ship on Friday");
        saved(ui);
        ui.keys("escape d");
        saved(ui);
        ui.keys("shift-n");
        ui.type_text("plans");
        ui.keys("enter");
        say(ui, "Three plans, billed yearly");
        say(ui, "Only a thought");
        saved(ui);
        ui.keys("escape k d");
        saved(ui);

        // The last decided first, and the keyboard on it.
        ui.keys("g l");
        assert!(ui.shows("Heading", "Decision log"), "{:#?}", ui.nodes());
        assert!(ui.shows("ListItem", "We ship on Friday"));
        assert!(!ui.shows("ListItem", "Only a thought"));
        assert!(ui.focused().contains("Three plans"), "{}", ui.focused());
        assert!(ui.focused().contains("Decided by"), "{}", ui.focused());
        ui.keys("j");
        assert!(ui.focused().contains("We ship on Friday"));

        // Its own search.
        ui.keys("/");
        assert_eq!(ui.focused(), "Search decisions");
        ui.type_text("THREE");
        assert!(ui.shows("ListItem", "Three plans"));
        assert!(!ui.shows("ListItem", "We ship on Friday"));
        ui.type_text(" nothing");
        assert!(ui.shows("Label", "Nothing found"), "{:#?}", ui.nodes());
        ui.keys("escape");
        assert!(ui.shows("ListItem", "We ship on Friday"));

        // Enter goes to the message where it was written, and the log is gone.
        ui.keys("j j");
        assert!(
            ui.focused().contains("We ship on Friday"),
            "{}",
            ui.focused()
        );
        ui.press("enter");
        ui.until("the channel", |ui| ui.shows("Heading", "launch"));
        assert!(!ui.shows("Heading", "Decision log"));

        // Closing and opening the Inbox keeps a log that was left open.
        ui.keys("escape g l g h g c");
        assert!(ui.shows("Heading", "Decision log"), "{:#?}", ui.nodes());
        for width in [1440., 820., 420.] {
            ui.cx
                .simulate_resize(gpui::size(gpui::px(width), gpui::px(900.)));
            ui.cx.run_until_parked();
            assert!(ui.shows("ListItem", "We ship on Friday"), "{width}");
        }

        // When the decision under the keyboard goes, the keyboard is on the next one.
        ui.keys("g l i");
        assert!(ui.focused().contains("Three plans"), "{}", ui.focused());
        ui.keys("ctrl-z");
        ui.until("the next one", |ui| {
            ui.focused().contains("We ship on Friday")
        });
        assert!(ui.shows("Heading", "Decision log"), "{:#?}", ui.nodes());
        assert!(!ui.shows("ListItem", "Three plans"));

        // The last one goes too: the page has the keyboard, so the keys go on working.
        let root = ui.root;
        let last = root
            .update(&mut ui.cx, |this, _, _| {
                this.engine.model().decisions()[0].id
            })
            .unwrap();
        send(
            ui,
            Op::DecideMessage {
                id: last,
                on: false,
            },
        );
        ui.until("an empty log", |ui| ui.shows("Label", "No decisions yet"));
        assert_eq!(ui.focused(), "Chat");
        ui.keys("/");
        assert_eq!(ui.focused(), "Search decisions");
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn esc_leaves_a_message_being_changed_alone_while_something_covers_it(pool: PgPool) {
    with_owner(pool, |ui| {
        ready(ui);
        new_channel(ui, "launch");
        say(ui, "We ship on Friday");
        saved(ui);
        ui.keys("escape d");
        saved(ui);
        ui.keys("e");
        assert_eq!(ui.focused(), "Edit message");
        ui.type_text(" at noon");

        ui.click("chat-decisions");
        assert!(ui.shows("Heading", "Decision log"), "{:#?}", ui.nodes());
        ui.keys("escape");
        ui.keys("g l");
        ui.press("enter");
        ui.until("the channel", |ui| ui.shows("Heading", "launch"));
        assert!(
            ui.shows("MultilineTextInput", "Edit message"),
            "{:#?}",
            ui.nodes()
        );

        // On the screen, Esc still gives it up.
        ui.keys("escape");
        assert!(ui.shows("Dialog", "Discard your changes to this message?"));
        ui.confirm();
        assert!(!ui.shows("MultilineTextInput", "Edit message"));
        assert!(ui.shows("Article", "We ship on Friday"));
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn esc_closes_a_thread_over_a_message_being_changed(pool: PgPool) {
    with_owner(pool, |ui| {
        ready(ui);
        new_channel(ui, "launch");
        say(ui, "We ship on Friday");
        saved(ui);
        let said = on(ui, |this, _, _| {
            let room = this.chat.as_ref().and_then(|chat| chat.open);
            this.engine().model().messages(room.unwrap())[0].id
        });
        // The page is between one pane and two side by side: the thread lies over the messages.
        ui.cx
            .simulate_resize(gpui::size(gpui::px(900.), gpui::px(900.)));
        ui.keys("escape d");
        saved(ui);
        ui.keys("e");
        assert_eq!(ui.focused(), "Edit message");
        ui.type_text(" at noon");

        on(ui, |this, window, cx| this.open_answers(said, window, cx));
        assert!(ui.shows("Complementary", "Thread"), "{:#?}", ui.nodes());
        on(ui, |this, window, _| {
            let room = this.room(window);
            assert!(room.floats && !room.single);
        });
        ui.keys("escape");
        assert!(!ui.shows("Complementary", "Thread"));
        assert!(
            ui.shows("MultilineTextInput", "Edit message"),
            "{:#?}",
            ui.nodes()
        );

        // With nothing over it, Esc gives it up.
        ui.keys("escape");
        assert!(ui.shows("Dialog", "Discard your changes to this message?"));
        ui.confirm();
        assert!(!ui.shows("MultilineTextInput", "Edit message"));
        assert!(ui.shows("Article", "We ship on Friday"));
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn esc_closes_the_thread_beside_the_log_before_it_leaves_the_page(pool: PgPool) {
    with_owner(pool, |ui| {
        ready(ui);
        new_channel(ui, "launch");
        say(ui, "We ship on Friday");
        saved(ui);
        ui.cx
            .simulate_resize(gpui::size(gpui::px(1600.), gpui::px(900.)));
        ui.keys("escape h");
        assert_eq!(ui.focused(), "Reply in thread");
        on(ui, |this, window, _| assert!(!this.room(window).floats));

        // From the main composer it goes to the messages first, as without a thread.
        on(ui, |this, window, cx| {
            this.write_message(super::Side::Log, window, cx);
        });
        assert_eq!(ui.focused(), "Message #launch");
        ui.keys("escape");
        assert!(
            ui.focused().contains("We ship on Friday"),
            "{}",
            ui.focused()
        );
        assert!(ui.shows("Complementary", "Thread"), "{:#?}", ui.nodes());

        // The focus is on the log, not in the thread: the thread still goes first.
        ui.keys("escape");
        assert!(!ui.shows("Complementary", "Thread"), "{:#?}", ui.nodes());
        assert!(ui.shows("Heading", "launch"), "still on the page");
        assert!(
            ui.focused().contains("We ship on Friday"),
            "{}",
            ui.focused()
        );
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn one_esc_leaves_the_decision_log_though_details_were_open(pool: PgPool) {
    with_owner(pool, |ui| {
        ready(ui);
        new_channel(ui, "launch");
        ui.cx
            .simulate_resize(gpui::size(gpui::px(420.), gpui::px(900.)));
        on(ui, Workspace::toggle_details);
        assert!(ui.shows("Complementary", "Details"), "{:#?}", ui.nodes());
        on(ui, Workspace::open_decision_log);
        assert!(ui.shows("Heading", "Decision log"), "{:#?}", ui.nodes());
        ui.keys("escape");
        assert!(!ui.shows("Heading", "Decision log"), "{:#?}", ui.nodes());
    })
    .await;
}

/// `op`, answering `to`.
fn answering(to: MessageId, (id, mut op): (MessageId, Op)) -> (MessageId, Op) {
    if let Op::PostMessage { reply_to, .. } = &mut op {
        *reply_to = Some(to);
    }
    (id, op)
}

fn row(ui: &mut Ui, id: MessageId) -> protocol::MessageRow {
    on(ui, |this, _, _| {
        this.engine().model().message(id).unwrap().clone()
    })
}

/// The newest message of `room`.
fn newest(ui: &mut Ui, room: ChannelId) -> protocol::MessageRow {
    on(ui, |this, _, _| {
        let model = this.engine().model();
        let messages = model.messages(room);
        (*messages.last().unwrap()).clone()
    })
}

fn written(ui: &mut Ui, room: ChannelId) -> String {
    on(ui, |this, window, cx| {
        let composer = this.composer((room, None), window, cx);
        composer.input.read(cx).value().to_string()
    })
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_reply_from_the_keyboard_and_what_becomes_of_the_message_it_answers(pool: PgPool) {
    with_owner(pool, |ui| {
        new_channel(ui, "launch");
        let room = channel_id(ui, "launch");
        say(ui, "When do we ship?");
        saved(ui);
        let first = newest(ui, room).id;

        // R answers it, and says once that the thread moved to H.
        ui.keys("escape r");
        assert_eq!(ui.focused(), "Message #launch");
        assert!(ui.shows("Alert", "H opens the thread"), "{:#?}", ui.nodes());
        assert!(ui.shows("Group", "Replying to"), "{:#?}", ui.nodes());
        // One's own message tells nobody: there is nothing to switch.
        assert!(ui.maybe_bounds("chat-tells-log").is_none());
        ui.type_text("On Friday");
        // Esc gives up the reply and keeps the text.
        ui.keys("escape");
        assert!(!ui.shows("Group", "Replying to"));
        assert_eq!(written(ui, room), "On Friday");
        assert_eq!(ui.focused(), "Message #launch");
        ui.keys("escape r enter");
        saved(ui);
        assert!(!ui.shows("Group", "Replying to"));
        let reply = newest(ui, room);
        assert_eq!(
            (reply.text.as_str(), reply.reply_to),
            ("On Friday", Some(first))
        );
        assert!(
            ui.shows("Button", "When do we ship?. Go to it"),
            "{:#?}",
            ui.nodes()
        );

        // The line follows an edit, and says when the message is gone.
        send(
            ui,
            Op::EditMessage {
                id: first,
                text: "When exactly?".to_owned(),
                mentions: Vec::new(),
            },
        );
        ui.frame();
        assert!(ui.shows("Button", "When exactly?. Go to it"));
        send(
            ui,
            Op::DeleteMessage {
                id: first,
                deleted: true,
            },
        );
        ui.frame();
        assert!(!ui.shows("Button", "Go to it"));
        assert!(
            ui.shows("Article", "replying to a deleted message: On Friday"),
            "{:#?}",
            ui.nodes()
        );
        assert!(ui.maybe_bounds("chat-reply-line").is_none());

        // In a thread, an answer in it can be answered too.
        ui.keys("escape h");
        assert_eq!(ui.focused(), "Reply in thread");
        say(ui, "At noon");
        saved(ui);
        ui.keys("escape");
        on(ui, |this, window, cx| {
            this.open_answers(reply.id, window, cx);
        });
        ui.frame();
        on(ui, |this, window, cx| {
            this.focus_last_message(super::Side::Thread, window, cx);
        });
        ui.keys("r");
        assert_eq!(ui.focused(), "Reply in thread");
        ui.type_text("Or at one");
        ui.keys("enter");
        saved(ui);
        let last = on(ui, |this, _, _| {
            let model = this.engine().model();
            let thread = model.thread(reply.id);
            let texts = thread.iter().map(|m| (m.id, m.text.clone(), m.reply_to));
            texts.collect::<Vec<_>>()
        });
        assert_eq!(last.len(), 2, "{last:?}");
        let noon = last.iter().find(|m| m.1 == "At noon").unwrap().0;
        let answers = |m: &(MessageId, String, Option<MessageId>)| m.2 == Some(noon);
        assert!(last.iter().any(answers), "{last:?}");
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn whom_a_reply_tells_and_the_way_there_and_back(pool: PgPool) {
    let world = World::start(pool).await;
    let bob = world.member("member").await;
    let (owners, bobs) = (world.token(world.owner).await, world.token(bob).await);
    let (server, workspace, owner) = (world.server, world.workspace, world.owner);
    tokio::task::spawn_blocking(move || {
        let ada = &mut Ui::open(server, workspace, owner, &owners);
        ready(ada);
        channel_with(ada, "launch", ChannelKind::Public, vec![bob]);
        let room = channel_id(ada, "launch");
        let old = put(ada, post(room, None, "The very first word"));
        let early = put(ada, post(room, None, "An early word"));
        for n in 0..130 {
            put(ada, post(room, None, &format!("filler {n}")));
        }
        let near = put(ada, post(room, None, "Lunch at noon?"));
        saved(ada);

        let ui = &mut Ui::open(server, workspace, bob, &bobs);
        ready(ui);
        ui.keys("g c");
        on(ui, |this, window, cx| this.open_channel(room, window, cx));
        ui.until("the newest", |ui| ui.shows("Article", "Lunch at noon?"));
        ui.keys("escape r");
        assert!(ui.shows("Switch", "about this reply"), "{:#?}", ui.nodes());
        // Off, and the next reply starts the same way.
        ui.click("chat-tells-log");
        on(ui, |this, window, cx| {
            this.write_message(super::Side::Log, window, cx);
        });
        ui.type_text("Gladly");
        ui.keys("enter");
        saved(ui);
        assert_eq!(newest(ui, room).reply_to, Some(near));
        let told = on(ada, |this, _, _| this.engine().model().chat_notices().len());
        assert_eq!(told, 0, "a quiet reply tells nobody");
        assert!(on(ui, |this, _, _| this
            .chat
            .as_ref()
            .unwrap()
            .habits
            .quiet));

        // A double click beside a text answers it.
        let line = ui.bounds(&format!("message-log-{near}"));
        let beside = gpui::point(line.right() - gpui::px(20.), line.bottom() - gpui::px(4.));
        ui.cx.simulate_click(beside, gpui::Modifiers::default());
        ui.cx.simulate_event(gpui::MouseDownEvent {
            position: beside,
            click_count: 2,
            ..Default::default()
        });
        ui.cx.simulate_event(gpui::MouseUpEvent {
            position: beside,
            click_count: 2,
            ..Default::default()
        });
        ui.frame();
        assert!(ui.shows("Group", "Replying to"), "{:#?}", ui.nodes());
        ui.click("chat-no-reply-log");
        assert!(!ui.shows("Group", "Replying to"));
        assert_eq!(ui.focused(), "Message #launch");

        // A draft from before may answer a message that is not here: the bar asks for it.
        assert!(!held(ui, early));
        on(ui, |this, window, cx| {
            let draft = client::Draft {
                text: "Well".to_owned(),
                reply_to: Some(early),
                quiet: false,
            };
            this.engine().save_draft(room, None, Some(draft));
            this.chat = None;
            this.ready_chat(super::Tab::Messages, window, cx);
            this.open_channel(room, window, cx);
        });
        ui.until("whom it answers", |ui| {
            ui.shows("Group", "Replying to") && !ui.shows("Group", "Replying to a message")
        });
        ui.click("chat-no-reply-log");

        // An answer to a message that is not here: a line of the same height, then its words.
        assert!(!held(ui, old));
        let far = put(ada, answering(old, post(room, None, "Remember this?")));
        saved(ada);
        ui.until("the reply", |ui| held(ui, far));
        ui.until("what it answers", |ui| {
            ui.shows("Button", "The very first word. Go to it")
        });
        ui.click("chat-reply-line");
        // The reply quotes it: only its own row tells that it is here.
        let row = format!("message-log-{old}");
        ui.until("the first word", |ui| ui.maybe_bounds(&row).is_some());
        assert!(
            ui.shows("Button", "Back to where I was"),
            "{:#?}",
            ui.nodes()
        );
        ui.click("chat-way-back");
        ui.frame();
        assert!(ui.focused().contains("Remember this?"), "{}", ui.focused());
        assert!(!ui.shows("Button", "Back to where I was"));
    })
    .await
    .unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn what_was_begun_waits_with_its_reply_and_shows_a_pencil(pool: PgPool) {
    with_owner(pool, |ui| {
        new_channel(ui, "launch");
        let room = channel_id(ui, "launch");
        say(ui, "Who comes?");
        saved(ui);
        let asked = newest(ui, room).id;
        ui.keys("escape r");
        ui.type_text("Half a thou");
        channel_with(ui, "plans", ChannelKind::Public, Vec::new());
        ui.click("channel-plans");
        assert!(
            ui.shows("ListItem", "launch, unsent text"),
            "{:#?}",
            ui.nodes()
        );
        assert!(ui.maybe_bounds("channel-draft").is_some());

        // The page as after a restart: what the device kept is there.
        on(ui, |this, window, cx| {
            this.chat = None;
            this.ready_chat(super::Tab::Messages, window, cx);
            this.open_channel(room, window, cx);
        });
        assert_eq!(written(ui, room), "Half a thou");
        assert!(ui.shows("Group", "Replying to"), "{:#?}", ui.nodes());
        assert!(ui.maybe_bounds("channel-draft").is_none(), "it is open");
        ui.type_text("ght");
        ui.keys("enter");
        saved(ui);
        let sent = newest(ui, room);
        assert_eq!(
            (sent.text.as_str(), sent.reply_to),
            ("Half a thought", Some(asked))
        );
        ui.click("channel-plans");
        assert!(!ui.shows("ListItem", "unsent text"));
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn emoji_by_name_and_marks_while_writing(pool: PgPool) {
    with_owner(pool, |ui| {
        new_channel(ui, "launch");
        let room = channel_id(ui, "launch");
        // A time, an address and a smile are not the start of one.
        ui.type_text("At 10:30 https://a :)");
        assert!(ui.maybe_bounds("mention-menu").is_none());
        ui.keys("ctrl-a");
        ui.type_text("Go :rocke");
        assert!(ui.shows("MenuItem", "rocket"), "{:#?}", ui.nodes());
        ui.keys("tab");
        assert_eq!(written(ui, room), "Go 🚀 ");
        let used = on(ui, |this, _, _| this.engine().often_used());
        assert_eq!(used[0], "🚀");
        // A name nothing has goes out with Enter as it is.
        ui.type_text(":zzqx");
        ui.keys("enter");
        assert_eq!(newest(ui, room).text, "Go 🚀 :zzqx");

        // Ctrl+B and Ctrl+I put marks round what is selected, and take them off.
        ui.type_text("now");
        ui.keys("ctrl-a");
        assert!(
            ui.shows("Toolbar", "Format the selected text"),
            "{:#?}",
            ui.nodes()
        );
        ui.keys("ctrl-b");
        assert_eq!(written(ui, room), "**now**");
        ui.keys("ctrl-i");
        assert_eq!(written(ui, room), "***now***");
        ui.keys("ctrl-b ctrl-i");
        assert_eq!(written(ui, room), "now");
        for (keys, marked) in [
            ("ctrl-shift-x", "~~now~~"),
            ("ctrl-e", "`now`"),
            ("ctrl-shift-h", "||now||"),
        ] {
            ui.keys(keys);
            assert_eq!(written(ui, room), marked);
            ui.keys(keys);
            assert_eq!(written(ui, room), "now");
        }
        ui.keys("ctrl-shift-k");
        assert_eq!(written(ui, room), "[now](https://)");
        ui.keys("ctrl-a");
        ui.type_text("now");
        ui.keys("ctrl-a");
        ui.click("chat-format-hidden");
        assert_eq!(written(ui, room), "||now||");
        assert_eq!(
            ui.focused(),
            "Message #launch",
            "the text keeps the keyboard"
        );
        // The test's own Enter types over what is selected; a real keyboard's does not.
        ui.keys("end enter");
        saved(ui);

        // Hidden until someone asks, on the screen and for a screen reader.
        assert!(!ui.shows("Article", "now"), "{:#?}", ui.nodes());
        assert!(ui.shows("Article", "Hidden text"), "{:#?}", ui.nodes());
        ui.keys("escape shift-f10");
        ui.click("chat-act-showhidden");
        assert!(ui.shows("Article", ": now"), "{:#?}", ui.nodes());

        // The picker finds one by name; Shift+Enter leaves it open for the next.
        ui.keys("shift-f10");
        ui.click("chat-act-react");
        ui.type_text("rocket");
        ui.keys("shift-enter");
        assert!(ui.maybe_bounds("emoji-picker").is_some());
        ui.keys("escape");
        assert!(ui.maybe_bounds("emoji-picker").is_none());
        let given = newest(ui, room).reactions;
        assert_eq!(given[0].emoji, "🚀", "{given:?}");
        ui.click("chat-write-emoji-log");
        ui.type_text("tada");
        ui.keys("enter");
        assert_eq!(written(ui, room), "🎉");
        assert_eq!(ui.focused(), "Message #launch");
        ui.keys("ctrl-a");

        // Three emoji alone are large.
        ui.type_text("🎉🎉👋🏽");
        ui.keys("enter");
        assert!(ui.maybe_bounds("chat-large-emoji").is_some());

        // Words that lead elsewhere say where, and ask first.
        ui.type_text("[our site](https://loomis.example/x)");
        ui.keys("enter escape shift-f10");
        ui.click("chat-act-openlink");
        assert!(
            ui.shows("Label", "https://loomis.example/x"),
            "{:#?}",
            ui.nodes()
        );
        ui.keys("escape");
        assert!(ui.cx.opened_url().is_none());

        // A link in hidden text is not offered before that text is open.
        on(ui, |this, window, cx| {
            this.write_message(super::Side::Log, window, cx);
        });
        ui.type_text("||[a surprise](https://loomis.example/y)||");
        ui.keys("enter escape shift-f10");
        assert!(ui.maybe_bounds("chat-act-openlink").is_none());
        ui.click("chat-act-showhidden");
        ui.keys("shift-f10");
        assert!(ui.maybe_bounds("chat-act-openlink").is_some());

        // As with every popup, the press that closes the picker reaches nothing else; the next
        // one opens the menu.
        ui.click("chat-act-react");
        assert!(ui.maybe_bounds("emoji-picker").is_some());
        let line = newest(ui, room).id;
        let line = ui.bounds(&format!("message-log-{line}"));
        let at = gpui::point(line.left() + gpui::px(12.), line.center().y);
        let (right, none) = (gpui::MouseButton::Right, gpui::Modifiers::none());
        for opens in [false, true] {
            ui.cx.simulate_mouse_down(at, right, none);
            ui.cx.simulate_mouse_up(at, right, none);
            ui.frame();
            assert!(ui.maybe_bounds("emoji-picker").is_none());
            assert_eq!(ui.maybe_bounds("chat-menu").is_some(), opens);
            assert!(opens || ui.focused().contains("a surprise"));
        }
        ui.keys("escape");
        assert!(ui.focused().contains("a surprise"), "{}", ui.focused());
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn telling_everyone_asks_above_ten_and_chosen_writers_are_alone(pool: PgPool) {
    let world = World::start(pool).await;
    let bob = world.member("member").await;
    let mut all = vec![bob];
    for _ in 0..11 {
        all.push(world.member("member").await);
    }
    let (owners, bobs) = (world.token(world.owner).await, world.token(bob).await);
    let (server, workspace, owner) = (world.server, world.workspace, world.owner);
    tokio::task::spawn_blocking(move || {
        let ada = &mut Ui::open(server, workspace, owner, &owners);
        ready(ada);
        channel_with(ada, "small", ChannelKind::Public, vec![bob]);
        channel_with(ada, "launch", ChannelKind::Public, all);
        let (small, room) = (channel_id(ada, "small"), channel_id(ada, "launch"));
        ada.keys("g c");
        on(ada, |this, window, cx| this.open_channel(small, window, cx));
        ada.type_text("@every");
        assert!(
            ada.shows(
                "MenuItem",
                "@everyone, Everyone in this channel, Tells 1 person"
            ),
            "{:#?}",
            ada.nodes()
        );
        ada.keys("ctrl-a");
        ada.type_text("@he");
        assert!(ada.shows("MenuItem", "@here, Those who are active now, Tells"));
        ada.keys("ctrl-a");
        ada.type_text("@every");
        ada.keys("enter");
        ada.type_text("hello");
        ada.keys("enter");
        saved(ada);
        assert_eq!(newest(ada, small).shout, Some(domain::Shout::Everyone));

        on(ada, |this, window, cx| this.open_channel(room, window, cx));
        // In code a name is only a word: no question, no mark, and nobody is told.
        let handle = on(ada, |this, _, _| {
            let model = this.engine().model();
            domain::mention_handle(&model.member(bob).unwrap().email).unwrap()
        });
        ada.type_text(&format!("Write `@everyone` or `@{handle}`"));
        ada.keys("enter");
        assert!(!ada.shows("Label", "This tells"), "{:#?}", ada.nodes());
        saved(ada);
        let said = newest(ada, room);
        assert_eq!((said.shout, said.mentions), (None, Vec::new()));
        // A quote names people as any text does.
        ada.type_text(&format!("> @{handle} said so"));
        ada.keys("enter");
        saved(ada);
        assert_eq!(newest(ada, room).mentions, [bob]);

        // A name in the note of a forward is a mention too.
        ada.keys("escape shift-s");
        ada.type_text("small");
        ada.keys("enter");
        for _ in 0..20 {
            if ada.focused() != "Note, optional" {
                ada.keys("tab");
            }
        }
        assert_eq!(ada.focused(), "Note, optional");
        ada.type_text(&format!("@{handle} look"));
        ada.click("forward-send");
        saved(ada);
        let passed = newest(ada, small);
        assert_eq!(
            (passed.text, passed.mentions),
            (format!("@{handle} look"), vec![bob])
        );
        on(ada, |this, window, cx| {
            this.write_message(super::Side::Log, window, cx);
        });
        ada.type_text("@everyone we ship");
        ada.keys("enter");
        assert!(
            ada.shows("Label", "This tells 12 people."),
            "{:#?}",
            ada.nodes()
        );
        ada.keys("escape");
        // The test's own Enter also types a line end, which no real keyboard does.
        assert_eq!(
            written(ada, room).trim_end(),
            "@everyone we ship",
            "nothing went"
        );
        ada.keys("enter");
        ada.confirm();
        saved(ada);
        assert_eq!(newest(ada, room).text, "@everyone we ship");
        assert_eq!(written(ada, room), "");

        // A member may not: it is neither offered nor sent as one.
        let ui = &mut Ui::open(server, workspace, bob, &bobs);
        ready(ui);
        ui.keys("g c");
        on(ui, |this, window, cx| this.open_channel(room, window, cx));
        ui.until("the message", |ui| ui.shows("Article", "we ship"));
        ui.type_text("@every");
        assert!(!ui.shows("MenuItem", "@everyone"));
        ui.keys("ctrl-a");
        ui.type_text("@everyone hi");
        ui.keys("enter");
        saved(ui);
        assert_eq!(newest(ui, room).shout, None);

        // Only chosen people write from now on: Bob reads.
        on(ada, |this, window, cx| {
            this.edit_channel(room, window, cx);
        });
        ada.click("channel-writers");
        assert!(ada.shows("List", "People"), "{:#?}", ada.nodes());
        ada.click("channel-save");
        saved(ada);
        ui.until("the bar", |ui| {
            ui.shows("Label", "Only chosen people can write here.")
        });
        let op = Op::SetChannelWriters {
            channel: room,
            writers: domain::Writers::Chosen,
            people: vec![bob],
        };
        send(ada, op);
        ui.until("he may write again", |ui| {
            !ui.shows("Label", "Only chosen people can write here.")
        });
        // The dialog shows who is chosen.
        on(ada, |this, window, cx| {
            this.edit_channel(room, window, cx);
        });
        assert!(ada.shows("List", "People, 1 of "), "{:#?}", ada.nodes());
    })
    .await
    .unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn pins_have_a_panel_and_a_line_in_the_channel(pool: PgPool) {
    with_owner(pool, |ui| {
        new_channel(ui, "launch");
        ui.click("chat-pinned");
        assert!(ui.shows("Menu", "Pinned messages"), "{:#?}", ui.nodes());
        assert!(ui.maybe_bounds("chat-pin").is_none());
        ui.keys("escape");
        say(ui, "The door code");
        say(ui, "The menu");
        saved(ui);
        ui.keys("escape p");
        saved(ui);
        ui.until("the line", |ui| {
            ui.shows("Button", "You pinned a message. Go to it")
        });
        assert!(
            ui.shows("Button", "Pinned messages, 1"),
            "{:#?}",
            ui.nodes()
        );
        // Nobody answers a line like that; the message itself is one key away.
        on(ui, |this, window, cx| {
            this.focus_last_message(super::Side::Log, window, cx);
        });
        assert!(ui.focused().contains("You pinned"), "{}", ui.focused());
        ui.keys("r h s shift-s");
        assert!(!ui.shows("Group", "Replying to"));
        assert!(!ui.shows("Dialog", "Forward message"));
        assert!(!ui.shows("MultilineTextInput", "Reply in thread"));
        assert!(ui.focused().contains("You pinned"), "{}", ui.focused());
        assert_eq!(ui.pending(), 0, "nothing to keep about it");
        ui.keys("k k p");
        saved(ui);

        // The last pinned first; Enter goes to it.
        ui.click("chat-pinned");
        assert!(ui.focused().contains("The door code"), "{}", ui.focused());
        let read = |ui: &mut Ui| {
            on(ui, |this, _, _| {
                let chat = this.chat.as_ref().unwrap();
                std::rc::Rc::clone(&chat.pinned.as_ref().unwrap().2)
            })
        };
        let first = read(ui);
        on(ui, |_, _, cx| cx.notify());
        ui.frame();
        assert!(
            std::rc::Rc::ptr_eq(&first, &read(ui)),
            "read once, drawn often"
        );
        ui.keys("down");
        assert!(ui.focused().contains("The menu"), "{}", ui.focused());
        ui.press("enter");
        assert!(!ui.shows("Menu", "Pinned messages"));
        ui.click("chat-pinned");
        ui.click("chat-unpin-0");
        saved(ui);
        assert!(
            ui.shows("Button", "Pinned messages, 1"),
            "{:#?}",
            ui.nodes()
        );
        assert!(ui.focused().contains("The menu"), "{}", ui.focused());
        ui.click("chat-unpin-0");
        assert!(!ui.shows("Menu", "Pinned messages"));
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn what_is_new_is_counted_and_a_message_can_be_unread_again(pool: PgPool) {
    let world = World::start(pool).await;
    let bob = world.member("member").await;
    let (owners, bobs) = (world.token(world.owner).await, world.token(bob).await);
    let (server, workspace, owner) = (world.server, world.workspace, world.owner);
    tokio::task::spawn_blocking(move || {
        let ada = &mut Ui::open(server, workspace, owner, &owners);
        ready(ada);
        channel_with(ada, "launch", ChannelKind::Public, vec![bob]);
        channel_with(ada, "plans", ChannelKind::Public, vec![bob]);
        let (room, plans) = (channel_id(ada, "launch"), channel_id(ada, "plans"));
        let ui = &mut Ui::open(server, workspace, bob, &bobs);
        ready(ui);
        ui.keys("g c");
        on(ui, |this, window, cx| this.open_channel(plans, window, cx));
        let mut said = Vec::new();
        for n in 0..60 {
            said.push(put(ada, post(room, None, &format!("news {n}"))));
        }
        saved(ada);
        let last = said[59];
        ui.until("all of it", |ui| held(ui, last));
        on(ui, |this, window, cx| this.open_channel(room, window, cx));
        ui.until("the bar", |ui| ui.shows("Button", "60 new since"));
        ui.click("chat-news");
        assert!(ui.focused().contains("news 0"), "{}", ui.focused());
        assert!(!ui.shows("Button", "60 new since"), "{:#?}", ui.nodes());
        ui.until("it is read", |ui| ui.pending() == 0);

        // Something comes while they are further up: the way down says how many.
        put(ada, post(room, None, "one more"));
        saved(ada);
        ui.until("the number", |ui| {
            ui.shows("Button", "Jump to the newest message, 1 new")
        });
        ui.click("chat-newest");
        ui.until("the end", |ui| {
            !ui.shows("Button", "Jump to the newest message")
        });
        let unread = |ui: &mut Ui| {
            on(ui, |this, _, _| {
                let waits = this.engine().model().unread_channels();
                waits.get(&room).map_or(0, |unread| unread.messages)
            })
        };
        ui.until("read again", |ui| unread(ui) == 0);

        // U on a message: it and what follows wait, though the channel stays open.
        ui.keys("escape k u");
        assert!(
            ui.shows("Alert", "Marked unread from here"),
            "{:#?}",
            ui.nodes()
        );
        saved(ui);
        ui.wait(200);
        ui.frame();
        assert_eq!(unread(ui), 2);
        // Coming back reads it.
        on(ui, |this, window, cx| this.open_channel(plans, window, cx));
        on(ui, |this, window, cx| this.open_channel(room, window, cx));
        ui.until("read once more", |ui| unread(ui) == 0);
    })
    .await
    .unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_channel_is_muted_for_a_while_and_reactions_name_everyone(pool: PgPool) {
    with_owner(pool, |ui| {
        new_channel(ui, "launch");
        let room = channel_id(ui, "launch");
        ui.click("chat-notify");
        assert!(
            ui.shows("MenuItem", "Mute until tomorrow"),
            "{:#?}",
            ui.nodes()
        );
        ui.click("chat-mute-1");
        assert!(
            ui.shows("Button", "Notifications, muted until"),
            "{:#?}",
            ui.nodes()
        );
        assert!(ui.shows("ListItem", "launch, muted"));
        saved(ui);
        let until = on(ui, |this, _, _| this.engine().model().muted_until(room));
        let ahead = until.unwrap() - client::now_ms();
        assert!((ahead - 8 * 3_600_000).abs() < 60_000, "{ahead}");
        ui.click("chat-notify");
        assert!(ui.focused().starts_with("Unmute"), "{}", ui.focused());
        ui.press("enter");
        assert!(!ui.shows("ListItem", "launch, muted"));

        // One that runs out while the app is open shows it by itself.
        saved(ui);
        on(ui, |this, _, cx| {
            this.mute_channel(room, Some(client::now_ms() + 1_500), cx);
        });
        saved(ui);
        assert!(ui.shows("ListItem", "launch, muted"), "{:#?}", ui.nodes());
        std::thread::sleep(std::time::Duration::from_millis(1_600));
        ui.wait(1_600);
        assert!(!ui.shows("ListItem", "launch, muted"), "{:#?}", ui.nodes());

        say(ui, "Cake?");
        saved(ui);
        let id = newest(ui, room).id;
        for emoji in ["🎂", "👍"] {
            on(ui, |this, _, cx| {
                this.toggle_emoji(id, emoji.to_owned(), cx);
            });
        }
        saved(ui);
        ui.keys("escape shift-f10");
        ui.click("chat-act-reacted");
        assert!(ui.shows("Menu", "Reactions"), "{:#?}", ui.nodes());
        assert!(ui.shows("MenuItem", "🎂 "), "{:#?}", ui.nodes());
        ui.keys("escape");
        // A 21st kind is refused here, with the reason.
        let more = client::emoji::groups()[0].emoji.iter();
        let more: Vec<_> = more.map(|e| e.glyph.to_owned()).take(19).collect();
        for emoji in more {
            on(ui, |this, _, cx| this.toggle_emoji(id, emoji.clone(), cx));
        }
        assert_eq!(row(ui, id).reactions.len(), 20);
        assert!(
            ui.shows("Alert", "20 different reactions"),
            "{:#?}",
            ui.nodes()
        );
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_message_of_files_alone_is_called_by_their_names(pool: PgPool) {
    with_owner(pool, |ui| {
        new_channel(ui, "launch");
        let room = channel_id(ui, "launch");
        say(ui, "Hello");
        saved(ui);
        let said = newest(ui, room);
        let file = |name: &str| protocol::MessageFile {
            id: domain::AttachmentId::from_uuid(uuid::Uuid::now_v7()),
            name: name.to_owned(),
            size: 10,
            mime: "application/pdf".to_owned(),
            voice: None,
        };
        let shared = |text: &str, files| protocol::SharedMessage {
            id: said.id,
            channel: room,
            author: said.author,
            text: text.to_owned(),
            created_ms: None,
            files,
        };
        let forward = |text: &str, files| protocol::MessageRow {
            text: String::new(),
            shared: Some(shared(text, files)),
            ..said.clone()
        };
        let both = || vec![file("plan.pdf"), file("costs.pdf")];
        let rows = [
            forward("The plan", both()),
            forward("", both()),
            forward("", vec![file("plan.pdf")]),
            forward("", Vec::new()),
        ];
        let lines = on(ui, |this, _, _| {
            let model = this.engine().model();
            rows.map(|row| super::message::summary(&model, &row))
        });
        let expected = [
            "The plan",
            "plan.pdf and 1 more",
            "plan.pdf",
            "Forwarded a message",
        ];
        assert_eq!(lines, expected);
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_screen_reader_hears_hidden_text_only_once_it_is_open(pool: PgPool) {
    with_owner(pool, |ui| {
        new_channel(ui, "launch");
        let room = channel_id(ui, "launch");
        let id = put(ui, post(room, None, "It ends ||with a wedding|| I think"));
        assert!(ui.shows("Article", "It ends Hidden text I think"));
        let hears = |ui: &mut Ui| ui.tree().to_string().contains("with a wedding");
        assert!(!hears(ui), "{:#}", ui.tree());
        // Its thread, the pins and the line of an answer keep it covered as well.
        let (first, op) = post(room, None, "Is it?");
        let mut op = op;
        if let Op::PostMessage { reply_to, .. } = &mut op {
            *reply_to = Some(id);
        }
        put(ui, (first, op));
        assert!(ui.maybe_bounds("chat-reply-line").is_some());
        assert!(!hears(ui), "the line of an answer");
        on(ui, |this, window, cx| {
            this.mark_message(Op::PinMessage { id, on: true }, "Pinned", cx);
            this.open_answers(id, window, cx);
        });
        saved(ui);
        assert!(!hears(ui), "the thread");
        ui.click("chat-pinned");
        assert!(
            ui.shows("Dialog", "Pinned") || ui.shows("Menu", "Pinned"),
            "{:#?}",
            ui.nodes()
        );
        assert!(!hears(ui), "the pins");
        ui.keys("escape");
        on(ui, |this, _, cx| this.open_hidden([(id, false, 0)], cx));
        assert!(hears(ui), "{:#}", ui.tree());
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_channel_name_keeps_room_in_the_header(pool: PgPool) {
    let world = World::start(pool).await;
    let bob = world.member("member").await;
    let token = world.token(world.owner).await;
    let (server, workspace, owner) = (world.server, world.workspace, world.owner);
    tokio::task::spawn_blocking(move || {
        let ui = &mut Ui::open(server, workspace, owner, &token);
        ready(ui);
        let kind = domain::ChannelKind::Client;
        channel_with(ui, "a-name-of-some-length", kind, vec![bob]);
        let room = channel_id(ui, "a-name-of-some-length");
        let id = put(ui, post(room, None, "Hello"));
        for wide in [
            1_700., 1_484., 1_300., 1_240., 1_100., 1_000., 900., 700., 560.,
        ] {
            let size = gpui::size(gpui::px(wide), gpui::px(800.));
            ui.cx.simulate_resize(size);
            for thread in [false, true] {
                on(ui, |this, window, cx| {
                    this.open_channel(room, window, cx);
                    let floats = this.room(window).floats;
                    let chat = this.chat.as_mut().unwrap();
                    chat.details = Some(!thread && !floats);
                    if thread && !floats {
                        this.open_answers(id, window, cx);
                    }
                });
                ui.wait(400);
                let (name, pane) = (ui.bounds("chat-title"), ui.bounds("chat-talk"));
                assert!(
                    name.size.width >= gpui::px(96.),
                    "{wide} {thread}: {name:?}"
                );
                let last = ui.bounds("chat-details");
                assert!(
                    last.right() <= pane.right(),
                    "{wide} {thread}: {last:?} {pane:?}"
                );
            }
        }
        // With room for all of it, all of it is there.
        ui.cx
            .simulate_resize(gpui::size(gpui::px(2_000.), gpui::px(800.)));
        ui.wait(400);
        assert!(ui.maybe_bounds("chat-search").is_some());
        assert!(ui.maybe_bounds("chat-members-faces").is_some());
    })
    .await
    .unwrap();
}

/// A key of the message field would take the place of the same key everywhere else, such as Mute.
#[test]
fn the_message_field_takes_no_key_that_works_everywhere() {
    let everywhere = super::super::commands::COMMANDS.iter();
    let everywhere: Vec<_> = everywhere.flat_map(|command| command.keys).collect();
    for binding in super::bindings() {
        let keys: Vec<_> = binding
            .keystrokes()
            .iter()
            .map(|key| key.inner().unparse(gpui::OperatingSystem::Windows))
            .collect();
        let keys = keys.join(" ").replace("cmd-", "ctrl-");
        assert!(
            !keys.contains("shift") || !everywhere.iter().any(|key| **key == keys),
            "{keys} is a command too"
        );
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_file_in_chat_has_its_menu_on_a_key_and_goes_with_its_message(pool: PgPool) {
    with_owner(pool, |ui| {
        new_channel(ui, "launch");
        saved(ui);
        let room = channel_id(ui, "launch");
        let folder = std::env::temp_dir().join(format!("loomis-chat-{}", uuid::Uuid::now_v7()));
        std::fs::create_dir(&folder).unwrap();
        let path = folder.join("notes.txt");
        std::fs::write(&path, b"words").unwrap();
        on(ui, |this, window, cx| {
            this.attach_paths((room, None), std::slice::from_ref(&folder), window, cx);
        });
        assert!(ui.shows("Alert", "Drop files, not folders."));
        on(ui, |this, window, cx| {
            this.attach_paths((room, None), &[path], window, cx);
        });
        ui.until("the upload", |ui| {
            on(ui, |this, _, _| this.files_on_the_way().is_none())
        });
        say(ui, "Look");
        saved(ui);
        ui.until("its file", |ui| ui.shows("Button", "Open notes.txt, "));
        std::fs::remove_dir_all(&folder).unwrap();
        for _ in 0..60 {
            if ui.focused().starts_with("Open notes.txt, ") {
                break;
            }
            ui.keys("tab");
        }
        assert!(
            ui.focused().starts_with("Open notes.txt, "),
            "{}",
            ui.focused()
        );
        ui.keys("shift-f10");
        assert!(ui.shows("Menu", "notes.txt"), "{:#?}", ui.nodes());
        ui.keys("escape");
        ui.press("enter");
        assert!(ui.shows("Heading", "notes.txt"), "{:#?}", ui.nodes());
        let id = newest(ui, room).id;
        on(ui, |this, _, cx| {
            this.mutate(Op::DeleteMessage { id, deleted: true }, cx);
        });
        assert!(
            ui.shows("Group", "This file is not here any more"),
            "{:#?}",
            ui.nodes()
        );
    })
    .await;
}

/// The details of the open channel, in a window with room for them.
fn wide(ui: &mut Ui) {
    ui.cx
        .simulate_resize(gpui::size(gpui::px(1600.), gpui::px(1500.)));
    if !ui.shows("Complementary", "Details") {
        on(ui, Workspace::toggle_details);
    }
    assert!(ui.shows("Complementary", "Details"), "{:#?}", ui.nodes());
}

fn topic(ui: &mut Ui, name: &str) -> String {
    let id = channel_id(ui, name);
    on(ui, |this, _, _| {
        let model = this.engine().model();
        model.channel(id).unwrap().topic.clone()
    })
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_channels_details_change_it_in_place(pool: PgPool) {
    with_owner(pool, |ui| {
        new_channel(ui, "launch");
        wide(ui);
        assert!(ui.shows("Heading", "#launch"), "{:#?}", ui.nodes());
        assert!(ui.shows("Label", "Everyone but guests can read"));
        assert!(ui.shows("Label", "Messages pinned here stay easy"));
        assert!(ui.shows("Label", "Files sent in a message show here"));

        // Enter keeps the topic, and the keyboard is back where it was opened.
        ui.click("chat-topic");
        assert_eq!(ui.focused(), "Topic", "{:#?}", ui.nodes());
        ui.type_text("Ship the beta");
        ui.keys("enter");
        saved(ui);
        assert_eq!(topic(ui, "launch"), "Ship the beta");
        assert_eq!(ui.focused(), "Change the topic: Ship the beta");
        // Esc leaves it as it was and closes nothing else.
        ui.press("enter");
        ui.type_text(" and more");
        ui.keys("escape");
        assert!(ui.shows("Button", "Change the topic: Ship the beta"));
        assert!(ui.shows("Complementary", "Details"));
        assert_eq!(topic(ui, "launch"), "Ship the beta");
        // One that is too long stays in its field.
        ui.press("enter");
        ui.type_text(&"x".repeat(domain::CHANNEL_TOPIC_MAX));
        ui.keys("enter");
        assert!(
            ui.shows("Alert", "A topic can have at most"),
            "{:#?}",
            ui.nodes()
        );
        assert_eq!(ui.focused(), "Topic");
        ui.keys("escape");
        // Going elsewhere keeps what was written.
        ui.press("enter");
        ui.keys("ctrl-a");
        ui.type_text("Ship it");
        ui.click("chat-hear-Mentions and replies");
        saved(ui);
        assert_eq!(topic(ui, "launch"), "Ship it");

        let launch = channel_id(ui, "launch");
        let heard = |ui: &mut Ui| {
            on(ui, |this, _, _| {
                let model = this.engine().model();
                (model.channel_notify(launch), model.muted_until(launch))
            })
        };
        assert_eq!(heard(ui), (domain::Notify::Mentions, None));
        ui.click("chat-quiet-Mute for 1 hour");
        saved(ui);
        assert!(heard(ui).1.is_some());
        ui.click("chat-quiet-Unmute");
        saved(ui);
        assert_eq!(heard(ui), (domain::Notify::Mentions, None));
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_folded_part_of_a_channels_details_stays_folded(pool: PgPool) {
    with_owner(pool, |ui| {
        new_channel(ui, "launch");
        let launch = channel_id(ui, "launch");
        for text in ["One", "Two", "Three", "Four", "Five"] {
            let said = put(ui, post(launch, None, text));
            send(ui, Op::PinMessage { id: said, on: true });
        }
        wide(ui);
        assert!(ui.shows("Button", "Pins, 5"), "{:#?}", ui.nodes());
        let pins = |ui: &mut Ui| {
            let nodes = ui.nodes();
            let rows = nodes.iter();
            rows.filter(|n| n.0 == "Button" && n.1.starts_with("Pinned, ada"))
                .count()
        };
        assert_eq!(pins(ui), 4, "{:#?}", ui.nodes());
        ui.click("chat-more-Pins");
        assert_eq!(pins(ui), 5);
        ui.click("chat-part-Pins");
        assert_eq!(pins(ui), 0);
        // In another channel too, and here again.
        channel_with_name(ui, "plans");
        saved(ui);
        assert!(!ui.shows("Label", "Messages pinned here stay easy"));
        on(ui, |this, window, cx| this.open_channel(launch, window, cx));
        assert_eq!(pins(ui), 0);
        ui.click("chat-part-Pins");
        assert_eq!(pins(ui), 4, "it starts over at the first few");
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_channel_has_settings_of_its_own(pool: PgPool) {
    let world = World::start(pool).await;
    let bob = world.member("member").await;
    world.member("member").await;
    let owners = world.token(world.owner).await;
    let (server, workspace, owner) = (world.server, world.workspace, world.owner);
    tokio::task::spawn_blocking(move || {
        let ui = &mut Ui::open(server, workspace, owner, &owners);
        ready(ui);
        channel_with(ui, "launch", ChannelKind::Public, vec![bob]);
        channel_with(ui, "plans", ChannelKind::Public, Vec::new());
        let launch = channel_id(ui, "launch");
        ui.keys("g c");

        // From the list, with the right button: its channel opens under it.
        ui.right_click("channel-launch");
        assert!(ui.shows("MenuItem", "Copy link"), "{:#?}", ui.nodes());
        ui.click("chat-row-settings");
        assert!(
            ui.shows("Dialog", "Settings of #launch"),
            "{:#?}",
            ui.nodes()
        );
        assert!(ui.shows("Heading", "launch"));
        assert!(ui.shows("Label", "Who can see it: Everyone but guests"));
        assert!(
            ui.maybe_bounds("settings-page-voice").is_none(),
            "not a voice channel"
        );

        // A name that is taken is said where it is typed, whatever page is open after.
        assert_eq!(ui.focused(), "Name");
        ui.keys("ctrl-a");
        ui.type_text("plans");
        ui.click("channel-save");
        assert!(ui.shows("Alert", "There is already a channel called plans"));

        // Closing asks before that is lost, and Esc on the question keeps it.
        ui.click("channel-settings-close");
        assert!(
            ui.shows("Dialog", "Discard what you filled in?"),
            "{:#?}",
            ui.nodes()
        );
        ui.keys("escape");
        assert!(ui.shows("Dialog", "Settings of #launch"));

        // Its people, whose menu opens over the settings and leaves them open.
        ui.click("settings-page-people");
        assert!(ui.shows("List", "2 people"), "{:#?}", ui.nodes());
        assert!(!ui.shows("Alert", "There is already"));
        ui.click("settings-add-people");
        assert!(on(ui, |this, _, _| this.picker.is_some()));
        ui.keys("escape");
        assert!(
            ui.shows("Dialog", "Settings of #launch"),
            "{:#?}",
            ui.nodes()
        );
        assert_eq!(ui.focused(), "Add people");
        ui.click(&format!("settings-more-{bob}"));
        assert!(ui.shows("Menu", ""), "{:#?}", ui.nodes());
        ui.keys("escape");
        assert!(!ui.shows("Menu", ""));
        assert!(ui.shows("Dialog", "Settings of #launch"));

        ui.click("settings-page-notifications");
        ui.click("settings-hear-Mentions and replies");
        saved(ui);
        let heard = on(ui, |this, _, _| {
            this.engine().model().channel_notify(launch)
        });
        assert_eq!(heard, domain::Notify::Mentions);

        // What was typed is still there, and is saved.
        ui.click("settings-page-overview");
        ui.keys("tab tab tab tab");
        assert_eq!(ui.focused(), "Name");
        ui.keys("ctrl-a");
        ui.type_text("rollout");
        ui.click("channel-save");
        saved(ui);
        assert!(!ui.shows("Dialog", "Settings of"));
        assert!(ui.shows("Heading", "rollout"));

        // From the header; archiving asks, and closes the settings with it.
        ui.click("chat-title-settings");
        ui.click("settings-page-danger");
        ui.click("settings-archive");
        assert!(ui.shows("Dialog", "Archive #rollout?"), "{:#?}", ui.nodes());
        ui.click("confirm-yes");
        saved(ui);
        assert!(!ui.shows("Dialog", "Settings of"), "{:#?}", ui.nodes());
        assert!(ui.maybe_bounds("channel-rollout").is_none());
    })
    .await
    .unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_member_reads_the_details_and_writes_to_someone_from_them(pool: PgPool) {
    let world = World::start(pool).await;
    let bob = world.member("member").await;
    let (owners, bobs) = (world.token(world.owner).await, world.token(bob).await);
    let (server, workspace, owner) = (world.server, world.workspace, world.owner);
    tokio::task::spawn_blocking(move || {
        let ada = &mut Ui::open(server, workspace, owner, &owners);
        ready(ada);
        channel_with(ada, "launch", ChannelKind::Public, vec![bob]);
        channel_with(ada, "plans", ChannelKind::Public, Vec::new());
        let (launch, plans) = (channel_id(ada, "launch"), channel_id(ada, "plans"));
        send(
            ada,
            Op::UpdateChannel {
                id: launch,
                name: None,
                topic: Some("Ship the beta".into()),
                archived: None,
            },
        );
        let ui = &mut Ui::open(server, workspace, bob, &bobs);
        ready(ui);
        ui.keys("g c");
        on(ui, |this, window, cx| this.open_channel(launch, window, cx));
        wide(ui);
        // Not theirs to change: the topic is text, and only Leave is there.
        ui.until("the topic", |ui| ui.shows("Label", "Ship the beta"));
        assert!(!ui.shows("Button", "Change the topic"));
        for gone in ["chat-archive", "chat-side-join"] {
            assert!(ui.maybe_bounds(gone).is_none(), "{gone}");
        }
        // The settings say what is so, and have nothing to save.
        ui.click("chat-edit-channel");
        assert_eq!(ui.focused(), "Overview", "{:#?}", ui.nodes());
        assert!(ui.shows("Label", "Topic: Ship the beta"));
        assert!(ui.shows("Label", "Who can write: Everyone in it"));
        assert!(ui.maybe_bounds("channel-save").is_none());
        ui.click("settings-page-danger");
        assert!(ui.maybe_bounds("settings-archive").is_none());
        assert!(ui.maybe_bounds("settings-leave").is_some());
        ui.keys("escape");
        assert!(!ui.shows("Dialog", "Settings of"));
        // It asks before it leaves.
        ui.click("chat-leave");
        assert!(ui.shows("Dialog", "Leave #launch?"), "{:#?}", ui.nodes());
        ui.keys("escape");

        // A press on someone opens the conversation with them, and its details are theirs.
        ui.click(&format!("chat-person-{owner}"));
        ui.until("the conversation", |ui| ui.shows("Heading", "ada"));
        assert!(ui.maybe_bounds("chat-part-People").is_none());
        assert!(ui.maybe_bounds("chat-topic").is_none());
        assert!(ui.maybe_bounds("chat-leave").is_none());
        assert!(ui.shows("RadioGroup", "Notify me about"));

        // One they only read offers to join it, and then says what they hear.
        on(ui, |this, window, cx| this.open_channel(plans, window, cx));
        assert!(!ui.shows("RadioGroup", "Notify me about"));
        ui.click("chat-side-join");
        saved(ui);
        assert!(ui.maybe_bounds("chat-side-join").is_none());
        assert!(
            ui.shows("RadioGroup", "Notify me about"),
            "{:#?}",
            ui.nodes()
        );
    })
    .await
    .unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn all_files_of_a_chat_are_one_press_away(pool: PgPool) {
    with_owner(pool, |ui| {
        new_channel(ui, "launch");
        wide(ui);
        let room = channel_id(ui, "launch");
        // The first thing at hand is muting, whose choices open where it was pressed.
        ui.click("chat-side-mute");
        assert!(ui.shows("Menu", "Notif"), "{:#?}", ui.nodes());
        ui.keys("escape");
        ui.click("chat-copy-link");
        assert!(ui.shows("Alert", "Channel link copied"));

        let folder = std::env::temp_dir().join(format!("loomis-files-{}", uuid::Uuid::now_v7()));
        std::fs::create_dir(&folder).unwrap();
        for name in ["plan.txt", "costs.txt"] {
            let path = folder.join(name);
            std::fs::write(&path, b"Hello").unwrap();
            on(ui, |this, window, cx| {
                this.attach_paths((room, None), &[path], window, cx);
            });
            ui.until("the upload", |ui| {
                on(ui, |this, _, _| this.files_on_the_way().is_none())
            });
            say(ui, "Look");
            saved(ui);
        }
        std::fs::remove_dir_all(&folder).unwrap();
        assert!(ui.shows("Button", "Files, 2"), "{:#?}", ui.nodes());
        ui.click("chat-files-view");
        assert!(ui.shows("Dialog", "Files"), "{:#?}", ui.nodes());
        assert_eq!(ui.focused(), "Search files");
        let found = |ui: &mut Ui| {
            let rows = ui
                .nodes()
                .into_iter()
                .filter(|node| node.1.starts_with("Show "));
            rows.filter(|node| node.1.ends_with(" in chat")).count()
        };
        assert_eq!(found(ui), 2);
        ui.type_text("cost");
        assert_eq!(found(ui), 1);
        ui.click("chat-files-pictures");
        assert_eq!(found(ui), 0);
        assert!(ui.shows("Label", "No file here is like that"));
        ui.click("chat-files-documents");
        assert_eq!(found(ui), 1);
        // A press on it opens it over the list, and Esc comes back to the list.
        ui.keys("escape");
        assert!(!ui.shows("Dialog", "Files"));
        assert!(ui.shows("Complementary", "Details"));
    })
    .await;
}

/// The search field of the Inbox looks through every message on the server, and its filters narrow
/// it down.
#[sqlx::test(migrations = "../../migrations")]
async fn a_search_finds_messages_and_is_narrowed_by_its_filters(pool: PgPool) {
    with_owner(pool, |ui| {
        ready(ui);
        new_channel(ui, "launch");
        say(ui, "The harbour opens at nine");
        saved(ui);
        ui.keys("escape shift-n");
        ui.type_text("plans");
        ui.keys("enter");
        say(ui, "A harbour is a plan");
        saved(ui);

        ui.keys("escape /");
        assert_eq!(ui.focused(), "Search messages");
        // Only the server knows that this is the same word.
        ui.type_text("harbours");
        ui.until_later("both messages", |ui| {
            ui.shows("ListItem", "ada in plans") && ui.shows("ListItem", "ada in launch")
        });

        ui.click("chat-hunt-in");
        ui.type_text("launch");
        ui.keys("enter");
        assert_eq!(ui.focused(), "Search messages", "back in the text");
        ui.until_later("one message", |ui| {
            ui.shows("ListItem", "ada in launch") && !ui.shows("ListItem", "ada in plans")
        });
        assert!(
            ui.shows("Button", "Take out In launch"),
            "{:#?}",
            ui.nodes()
        );
        ui.click("chat-hunt-has-files");
        ui.until_later("nothing", |ui| ui.shows("Label", "Nothing found"));
        ui.click("chat-hunt-has-files");
        ui.until_later("the message again", |ui| {
            ui.shows("ListItem", "ada in launch")
        });

        // Typed, a filter becomes a chip and leaves the text.
        ui.click("inbox-search");
        ui.type_text(" from:");
        assert!(ui.shows("ListBox", "From"), "{:#?}", ui.nodes());
        ui.keys("enter");
        assert!(ui.shows("Button", "Take out From ada"), "{:#?}", ui.nodes());
        ui.until_later("the message still", |ui| {
            ui.shows("ListItem", "ada in launch")
        });

        ui.click("chat-brief");
        assert!(ui.shows("Heading", "launch"), "{:#?}", ui.nodes());
        ui.keys("escape");
        ui.keys("escape");
        assert!(!ui.shows("Button", "Take out"), "{:#?}", ui.nodes());
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn favourites_and_groups_sort_the_channel_list(pool: PgPool) {
    with_owner(pool, |ui| {
        new_channel(ui, "launch");
        saved(ui);
        ui.keys("escape");
        channel_with_name(ui, "plans");
        saved(ui);

        assert!(ui.shows("ListItem", "launch"), "{:#?}", ui.nodes());
        ui.right_click("channel-launch");
        ui.click("chat-row-favourite");
        assert!(
            ui.shows("Alert", "Added to favourites"),
            "{:#?}",
            ui.nodes()
        );
        assert!(ui.shows("Button", "Favourites"), "{:#?}", ui.nodes());
        let (first, second) = (ui.bounds("channel-launch"), ui.bounds("channel-plans"));
        assert!(first.top() < second.top(), "a favourite stands on top");

        // A new group is made on the way, with the channel in it.
        ui.right_click("channel-plans");
        ui.click("chat-row-group");
        assert!(ui.shows("ListBox", "Move to a group"), "{:#?}", ui.nodes());
        ui.type_text("Work");
        ui.keys("enter");
        assert!(
            ui.shows("Button", "Change the group Work"),
            "{:#?}",
            ui.nodes()
        );
        ui.right_click("channel-launch");
        ui.click("chat-row-group");
        ui.keys("enter");
        assert!(!ui.shows("Button", "Favourites"), "it stands in one place");
        assert!(ui.bounds("channel-plans").top() < ui.bounds("channel-launch").top());

        ui.right_click("channel-launch");
        ui.click("chat-row-up");
        assert!(ui.bounds("channel-launch").top() < ui.bounds("channel-plans").top());
        saved(ui);

        // Its own menu renames and removes it; the channels stay.
        let more = |ui: &mut Ui| {
            let root = ui.root;
            let id = root
                .read_with(&ui.app, |root, _| {
                    root.engine().model().channel_layout().groups[0].id
                })
                .unwrap();
            ui.click(&format!("chat-group-{id}"));
        };
        more(ui);
        ui.click("chat-group-rename");
        ui.keys("ctrl-a");
        ui.type_text("Clients");
        ui.keys("enter");
        assert!(
            ui.shows("Button", "Change the group Clients"),
            "{:#?}",
            ui.nodes()
        );
        more(ui);
        ui.click("chat-group-remove");
        assert!(!ui.shows("Button", "Change the group"), "{:#?}", ui.nodes());
        assert!(ui.maybe_bounds("channel-launch").is_some());
        ui.keys("ctrl-z");
        assert!(
            ui.shows("Button", "Change the group Clients"),
            "{:#?}",
            ui.nodes()
        );
        saved(ui);
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_message_waits_in_saved_until_it_is_sent(pool: PgPool) {
    with_owner(pool, |ui| {
        new_channel(ui, "launch");
        saved(ui);
        ui.type_text("@everyone doors");
        ui.click("chat-later-log");
        assert!(
            ui.shows("Alert", "@everyone and @here only work"),
            "{:#?}",
            ui.nodes()
        );
        ui.keys("ctrl-a backspace");
        ui.type_text("Doors open now");
        ui.click("chat-later-log");
        assert!(ui.shows("ListBox", "Send at"), "{:#?}", ui.nodes());
        ui.type_text("tomorrow 3pm");
        ui.keys("enter");
        assert!(
            ui.shows("Alert", "It is sent tomorrow at 3:00 pm"),
            "{:#?}",
            ui.nodes()
        );
        assert!(!ui.shows("Article", "Doors open now"), "not yet");
        saved(ui);

        ui.click("chat-waiting-log");
        assert!(
            ui.shows(
                "ListItem",
                "To be sent in launch, tomorrow at 3:00 pm: Doors"
            ),
            "{:#?}",
            ui.nodes()
        );
        let id = ui
            .root
            .read_with(&ui.app, |root, _| {
                root.engine().model().scheduled_messages()[0].id
            })
            .unwrap();
        ui.click(&format!("chat-later-time-{id}"));
        ui.keys("enter");
        assert!(
            ui.shows("Alert", "It is sent today at"),
            "{:#?}",
            ui.nodes()
        );
        ui.click(&format!("chat-later-now-{id}"));
        assert!(ui.maybe_bounds("chat-later-row").is_none());
        ui.until("the message", |ui| ui.shows("Article", "ada"));
        saved(ui);

        // Back to the composer, it is not sent by itself any more.
        ui.keys("escape");
        ui.click("chat-entry");
        ui.click("channel-launch");
        ui.type_text("Second thought");
        ui.click("chat-later-log");
        ui.keys("enter");
        ui.click("chat-waiting-log");
        let id = ui
            .root
            .read_with(&ui.app, |root, _| {
                root.engine().model().scheduled_messages()[0].id
            })
            .unwrap();
        ui.click(&format!("chat-later-edit-{id}"));
        assert_eq!(ui.focused(), "Message #launch");
        ui.keys("enter");
        assert!(ui.shows("Article", "ada"), "{:#?}", ui.nodes());
        assert_eq!(ui.maybe_bounds("chat-waiting-log"), None);
        saved(ui);
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_reminder_is_set_changed_and_removed(pool: PgPool) {
    with_owner(pool, |ui| {
        new_channel(ui, "launch");
        let room = channel_id(ui, "launch");
        let hall = put(ui, post(room, None, "Book the hall"));
        saved(ui);
        ui.keys("escape shift-f10");
        ui.click("chat-act-remind");
        ui.type_text("in 2 hours");
        ui.keys("enter");
        assert!(ui.shows("Alert", "You are reminded"), "{:#?}", ui.nodes());
        ui.click("inbox-entry");
        ui.click("inbox-tab-Saved");
        assert_eq!(ui.maybe_bounds("chat-brief"), None, "it is not saved");
        assert!(
            ui.maybe_bounds("chat-reminder").is_some(),
            "{:#?}",
            ui.nodes()
        );
        ui.right_click(&format!("message-log-{hall}"));
        ui.click("chat-act-unremind");
        assert_eq!(ui.maybe_bounds("chat-reminder"), None);
        saved(ui);
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_poll_is_asked_voted_in_and_ended(pool: PgPool) {
    with_owner(pool, |ui| {
        new_channel(ui, "launch");
        saved(ui);
        ui.click("chat-attach-log");
        ui.click("chat-attach-poll");
        assert_eq!(ui.focused(), "Question", "{:#?}", ui.nodes());
        ui.keys("enter");
        ui.type_text("Pizza");
        ui.click("poll-save");
        assert!(ui.shows("Alert", "Write a question."), "{:#?}", ui.nodes());
        ui.keys("escape");
        ui.confirm();
        assert!(!ui.shows("Dialog", "New poll"), "{:#?}", ui.nodes());

        ui.click("chat-attach-log");
        ui.click("chat-attach-poll");
        ui.type_text("Lunch?");
        ui.keys("enter");
        ui.type_text("Pizza");
        ui.keys("enter");
        ui.type_text("Soup");
        // A place for the next one comes by itself.
        ui.keys("enter");
        assert_eq!(ui.focused(), "Option");
        ui.click("poll-ends");
        ui.type_text("in 2 hours");
        ui.keys("enter");
        assert!(
            ui.shows("Dialog", "New poll"),
            "it waits under the picker: {:#?}",
            ui.nodes()
        );
        ui.click("poll-save");
        assert!(!ui.shows("Dialog", "New poll"), "{:#?}", ui.nodes());
        saved(ui);

        assert!(
            ui.shows("RadioButton", "Pizza, 0 votes"),
            "{:#?}",
            ui.nodes()
        );
        ui.click("chat-poll-option-0");
        assert!(
            ui.shows("RadioButton", "Pizza, 1 vote: You"),
            "{:#?}",
            ui.nodes()
        );
        ui.click("chat-poll-option-1");
        assert!(ui.shows("RadioButton", "Pizza, 0 votes"), "one choice each");
        assert!(ui.shows("RadioButton", "Soup, 1 vote: You"));
        saved(ui);
        ui.click("chat-poll-end");
        ui.confirm();
        saved(ui);
        ui.click("chat-poll-option-0");
        assert!(
            ui.shows("RadioButton", "Pizza, 0 votes"),
            "nobody votes now"
        );
        assert_eq!(ui.maybe_bounds("chat-poll-end"), None);
        // It has no text of its own to change, and says so.
        on(ui, |this, window, cx| {
            this.focus_last_message(super::Side::Log, window, cx);
        });
        ui.keys("e");
        assert!(ui.shows("Alert", "This message can"), "{:#?}", ui.nodes());
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_voice_message_is_recorded_heard_sent_and_played(pool: PgPool) {
    with_owner(pool, |ui| {
        new_channel(ui, "launch");
        saved(ui);
        ui.click("chat-voice-begin-log");
        ui.wait(100);
        assert!(ui.shows("Status", "0:02"), "{:#?}", ui.nodes());
        assert_eq!(ui.maybe_bounds("chat-composer-log"), None);
        // Esc turns the microphone off and keeps what was said, so that it can be heard first.
        ui.keys("escape");
        assert!(
            ui.shows("Button", "Play voice message"),
            "{:#?}",
            ui.nodes()
        );
        ui.click("chat-voice-play");
        assert!(ui.shows("Button", "Pause"), "{:#?}", ui.nodes());
        ui.click("chat-voice-discard");
        assert_eq!(ui.maybe_bounds("chat-voice-strip"), None);
        assert_eq!(ui.focused(), "Message #launch");
        assert_eq!(ui.maybe_bounds("chat-voice"), None, "nothing was sent");

        ui.click("chat-voice-begin-log");
        ui.wait(100);
        // Whoever goes elsewhere is not recorded any more.
        ui.keys("g t");
        ui.wait(200);
        ui.keys("g c");
        assert!(
            ui.shows("Button", "Play voice message"),
            "{:#?}",
            ui.nodes()
        );
        ui.click("chat-voice-send");
        ui.until("the message", |ui| {
            ui.shows("Group", "Voice message, 0:02")
                && ui.maybe_bounds("chat-voice-strip").is_none()
        });
        saved(ui);

        ui.click("chat-voice-wave");
        assert!(ui.shows("Slider", "Position"));
        ui.click("chat-voice-play");
        ui.until("the sound", |ui| ui.shows("Button", "Pause"));
        ui.click("chat-voice-speed");
        assert!(ui.shows("Button", "Speed, 1.5"), "{:#?}", ui.nodes());
        assert!(ui.shows("Button", "Pause"), "it plays on");
        ui.click("chat-voice-play");
        assert!(ui.shows("Button", "Play voice message"));
        assert!(
            ui.shows("Article", "ada"),
            "the message says whose it is: {:#?}",
            ui.nodes()
        );

        // Another one replies to it.
        on(ui, |this, window, cx| {
            this.focus_last_message(super::Side::Log, window, cx);
        });
        ui.keys("r");
        ui.click("chat-voice-begin-log");
        ui.wait(100);
        ui.click("chat-voice-send");
        let room = channel_id(ui, "launch");
        ui.until("the reply", |ui| {
            on(ui, |this, _, _| {
                let model = this.engine().model();
                let all = model.messages(room).into_iter();
                all.filter(|m| m.files.len() == 1 && m.reply_to.is_some())
                    .count()
                    == 1
            })
        });
        saved(ui);
        assert_eq!(ui.maybe_bounds("chat-replying-log"), None, "it is used up");
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_workspace_s_own_emoji_is_added_written_and_reacted_with(pool: PgPool) {
    with_owner(pool, |ui| {
        ui.keys("ctrl-shift-m");
        ui.until("the owner", |ui| ui.shows("ListItem", "Owner"));
        ui.click("settings-emoji");
        assert!(
            ui.shows("Label", "No emoji of your own yet"),
            "{:#?}",
            ui.nodes()
        );
        on(ui, |this, window, cx| {
            let cat = image::RgbaImage::from_pixel(80, 60, image::Rgba([250, 120, 40, 255]));
            this.name_emoji(crate::views::crop::Opened::of(cat), window, cx);
        });
        ui.frame();
        assert_eq!(ui.focused(), "Name");
        ui.type_text("c");
        ui.keys("enter");
        assert!(
            ui.shows("Alert", "Use 2 to 32 letters"),
            "{:#?}",
            ui.nodes()
        );
        ui.type_text("at Party");
        ui.keys("enter");
        ui.until("the emoji", |ui| {
            ui.shows("ListItem", ":cat_party:, Added by ada")
        });
        assert!(!ui.shows("Dialog", "New emoji"));

        new_channel(ui, "launch");
        saved(ui);
        ui.type_text("Hello :cat_p");
        assert!(ui.maybe_bounds("mention-0").is_some(), "{:#?}", ui.nodes());
        ui.keys("enter");
        ui.keys("enter");
        saved(ui);
        assert!(
            ui.nodes()
                .iter()
                .any(|(_, text)| text.contains("Hello :cat_party:")),
            "a screen reader hears its name: {:#?}",
            ui.nodes()
        );
        ui.keys("escape shift-r");
        ui.type_text("cat party");
        ui.keys("enter");
        assert!(
            ui.shows("Button", ":cat_party: 1, You"),
            "{:#?}",
            ui.nodes()
        );
        saved(ui);

        ui.keys("ctrl-shift-m");
        ui.click("settings-emoji");
        ui.click("remove-emoji-cat_party");
        ui.confirm();
        ui.until("it is gone", |ui| {
            ui.shows("Label", "No emoji of your own yet")
        });
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_slash_in_an_empty_message_opens_the_dialogs(pool: PgPool) {
    with_owner(pool, |ui| {
        crate::views::tests::list_with(ui, &["Fix login"]);
        ui.until("saved", |ui| ui.pending() == 0);
        ready(ui);
        new_channel(ui, "launch");
        ui.type_text("/");
        assert!(ui.shows("Menu", "Make something here"), "{:#?}", ui.nodes());
        assert!(ui.shows("MenuItem", "/poll, Ask everyone to choose"));
        assert!(
            !ui.shows("MenuItem", "/remind"),
            "nothing to be reminded of"
        );
        assert!(!ui.shows("MenuItem", "/call"), "no calls here");
        ui.type_text("poll");
        ui.keys("enter");
        assert!(ui.shows("Dialog", "New poll"), "{:#?}", ui.nodes());
        ui.keys("escape");
        assert!(!ui.shows("Dialog", "New poll"));
        saved(ui);
        let sent = ui.nodes().iter().any(|(_, text)| text.contains("/poll"));
        assert!(!sent, "the command is no message");

        say(ui, "See /poll for more");
        saved(ui);
        ui.type_text("/rem");
        ui.keys("enter");
        assert!(ui.shows("ListBox", "Remind me at"), "{:#?}", ui.nodes());
        ui.keys("escape");
        ui.type_text("/task");
        ui.keys("enter");
        assert!(ui.shows("Dialog", "New task"), "{:#?}", ui.nodes());
    })
    .await;
}

/// Chat is a page of its own beside the Inbox, and what a clicked notification tells of opens.
#[sqlx::test(migrations = "../../migrations")]
async fn chat_and_inbox_are_two_pages(pool: PgPool) {
    with_owner(pool, |ui| {
        ready(ui);
        new_channel(ui, "launch");
        let room = channel_id(ui, "launch");
        let said = put(ui, post(room, None, "We ship today"));
        saved(ui);
        ui.keys("escape");
        ui.click("inbox-entry");
        assert!(ui.shows("Region", "Notifications"), "{:#?}", ui.nodes());
        assert!(ui.shows("Tab", "Activity") && ui.shows("Tab", "Saved"));
        assert!(!ui.shows("ListItem", "launch"), "channels are in Chat");
        ui.click("inbox-tab-Saved");
        assert!(ui.shows("Region", "Notifications"));

        ui.click("chat-entry");
        assert!(ui.shows("Region", "Chat"), "{:#?}", ui.nodes());
        assert!(ui.shows("ListItem", "launch"));
        assert!(!ui.shows("Tab", "Activity"));
        ui.keys("alt-left");
        assert!(
            ui.shows("Region", "Notifications"),
            "Back goes to the Inbox"
        );
        ui.keys("alt-right");
        assert!(ui.shows("Region", "Chat"));

        ui.click("home-entry");
        on(ui, |this, window, cx| {
            this.open_told(Told::Message(said), window, cx);
        });
        ui.until("the message", |ui| ui.shows("Article", "We ship today"));
        assert!(ui.shows("Region", "Chat"));

        // A click on one never throws away what is being filled in without asking.
        ui.click("chat-attach-log");
        ui.click("chat-attach-poll");
        ui.type_text("Lunch?");
        on(ui, |this, window, cx| {
            this.open_told(Told::Message(said), window, cx);
        });
        assert!(
            ui.shows("Dialog", "Discard what you filled in?"),
            "{:#?}",
            ui.nodes()
        );
        assert!(ui.shows("Dialog", "New poll"));
        ui.confirm();
        assert!(!ui.shows("Dialog", "New poll"), "{:#?}", ui.nodes());
        assert!(ui.shows("Article", "We ship today"));
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_person_found_in_the_search_is_written_to(pool: PgPool) {
    let world = World::start(pool).await;
    let bob = world.member("member").await;
    let token = world.token(world.owner).await;
    let (server, workspace, owner) = (world.server, world.workspace, world.owner);
    tokio::task::spawn_blocking(move || {
        let ui = &mut Ui::open(server, workspace, owner, &token);
        ready(ui);
        ui.until("Bob", |ui| {
            let knows = |root: &Workspace, _: &gpui::App| {
                (root.engine().model().members()).any(|member| member.user == bob)
            };
            ui.root.read_with(&ui.app, knows).unwrap()
        });
        ui.click("search");
        let name = format!("member {bob}");
        ui.type_text(&name);
        let row = format!("{name}, Message");
        assert!(ui.shows("ListBoxOption", &row), "{:#?}", ui.nodes());
        ui.keys("enter");
        let open = |root: &Workspace, _: &gpui::App| root.open_conversation();
        let room = ui.root.read_with(&ui.app, open).unwrap();
        assert_eq!(room, Some(direct_channel(owner, bob)));
    })
    .await
    .unwrap();
}
