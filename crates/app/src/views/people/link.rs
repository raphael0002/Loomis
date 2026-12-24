//! The invite link under Members (`Settings.dc.html:125`): people with an address at the
//! company's own domain let themselves in with it.
use std::time::Duration;

use domain::{RoleKind, can_invite};
use gpui_kit::{ClipboardItem, Div, Role, Window, div, prelude::*};
use protocol::{InviteLink, InviteLinkChange};

use super::{
    super::{
        Workspace,
        confirm::{self, Question},
        planning::{date_text, day_at, today},
    },
    ask::{self, Got},
    kit,
};
use crate::{
    icons::Icon,
    scale::px,
    theme::{self, Palette},
    ui::{self, tokens::PageColors},
};

const NAME: &str = "Invite link";

impl Workspace {
    pub(super) fn may_invite(&self) -> bool {
        let model = self.engine.model();
        model.actor(None).is_some_and(|actor| can_invite(&actor))
    }

    pub(super) fn ask_link(&mut self, cx: &mut Context<Self>) {
        self.fetch(
            |this| Some(&mut this.people.as_mut()?.link),
            Duration::ZERO,
            async move |auth, token, workspace| auth.invite_link(&token, workspace).await,
            cx,
        );
    }

    /// Asks before the link people may hold stops working.
    fn ask_link_off(change: InviteLinkChange, window: &mut Window, cx: &mut Context<Self>) {
        let (title, verb) = match change {
            InviteLinkChange::Reset => ("Replace the invite link?", "Replace link"),
            _ => ("Turn off the invite link?", "Turn off"),
        };
        let question = Question {
            title: title.to_owned(),
            text: "Nobody can join with the link you shared before. People who joined stay."
                .to_owned(),
            verb,
            icon: Icon::Link,
        };
        let yes = move |this: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
            this.change_invite_link(change, cx);
        };
        confirm::ask(question, yes, window, cx);
    }

    fn change_invite_link(&mut self, change: InviteLinkChange, cx: &mut Context<Self>) {
        let done = match change {
            InviteLinkChange::On => "The invite link is on",
            InviteLinkChange::Off => "The invite link is off",
            InviteLinkChange::Reset => "The old link no longer works",
        };
        self.ask_once(
            "The invite link was not changed.",
            async move |auth, token, workspace| {
                auth.change_invite_link(&token, workspace, change).await
            },
            move |this, link: Option<InviteLink>, cx| {
                let Some(link) = link else {
                    // Someone else may have changed it meanwhile.
                    return this.ask_link(cx);
                };
                if let Some(people) = &mut this.people {
                    people.link.got = Got::Here(link);
                }
                this.show_toast(done, cx);
            },
            cx,
        )
        .detach();
    }

    fn copy_invite_link(&mut self, cx: &mut Context<Self>) {
        let link = (self.people.as_ref()).and_then(|people| people.link.here()?.url.clone());
        if let Some(link) = link {
            cx.write_to_clipboard(ClipboardItem::new_string(link));
            self.show_toast("Invite link copied", cx);
        }
    }
}

/// The card, for people who invite others.
pub(super) fn card(this: &Workspace, p: &Palette, cx: &mut Context<Workspace>) -> Option<Div> {
    let people = this.people.as_ref().filter(|_| this.may_invite())?;
    Some(kit::zone("invite-link", p, |_, page| {
        let retry = |this: &mut Workspace, _: &mut _, cx: &mut Context<_>| this.ask_link(cx);
        let about = ("invite-link-waiting", "the invite link");
        let waiting = ask::waiting(&people.link, about, page, retry, cx);
        let link = people.link.here();
        let shown = link.map(|link| shown(this, link, page, cx));
        kit::card(page).children(waiting).children(shown)
    }))
}

fn shown(
    this: &Workspace,
    link: &InviteLink,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Div {
    let Some(domain) = &link.domain else {
        let about = "It lets in everyone with an address at your company. The owner’s address is \
                    at a public mail service, so there is no company to go by.";
        return kit::setting(NAME, about, true, page).child(kit::plain("Not available", page));
    };
    let role = {
        let model = this.engine.model();
        let mut roles = model.roles().into_iter();
        let role = roles.find(|role| role.kind == RoleKind::Member);
        role.map_or_else(String::new, |role| {
            format!(" They get the {} role.", role.name)
        })
    };
    let about = format!("Anyone with an @{domain} email can join with this link.{role}");
    let on = link.url.is_some();
    let press = move |this: &mut Workspace, window: &mut _, cx: &mut Context<_>| {
        if on {
            Workspace::ask_link_off(InviteLinkChange::Off, window, cx);
        } else {
            this.change_invite_link(InviteLinkChange::On, cx);
        }
    };
    let switch = kit::switch("invite-link-on", NAME, on, page, press, cx);
    let address = (link.url.as_ref()).map(|url| address(url, link.expires_ms, page, cx));
    div()
        .child(kit::setting(NAME, about, true, page).child(switch))
        .children(address)
}

/// The link itself, with what can be done with it.
fn address(
    url: &str,
    expires_ms: Option<i64>,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Div {
    let copy = |this: &mut Workspace, _: &mut _, cx: &mut Context<_>| this.copy_invite_link(cx);
    let reset = |_: &mut Workspace, window: &mut _, cx: &mut Context<_>| {
        Workspace::ask_link_off(InviteLinkChange::Reset, window, cx);
    };
    let url = url.to_owned();
    let bare = url.trim_start_matches("https://").to_owned();
    let field = div()
        .id("invite-link-url")
        .role(Role::Label)
        .aria_label(url)
        .flex_1()
        .min_w(px(140.))
        .h(px(34.))
        .px(px(12.))
        .rounded(px(9.))
        .bg(page.seg)
        .flex()
        .items_center()
        .font_family(theme::MONO)
        .text_size(px(12.5))
        .text_color(page.tx2)
        .child(div().min_w_0().truncate().child(bare));
    let until = expires_ms.map_or_else(String::new, |ms| {
        format!("Expires {}. ", date_text(day_at(ms), today()))
    });
    div()
        .px(px(16.))
        .py(px(12.))
        .border_t_1()
        .border_color(page.b1)
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(10.))
        .child(field)
        .child(
            kit::button("invite-link-copy", "Copy invite link", page, copy, cx)
                .child(ui::icon(Icon::Copy, 15., page.tx))
                .child("Copy"),
        )
        .child(
            kit::button("invite-link-reset", "Reset invite link", page, reset, cx)
                .child(ui::icon(Icon::Reset, 15., page.tx))
                .child("Reset"),
        )
        .child(
            div()
                .w_full()
                .text_size(px(12.5))
                .text_color(page.mu)
                .child(format!(
                    "{until}Resetting it stops the old link straight away."
                )),
        )
}
