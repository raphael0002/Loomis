//! Ringing: the cards of who calls, over every other program, and calling others.
use std::collections::HashSet;

use client::AuthError;
use domain::{ChannelId, Presence, SHORT_ANSWERS, UserId, direct_channel};
use gpui_kit::component::{WindowExt, input::AnyInputState};
use gpui_kit::{
    Action, AnyElement, AnyWindowHandle, App, Bounds, Context, Div, Entity, FontWeight, Pixels,
    Render, Role, Size, Stateful, Subscription, WeakEntity, Window, WindowBackgroundAppearance,
    WindowBounds, WindowKind, WindowOptions, div, point, prelude::*, transparent_black,
};
use protocol::{NotRung, RingComing, RingState, WhyNotRung};
use tokio::sync::oneshot;
use voice::Stage;

use super::{
    super::{
        Workspace,
        chat::Who,
        confirm::{self, Question},
        import::SubmitImport,
        inbox::notify,
        new_issue::SubmitIssue,
        new_project::SubmitProject,
        people::kit::{self, Press},
        planning::moment,
        sidebar::tip,
        status,
        workspaces::SubmitWorkspace,
    },
    Why, bar,
    beside::{Beside, tell},
    online,
    seat::Rung,
};
use crate::{
    busy,
    icons::Icon,
    keys::hint,
    motion,
    scale::px,
    sound::{Ringing, Sound},
    theme::{self, Palette},
    ui::{
        self,
        tokens::{self, FOCUS_RING, PageColors},
    },
    unseen,
};

/// More who call at once are a number.
const CARDS: usize = 3;
/// Design px of the cards' window, and what is free around each card for its shadow.
const WIDTH: f32 = 356.;
const AROUND: f32 = 10.;
const CARD: f32 = 136.;
/// What the short answers add to a card.
const ANSWER: f32 = 34.;
const MORE: f32 = 30.;
/// From the edges of the screen.
const EDGE: f32 = 6.;

/// One ring for this person: into which channel, by whom, until when.
type Key = (ChannelId, UserId, i64);

const fn key(ring: &RingComing) -> Key {
    (ring.channel, ring.by, ring.until_ms)
}

#[derive(Default)]
pub(super) struct Rings {
    /// Who calls has cards on the screen, or had them until a moment ago.
    shown: bool,
    /// What rings, and the sound itself; without one where that sound is turned off.
    sound: Option<(Sound, Option<Ringing>)>,
    /// What was told once already.
    told: HashSet<Key>,
    /// The card whose short answers are open.
    answers: Option<ChannelId>,
    /// Whom this person rings, as of the last look.
    went: Vec<(ChannelId, UserId)>,
    main: Option<AnyWindowHandle>,
    /// Hears the keys that take a call, wherever the keyboard is in Loomis.
    keys: Option<Subscription>,
}

#[cfg(test)]
impl Rings {
    pub(super) fn forget_main(&mut self) {
        self.main = None;
    }

    pub(super) fn main_window(&self) -> Option<AnyWindowHandle> {
        self.main
    }

    pub(super) fn heard(&self) -> Option<Sound> {
        self.sound.as_ref().map(|(sound, _)| *sound)
    }
}

/// What a card says.
struct Card {
    ring: RingComing,
    who: Who,
    does: String,
    place: String,
}

fn height(cards: usize, answers: bool, more: bool) -> f32 {
    #[expect(clippy::cast_precision_loss, reason = "three at most")]
    let (cards, answers) = (
        cards as f32,
        if answers {
            SHORT_ANSWERS.len() as f32
        } else {
            0.
        },
    );
    cards * (CARD + AROUND) + AROUND + answers * ANSWER + if more { MORE } else { 0. }
}

/// Why somebody could not be called.
fn trouble(error: &AuthError) -> &'static str {
    match error {
        AuthError::Server(403) => "You may not call them",
        AuthError::Server(404) => "They cannot be called there any more",
        AuthError::Server(_) => "Calls do not work right now. Try again in a moment.",
        _ => "You\u{2019}re offline. Nobody was called.",
    }
}

impl Workspace {
    /// Follows who calls and who is called: the cards, the ringtone, and what became of it.
    pub(super) fn follow_rings(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.calls.rings.main = Some(window.window_handle());
        let coming = self.engine.model().rings_coming();
        let busy = !coming.is_empty() && !window.is_window_active() && busy::presents();
        let fresh: Vec<RingComing> = coming
            .iter()
            .filter(|ring| !self.calls.rings.told.contains(&key(ring)))
            .copied()
            .collect();
        self.calls.rings.told = coming.iter().map(key).collect();
        if busy && !fresh.is_empty() {
            busy::flash();
        }
        let loud = !busy && coming.iter().any(|ring| !ring.soft);
        let sound = if loud {
            Some(Sound::Ringtone)
        } else {
            self.waits().then_some(Sound::Calling)
        };
        self.ring_with(sound);
        if !busy && !loud && fresh.iter().any(|ring| ring.soft) {
            self.hear(Sound::Message);
        }
        let shown = !busy && !coming.is_empty();
        if shown && !self.calls.rings.shown {
            self.open_cards(window, cx);
        }
        self.calls.rings.shown = shown;
        if coming.is_empty() {
            self.calls.rings.keys = None;
        } else if self.calls.rings.keys.is_none() {
            self.calls.rings.keys = Some(answer_keys(cx));
        }
        let answers = self.calls.rings.answers;
        if !coming.iter().any(|ring| Some(ring.channel) == answers) {
            self.calls.rings.answers = None;
        }
        self.follow_rung(cx);
    }

    /// The call of this person began or ended: whoever waits in it hears that it rings.
    pub(super) fn follow_waiting(&mut self) {
        let rings = self.calls.rings.sound.as_ref();
        if rings.is_none_or(|(sound, _)| *sound != Sound::Ringtone) {
            let sound = self.waits().then_some(Sound::Calling);
            self.ring_with(sound);
        }
    }

    /// Rings with `sound` from now on; what already rings with it goes on.
    fn ring_with(&mut self, sound: Option<Sound>) {
        if self.calls.rings.sound.as_ref().map(|(sound, _)| *sound) != sound {
            // The old one is silent before the new one rings.
            self.calls.rings.sound = None;
            self.calls.rings.sound = sound.map(|sound| (sound, self.ring_sound(sound)));
        }
    }

    fn ring_sound(&mut self, sound: Sound) -> Option<Ringing> {
        let calls = self.prefs.calls();
        if calls.silent.contains(sound.id()) {
            return None;
        }
        let way = self.sound_way();
        (self.calls.sound.ring)(sound, way)
    }

    /// Whether this person is alone in their call and waits for somebody to answer.
    fn waits(&self) -> bool {
        let Some(current) = &self.calls.current else {
            return false;
        };
        let model = self.engine.model();
        let me = model.me();
        let others = model.in_voice(current.channel);
        current.state.stage == Stage::In
            && others.iter().all(|user| *user == me)
            && (model.rings_going(current.channel).iter())
                .any(|ring| ring.state == RingState::Ringing)
    }

    /// Says how it went, unless the call is on the screen and shows that itself.
    fn follow_rung(&mut self, cx: &mut Context<Self>) {
        let (now, over) = {
            let model = self.engine.model();
            let going = model.ringing_into().into_iter();
            let going: Vec<_> = going
                .flat_map(|channel| model.rings_going(channel))
                .collect();
            let live = going.iter().filter(|r| r.state == RingState::Ringing);
            let now: Vec<_> = live.map(|ring| (ring.channel, ring.user)).collect();
            let was = &self.calls.rings.went;
            let over = going.into_iter().filter(|ring| {
                let key = (ring.channel, ring.user);
                was.contains(&key) && !now.contains(&key)
            });
            let over: Vec<_> = over.collect();
            (now, over)
        };
        self.calls.rings.went = now;
        for ring in over {
            if self.shows_call(ring.channel) {
                continue;
            }
            let name = self.person_name(ring.user);
            match ring.state {
                RingState::Declined { said } if said.is_empty() => {
                    self.show_toast(format!("{name} declined"), cx);
                }
                RingState::Declined { said } => {
                    self.show_toast(format!("{name} declined: {said}"), cx);
                }
                RingState::NoAnswer => {
                    self.show_toast(format!("{name} did not answer"), cx);
                }
                _ => {}
            }
        }
    }

    /// The page of the call of `channel` is on the screen.
    fn shows_call(&self, channel: ChannelId) -> bool {
        self.open_conversation() == Some(channel) && self.is_calling(channel)
    }

    /// The one who calls first.
    fn first_ring(&self) -> Option<RingComing> {
        self.engine.model().rings_coming().into_iter().next()
    }

    fn take_first_call(&mut self, cx: &mut Context<Self>) {
        if let Some(ring) = self.first_ring() {
            self.take_call(ring.channel, cx);
        }
    }

    /// Declines the first call; false when nobody calls.
    pub(in crate::views) fn decline_first_call(&mut self, cx: &mut Context<Self>) -> bool {
        let first = self.first_ring();
        if let Some(ring) = &first {
            self.decline_call(ring.channel, "", cx);
        }
        first.is_some()
    }

    /// Answers and joins, and brings Loomis to the front.
    fn take_call(&mut self, channel: ChannelId, cx: &mut Context<Self>) {
        let answer = self.engine.answer_ring(channel, true, String::new());
        let main = self.calls.rings.main;
        let taken = cx.spawn(async move |this, cx| {
            let answer = answer.await;
            let Some(main) = main else {
                return;
            };
            // Loomis may be closing, and the call with it.
            let _ = main.update(cx, |_, window, cx| {
                let _ = this.update(cx, |this, cx| match answer {
                    Ok(Ok(())) => {
                        this.go_in(channel, cx);
                        this.open_channel(channel, window, cx);
                        cx.activate(true);
                        window.activate_window();
                    }
                    Ok(Err(AuthError::Server(_))) => this.show_toast("That call is over", cx),
                    _ => this.show_toast(Why::Offline.text(), cx),
                });
            });
        });
        taken.detach();
        cx.notify();
    }

    fn decline_call(&mut self, channel: ChannelId, said: &str, cx: &mut Context<Self>) {
        self.calls.rings.answers = None;
        let answer = self.engine.answer_ring(channel, false, said.to_owned());
        let sent = !said.is_empty();
        let declined = cx.spawn(async move |this, cx| {
            let answer = answer.await;
            let _ = this.update(cx, |this, cx| {
                // It rings here no more in any case; what was said may be lost.
                if sent && !matches!(answer, Ok(Ok(()))) {
                    this.show_toast(
                        "Your answer was not sent. Write it in the conversation.",
                        cx,
                    );
                }
            });
        });
        declined.detach();
        cx.notify();
    }

    pub(super) fn is_direct(&self, channel: ChannelId) -> bool {
        self.engine.model().direct_with(channel).is_some()
    }

    /// Into the call of `channel`. Whoever calls one person, or is called, expects to be heard:
    /// the microphone is on there.
    pub(in crate::views) fn go_in(&mut self, channel: ChannelId, cx: &mut Context<Self>) {
        if self.is_calling(channel) {
            return;
        }
        self.join_call(channel, cx);
        if self.is_calling(channel) && self.is_direct(channel) {
            self.calls.muted = false;
        }
    }

    /// Whether this person can call `user`: the two may write to each other, and the server has
    /// calls.
    pub(in crate::views) fn may_call(&self, user: UserId) -> bool {
        let model = self.engine.model();
        model.voice_offered() && model.may_ring(direct_channel(model.me(), user), user)
    }

    /// Calls one person: their conversation opens, and this person is in its call. Asks first when
    /// they are away or not to be disturbed.
    pub(in crate::views) fn call_person(
        &mut self,
        user: UserId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !online(&self.engine.watch().borrow()) {
            return self.show_toast("You\u{2019}re offline. Nobody was called.", cx);
        }
        let call = move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            let channel = direct_channel(this.engine.model().me(), user);
            this.message_person(user, window, cx);
            this.ring(channel, vec![user], true, cx);
        };
        let doubt = doubt(&self.engine.model(), user);
        match doubt {
            Some(question) => confirm::ask(question, call, window, cx),
            None => call(self, window, cx),
        }
    }

    /// Rings `users` into the call of `channel`; `enter` for one this person starts with it.
    pub(in crate::views) fn ring(
        &mut self,
        channel: ChannelId,
        users: Vec<UserId>,
        enter: bool,
        cx: &mut Context<Self>,
    ) {
        let asked = self.engine.ring(channel, users.clone());
        self.follow_asked(channel, users, enter, asked, cx);
    }

    /// Makes a private voice channel for this person and `users`, and calls them into it.
    pub(in crate::views) fn call_people(
        &mut self,
        name: String,
        users: Vec<UserId>,
        cx: &mut Context<Self>,
    ) {
        let (channel, asked) = self.engine.call_people(name, users.clone());
        self.follow_asked(channel, users, true, asked, cx);
    }

    fn follow_asked(
        &mut self,
        channel: ChannelId,
        users: Vec<UserId>,
        enter: bool,
        asked: oneshot::Receiver<Result<Vec<NotRung>, AuthError>>,
        cx: &mut Context<Self>,
    ) {
        let main = self.calls.rings.main;
        let rung = cx.spawn(async move |this, cx| {
            let answer = asked.await;
            let _ = this.update(cx, |this, cx| match answer {
                Ok(Ok(refused)) => this.rung(channel, &users, &refused, enter, cx),
                Ok(Err(error)) => this.show_toast(trouble(&error), cx),
                Err(_) => this.show_toast("You\u{2019}re offline. Nobody was called.", cx),
            });
            let Some(main) = main.filter(|_| enter) else {
                return;
            };
            let _ = main.update(cx, |_, window, cx| {
                let _ = this.update(cx, |this, cx| {
                    if this.is_calling(channel) {
                        this.open_channel(channel, window, cx);
                    }
                });
            });
        });
        rung.detach();
    }

    fn rung(
        &mut self,
        channel: ChannelId,
        users: &[UserId],
        refused: &[NotRung],
        enter: bool,
        cx: &mut Context<Self>,
    ) {
        for not in refused {
            let name = self.person_name(not.user);
            let why = match not.why {
                WhyNotRung::InThisCall => continue,
                WhyNotRung::TooOften { .. } => {
                    let again = self.engine.model().ring_again_at(not.user);
                    let when = again.map_or_else(|| "later".to_owned(), moment);
                    format!("You called {name} a few times. Try again at {when}.")
                }
                WhyNotRung::NotInChannel => format!("{name} is not in this channel"),
                WhyNotRung::Unknown => format!("{name} could not be called"),
            };
            self.show_toast(why, cx);
        }
        let lost = refused
            .iter()
            .filter(|not| not.why != WhyNotRung::InThisCall);
        if enter && lost.count() < users.len() {
            self.go_in(channel, cx);
        }
    }

    /// Rings `user` no more.
    pub(in crate::views) fn stop_ring(&mut self, user: UserId, cx: &mut Context<Self>) {
        if let Some(channel) = self.calls.current.as_ref().map(|call| call.channel) {
            drop(self.engine.stop_ringing(channel, Some(user)));
            cx.notify();
        }
    }

    /// Whoever leaves does not go on ringing others into a call that nobody is in.
    pub(super) fn stop_rings(&self, channel: ChannelId) {
        let going = self.engine.model().rings_going(channel);
        if going.iter().any(|ring| ring.state == RingState::Ringing) {
            drop(self.engine.stop_ringing(channel, None));
        }
    }

    pub(super) fn ring_again(&mut self, user: UserId, cx: &mut Context<Self>) {
        if let Some(channel) = self.calls.current.as_ref().map(|call| call.channel) {
            self.ring(channel, vec![user], false, cx);
        }
    }

    pub(super) fn put_ring_away(&mut self, user: UserId, cx: &mut Context<Self>) {
        if let Some(channel) = self.calls.current.as_ref().map(|call| call.channel) {
            self.engine.close_ring(channel, user);
            cx.notify();
        }
    }

    /// Out of a call that nobody answered, and into its conversation.
    pub(super) fn write_instead(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_call(cx);
        self.write_to_channel(window, cx);
    }

    /// Whom this person rings into their call, and how it went for the others.
    pub(super) fn rung_seats(&self, channel: ChannelId) -> Vec<(UserId, Rung)> {
        let model = self.engine.model();
        let inside = model.in_voice(channel);
        let going = model.rings_going(channel).into_iter();
        let going = going.filter(|ring| !inside.contains(&ring.user));
        let going = going.map(|ring| {
            let text = match ring.state {
                RingState::Ringing if ring.in_call => "In another call".to_owned(),
                RingState::Ringing => "Ringing\u{2026}".to_owned(),
                RingState::Accepted => "Joining\u{2026}".to_owned(),
                RingState::Declined { ref said } if said.is_empty() => "Declined".to_owned(),
                RingState::Declined { ref said } => format!("Declined: {said}"),
                RingState::Quiet {
                    until_ms: Some(until),
                } => format!("Do not disturb until {}", moment(until)),
                RingState::Quiet { until_ms: None } => "Do not disturb".to_owned(),
                RingState::NoAnswer | RingState::Unknown => "No answer".to_owned(),
            };
            let live = matches!(ring.state, RingState::Ringing | RingState::Accepted);
            (ring.user, Rung { text, live })
        });
        going.collect()
    }

    fn cards(&self) -> Vec<Card> {
        let model = self.engine.model();
        let coming = model.rings_coming().into_iter();
        let coming = coming.map(|ring| {
            let direct = model.direct_with(ring.channel).is_some();
            let count = model.in_voice(ring.channel).len();
            let place = match (ring.soft, direct, count) {
                (true, ..) => "Accepting leaves your other call".to_owned(),
                (false, true, _) => "Direct call".to_owned(),
                (false, false, 0) => "Nobody else is there yet".to_owned(),
                (false, false, 1) => "1 person is there".to_owned(),
                (false, false, count) => format!("{count} people are there"),
            };
            Card {
                who: self.who_is(&model, ring.by),
                does: if direct {
                    "is calling you".to_owned()
                } else {
                    format!("invites you to {}", bar::name(self, ring.channel))
                },
                place,
                ring,
            }
        });
        coming.collect()
    }

    /// How much the cards need, in design px.
    fn cards_size(&self) -> Size<Pixels> {
        let count = self.engine.model().rings_coming().len();
        let open = self.calls.rings.answers.is_some();
        let high = height(count.clamp(1, CARDS), open, count > CARDS);
        gpui_kit::size(px(WIDTH), px(high))
    }

    fn open_cards(&self, window: &Window, cx: &mut Context<Self>) {
        let room = self.cards_size();
        let display = window.display(cx).or_else(|| cx.primary_display());
        let at = display.as_ref().map(|display| {
            let free = display.visible_bounds();
            let left = free.origin.x + free.size.width - room.width - px(EDGE);
            Bounds::new(point(left, free.origin.y + px(EDGE)), room)
        });
        let options = WindowOptions {
            window_bounds: Some(at.map_or_else(
                || WindowBounds::centered(None, room, cx),
                WindowBounds::Windowed,
            )),
            display_id: display.map(|display| display.id()),
            titlebar: None,
            kind: WindowKind::PopUp,
            focus: false,
            is_resizable: false,
            is_movable: false,
            window_background: WindowBackgroundAppearance::Transparent,
            ..WindowOptions::default()
        };
        let workspace = cx.entity();
        let opens = gpui_kit::open_window(options, cx, move |window, cx| {
            theme::follow(window, cx);
            cx.new(|cx| Cards::new(&workspace, window, cx))
        });
        cx.spawn(async move |this, cx| {
            let opened = opens.await;
            // Loomis may be gone, and the cards go with it.
            let _ = this.update(cx, |this, cx| {
                if opened.is_err()
                    && let Some(card) = this.cards().first()
                {
                    let text = format!("{} {}", card.who.name, card.does);
                    let in_app = format!("{text}. {} answers.", hint("Ctrl+Enter"));
                    if this.screen_is_seen() {
                        this.show_toast(in_app, cx);
                    } else {
                        notify(text, in_app, cx);
                    }
                }
                // Whoever stopped ringing while it opened needs no card.
                cx.notify();
            });
        })
        .detach();
    }
}

/// What to ask before `user` is called, if their status speaks against it. Not when they are in the
/// conversation's call already.
fn doubt(model: &client::Model, user: UserId) -> Option<Question> {
    let shown = model.status(user);
    let effect = match shown.presence {
        Presence::Away => "Their devices ring all the same.",
        Presence::DoNotDisturb => "Nothing rings. They find a missed call.",
        Presence::Online | Presence::InCall | Presence::Offline => return None,
    };
    let channel = direct_channel(model.me(), user);
    if !model.in_voice(channel).is_empty() {
        return None;
    }
    let name = &model.member(user)?.name;
    Some(Question {
        title: format!("Call {name} now?"),
        text: format!("{}. {effect}", status::words(&shown)),
        verb: "Call",
        icon: Icon::Phone,
    })
}

/// Whether Ctrl+Enter sends what someone writes here: then it takes no call, which would open
/// their microphone.
fn sends(window: &mut Window, cx: &mut App) -> bool {
    let forms: [&dyn Action; 4] = [
        &SubmitIssue,
        &SubmitProject,
        &SubmitImport,
        &SubmitWorkspace,
    ];
    if forms
        .iter()
        .any(|form| window.is_action_available(*form, cx))
    {
        return true;
    }
    let written = match window.focused_input(cx) {
        Some(AnyInputState::Input(field)) => field.read(cx).value(),
        Some(AnyInputState::Textarea(field)) => field.read(cx).value(),
        Some(AnyInputState::Editor(field)) => field.read(cx).value(),
        Some(AnyInputState::Otp(_)) | None => return false,
    };
    !written.trim().is_empty()
}

fn answer_keys(cx: &mut Context<Workspace>) -> Subscription {
    let this = cx.weak_entity();
    cx.intercept_keystrokes(move |event, window, cx| {
        let pressed = &event.keystroke;
        if pressed.key == "enter" && pressed.modifiers.secondary(cx) && !sends(window, cx) {
            cx.stop_propagation();
            // Loomis may be closing.
            let _ = this.update(cx, Workspace::take_first_call);
        }
    })
}

/// The window of the cards.
struct Cards {
    workspace: WeakEntity<Workspace>,
    calls: Vec<Card>,
    /// The card whose short answers are open.
    answers: Option<ChannelId>,
    size: Size<Pixels>,
    _follows: [Subscription; 2],
}

impl Beside for Cards {
    fn workspace(&self) -> &WeakEntity<Workspace> {
        &self.workspace
    }
}

impl Cards {
    fn new(workspace: &Entity<Workspace>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let changed = cx.observe_in(workspace, window, |this, workspace, window, cx| {
            let workspace = workspace.read(cx);
            if !workspace.calls.rings.shown {
                return window.remove_window();
            }
            unseen::hide(window, workspace.screen_is_seen());
            (this.calls, this.answers) = (workspace.cards(), workspace.calls.rings.answers);
            let wanted = workspace.cards_size();
            if std::mem::replace(&mut this.size, wanted) != wanted {
                window.resize(wanted);
            }
            cx.notify();
        });
        let gone = cx.observe_release_in(workspace, window, |_, _, window, _| {
            window.remove_window();
        });
        let shown = workspace.read(cx);
        unseen::hide(window, shown.screen_is_seen());
        Self {
            workspace: workspace.downgrade(),
            calls: shown.cards(),
            answers: shown.calls.rings.answers,
            size: shown.cards_size(),
            _follows: [changed, gone],
        }
    }
}

impl Render for Cards {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme::palette(cx);
        let shown = list(self, &p, cx);
        div()
            .size_full()
            .text_color(p.text)
            .font_family(theme::FONT)
            .line_height(gpui_kit::relative(1.3))
            .child(shown)
    }
}

fn list(this: &Cards, p: &Palette, cx: &mut Context<Cards>) -> AnyElement {
    let page = tokens::page(p.mode);
    let cards = &this.calls;
    let more = cards.len().saturating_sub(CARDS);
    let still = cx.reduce_motion();
    let cards: Vec<_> = (cards.iter().take(CARDS))
        .map(|shown| {
            let id = format!("ring-in-{}-{}", shown.ring.channel, shown.ring.by);
            let open = this.answers == Some(shown.ring.channel);
            let card = card(shown, (open, still), p, cx);
            if still {
                card.into_any_element()
            } else {
                motion::fade_rise(id, card, -14.).into_any_element()
            }
        })
        .collect();
    div()
        .id("rings")
        .role(Role::Group)
        .aria_label("Calls for you")
        .size_full()
        .p(px(AROUND))
        .flex()
        .flex_col()
        .gap(px(AROUND))
        .children(cards)
        .when(more > 0, |list| {
            let text = if more == 1 {
                "and 1 more calls".to_owned()
            } else {
                format!("and {more} more call")
            };
            list.child(
                div()
                    .self_center()
                    .px(px(10.))
                    .py(px(3.))
                    .rounded_full()
                    .bg(page.card)
                    .text_size(px(12.))
                    .text_color(page.mu)
                    .child(text),
            )
        })
        .into_any_element()
}

fn card(
    shown: &Card,
    (open, still): (bool, bool),
    p: &Palette,
    cx: &mut Context<Cards>,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let channel = shown.ring.channel;
    let line = |text: &str, ink| {
        div()
            .overflow_hidden()
            .whitespace_nowrap()
            .text_ellipsis()
            .text_size(px(12.5))
            .text_color(ink)
            .child(text.to_owned())
    };
    let words = div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .child(
            line(&shown.who.name, page.tx)
                .text_size(px(15.))
                .font_weight(FontWeight::SEMIBOLD),
        )
        .child(line(&shown.does, page.tx2))
        .child(line(&shown.place, page.mu));
    let who = div()
        .flex()
        .items_center()
        .gap(px(14.))
        .child(motion::ripples(
            shown.who.face(44., p),
            44.,
            page.ok_fg,
            still,
        ))
        .child(words);
    let label = format!("{} {}. {}", shown.who.name, shown.does, shown.place);
    let selector = format!("ring-card-{}", shown.who.first().to_lowercase());
    div()
        .id(format!("ring-card-{channel}"))
        .debug_selector(move || selector)
        .role(Role::AlertDialog)
        .aria_label(label)
        .p(px(16.))
        .rounded(px(16.))
        .bg(page.card)
        .border_1()
        .border_color(page.b2)
        .shadow(ui::hovered(p))
        .flex()
        .flex_col()
        .gap(px(14.))
        .child(who)
        .child(choices(channel, open, &page, cx))
        .when(open, |card| {
            card.child(answers(channel, &page, cx).mt(px(-8.)))
        })
}

/// Decline, with a short answer behind the arrow, and Accept.
fn choices(channel: ChannelId, open: bool, page: &PageColors, cx: &mut Context<Cards>) -> Div {
    let decline = move |this: &mut Workspace, _: &mut Window, cx: &mut Context<Workspace>| {
        this.decline_call(channel, "", cx);
    };
    let arrow = move |this: &mut Workspace, _: &mut Window, cx: &mut Context<Workspace>| {
        let answers = &mut this.calls.rings.answers;
        *answers = (*answers != Some(channel)).then_some(channel);
        cx.notify();
    };
    let accept = move |this: &mut Workspace, _: &mut Window, cx: &mut Context<Workspace>| {
        this.take_call(channel, cx);
    };
    let arrow_icon = if open {
        Icon::ChevronUp
    } else {
        Icon::ChevronDown
    };
    div()
        .flex()
        .gap(px(8.))
        .child(
            wide("ring-decline", "Decline", page.bad_bg, tell(decline), cx)
                .text_color(page.bad_fg)
                .child(ui::icon(Icon::HangUp, 17., page.bad_fg))
                .child("Decline"),
        )
        .child(tip(
            kit::button(
                "ring-answers",
                "Decline with a short answer",
                page,
                tell(arrow),
                cx,
            )
            .px(px(9.))
            .child(ui::icon(arrow_icon, 13., page.mu)),
            "Decline with a short answer",
        ))
        .child(
            wide("ring-accept", "Accept", page.ok_fg, tell(accept), cx)
                .text_color(page.card)
                .child(ui::icon(Icon::Phone, 16., page.card))
                .child("Accept"),
        )
}

fn wide(
    id: &'static str,
    label: &'static str,
    fill: gpui_kit::Rgba,
    press: impl Press<Cards>,
    cx: &mut Context<Cards>,
) -> Stateful<Div> {
    kit::pressable(id.into(), label.into(), press, cx)
        .h(px(36.))
        .px(px(12.))
        .rounded(px(10.))
        .border_1()
        .flex_1()
        .justify_center()
        .gap(px(8.))
        .font_weight(FontWeight::MEDIUM)
        .bg(fill)
        .border_color(transparent_black())
        .hover(move |button| button.bg(fill).opacity(0.88))
}

fn answers(channel: ChannelId, page: &PageColors, cx: &mut Context<Cards>) -> Div {
    let rows = SHORT_ANSWERS.into_iter().enumerate().map(|(at, said)| {
        let hov = page.hov;
        let say = tell(
            move |this: &mut Workspace, _: &mut Window, cx: &mut Context<Workspace>| {
                this.decline_call(channel, said, cx);
            },
        );
        div()
            .id(("ring-answer", at))
            .debug_selector(move || format!("ring-answer-{at}"))
            .role(Role::Button)
            .aria_label(format!("Decline and say: {said}"))
            .tab_index(0)
            .h(px(ANSWER - 2.))
            .px(px(10.))
            .rounded(px(8.))
            .border_1()
            .border_color(transparent_black())
            .flex()
            .items_center()
            .text_size(px(13.))
            .cursor_pointer()
            .hover(move |row| row.bg(hov))
            .focus_visible(|row| row.border_color(FOCUS_RING))
            .on_click(cx.listener(move |this, _, window, cx| say(this, window, cx)))
            .child(said)
    });
    div().flex().flex_col().gap(px(2.)).children(rows)
}
