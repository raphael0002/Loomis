//! The call of a voice channel: joining it, coming back when it is lost, its controls at the
//! sidebar's foot on every page, and the microphone test of Settings.
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

use client::{AuthError, Connection, SoundDevice, now_ms};
use domain::{ChannelId, UserId, call_places};
use gpui_kit::{AsyncApp, Context, Div, Stateful, Task, WeakEntity, Window, prelude::*};
use protocol::{JoinVoice, VoicePass};
use tokio::sync::{mpsc, oneshot, watch};
use voice::{
    Call, Camera, Check, Device, Devices, End, Film, Heard, Microphone, Offer, Preview, Setup,
    Share, Size, Stage, State, Style, Talking,
};

use choose::Choosing;
use films::Films;
use hear::Talk;
use popout::Small;
use ring::Rings;
use seat::Screen;
use show::Shown;
use theater::Theater;

use super::{ToggleCall, ToggleMicrophone, ToggleSound, Workspace};
use crate::{
    keys::talk::TalkKey,
    sound::{Recorder, Ringing, Sound as Noise, Sounds, Speaking, Way},
    ui::level::Level,
};

mod bar;
mod beside;
pub(super) mod carry;
mod choose;
mod films;
mod glide;
mod grid;
mod hear;
pub(super) mod menus;
mod peek;
mod popout;
mod ring;
pub(super) mod screen;
mod seat;
mod show;
mod signs;
mod theater;
mod tile;

pub(super) use bar::{bar, card, rail};
pub(super) use choose::layer;
pub(super) use menus::COMPUTERS;
pub(super) use ring::sends;
pub(super) use screen::limited;
pub(super) use tile::live;

/// Lost calls tried again in a row, each after a longer wait.
const TRIES: u32 = 5;
/// This long in the call, and it counts as back.
const BACK: Duration = Duration::from_mins(1);
/// This long without a connection, and the call is over.
const OFFLINE: Duration = Duration::from_secs(90);
const SECOND: Duration = Duration::from_secs(1);
/// Between two looks at the clock.
const LOOK: Duration = Duration::from_secs(5);
/// A gap that only a computer that slept leaves; no wait above is as long.
const SLEPT_MS: i64 = 120_000;

pub(super) const NO_MICROPHONE: &str = "No microphone found. Plug one in to be heard.";
pub(super) const REFUSED: &str = if crate::keys::MAC {
    "Loomis may not use the microphone. Allow it in System Settings, Privacy & Security, \
     Microphone."
} else {
    "Loomis may not use the microphone. Allow it in Windows Settings, Privacy & security, \
     Microphone."
};

/// Why somebody is not in the call any more.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Why {
    Lost,
    Offline,
    /// The call server does not answer.
    Unreachable,
    Blocked,
    /// The server has no calls, or cannot reach them now.
    Off,
    NoSound,
    Elsewhere,
    NoAccess,
    /// A moderator ended their part in it.
    TakenOut,
    Full,
    Slept,
}

impl Why {
    /// What happened, and what to do about it.
    const fn text(self) -> &'static str {
        match self {
            Self::Lost => "The connection was lost. Join again when your network is back.",
            Self::Offline => "Loomis is offline. Join again when you are connected.",
            Self::Unreachable => "Loomis could not reach the call. Try again in a moment.",
            Self::Blocked => {
                "Your network blocks calls. Try another network, or ask who runs it to allow them."
            }
            Self::Off => "Calls do not work right now. Try again in a moment.",
            Self::NoSound => "This computer has no sound device. Plug one in and join again.",
            Self::Elsewhere => "You joined this call from another device.",
            Self::NoAccess => "You no longer have access to this call.",
            Self::TakenOut => "A moderator took you out of the call.",
            Self::Full => "This call is full. Join when somebody leaves.",
            Self::Slept => "You left the call while the computer slept.",
        }
    }

    /// Whether trying again may help.
    const fn passes(self) -> bool {
        matches!(
            self,
            Self::Lost | Self::Offline | Self::Unreachable | Self::Blocked | Self::Off
        )
    }
}

impl From<End> for Why {
    fn from(end: End) -> Self {
        match end {
            End::Lost => Self::Lost,
            End::TakenOut => Self::TakenOut,
            End::Elsewhere => Self::Elsewhere,
            End::Blocked => Self::Blocked,
            End::Unreachable => Self::Unreachable,
            End::NoSound => Self::NoSound,
        }
    }
}

impl From<&AuthError> for Why {
    fn from(error: &AuthError) -> Self {
        match error {
            AuthError::Server(403 | 404) => Self::NoAccess,
            AuthError::Server(409) => Self::Full,
            AuthError::Server(_) => Self::Off,
            _ => Self::Offline,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Next {
    /// Join once more after this long.
    Again(Duration),
    End(Why),
}

/// How often a lost call was tried again.
#[derive(Default)]
struct Tries {
    /// They were in the call before.
    began: bool,
    made: u32,
}

impl Tries {
    /// What comes after `why`. `held` is how long they were in since the last try, if at all.
    fn after(&mut self, why: Why, held: Option<Duration>) -> Next {
        self.began |= held.is_some();
        if held.is_some_and(|held| held >= BACK) {
            self.made = 0;
        }
        if !self.began || !why.passes() || self.made >= TRIES {
            return Next::End(why);
        }
        let wait = match self.made {
            0 => 0,
            made => 1 << (made - 1),
        };
        self.made += 1;
        Next::Again(Duration::from_secs(wait))
    }
}

const fn slept(seen: i64, now: i64) -> bool {
    now.saturating_sub(seen) > SLEPT_MS
}

/// One of the two devices of a call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Line {
    Microphone,
    Speaker,
}

/// Takes a talk key; `None` when another program has it.
type Hold = Box<dyn Fn(&str) -> Option<TalkKey>>;

/// The way to the computer's sound, screens and cameras, which a test replaces.
struct Sound {
    join: Box<dyn Fn(VoicePass, Setup) -> Call>,
    check: Box<dyn Fn(Setup) -> Check>,
    devices: Box<dyn Fn() -> oneshot::Receiver<Option<Devices>>>,
    ready: Box<dyn FnMut(Way)>,
    play: Box<dyn FnMut(Noise, Way)>,
    ring: Box<dyn FnMut(Noise, Way) -> Option<Ringing>>,
    speak: Box<dyn FnMut(Vec<i16>, usize, Way) -> Speaking>,
    record: Box<dyn Fn(Option<String>) -> Recorder>,
    hold: Hold,
    offers: Box<dyn Fn() -> mpsc::UnboundedReceiver<Offer>>,
    /// Whether a shared screen can have sound on this computer.
    shares: bool,
    cameras: Arc<dyn Fn() -> Vec<Device> + Send + Sync>,
    preview: Box<dyn Fn(Film, Option<String>) -> Preview>,
}

struct Current {
    channel: ChannelId,
    /// `None` until there is a pass, and between two tries.
    call: Option<Call>,
    /// Whether they could speak and hear in it when `call` began, less what a moderator took
    /// since.
    speaks: bool,
    hears: bool,
    state: State,
    tries: Tries,
    /// Since when they are in without a break.
    since: Option<Instant>,
    /// Who was in it at the last look, once this person was.
    people: Option<BTreeSet<UserId>>,
    screen: Screen,
    /// How the server was last told this person is in it: muted, sound off.
    told: Option<(bool, bool)>,
    /// Runs its clock.
    _tick: Task<()>,
    /// Follows the call; dropping it ends the following.
    follow: Task<()>,
}

impl Current {
    const fn stage(&self) -> &'static str {
        match self.state.stage {
            Stage::In => "In the call",
            Stage::Joining if !self.tries.began => "Joining",
            Stage::Joining | Stage::Reconnecting | Stage::Over(_) => "Reconnecting",
        }
    }

    const fn trouble(&self) -> Option<&'static str> {
        match self.state.microphone {
            Microphone::Fine => None,
            Microphone::Missing => Some(NO_MICROPHONE),
            Microphone::Refused => Some(REFUSED),
        }
    }
}

/// A running microphone test.
struct Testing {
    check: Check,
    heard: Heard,
    _follow: Task<()>,
}

/// How a screen is shared.
struct How {
    style: Style,
    /// Whether what it plays is shared as well.
    loud: bool,
}

pub(super) struct Calls {
    current: Option<Current>,
    /// The call that ended by itself, until that was read.
    ended: Option<(ChannelId, Why)>,
    muted: bool,
    deaf: bool,
    talk: Talk,
    testing: Option<Testing>,
    /// What was plugged in when a list of devices last opened.
    found: Devices,
    looking: Option<Task<()>>,
    /// The slider of the open menu.
    level: Option<Level>,
    /// When this person's time out ends, and what redraws then.
    quiet: Option<(i64, Task<()>)>,
    /// The window has the whole screen because of a call.
    full: bool,
    small: Small,
    rings: Rings,
    /// The screens and cameras of the others, and the own camera.
    films: Films,
    /// What the call was last asked to send.
    passed: BTreeMap<Film, Size>,
    /// What this person shows, once the server gave a place for it.
    share: Option<Share>,
    camera: Option<Camera>,
    /// The camera, running already on its way into the call.
    warm: Option<(Preview, Task<()>)>,
    /// How a screen was shared last.
    how: How,
    shown: Shown,
    choosing: Option<Choosing>,
    carried: Option<gpui_kit::WeakEntity<carry::Carried>>,
    theater: Option<Theater>,
    /// Its window is on the way.
    theater_opens: Option<Task<()>>,
    sound: Sound,
}

impl Calls {
    pub(super) fn new() -> Self {
        let sounds = Rc::new(RefCell::new(Sounds::default()));
        let (rings, speaks) = (Rc::clone(&sounds), Rc::clone(&sounds));
        let opens = Rc::clone(&sounds);
        Self {
            current: None,
            ended: None,
            muted: false,
            deaf: false,
            talk: Talk::default(),
            testing: None,
            found: Devices::default(),
            looking: None,
            level: None,
            quiet: None,
            full: false,
            small: Small::default(),
            rings: Rings::default(),
            films: Films::default(),
            passed: BTreeMap::new(),
            share: None,
            camera: None,
            warm: None,
            how: How {
                style: Style::default(),
                loud: true,
            },
            shown: Shown::default(),
            choosing: None,
            carried: None,
            theater: None,
            theater_opens: None,
            sound: Sound {
                join: Box::new(Call::join),
                check: Box::new(Check::start),
                devices: Box::new(voice::devices),
                ready: Box::new(move |way| {
                    if !cfg!(test) {
                        opens.borrow_mut().ready(way);
                    }
                }),
                play: Box::new(move |sound, way| {
                    if !cfg!(test) {
                        sounds.borrow_mut().play(sound, way);
                    }
                }),
                ring: Box::new(move |sound, way| {
                    let silent = cfg!(test);
                    (!silent)
                        .then(|| rings.borrow_mut().ring(sound, way))
                        .flatten()
                }),
                speak: Box::new(move |samples, from, way| {
                    if cfg!(test) {
                        return Speaking::still(from);
                    }
                    speaks.borrow_mut().speak(samples, from, way)
                }),
                record: Box::new(|wanted| {
                    if cfg!(test) {
                        return Recorder::played(vec![9000; 32_000]);
                    }
                    Recorder::start(wanted)
                }),
                hold: Box::new(TalkKey::take),
                offers: Box::new(voice::offers),
                shares: voice::shares_sound(),
                cameras: Arc::new(voice::cameras),
                preview: Box::new(Preview::start),
            },
        }
    }

    /// Who speaks in `channel`, as far as this app hears it.
    pub(super) fn speaking(&self, channel: ChannelId) -> &BTreeMap<UserId, u8> {
        static NOBODY: BTreeMap<UserId, u8> = BTreeMap::new();
        let here = self.current.as_ref().filter(|call| call.channel == channel);
        here.map_or(&NOBODY, |call| &call.state.speaking)
    }

    const fn silent(&self) -> bool {
        self.muted || self.deaf
    }

    /// What the microphone test hears; `None` while there is no test.
    pub(super) fn heard(&self) -> Option<Heard> {
        self.testing.as_ref().map(|testing| testing.heard)
    }

    pub(super) fn stop_test(&mut self) {
        self.testing = None;
    }
}

impl Workspace {
    pub(super) fn in_call(&self) -> bool {
        self.calls.current.is_some()
    }

    /// Whether this person is in the call of `channel`, or on the way there.
    pub(super) fn is_calling(&self, channel: ChannelId) -> bool {
        (self.calls.current.as_ref()).is_some_and(|call| call.channel == channel)
    }

    /// One click on a voice channel: its page, and into its call.
    pub(super) fn go_to_voice(
        &mut self,
        channel: ChannelId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let offered = self.engine.model().voice_offered();
        if offered && !self.is_calling(channel) {
            if online(&self.engine.watch().borrow()) {
                self.join_call(channel, cx);
            } else {
                self.show_toast(Why::Offline.text(), cx);
            }
        }
        self.open_channel(channel, window, cx);
    }

    /// How many people fit into the call of `channel`, when no more do.
    pub(super) fn filled(&self, channel: ChannelId) -> Option<usize> {
        let model = self.engine.model();
        let places = call_places(model.channel(channel)?.call_places);
        let people = model.in_voice(channel);
        let others = people.iter().filter(|&&user| user != model.me()).count();
        (others >= places).then_some(places)
    }

    pub(super) fn join_call(&mut self, channel: ChannelId, cx: &mut Context<Self>) {
        if let Some(places) = self.filled(channel) {
            let why = format!("This call is full: {places} of {places}");
            return self.show_toast(why, cx);
        }
        self.stop_showing(cx);
        self.engine.set_voice(None);
        self.calls.stop_test();
        self.calls.ended = None;
        // Hearing nobody in a new call would look like a broken one.
        self.calls.deaf = false;
        self.calls.muted = self.prefs.calls().microphone_off;
        let direct = self.is_direct(channel);
        self.calls.current = Some(Current {
            channel,
            call: None,
            speaks: false,
            hears: true,
            told: None,
            state: State::default(),
            tries: Tries::default(),
            since: None,
            people: None,
            screen: Screen::new(direct),
            _tick: tick(cx),
            follow: Task::ready(()),
        });
        self.enter(Duration::ZERO, cx);
    }

    pub(super) fn leave_call(&mut self, cx: &mut Context<Self>) {
        self.stop_showing(cx);
        if let Some(mut current) = self.calls.current.take() {
            // First: a sound within the call would end with it.
            current.call = None;
            if current.tries.began {
                self.hear(Noise::Leave);
            }
            self.stop_rings(current.channel);
            self.follow_waiting();
            self.engine.set_voice(None);
            self.forget_films(|_| true, cx);
            self.follow_talk_key(cx);
            cx.notify();
        }
    }

    pub(super) fn toggle_call(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.calls.current.is_some() {
            return self.leave_call(cx);
        }
        if !online(&self.engine.watch().borrow()) {
            return self.show_toast(Why::Offline.text(), cx);
        }
        let ended = self.calls.ended.map(|(channel, _)| channel);
        let offered = self.engine.model().voice_offered();
        let open = self.open_conversation();
        let other = open.and_then(|open| self.engine.model().direct_with(open));
        match (self.open_voice().or(ended), other) {
            _ if !offered => self.show_toast("Calls are not offered on this server", cx),
            (_, Some(other)) => self.call_person(other, window, cx),
            (Some(channel), None) => self.join_call(channel, cx),
            (None, None) => {
                self.show_toast("Open a voice channel or a direct conversation to call", cx);
            }
        }
    }

    fn toggle_microphone(&mut self, cx: &mut Context<Self>) {
        let Some(channel) = self.calls.current.as_ref().map(|call| call.channel) else {
            return self.show_toast("You are not in a call", cx);
        };
        if !self.may_speak(channel) {
            return self.show_toast("You can listen to this call, but not speak in it", cx);
        }
        if let Some(by) = self.held().0 {
            let name = self.person_name(by);
            return self.show_toast(format!("{name} muted you for everyone"), cx);
        }
        let calls = &mut self.calls;
        if calls.silent() {
            (calls.muted, calls.deaf) = (false, false);
        } else {
            calls.muted = true;
        }
        let muted = calls.muted;
        // Before it is written down, which takes a moment.
        self.hear(if muted { Noise::Mute } else { Noise::Unmute });
        self.change_calls(|calls| calls.microphone_off = muted, cx);
    }

    fn toggle_sound(&mut self, cx: &mut Context<Self>) {
        if self.calls.current.is_none() {
            return self.show_toast("You are not in a call", cx);
        }
        if let Some(by) = self.held().1 {
            let name = self.person_name(by);
            return self.show_toast(format!("{name} turned your sound off"), cx);
        }
        self.calls.deaf = !self.calls.deaf;
        self.pass_setup(cx);
        self.hear(if self.calls.deaf {
            Noise::DeafOn
        } else {
            Noise::DeafOff
        });
    }

    /// Follows what came in: another call for who was moved, what a moderator took or gave back,
    /// and the right to speak, which goes with a new pass. The microphone test does not outlive
    /// the page that shows it.
    pub(super) fn follow_calls(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.engine.model().voice_offered() {
            self.calls.stop_test();
        }
        self.follow_time_out(cx);
        self.follow_moved(window, cx);
        self.follow_rights(cx);
        self.follow_shown(cx);
        self.hear_people();
        self.follow_rings(window, cx);
        self.follow_small(window, cx);
    }

    fn follow_moved(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let moved = self.engine.model().moved();
        let Some(moved) = moved.filter(|moved| self.is_calling(moved.from)) else {
            return;
        };
        let by = self.person_name(moved.by);
        let to = bar::name(self, moved.to);
        let shown = self.open_voice() == Some(moved.from);
        // Someone else moves them: whoever could not be heard before is not heard there either.
        let silent = self.calls.muted || self.calls.deaf || self.held() != (None, None);
        self.join_call(moved.to, cx);
        self.calls.muted |= silent;
        if shown {
            self.open_channel(moved.to, window, cx);
        }
        self.show_toast(format!("{by} moved you to {to}"), cx);
    }

    fn follow_rights(&mut self, cx: &mut Context<Self>) {
        let Some(current) = &self.calls.current else {
            return;
        };
        if current.call.is_none() {
            return;
        }
        let may = self.may_speak(current.channel);
        let me = self.engine.model().me();
        let listed = self.engine.model().in_call(me).is_some();
        let (muted_by, sound_off_by) = self.held();
        let (speaks, hears) = (may && muted_by.is_none(), sound_off_by.is_none());
        let before = (current.speaks, current.hears);
        if before == (speaks, hears) {
            return;
        }
        // Whoever is taken out of a call is no longer held in it, but was not let speak again.
        if !listed && may {
            return;
        }
        // The server cut them off already. What it gives back starts only with a new pass.
        if (before.0 && !may) || (speaks && !before.0) || (hears && !before.1) {
            return self.enter(Duration::ZERO, cx);
        }
        if let Some(current) = &mut self.calls.current {
            (current.speaks, current.hears) = (speaks, hears);
        }
        if let Some(by) = muted_by.filter(|_| before.0) {
            // Nobody speaks before they turned their microphone on again themselves.
            self.calls.muted = true;
            let name = self.person_name(by);
            self.show_toast(format!("{name} muted you for everyone"), cx);
            self.hear(Noise::Mute);
        }
        if let Some(by) = sound_off_by.filter(|_| before.1) {
            let name = self.person_name(by);
            self.show_toast(format!("{name} turned your sound off"), cx);
            self.hear(Noise::DeafOn);
        }
        self.pass_setup(cx);
    }

    /// A time out ends by the clock, and nothing comes in then.
    fn follow_time_out(&mut self, cx: &mut Context<Self>) {
        let until = {
            let model = self.engine.model();
            let row = model.time_out(model.me());
            row.and_then(|row| row.until_ms)
        };
        if self.calls.quiet.as_ref().map(|(until, _)| *until) == until {
            return;
        }
        self.calls.quiet = until.map(|until| {
            let left = u64::try_from(until - now_ms()).unwrap_or(0) + 1;
            let wait = cx.background_executor().timer(Duration::from_millis(left));
            let end = cx.spawn(async move |this, cx| {
                wait.await;
                // The window may be gone.
                let _ = this.update(cx, |this, cx| {
                    this.calls.quiet = None;
                    this.follow_rights(cx);
                    cx.notify();
                });
            });
            (until, end)
        });
    }

    /// Who muted this person for everyone, and who turned their sound off, in the call they are in.
    fn held(&self) -> (Option<UserId>, Option<UserId>) {
        let model = self.engine.model();
        let here = model.in_call(model.me());
        here.map_or((None, None), |call| (call.muted_by, call.sound_off_by))
    }

    pub(super) fn may_speak(&self, channel: ChannelId) -> bool {
        let model = self.engine.model();
        let room = model.room(channel);
        let actor = model.actor(None);
        (actor.zip(room)).is_some_and(|(actor, room)| domain::can_post(&actor, room))
    }

    fn call_setup(&self, speak: bool) -> Setup {
        let id = |device: Option<&SoundDevice>| device.map(|device| device.id.clone());
        Setup {
            speak,
            muted: self.calls.muted,
            deaf: self.calls.deaf,
            microphone: id(self.prefs.microphone()),
            speaker: id(self.prefs.speaker()),
            talking: self.calls.talk.talking(),
            volumes: self.prefs.calls().volumes(),
            volume: Some(self.prefs.calls().volume),
            watched: self.watched(),
            quiet_screens: self.quiet_screens(),
            screen: self.calls.share,
            camera: self.calls.camera.clone(),
        }
    }

    /// Tells the call and the microphone test what was changed.
    fn pass_setup(&mut self, cx: &mut Context<Self>) {
        if let Some(current) = &self.calls.current
            && let Some(call) = &current.call
        {
            let setup = self.call_setup(self.may_speak(current.channel) && self.held().0.is_none());
            let watched = setup.watched.clone();
            call.set(setup);
            self.calls.passed = watched;
        }
        self.tell_state();
        if let Some(testing) = &self.calls.testing {
            testing.check.set(self.call_setup(true));
        }
        cx.notify();
    }

    /// Tells the others in the call whether this person speaks and hears.
    fn tell_state(&mut self) {
        let now = (self.calls.muted, self.calls.deaf);
        if let Some(current) = &mut self.calls.current
            && current.since.is_some()
            && current.told != Some(now)
        {
            current.told = Some(now);
            self.engine.set_call_state(now.0, now.1);
        }
    }

    /// Goes into the current call, `after` a while.
    fn enter(&mut self, after: Duration, cx: &mut Context<Self>) {
        // What was shown does not come back by itself: nobody may be looking at it any more.
        let shown = self.shows_something();
        self.stop_showing(cx);
        self.forget_films(|_| true, cx);
        if shown {
            self.show_toast("Sharing stopped. Start it again once you are back.", cx);
        }
        let Some(current) = &mut self.calls.current else {
            return;
        };
        // The old one leaves before the new one joins.
        current.call = None;
        current.since = None;
        current.people = None;
        current.state = State::default();
        let (channel, again) = (current.channel, current.tries.began);
        current.follow = cx.spawn(async move |this, cx| {
            let why = attend(&this, channel, after, again, cx).await;
            // The window may be gone, and the call with it.
            let _ = this.update(cx, |this, cx| this.call_ended(why, cx));
        });
        self.follow_talk_key(cx);
        cx.notify();
    }

    /// The call says how it is.
    fn call_told(&mut self, state: State, cx: &mut Context<Self>) {
        let Some(current) = &mut self.calls.current else {
            return;
        };
        let before = current.trouble();
        let sound = hear::change(current, current.state.stage, state.stage);
        current.state = state;
        if current.state.stage == Stage::In && current.since.is_none() {
            current.since = Some(Instant::now());
            current.tries.began = true;
            current.told = None;
            self.engine.set_voice(Some(current.channel));
            self.tell_state();
            self.belong(cx);
        }
        let Some(current) = &self.calls.current else {
            return;
        };
        // The rail has no room for it.
        if let Some(trouble) = current.trouble().filter(|_| self.prefs.hidden())
            && before != Some(trouble)
        {
            self.show_toast(trouble, cx);
        }
        if let Some(sound) = sound {
            self.hear(sound);
        }
        self.follow_showing(cx);
        self.follow_films(cx);
        self.follow_waiting();
        self.hear_people();
        cx.notify();
    }

    /// Whoever talks in an open channel is in it from then on, and can write beside the call.
    fn belong(&mut self, cx: &mut Context<Self>) {
        let Some(channel) = self.calls.current.as_ref().map(|current| current.channel) else {
            return;
        };
        let outside = {
            let model = self.engine.model();
            let place = model.actor(None).zip(model.room(channel));
            place.is_some_and(|(actor, room)| super::chat::joins(&actor, room, false))
        };
        if outside {
            self.join_channel(channel, cx);
        }
    }

    fn call_ended(&mut self, why: Why, cx: &mut Context<Self>) {
        let Some(current) = &mut self.calls.current else {
            return;
        };
        let why = match why {
            // The server takes out who it lost sight of, too.
            Why::TakenOut if !online(&self.engine.watch().borrow()) => Why::Lost,
            Why::TakenOut if self.engine.model().channel(current.channel).is_none() => {
                Why::NoAccess
            }
            why => why,
        };
        let held = current.since.take().map(|since| since.elapsed());
        let lost = current.state.stage == Stage::In;
        let next = current.tries.after(why, held);
        // Nobody hears them now, so nobody should see them there.
        self.engine.set_voice(None);
        match next {
            Next::Again(wait) => {
                // A sound within the call would end with it.
                current.call = None;
                if lost {
                    self.hear(Noise::Lost);
                }
                self.enter(wait, cx);
            }
            Next::End(why) => {
                let channel = current.channel;
                self.stop_showing(cx);
                self.forget_films(|_| true, cx);
                self.calls.ended = Some((channel, why));
                self.calls.current = None;
                self.stop_rings(channel);
                self.follow_talk_key(cx);
                self.hear(hear::end(why));
                if self.prefs.hidden() {
                    self.show_toast(why.text(), cx);
                }
                cx.notify();
            }
        }
    }

    /// Keeps `device` for this and every later call; `None` leaves it to the computer.
    pub(super) fn set_device(
        &mut self,
        line: Line,
        device: Option<SoundDevice>,
        cx: &mut Context<Self>,
    ) {
        let back = device.is_none();
        let saved = match line {
            Line::Microphone => self.prefs.set_microphone(device),
            Line::Speaker => self.prefs.set_speaker(device),
        };
        if let Err(error) = saved {
            self.show_toast(format!("Loomis could not save that: {error}"), cx);
            return;
        }
        // What was put on a device cannot be given back to the computer: it starts anew.
        if back && self.calls.current.is_some() {
            self.enter(Duration::ZERO, cx);
        } else if back && self.calls.testing.is_some() {
            self.start_test(cx);
        } else {
            self.pass_setup(cx);
        }
    }

    pub(super) fn toggle_test(&mut self, cx: &mut Context<Self>) {
        if self.calls.testing.is_some() {
            self.calls.stop_test();
            cx.notify();
        } else if self.calls.current.is_some() {
            self.show_toast("Leave the call to test your microphone", cx);
        } else {
            self.start_test(cx);
        }
    }

    fn start_test(&mut self, cx: &mut Context<Self>) {
        self.calls.stop_test();
        let setup = Setup {
            muted: false,
            deaf: false,
            talking: Talking::Always,
            ..self.call_setup(true)
        };
        let check = (self.calls.sound.check)(setup);
        let mut heard = check.watch();
        let follow = cx.spawn(async move |this, cx| {
            let mut seen = now_ms();
            while heard.changed().await.is_ok() {
                // As in a call, nothing listens by itself after a sleep.
                if slept(std::mem::replace(&mut seen, now_ms()), now_ms()) {
                    break;
                }
                let now = *heard.borrow_and_update();
                let told = this.update(cx, |this, cx| {
                    if let Some(testing) = &mut this.calls.testing {
                        testing.heard = now;
                    }
                    cx.notify();
                });
                if told.is_err() {
                    return;
                }
            }
            // It broke down, unless its last word was why there is nothing to hear.
            let _ = this.update(cx, |this, cx| {
                if let Some(Heard::Starting | Heard::Level(_)) = this.calls.heard() {
                    this.calls.stop_test();
                    this.show_toast("The microphone test stopped. Start it again.", cx);
                }
            });
        });
        self.calls.testing = Some(Testing {
            check,
            heard: Heard::default(),
            _follow: follow,
        });
        cx.notify();
    }
}

/// Takes part in the call of `channel` until it is over, and says why it is.
async fn attend(
    this: &WeakEntity<Workspace>,
    channel: ChannelId,
    after: Duration,
    again: bool,
    cx: &mut AsyncApp,
) -> Why {
    let mut seen = now_ms();
    if !after.is_zero() {
        cx.background_executor().timer(after).await;
    }
    let Ok(status) = this.update(cx, |this, _| this.engine.watch()) else {
        return Why::Lost;
    };
    if !connected(status, again, cx).await {
        return Why::Offline;
    }
    let asked = this.update(cx, |this, _| {
        this.engine.ask(async move |auth, token, workspace| {
            let join = JoinVoice { workspace, channel };
            auth.join_voice(&token, join).await
        })
    });
    let Ok(answer) = asked else {
        return Why::Lost;
    };
    let pass = match answer.await {
        Ok(Ok(pass)) => pass,
        Ok(Err(error)) => return Why::from(&error),
        Err(_) => return Why::Offline,
    };
    // Nobody's microphone opens by itself on a computer that just woke up.
    if slept(seen, now_ms()) {
        return Why::Slept;
    }
    let joined = this.update(cx, |this, cx| {
        let (muted_by, sound_off_by) = this.held();
        let speaks = this.may_speak(channel) && muted_by.is_none();
        let setup = this.call_setup(speaks);
        this.calls.passed.clone_from(&setup.watched);
        let call = (this.calls.sound.join)(pass, setup);
        let updates = call.watch();
        this.follow_pictures(call.pictures(), cx);
        if let Some(current) = &mut this.calls.current {
            current.call = Some(call);
            current.speaks = speaks;
            current.hears = sound_off_by.is_none();
        }
        updates
    });
    let Ok(mut updates) = joined else {
        return Why::Lost;
    };
    loop {
        let look = cx.background_executor().timer(LOOK);
        let changed = tokio::select! {
            changed = updates.changed() => Some(changed),
            () = look => None,
        };
        let now = now_ms();
        if slept(seen, now) {
            return Why::Slept;
        }
        seen = now;
        match changed {
            None => continue,
            Some(Err(_)) => return Why::Lost,
            Some(Ok(())) => {}
        }
        let state = updates.borrow_and_update().clone();
        if let Stage::Over(end) = state.stage {
            return end.into();
        }
        let told = this.update(cx, |this, cx| this.call_told(state, cx));
        if told.is_err() {
            return Why::Lost;
        }
    }
}

/// Tells the workspace every second of a call that time goes by.
fn tick(cx: &Context<Workspace>) -> Task<()> {
    cx.spawn(async move |this, cx| {
        loop {
            cx.background_executor().timer(SECOND).await;
            if this
                .update(cx, |this, cx| this.tick_call(Instant::now(), cx))
                .is_err()
            {
                return;
            }
        }
    })
}

fn online(status: &client::Status) -> bool {
    status.connection == Connection::Online
}

/// Whether Loomis is connected, or, with `wait`, is again before long.
async fn connected(
    mut status: watch::Receiver<client::Status>,
    wait: bool,
    cx: &mut AsyncApp,
) -> bool {
    if !wait {
        return online(&status.borrow());
    }
    let limit = cx.background_executor().timer(OFFLINE);
    tokio::select! {
        back = status.wait_for(online) => back.is_ok(),
        () = limit => false,
    }
}

pub(super) fn actions(root: Stateful<Div>, cx: &mut Context<Workspace>) -> Stateful<Div> {
    root.on_action(cx.listener(|this, _: &ToggleCall, window, cx| this.toggle_call(window, cx)))
        .on_action(cx.listener(|this, _: &ToggleMicrophone, _, cx| this.toggle_microphone(cx)))
        .on_action(cx.listener(|this, _: &ToggleSound, _, cx| this.toggle_sound(cx)))
}

#[cfg(test)]
mod tests;
