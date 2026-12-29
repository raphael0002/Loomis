//! Spoken messages: recording one, sending it, and hearing those of others.
use crate::ui::Clickable as _;
use std::{
    cell::Cell,
    collections::{HashMap, VecDeque},
    rc::Rc,
    sync::Arc,
    time::Duration,
};

use client::{FilePart, FileSource, NewFile};
use domain::{
    AttachmentId, VOICE_NOTE_MIN_MS, VOICE_NOTE_NAME, VOICE_NOTE_RATE, voice_bars, voice_hastened,
    voice_note_ms, voice_note_samples, voice_note_wav,
};
use gpui_kit::{
    AnyElement, Bounds, Context, Div, FontWeight, KeyDownEvent, MouseButton, MouseDownEvent,
    Pixels, Rgba, Role, SharedString, Stateful, Task, Window, canvas, component::Disableable as _,
    div, prelude::*,
};
use protocol::{AttachTo, Op, VoiceNote};
use uuid::Uuid;

use super::{Place, Side, Workspace, message_id, side_of, tool};
use crate::{
    icons::Icon,
    scale::px,
    sound::{Recorder, Recording, Speaking},
    theme::Palette,
    ui::{
        self,
        tokens::{self, PageColors},
    },
    views::confirm::{self, Question},
};

/// How often a recording is looked at, and its samples in that time.
const LOOK: Duration = Duration::from_millis(100);
const LOOK_SAMPLES: usize = VOICE_NOTE_RATE as usize / 10;
/// How often what plays moves.
const MOVES: Duration = Duration::from_millis(40);
/// Bars of a recording that runs.
const LIVE_BARS: usize = 60;
/// A recording longer than this is not thrown away without asking.
const ASKS_ABOVE_MS: u32 = 10_000;
/// What an arrow key moves by.
const STEP_MS: u32 = 5000;
/// In percent.
const SPEEDS: [u16; 3] = [100, 150, 200];

pub(super) struct Voice {
    talk: Option<Talk>,
    heard: Option<Heard>,
    /// What was heard last, ready to be heard again.
    kept: Option<(AttachmentId, Rc<Vec<i16>>)>,
    /// Where someone stopped listening, in milliseconds.
    left: HashMap<AttachmentId, u32>,
    speed: u16,
}

impl Default for Voice {
    fn default() -> Self {
        Self {
            talk: None,
            heard: None,
            kept: None,
            left: HashMap::new(),
            speed: SPEEDS[0],
        }
    }
}

/// A message being spoken.
struct Talk {
    place: Place,
    state: State,
}

enum State {
    Records {
        recorder: Recorder,
        ms: u32,
        levels: VecDeque<u8>,
        _looks: Task<()>,
    },
    /// It waits to be sent or thrown away; it may have failed to go.
    Waits {
        note: Rc<Note>,
        why: Option<String>,
    },
    Goes {
        note: Rc<Note>,
        _run: Task<()>,
    },
}

struct Note {
    id: AttachmentId,
    samples: Rc<Vec<i16>>,
    voice: VoiceNote,
}

impl Note {
    fn new(samples: Vec<i16>) -> Self {
        Self {
            id: AttachmentId::from_uuid(Uuid::now_v7()),
            voice: VoiceNote {
                ms: voice_note_ms(samples.len()),
                bars: voice_bars(&samples),
            },
            samples: Rc::new(samples),
        }
    }
}

struct Heard {
    file: AttachmentId,
    /// `None` until it is here.
    speaking: Option<Speaking>,
    _run: Task<()>,
}

/// A spoken message as it is drawn.
pub(super) struct Shown {
    file: AttachmentId,
    voice: VoiceNote,
    at_ms: u32,
    plays: bool,
    loads: bool,
    speed: u16,
}

/// "0:07".
pub(super) fn clock(ms: u32) -> String {
    let seconds = ms / 1000;
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

/// The sample at `ms` of a message that is heard at `speed`.
fn sample_at(ms: u32, speed: u16) -> usize {
    let at = u64::from(ms) * u64::from(VOICE_NOTE_RATE) / 10 / u64::from(speed);
    usize::try_from(at).unwrap_or(usize::MAX)
}

fn ms_at_sample(sample: usize, speed: u16) -> u32 {
    let ms = sample as u64 * 10 * u64::from(speed) / u64::from(VOICE_NOTE_RATE);
    u32::try_from(ms).unwrap_or(u32::MAX)
}

impl Workspace {
    fn voice(&mut self) -> Option<&mut Voice> {
        self.chat.as_mut().map(|chat| &mut chat.voice)
    }

    fn talk(&mut self) -> Option<&mut Talk> {
        self.voice()?.talk.as_mut()
    }

    /// Starts recording a message for `place`.
    pub(super) fn begin_talk(&mut self, place: Place, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_write(cx) {
            return;
        }
        if self.talk().is_some() {
            return self.show_toast("Send or remove the voice message you began first", cx);
        }
        self.quiet_voice();
        let recorder = self.record();
        let looks = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(LOOK).await;
                let goes_on = this.update(cx, Self::look_at_talk);
                if !matches!(goes_on, Ok(true)) {
                    return;
                }
            }
        });
        let Some(chat) = &mut self.chat else {
            return;
        };
        chat.voice.talk = Some(Talk {
            place,
            state: State::Records {
                recorder,
                ms: 0,
                levels: VecDeque::new(),
                _looks: looks,
            },
        });
        chat.place(SEND, cx).focus(window, cx);
        cx.notify();
    }

    /// Follows the microphone; false once it is off.
    fn look_at_talk(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(place) = self.talk().map(|talk| talk.place) else {
            return false;
        };
        let here = [Side::Log, Side::Thread].map(|side| self.writing_place(side));
        // Nobody is recorded without seeing it.
        let seen = self.chat_shown() && here.contains(&Some(place));
        let Some(State::Records {
            recorder,
            ms,
            levels,
            ..
        }) = self.talk().map(|talk| &mut talk.state)
        else {
            return false;
        };
        let state = recorder.state();
        let (samples, level) = recorder.level(LOOK_SAMPLES);
        *ms = voice_note_ms(samples);
        if state == Recording::Runs {
            // The ear hears the square root of what is measured.
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "it is between 0 and 100"
            )]
            levels.push_back((level.sqrt() * 100.) as u8);
            if levels.len() > LIVE_BARS {
                levels.pop_front();
            }
        }
        cx.notify();
        if state == Recording::Refused {
            self.end_talk();
            self.show_toast(
                "Loomis cannot use the microphone. Allow it in the settings of your computer.",
                cx,
            );
            return false;
        }
        if state == Recording::Full || !seen {
            self.stop_talk(cx);
            return false;
        }
        true
    }

    fn end_talk(&mut self) {
        if let Some(voice) = self.voice() {
            voice.talk = None;
        }
    }

    /// Turns the microphone off and keeps what was said; false when nothing was recorded.
    fn stop_talk(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(voice) = self.voice() else {
            return false;
        };
        if !matches!(&voice.talk, Some(talk) if matches!(talk.state, State::Records { .. })) {
            return false;
        }
        cx.notify();
        let Some(Talk {
            place,
            state: State::Records { recorder, .. },
        }) = voice.talk.take()
        else {
            return false;
        };
        let samples = recorder.finish();
        if voice_note_ms(samples.len()) < VOICE_NOTE_MIN_MS {
            self.show_toast("Too short: nothing was sent", cx);
            return true;
        }
        voice.talk = Some(Talk {
            place,
            state: State::Waits {
                note: Rc::new(Note::new(samples)),
                why: None,
            },
        });
        true
    }

    /// Esc: turns the microphone off, or lets go of what waits. False when there is neither.
    pub(super) fn leave_talk(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.stop_talk(cx) {
            return true;
        }
        let waits = |talk: &mut Talk| matches!(talk.state, State::Waits { .. });
        let waits = self.talk().is_some_and(waits);
        if waits {
            self.discard_talk(window, cx);
        }
        waits
    }

    fn discard_talk(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ms = match self.talk().map(|talk| &talk.state) {
            Some(State::Records { ms, .. }) => *ms,
            Some(State::Waits { note, .. }) => note.voice.ms,
            _ => return,
        };
        if ms < ASKS_ABOVE_MS {
            return self.throw_away(window, cx);
        }
        self.stop_talk(cx);
        let question = Question {
            title: "Remove this voice message?".to_owned(),
            text: format!("{} that you recorded are lost.", clock(ms)),
            verb: "Remove",
            icon: Icon::Trash,
        };
        confirm::ask(question, Self::throw_away, window, cx);
    }

    fn throw_away(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let place = self.talk().map(|talk| talk.place);
        self.quiet_voice();
        self.end_talk();
        if let Some(place) = place {
            self.write_message(side_of(place), window, cx);
        }
        cx.notify();
    }

    fn send_talk(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.stop_talk(cx);
        self.quiet_voice();
        let Some(Talk { place, state }) = self.talk() else {
            return;
        };
        let (State::Waits { note, .. }, place) = (state, *place) else {
            return;
        };
        let note = Rc::clone(note);
        let file = NewFile {
            id: note.id,
            name: VOICE_NOTE_NAME.to_owned(),
            source: FileSource::Memory(Arc::from(voice_note_wav(&note.samples))),
        };
        let going = self.engine.send_file(AttachTo::Channel(place.0), file);
        let run = cx.spawn_in(window, async move |this, cx| {
            let sent = going.done.await;
            // The window may be gone.
            let _ = this.update_in(cx, |this, window, cx| {
                let why = match sent {
                    Some(Ok(())) => None,
                    Some(Err(error)) => Some(error.to_string()),
                    None => Some("Loomis was stopped".to_owned()),
                };
                this.talk_went(why, window, cx);
            });
        });
        if let Some(talk) = self.talk() {
            talk.state = State::Goes { note, _run: run };
        }
        cx.notify();
    }

    /// The file is on the server, or `why` not.
    fn talk_went(&mut self, why: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        cx.notify();
        let Some(Talk { place, state }) = self.talk() else {
            return;
        };
        let (State::Goes { note, .. }, place) = (&*state, *place) else {
            return;
        };
        let note = Rc::clone(note);
        if why.is_some() {
            *state = State::Waits { note, why };
            return;
        }
        let reply = self.reply_in(place);
        let op = Op::PostVoice {
            id: message_id(),
            channel: place.0,
            thread: place.1,
            file: note.id,
            voice: note.voice.clone(),
            reply_to: reply.map(|reply| reply.to),
            quiet: reply.is_some_and(|reply| reply.quiet),
        };
        if !self.mutate(op, cx) {
            return;
        }
        self.reply_went(place, cx);
        let send = self.chat.as_mut().map(|chat| chat.place(SEND, cx));
        self.end_talk();
        if let Some(chat) = &mut self.chat {
            chat.log(side_of(place)).to_end();
        }
        // Whoever went on elsewhere meanwhile keeps the keyboard there.
        let free = window.focused(cx).is_none_or(|focus| Some(focus) == send);
        if free && self.chat_shown() {
            self.write_message(side_of(place), window, cx);
        }
    }

    /// Stops what is heard and remembers where.
    pub(super) fn quiet_voice(&mut self) {
        let Some(voice) = self.voice() else {
            return;
        };
        let speed = voice.speed;
        if let Some(heard) = voice.heard.take()
            && let Some(speaking) = &heard.speaking
        {
            let at = ms_at_sample(speaking.at(), speed);
            voice.left.insert(heard.file, at);
        }
    }

    /// Plays or stops the spoken message in `file`.
    fn turn_voice(&mut self, file: AttachmentId, cx: &mut Context<Self>) {
        let now = self.voice().and_then(|voice| voice.heard.as_ref());
        let same = now.is_some_and(|heard| heard.file == file);
        self.quiet_voice();
        if !same {
            self.play_voice(file, cx);
        }
        cx.notify();
    }

    fn play_voice(&mut self, file: AttachmentId, cx: &mut Context<Self>) {
        let Some(voice) = self.voice() else {
            return;
        };
        let waits = voice.talk.as_ref().and_then(|talk| match &talk.state {
            State::Waits { note, .. } if note.id == file => Some(&note.samples),
            _ => None,
        });
        let kept = voice.kept.as_ref().filter(|(kept, _)| *kept == file);
        if let Some(samples) = waits.or(kept.map(|(_, samples)| samples)) {
            let samples = Rc::clone(samples);
            return self.start_voice(file, &samples, cx);
        }
        let job = self.engine.file(file, FilePart::Whole);
        let run = cx.spawn(async move |this, cx| {
            let seen = job.await;
            // The window may be gone.
            let _ = this.update(cx, |this, cx| {
                let samples = match seen {
                    Some(Ok(seen)) => voice_note_samples(&seen.bytes)
                        .ok_or_else(|| "it is not a voice message".to_owned()),
                    Some(Err(error)) => Err(error.to_string()),
                    None => Err("Loomis was stopped".to_owned()),
                };
                match samples {
                    Ok(samples) => {
                        let samples = Rc::new(samples);
                        if let Some(voice) = this.voice() {
                            voice.kept = Some((file, Rc::clone(&samples)));
                        }
                        this.start_voice(file, &samples, cx);
                    }
                    Err(why) => {
                        if let Some(voice) = this.voice() {
                            voice.heard = None;
                        }
                        this.show_toast(format!("Cannot play it: {why}"), cx);
                    }
                }
            });
        });
        if let Some(voice) = self.voice() {
            voice.heard = Some(Heard {
                file,
                speaking: None,
                _run: run,
            });
        }
    }

    fn start_voice(&mut self, file: AttachmentId, samples: &[i16], cx: &mut Context<Self>) {
        let Some(voice) = self.voice() else {
            return;
        };
        let speed = voice.speed;
        let from = voice.left.get(&file).copied().unwrap_or(0);
        let from = if from < voice_note_ms(samples.len()) {
            sample_at(from, speed)
        } else {
            0
        };
        let faster = voice_hastened(samples, usize::from(speed));
        let speaking = self.speak(faster, from);
        let run = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(MOVES).await;
                let goes_on = this.update(cx, |this, cx| {
                    cx.notify();
                    let Some(voice) = this.voice() else {
                        return false;
                    };
                    let over = (voice.heard.as_ref())
                        .and_then(|heard| heard.speaking.as_ref())
                        .is_none_or(Speaking::is_over);
                    if over {
                        voice.heard = None;
                        voice.left.remove(&file);
                    }
                    !over
                });
                if !matches!(goes_on, Ok(true)) {
                    return;
                }
            }
        });
        if let Some(voice) = self.voice() {
            voice.heard = Some(Heard {
                file,
                speaking: Some(speaking),
                _run: run,
            });
        }
        cx.notify();
    }

    /// Goes on from `ms`, if it plays.
    fn seek_voice(&mut self, file: AttachmentId, ms: u32, cx: &mut Context<Self>) {
        let Some(voice) = self.voice() else {
            return;
        };
        let plays = voice.heard.as_ref().is_some_and(|heard| heard.file == file);
        if plays {
            voice.heard = None;
        }
        voice.left.insert(file, ms);
        if plays {
            self.play_voice(file, cx);
        }
        cx.notify();
    }

    fn turn_speed(&mut self, cx: &mut Context<Self>) {
        let playing = self.voice().and_then(|voice| voice.heard.as_ref());
        let playing = playing.map(|heard| heard.file);
        self.quiet_voice();
        if let Some(voice) = self.voice() {
            let now = SPEEDS.iter().position(|speed| *speed == voice.speed);
            voice.speed = SPEEDS[now.map_or(0, |at| (at + 1) % SPEEDS.len())];
        }
        if let Some(file) = playing {
            self.play_voice(file, cx);
        }
        cx.notify();
    }
}

impl Voice {
    pub(super) fn shown(&self, file: AttachmentId, voice: &VoiceNote) -> Shown {
        let heard = self.heard.as_ref().filter(|heard| heard.file == file);
        let speaking = heard.and_then(|heard| heard.speaking.as_ref());
        let at_ms = match speaking {
            Some(speaking) => ms_at_sample(speaking.at(), self.speed),
            None => self.left.get(&file).copied().unwrap_or(0),
        };
        Shown {
            file,
            voice: voice.clone(),
            at_ms: at_ms.min(voice.ms),
            plays: speaking.is_some(),
            loads: heard.is_some() && speaking.is_none(),
            speed: self.speed,
        }
    }
}

const SEND: &str = "chat-voice-send";

/// A spoken message in a conversation.
pub(super) fn card(
    shown: &Shown,
    side: Side,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let id = SharedString::from(format!("chat-voice-{}-{}", side.name(), shown.file));
    div()
        .id(id)
        .debug_selector(|| "chat-voice".to_owned())
        .role(Role::Group)
        .aria_label(format!("Voice message, {}", clock(shown.voice.ms)))
        .max_w(px(400.))
        .h(px(52.))
        .pl(px(8.))
        .pr(px(10.))
        .rounded(px(14.))
        .border_1()
        .border_color(page.b1)
        .bg(page.card)
        .flex()
        .items_center()
        .gap(px(10.))
        .children(listening(shown, side, p, cx))
}

/// The button, the wave, the time and the speed of a message that can be heard.
fn listening(
    shown: &Shown,
    side: Side,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> [AnyElement; 4] {
    let page = tokens::page(p.mode);
    let file = shown.file;
    let id = |part: &str| SharedString::from(format!("chat-voice-{part}-{}-{file}", side.name()));
    let (label, icon) = if shown.plays {
        ("Pause", Icon::Pause)
    } else {
        ("Play voice message", Icon::Play)
    };
    let press = move |this: &mut Workspace, _: &mut Window, cx: &mut Context<Workspace>| {
        this.turn_voice(file, cx);
    };
    let button = tool(id("play"), label, (icon, 14.), p, press, cx)
        .debug_selector(|| "chat-voice-play".to_owned())
        .size(px(34.))
        .rounded_full()
        .bg(page.info_bg)
        .when(shown.loads, |button| button.opacity(0.5));
    let time = if shown.at_ms > 0 || shown.plays {
        format!("{} / {}", clock(shown.at_ms), clock(shown.voice.ms))
    } else {
        clock(shown.voice.ms)
    };
    let time = div()
        .debug_selector(|| "chat-voice-time".to_owned())
        .flex_none()
        .min_w(px(34.))
        .text_size(px(12.))
        .text_color(page.mu)
        .child(time);
    let speed = match shown.speed {
        150 => "1.5\u{d7}",
        200 => "2\u{d7}",
        _ => "1\u{d7}",
    };
    let fast = div()
        .id(id("speed"))
        .debug_selector(|| "chat-voice-speed".to_owned())
        .role(Role::Button)
        .aria_label(format!("Speed, {speed}"))
        .tab_index(0)
        .flex_none()
        .min_w(px(34.))
        .h(px(24.))
        .rounded(px(12.))
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(11.5))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(page.tx2)
        .bg(page.hov)
        .clickable()
        .hover(|button| button.text_color(page.tx))
        .focus_visible(|button| button.border_1().border_color(tokens::FOCUS_RING))
        .on_click(cx.listener(|this, _, _, cx| {
            cx.stop_propagation();
            this.turn_speed(cx);
        }))
        .child(speed);
    [
        button.into_any_element(),
        wave(shown, id("wave"), &page, cx),
        time.into_any_element(),
        fast.into_any_element(),
    ]
}

/// How loud each part is, coloured as far as it was heard. Pressing it goes there.
fn wave(
    shown: &Shown,
    id: SharedString,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let (file, ms, at) = (shown.file, shown.voice.ms, shown.at_ms);
    let place: Rc<Cell<Bounds<Pixels>>> = Rc::default();
    let drawn = Rc::clone(&place);
    let count = shown.voice.bars.len().max(1);
    let heard = usize::try_from(at).unwrap_or(0) * count / usize::try_from(ms.max(1)).unwrap_or(1);
    let bars = shown.voice.bars.iter().enumerate();
    let bars = bars.map(|(n, bar)| {
        let ink = if n < heard { page.acc } else { page.b4 };
        stick(*bar, ink)
    });
    div()
        .id(id)
        .debug_selector(|| "chat-voice-wave".to_owned())
        .role(Role::Slider)
        .aria_label("Position")
        .aria_value(clock(at))
        .tab_index(0)
        .relative()
        .flex_1()
        .min_w(px(120.))
        .h(px(30.))
        .rounded(px(6.))
        .flex()
        .items_center()
        .justify_between()
        .clickable()
        .focus_visible(|wave| wave.bg(tokens::FOCUS_RING.opacity(0.12)))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                cx.stop_propagation();
                let bounds = place.get();
                if bounds.size.width > gpui_kit::px(0.) {
                    let share = (event.position.x - bounds.origin.x) / bounds.size.width;
                    #[expect(
                        clippy::cast_possible_truncation,
                        clippy::cast_sign_loss,
                        clippy::cast_precision_loss,
                        reason = "at most five minutes"
                    )]
                    this.seek_voice(file, (share.clamp(0., 1.) * ms as f32) as u32, cx);
                }
            }),
        )
        .on_key_down(cx.listener(move |this, event: &KeyDownEvent, _, cx| {
            let to = match event.keystroke.key.as_str() {
                "left" => at.saturating_sub(STEP_MS),
                "right" => (at + STEP_MS).min(ms),
                _ => return,
            };
            cx.stop_propagation();
            this.seek_voice(file, to, cx);
        }))
        .child(
            canvas(move |bounds, _, _| drawn.set(bounds), |_, (), _, _| {})
                .absolute()
                .size_full(),
        )
        .children(bars)
        .into_any_element()
}

fn stick(loud: u8, ink: Rgba) -> Div {
    div()
        .flex_none()
        .w(px(3.))
        .h(px(3. + f32::from(loud.min(100)) * 0.23))
        .rounded_full()
        .bg(ink)
}

/// What stands in the composer of `place` while a message is spoken there.
pub(super) fn strip(
    this: &mut Workspace,
    place: Place,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    let side = side_of(place);
    let send = this.chat.as_mut()?.place(SEND, cx);
    let voice = &this.chat.as_ref()?.voice;
    let talk = voice.talk.as_ref().filter(|talk| talk.place == place)?;
    let page = tokens::page(p.mode);
    let (middle, goes): (Vec<AnyElement>, bool) = match &talk.state {
        State::Records { ms, levels, .. } => (recording(*ms, levels, p, cx), false),
        State::Waits { note, why } => {
            let shown = voice.shown(note.id, &note.voice);
            let mut parts = Vec::from(listening(&shown, side, p, cx));
            if let Some(why) = why {
                let line = div()
                    .debug_selector(|| "chat-voice-failed".to_owned())
                    .min_w_0()
                    .truncate()
                    .text_size(px(12.))
                    .text_color(page.bad_fg)
                    .child(format!("Not sent: {why}"));
                parts.push(line.into_any_element());
            }
            (parts, false)
        }
        State::Goes { note, .. } => {
            let line = div()
                .flex_1()
                .text_size(px(13.))
                .text_color(page.mu)
                .child(format!(
                    "Sending your voice message, {}\u{2026}",
                    clock(note.voice.ms)
                ));
            (vec![line.into_any_element()], true)
        }
    };
    let button = ui::primary(SEND, "Send voice message", &send, p)
        .w(px(34.))
        .h(px(32.))
        .p_0()
        .rounded(px(9.))
        .bg(page.pri)
        .text_color(page.onpri)
        .disabled(goes)
        .when(goes, |button| button.opacity(0.35))
        .on_click(cx.listener(|this, _, window, cx| this.send_talk(window, cx)))
        .child(ui::icon(Icon::SendUp, 16., page.onpri));
    let trash = tool(
        "chat-voice-discard",
        "Remove voice message",
        (Icon::Trash, 16.),
        p,
        Workspace::discard_talk,
        cx,
    );
    let row = div()
        .id("chat-voice-strip")
        .debug_selector(|| "chat-voice-strip".to_owned())
        .role(Role::Group)
        .aria_label("Your voice message")
        .h(px(56.))
        .px(px(10.))
        .flex()
        .items_center()
        .gap(px(10.))
        .when(!goes, |row| row.child(trash))
        .children(middle)
        .child(button);
    Some(row.into_any_element())
}

/// The running time and what the microphone hears.
fn recording(
    ms: u32,
    levels: &VecDeque<u8>,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Vec<AnyElement> {
    let page = tokens::page(p.mode);
    let dot = div()
        .flex_none()
        .size(px(9.))
        .rounded_full()
        .bg(page.bad_fg)
        // On and off once a second.
        .opacity(if (ms / 500).is_multiple_of(2) { 1. } else { 0.35 });
    let time = div()
        .id("chat-voice-runs")
        .debug_selector(|| "chat-voice-time".to_owned())
        .role(Role::Status)
        .aria_label(clock(ms))
        .flex_none()
        .min_w(px(34.))
        .text_size(px(13.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(page.tx)
        .child(clock(ms));
    let bars = levels.iter().map(|level| stick(*level, page.acc));
    let bars = div()
        .flex_1()
        .min_w_0()
        .h(px(30.))
        .overflow_hidden()
        .flex()
        .items_center()
        .justify_end()
        .gap(px(2.))
        .children(bars);
    let stop = tool(
        "chat-voice-stop",
        "Stop and listen first, Esc",
        (Icon::Stop, 14.),
        p,
        |this: &mut Workspace, _: &mut Window, cx: &mut Context<Workspace>| {
            this.stop_talk(cx);
        },
        cx,
    );
    vec![
        dot.into_any_element(),
        time.into_any_element(),
        bars.into_any_element(),
        stop.into_any_element(),
    ]
}

/// The button that begins one.
pub(super) fn begin(place: Place, p: &Palette, cx: &mut Context<Workspace>) -> impl IntoElement {
    let id = format!("chat-voice-begin-{}", side_of(place).name());
    let press = move |this: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>| {
        this.begin_talk(place, window, cx);
    };
    tool(
        id,
        "Record a voice message",
        (Icon::Microphone, 16.),
        p,
        press,
        cx,
    )
    .mr(px(4.))
}
