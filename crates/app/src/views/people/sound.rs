//! Preferences' part for calls: the microphone, the loudspeaker, and a test of the microphone.
use client::SoundDevice;
use gpui_kit::{ClickEvent, Div, Role, SharedString, Stateful, Window, div, prelude::*, relative};
use voice::{Device, Devices, Heard};

use super::{
    super::{
        Workspace,
        call::{Line, NO_MICROPHONE, REFUSED},
        menu::{self, Side, Text},
    },
    Open, WALK, kit, menu_rows, with_menu,
};
use crate::{
    icons::Icon,
    scale::px,
    ui::{self, tokens::PageColors},
};

const COMPUTERS: &str = "Computer\u{2019}s default";

impl Line {
    const fn id(self) -> &'static str {
        match self {
            Self::Microphone => "microphone",
            Self::Speaker => "speaker",
        }
    }

    const fn name(self) -> &'static str {
        match self {
            Self::Microphone => "Microphone",
            Self::Speaker => "Loudspeaker",
        }
    }

    fn of(self, devices: &Devices) -> &[Device] {
        match self {
            Self::Microphone => &devices.microphones,
            Self::Speaker => &devices.speakers,
        }
    }
}

impl Workspace {
    fn device(&self, line: Line) -> Option<&SoundDevice> {
        match line {
            Line::Microphone => self.prefs.microphone(),
            Line::Speaker => self.prefs.speaker(),
        }
    }

    /// Looks what is plugged in, then opens the list of it.
    fn open_devices(&mut self, line: Line, window: &Window, cx: &mut Context<Self>) {
        let found = self.calls.devices();
        let Some(people) = &mut self.people else {
            return;
        };
        people.looking = Some(cx.spawn_in(window, async move |this, cx| {
            let found = found.await.ok().flatten();
            // The window may be gone.
            let _ = this.update_in(cx, |this, window, cx| {
                let Some(found) = found else {
                    return this.show_toast("This computer has no sound device", cx);
                };
                let chosen = this.device(line).map(|device| device.id.clone());
                let mut listed = line.of(&found).iter();
                let at = chosen.and_then(|id| listed.position(|device| device.id == id));
                let count = line.of(&found).len() + 1;
                if let Some(people) = &mut this.people {
                    people.sound = found;
                }
                let at = at.map_or(0, |at| at + 1);
                this.open_people_menu(Open::Sound(line), (count, at), window, cx);
            });
        }));
    }
}

/// `None` where the server offers no calls.
pub(super) fn part(
    this: &Workspace,
    page: &PageColors,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> Option<Div> {
    if !this.engine.model().voice_offered() {
        return None;
    }
    let line = "What others hear you with in a call";
    let microphone = kit::setting(Line::Microphone.name(), line, true, page);
    let microphone = microphone.child(select(this, Line::Microphone, page, window, cx));
    let line = "Where you hear them";
    let speaker = kit::setting(Line::Speaker.name(), line, false, page);
    let speaker = speaker.child(select(this, Line::Speaker, page, window, cx));
    let card = kit::card(page)
        .child(microphone)
        .child(speaker)
        .child(test(this, page, cx));
    Some(kit::part("Voice", card))
}

fn select(
    this: &Workspace,
    line: Line,
    page: &PageColors,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> Div {
    let chosen = this.device(line);
    let value = chosen.map_or(COMPUTERS, |device| &device.name).to_owned();
    let open = move |this: &mut Workspace, window: &mut Window, cx: &mut Context<_>| {
        this.open_devices(line, window, cx);
    };
    let label = format!("{}, {value}. Change", line.name());
    let button = kit::button(line.id(), label, page, open, cx)
        .h(px(34.))
        .max_w(px(250.))
        .child(div().min_w_0().truncate().child(value))
        .child(ui::icon(Icon::ChevronDown, 12., page.mu));
    let kind = Open::Sound(line);
    with_menu(this, (kind, Side::Right), button, window, cx, |rows, cx| {
        let none = Devices::default();
        let found = this.people.as_ref().map_or(&none, |people| &people.sound);
        let devices = line.of(found).iter().map(Some);
        let choices = std::iter::once(None).chain(devices).zip(rows).enumerate();
        let items: Vec<_> = choices
            .map(|(at, (device, focus))| {
                let text = Text {
                    name: device.map_or(COMPUTERS, |device| &device.name).to_owned(),
                    ..Text::default()
                };
                let picked = device.map(|device| SoundDevice {
                    id: device.id.clone(),
                    name: device.name.clone(),
                });
                let on = picked.as_ref().map(|device| &device.id) == chosen.map(|now| &now.id);
                let pick = cx.listener(move |this, _: &ClickEvent, window, cx| {
                    cx.stop_propagation();
                    this.close_people_popup(window, cx);
                    this.set_device(line, picked.clone(), cx);
                });
                let id = SharedString::from(format!("{}-{at}", line.id()));
                menu::item(id, Some(focus), text, on, page).on_click(pick)
            })
            .collect();
        let rows = menu_rows("sound-devices", items);
        menu::panel(line.name(), 300., page, WALK, cx).child(rows)
    })
}

/// How loud the microphone is, or why it is not heard.
fn test(this: &Workspace, page: &PageColors, cx: &mut Context<Workspace>) -> Div {
    let heard = this.calls.heard();
    let line = "Speak and watch the bar. Nobody else hears it.";
    let label = if heard.is_some() {
        "Stop the test"
    } else {
        "Test the microphone"
    };
    let press = |this: &mut Workspace, _: &mut Window, cx: &mut Context<_>| this.toggle_test(cx);
    let button = kit::button("microphone-test", label, page, press, cx)
        .h(px(34.))
        .child(if heard.is_some() { "Stop" } else { "Test" });
    let below = heard.map(|heard| match heard {
        Heard::Starting => meter(0., page).into_any_element(),
        Heard::Level(level) => meter(level, page).into_any_element(),
        Heard::Missing => trouble(NO_MICROPHONE, page).into_any_element(),
        Heard::Refused => trouble(REFUSED, page).into_any_element(),
    });
    div()
        .child(kit::setting("Microphone test", line, false, page).child(button))
        .children(below.map(|below| div().px(px(16.)).pb(px(14.)).child(below)))
}

fn meter(level: f32, page: &PageColors) -> Stateful<Div> {
    // Speech is a small part of the loudest there is; the root spreads it over the bar.
    let share = level.clamp(0., 1.).sqrt();
    div()
        .id("microphone-level")
        .role(Role::ProgressIndicator)
        .aria_label(format!("Loudness, {:.0}%", share * 100.))
        .h(px(6.))
        .rounded(px(3.))
        .bg(page.track)
        .overflow_hidden()
        .child(
            div()
                .h_full()
                .w(relative(share))
                .rounded(px(3.))
                .bg(page.ok_fg),
        )
}

fn trouble(text: &'static str, page: &PageColors) -> Stateful<Div> {
    div()
        .id("microphone-trouble")
        .role(Role::Alert)
        .aria_label(text)
        .text_size(px(12.5))
        .text_color(page.bad_fg)
        .child(text)
}
