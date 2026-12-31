//! What Settings and People ask the server for when a page needs it, as it is not in the sync:
//! the audit log, one's own devices, the invite link and what people worked on.
use std::{sync::Arc, time::Duration};

use client::{Auth, AuthError, Connection};
use domain::WorkspaceId;
use gpui_kit::{Div, Role, SharedString, Task, div, prelude::*};

use super::{super::Workspace, Section, kit};
use crate::{scale::px, ui::tokens::PageColors};

/// An answer, and the request for it that is still out.
pub(super) struct Asked<T> {
    pub(super) got: Got<T>,
    pub(super) asking: Option<Task<()>>,
}

pub(super) enum Got<T> {
    Nothing,
    /// There was no server to ask; it is asked once there is.
    Offline,
    Failed,
    Here(T),
}

impl<T> Default for Asked<T> {
    fn default() -> Self {
        Self {
            got: Got::Nothing,
            asking: None,
        }
    }
}

impl<T> Asked<T> {
    pub(super) fn here(&self) -> Option<&T> {
        match &self.got {
            Got::Here(answer) => Some(answer),
            _ => None,
        }
    }

    pub(super) fn here_mut(&mut self) -> Option<&mut T> {
        match &mut self.got {
            Got::Here(answer) => Some(answer),
            _ => None,
        }
    }

    /// Whether nobody asked yet, or the server is back since.
    pub(super) fn wanted(&self, online: bool) -> bool {
        self.asking.is_none()
            && match self.got {
                Got::Nothing => true,
                Got::Offline => online,
                Got::Failed | Got::Here(_) => false,
            }
    }
}

/// Where an answer is kept, while its page is open.
pub(super) type Slot<T> = fn(&mut Workspace) -> Option<&mut Asked<T>>;

impl Workspace {
    /// Whether the server can be asked.
    pub(in crate::views) fn online(&self) -> bool {
        self.engine.watch().borrow().connection == Connection::Online
    }

    /// Asks for what the shown section needs and has not got.
    pub(super) fn ask_second_step(&mut self, cx: &mut Context<Self>) {
        self.fetch(
            |this| Some(&mut this.people.as_mut()?.second_step),
            Duration::ZERO,
            async move |auth, token, _| auth.second_step(&token).await,
            cx,
        );
    }

    /// Notes that the person has one now or has none, as what they press next counts on it, and
    /// asks the server for the rest.
    pub(in crate::views) fn second_step_is(&mut self, on: bool, cx: &mut Context<Self>) {
        let known = (self.people.as_mut()).and_then(|people| people.second_step.here_mut());
        if let Some(step) = known {
            (step.on, step.passed) = (on, on);
        }
        self.ask_second_step(cx);
    }

    pub(super) fn ask_missing(&mut self, cx: &mut Context<Self>) {
        let online = self.online();
        let invites = self.may_invite();
        let Some(people) = &self.people else {
            return;
        };
        match people.section {
            Section::Preferences if people.email.wanted(online) => self.ask_email(cx),
            Section::Members if invites && people.link.wanted(online) => self.ask_link(cx),
            Section::Profile if people.second_step.wanted(online) => self.ask_second_step(cx),
            Section::Security => {
                let wanted = (
                    people.devices.wanted(online),
                    people.second_step.wanted(online),
                );
                if wanted.0 {
                    self.ask_devices(cx);
                }
                if wanted.1 {
                    self.ask_second_step(cx);
                }
            }
            Section::AuditLog if people.log.found.wanted(online) => {
                self.ask_log(Duration::ZERO, cx);
            }
            Section::Files => {
                let storage = &people.storage;
                let past_the_end = storage.past_the_end();
                let wanted = (
                    storage.totals.wanted(online),
                    storage.list.wanted(online),
                    storage.rules.wanted(online),
                );
                if wanted.0 {
                    self.ask_file_totals(Duration::ZERO, cx);
                }
                if past_the_end {
                    self.turn_files_back(cx);
                } else if wanted.1 {
                    self.ask_file_list(Duration::ZERO, cx);
                }
                if wanted.2 {
                    self.ask_file_rules(cx);
                }
            }
            _ => {}
        }
    }

    /// Asks for what `slot` holds, `after` a while, in place of a request still out. What is
    /// there stays until the answer comes.
    pub(super) fn fetch<T, F>(
        &mut self,
        slot: Slot<T>,
        after: Duration,
        request: impl FnOnce(Arc<Auth>, String, WorkspaceId) -> F + 'static,
        cx: &mut Context<Self>,
    ) where
        T: Send + 'static,
        F: Future<Output = Result<T, AuthError>> + Send + 'static,
    {
        let online = self.online();
        let Some(asked) = slot(self) else {
            return;
        };
        if !online {
            asked.got = Got::Offline;
            asked.asking = None;
            return cx.notify();
        }
        asked.asking = Some(cx.spawn(async move |this, cx| {
            if !after.is_zero() {
                cx.background_executor().timer(after).await;
            }
            let Ok(answer) = this.update(cx, |this, _| this.engine.ask(request)) else {
                return;
            };
            let got = match answer.await {
                Ok(Ok(answer)) => Got::Here(answer),
                _ => Got::Failed,
            };
            // The window may be gone, and nobody waits for the answer then.
            let _ = this.update(cx, |this, cx| {
                if let Some(asked) = slot(this) {
                    asked.got = got;
                    asked.asking = None;
                    cx.notify();
                }
            });
        }));
        cx.notify();
    }

    /// Asks the server to do something once, then runs `done`; says `failed` when it did not.
    /// Dropping the task drops the answer, not the request.
    pub(super) fn ask_once<T, F>(
        &mut self,
        failed: &'static str,
        request: impl FnOnce(Arc<Auth>, String, WorkspaceId) -> F,
        done: impl FnOnce(&mut Self, Option<T>, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> Task<()>
    where
        T: Send + 'static,
        F: Future<Output = Result<T, AuthError>> + Send + 'static,
    {
        let answer = self.engine.ask(request);
        cx.spawn(async move |this, cx| {
            let answer = answer.await.ok().and_then(Result::ok);
            // The window may be gone; what was asked is done all the same.
            let _ = this.update(cx, |this, cx| {
                if answer.is_none() {
                    let why = if this.online() {
                        failed.to_owned()
                    } else {
                        format!("You’re offline. {failed}")
                    };
                    this.show_toast(why, cx);
                }
                done(this, answer, cx);
                cx.notify();
            });
        })
    }
}

/// What a card says while there is no answer; `None` once there is one. `what` names it in a
/// sentence, and `retry` asks again.
pub(super) fn waiting<T>(
    asked: &Asked<T>,
    (id, what): (&'static str, &str),
    page: &PageColors,
    retry: impl kit::Press,
    cx: &mut Context<Workspace>,
) -> Option<Div> {
    let failed = matches!(asked.got, Got::Failed) && asked.asking.is_none();
    let text: SharedString = match asked.got {
        Got::Here(_) => return None,
        Got::Offline => format!("You’re offline. Loomis shows {what} once it reconnects.").into(),
        Got::Failed if failed => format!("Loomis could not load {what}.").into(),
        Got::Nothing | Got::Failed => format!("Loading {what}…").into(),
    };
    let words = div()
        .id(id)
        .role(if failed { Role::Alert } else { Role::Status })
        .aria_label(text.clone())
        .flex_1()
        .min_w(px(200.))
        .text_size(px(13.))
        .text_color(page.mu)
        .child(text);
    let again = failed.then(|| {
        kit::button(format!("{id}-retry"), "Try again", page, retry, cx).child("Try again")
    });
    Some(
        div()
            .min_h(px(62.))
            .px(px(16.))
            .py(px(12.))
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(12.))
            .child(words)
            .children(again),
    )
}
