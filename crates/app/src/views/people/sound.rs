//! Settings' Voice and sounds: the devices of calls, a test of the microphone, the talk key, and
//! what Loomis sounds like.
use client::{CallPrefs, LOUDEST, SoundDevice};
use gpui_kit::{
    ClickEvent, Div, Keystroke, Role, SharedString, Stateful, Window, div, prelude::*, relative,
};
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
    keys,
    scale::px,
    sound::Sound,
    theme::Palette,
    ui::{self, level::Level, tokens::PageColors},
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

/// Its sliders, which know where they are held.
pub(super) struct Levels {
    calls: Level,
    sounds: Level,
    release: Level,
}

impl Levels {
    pub(super) fn new(now: &CallPrefs, cx: &mut Context<Workspace>) -> Self {
        let usual = CallPrefs::default();
        Self {
            calls: Level::new(
                (now.volume, LOUDEST, 5),
                usual.volume,
                |this: &mut Workspace, percent, cx| {
                    this.change_calls(|calls| calls.volume = percent, cx);
                },
                cx,
            ),
            sounds: Level::new(
                (now.sounds.into(), 100, 5),
                usual.sounds.into(),
                |this: &mut Workspace, percent, cx| {
                    let percent = u8::try_from(percent).unwrap_or(100);
                    this.change_calls(|calls| calls.sounds = percent, cx);
                },
                cx,
            ),
            release: Level::new(
                (now.release_ms, 1000, 50),
                usual.release_ms,
                |this: &mut Workspace, ms, cx| {
                    this.change_calls(|calls| calls.release_ms = ms, cx);
                },
                cx,
            ),
        }
    }
}

/// What the page is called: without calls only sounds are left of it.
pub(super) const fn title(calls: bool) -> &'static str {
    if calls { "Voice and sounds" } else { "Sounds" }
}

/// Calls, where the server offers them, and what Loomis sounds like.
pub(super) fn voice(
    this: &Workspace,
    p: &Palette,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> Div {
    let offered = this.engine.model().voice_offered();
    let line = if offered {
        "How you are heard in calls and what you hear, on this computer."
    } else {
        "What you hear from Loomis on this computer."
    };
    let sounds = kit::paged(p, |page| sounds(this, offered, page, cx));
    let left = if offered {
        kit::paged(p, |page| {
            vec![devices(this, page, window, cx), talk(this, page, cx)]
        })
    } else {
        Vec::new()
    };
    kit::section(title(offered), line, None, p).child(kit::columns(left, [sounds]))
}

fn devices(
    this: &Workspace,
    page: &PageColors,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> Div {
    let line = "What others hear you with in a call";
    let microphone = kit::setting(Line::Microphone.name(), line, true, page);
    let microphone = microphone.child(select(this, Line::Microphone, page, window, cx));
    let line = "Where you hear calls and sounds";
    let speaker = kit::setting(Line::Speaker.name(), line, false, page);
    let speaker = speaker.child(select(this, Line::Speaker, page, window, cx));
    let name = "Loudness of calls";
    let line = "Everybody together. One person alone: right-click them in the call.";
    let loud = kit::setting(name, line, false, page);
    let levels = this.people.as_ref().map(|people| &people.levels);
    let loud = loud.children(levels.map(|it| it.calls.draw("call-loudness", name, "%", page, cx)));
    let card = kit::card(page)
        .child(microphone)
        .child(test(this, page, cx))
        .child(speaker)
        .child(loud);
    kit::part("Calls", card)
}

/// Heard all the time, or while a key is held.
fn talk(this: &Workspace, page: &PageColors, cx: &mut Context<Workspace>) -> Div {
    let set = this.prefs.calls();
    let on = set.push_to_talk;
    let (name, line) = (
        "Push to talk",
        "Others hear you only while you hold a key, also while another program is in front",
    );
    let press = |this: &mut Workspace, _: &mut Window, cx: &mut Context<_>| {
        this.change_calls(|calls| calls.push_to_talk = !calls.push_to_talk, cx);
    };
    let row = kit::setting(name, line, true, page);
    let row = row.child(kit::switch("push-to-talk", name, on, page, press, cx));
    let card = kit::card(page).child(row);
    if !on {
        return kit::part("Talking", card);
    }
    let waits = this
        .people
        .as_ref()
        .is_some_and(|it| it.recording.is_some());
    let shown = keys::label(&set.talk_key);
    let (text, label) = if waits {
        (
            "Press a key\u{2026}".to_owned(),
            "Press the new talk key, or Escape".to_owned(),
        )
    } else {
        (shown.clone(), format!("Talk key, {shown}. Change"))
    };
    let press = |this: &mut Workspace, _: &mut Window, cx: &mut Context<_>| this.record_key(cx);
    let button = kit::button("talk-key", label, page, press, cx)
        .h(px(34.))
        .when(waits, |button| button.border_color(page.acc_fill))
        .child(text);
    let line = "A function key, or a key with two of Ctrl, Alt and Shift. \
                During a call no other program gets it.";
    let key = kit::setting("Talk key", keys::hint(line), false, page).child(button);
    let name = "Stay open after";
    let line = "How long you are still heard once you let go, so that no word is cut";
    let after = kit::setting(name, line, false, page);
    let levels = this.people.as_ref().map(|people| &people.levels);
    let after =
        after.children(levels.map(|it| it.release.draw("talk-after", name, "ms", page, cx)));
    kit::part("Talking", card.child(key).child(after))
}

impl Workspace {
    /// The next key pressed becomes the talk key; Escape leaves it as it was.
    fn record_key(&mut self, cx: &mut Context<Self>) {
        let this = cx.weak_entity();
        let wait = cx.intercept_keystrokes(move |event, _, cx| {
            cx.stop_propagation();
            // The page may be gone, and this with it.
            let _ = this.update(cx, |this, cx| this.recorded(&event.keystroke, cx));
        });
        if let Some(people) = &mut self.people {
            let waits = people.recording.is_some();
            people.recording = (!waits).then_some(wait);
        }
        cx.notify();
    }

    fn recorded(&mut self, pressed: &Keystroke, cx: &mut Context<Self>) {
        let keys = match keys::talk::written(pressed) {
            None => return,
            Some(keys) if keys == "escape" => None,
            Some(keys) => match keys::talk::refusal(&keys) {
                Some(why) => return self.show_toast(why, cx),
                None => Some(keys),
            },
        };
        if let Some(people) = &mut self.people {
            people.recording = None;
        }
        if let Some(keys) = keys {
            self.change_calls(|calls| calls.talk_key = keys, cx);
        }
        cx.notify();
    }
}

/// Every sound of Loomis, to hear it and to turn it off.
fn sounds(this: &Workspace, calls: bool, page: &PageColors, cx: &mut Context<Workspace>) -> Div {
    let name = "Loudness of sounds";
    let row = kit::setting(name, "At 0 % Loomis is silent", true, page);
    let levels = this.people.as_ref().map(|people| &people.levels);
    let row = row.children(levels.map(|it| it.sounds.draw("sound-loudness", name, "%", page, cx)));
    let silent = &this.prefs.calls().silent;
    let listed = Sound::ALL.iter().filter(|sound| calls || !sound.of_calls());
    let rows: Vec<_> = listed
        .map(|&sound| sound_row(sound, !silent.contains(sound.id()), page, cx))
        .collect();
    kit::part("Sounds", kit::card(page).child(row).children(rows))
}

fn sound_row(sound: Sound, on: bool, page: &PageColors, cx: &mut Context<Workspace>) -> Div {
    let (id, name) = (sound.id(), sound.text());
    let play = move |this: &mut Workspace, _: &mut Window, _: &mut Context<_>| {
        this.play_sound(sound);
    };
    let play = kit::button(
        format!("play-{id}"),
        format!("Play: {name}"),
        page,
        play,
        cx,
    )
    .size(px(30.))
    .p_0()
    .child(ui::icon(Icon::Play, 13., page.mu));
    let turn = move |this: &mut Workspace, _: &mut Window, cx: &mut Context<_>| {
        this.change_calls(
            |calls| {
                if !calls.silent.remove(id) {
                    calls.silent.insert(id.to_owned());
                }
            },
            cx,
        );
    };
    div()
        .h(px(46.))
        .px(px(16.))
        .border_t_1()
        .border_color(page.b1)
        .flex()
        .items_center()
        .gap(px(14.))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(13.5))
                .text_color(if on { page.tx } else { page.mu })
                .child(name),
        )
        .child(play)
        .child(kit::switch(format!("sound-{id}"), name, on, page, turn, cx))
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
