use std::{cell::RefCell, rc::Rc, time::Duration};

use client::{AuthError, SoundDevice};
use domain::{ChannelId, ChannelKind, UserId};
use protocol::Op;
use sqlx::PgPool;
use tokio::sync::{oneshot, watch};
use uuid::Uuid;
use voice::{Call, Check, Device, Devices, End, Heard, Microphone, Setup, Stage, State};

use super::{Next, Tries, Why, slept};
use crate::{
    keys::talk::TalkKey,
    sound::Sound,
    tests::{Ui, World},
};

mod order;
mod ring;
mod show;
mod small;

type Told = Rc<RefCell<Vec<(watch::Sender<State>, watch::Receiver<Setup>)>>>;

/// Sound that this test plays: every call that was joined, in order.
fn play(ui: &mut Ui) -> Told {
    let told = Told::default();
    let kept = Rc::clone(&told);
    ui.root
        .update(&mut ui.cx, |this, _, _| {
            // As anyone left it who has been in a call before.
            this.prefs
                .change_calls(|calls| calls.microphone_off = false)
                .unwrap();
            this.calls.sound.join = Box::new(move |_, setup| {
                let (call, state, wanted) = Call::played(setup);
                kept.borrow_mut().push((state, wanted));
                call
            });
        })
        .unwrap();
    told
}

fn tell(ui: &mut Ui, told: &Told, state: State) {
    told.borrow().last().unwrap().0.send_replace(state);
    ui.cx.run_until_parked();
}

fn talking(speaking: Vec<UserId>) -> State {
    State {
        stage: Stage::In,
        speaking: speaking.into_iter().map(|who| (who, 2)).collect(),
        ..State::default()
    }
}

fn over(end: End) -> State {
    State {
        stage: Stage::Over(end),
        ..State::default()
    }
}

fn setup(told: &Told) -> Setup {
    told.borrow().last().unwrap().1.borrow().clone()
}

/// Whether the last call was left.
fn left(told: &Told) -> bool {
    told.borrow().last().unwrap().1.has_changed().is_err()
}

fn calls(told: &Told) -> usize {
    told.borrow().len()
}

/// Lets the waits between two tries pass until `count` calls were joined.
fn joined(ui: &mut Ui, told: &Told, count: usize) {
    ui.until("the call", |ui| {
        ui.cx.executor().advance_clock(Duration::from_millis(500));
        ui.cx.run_until_parked();
        calls(told) == count
    });
}

fn me(ui: &mut Ui) -> UserId {
    let root = ui.root;
    root.read_with(&ui.app, |root, _| root.engine().model().me())
        .unwrap()
}

/// Whom others see in the call of `channel`.
fn seen(ui: &mut Ui, channel: ChannelId) -> Vec<UserId> {
    let root = ui.root;
    root.read_with(&ui.app, |root, _| root.engine().model().in_voice(channel))
        .unwrap()
}

/// A window of the owner's on a server that offers calls, with the voice channel "standup" open.
async fn with_voice(pool: PgPool, test: impl FnOnce(&mut Ui, ChannelId) + Send + 'static) {
    let world = World::start_with_voice(pool).await;
    let token = world.token(world.owner).await;
    let (server, workspace, owner) = (world.server, world.workspace, world.owner);
    tokio::task::spawn_blocking(move || {
        let ui = &mut Ui::open(server, workspace, owner, &token);
        ready(ui);
        let channel = ChannelId::from_uuid(Uuid::now_v7());
        let op = Op::CreateChannel {
            id: channel,
            kind: ChannelKind::Public,
            name: "standup".to_owned(),
            topic: String::new(),
            members: Vec::new(),
            voice: true,
        };
        ui.root
            .update(&mut ui.cx, |this, window, cx| {
                this.mutate(op, cx);
                this.open_channel(channel, window, cx);
            })
            .unwrap();
        ui.until("the channel is saved", |ui| ui.pending() == 0);
        test(ui, channel);
    })
    .await
    .unwrap();
}

fn ready(ui: &mut Ui) {
    ui.until("online", Ui::online);
    ui.until("the members", |ui| {
        let root = ui.root;
        root.read_with(&ui.app, |root, _| {
            let model = root.engine().model();
            model.members().next().is_some() && model.voice_offered()
        })
        .unwrap()
    });
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_call_from_the_keyboard_alone(pool: PgPool) {
    with_voice(pool, |ui, channel| {
        let told = play(ui);
        assert!(ui.shows("Status", "Nobody is in the call"));
        assert!(
            !ui.shows("Group", "Call in standup"),
            "no bar without a call"
        );

        ui.keys("ctrl-shift-j");
        assert!(ui.shows("Group", "Call in standup"), "{:#?}", ui.nodes());
        assert!(ui.shows("Status", "Joining"));
        joined(ui, &told, 1);
        let wanted = setup(&told);
        assert!(wanted.speak && !wanted.muted && !wanted.deaf);
        assert!(seen(ui, channel).is_empty(), "nobody is in before they are");

        let me = me(ui);
        tell(ui, &told, talking(vec![me]));
        assert!(ui.shows("Status", "In the call"));
        ui.until("the others see it", |ui| seen(ui, channel) == [me]);
        ui.until("who is in", |ui| {
            ui.shows("ListItem", "in the call, speaking")
        });
        tell(ui, &told, talking(Vec::new()));
        assert!(!ui.shows("ListItem", "speaking"));

        ui.keys("ctrl-shift-u");
        assert!(setup(&told).muted);
        assert!(ui.shows("Button", "Unmute"));
        ui.keys("ctrl-shift-u");
        assert!(!setup(&told).muted);
        ui.keys("ctrl-shift-d");
        assert!(
            setup(&told).silent(),
            "no sound also means a silent microphone"
        );
        ui.keys("ctrl-shift-d");
        assert!(!setup(&told).silent());

        // On another page the bar stays, and leads back.
        ui.keys("escape g m");
        assert!(ui.shows("Group", "Call in standup"));
        ui.click("call-channel");
        assert!(ui.shows("Heading", "standup"));

        ui.keys("ctrl-shift-j");
        assert!(left(&told));
        assert!(!ui.shows("Group", "Call in standup"));
        ui.until("the others see it", |ui| seen(ui, channel).is_empty());
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn sound_on_again_gives_back_the_microphone_as_it_was(pool: PgPool) {
    with_voice(pool, |ui, _| {
        let told = play(ui);
        ui.keys("ctrl-shift-j");
        joined(ui, &told, 1);
        ui.keys("ctrl-shift-u ctrl-shift-d ctrl-shift-d");
        assert!(setup(&told).muted, "muted before, muted after");
        ui.keys("ctrl-shift-d ctrl-shift-u");
        let now = setup(&told);
        assert!(
            !now.muted && !now.deaf,
            "to speak is to be in the call again"
        );
        // The next call starts as the last one was left.
        ui.keys("ctrl-shift-u ctrl-shift-j ctrl-shift-j");
        joined(ui, &told, 2);
        assert!(setup(&told).muted);
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_lost_call_comes_back_as_it_was(pool: PgPool) {
    with_voice(pool, |ui, channel| {
        let told = play(ui);
        ui.keys("ctrl-shift-j");
        joined(ui, &told, 1);
        tell(ui, &told, talking(Vec::new()));
        ui.keys("ctrl-shift-u");
        for count in [2, 3] {
            tell(ui, &told, over(End::Lost));
            assert!(ui.shows("Status", "Reconnecting"));
            joined(ui, &told, count);
            assert!(setup(&told).muted, "muted stays muted");
            tell(ui, &told, talking(Vec::new()));
            assert!(ui.shows("Status", "In the call"));
        }
        // The call broke down without a word.
        let lost = told.borrow_mut().pop().unwrap();
        drop(lost);
        ui.cx.run_until_parked();
        joined(ui, &told, 3);
        tell(ui, &told, talking(Vec::new()));
        let me = me(ui);
        ui.until("the others see it", |ui| seen(ui, channel) == [me]);
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn each_end_says_what_to_do(pool: PgPool) {
    with_voice(pool, |ui, channel| {
        let told = play(ui);
        let mut count = 0;
        for (end, says) in [
            (End::Blocked, "Your network blocks calls"),
            (End::Unreachable, "could not reach the call"),
            (End::NoSound, "no sound device"),
            (End::Lost, "connection was lost"),
            (End::Elsewhere, "from another device"),
            (End::TakenOut, "A moderator took you out"),
        ] {
            count += 1;
            ui.keys("ctrl-shift-j");
            joined(ui, &told, count);
            tell(ui, &told, over(end));
            assert!(ui.shows("Alert", says), "{end:?}: {:#?}", ui.nodes());
            assert!(!ui.shows("Group", "Call in standup"));
            assert!(ui.shows("Button", "Join again"));
        }
        assert_eq!(seen(ui, channel), [] as [UserId; 0]);
        ui.click("call-again");
        joined(ui, &told, count + 1);
        assert!(!ui.shows("Alert", "from another device"));
        tell(ui, &told, over(End::Elsewhere));
        ui.click("call-dismiss");
        assert!(!ui.shows("Alert", "from another device"));
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_missing_or_refused_microphone_says_so(pool: PgPool) {
    with_voice(pool, |ui, _| {
        let told = play(ui);
        ui.keys("ctrl-shift-j");
        joined(ui, &told, 1);
        for (microphone, says) in [
            (Microphone::Missing, "No microphone found"),
            (Microphone::Refused, "may not use the microphone"),
        ] {
            let state = State {
                microphone,
                ..talking(Vec::new())
            };
            tell(ui, &told, state);
            assert!(ui.shows("Alert", says), "{:#?}", ui.nodes());
        }
        tell(ui, &told, talking(Vec::new()));
        assert!(!ui.shows("Alert", "microphone"));
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn another_call_ends_the_first(pool: PgPool) {
    with_voice(pool, |ui, first| {
        let told = play(ui);
        ui.keys("ctrl-shift-j");
        joined(ui, &told, 1);
        tell(ui, &told, talking(Vec::new()));
        let second = ChannelId::from_uuid(Uuid::now_v7());
        let op = Op::CreateChannel {
            id: second,
            kind: ChannelKind::Private,
            name: "design".to_owned(),
            topic: String::new(),
            members: Vec::new(),
            voice: true,
        };
        ui.root
            .update(&mut ui.cx, |this, window, cx| {
                this.mutate(op, cx);
                this.open_channel(second, window, cx);
            })
            .unwrap();
        ui.until("the channel is saved", |ui| ui.pending() == 0);
        ui.click("chat-call-join");
        // The second may be there already, so not the last one.
        assert!(
            told.borrow()[0].1.has_changed().is_err(),
            "the first was left"
        );
        assert!(ui.shows("Group", "Call in design"));
        joined(ui, &told, 2);
        tell(ui, &told, talking(Vec::new()));
        let me = me(ui);
        ui.until("the others see it", |ui| seen(ui, second) == [me]);
        assert_eq!(seen(ui, first), [] as [UserId; 0]);
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_folded_sidebar_has_the_call_too(pool: PgPool) {
    with_voice(pool, |ui, _| {
        let told = play(ui);
        ui.keys("ctrl-shift-j");
        joined(ui, &told, 1);
        tell(ui, &told, talking(Vec::new()));
        ui.root
            .update(&mut ui.cx, |this, _, cx| {
                this.prefs.set_hidden(true).unwrap();
                cx.notify();
            })
            .unwrap();
        ui.cx.run_until_parked();
        ui.click("rail-call-mute");
        assert!(setup(&told).muted);
        ui.click("rail-call-sound");
        assert!(setup(&told).deaf);
        ui.click("rail-call-leave");
        assert!(left(&told));
    })
    .await;
}

fn device(id: &str) -> Device {
    Device {
        id: id.to_owned(),
        name: format!("{id} by Acme"),
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_devices_and_the_microphone_test_in_settings(pool: PgPool) {
    with_voice(pool, |ui, _| {
        let told = play(ui);
        let level: Rc<RefCell<Option<watch::Sender<Heard>>>> = Rc::default();
        let kept = Rc::clone(&level);
        ui.root
            .update(&mut ui.cx, |this, _, _| {
                this.calls.sound.check = Box::new(move |_| {
                    let (check, heard) = Check::played();
                    *kept.borrow_mut() = Some(heard);
                    check
                });
                this.calls.sound.devices = Box::new(|| {
                    let (done, answer) = oneshot::channel();
                    let found = Devices {
                        microphones: vec![device("headset"), device("webcam")],
                        speakers: vec![device("monitor")],
                    };
                    done.send(Some(found)).unwrap();
                    answer
                });
            })
            .unwrap();
        ui.keys("escape ctrl-shift-m");
        ui.click("settings-voice");
        assert!(
            ui.shows("Button", "Microphone, Computer’s default"),
            "{:#?}",
            ui.nodes()
        );
        ui.click("microphone");
        ui.keys("down");
        ui.press("enter");
        assert!(
            ui.shows("Button", "Microphone, headset by Acme"),
            "{:#?}",
            ui.nodes()
        );

        ui.click("microphone-test");
        let heard = level.borrow_mut().take().unwrap();
        heard.send_replace(Heard::Level(0.25));
        ui.cx.run_until_parked();
        assert!(
            ui.shows("ProgressIndicator", "Loudness, 50%"),
            "{:#?}",
            ui.nodes()
        );
        heard.send_replace(Heard::Missing);
        ui.cx.run_until_parked();
        assert!(ui.shows("Alert", "No microphone found"));
        ui.click("microphone-test");
        assert!(heard.is_closed(), "the test ended");

        ui.click("microphone-test");
        let heard = level.borrow_mut().take().unwrap();
        ui.keys("escape");
        assert!(heard.is_closed(), "it ends with the page");

        ui.keys("g i ctrl-shift-j");
        joined(ui, &told, 1);
        assert_eq!(setup(&told).microphone.as_deref(), Some("headset"));
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_device_picked_in_a_call_is_used_at_once(pool: PgPool) {
    with_voice(pool, |ui, _| {
        let told = play(ui);
        ui.keys("ctrl-shift-j");
        joined(ui, &told, 1);
        tell(ui, &told, talking(Vec::new()));
        let pick = |ui: &mut Ui, id: Option<&str>| {
            let device = id.map(|id| SoundDevice {
                id: id.to_owned(),
                name: id.to_owned(),
            });
            ui.root
                .update(&mut ui.cx, |this, _, cx| {
                    this.set_device(super::Line::Speaker, device, cx);
                })
                .unwrap();
            ui.cx.run_until_parked();
        };
        pick(ui, Some("monitor"));
        assert_eq!(setup(&told).speaker.as_deref(), Some("monitor"));
        assert_eq!(calls(&told), 1);
        // A call cannot give a device back to the computer: it starts anew.
        pick(ui, None);
        joined(ui, &told, 2);
        assert_eq!(setup(&told).speaker, None);
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn without_voice_on_the_server_nothing_of_it_shows(pool: PgPool) {
    crate::views::tests::with_owner(pool, |ui| {
        ui.until("online", Ui::online);
        ui.until("the members", |ui| {
            let root = ui.root;
            root.read_with(&ui.app, |root, _| {
                root.engine().model().members().next().is_some()
            })
            .unwrap()
        });
        ui.keys("g c");
        assert!(ui.shows("Button", "Channels"));
        assert!(!ui.shows("Button", "Voice"));
        ui.keys("shift-n");
        assert_eq!(ui.focused(), "Name");
        assert!(!ui.shows("Tab", "Voice"));
        ui.keys("escape ctrl-shift-j");
        assert!(ui.shows("Alert", "not offered"), "{:#?}", ui.nodes());
        ui.keys("ctrl-shift-m");
        ui.click("settings-voice");
        assert!(ui.shows("Heading", "Sounds"), "{:#?}", ui.nodes());
        assert!(!ui.shows("Heading", "Voice"));
        assert!(!ui.shows("Button", "Voice"));
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_voice_channel_is_made_and_listed_apart(pool: PgPool) {
    with_voice(pool, |ui, _| {
        assert!(ui.shows("ListItem", "standup, voice channel"));
        ui.click("chat-new-voice");
        assert!(ui.shows("Tab", "Voice"));
        ui.type_text("design");
        ui.keys("enter");
        ui.until("the channel is saved", |ui| ui.pending() == 0);
        assert!(
            ui.shows("ListItem", "design, voice channel"),
            "{:#?}",
            ui.nodes()
        );
        assert!(ui.shows("Group", "Call"));
        ui.click("chat-new-channel");
        ui.type_text("notes");
        ui.keys("enter");
        ui.until("the channel is saved", |ui| ui.pending() == 0);
        assert!(ui.shows("ListItem", "notes"));
        assert!(!ui.shows("ListItem", "notes, voice channel"));
        ui.click("chat-new-channel");
        ui.click("channel-type-voice");
        ui.click("channel-type-text");
        ui.click("channel-type-voice");
        ui.click("channel-save");
        assert!(ui.shows("Tab", "Voice"), "a name is still missing");
    })
    .await;
}

#[test]
fn a_call_that_never_began_is_not_tried_again() {
    let mut tries = Tries::default();
    assert_eq!(tries.after(Why::Lost, None), Next::End(Why::Lost));
    assert_eq!(tries.after(Why::Full, None), Next::End(Why::Full));
}

#[test]
fn a_lost_call_is_tried_a_few_times_with_growing_waits() {
    let mut tries = Tries::default();
    let short = Some(Duration::from_secs(5));
    let mut waits = Vec::new();
    let mut held = short;
    while let Next::Again(wait) = tries.after(Why::Lost, held.take()) {
        waits.push(wait.as_secs());
    }
    assert_eq!(waits, [0, 1, 2, 4, 8]);
    assert_eq!(tries.after(Why::Offline, None), Next::End(Why::Offline));
}

#[test]
fn a_minute_in_the_call_counts_as_back() {
    let mut tries = Tries::default();
    for _ in 0..20 {
        let next = tries.after(Why::Lost, Some(Duration::from_secs(60)));
        assert_eq!(next, Next::Again(Duration::ZERO));
    }
}

#[test]
fn what_no_try_can_change_ends_the_call() {
    for why in [Why::Elsewhere, Why::NoAccess, Why::Full, Why::NoSound] {
        let mut tries = Tries::default();
        let held = Some(Duration::from_secs(90));
        assert_eq!(tries.after(why, held), Next::End(why));
    }
}

#[test]
fn a_computer_that_slept_leaves_the_call() {
    assert!(!slept(1_000, 6_000));
    assert!(!slept(1_000, 120_000), "a busy computer did not sleep");
    assert!(slept(1_000, 122_000));
    assert!(!slept(9_000, 1_000), "a clock set back is no sleep");
}

#[test]
fn the_server_s_answers_have_their_words() {
    for (code, why) in [
        (404, Why::NoAccess),
        (403, Why::NoAccess),
        (409, Why::Full),
        (503, Why::Off),
        (500, Why::Off),
        (429, Why::Off),
    ] {
        assert_eq!(Why::from(&AuthError::Server(code)), why, "{code}");
    }
    assert_eq!(Why::from(&AuthError::Timeout), Why::Offline);
}

fn engine(world: &World, user: UserId, token: String) -> client::Engine {
    let config = client::Config {
        server: format!("http://{}", world.server),
        workspace: world.workspace,
        user,
        token,
    };
    let cache = std::env::temp_dir().join(format!("loomis-call-{}.sqlite", Uuid::now_v7()));
    client::Engine::start(config, client::Cache::open(&cache).unwrap()).unwrap()
}

/// Gives members the right to write in public channels, or takes it.
fn let_members_post(owner: &client::Engine, level: domain::Level) {
    let op = {
        let model = owner.model();
        let mut roles = model.roles().into_iter();
        let role = roles.find(|role| role.kind == domain::RoleKind::Member);
        let role = role.unwrap();
        Op::SaveRole {
            known: None,
            id: role.id,
            copy_of: None,
            name: role.name.clone(),
            description: role.description.clone(),
            rights: role.rights.with(domain::Permission::PostPublicly, level),
        }
    };
    owner.mutate(op).unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_right_to_speak_comes_and_goes_with_a_new_pass(pool: PgPool) {
    let world = World::start_with_voice(pool).await;
    let member = world.member("member").await;
    let (theirs, owners) = (world.token(member).await, world.token(world.owner).await);
    tokio::task::spawn_blocking(move || {
        let ui = &mut Ui::open(world.server, world.workspace, member, &theirs);
        ready(ui);
        let owner = engine(&world, world.owner, owners);
        ui.until("the owner's roles", |_| owner.model().roles().len() > 3);
        let channel = ChannelId::from_uuid(Uuid::now_v7());
        let op = Op::CreateChannel {
            id: channel,
            kind: ChannelKind::Public,
            name: "standup".to_owned(),
            topic: String::new(),
            members: Vec::new(),
            voice: true,
        };
        owner.mutate(op).unwrap();
        ui.until("the channel", |ui| {
            let root = ui.root;
            root.read_with(&ui.app, |root, _| {
                root.engine().model().room(channel).is_some()
            })
            .unwrap()
        });
        let told = play(ui);
        ui.root
            .update(&mut ui.cx, |this, window, cx| {
                this.open_channel(channel, window, cx);
            })
            .unwrap();
        ui.keys("ctrl-shift-j");
        joined(ui, &told, 1);
        tell(ui, &told, talking(Vec::new()));
        assert!(setup(&told).speak);

        let_members_post(&owner, domain::Level::No);
        joined(ui, &told, 2);
        assert!(
            told.borrow()[0].1.has_changed().is_err(),
            "the microphone closed"
        );
        assert!(!setup(&told).speak && setup(&told).silent());
        tell(ui, &told, talking(Vec::new()));
        assert!(ui.shows("Button", "You can only listen"));

        let_members_post(&owner, domain::Level::All);
        joined(ui, &told, 3);
        assert!(setup(&told).speak);
        assert!(ui.shows("Button", "Mute"));
    })
    .await
    .unwrap();
}

/// A way to the server that can be cut.
async fn wire(server: std::net::SocketAddr) -> (std::net::SocketAddr, tokio::task::JoinHandle<()>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let here = listener.local_addr().unwrap();
    let carry = async move {
        let mut open = tokio::task::JoinSet::new();
        loop {
            let (mut near, _) = listener.accept().await.unwrap();
            open.spawn(async move {
                let mut far = tokio::net::TcpStream::connect(server).await.unwrap();
                tokio::io::copy_bidirectional(&mut near, &mut far)
                    .await
                    .ok();
            });
        }
    };
    (here, tokio::spawn(carry))
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_microphone_test_does_not_outlive_its_page(pool: PgPool) {
    let world = World::start_with_voice(pool).await;
    let token = world.token(world.owner).await;
    let (server, wire) = wire(world.server).await;
    tokio::task::spawn_blocking(move || {
        let ui = &mut Ui::open(server, world.workspace, world.owner, &token);
        ready(ui);
        let level: Rc<RefCell<Option<watch::Sender<Heard>>>> = Rc::default();
        let kept = Rc::clone(&level);
        ui.root
            .update(&mut ui.cx, |this, _, _| {
                this.calls.sound.check = Box::new(move |_| {
                    let (check, heard) = Check::played();
                    *kept.borrow_mut() = Some(heard);
                    check
                });
            })
            .unwrap();
        let start = |ui: &mut Ui| {
            ui.click("settings-voice");
            ui.click("microphone-test");
            let heard = level.borrow_mut().take().unwrap();
            assert!(!heard.is_closed());
            heard
        };
        ui.keys("ctrl-shift-m");
        let heard = start(ui);
        ui.keys("ctrl-shift-m");
        assert!(heard.is_closed(), "Settings opened again, on another page");

        let heard = start(ui);
        wire.abort();
        ui.until("the end of the test", |_| heard.is_closed());

        ui.keys("escape ctrl-shift-j");
        assert!(ui.shows("Alert", Why::Offline.text()), "{:#?}", ui.nodes());
    })
    .await
    .unwrap();
}

/// For a try by hand: the owner makes a voice channel in which members only listen, is in its
/// call, and leaves the pass for `a_robot_speaks` of the voice crate. `LOOMIS_TRY` is a folder
/// with `robot` (server, workspace, user, token, a line each); `LOOMIS_TRY_SECONDS` how long; with
/// `LOOMIS_TRY_SPEAK` the members speak too.
#[test]
#[ignore = "part of a try by hand"]
fn a_robot_is_in_the_call() {
    let folder = std::path::PathBuf::from(std::env::var("LOOMIS_TRY").unwrap());
    let seconds = std::env::var("LOOMIS_TRY_SECONDS").unwrap();
    let text = std::fs::read_to_string(folder.join("robot")).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    let config = client::Config {
        server: lines[0].to_owned(),
        workspace: domain::WorkspaceId::from_uuid(lines[1].parse().unwrap()),
        user: UserId::from_uuid(lines[2].parse().unwrap()),
        token: lines[3].to_owned(),
    };
    let cache = client::Cache::open(&folder.join("robot.sqlite")).unwrap();
    let engine = client::Engine::start(config, cache).unwrap();
    let until = |what: &str, is: &dyn Fn(&client::Model) -> bool| {
        for _ in 0..200 {
            if is(&engine.model()) {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        panic!("waiting for {what}");
    };
    until("the workspace", &|model| {
        model.voice_offered() && model.roles().len() > 3
    });
    let old = {
        let model = engine.model();
        let mut channels = model.channels().into_iter();
        channels.find(|row| row.voice).map(|row| row.id)
    };
    let channel = old.unwrap_or_else(|| {
        let id = ChannelId::from_uuid(Uuid::now_v7());
        let op = Op::CreateChannel {
            id,
            kind: ChannelKind::Public,
            name: "standup".to_owned(),
            topic: String::new(),
            members: Vec::new(),
            voice: true,
        };
        engine.mutate(op).unwrap();
        id
    });
    let level = match std::env::var_os("LOOMIS_TRY_SPEAK") {
        Some(_) => domain::Level::All,
        None => domain::Level::No,
    };
    let role = {
        let model = engine.model();
        let mut roles = model.roles().into_iter();
        roles
            .find(|role| role.kind == domain::RoleKind::Member)
            .map(|role| Op::SaveRole {
                known: None,
                id: role.id,
                copy_of: None,
                name: role.name.clone(),
                description: role.description.clone(),
                rights: role.rights.with(domain::Permission::PostPublicly, level),
            })
    };
    engine.mutate(role.unwrap()).unwrap();
    until("the changes to be saved", &|model| model.pending() == 0);
    let asked = engine.ask(async move |auth, token, workspace| {
        let join = protocol::JoinVoice { workspace, channel };
        auth.join_voice(&token, join).await
    });
    let pass = asked.blocking_recv().unwrap().unwrap();
    let text = format!("{}\n{}\n", pass.url, pass.pass.expose());
    std::fs::write(folder.join("pass"), text).unwrap();
    engine.set_voice(Some(channel));
    // What `LOOMIS_TRY_SHOW` names is sent by `a_robot_shows` of the voice crate.
    let shows = std::env::var("LOOMIS_TRY_SHOW").unwrap_or_default();
    for (name, show) in [
        ("screen", domain::Show::Screen),
        ("camera", domain::Show::Camera),
    ] {
        for _ in 0..60 {
            if !shows.contains(name) {
                break;
            }
            let asked = engine.ask(async move |auth, token, workspace| {
                let ask = protocol::ShowInCall {
                    workspace,
                    channel,
                    show,
                    on: true,
                };
                auth.show_in_call(&token, ask).await
            });
            if asked.blocking_recv().unwrap().is_ok() {
                break;
            }
            std::thread::sleep(Duration::from_millis(500));
        }
    }
    std::thread::sleep(Duration::from_secs(seconds.parse().unwrap()));
}

/// The fields of the dialog scroll in a low window; its buttons stay where they can be pressed.
#[sqlx::test(migrations = "../../migrations")]
async fn a_low_window_keeps_the_buttons_of_a_new_channel(pool: PgPool) {
    with_voice(pool, |ui, _| {
        for height in [1000., 800., 600., 480.] {
            ui.cx
                .simulate_resize(gpui::size(gpui::px(1000.), gpui::px(height)));
            ui.frame();
            ui.click("chat-new-voice");
            ui.frame();
            let save = ui.bounds("channel-save");
            assert!(save.bottom() <= gpui::px(height), "{height}: {save:?}");
            ui.click("channel-cancel");
            assert!(!ui.shows("Button", "Create channel"), "{height}");
        }
    })
    .await;
}

type Played = Rc<RefCell<Vec<Sound>>>;

/// Keeps the sounds Loomis would play.
fn listen(ui: &mut Ui) -> Played {
    let heard = Played::default();
    let kept = Rc::clone(&heard);
    ui.root
        .update(&mut ui.cx, |this, _, _| {
            this.calls.sound.play = Box::new(move |sound, _| kept.borrow_mut().push(sound));
        })
        .unwrap();
    heard
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_call_is_heard_from_joining_to_leaving(pool: PgPool) {
    with_voice(pool, |ui, channel| {
        let told = play(ui);
        let heard = listen(ui);
        ui.keys("ctrl-shift-j");
        joined(ui, &told, 1);
        assert!(heard.take().is_empty(), "nothing before they are in");
        let me = me(ui);
        tell(ui, &told, talking(Vec::new()));
        ui.until("the others see it", |ui| seen(ui, channel) == [me]);
        assert_eq!(heard.take(), [Sound::Join]);
        ui.keys("ctrl-shift-u ctrl-shift-u ctrl-shift-d ctrl-shift-d");
        let own = [Sound::Mute, Sound::Unmute, Sound::DeafOn, Sound::DeafOff];
        assert_eq!(heard.take(), own);

        // The connection breaks, comes back, and breaks for good.
        let reconnecting = State {
            stage: Stage::Reconnecting,
            ..State::default()
        };
        tell(ui, &told, reconnecting);
        tell(ui, &told, talking(Vec::new()));
        assert_eq!(heard.take(), [Sound::Lost], "being back is not joining");
        ui.keys("ctrl-shift-j");
        assert_eq!(heard.take(), [Sound::Leave]);
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_sound_turned_off_is_not_played(pool: PgPool) {
    with_voice(pool, |ui, _| {
        let told = play(ui);
        let heard = listen(ui);
        ui.root
            .update(&mut ui.cx, |this, _, cx| {
                this.change_calls(
                    |calls| {
                        calls.silent.insert(Sound::Mute.id().to_owned());
                    },
                    cx,
                );
            })
            .unwrap();
        ui.keys("ctrl-shift-j");
        joined(ui, &told, 1);
        ui.keys("ctrl-shift-u ctrl-shift-u");
        assert_eq!(heard.take(), [Sound::Unmute]);
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_talk_key_is_held_to_be_heard(pool: PgPool) {
    with_voice(pool, |ui, _| {
        let told = play(ui);
        let heard = listen(ui);
        let taken = Rc::new(RefCell::new(Vec::<(String, watch::Sender<bool>)>::new()));
        let kept = Rc::clone(&taken);
        ui.root
            .update(&mut ui.cx, |this, _, cx| {
                this.calls.sound.hold = Box::new(move |keys| {
                    let (key, tell) = TalkKey::played();
                    kept.borrow_mut().push((keys.to_owned(), tell));
                    Some(key)
                });
                this.change_calls(|calls| calls.push_to_talk = true, cx);
            })
            .unwrap();
        assert!(taken.borrow().is_empty(), "outside a call the key is free");
        ui.keys("ctrl-shift-j");
        joined(ui, &told, 1);
        assert_eq!(taken.borrow()[0].0, "f8");
        assert!(setup(&told).silent(), "nobody hears them without the key");
        let hold = |ui: &mut Ui, on: bool| {
            taken.borrow().last().unwrap().1.send_replace(on);
            ui.cx.run_until_parked();
        };
        let wait = |ui: &mut Ui, ms: u64| {
            ui.cx.executor().advance_clock(Duration::from_millis(ms));
            ui.cx.run_until_parked();
        };
        hold(ui, true);
        assert!(!setup(&told).silent());
        hold(ui, false);
        wait(ui, 100);
        assert!(!setup(&told).silent(), "the last word is not cut");
        hold(ui, true);
        wait(ui, 300);
        assert!(!setup(&told).silent(), "pressed again in time");
        hold(ui, false);
        wait(ui, 250);
        assert!(setup(&told).silent());
        assert_eq!(heard.take(), [Sound::Talk, Sound::TalkEnd]);

        // Muted is muted, whatever is pressed.
        ui.keys("ctrl-shift-u");
        hold(ui, true);
        assert!(setup(&told).silent());
        hold(ui, false);
        assert_eq!(heard.take(), [Sound::Mute]);
        ui.keys("ctrl-shift-u ctrl-shift-j");
        assert!(taken.borrow()[0].1.is_closed(), "the key is given back");
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_talk_key_that_is_taken_is_told(pool: PgPool) {
    with_voice(pool, |ui, _| {
        let told = play(ui);
        ui.root
            .update(&mut ui.cx, |this, _, cx| {
                this.calls.sound.hold = Box::new(|_| None);
                this.change_calls(|calls| calls.push_to_talk = true, cx);
            })
            .unwrap();
        ui.keys("ctrl-shift-j");
        joined(ui, &told, 1);
        assert!(
            ui.shows("Alert", "Another program uses F8"),
            "{:#?}",
            ui.nodes()
        );
        assert!(setup(&told).silent(), "never heard without knowing");
        ui.root
            .update(&mut ui.cx, |this, _, cx| {
                this.change_calls(|calls| calls.push_to_talk = false, cx);
            })
            .unwrap();
        assert!(!setup(&told).silent());
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn how_loud_others_are_goes_to_the_call(pool: PgPool) {
    with_voice(pool, |ui, _| {
        let told = play(ui);
        ui.keys("ctrl-shift-j");
        joined(ui, &told, 1);
        assert_eq!(setup(&told).volume, Some(100));
        let ravi = UserId::from_uuid(Uuid::now_v7());
        ui.root
            .update(&mut ui.cx, |this, _, cx| {
                this.change_calls(
                    |calls| {
                        calls.volume = 50;
                        calls.set_percent(ravi, 140);
                    },
                    cx,
                );
            })
            .unwrap();
        let now = setup(&told);
        assert_eq!((now.volume, now.volumes[&ravi]), (Some(50), 70));
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_settings_of_sounds_and_the_talk_key(pool: PgPool) {
    with_voice(pool, |ui, _| {
        let heard = listen(ui);
        ui.keys("escape ctrl-shift-m");
        ui.click("settings-voice");
        assert!(ui.shows("Heading", "Voice and sounds"), "{:#?}", ui.nodes());
        ui.click("sound-mute");
        ui.click("play-mute");
        assert_eq!(heard.take(), [Sound::Mute], "played although it is off");
        let prefs = |ui: &mut Ui| {
            let root = ui.root;
            root.read_with(&ui.app, |root, _| root.prefs.calls().clone())
                .unwrap()
        };
        assert!(prefs(ui).silent.contains("mute"));
        ui.click("sound-mute");
        assert!(prefs(ui).silent.is_empty());

        assert!(!ui.shows("Button", "Talk key, F8. Change"));
        ui.click("push-to-talk");
        assert!(
            ui.shows("Button", "Talk key, F8. Change"),
            "{:#?}",
            ui.nodes()
        );
        ui.click("talk-key");
        ui.keys("a");
        assert!(ui.shows("Alert", "function key"), "{:#?}", ui.nodes());
        ui.keys("ctrl-shift-space");
        assert_eq!(prefs(ui).talk_key, "ctrl-shift-space");
        ui.click("talk-key");
        ui.keys("escape");
        assert!(
            ui.shows("Heading", "Voice and sounds"),
            "Escape only ends the wait"
        );
        assert_eq!(prefs(ui).talk_key, "ctrl-shift-space");

        ui.root
            .update(&mut ui.cx, |this, _, cx| {
                this.change_calls(|calls| calls.volume = 150, cx);
            })
            .unwrap();
        ui.keys("escape ctrl-shift-m");
        ui.click("settings-voice");
        ui.click("call-loudness");
        assert_eq!(prefs(ui).volume, 100);
    })
    .await;
}

/// Makes the text channel "design" and opens it.
fn away(ui: &mut Ui) -> ChannelId {
    let text = ChannelId::from_uuid(Uuid::now_v7());
    let op = Op::CreateChannel {
        id: text,
        kind: ChannelKind::Public,
        name: "design".to_owned(),
        topic: String::new(),
        members: Vec::new(),
        voice: false,
    };
    ui.root
        .update(&mut ui.cx, |this, window, cx| {
            this.mutate(op, cx);
            this.open_channel(text, window, cx);
        })
        .unwrap();
    ui.until("the channel is saved", |ui| ui.pending() == 0);
    text
}

#[sqlx::test(migrations = "../../migrations")]
async fn one_click_joins_and_shows_everybody(pool: PgPool) {
    with_voice(pool, |ui, channel| {
        let told = play(ui);
        away(ui);
        ui.click("channel-standup");
        joined(ui, &told, 1);
        assert!(
            ui.shows("Group", "The call in standup"),
            "{:#?}",
            ui.nodes()
        );
        assert!(ui.shows("Heading", "standup"));
        assert!(
            !ui.shows("MultilineTextInput", "Message standup"),
            "only the people"
        );
        tell(ui, &told, talking(Vec::new()));
        let me = me(ui);
        ui.until("the others see it", |ui| seen(ui, channel) == [me]);

        // Again on the row: the same call.
        ui.click("channel-standup");
        assert_eq!(calls(&told), 1);

        ui.click("call-dock-mute");
        assert!(setup(&told).muted);
        ui.click("call-dock-sound");
        assert!(setup(&told).deaf);
        ui.click("call-dock-leave");
        assert!(left(&told));
        assert!(!ui.shows("Group", "The call in standup"));
        assert!(
            ui.shows("MultilineTextInput", "Message standup"),
            "{:#?}",
            ui.nodes()
        );
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_first_call_ever_begins_muted_and_the_next_as_it_was_left(pool: PgPool) {
    with_voice(pool, |ui, _| {
        let told = play(ui);
        ui.root
            .update(&mut ui.cx, |this, _, _| {
                let fresh = client::CallPrefs::default().microphone_off;
                this.prefs
                    .change_calls(|calls| calls.microphone_off = fresh)
                    .unwrap();
            })
            .unwrap();
        ui.keys("ctrl-shift-j");
        joined(ui, &told, 1);
        assert!(setup(&told).muted);
        ui.keys("ctrl-shift-u");
        assert!(!setup(&told).muted);
        tell(ui, &told, talking(Vec::new()));
        ui.click("call-dock-leave");
        ui.keys("ctrl-shift-j");
        joined(ui, &told, 2);
        assert!(!setup(&told).muted, "as it was left");
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_bubble_on_the_row_opens_only_the_chat(pool: PgPool) {
    with_voice(pool, |ui, _| {
        let told = play(ui);
        away(ui);
        ui.click("chat-only-standup");
        assert_eq!(calls(&told), 0);
        assert!(
            ui.shows("MultilineTextInput", "Message standup"),
            "{:#?}",
            ui.nodes()
        );
        assert!(ui.shows("Button", "Join the call"));
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_messages_stand_beside_the_people(pool: PgPool) {
    with_voice(pool, |ui, _| {
        let told = play(ui);
        ui.keys("ctrl-shift-j");
        joined(ui, &told, 1);
        tell(ui, &told, talking(Vec::new()));
        assert!(!ui.shows("MultilineTextInput", "Message standup"));

        ui.click("call-chat");
        assert!(ui.shows("Group", "The call in standup"));
        assert!(
            ui.shows("MultilineTextInput", "Message standup"),
            "{:#?}",
            ui.nodes()
        );
        assert!(ui.focused().contains("Message standup"), "ready to write");
        ui.type_text("Hello there");
        ui.keys("enter");
        ui.until("the message is saved", |ui| ui.pending() == 0);
        assert!(ui.shows("Article", "Hello there"), "{:#?}", ui.nodes());

        ui.click("call-chat");
        assert!(!ui.shows("MultilineTextInput", "Message standup"));
        assert!(ui.shows("Group", "The call in standup"));
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn whoever_is_alone_for_long_is_asked_and_then_leaves(pool: PgPool) {
    with_voice(pool, |ui, _| {
        let told = play(ui);
        ui.keys("ctrl-shift-j");
        joined(ui, &told, 1);
        tell(ui, &told, talking(Vec::new()));
        let pass = |ui: &mut Ui, seconds: u64| {
            ui.root
                .update(&mut ui.cx, |this, _, cx| {
                    let later = std::time::Instant::now() + Duration::from_secs(seconds);
                    this.tick_call(later, cx);
                })
                .unwrap();
            ui.cx.run_until_parked();
        };
        pass(ui, 0);
        pass(ui, 299);
        assert!(!left(&told));
        pass(ui, 365);
        assert!(left(&told));
        assert!(
            ui.shows("Alert", "nobody else was there"),
            "{:#?}",
            ui.nodes()
        );
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_arrows_choose_a_device_and_how_loud(pool: PgPool) {
    with_voice(pool, |ui, _| {
        let told = play(ui);
        ui.root
            .update(&mut ui.cx, |this, _, _| {
                this.calls.sound.devices = Box::new(|| {
                    let (done, answer) = oneshot::channel();
                    let found = Devices {
                        microphones: vec![device("headset"), device("webcam")],
                        speakers: vec![device("monitor")],
                    };
                    done.send(Some(found)).unwrap();
                    answer
                });
            })
            .unwrap();
        ui.keys("ctrl-shift-j");
        joined(ui, &told, 1);
        tell(ui, &told, talking(Vec::new()));

        ui.click("call-dock-microphones");
        assert!(ui.shows("Menu", "Microphone"), "{:#?}", ui.nodes());
        assert!(ui.shows("MenuItem", "webcam by Acme"));
        assert!(!ui.shows("Slider", "Volume"));
        ui.keys("down");
        ui.press("enter");
        assert_eq!(setup(&told).microphone.as_deref(), Some("headset"));
        assert!(!ui.shows("Menu", "Microphone"));

        ui.click("call-dock-speakers");
        assert!(ui.shows("Menu", "Loudspeaker"));
        assert!(ui.shows("Slider", "Volume"), "{:#?}", ui.nodes());
        ui.keys("escape");
        assert!(!ui.shows("Menu", "Loudspeaker"));
        assert!(!left(&told), "Escape closes the menu alone");
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn one_person_is_muted_for_this_computer_alone(pool: PgPool) {
    with_voice(pool, |ui, channel| {
        let told = play(ui);
        ui.keys("ctrl-shift-j");
        joined(ui, &told, 1);
        tell(ui, &told, talking(Vec::new()));
        let me = me(ui);
        ui.until("the others see it", |ui| seen(ui, channel) == [me]);

        // Nobody turns down themselves.
        ui.right_click(&format!("call-tile-{me}"));
        assert!(!ui.shows("MenuItem", "Mute for me"), "{:#?}", ui.nodes());
        assert!(!ui.shows("Slider", "Volume"));
        ui.keys("escape");

        let other = UserId::from_uuid(Uuid::now_v7());
        ui.root
            .update(&mut ui.cx, |this, window, cx| {
                this.open_talker_menu(other, channel, window, cx);
            })
            .unwrap();
        ui.cx.run_until_parked();
        assert!(ui.shows("Slider", "Volume"), "{:#?}", ui.nodes());
        ui.press("enter");
        assert_eq!(setup(&told).volumes.get(&other), Some(&0));
    })
    .await;
}

/// The controls leave a full screen by themselves, but not with something that needs an answer.
#[sqlx::test(migrations = "../../migrations")]
async fn a_full_screen_still_says_what_needs_an_answer(pool: PgPool) {
    with_voice(pool, |ui, _| {
        let told = play(ui);
        ui.keys("ctrl-shift-j");
        joined(ui, &told, 1);
        tell(ui, &told, talking(Vec::new()));
        ui.click("call-full");
        let long = super::Instant::now()
            .checked_sub(Duration::from_secs(4))
            .unwrap();
        let rest = |ui: &mut Ui| {
            ui.root
                .update(&mut ui.cx, |this, _, cx| {
                    this.calls.current.as_mut().unwrap().screen.full = Some(long);
                    cx.notify();
                })
                .unwrap();
            ui.cx.run_until_parked();
        };
        rest(ui);
        assert!(!ui.shows("Button", "Leave the call"), "{:#?}", ui.nodes());
        let mut state = talking(Vec::new());
        state.microphone = Microphone::Missing;
        tell(ui, &told, state);
        rest(ui);
        assert!(ui.shows("Alert", super::NO_MICROPHONE), "{:#?}", ui.nodes());
        assert!(ui.shows("Button", "Leave the call"));
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_whole_screen_is_given_back_when_the_call_ends(pool: PgPool) {
    with_voice(pool, |ui, _| {
        let told = play(ui);
        ui.keys("ctrl-shift-j");
        joined(ui, &told, 1);
        tell(ui, &told, talking(Vec::new()));
        ui.click("call-full");
        assert!(
            ui.shows("Button", "Leave the full screen"),
            "{:#?}",
            ui.nodes()
        );
        assert!(!ui.shows("Button", "New voice channel"), "nothing else");
        ui.keys("escape");
        assert!(ui.shows("Button", "Full screen"));
        assert!(ui.shows("Button", "New voice channel"), "{:#?}", ui.nodes());

        ui.click("call-full");
        ui.click("call-dock-leave");
        assert!(left(&told));
        assert!(ui.shows("Button", "New voice channel"));
        let root = ui.root;
        let full = root.update(&mut ui.cx, |this, window, _| {
            (this.calls.full, window.is_fullscreen())
        });
        assert_eq!(full.unwrap(), (false, false));
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_small_window_goes_with_the_call(pool: PgPool) {
    with_voice(pool, |ui, _| {
        let told = play(ui);
        ui.keys("ctrl-shift-j");
        joined(ui, &told, 1);
        tell(ui, &told, talking(Vec::new()));
        ui.click("call-pop-out");
        assert_eq!(ui.app.windows().len(), 2);
        ui.click("call-pop-out");
        assert_eq!(ui.app.windows().len(), 2, "there is one of it");
        ui.root
            .update(&mut ui.cx, |this, _, cx| {
                this.calls.rings.forget_main();
                this.engine.set_voice(None);
                cx.notify();
            })
            .unwrap();
        ui.until("the change", |ui| {
            let main = ui
                .root
                .read_with(&ui.app, |this, _| this.calls.rings.main_window());
            main.unwrap() == Some(ui.root.into())
        });
        ui.click("call-dock-leave");
        assert_eq!(ui.app.windows().len(), 1);
    })
    .await;
}
