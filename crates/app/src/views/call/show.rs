//! Showing the own screen or camera in the call: asking the server for the place, and ending it,
//! which counts at once and whatever the server says.
use client::AuthError;
use domain::{ChannelId, Show, Shows, UserId, can_share_screen};
use gpui_kit::{Context, Task, Window};
use protocol::{Here, ShowInCall};
use voice::{Camera, Kind, NotShown, Share, Showing, Stage};

use super::super::Workspace;

/// What this person shows, or is about to.
#[derive(Default)]
pub(super) struct Shown {
    /// What the others were last told to see, by the server.
    known: Shows,
    /// Waits for the server.
    asks: Option<Task<()>>,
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
    pub(super) const fn own_shows(&self) -> Shows {
        Shows {
            screen: self.calls.share.is_some(),
            camera: self.calls.camera.is_some(),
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
        if self.calls.share.is_some() {
            self.stop_sharing(cx);
        } else if self.may_press(Show::Screen, cx) {
            self.pick_screen(window, cx);
        }
    }

    /// The button for the camera: turns it off, or shows this person first what it sees.
    pub(super) fn press_camera(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.calls.camera.is_some() {
            self.stop_camera(cx);
        } else if self.may_press(Show::Camera, cx) {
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
        let answer = self.tell_shown(channel, show, true);
        self.calls.shown.asks = Some(cx.spawn(async move |this, cx| {
            let answer = answer.await;
            // The window may be gone, and the call with it.
            let _ = this.update(cx, |this, cx| match answer {
                Ok(Ok(())) => {
                    // What was over before does not end this.
                    this.follow_shown(cx);
                    start(this, cx);
                }
                Ok(Err(error)) => {
                    this.camera_arrived(false, cx);
                    this.show_toast(refused(show, &error), cx);
                }
                Err(_) => {
                    this.camera_arrived(false, cx);
                    this.show_toast("Loomis is offline.", cx);
                }
            });
        }));
    }

    fn tell_shown(
        &self,
        channel: ChannelId,
        show: Show,
        on: bool,
    ) -> tokio::sync::oneshot::Receiver<Result<(), AuthError>> {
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
            this.calls.share = Some(share);
            this.pass_setup(cx);
            this.open_signs(&title, cx);
        };
        self.ask_to_show(Show::Screen, start, cx);
    }

    pub(super) fn turn_camera_on(&mut self, camera: Camera, cx: &mut Context<Self>) {
        let start = |this: &mut Self, cx: &mut Context<Self>| {
            this.calls.camera = Some(camera);
            this.pass_setup(cx);
        };
        self.ask_to_show(Show::Camera, start, cx);
    }

    pub(super) fn stop_sharing(&mut self, cx: &mut Context<Self>) {
        if self.calls.share.take().is_none() {
            return;
        }
        self.pass_setup(cx);
        self.give_back(Show::Screen);
    }

    pub(super) fn stop_camera(&mut self, cx: &mut Context<Self>) {
        if self.calls.camera.take().is_none() {
            return;
        }
        self.pass_setup(cx);
        self.follow_films(cx);
        self.give_back(Show::Camera);
    }

    fn give_back(&self, show: Show) {
        if let Some(call) = &self.calls.current {
            // It goes on without anyone who waits; the server sees for itself who left.
            drop(self.tell_shown(call.channel, show, false));
        }
    }

    /// Ends all of it, also what was only about to begin.
    pub(super) fn stop_showing(&mut self, cx: &mut Context<Self>) {
        self.calls.shown.asks = None;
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
        let (screen, camera) = (state.screen, state.camera);
        if let (Showing::Failed(why), Some(share)) = (screen, self.calls.share) {
            self.stop_sharing(cx);
            let kind = Some(share.source.kind);
            self.show_toast(ended(Show::Screen, kind, why), cx);
        }
        // The preview ran until now: the same camera goes on in the call without a break.
        if matches!(camera, Showing::On | Showing::Failed(_)) {
            self.camera_arrived(true, cx);
        }
        if let (Showing::Failed(why), Some(_)) = (camera, &self.calls.camera) {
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
        let before = std::mem::replace(&mut self.calls.shown.known, now);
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
