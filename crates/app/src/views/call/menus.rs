//! The menus of a call: a device with how loud it is, and what can be done with a person in it.
use std::iter;

use client::{AuthError, LOUDEST, SoundDevice};
use domain::{ChannelId, ChannelKind, Show, UserId, can_name_manager};
use gpui_kit::{ClickEvent, Div, FocusHandle, Stateful, Window, div, prelude::*};
use protocol::{CallAction, ModerateCall, Op};
use voice::{Device, Devices, Film};

use super::{super::Workspace, Line, bar, tile};
use crate::{
    icons::Icon,
    scale::px,
    spots,
    ui::{level::Level, tokens::PageColors},
    views::{
        confirm::{self, Question},
        menu::{self, Mark, Step, Text},
        people::{Section, forms::Step as Keep},
    },
};

/// Where no device was chosen.
pub(in crate::views) const COMPUTERS: &str = "Computer\u{2019}s default";

/// How wide each menu is.
const DEVICES: f32 = 300.;
const PERSON: f32 = 264.;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::views) enum Which {
    Device(Line),
    /// Somebody in the call of this channel.
    Person(UserId, ChannelId),
    /// The other calls they can be sent to from there.
    Moves(UserId, ChannelId),
}

/// What a row of the menus does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Row {
    /// The computer's own, or one of those found.
    Device(Option<usize>),
    PushToTalk,
    Settings,
    Silence,
    /// Whether their camera is seen here.
    Camera,
    Call,
    Message,
    Mention,
    Members,
    /// Their microphone, for everyone.
    Mute,
    /// What they hear.
    SoundOff,
    Moves,
    To(ChannelId),
    Disconnect,
    Remove,
    /// Lets them moderate the channel, or no longer.
    Manager,
    Keep(Keep),
    EndTimeOut,
}

impl Row {
    /// Where a group of rows begins that another goes before.
    const fn group(self) -> u8 {
        match self {
            Self::Device(_) => 0,
            Self::Silence
            | Self::Camera
            | Self::Call
            | Self::Message
            | Self::Mention
            | Self::Members => 1,
            Self::PushToTalk | Self::Settings => 2,
            Self::Mute | Self::SoundOff | Self::Moves | Self::To(_) | Self::Disconnect => 3,
            Self::Remove | Self::Manager | Self::Keep(_) | Self::EndTimeOut => 4,
        }
    }

    const fn danger(self) -> bool {
        match self {
            Self::Disconnect | Self::Remove => true,
            Self::Keep(step) => !matches!(step, Keep::TimeOut),
            _ => false,
        }
    }
}

impl Line {
    pub(in crate::views) const fn name(self) -> &'static str {
        match self {
            Self::Microphone => "Microphone",
            Self::Speaker => "Loudspeaker",
        }
    }

    /// What the call's controls call its button.
    pub(super) const fn button(self) -> &'static str {
        match self {
            Self::Microphone => "call-dock-microphones",
            Self::Speaker => "call-dock-speakers",
        }
    }

    pub(in crate::views) fn of(self, devices: &Devices) -> &[Device] {
        match self {
            Self::Microphone => &devices.microphones,
            Self::Speaker => &devices.speakers,
        }
    }
}

impl Workspace {
    pub(in crate::views) fn device(&self, line: Line) -> Option<&SoundDevice> {
        match line {
            Line::Microphone => self.prefs.microphone(),
            Line::Speaker => self.prefs.speaker(),
        }
    }

    /// Looks what is plugged in, then runs `open` with how many choices there are, the
    /// computer's own first, and which is taken.
    pub(in crate::views) fn look_for_devices(
        &mut self,
        line: Line,
        open: impl FnOnce(&mut Self, (usize, usize), &mut Window, &mut Context<Self>) + 'static,
        window: &Window,
        cx: &Context<Self>,
    ) {
        let found = (self.calls.sound.devices)();
        self.calls.looking = Some(cx.spawn_in(window, async move |this, cx| {
            let found = found.await.ok().flatten();
            // The window may be gone.
            let _ = this.update_in(cx, |this, window, cx| {
                let Some(found) = found else {
                    return this.show_toast("This computer has no sound device", cx);
                };
                let chosen = this.device(line).map(|device| &device.id);
                let mut listed = line.of(&found).iter();
                let at = chosen.and_then(|id| listed.position(|device| device.id == *id));
                let count = line.of(&found).len() + 1;
                this.calls.found = found;
                open(this, (count, at.map_or(0, |at| at + 1)), window, cx);
            });
        }));
    }

    /// The name of a choice in the list of `line`, and whether it is taken.
    pub(in crate::views) fn device_row(&self, line: Line, at: Option<usize>) -> (String, bool) {
        let device = at.and_then(|at| line.of(&self.calls.found).get(at));
        let chosen = self.device(line).map(|chosen| &chosen.id);
        let name = device.map_or(COMPUTERS, |device| &device.name);
        (name.to_owned(), device.map(|device| &device.id) == chosen)
    }

    pub(in crate::views) fn pick_device(
        &mut self,
        line: Line,
        at: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        let device = at.and_then(|at| line.of(&self.calls.found).get(at));
        let device = device.map(|device| SoundDevice {
            id: device.id.clone(),
            name: device.name.clone(),
        });
        self.set_device(line, device, cx);
    }

    /// The menu of `line`, at its button in the call's controls.
    pub(super) fn open_device_menu(&mut self, line: Line, window: &Window, cx: &mut Context<Self>) {
        let open = move |this: &mut Self,
                         (_, at): (usize, usize),
                         window: &mut Window,
                         cx: &mut Context<Self>| {
            let now = this.prefs.calls().volume;
            this.calls.level = (line == Line::Speaker).then(|| {
                let set = |this: &mut Self, percent, cx: &mut Context<Self>| {
                    this.change_calls(|calls| calls.volume = percent, cx);
                };
                Level::new((now, LOUDEST, 5), 100, set, cx)
            });
            let place = spots::named(line.button()).unwrap_or_default();
            this.open_call_menu(Which::Device(line), place, at, window, cx);
        };
        self.look_for_devices(line, open, window, cx);
    }

    /// What can be done with `user` in `channel`, and in its call.
    pub(in crate::views) fn open_talker_menu(
        &mut self,
        user: UserId,
        channel: ChannelId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let heard = self.is_heard(user, channel);
        let now = self.prefs.calls().percent(user);
        self.calls.level = heard.then(|| {
            let set = move |this: &mut Self, percent, cx: &mut Context<Self>| {
                this.change_calls(|calls| calls.set_percent(user, percent), cx);
            };
            Level::new((now, LOUDEST, 5), 100, set, cx)
        });
        // By a key, it opens at their tile.
        let place = spots::pressed(window).or_else(|| spots::named(&tile::id(user)));
        let place = place.unwrap_or_default();
        self.open_call_menu(Which::Person(user, channel), place, 0, window, cx);
    }

    /// Whether there is a call in `channel` that `user` can be heard in.
    fn is_heard(&self, user: UserId, channel: ChannelId) -> bool {
        let model = self.engine.model();
        user != model.me() && model.channel(channel).is_some_and(|row| row.voice)
    }

    /// Whether `user` shows their camera in the call of `channel` that this person is in.
    fn shows_camera(&self, user: UserId, channel: ChannelId) -> bool {
        let here = self.calls.current.as_ref();
        let here = here.filter(|call| call.channel == channel);
        here.is_some_and(|call| call.state.shown.contains(&camera(user)))
    }

    fn call_rows(&self, which: Which) -> Vec<Row> {
        match which {
            Which::Device(line) => {
                let found = 0..line.of(&self.calls.found).len();
                let mut rows = vec![Row::Device(None)];
                rows.extend(found.map(|at| Row::Device(Some(at))));
                if line == Line::Microphone {
                    rows.push(Row::PushToTalk);
                }
                rows.push(Row::Settings);
                rows
            }
            Which::Person(user, channel) => {
                let other = user != self.engine.model().me();
                let offers = [
                    (Row::Silence, self.is_heard(user, channel)),
                    (Row::Camera, self.shows_camera(user, channel)),
                    // Who is in this call together talks already.
                    (Row::Call, !self.is_calling(channel) && self.may_call(user)),
                    (Row::Message, other && self.may_message(user)),
                    (Row::Mention, other && self.may_write_in(channel)),
                    (Row::Members, self.may_open(Section::Members)),
                ];
                let offers = offers.into_iter().filter(|(_, offered)| *offered);
                let offers = offers.map(|(row, _)| row);
                offers.chain(self.keep_rows(user, channel)).collect()
            }
            Which::Moves(user, channel) => {
                self.moves(user, channel).into_iter().map(Row::To).collect()
            }
        }
    }

    /// What this person may do to `user` as a moderator of `channel` or of the workspace.
    fn keep_rows(&self, user: UserId, channel: ChannelId) -> Vec<Row> {
        let model = self.engine.model();
        let powers = model.powers(Some(channel), user);
        let inside = model.channel_members(channel).contains(&user);
        let quiet = model.time_out(user).is_some();
        let calls = powers.call && model.in_voice(channel).contains(&user);
        let names = inside && names_manager(&model, user, channel);
        drop(model);
        let moves = calls && !self.moves(user, channel).is_empty();
        let time_out = if quiet {
            Row::EndTimeOut
        } else {
            Row::Keep(Keep::TimeOut)
        };
        let offers = [
            (Row::Mute, calls),
            (Row::SoundOff, calls),
            (Row::Moves, moves),
            (Row::Disconnect, calls),
            (Row::Manager, names),
            (time_out, powers.time_out),
            (Row::Remove, powers.remove && inside),
            (Row::Keep(Keep::BanFromChannel(channel)), powers.ban),
            (Row::Keep(Keep::Suspend), powers.suspend),
            (Row::Keep(Keep::BanFromWorkspace), powers.ban_workspace),
        ];
        let offers = offers.into_iter().filter(|(_, offered)| *offered);
        offers.map(|(row, _)| row).collect()
    }

    /// The other voice channels `user` may join, as far as is known here.
    pub(super) fn moves(&self, user: UserId, from: ChannelId) -> Vec<ChannelId> {
        let model = self.engine.model();
        let guest = (model.member(user))
            .and_then(|member| model.role(member.role_id?))
            .is_none_or(|role| role.kind.guest());
        let channels = model.channels().into_iter();
        let channels = channels.filter(|channel| channel.voice && channel.id != from);
        channels
            .filter(|channel| {
                (channel.kind == ChannelKind::Public && !guest)
                    || model.channel_members(channel.id).contains(&user)
            })
            .map(|channel| channel.id)
            .collect()
    }

    /// Asks the server to do something to `user` in the call of `channel`.
    pub(super) fn moderate(
        &self,
        user: UserId,
        channel: ChannelId,
        action: CallAction,
        cx: &Context<Self>,
    ) {
        let answer = self.engine.ask(async move |auth, token, workspace| {
            let ask = ModerateCall {
                workspace,
                channel,
                user,
                action,
            };
            auth.moderate_call(&token, ask).await
        });
        let asked = cx.spawn(async move |this, cx| {
            let answer = answer.await;
            // The window may be gone; what was asked is done all the same.
            let _ = this.update(cx, |this, cx| {
                let why = match answer {
                    Ok(Ok(())) => return,
                    Ok(Err(AuthError::Server(403))) => "You may not do that to them",
                    Ok(Err(AuthError::Server(404))) => "They are not in the call any more",
                    Ok(Err(AuthError::Server(409))) => "That call is full",
                    Ok(Err(AuthError::Server(_))) => "Calls do not work right now",
                    _ => "You\u{2019}re offline. Nothing was changed.",
                };
                this.show_toast(why, cx);
            });
        });
        asked.detach();
    }

    /// Whether a moderator took the microphone of `user` in the call of `channel`, and the sound.
    fn taken(&self, user: UserId, channel: ChannelId) -> (bool, bool) {
        let model = self.engine.model();
        let call = model.in_call(user).filter(|call| call.channel == channel);
        call.map_or((false, false), |call| {
            (call.muted_by.is_some(), call.sound_off_by.is_some())
        })
    }

    /// Does what a row about keeping order says.
    fn keep_order(
        &mut self,
        row: Row,
        (user, channel): (UserId, ChannelId),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (muted, sound_off) = self.taken(user, channel);
        let action = match row {
            Row::Mute => CallAction::Mute { on: !muted },
            Row::SoundOff => CallAction::SoundOff { on: !sound_off },
            Row::To(to) => CallAction::Move { to },
            Row::Disconnect => return self.ask_to_cut_off(user, channel, window, cx),
            Row::Remove => return self.ask_to_remove(channel, user, window, cx),
            Row::Manager => return self.turn_manager(user, channel, cx),
            Row::Keep(step) => return self.open_moderation(step, user, window, cx),
            Row::EndTimeOut => return self.lift(Keep::TimeOut, user, cx),
            _ => return,
        };
        self.moderate(user, channel, action, cx);
    }

    fn ask_to_cut_off(
        &mut self,
        user: UserId,
        channel: ChannelId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = {
            let model = self.engine.model();
            model.member(user).map(|member| member.name.clone())
        };
        let Some(name) = name else {
            return;
        };
        let question = Question {
            title: format!("Take {name} out of the call?"),
            text: "Their call ends at once. They can join again.".to_owned(),
            verb: "Take out",
            icon: Icon::HangUp,
        };
        let yes = move |this: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
            this.moderate(user, channel, CallAction::Disconnect, cx);
        };
        confirm::ask(question, yes, window, cx);
    }

    fn is_manager(&self, user: UserId, channel: ChannelId) -> bool {
        let model = self.engine.model();
        model.channel_managers(channel).contains(&user)
    }

    fn turn_manager(&mut self, user: UserId, channel: ChannelId, cx: &mut Context<Self>) {
        let on = !self.is_manager(user, channel);
        let name = self.person_name(user);
        let op = Op::SetChannelManager { channel, user, on };
        if let Some(step) = self.edit(vec![op], cx) {
            let said = if on {
                format!("{name} moderates this channel now")
            } else {
                format!("{name} no longer moderates this channel")
            };
            self.show_undo(said, step, cx);
        }
    }

    /// How many rows the menu has.
    pub(in crate::views) fn call_menu_len(&self, which: Which) -> usize {
        self.call_rows(which).len()
    }

    fn pick_call_row(
        &mut self,
        which: Which,
        row: Row,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let place = self.chat.as_ref().map(|chat| chat.menu_at);
        self.close_chat_popup(window, cx);
        match (row, which) {
            (Row::Moves, Which::Person(user, channel)) => {
                let moves = Which::Moves(user, channel);
                self.open_call_menu(moves, place.unwrap_or_default(), 0, window, cx);
            }
            (Row::Device(at), Which::Device(line)) => self.pick_device(line, at, cx),
            (Row::PushToTalk, _) => {
                self.change_calls(|calls| calls.push_to_talk = !calls.push_to_talk, cx);
            }
            (Row::Settings, _) => {
                self.open_people(window, cx);
                self.show_section(Section::Voice, window, cx);
            }
            (Row::Silence, Which::Person(user, _)) => {
                self.change_calls(|calls| calls.set_muted(user, !calls.muted(user)), cx);
            }
            (Row::Camera, Which::Person(user, _)) => self.hide_film(camera(user), cx),
            (Row::Call, Which::Person(user, _)) => self.call_person(user, window, cx),
            (Row::Message, Which::Person(user, _)) => self.message_person(user, window, cx),
            (Row::Mention, Which::Person(user, channel)) => {
                self.open_voice_chat(channel, window, cx);
                self.mention_in(channel, user, window, cx);
            }
            (Row::Members, Which::Person(user, _)) => {
                self.open_people(window, cx);
                self.show_member(user, window, cx);
            }
            (_, Which::Person(user, channel) | Which::Moves(user, channel)) => {
                self.keep_order(row, (user, channel), window, cx);
            }
            // A row stands only in its own menu.
            _ => {}
        }
        cx.notify();
    }

    fn call_row(&self, which: Which, row: Row) -> (Text, bool) {
        let named = |name: &str, icon| Text {
            name: name.to_owned(),
            mark: Mark::Icon(icon),
            ..Text::default()
        };
        match (row, which) {
            (Row::Device(at), Which::Device(line)) => {
                let (name, on) = self.device_row(line, at);
                let text = Text {
                    name,
                    ..Text::default()
                };
                (text, on)
            }
            (Row::Silence, Which::Person(user, _)) => {
                let on = self.prefs.calls().muted(user);
                (named("Mute for me", Icon::SpeakerOff), on)
            }
            (Row::Camera, Which::Person(user, _)) => {
                let on = self.calls.films.hidden.contains(&camera(user));
                (named("Hide their camera", Icon::CameraOff), on)
            }
            (Row::Mute, Which::Person(user, channel)) => {
                let (muted, _) = self.taken(user, channel);
                (named("Mute for everyone", Icon::MicrophoneOff), muted)
            }
            (Row::SoundOff, Which::Person(user, channel)) => {
                let (_, sound_off) = self.taken(user, channel);
                (
                    named("Turn their sound off", Icon::HeadphonesOff),
                    sound_off,
                )
            }
            (Row::To(to), _) => {
                let count = self.engine.model().in_voice(to).len();
                let text = Text {
                    hint: if count > 0 {
                        count.to_string()
                    } else {
                        String::new()
                    },
                    ..named(&bar::name(self, to), Icon::Voice)
                };
                (text, false)
            }
            (Row::Manager, Which::Person(user, channel)) => {
                let on = self.is_manager(user, channel);
                (named("Moderates this channel", Icon::NavRoles), on)
            }
            (
                Row::Device(_)
                | Row::Silence
                | Row::Camera
                | Row::Mute
                | Row::SoundOff
                | Row::Manager,
                _,
            ) => (Text::default(), false),
            (Row::Moves, _) => (named("Move to\u{2026}", Icon::ArrowRight), false),
            (Row::Disconnect, _) => (named("Take out of the call", Icon::HangUp), false),
            (Row::Remove, _) => (named("Take out of the channel", Icon::Remove), false),
            (Row::EndTimeOut, _) => (named("End the time out", Icon::Check), false),
            (Row::Keep(step), _) => {
                let (name, icon) = step.offer();
                (named(name, icon), false)
            }
            (Row::PushToTalk, _) => {
                let on = self.prefs.calls().push_to_talk;
                (named("Push to talk", Icon::Microphone), on)
            }
            (Row::Settings, _) => (named("Voice and sounds\u{2026}", Icon::Settings), false),
            (Row::Call, _) => (named("Call", Icon::Phone), false),
            (Row::Message, _) => (named("Message", Icon::Chat), false),
            (Row::Mention, _) => (named("Mention", Icon::KindMention), false),
            (Row::Members, _) => (named("Show in Members", Icon::User), false),
        }
    }
}

/// Whether this person may let `user` moderate `channel`. Whoever made it does so anyway.
const fn camera(who: UserId) -> Film {
    Film {
        who,
        show: Show::Camera,
    }
}

fn names_manager(model: &client::Model, user: UserId, channel: ChannelId) -> bool {
    let stands = (model.actor(None))
        .zip(model.room(channel))
        .zip(model.channel(channel));
    let ((actor, room), row) = match stands {
        Some(stands) if user != stands.0.0.user => stands,
        _ => return false,
    };
    let role = model
        .member(user)
        .and_then(|member| model.role(member.role_id?));
    row.creator != Some(user)
        && role.is_some_and(|role| can_name_manager(&actor, room, row.creator, role.kind))
}

/// The open menu, its slider first.
pub(in crate::views) fn panel(
    this: &Workspace,
    which: Which,
    rows: &[FocusHandle],
    page: &PageColors,
    step: Step,
    cx: &mut Context<Workspace>,
) -> (f32, Stateful<Div>) {
    let (title, width) = match which {
        Which::Device(line) => (line.name().to_owned(), DEVICES),
        Which::Person(user, _) => (this.person_name(user), PERSON),
        Which::Moves(user, _) => (format!("Move {} to", this.person_name(user)), PERSON),
    };
    let level = this.calls.level.as_ref().map(|level| {
        let level = level.draw("call-volume", "Volume", "%", page, cx);
        div().px(px(9.)).pb(px(6.)).child(level.w_full())
    });
    let offered = this.call_rows(which);
    let before = iter::once(None).chain(offered.clone().into_iter().map(Some));
    let rows: Vec<_> = (offered.into_iter().zip(before).zip(rows).enumerate())
        .map(|(at, ((row, before), focus))| {
            let parts = before.is_some_and(|before| before.group() != row.group());
            let (mut text, on) = this.call_row(which, row);
            text.danger = row.danger();
            let pick = cx.listener(move |this, _: &ClickEvent, window, cx| {
                cx.stop_propagation();
                this.pick_call_row(which, row, window, cx);
            });
            let line = div().my(px(5.)).h(px(1.)).bg(page.b1);
            let item = menu::item(format!("call-menu-{at}"), Some(focus), text, on, page);
            div()
                .when(parts, |it| it.child(line))
                .child(item.on_click(pick))
        })
        .collect();
    let panel = menu::panel(title, width, page, step, cx)
        .children(level)
        .children(rows);
    (width, panel)
}
