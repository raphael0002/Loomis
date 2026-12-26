//! What Loomis emails this person, under Preferences: what they have not read in the app.
use std::time::Duration;

use gpui_kit::{Div, Window, prelude::*};
use protocol::EmailChoices;

use super::{
    super::Workspace,
    ask::{self, Got},
    kit,
};
use crate::ui::tokens::PageColors;

/// A group's switch: its id, name and line, and where it stands in the choices.
type Group = (
    &'static str,
    &'static str,
    &'static str,
    fn(&mut EmailChoices) -> &mut bool,
);

const GROUPS: [Group; 4] = [
    (
        "email-tasks",
        "Tasks",
        "Mentions, assignments, comments and moves",
        |to| &mut to.tasks,
    ),
    (
        "email-chat",
        "Messages",
        "Direct messages, mentions and replies",
        |to| &mut to.chat,
    ),
    (
        "email-github",
        "Pull requests",
        "Opened, merged and closed for your tasks",
        |to| &mut to.github,
    ),
    (
        "email-timesheets",
        "Timesheets",
        "Weeks to decide, and decisions on yours",
        |to| &mut to.timesheets,
    ),
];

impl Workspace {
    /// Not while a choice is on its way: the answer could be from before it, and the last one to
    /// arrive asks.
    pub(super) fn ask_email(&mut self, cx: &mut Context<Self>) {
        if self.saving_email > 0 {
            return;
        }
        self.fetch(
            |this| Some(&mut this.people.as_mut()?.email),
            Duration::ZERO,
            async move |auth, token, workspace| auth.email_choices(&token, workspace).await,
            cx,
        );
    }

    /// The switch moves at once, and back when the server did not take it.
    fn toggle_email(&mut self, group: fn(&mut EmailChoices) -> &mut bool, cx: &mut Context<Self>) {
        let people = self.people.as_mut();
        let Some(mut choices) = people.and_then(|people| people.email.here().copied()) else {
            return;
        };
        let on = group(&mut choices);
        *on = !*on;
        if let Some(people) = &mut self.people {
            people.email.got = Got::Here(choices);
            people.email.asking = None;
        }
        self.saving_email += 1;
        cx.notify();
        self.ask_once(
            "Your email choices were not changed.",
            async move |auth, token, workspace| auth.choose_email(&token, workspace, choices).await,
            |this, _: Option<()>, cx| {
                this.saving_email -= 1;
                this.ask_email(cx);
            },
            cx,
        )
        .detach();
    }
}

pub(super) fn part(this: &Workspace, page: &PageColors, cx: &mut Context<Workspace>) -> Div {
    let mut card = kit::card(page);
    if let Some(people) = &this.people {
        let retry = |this: &mut Workspace, _: &mut _, cx: &mut Context<_>| this.ask_email(cx);
        let about = ("email-waiting", "what you get by email");
        card = card.children(ask::waiting(&people.email, about, page, retry, cx));
        if let Some(choices) = people.email.here() {
            for (at, (id, name, line, group)) in GROUPS.into_iter().enumerate() {
                let on = *group(&mut choices.clone());
                let press = move |this: &mut Workspace, _: &mut Window, cx: &mut Context<_>| {
                    this.toggle_email(group, cx);
                };
                let row = kit::setting(name, line, at == 0, page);
                card = card.child(row.child(kit::switch(id, name, on, page, press, cx)));
            }
        }
    }
    kit::part("Email when you have not read it in the app", card)
}
