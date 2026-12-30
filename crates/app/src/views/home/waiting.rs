//! Home's Waiting on you: unread mentions and assignments, answered or put away where they
//! stand (`Dashboard.dc.html:128-135`).
use crate::ui::Clickable as _;
use std::collections::HashMap;

use domain::{CommentId, DomainError, IssueId, NotificationId, UserId, comment_body};
use gpui_kit::{
    AnyElement, Div, Entity, Focusable, FontWeight, HighlightStyle, Role, SharedString, Stateful,
    StyledText, Subscription, Window,
    component::{
        input::{Input, InputEvent, InputState},
        tooltip::Tooltip,
    },
    div,
    prelude::*,
    relative, svg,
};
use protocol::Op;
use uuid::Uuid;

use super::{
    super::{
        Workspace,
        inbox::Waiting,
        mention::{self, Said},
        thread::NOT_IN_PROJECT,
    },
    button, card, empty, glow, head, quiet, title,
};
use crate::{
    icons::Icon,
    scale::px,
    theme,
    ui::{self, tokens},
};

/// How many are listed; the heading counts them all and the Inbox has the rest.
pub(super) const LISTED: usize = 4;

/// The reply being written in one of the rows.
pub(in crate::views) struct Reply {
    pub(super) to: NotificationId,
    issue: IssueId,
    /// Who it answers, as the field and the toast say it.
    name: String,
    field: Entity<InputState>,
    _events: Subscription,
}

/// The card: a heading with the count, then the rows or what will show up here.
pub(super) fn render(
    (waiting, total): (Vec<Waiting>, usize),
    slots: &HashMap<UserId, ui::Face>,
    reply: Option<(&Reply, Option<&Said>)>,
    p: &theme::Palette,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let label = match total {
        0 => "Waiting on you".to_owned(),
        n => format!("Waiting on you, {n}"),
    };
    let heading = title("Waiting on you", &page).when(total > 0, |title| {
        title.flex().gap(px(4.)).child(
            div()
                .font_weight(FontWeight::NORMAL)
                .font_features(theme::tabular())
                .text_color(page.mu)
                .child(total.to_string()),
        )
    });
    let inbox = quiet("home-open-inbox", "Open notifications", &page)
        .on_click(cx.listener(|this, _, window, cx| this.open_inbox(window, cx)));
    let none = waiting.is_empty();
    let last = waiting.len().saturating_sub(1);
    let rows: Vec<AnyElement> = waiting
        .into_iter()
        .enumerate()
        .map(|(at, waiting)| {
            let slot = waiting.actor.and_then(|user| slots.get(&user).copied());
            let reply = reply.filter(|(reply, _)| reply.to == waiting.id);
            let face = ui::avatar(&waiting.name, slot, 28., p);
            row((at, at == last), waiting, face, reply, p, window, cx)
        })
        .collect();
    card("home-waiting", label, &page)
        .child(head(12.).child(heading).child(inbox))
        .child(
            div()
                .id("home-waiting-rows")
                .role(Role::List)
                .aria_label("Waiting on you")
                .children(rows),
        )
        .when(none, |card| {
            card.child(empty(
                "home-waiting-empty",
                "Nobody is waiting",
                "New mentions, reviews and alerts show up here.",
                &page,
            ))
        })
}

/// One row: who, what and when, then its buttons or the reply field, and Mark as done in the
/// corner under the pointer.
fn row(
    (at, last): (usize, bool),
    waiting: Waiting,
    face: Div,
    reply: Option<(&Reply, Option<&Said>)>,
    p: &theme::Palette,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let page = tokens::page(p.mode);
    let id = waiting.id;
    let group = SharedString::from(format!("waiting-{id}"));
    let label = format!("{} {}, {}", waiting.name, waiting.text, waiting.when);
    let said = format!("{} {} · {}", waiting.name, waiting.text, waiting.when);
    let (named, dated) = (
        0..waiting.name.len(),
        said.len() - waiting.when.len() - " · ".len()..said.len(),
    );
    let text = StyledText::new(said).with_highlights([
        (
            named,
            HighlightStyle {
                color: Some(page.tx.into()),
                font_weight: Some(FontWeight::MEDIUM),
                ..HighlightStyle::default()
            },
        ),
        (
            dated,
            HighlightStyle {
                color: Some(page.mu.into()),
                ..HighlightStyle::default()
            },
        ),
    ]);
    let answer = match reply {
        Some(reply) => reply_field(reply, p, window, cx).into_any_element(),
        None => buttons(at, waiting, &page, cx).into_any_element(),
    };
    div()
        .id(("waiting", at))
        .group(group.clone())
        .role(Role::ListItem)
        .aria_label(label)
        .relative()
        .flex()
        .gap(px(11.))
        .pt(px(12.))
        .pr(px(14.))
        .pb(px(12.))
        .pl(px(16.))
        .border_t_1()
        .border_color(page.line)
        .when(last, |row| row.rounded_b(px(13.)))
        .hover(move |row| row.bg(page.row_hov_card))
        .child(face)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(
                    div()
                        .pr(px(24.))
                        .text_size(px(13.))
                        .line_height(relative(1.45))
                        .text_color(page.tx2)
                        .child(text),
                )
                .child(answer),
        )
        .child(done_button((at, id), &group, &page, cx))
        .into_any_element()
}

/// Reply, on a mention, and a way to the task.
fn buttons(
    at: usize,
    waiting: Waiting,
    page: &tokens::PageColors,
    cx: &mut Context<Workspace>,
) -> Div {
    let Waiting {
        id,
        issue,
        key,
        name,
        mention,
        ..
    } = waiting;
    let open = format!("Open {key}");
    div()
        .flex()
        .gap(px(6.))
        .when(mention, |buttons| {
            buttons.child(
                button(
                    format!("waiting-reply-{at}"),
                    format!("Reply to {name}"),
                    false,
                    page,
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.open_reply(id, issue, name.clone(), window, cx);
                }))
                .child("Reply"),
            )
        })
        .child(
            button(format!("waiting-open-{at}"), open.clone(), false, page)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.open_notification(id, window, cx);
                }))
                .child(open),
        )
}

/// The field in place of the buttons, with Send.
fn reply_field(
    (reply, said): (&Reply, Option<&Said>),
    p: &theme::Palette,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> Div {
    let page = tokens::page(p.mode);
    let focused = reply.field.read(cx).focus_handle(cx).is_focused(window);
    div()
        .flex()
        .items_center()
        .gap(px(6.))
        .pt(px(3.))
        .pr(px(3.))
        .pb(px(3.))
        .pl(px(10.))
        .rounded(px(10.))
        .border_1()
        .map(|field| glow(field, focused, page.b2, &page))
        .child(
            div().flex_1().min_w_0().child(
                Input::new(&reply.field)
                    .aria_label(mention::label(
                        format!("Reply to {}", reply.name),
                        reply.field.entity_id(),
                        said,
                    ))
                    .appearance(false)
                    .p_0()
                    .text_size(px(13.)),
            ),
        )
        .child(
            button("waiting-send".to_owned(), "Send".to_owned(), true, &page)
                .rounded(px(7.))
                .on_click(cx.listener(|this, _, window, cx| this.send_reply(window, cx)))
                .child("Send"),
        )
}

/// Mark as done, in the row's corner under the pointer or with focus.
fn done_button(
    (at, id): (usize, NotificationId),
    group: &SharedString,
    page: &tokens::PageColors,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let (hov, tx) = (page.hov, page.tx);
    let own = SharedString::from(format!("waiting-done-icon-{id}"));
    div()
        .id(("waiting-done", at))
        .debug_selector(move || format!("waiting-done-{at}"))
        .group(own.clone())
        .role(Role::Button)
        .aria_label("Mark as done")
        .tab_index(0)
        .absolute()
        .top(px(8.))
        .right(px(8.))
        .size(px(26.))
        .rounded(px(8.))
        .border_1()
        .border_color(gpui_kit::transparent_black())
        .flex()
        .items_center()
        .justify_center()
        .clickable()
        .opacity(0.)
        .group_hover(group.clone(), |button| button.opacity(1.))
        .hover(move |button| button.bg(hov))
        .focus_visible(|button| button.opacity(1.).border_color(tokens::FOCUS_RING))
        .tooltip(|window, cx| Tooltip::new("Mark as done").build(window, cx))
        .on_click(cx.listener(move |this, _, window, cx| this.put_away(id, window, cx)))
        .child(
            svg()
                .path(Icon::PutAway.path())
                .flex_none()
                .size(px(15.))
                .text_color(page.mu)
                .group_hover(own, move |icon| icon.text_color(tx)),
        )
}

impl Workspace {
    /// Reply: the row's buttons become a field, and the thread loads, so the answer can join
    /// the comment it answers.
    fn open_reply(
        &mut self,
        to: NotificationId,
        issue: IssueId,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.may_comment(issue) {
            return self.show_toast(NOT_IN_PROJECT, cx);
        }
        let field =
            cx.new(|cx| InputState::new(window, cx).placeholder(format!("Reply to {name}")));
        let events = cx.subscribe_in(
            &field,
            window,
            |this, field, event, window, cx| match event {
                InputEvent::PressEnter { .. } => this.send_reply(window, cx),
                // The field's border and glow follow focus.
                InputEvent::Focus | InputEvent::Blur => cx.notify(),
                InputEvent::Change => this.mention_typed(field.entity_id(), cx),
            },
        );
        self.watch_thread(issue);
        field.update(cx, |state, cx| state.focus(window, cx));
        if let Some(home) = self.home_mut() {
            home.reply = Some(Reply {
                to,
                issue,
                name,
                field,
                _events: events,
            });
        }
        cx.notify();
    }

    /// The reply field and the task it answers on.
    pub(in crate::views) fn home_reply(&self) -> Option<(Entity<InputState>, IssueId)> {
        let reply = self.home()?.reply.as_ref()?;
        Some((reply.field.clone(), reply.issue))
    }

    /// Takes the reply field away and lets its thread go; true if one was open.
    pub(in crate::views) fn close_reply(&mut self, cx: &mut Context<Self>) -> bool {
        if self.home_mut().and_then(|home| home.reply.take()).is_none() {
            return false;
        }
        // The details sheet may still be open under this page, on its own thread.
        match self.panel.as_ref().map(|panel| panel.issue) {
            Some(issue) => self.watch_thread(issue),
            None => self.release_thread(),
        }
        cx.notify();
        true
    }

    /// Enter or Send: the reply joins the comment's thread, and the row is settled.
    fn send_reply(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((to, issue, name, raw)) =
            self.home()
                .and_then(|home| home.reply.as_ref())
                .map(|reply| {
                    let raw = reply.field.read(cx).value();
                    (reply.to, reply.issue, reply.name.clone(), raw)
                })
        else {
            return;
        };
        let body = match comment_body(&raw) {
            Ok(body) => body.to_owned(),
            Err(DomainError::EmptyComment) => return,
            Err(_) => return self.show_toast("A message can be at most 10,000 characters.", cx),
        };
        if !self.can_write(cx) {
            return;
        }
        // Replies nest one level, so a reply's reply joins its thread. Without the thread (still
        // loading, or offline) the message reaches the task as a comment of its own.
        let parent = {
            let model = self.engine.model();
            model
                .notification(to)
                .and_then(|row| model.comment(row.comment?))
                .map(|comment| comment.parent.unwrap_or(comment.id))
        };
        let sent = self.mutate(
            Op::CreateComment {
                id: CommentId::from_uuid(Uuid::now_v7()),
                issue,
                parent,
                body_md: body,
            },
            cx,
        );
        if !sent {
            return;
        }
        self.mutate(read(to, true), cx);
        self.close_reply(cx);
        self.focus_mine(window, cx);
        self.show_toast(format!("Reply sent to {name}"), cx);
    }

    /// Mark as done: the notification counts as read and leaves the list, with Undo.
    fn put_away(&mut self, id: NotificationId, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_write(cx) || !self.mutate(read(id, true), cx) {
            return;
        }
        if self
            .home()
            .and_then(|home| home.reply.as_ref())
            .is_some_and(|reply| reply.to == id)
        {
            self.close_reply(cx);
        }
        // The button that had focus is gone; the page keeps the keys.
        self.focus_mine(window, cx);
        let step = self.push_undo(vec![read(id, false)]);
        self.show_undo("Moved out of your list", step, cx);
    }
}

fn read(id: NotificationId, read: bool) -> Op {
    Op::ReadNotifications {
        ids: vec![id],
        read,
    }
}
