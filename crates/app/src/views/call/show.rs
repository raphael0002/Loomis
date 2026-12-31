//! Showing the own screen or camera in the call: asking the server for the place, and ending it,
//! which counts at once and whatever the server says.
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};

use client::AuthError;
use domain::{ChannelId, Show, Shows, UserId, can_share_screen};
use gpui_kit::{Context, Window};
use protocol::{Here, ShowInCall};
use tokio::sync::oneshot;
use voice::{Camera, Kind, NotShown, Share, Showing, Stage};

use super::super::Workspace;

/// So long the news of the server may still be about what was shown before.
const SETTLES: Duration = Duration::from_secs(3);

type Answer = oneshot::Receiver<Result<(), AuthError>>;

/// What this person shows, or is about to.
#[derive(Default)]
pub(super) struct Shown {
    /// What the others were last told to see, by the server.
    known: Shows,
    /// When the server last gave a place.
    since: Option<Instant>,
    /// What waits for the server, each with its number: an answer that nobody waits for any more
    /// starts nothing.
    asks: BTreeMap<Show, u32>,
    count: u32,
    /// The places that were given back last. The next is asked for once the server heard of it.
    back: BTreeMap<Show, Answer>,
}

impl Shown {
    /// A number that was never given before.
    const fn next(&mut self) -> u32 {
        self.count += 1;
        self.count
    }
}

/// Why the server gave no place.
const fn refused(show: Show, error: &AuthError) -> &'static str {
    match (error, show) {
        (AuthError::Server(409), Show::Screen) => {
            "Two people share their screen already. One of them has to stop first."
        }
        (AuthError::Server(409), Show::Camera) => {
            "Camera is full: nine are on already. One of them has to go off first."
        }
        (AuthError::Server(403), Show::Screen) => {
            "You can\u{2019}t share your screen in this call."
        }
        (AuthError::Server(403), Show::Camera) => "You can\u{2019}t turn on a camera in this call.",
        (AuthError::Server(_), _) => "The call did not take it. Try again in a moment.",
        _ => "Loomis is offline. Try again when you are connected.",
    }
}

/// Why nothing is shown any more, and what to do about it.
pub(super) const fn ended(show: Show, kind: Option<Kind>, why: NotShown) -> &'static str {
    let mac = crate::keys::MAC;
    match (show, why) {
        (Show::Screen, NotShown::Gone) => match kind {
            Some(Kind::Window) => "You stopped sharing: the window is closed.",
            _ => "You stopped sharing: the screen is gone.",
        },
        (Show::Screen, NotShown::Refused) if mac => {
            "Loomis may not see your screen. Allow it in System Settings, Privacy & Security, \
             Screen & System Audio Recording."
        }
        (Show::Screen, NotShown::Refused) => {
            "Windows does not let Loomis show this. Try another window or the whole screen."
        }
        (Show::Screen, NotShown::Unsent) => {
            "Your screen could not be sent. Share it again in a moment."
        }
        (Show::Camera, NotShown::Gone) => "No camera found. Plug one in and turn it on again.",
        (Show::Camera, NotShown::Refused) if mac => {
            "Loomis may not use the camera. Allow it in System Settings, Privacy & Security, Camera."
        }
        (Show::Camera, NotShown::Refused) => {
            "Loomis cannot use the camera. Close other programs that use it, or allow it in Windows \
             Settings, Privacy & security, Camera."
        }
        (Show::Camera, NotShown::Unsent) => {
            "Your camera could not be sent. Turn it on again in a moment."
        }
    }
}

impl Workspace {
    /// Whether this person may show a screen or a camera in `channel`'s call.
    pub(super) fn may_show(&self, channel: ChannelId) -> bool {
        let model = self.engine.model();
        let place = model.actor(None).zip(model.room(channel));
        place.is_some_and(|(actor, room)| can_share_screen(&actor, room))
    }

    /// What this person shows, as this computer knows it: before the server says it.
    pub(super) fn own_shows(&self) -> Shows {
        Shows {
            screen: self.calls.share.is_some(),
            camera: self.calls.camera.is_some()
                || self.calls.shown.asks.contains_key(&Show::Camera),
        }
    }

    /// What `user` shows in the call of `channel`.
    pub(in crate::views) fn shows_in(&self, user: UserId, channel: ChannelId) -> Shows {
        let model = self.engine.model();
        let call = model.in_call(user).filter(|call| call.channel == channel);
        call.map_or_else(Shows::default, |call| call.shows)
    }

    /// Whether the others see a screen or camera of this computer.
    pub(super) const fn shows_something(&self) -> bool {
        self.calls.share.is_some() || self.calls.camera.is_some()
    }

    /// Whether the others see a whole screen of this computer.
    pub(in crate::views) fn screen_is_seen(&self) -> bool {
        let share = self.calls.share.as_ref();
        share.is_some_and(|share| share.source.kind == Kind::Screen)
    }

    /// The button for the screen: ends the sharing, or asks what to share.
    pub(super) fn press_share(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_wanted(Show::Screen) {
            self.stop_sharing(cx);
        } else if self.may_press(Show::Screen, cx) {
            self.pick_screen(window, cx);
        }
    }

    /// Asks what to share instead of what is shared now.
    pub(super) fn change_share(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.may_press(Show::Screen, cx) {
            self.pick_screen(window, cx);
        }
    }

    /// The button for the camera: turns it off, or on. Unless they said not to, this person first
    /// sees what it shows.
    pub(super) fn press_camera(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_wanted(Show::Camera) {
            self.stop_camera(cx);
        } else if self.may_press(Show::Camera, cx) {
            if self.prefs.calls().camera_at_once {
                self.start_camera(cx);
            } else {
                self.try_camera(window, cx);
            }
        }
    }

    /// Which camera: with a look at what it shows, for which one that is on goes off.
    pub(super) fn choose_camera(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.may_press(Show::Camera, cx) {
            self.stop_camera(cx);
            self.try_camera(window, cx);
        }
    }

    fn may_press(&mut self, show: Show, cx: &mut Context<Self>) -> bool {
        let Some(call) = &self.calls.current else {
            return false;
        };
        let text = if !self.may_show(call.channel) {
            refused(show, &AuthError::Server(403))
        } else if call.state.stage == Stage::In {
            return true;
        } else {
            "You are not in the call yet."
        };
        self.show_toast(text, cx);
        false
    }

    /// Whether this person shows it, or waits for the server to let them.
    fn is_wanted(&self, show: Show) -> bool {
        self.own_shows().has(show) || self.calls.shown.asks.contains_key(&show)
    }

    /// Asks the server for a place, and then does `start`.
    fn ask_to_show(
        &mut self,
        show: Show,
        start: impl FnOnce(&mut Self, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        let Some(channel) = self.calls.current.as_ref().map(|call| call.channel) else {
            return;
        };
        let shown = &mut self.calls.shown;
        let number = shown.next();
        shown.asks.insert(show, number);
        let back = shown.back.remove(&show);
        cx.spawn(async move |this, cx| {
            if let Some(back) = back {
                // Only the order counts.
                let _ = back.await;
            }
            // The window may be gone, and the call with it.
            let Ok(answer) = this.update(cx, |this, _| this.tell_shown(channel, show, true)) else {
                return;
            };
            let answer = answer.await;
            let _ = this.update(cx, |this, cx| {
                if this.calls.shown.asks.get(&show) != Some(&number) {
                    // Nobody waits for it any more, but the place may be theirs.
                    if !this.is_wanted(show) {
                        this.give_back(show);
                    }
                    return;
                }
                this.calls.shown.asks.remove(&show);
                let refusal = match answer {
                    Ok(Ok(())) => {
                        this.calls.shown.since = Some(Instant::now());
                        return start(this, cx);
                    }
                    Ok(Err(error)) => refused(show, &error),
                    Err(_) => "Loomis is offline.",
                };
                if show == Show::Camera {
                    this.camera_arrived(false, cx);
                }
                this.show_toast(refusal, cx);
            });
        })
        .detach();
    }

    fn tell_shown(&self, channel: ChannelId, show: Show, on: bool) -> Answer {
        self.engine.ask(async move |auth, token, workspace| {
            let ask = ShowInCall {
                workspace,
                channel,
                show,
                on,
            };
            auth.show_in_call(&token, ask).await
        })
    }

    /// Shows `share` to the call. `title` is the name of the window.
    pub(super) fn share(&mut self, share: Share, title: String, cx: &mut Context<Self>) {
        let start = move |this: &mut Self, cx: &mut Context<Self>| {
            let turn = this.calls.shown.next();
            this.calls.share = Some(Share { turn, ..share });
            this.pass_setup(cx);
            this.open_signs(&title, cx);
        };
        self.ask_to_show(Show::Screen, start, cx);
    }

    /// Shows `share` in the place of what is shared now, which the server knows of already.
    pub(super) fn share_other(&mut self, share: Share, title: &str, cx: &mut Context<Self>) {
        let now = self.calls.share.map_or(0, |share| share.turn);
        if self.calls.share != Some(Share { turn: now, ..share }) {
            let turn = self.calls.shown.next();
            self.calls.share = Some(Share { turn, ..share });
            self.pass_setup(cx);
            self.open_signs(title, cx);
        }
    }

    pub(super) fn turn_camera_on(&mut self, device: Option<String>, cx: &mut Context<Self>) {
        let start = |this: &mut Self, cx: &mut Context<Self>| {
            let turn = this.calls.shown.next();
            this.calls.camera = Some(Camera { device, turn });
            this.pass_setup(cx);
        };
        self.ask_to_show(Show::Camera, start, cx);
    }

    /// Ends it, also when it was only about to begin.
    pub(super) fn stop_sharing(&mut self, cx: &mut Context<Self>) {
        self.calls.shown.asks.remove(&Show::Screen);
        if self.calls.share.take().is_some() {
            self.pass_setup(cx);
            self.give_back(Show::Screen);
        }
    }

    pub(super) fn stop_camera(&mut self, cx: &mut Context<Self>) {
        self.calls.warm = None;
        let asked = self.calls.shown.asks.remove(&Show::Camera).is_some();
        let on = self.calls.camera.take().is_some();
        if on {
            self.pass_setup(cx);
        }
        if on || asked {
            self.follow_films(cx);
            cx.notify();
        }
        if on {
            self.give_back(Show::Camera);
        }
    }

    fn give_back(&mut self, show: Show) {
        // The server sees for itself who left.
        if let Some(call) = &self.calls.current {
            let heard = self.tell_shown(call.channel, show, false);
            self.calls.shown.back.insert(show, heard);
        }
    }

    /// Ends all of it, also what was only about to begin.
    pub(super) fn stop_showing(&mut self, cx: &mut Context<Self>) {
        self.close_showing(cx);
        self.stop_sharing(cx);
        self.stop_camera(cx);
    }

    /// Nobody is at a computer that is locked or asleep to see what it shows.
    pub(in crate::views) fn follow_place(&mut self, here: Here, cx: &mut Context<Self>) {
        if here == Here::LOCKED || here == Here::ASLEEP {
            let shown = self.shows_something();
            self.stop_showing(cx);
            if shown {
                self.show_toast("Your screen and camera went off while you were away.", cx);
            }
        }
    }

    /// The call says how it goes with what is shown.
    pub(super) fn follow_showing(&mut self, cx: &mut Context<Self>) {
        let Some(state) = self.calls.current.as_ref().map(|call| &call.state) else {
            return;
        };
        // What it says about one from before does not end what is shown now.
        let turn = self.calls.share.map(|share| share.turn);
        let screen = (turn == Some(state.screen_turn)).then_some(state.screen);
        let turn = self.calls.camera.as_ref().map(|camera| camera.turn);
        let camera = (turn == Some(state.camera_turn)).then_some(state.camera);
        if let (Some(Showing::Failed(why)), Some(share)) = (screen, self.calls.share) {
            self.stop_sharing(cx);
            let kind = Some(share.source.kind);
            self.show_toast(ended(Show::Screen, kind, why), cx);
        }
        // The preview ran until now: the same camera goes on in the call without a break.
        if matches!(camera, Some(Showing::On | Showing::Failed(_))) {
            self.camera_arrived(true, cx);
        }
        if let Some(Showing::Failed(why)) = camera {
            self.stop_camera(cx);
            self.show_toast(ended(Show::Camera, None, why), cx);
        }
    }

    /// The server took something away: the right to it is gone.
    pub(super) fn follow_shown(&mut self, cx: &mut Context<Self>) {
        let now = {
            let model = self.engine.model();
            // Without a connection nothing is known about anyone.
            let Some(call) = model.in_call(model.me()) else {
                return;
            };
            call.shows
        };
        let shown = &mut self.calls.shown;
        let before = shown.known;
        shown.known = now;
        if shown.since.is_some_and(|since| since.elapsed() < SETTLES) {
            // Judged once it settled.
            for show in Show::ALL {
                let known = before.has(show) || now.has(show);
                shown.known = shown.known.with(show, known);
            }
            return;
        }
        let lost = |show| before.has(show) && !now.has(show);
        if lost(Show::Screen) && self.calls.share.is_some() {
            self.stop_sharing(cx);
            self.show_toast(
                "You can\u{2019}t share your screen in this call any more.",
                cx,
            );
        }
        if lost(Show::Camera) && self.calls.camera.is_some() {
            self.stop_camera(cx);
            self.show_toast(
                "You can\u{2019}t use your camera in this call any more.",
                cx,
            );
        }
    }
}

#[cfg(test)]
mod tests;
