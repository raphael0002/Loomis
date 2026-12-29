//! Keeping someone out: for a while from writing and speaking, from one channel, or from the whole
//! workspace. All say who and why, and all can be taken back.
use domain::{ChannelId, REASON_MAX, TIME_OUTS_MS, UserId, WIPE_DAYS, moderation_reason};
use gpui_kit::{AnyElement, Window, prelude::*};
use protocol::Op;

use super::{
    super::super::{Workspace, menu::Text, planning::moment},
    Choice, Form, Frame, Kind, Name, Pop, Wrong, choice, field, fields, frame,
};
use crate::{icons::Icon, ui::tokens::PageColors};

/// How the lengths of a time out are called, in their order.
const LENGTHS: [&str; TIME_OUTS_MS.len()] =
    ["5 minutes", "10 minutes", "1 hour", "1 day", "1 week"];
/// The one taken unless another is.
const USUAL: usize = 1;
/// What a ban does to what they wrote: nothing, or as many days of it as `WIPE_DAYS` says.
const WIPES: [&str; WIPE_DAYS.len() + 1] =
    ["Keep them", "Delete the last day", "Delete the last 7 days"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::views) enum Step {
    TimeOut,
    BanFromChannel(ChannelId),
    Suspend,
    BanFromWorkspace,
}

impl Step {
    const fn verb(self) -> &'static str {
        match self {
            Self::TimeOut => "Time out",
            Self::Suspend => "Suspend",
            Self::BanFromChannel(_) | Self::BanFromWorkspace => "Ban",
        }
    }

    /// How a menu offers it.
    pub(in crate::views) const fn offer(self) -> (&'static str, Icon) {
        match self {
            Self::TimeOut => ("Time out\u{2026}", Icon::Clock),
            Self::BanFromChannel(_) => ("Ban from this channel\u{2026}", Icon::Ban),
            Self::Suspend => ("Suspend\u{2026}", Icon::Suspend),
            Self::BanFromWorkspace => ("Ban from the workspace\u{2026}", Icon::Ban),
        }
    }

    /// What it does, for whoever is about to do it.
    const fn about(self) -> &'static str {
        match self {
            Self::TimeOut => {
                "They can read, but not write, react or speak in any channel until it ends. Their \
                 tasks and their time tracking go on."
            }
            Self::BanFromChannel(_) => {
                "They leave the channel and its call, and can\u{2019}t read or join it until you \
                 lift the ban."
            }
            Self::Suspend => {
                "They are signed out straight away and can\u{2019}t sign in, and scripts that use \
                 their API tokens stop for good. Their tasks and time stay. You can let them back \
                 in later."
            }
            Self::BanFromWorkspace => {
                "They are signed out straight away, and no invitation or link lets their email \
                 address in again until you lift the ban. Their tasks and time stay."
            }
        }
    }
}

pub(super) struct Moderate {
    step: Step,
    user: UserId,
    length: usize,
    wipe: usize,
}

impl Step {
    /// Whether it can delete what they wrote, too.
    const fn wipes(self) -> bool {
        matches!(self, Self::BanFromChannel(_) | Self::BanFromWorkspace)
    }

    /// Deletes what they wrote in the last `days` where they are banned.
    const fn wipe(self, user: UserId, days: u8) -> Op {
        let channel = match self {
            Self::BanFromChannel(channel) => Some(channel),
            _ => None,
        };
        Op::WipeMessages {
            user,
            channel,
            days: Some(days),
        }
    }
}

impl Workspace {
    /// Whether this person may do `step` to `user`.
    pub(in crate::views) fn may_moderate(&self, step: Step, user: UserId) -> bool {
        let channel = match step {
            Step::BanFromChannel(channel) => Some(channel),
            _ => None,
        };
        let powers = self.engine.model().powers(channel, user);
        match step {
            Step::TimeOut => powers.time_out,
            Step::BanFromChannel(_) => powers.ban,
            Step::Suspend => powers.suspend,
            Step::BanFromWorkspace => powers.ban_workspace,
        }
    }

    pub(in crate::views) fn open_moderation(
        &mut self,
        step: Step,
        user: UserId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let kind = Kind::Moderate(Moderate {
            step,
            user,
            length: USUAL,
            wipe: 0,
        });
        let form = Form::new(kind, &[Name::Reason], window, cx);
        self.show_form(form, Name::Reason, window, cx);
        // Whoever is signed out loses what they had open: Enter alone must not do that.
        if matches!(step, Step::Suspend | Step::BanFromWorkspace)
            && let Some(form) = &self.form
        {
            form.ends.first.focus(window, cx);
        }
    }

    /// Does it, with an Undo.
    pub(super) fn save_moderation(&mut self, cx: &mut Context<Self>) -> Result<bool, Wrong> {
        let Some(form) = &self.form else {
            return Ok(true);
        };
        let Kind::Moderate(moderate) = &form.kind else {
            return Ok(true);
        };
        let Moderate {
            step,
            user,
            length,
            wipe,
        } = *moderate;
        let days = wipe.checked_sub(1).and_then(|at| WIPE_DAYS.get(at));
        let wipe = days
            .filter(|_| step.wipes())
            .map(|days| step.wipe(user, *days));
        let typed = form.text(Name::Reason, cx);
        let Ok(reason) = moderation_reason(&typed) else {
            return Err(vec![(Name::Reason, "Shorten this to 200 characters.")]);
        };
        let reason = reason.to_owned();
        let until = client::now_ms() + TIME_OUTS_MS.get(length).copied().unwrap_or(TIME_OUTS_MS[0]);
        let name = self.person_name(user);
        let (op, said) = match step {
            Step::TimeOut => {
                let op = Op::TimeOut {
                    user,
                    until_ms: Some(until),
                    reason,
                };
                (op, format!("{name} is timed out until {}", moment(until)))
            }
            Step::BanFromChannel(channel) => {
                let op = Op::BanFromChannel {
                    channel,
                    user,
                    on: true,
                    reason,
                };
                (op, format!("{name} is banned from this channel"))
            }
            Step::Suspend => {
                let op = Op::ArchiveMember {
                    user,
                    archived: true,
                    reason,
                };
                (op, format!("{name} is suspended"))
            }
            Step::BanFromWorkspace => {
                let op = Op::BanFromWorkspace {
                    user,
                    on: true,
                    until_ms: None,
                    reason,
                };
                (op, format!("{name} is banned"))
            }
        };
        // Before the ban: whoever is banned is nobody's to moderate any more.
        let Some(undo) = self.edit(wipe.into_iter().chain([op]).collect(), cx) else {
            return Ok(false);
        };
        self.show_undo(said, undo, cx);
        Ok(true)
    }

    /// Takes `step` back; the toast can set it again.
    pub(in crate::views) fn lift(&mut self, step: Step, user: UserId, cx: &mut Context<Self>) {
        let name = self.person_name(user);
        let reason = String::new();
        let (op, said) = match step {
            Step::TimeOut => {
                let op = Op::TimeOut {
                    user,
                    until_ms: None,
                    reason,
                };
                (op, format!("{name} can write and speak again"))
            }
            Step::BanFromChannel(channel) => {
                let op = Op::BanFromChannel {
                    channel,
                    user,
                    on: false,
                    reason,
                };
                (op, format!("{name} can join this channel again"))
            }
            Step::Suspend => {
                let op = Op::ArchiveMember {
                    user,
                    archived: false,
                    reason,
                };
                (op, format!("{name} can sign in again"))
            }
            Step::BanFromWorkspace => {
                let op = Op::BanFromWorkspace {
                    user,
                    on: false,
                    until_ms: None,
                    reason,
                };
                (op, format!("{name} can sign in again"))
            }
        };
        if let Some(undo) = self.edit(vec![op], cx) {
            self.show_undo(said, undo, cx);
        }
    }
}

impl Moderate {
    pub(super) fn may(&self, this: &Workspace) -> bool {
        this.may_moderate(self.step, self.user)
    }
}

pub(super) fn render(
    this: &Workspace,
    (form, moderate): (&Form, &Moderate),
    page: &PageColors,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let name = this.person_name(moderate.user);
    let title = match moderate.step {
        Step::BanFromChannel(_) => format!("Ban {name} from this channel?"),
        step => format!("{} {name}?", step.verb()),
    };
    let long = (moderate.step == Step::TimeOut).then(|| {
        let items = LENGTHS.into_iter().enumerate().map(|(at, name)| {
            let text = Text {
                name: name.to_owned(),
                ..Text::default()
            };
            (text, at == moderate.length)
        });
        let length = Choice {
            pop: Pop::Length,
            id: "form-length",
            title: "How long",
            value: LENGTHS
                .get(moderate.length)
                .copied()
                .unwrap_or_default()
                .to_owned(),
            items: items.collect(),
        };
        let pick = |this: &mut Workspace, at: usize, _: &mut Window, _: &mut Context<Workspace>| {
            if let Some(form) = &mut this.form
                && let Kind::Moderate(moderate) = &mut form.kind
            {
                moderate.length = at;
            }
        };
        choice(form, length, pick, page, window, cx)
    });
    let wipes = moderate.step.wipes().then(|| {
        let items = WIPES.into_iter().enumerate().map(|(at, name)| {
            let text = Text {
                name: name.to_owned(),
                ..Text::default()
            };
            (text, at == moderate.wipe)
        });
        let messages = Choice {
            pop: Pop::Wipe,
            id: "form-wipe",
            title: "Their messages",
            value: WIPES
                .get(moderate.wipe)
                .copied()
                .unwrap_or_default()
                .to_owned(),
            items: items.collect(),
        };
        let pick = |this: &mut Workspace, at: usize, _: &mut Window, _: &mut Context<Workspace>| {
            if let Some(form) = &mut this.form
                && let Kind::Moderate(moderate) = &mut form.kind
            {
                moderate.wipe = at;
            }
        };
        choice(form, messages, pick, page, window, cx)
    });
    let help = format!("They see it. Up to {REASON_MAX} characters.");
    let reason = field(
        form,
        Name::Reason,
        None,
        Some(help.into()),
        page,
        window,
        cx,
    );
    let about = Frame {
        id: "moderation",
        title,
        line: moderate.step.about().to_owned(),
        save: moderate.step.verb(),
    };
    let body = fields(page).children(long).children(wipes).child(reason);
    frame(form, about, body, None, page, window, cx)
}
