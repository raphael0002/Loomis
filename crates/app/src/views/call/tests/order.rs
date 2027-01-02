//! Keeping order in a call: what a moderator does, and how it is for the other person.
use protocol::{CallAction, ModerateCall};

use super::*;
use crate::views::Workspace;
use crate::views::people::forms::Step;
use gpui_kit::{Context, Window};

pub(super) fn voice_channel(name: &str) -> (ChannelId, Op) {
    let id = ChannelId::from_uuid(Uuid::now_v7());
    let op = Op::CreateChannel {
        id,
        kind: ChannelKind::Public,
        name: name.to_owned(),
        topic: String::new(),
        members: Vec::new(),
        voice: true,
    };
    (id, op)
}

pub(super) fn knows(ui: &mut Ui, channel: ChannelId) -> bool {
    let root = ui.root;
    root.read_with(&ui.app, |root, _| {
        root.engine().model().room(channel).is_some()
    })
    .unwrap()
}

fn moderate(by: &client::Engine, channel: ChannelId, user: UserId, action: CallAction) {
    let asked = by.ask(async move |auth, token, workspace| {
        let ask = ModerateCall {
            workspace,
            channel,
            user,
            action,
        };
        auth.moderate_call(&token, ask).await
    });
    asked.blocking_recv().unwrap().unwrap();
}

/// A member's window in the call of "standup", with the owner's engine and the channel "retro".
async fn with_member(
    pool: PgPool,
    test: impl FnOnce(&mut Ui, &client::Engine, [ChannelId; 2], &Told) + Send + 'static,
) {
    let world = World::start_with_voice(pool).await;
    let member = world.member("member").await;
    let (theirs, owners) = (world.token(member).await, world.token(world.owner).await);
    tokio::task::spawn_blocking(move || {
        let ui = &mut Ui::open(world.server, world.workspace, member, &theirs);
        ready(ui);
        let owner = engine(&world, world.owner, owners);
        ui.until("the owner's roles", |_| owner.model().roles().len() > 3);
        let ((standup, first), (retro, second)) =
            (voice_channel("standup"), voice_channel("retro"));
        owner.mutate(first).unwrap();
        owner.mutate(second).unwrap();
        ui.until("the channels", |ui| knows(ui, standup) && knows(ui, retro));
        let told = play(ui);
        ui.root
            .update(&mut ui.cx, |this, window, cx| {
                this.open_channel(standup, window, cx);
            })
            .unwrap();
        ui.keys("ctrl-shift-j");
        joined(ui, &told, 1);
        tell(ui, &told, talking(Vec::new()));
        ui.until("the owner sees them", |_| {
            owner.model().in_voice(standup) == [member]
        });
        test(ui, &owner, [standup, retro], &told);
    })
    .await
    .unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn whoever_is_muted_by_a_moderator_stays_so_until_they_are_let(pool: PgPool) {
    with_member(pool, |ui, owner, [standup, _], told| {
        let me = me(ui);
        assert!(setup(told).speak && !setup(told).muted);
        moderate(owner, standup, me, CallAction::Mute { on: true });
        ui.until("muted", |ui| ui.shows("Button", "Muted by a moderator"));
        assert!(!setup(told).speak);
        assert!(ui.shows("Alert", "muted you for everyone"));
        ui.until("the sign on the tile", |ui| {
            ui.shows("ListItem", "muted by")
        });
        ui.keys("ctrl-shift-u");
        assert!(!setup(told).speak, "they cannot undo it");
        assert_eq!(calls(told), 1, "the call went on");

        moderate(owner, standup, me, CallAction::Mute { on: false });
        joined(ui, told, 2);
        assert!(setup(told).speak);
        assert!(
            setup(told).muted,
            "nobody's microphone opens without them doing it"
        );
        tell(ui, told, talking(Vec::new()));
        ui.keys("ctrl-shift-u");
        assert!(!setup(told).muted);

        moderate(owner, standup, me, CallAction::SoundOff { on: true });
        ui.until("no sound", |ui| {
            ui.shows("Button", "Sound turned off by a moderator")
        });
        moderate(owner, standup, me, CallAction::SoundOff { on: false });
        joined(ui, told, 3);
        assert!(ui.shows("Button", "Turn sound off"));
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn whoever_is_taken_out_while_muted_does_not_come_back_by_themselves(pool: PgPool) {
    with_member(pool, |ui, owner, [standup, _], told| {
        let me = me(ui);
        moderate(owner, standup, me, CallAction::Mute { on: true });
        ui.until("muted", |ui| ui.shows("Button", "Muted by a moderator"));
        moderate(owner, standup, me, CallAction::Disconnect);
        ui.until("off the list", |ui| seen(ui, standup).is_empty());
        for _ in 0..20 {
            ui.cx.executor().advance_clock(Duration::from_millis(100));
            ui.wait(50);
        }
        assert_eq!(calls(told), 1);
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn whoever_is_moved_goes_on_in_the_other_call(pool: PgPool) {
    with_member(pool, |ui, owner, [standup, retro], told| {
        let me = me(ui);
        moderate(owner, standup, me, CallAction::Move { to: retro });
        // Before the clock of the test runs on, which takes the message away again.
        ui.until("told where to", |ui| {
            ui.shows("Alert", "moved you to retro")
        });
        joined(ui, told, 2);
        assert!(told.borrow()[0].1.has_changed().is_err(), "the first ended");
        assert!(ui.shows("Heading", "retro"), "{:#?}", ui.nodes());
        tell(ui, told, talking(Vec::new()));
        ui.until("seen there", |_| owner.model().in_voice(retro) == [me]);
        assert_eq!(owner.model().in_voice(standup), []);
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn whoever_heard_nobody_is_not_heard_where_they_are_moved(pool: PgPool) {
    with_member(pool, |ui, owner, [standup, retro], told| {
        let me = me(ui);
        assert!(!setup(told).muted);
        ui.keys("ctrl-shift-d");
        moderate(owner, standup, me, CallAction::Move { to: retro });
        joined(ui, told, 2);
        assert!(setup(told).muted, "they did not open the microphone");
        tell(ui, told, talking(Vec::new()));
        ui.keys("ctrl-shift-u");
        assert!(!setup(told).muted, "it opens when they want it");
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_time_out_takes_the_voice_and_the_pen(pool: PgPool) {
    with_member(pool, |ui, owner, [standup, _], told| {
        let me = me(ui);
        ui.click("call-chat");
        assert!(ui.shows("MultilineTextInput", "Message standup"));
        let out = |until_ms, reason: &str| Op::TimeOut {
            user: me,
            until_ms,
            reason: reason.to_owned(),
        };
        let hour = client::now_ms() + domain::TIME_OUTS_MS[2];
        owner.mutate(out(Some(hour), "Calm down")).unwrap();
        ui.until("told why", |ui| ui.shows("Label", "write until"));
        assert!(ui.shows("Label", "Calm down"));
        assert!(!ui.shows("MultilineTextInput", "Message standup"));
        joined(ui, told, 2);
        assert!(!setup(told).speak, "they still listen");
        tell(ui, told, talking(Vec::new()));

        owner.mutate(out(None, "")).unwrap();
        joined(ui, told, 3);
        assert!(setup(told).speak);
        assert!(ui.shows("MultilineTextInput", "Message standup"));
        assert_eq!(seen(ui, standup), [me], "nobody saw them leave");
    })
    .await;
}

/// The owner's window with a member in the call of "standup".
async fn with_talker(
    pool: PgPool,
    test: impl FnOnce(&mut Ui, &client::Engine, ChannelId, UserId) + Send + 'static,
) {
    let world = World::start_with_voice(pool).await;
    let member = world.member("member").await;
    let (theirs, owners) = (world.token(member).await, world.token(world.owner).await);
    tokio::task::spawn_blocking(move || {
        let ui = &mut Ui::open(world.server, world.workspace, world.owner, &owners);
        ready(ui);
        let talker = engine(&world, member, theirs);
        let ((standup, first), (retro, second)) =
            (voice_channel("standup"), voice_channel("retro"));
        ui.root
            .update(&mut ui.cx, |this, window, cx| {
                this.mutate(first, cx);
                this.mutate(second, cx);
                this.open_channel(standup, window, cx);
            })
            .unwrap();
        ui.until("the channels", |ui| {
            ui.pending() == 0 && talker.model().room(retro).is_some()
        });
        talker.set_voice(Some(standup));
        talker.set_call_state(false, false);
        ui.until("the talker", |ui| seen(ui, standup) == [member]);
        test(ui, &talker, standup, member);
    })
    .await
    .unwrap();
}

fn menu(ui: &mut Ui, user: UserId, channel: ChannelId) {
    ui.root
        .update(&mut ui.cx, |this, window, cx| {
            this.open_talker_menu(user, channel, window, cx);
        })
        .unwrap();
    ui.cx.run_until_parked();
}

/// The row named `name` in the open menu.
fn pick(ui: &mut Ui, name: &str) {
    for _ in 0..16 {
        if ui.focused().contains(name) {
            return ui.press("enter");
        }
        ui.keys("down");
    }
    panic!("no row {name}: {:#?}", ui.nodes());
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_moderator_has_the_person_s_menu(pool: PgPool) {
    with_talker(pool, |ui, talker, standup, member| {
        menu(ui, member, standup);
        for row in [
            "Mute for everyone",
            "Turn their sound off",
            "Move to",
            "Take out of the call",
            "Time out",
            "Ban from this channel",
            "Suspend",
            "Ban from the workspace",
        ] {
            assert!(ui.shows("MenuItem", row), "{row}: {:#?}", ui.nodes());
        }
        pick(ui, "Mute for everyone");
        ui.until("they are told", |_| {
            let model = talker.model();
            model.in_call(member).is_some_and(|c| c.muted_by.is_some())
        });

        menu(ui, member, standup);
        pick(ui, "Move to");
        assert!(ui.shows("MenuItem", "retro"), "{:#?}", ui.nodes());
        pick(ui, "retro");
        ui.until("they are asked to go", |_| talker.model().moved().is_some());
    })
    .await;
}

/// Dropped on the other voice channel, as from the menu; on their own channel nothing happens.
#[sqlx::test(migrations = "../../migrations")]
async fn someone_is_dragged_to_another_call(pool: PgPool) {
    with_talker(pool, |ui, talker, _, member| {
        let person = ui.bounds(&format!("chat-talker-{member}")).center();
        let own = ui.bounds("channel-standup").center();
        ui.drag(person, own);
        assert!(talker.model().moved().is_none());
        let person = ui.bounds(&format!("chat-talker-{member}")).center();
        let other = ui.bounds("channel-retro").center();
        ui.drag(person, other);
        ui.until("they are asked to go", |_| talker.model().moved().is_some());
    })
    .await;
}

/// Cancel has the keyboard and leaves them in the call.
#[sqlx::test(migrations = "../../migrations")]
async fn taking_someone_out_of_the_call_asks_first(pool: PgPool) {
    with_talker(pool, |ui, _, standup, member| {
        menu(ui, member, standup);
        pick(ui, "Take out of the call");
        assert!(ui.shows("Dialog", "out of the call?"), "{:#?}", ui.nodes());
        ui.press("enter");
        assert!(!ui.shows("Dialog", "out of the call?"));
        ui.wait(300);
        assert_eq!(seen(ui, standup), [member]);

        menu(ui, member, standup);
        pick(ui, "Take out of the call");
        ui.confirm();
        ui.until("off the list", |ui| seen(ui, standup).is_empty());
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_time_out_asks_how_long_and_why(pool: PgPool) {
    with_talker(pool, |ui, talker, standup, member| {
        menu(ui, member, standup);
        pick(ui, "Time out");
        assert!(ui.shows("Dialog", "Time out"), "{:#?}", ui.nodes());
        assert!(ui.shows("Button", "10 minutes"), "{:#?}", ui.nodes());
        ui.type_text("Too loud");
        ui.keys("enter");
        ui.until("they are told", |_| {
            let model = talker.model();
            (model.time_out(member)).is_some_and(|row| row.reason == "Too loud")
        });
        assert!(!ui.shows("Dialog", "Time out"));

        menu(ui, member, standup);
        pick(ui, "End the time out");
        ui.until("lifted", |_| talker.model().time_out(member).is_none());
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_call_is_limited_and_says_what_it_is_about(pool: PgPool) {
    with_talker(pool, |ui, talker, standup, _| {
        ui.root
            .update(&mut ui.cx, |this, window, cx| {
                this.edit_channel(standup, window, cx);
            })
            .unwrap();
        ui.cx.run_until_parked();
        ui.click("settings-page-voice");
        assert!(
            ui.shows("TextInput", "Most people in the call"),
            "{:#?}",
            ui.nodes()
        );
        ui.keys("tab tab");
        ui.type_text("1");
        ui.keys("enter");
        assert!(
            ui.shows("Alert", "between 2 and 25 people"),
            "{:#?}",
            ui.nodes()
        );
        ui.keys("escape");
        // What was typed is not thrown away without asking.
        ui.confirm();
        let two = |most| Op::SetCallPlaces {
            channel: standup,
            most,
        };
        ui.root
            .update(&mut ui.cx, |this, _, cx| this.mutate(two(Some(2)), cx))
            .unwrap();
        ui.until("the limit", |ui| ui.shows("Status", "1/2"));
        ui.until("how long it goes on", |ui| ui.shows("Status", "since"));

        talker.set_call_about(standup, "Sprint review".to_owned());
        ui.until("the topic", |ui| {
            ui.shows("ListItem", "about Sprint review")
        });
        assert!(ui.shows("Status", "Sprint review"));

        let told = play(ui);
        ui.keys("ctrl-shift-j");
        joined(ui, &told, 1);
        tell(ui, &told, talking(Vec::new()));
        ui.click("call-about");
        assert!(ui.shows("Dialog", "This call"), "{:#?}", ui.nodes());
        ui.keys("ctrl-a");
        ui.type_text("Retro");
        ui.keys("enter");
        ui.until("the new topic", |_| {
            let model = talker.model();
            model
                .call(standup)
                .is_some_and(|call| call.about == "Retro")
        });
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_new_voice_channel_keeps_the_limit_it_is_made_with(pool: PgPool) {
    with_talker(pool, |ui, talker, _, _| {
        ui.keys("g c");
        ui.click("chat-new-voice");
        ui.type_text("planning");
        ui.keys("tab tab");
        ui.type_text("5");
        ui.keys("enter");
        ui.until("the other one sees it", |_| {
            let model = talker.model();
            let mut channels = model.channels().into_iter();
            channels.any(|row| row.name == "planning" && row.call_places == Some(5))
        });
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_full_call_is_not_left_for(pool: PgPool) {
    with_talker(pool, |ui, _, standup, _| {
        ui.root
            .update(&mut ui.cx, |this, _, cx| {
                assert!(this.filled(standup).is_none());
                cx.notify();
            })
            .unwrap();
        // One place more than there are people, and that one is this person's own.
        let op = Op::SetCallPlaces {
            channel: standup,
            most: Some(2),
        };
        ui.root
            .update(&mut ui.cx, |this, _, cx| this.mutate(op, cx))
            .unwrap();
        let told = play(ui);
        ui.keys("ctrl-shift-j");
        joined(ui, &told, 1);
        tell(ui, &told, talking(Vec::new()));
        ui.until("full", |ui| ui.shows("ListItem", "full"));
        let there = ui
            .root
            .update(&mut ui.cx, |this, _, _| this.filled(standup));
        assert_eq!(there.unwrap(), None, "whoever is in may come back");
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_member_moderates_the_channel_and_a_banned_one_is_listed(pool: PgPool) {
    with_talker(pool, |ui, talker, standup, member| {
        let join = Op::SetChannelMember {
            channel: standup,
            user: member,
            on: true,
        };
        ui.root
            .update(&mut ui.cx, |this, _, cx| this.mutate(join, cx))
            .unwrap();
        ui.click(&format!("chat-more-{member}"));
        pick(ui, "Moderates this channel");
        ui.until("they moderate it", |_| {
            talker.model().channel_managers(standup).contains(&member)
        });
        assert!(ui.shows("Button", "Moderator"), "{:#?}", ui.nodes());

        ui.click(&format!("chat-more-{member}"));
        pick(ui, "Ban from this channel");
        ui.type_text("Spam");
        ui.keys("enter");
        ui.until("out of it", |_| talker.model().channel(standup).is_none());
        ui.until("listed", |ui| ui.shows("Button", "Banned"));
        ui.click(&format!("chat-lift-{member}"));
        ui.until("back", |_| talker.model().channel(standup).is_some());
        assert!(!ui.shows("Button", "Banned"));
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_banned_address_is_listed_with_its_reason_and_let_in_again(pool: PgPool) {
    with_talker(pool, |ui, _, _, member| {
        let email = {
            let read = |this: &mut Workspace, _: &mut Window, _: &mut Context<Workspace>| {
                this.engine.model().member(member).unwrap().email.clone()
            };
            ui.root.update(&mut ui.cx, read).unwrap()
        };
        let banned = |ui: &mut Ui| {
            let read = |this: &mut Workspace, _: &mut Window, _: &mut Context<Workspace>| {
                this.engine.model().banned_email(&email).is_some()
            };
            ui.root.update(&mut ui.cx, read).unwrap()
        };
        ui.root
            .update(&mut ui.cx, |this, window, cx| {
                this.open_moderation(Step::BanFromWorkspace, member, window, cx);
            })
            .unwrap();
        assert_eq!(ui.focused(), "Close", "Enter alone bans nobody");
        ui.keys("tab tab");
        ui.type_text("Spam");
        ui.keys("enter");
        ui.until("banned", banned);
        ui.until("saved", |ui| ui.pending() == 0);
        ui.keys("ctrl-shift-m");
        ui.click("members-suspended");
        assert!(ui.shows("ListItem", "Banned · Spam"), "{:#?}", ui.nodes());
        ui.root
            .update(&mut ui.cx, |this, _, cx| {
                this.lift(Step::BanFromWorkspace, member, cx);
            })
            .unwrap();
        ui.until("let in", |ui| !ui.shows("ListItem", "Banned"));
        assert!(!banned(ui));
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn one_press_shows_the_details_beside_a_call(pool: PgPool) {
    with_talker(pool, |ui, _, _, _| {
        let told = play(ui);
        ui.keys("ctrl-shift-j");
        joined(ui, &told, 1);
        tell(ui, &told, talking(Vec::new()));
        ui.click("call-chat");
        ui.click("chat-details");
        assert!(
            ui.shows("RadioGroup", "Notify me about"),
            "{:#?}",
            ui.nodes()
        );
        ui.wait(400);
        ui.frame();
        ui.click("chat-side-close");
        assert!(
            !ui.shows("RadioGroup", "Notify me about"),
            "{:#?}",
            ui.nodes()
        );
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_ban_deletes_what_they_wrote_and_undo_brings_it_back(pool: PgPool) {
    with_talker(pool, |ui, talker, standup, member| {
        let id = domain::MessageId::from_uuid(Uuid::now_v7());
        let wrote = Op::PostMessage {
            id,
            channel: standup,
            text: "Buy now".into(),
            thread: None,
            mentions: Vec::new(),
            files: Vec::new(),
            card: None,
            share: None,
            reply_to: None,
            quiet: false,
            shout: None,
        };
        talker.mutate(wrote).unwrap();
        let there = |ui: &mut Ui| {
            let read = |this: &mut Workspace, _: &mut Window, _: &mut Context<Workspace>| {
                let model = this.engine.model();
                model.message(id).is_some_and(|message| !message.deleted)
            };
            ui.root.update(&mut ui.cx, read).unwrap()
        };
        ui.until("written", there);
        ui.root
            .update(&mut ui.cx, |this, window, cx| {
                this.open_moderation(Step::BanFromChannel(standup), member, window, cx);
            })
            .unwrap();
        ui.cx.run_until_parked();
        ui.click("form-wipe");
        pick(ui, "last day");
        ui.click("form-save");
        ui.until("deleted", |ui| !there(ui) && ui.pending() == 0);
        ui.keys("escape ctrl-z");
        ui.until("back", |ui| there(ui) && ui.pending() == 0);
    })
    .await;
}
