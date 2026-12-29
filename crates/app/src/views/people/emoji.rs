//! Settings' Emoji: the workspace's own, for whoever may add channels.
use gpui_kit::{Context, Div, FontWeight, Role, SharedString, Stateful, Window, div, prelude::*};
use protocol::WorkspaceEmoji;

use super::{
    super::{
        Workspace,
        confirm::{self, Question},
        crop::{self, Opened},
        emoji::face,
        new_emoji::{Named, NewEmoji},
        portraits::why,
    },
    kit,
};
use crate::{
    icons::Icon,
    scale::px,
    theme::Palette,
    ui::{
        self,
        tokens::{self, PageColors},
    },
};

impl Workspace {
    fn choose_emoji(window: &mut Window, cx: &mut Context<Self>) {
        let picked = crop::pick(cx);
        cx.spawn_in(window, async move |this, cx| {
            let Some(opened) = picked.await else { return };
            // The window may be gone.
            let _ = this.update_in(cx, |this, window, cx| match opened {
                Ok(opened) => this.name_emoji(opened, window, cx),
                Err(why) => this.show_toast(why, cx),
            });
        })
        .detach();
    }

    pub(in crate::views) fn name_emoji(
        &mut self,
        opened: Opened,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let taken = {
            let model = self.engine.model();
            let own = model.workspace().into_iter().flat_map(|row| &row.emoji);
            own.map(|emoji| emoji.name.clone()).collect()
        };
        let dialog = cx.new(|cx| NewEmoji::new(opened, taken, window, cx));
        cx.subscribe(&dialog, |this, dialog, Named(name): &Named, cx| {
            let name = name.clone();
            let Some(file) = dialog.read(cx).picture.file() else {
                let why = "That picture cannot be used. Choose another one.";
                return dialog.update(cx, |dialog, cx| dialog.failed(why.into(), cx));
            };
            let sending = this.engine.ask(async move |auth, token, workspace| {
                auth.set_emoji(&token, workspace, &name, file).await
            });
            cx.spawn(async move |this, cx| {
                let Ok(sent) = sending.await else { return };
                let _ = this.update(cx, |this, cx| match sent {
                    Ok(()) => this.pictured(&dialog, "Emoji added", cx),
                    Err(error) => dialog.update(cx, |dialog, cx| dialog.failed(why(&error), cx)),
                });
            })
            .detach();
        })
        .detach();
        self.dialog = Some(dialog.into());
        cx.notify();
    }

    fn ask_to_remove_emoji(name: String, window: &mut Window, cx: &mut Context<Self>) {
        let question = Question {
            title: format!("Remove :{name}:?"),
            text: "Messages that use it show its name instead.".into(),
            verb: "Remove",
            icon: Icon::Trash,
        };
        let yes = move |this: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
            let removing = this.engine.ask(async move |auth, token, workspace| {
                auth.remove_emoji(&token, workspace, &name).await
            });
            cx.spawn(async move |this, cx| {
                let Ok(removed) = removing.await else { return };
                let text = removed.map_or_else(|error| why(&error), |()| "Emoji removed".into());
                let _ = this.update(cx, |this, cx| this.show_toast(text, cx));
            })
            .detach();
        };
        confirm::ask(question, yes, window, cx);
    }
}

pub(super) fn render(this: &Workspace, p: &Palette, cx: &mut Context<Workspace>) -> Div {
    let page = tokens::page(p.mode);
    let (own, people) = {
        let model = this.engine.model();
        let own = model.workspace().map(|row| row.emoji.clone());
        let own = own.unwrap_or_default();
        let by = |emoji: &WorkspaceEmoji| {
            let by = model.member(emoji.by);
            by.map(|by| by.name.clone())
        };
        let people: Vec<_> = own.iter().map(by).collect();
        (own, people)
    };
    let choose = |_: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>| {
        Workspace::choose_emoji(window, cx);
    };
    let add = kit::primary("add-emoji", "Add emoji", &page, choose, cx)
        .child(ui::icon(Icon::Plus, 14., page.onpri))
        .child("Add emoji");
    let line = "Your workspace\u{2019}s own emoji, for messages and reactions.";
    let section = kit::section("Emoji", line, Some(add.into_any_element()), p);
    if own.is_empty() {
        let nothing = kit::nothing(
            "No emoji of your own yet",
            "Add a small picture, such as your logo, and everyone can use it in the chat.",
            &page,
        );
        return section.child(kit::card(&page).child(nothing));
    }
    let cards = own.iter().zip(people);
    let cards: Vec<_> = cards
        .map(|(emoji, by)| card(emoji, by, &page, cx))
        .collect();
    let list = div()
        .id("emoji-list")
        .role(Role::List)
        .aria_label("Emoji")
        .flex()
        .flex_wrap()
        .gap(px(10.))
        .children(cards);
    section.child(list)
}

fn card(
    emoji: &WorkspaceEmoji,
    by: Option<String>,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let name = emoji.name.clone();
    let written = format!(":{name}:");
    let by = by.map_or_else(
        || "Added by someone who left".to_owned(),
        |by| format!("Added by {by}"),
    );
    let selector = format!("own-emoji-{name}");
    let remove = kit::pressable(
        SharedString::from(format!("remove-emoji-{name}")),
        format!("Remove {written}").into(),
        move |_: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>| {
            Workspace::ask_to_remove_emoji(name.clone(), window, cx);
        },
        cx,
    );
    let hov = page.hov;
    div()
        .id(SharedString::from(selector.clone()))
        .debug_selector(move || selector)
        .role(Role::ListItem)
        .aria_label(format!("{written}, {by}"))
        .w(px(250.))
        .pl(px(14.))
        .pr(px(8.))
        .py(px(10.))
        .rounded(px(14.))
        .border_1()
        .border_color(page.b1)
        .bg(page.card)
        .flex()
        .items_center()
        .gap(px(12.))
        .child(face(written.clone().into(), Some(emoji.picture), 28.))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .truncate()
                        .text_size(px(13.5))
                        .font_weight(FontWeight::MEDIUM)
                        .child(written),
                )
                .child(
                    div()
                        .truncate()
                        .text_size(px(12.))
                        .text_color(page.mu)
                        .child(by),
                ),
        )
        .child(
            remove
                .size(px(30.))
                .flex_none()
                .rounded(px(8.))
                .justify_center()
                .hover(move |button| button.bg(hov))
                .child(ui::icon(Icon::Trash, 15., page.tx3)),
        )
}
