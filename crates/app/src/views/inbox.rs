//! Inbox (G then I): this person's mentions and assignments, newest first. Enter opens the issue
//! and marks it read, U toggles read, Shift+U marks everything read. New ones also toast.
use std::collections::HashMap;

use domain::{NotificationId, READ_BATCH_MAX, toast_worthy};
use gpui_kit::{
    AnyElement, Div, FocusHandle, FontWeight, Role, SharedString, Stateful, Window, div,
    prelude::*, px,
};
use protocol::{NotificationKind, NotificationRow, Op};

use super::{
    OpenInbox, ReadAll, ToggleRead, Workspace,
    sidebar::control,
    thread::{ago, now_ms},
};
use crate::theme;

pub(super) struct Inbox {
    /// The screen itself, focused while it has no rows, so its keys still work.
    focus: FocusHandle,
    rows: HashMap<NotificationId, FocusHandle>,
}

/// One notification as the screen shows it.
struct Entry {
    id: NotificationId,
    read: bool,
    /// "Ada mentioned you on WEB-2 Fix login"
    text: String,
    when: String,
}

impl Entry {
    fn label(&self) -> String {
        let unread = if self.read { "" } else { ", unread" };
        format!("{}, {}{unread}", self.text, self.when)
    }
}

/// Opening the Inbox from anywhere, and its keys on the screen.
pub(super) fn actions(root: Stateful<Div>, cx: &mut Context<Workspace>) -> Stateful<Div> {
    root.on_action(cx.listener(|this, _: &OpenInbox, window, cx| this.open_inbox(window, cx)))
        .on_action(cx.listener(|this, _: &ToggleRead, window, cx| this.toggle_read(window, cx)))
        .on_action(cx.listener(|this, _: &ReadAll, _, cx| this.read_all(cx)))
}

/// "Ada mentioned you on WEB-2 Fix login"; `None` while its issue is unknown here.
fn describe(model: &client::Model, row: &NotificationRow) -> Option<String> {
    let issue = model.issue(row.issue)?;
    let key = model.project(issue.project).map_or("", |p| p.key.as_str());
    let actor = row.actor.map_or_else(
        || "An integration".to_owned(),
        |user| {
            model
                .member(user)
                .map_or_else(|| "A former member".to_owned(), |m| m.name.clone())
        },
    );
    let issue = format!("{key}-{} {}", issue.number, issue.title);
    match row.kind {
        NotificationKind::Mention => Some(format!("{actor} mentioned you on {issue}")),
        NotificationKind::Assigned => Some(format!("{actor} assigned {issue} to you")),
        NotificationKind::Unknown => None,
    }
}

impl Workspace {
    fn open_inbox(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_people(window, cx);
        self.close_budget(window, cx);
        self.close_insights(window, cx);
        self.close_github(window, cx);
        self.close_mine(window, cx);
        if self.inbox.is_none() {
            self.close_picker(window, cx);
            self.inbox = Some(Inbox {
                focus: cx.focus_handle(),
                rows: HashMap::new(),
            });
        }
        match self.inbox_shown().first().map(|entry| entry.id) {
            Some(first) => self.focus_notification(first, window, cx),
            None => {
                if let Some(inbox) = &self.inbox {
                    inbox.focus.focus(window, cx);
                }
            }
        }
        cx.notify();
    }

    /// True if the Inbox was open; the issues come back.
    pub(super) fn close_inbox(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.inbox.take().is_none() {
            return false;
        }
        self.focus.focus(window, cx);
        true
    }

    fn inbox_shown(&self) -> Vec<Entry> {
        let model = self.engine.model();
        model
            .inbox()
            .into_iter()
            .filter_map(|row| {
                Some(Entry {
                    id: row.id,
                    read: row.read,
                    text: describe(&model, row)?,
                    when: ago(row.created_ms),
                })
            })
            .collect()
    }

    fn focused_notification(&self, window: &Window) -> Option<NotificationId> {
        self.inbox
            .as_ref()?
            .rows
            .iter()
            .find(|(_, focus)| focus.is_focused(window))
            .map(|(id, _)| *id)
    }

    fn focus_notification(
        &mut self,
        id: NotificationId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(inbox) = &mut self.inbox {
            inbox
                .rows
                .entry(id)
                .or_insert_with(|| cx.focus_handle().tab_stop(true))
                .focus(window, cx);
        }
    }

    /// J/K and ↑/↓ on the Inbox.
    pub(super) fn step_notification(
        &mut self,
        rows: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let shown = self.inbox_shown();
        let at = self
            .focused_notification(window)
            .and_then(|id| shown.iter().position(|entry| entry.id == id));
        let next = match at {
            Some(at) => at
                .saturating_add_signed(rows)
                .min(shown.len().saturating_sub(1)),
            None => 0,
        };
        if let Some(entry) = shown.get(next) {
            self.focus_notification(entry.id, window, cx);
        }
    }

    /// Marks `ids` read or unread when online, in writes the server accepts; offline the Inbox
    /// stays as it is.
    fn mark(&mut self, ids: &[NotificationId], read: bool, cx: &mut Context<Self>) -> bool {
        if ids.is_empty() || self.engine.watch().borrow().connection != client::Connection::Online {
            return false;
        }
        ids.chunks(READ_BATCH_MAX).all(|ids| {
            let ids = ids.to_vec();
            self.mutate(Op::ReadNotifications { ids, read }, cx)
        })
    }

    /// Enter or a click: the issue opens in its project, and the notification counts as read.
    fn open_notification(
        &mut self,
        id: NotificationId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let found = {
            let model = self.engine.model();
            model.notification(id).and_then(|row| {
                let project = model.issue(row.issue)?.project;
                Some((row.issue, project, row.read))
            })
        };
        let Some((issue, project, read)) = found else {
            return;
        };
        if !read {
            self.mark(&[id], true, cx);
        }
        self.close_inbox(window, cx);
        self.select_project(project, window, cx);
        self.open_panel(issue, window, cx);
    }

    /// U: the focused notification becomes unread again, or read.
    fn toggle_read(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.focused_notification(window) else {
            return self.show_toast("Pick a notification first: J and K move through them.", cx);
        };
        let Some(read) = self.engine.model().notification(id).map(|row| row.read) else {
            return;
        };
        if !self.mark(&[id], !read, cx) {
            self.can_write(cx);
        }
    }

    /// Shift+U: everything in the Inbox is read.
    fn read_all(&mut self, cx: &mut Context<Self>) {
        let unread: Vec<NotificationId> = self
            .engine
            .model()
            .inbox()
            .into_iter()
            .filter(|row| !row.read)
            .map(|row| row.id)
            .collect();
        let count = unread.len();
        if count == 0 {
            return self.show_toast("Nothing unread.", cx);
        }
        if self.mark(&unread, true, cx) {
            let things = if count == 1 {
                "notification"
            } else {
                "notifications"
            };
            self.show_toast(format!("Marked {count} {things} as read."), cx);
        } else {
            self.can_write(cx);
        }
    }

    /// Tells about notifications that just arrived: in the window when it is in front, else
    /// with a Windows toast. Old ones (back from a night offline) only wait in the Inbox.
    pub(super) fn announce_arrivals(&mut self, window: &Window, cx: &mut Context<Self>) {
        let now = now_ms();
        while let Ok(row) = self.engine.arrivals().try_recv() {
            if !toast_worthy(row.created_ms, now) {
                continue;
            }
            let Some(text) = describe(&self.engine.model(), &row) else {
                continue;
            };
            let in_app = format!("{text}. G then I opens the Inbox.");
            if window.is_window_active() {
                self.show_toast(in_app, cx);
                continue;
            }
            // Off the UI thread: Windows may take a moment to show it.
            let shown = cx
                .background_executor()
                .spawn(async move { desktop_toast(&text) });
            cx.spawn(async move |this, cx| {
                if !shown.await {
                    // The window may be gone; nothing to tell then.
                    let _ = this.update(cx, |this, cx| this.show_toast(in_app, cx));
                }
            })
            .detach();
        }
    }
}

/// A Windows notification; `false` when Windows refuses it, so the window says it instead.
#[cfg(windows)]
fn desktop_toast(text: &str) -> bool {
    notify_rust::Notification::new()
        .summary("Loomis")
        .body(text)
        .show()
        .is_ok()
}

#[cfg(not(windows))]
fn desktop_toast(_: &str) -> bool {
    false
}

/// The Inbox in place of the issues, when open.
pub(super) fn render(
    this: &mut Workspace,
    _: &mut Window,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    this.inbox.as_ref()?;
    let p = theme::palette(cx);
    let shown = this.inbox_shown();
    let unread = shown.iter().filter(|entry| !entry.read).count();
    let inbox = this.inbox.as_mut()?;
    // Rows that left the Inbox take their focus handles with them.
    inbox
        .rows
        .retain(|id, _| shown.iter().any(|entry| entry.id == *id));
    let screen_focus = inbox.focus.clone();
    let empty = shown.is_empty();
    let rows: Vec<AnyElement> = shown
        .into_iter()
        .map(|entry| {
            let focus = inbox
                .rows
                .entry(entry.id)
                .or_insert_with(|| cx.focus_handle().tab_stop(true))
                .clone();
            row(entry, &focus, &p, cx)
        })
        .collect();
    let count = if unread == 0 {
        "All read".to_owned()
    } else {
        format!("{unread} unread")
    };
    Some(
        div()
            .id("inbox")
            .key_context("Inbox")
            .track_focus(&screen_focus)
            .role(Role::Region)
            .aria_label("Inbox")
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .gap_3()
            .p_4()
            .rounded(px(8.))
            .bg(p.surface)
            .border_1()
            .border_color(p.border)
            .child(header(count, &p))
            .child(
                div()
                    .id("inbox-rows")
                    .role(Role::List)
                    .aria_label("Notifications")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .children(rows)
                    .when(empty, |list| {
                        let text = "You're all caught up. Mentions and assignments land here.";
                        list.child(
                            div()
                                .id("inbox-empty")
                                .role(Role::Label)
                                .aria_label(text)
                                .px_2()
                                .pt_3()
                                .text_color(p.text_muted)
                                .child(text),
                        )
                    }),
            )
            .into_any_element(),
    )
}

fn header(count: String, p: &theme::Palette) -> impl IntoElement {
    div()
        .flex()
        .items_baseline()
        .gap_2()
        .child(
            div()
                .id("inbox-title")
                .role(Role::Heading)
                .aria_label("Inbox")
                .text_size(px(16.))
                .font_weight(FontWeight::SEMIBOLD)
                .child("Inbox"),
        )
        .child(div().text_color(p.text_muted).child(count))
        .child(div().flex_1())
        .child(
            div()
                .text_color(p.text_faint)
                .text_size(px(12.))
                .child("Enter open · U read/unread · Shift+U all read"),
        )
}

fn row(
    entry: Entry,
    focus: &FocusHandle,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let id = entry.id;
    control(
        SharedString::from(format!("notification-{id}")),
        Role::ListItem,
        entry.label(),
        focus,
        p,
    )
    .flex()
    .items_center()
    .gap_3()
    .px_2()
    .py_1p5()
    // Enter on a focused row arrives here too, as a keyboard click.
    .on_click(cx.listener(move |this, _, window, cx| this.open_notification(id, window, cx)))
    .child(
        div()
            .size(px(8.))
            .flex_none()
            .rounded_full()
            .when(!entry.read, |dot| dot.bg(p.accent)),
    )
    .child(
        div()
            .flex_1()
            .min_w_0()
            .truncate()
            .when(!entry.read, |text| text.font_weight(FontWeight::SEMIBOLD))
            .when(entry.read, |text| text.text_color(p.text_muted))
            .child(entry.text),
    )
    .child(
        div()
            .flex_none()
            .text_size(px(12.))
            .text_color(p.text_faint)
            .child(entry.when),
    )
    .into_any_element()
}
