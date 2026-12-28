//! The menus of a call: a device with how loud it is, and what can be done with a person in it.
use client::{LOUDEST, SoundDevice};
use domain::{ChannelId, UserId};
use gpui_kit::{ClickEvent, Div, FocusHandle, Stateful, Window, div, prelude::*};
use voice::{Device, Devices};

use super::{super::Workspace, Line};
use crate::{
    icons::Icon,
    scale::px,
    spots,
    ui::{level::Level, tokens::PageColors},
    views::{
        menu::{self, Mark, Step, Text},
        people::Section,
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
}

/// What a row of the menus does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Row {
    /// The computer's own, or one of those found.
    Device(Option<usize>),
    PushToTalk,
    Settings,
    Silence,
    Message,
    Mention,
    Members,
}

impl Line {
    pub(in crate::views) const fn name(self) -> &'static str {
        match self {
            Self::Microphone => "Microphone",
            Self::Speaker => "Loudspeaker",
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

    pub(super) fn open_device_menu(&mut self, line: Line, window: &Window, cx: &mut Context<Self>) {
        // By the time they are found the press may be forgotten.
        let place = spots::pressed(window).unwrap_or_default();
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
            this.open_call_menu(Which::Device(line), place, at, window, cx);
        };
        self.look_for_devices(line, open, window, cx);
    }

    /// What can be done with `user`, who is in the call of `channel`.
    pub(in crate::views) fn open_talker_menu(
        &mut self,
        user: UserId,
        channel: ChannelId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let me = self.engine.model().me();
        let now = self.prefs.calls().percent(user);
        self.calls.level = (user != me).then(|| {
            let set = move |this: &mut Self, percent, cx: &mut Context<Self>| {
                this.change_calls(|calls| calls.set_percent(user, percent), cx);
            };
            Level::new((now, LOUDEST, 5), 100, set, cx)
        });
        let place = spots::pressed(window).unwrap_or_default();
        self.open_call_menu(Which::Person(user, channel), place, 0, window, cx);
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
                    (Row::Silence, other),
                    (Row::Message, other && self.may_message(user)),
                    (Row::Mention, other && self.may_write_in(channel)),
                    (Row::Members, self.may_open(Section::Members)),
                ];
                let offers = offers.into_iter().filter(|(_, offered)| *offered);
                offers.map(|(row, _)| row).collect()
            }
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
        self.close_chat_popup(window, cx);
        match (row, which) {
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
            (Row::Message, Which::Person(user, _)) => self.message_person(user, window, cx),
            (Row::Mention, Which::Person(user, channel)) => {
                self.open_voice_chat(channel, window, cx);
                self.mention_in(channel, user, window, cx);
            }
            (Row::Members, Which::Person(user, _)) => {
                self.open_people(window, cx);
                self.show_member(user, window, cx);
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
            (Row::Device(_) | Row::Silence, _) => (Text::default(), false),
            (Row::PushToTalk, _) => {
                let on = self.prefs.calls().push_to_talk;
                (named("Push to talk", Icon::Microphone), on)
            }
            (Row::Settings, _) => (named("Voice and sounds\u{2026}", Icon::Settings), false),
            (Row::Message, _) => (named("Message", Icon::Chat), false),
            (Row::Mention, _) => (named("Mention", Icon::KindMention), false),
            (Row::Members, _) => (named("Show in Members", Icon::User), false),
        }
    }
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
    };
    let level = this.calls.level.as_ref().map(|level| {
        let level = level.draw("call-volume", "Volume", "%", page, cx);
        div().px(px(9.)).pb(px(6.)).child(level.w_full())
    });
    let mut devices = true;
    let rows: Vec<_> = (this.call_rows(which).into_iter().zip(rows).enumerate())
        .map(|(at, (row, focus))| {
            let parts = devices && at > 0 && !matches!(row, Row::Device(_));
            devices &= matches!(row, Row::Device(_));
            let (text, on) = this.call_row(which, row);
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
