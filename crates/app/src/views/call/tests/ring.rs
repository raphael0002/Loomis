//! Calls that ring: for whoever is called, and for whoever calls.
use domain::direct_channel;
use protocol::RingState;

use super::*;
use gpui_kit::base::Root;

type Rung<'a> = (&'a client::Engine, UserId, UserId, &'a Told);

/// A member's window in no call, with the owner's engine: (engine, owner, member, calls joined).
async fn with_caller(pool: PgPool, test: impl FnOnce(&mut Ui, Rung) + Send + 'static) {
    let world = World::start_with_voice(pool).await;
    let member = world.member("member").await;
    let (theirs, owners) = (world.token(member).await, world.token(world.owner).await);
    tokio::task::spawn_blocking(move || {
        let ui = &mut Ui::open(world.server, world.workspace, member, &theirs);
        ready(ui);
        let owner = engine(&world, world.owner, owners);
        ui.until("the owner", |_| owner.model().members().count() > 1);
        ui.until("they may be called", |ui| {
            read(ui, |this| this.may_call(world.owner))
        });
        let told = play(ui);
        test(ui, (&owner, world.owner, member, &told));
    })
    .await
    .unwrap();
}

fn read<T>(ui: &mut Ui, look: impl FnOnce(&crate::views::Workspace) -> T) -> T {
    ui.root.read_with(&ui.app, |this, _| look(this)).unwrap()
}

/// Whether the window of the cards is open.
fn shown(ui: &Ui) -> bool {
    ui.app.windows().len() > 1
}

fn call(owner: &client::Engine, channel: ChannelId, user: UserId) {
    let refused = owner.ring(channel, vec![user]).blocking_recv();
    assert_eq!(refused.unwrap().unwrap(), []);
}

/// The window of the cards. Dropping it closes it.
fn rings(ui: &mut Ui) -> Ui<Root> {
    ui.until("the card", |ui| shown(ui));
    let mut windows = ui.app.windows().into_iter();
    let root = windows
        .find_map(|window| window.downcast::<Root>())
        .unwrap();
    Ui::wrap(ui.app.clone(), root)
}

/// How the ring of `user` stands for the one who calls.
fn went(owner: &client::Engine, channel: ChannelId, user: UserId) -> Option<RingState> {
    let going = owner.model().rings_going(channel).into_iter();
    going
        .filter(|ring| ring.user == user)
        .map(|ring| ring.state)
        .next()
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_call_rings_and_is_taken_from_its_card(pool: PgPool) {
    with_caller(pool, |ui, (owner, caller, me, told)| {
        let channel = direct_channel(caller, me);
        call(owner, channel, me);
        let mut card = rings(ui);
        assert!(
            card.shows("AlertDialog", "is calling you"),
            "{:#?}",
            card.nodes()
        );
        assert_eq!(
            read(ui, |this| this.calls.rings.heard()),
            Some(Sound::Ringtone)
        );
        assert_eq!(calls(told), 0, "nobody is in a call they did not take");

        card.click("ring-accept");
        ui.until("in the call", |ui| {
            read(ui, |this| this.is_calling(channel))
        });
        joined(ui, told, 1);
        assert!(!setup(told).muted, "whoever takes a call is heard");
        ui.until("the card is gone", |ui| !shown(ui));
        assert_eq!(read(ui, |this| this.calls.rings.heard()), None);
        assert!(read(ui, |this| this.open_conversation() == Some(channel)));
        ui.until("the caller hears of it", |_| {
            !matches!(went(owner, channel, me), Some(RingState::Ringing))
        });
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_call_is_declined_with_a_word(pool: PgPool) {
    with_caller(pool, |ui, (owner, caller, me, told)| {
        let channel = direct_channel(caller, me);
        call(owner, channel, me);
        let mut card = rings(ui);
        card.click("ring-answers");
        // The window of a test is told its new size but does not take it.
        let root = card.root;
        let wanted = root
            .update(&mut card.cx, |_, window, _| window.bounds().size)
            .unwrap();
        card.cx.simulate_resize(wanted);
        card.frame();
        let last = format!("ring-answer-{}", domain::SHORT_ANSWERS.len() - 1);
        assert!(
            card.bounds(&last).bottom() <= wanted.height,
            "all of them fit"
        );
        let said = domain::SHORT_ANSWERS[0];
        assert!(card.shows("Button", said), "{:#?}", card.nodes());
        card.click("ring-answer-0");
        ui.until("the card is gone", |ui| !shown(ui));
        ui.until("the caller reads it", |_| {
            matches!(went(owner, channel, me), Some(RingState::Declined { said: s }) if s == said)
        });
        assert_eq!(calls(told), 0);
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_keyboard_takes_and_declines_a_call(pool: PgPool) {
    with_caller(pool, |ui, (owner, caller, me, told)| {
        let channel = direct_channel(caller, me);
        call(owner, channel, me);
        ui.until("the card", |ui| shown(ui));
        ui.keys("escape");
        ui.until("declined", |_| {
            matches!(went(owner, channel, me), Some(RingState::Declined { .. }))
        });
        ui.until("the card is gone", |ui| !shown(ui));

        call(owner, channel, me);
        ui.until("the card", |ui| shown(ui));
        // It sends what someone writes, and opens no microphone.
        ui.keys("c");
        ui.type_text("Half a title");
        ui.keys("ctrl-enter");
        ui.until("the task", |ui| {
            read(ui, |this| this.engine.model().pending() == 0)
        });
        assert_eq!(calls(told), 0);
        ui.keys("ctrl-enter");
        joined(ui, told, 1);
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_call_that_is_given_up_rings_no_more(pool: PgPool) {
    with_caller(pool, |ui, (owner, caller, me, _)| {
        let channel = direct_channel(caller, me);
        call(owner, channel, me);
        ui.until("the card", |ui| shown(ui));
        let stopped = owner.stop_ringing(channel, None).blocking_recv();
        stopped.unwrap().unwrap();
        ui.until("the card is gone", |ui| !shown(ui));
        assert_eq!(read(ui, |this| this.calls.rings.heard()), None);
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn whoever_is_in_a_call_hears_no_ringtone(pool: PgPool) {
    with_caller(pool, |ui, (owner, caller, me, told)| {
        let (standup, made) = order::voice_channel("standup");
        owner.mutate(made).unwrap();
        ui.until("the channel", |ui| order::knows(ui, standup));
        ui.root
            .update(&mut ui.cx, |this, window, cx| {
                this.open_channel(standup, window, cx);
            })
            .unwrap();
        ui.keys("ctrl-shift-j");
        joined(ui, told, 1);
        tell(ui, told, talking(Vec::new()));
        ui.until("seen in it", |_| owner.model().in_voice(standup) == [me]);

        call(owner, direct_channel(caller, me), me);
        let mut card = rings(ui);
        assert!(
            card.shows("AlertDialog", "leaves your other call"),
            "{:#?}",
            card.nodes()
        );
        assert_eq!(read(ui, |this| this.calls.rings.heard()), None);
        assert_eq!(calls(told), 1, "they stay in their call");
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn one_press_calls_a_person_and_shows_how_it_goes(pool: PgPool) {
    with_caller(pool, |ui, (owner, them, me, told)| {
        let channel = direct_channel(them, me);
        ui.root
            .update(&mut ui.cx, |this, window, cx| {
                this.message_person(them, window, cx);
            })
            .unwrap();
        ui.click("chat-phone");
        joined(ui, told, 1);
        assert!(!setup(told).muted);
        tell(ui, told, talking(Vec::new()));
        ui.until("their tile", |ui| ui.shows("ListItem", "Ringing"));
        assert_eq!(
            read(ui, |this| this.calls.rings.heard()),
            Some(Sound::Calling)
        );
        ui.until("it rings there", |_| {
            owner.model().rings_coming().len() == 1
        });

        let answer = owner.answer_ring(channel, false, "In a meeting".into());
        answer.blocking_recv().unwrap().unwrap();
        ui.until("the answer", |ui| {
            ui.shows("ListItem", "Declined: In a meeting")
        });
        assert_eq!(read(ui, |this| this.calls.rings.heard()), None);
        assert!(!left(told), "whoever called decides when to leave");

        ui.click("call-ring-write");
        assert!(left(told));
        assert!(ui.focused().starts_with("Message"), "{}", ui.focused());
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn whoever_is_away_or_not_to_be_disturbed_is_not_rung_by_a_wrong_click(pool: PgPool) {
    with_caller(pool, |ui, (owner, them, _, told)| {
        let ask = |ui: &mut Ui, choice, says: &str| {
            let until_ms = Some(client::now_ms() + 3_600_000);
            owner.set_status(domain::ChosenStatus {
                choice,
                until_ms,
                ..domain::ChosenStatus::default()
            });
            ui.until("their status", |ui| {
                read(ui, |this| {
                    let shown = this.engine.model().status(them);
                    crate::views::status::words(&shown).starts_with(says)
                })
            });
            ui.root
                .update(&mut ui.cx, |this, window, cx| {
                    this.call_person(them, window, cx);
                })
                .unwrap();
            assert_eq!(calls(told), 0, "asks first");
        };
        ask(ui, domain::Choice::DoNotDisturb, "Do not disturb until");
        ui.keys("escape");
        assert_eq!(calls(told), 0);

        ask(ui, domain::Choice::Away, "Away");
        ui.confirm();
        joined(ui, told, 1);
        ui.until("it rings there", |_| {
            owner.model().rings_coming().len() == 1
        });
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn leaving_stops_the_ringing(pool: PgPool) {
    with_caller(pool, |ui, (owner, them, _, told)| {
        ui.root
            .update(&mut ui.cx, |this, window, cx| {
                this.call_person(them, window, cx);
            })
            .unwrap();
        joined(ui, told, 1);
        tell(ui, told, talking(Vec::new()));
        ui.until("it rings there", |_| {
            owner.model().rings_coming().len() == 1
        });
        ui.keys("ctrl-shift-j");
        assert!(left(told));
        ui.until("it rings no more", |_| {
            owner.model().rings_coming().is_empty()
        });
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_missed_call_is_a_line_that_calls_back(pool: PgPool) {
    with_caller(pool, |ui, (owner, caller, me, told)| {
        let channel = direct_channel(caller, me);
        call(owner, channel, me);
        ui.until("the card", |ui| shown(ui));
        let stopped = owner.stop_ringing(channel, None).blocking_recv();
        stopped.unwrap().unwrap();
        ui.root
            .update(&mut ui.cx, |this, window, cx| {
                this.message_person(caller, window, cx);
            })
            .unwrap();
        ui.until("the line", |ui| {
            ui.nodes()
                .iter()
                .any(|(_, label)| label.contains("Missed call from"))
        });
        let line = read(ui, |this| {
            let model = this.engine.model();

            model.messages(channel).last().unwrap().id
        });
        ui.click(&format!("chat-event-call-log-{line}"));
        joined(ui, told, 1);
        ui.until("it rings there", |_| {
            owner.model().rings_coming().len() == 1
        });
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn several_are_called_into_a_channel_of_their_own(pool: PgPool) {
    with_caller(pool, |ui, (owner, them, _, told)| {
        ui.root
            .update(&mut ui.cx, |this, window, cx| {
                this.message_person(them, window, cx);
                this.new_group_call(window, cx);
            })
            .unwrap();
        ui.cx.run_until_parked();
        assert!(ui.shows("Heading", "Call people"), "{:#?}", ui.nodes());
        ui.click("channel-save");
        assert_eq!(calls(told), 0, "nobody was chosen");
        let name = read(ui, |this| this.person_name(them)).to_lowercase();
        let first = name.split_whitespace().next().unwrap();
        ui.click(&format!("channel-person-{first}"));
        ui.click("channel-save");
        joined(ui, told, 1);
        ui.until("it rings there", |_| {
            owner.model().rings_coming().len() == 1
        });
        let ring = owner.model().rings_coming()[0];
        assert_ne!(ring.by, them);
        let model = owner.model();
        let made = model.channel(ring.channel).unwrap();
        assert!(made.voice && made.kind == ChannelKind::Private);
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn whose_calls_ring_is_a_setting(pool: PgPool) {
    with_caller(pool, |ui, (owner, caller, me, _)| {
        ui.keys("escape ctrl-shift-m");
        ui.click("settings-voice");
        assert!(ui.shows("ComboBox", "Let calls ring") || ui.shows("Button", "Let calls ring"));
        ui.click("rings-from");
        ui.keys("down down");
        ui.press("enter");
        ui.until("saved", |ui| {
            ui.pending() == 0
                && read(ui, |this| {
                    this.engine.model().rings_from() == domain::RingsFrom::Nobody
                })
        });
        call(owner, direct_channel(caller, me), me);
        ui.wait(500);
        assert!(!shown(ui), "nobody's call rings");
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_missed_call_waits_at_the_button_of_the_messages(pool: PgPool) {
    with_caller(pool, |ui, (owner, _, me, told)| {
        let (standup, mut made) = order::voice_channel("standup");
        if let Op::CreateChannel { members, .. } = &mut made {
            members.push(me);
        }
        owner.mutate(made).unwrap();
        ui.until("the channel", |ui| order::knows(ui, standup));
        call(owner, standup, me);
        ui.until("the card", |ui| shown(ui));
        let stopped = owner.stop_ringing(standup, None).blocking_recv();
        stopped.unwrap().unwrap();
        ui.until("it is unread", |ui| {
            read(ui, |this| {
                let unread = this.engine.model().unread_channels();
                unread.get(&standup).is_some_and(|waits| waits.to_me == 1)
            })
        });
        ui.root
            .update(&mut ui.cx, |this, window, cx| {
                this.open_channel(standup, window, cx);
                this.join_call(standup, cx);
            })
            .unwrap();
        joined(ui, told, 1);
        assert!(
            ui.shows("Button", "Show the messages, 1 unread"),
            "{:#?}",
            ui.nodes()
        );
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_messages_never_cover_the_controls_of_the_call(pool: PgPool) {
    with_voice(pool, |ui, _| {
        let told = play(ui);
        ui.keys("ctrl-shift-j");
        joined(ui, &told, 1);
        ui.click("call-chat");
        for wide in [1000., 1100., 1200., 1300., 1400., 1600.] {
            ui.cx
                .simulate_resize(gpui::size(gpui::px(wide), gpui::px(800.)));
            ui.frame();
            ui.frame();
            let both = ui.shows("Group", "The call in standup");
            assert_eq!(both, !ui.shows("Button", "Show the call"), "{wide}");
            if both {
                let leave = ui.bounds("call-dock-leave");
                assert!(leave.right() <= ui.bounds("chat-talk").left(), "{wide}");
            }
        }
    })
    .await;
}
