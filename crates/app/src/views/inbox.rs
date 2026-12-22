//! Inbox (G then I): this person's mentions and assignments, newest first, beside a preview of
//! the one in focus. Enter opens the issue and marks it read, U toggles read, Shift+U marks
//! everything read. New ones also toast.
use crate::components::segmented::{self, Size};
use std::collections::HashMap;

use crate::scale::px;
use domain::{Day, IssueId, NotificationId, READ_BATCH_MAX, UserId, toast_worthy};
use gpui_kit::{
    AnyElement, Div, Entity, FocusHandle, FontWeight, Role, ScrollStrategy, SharedString, Stateful,
    Subscription, UniformListScrollHandle, Window,
    component::input::{Input, InputEvent, InputState},
    div,
    prelude::*,
    uniform_list,
};
use protocol::{NotificationKind, NotificationRow, Op};

use super::{
    OpenInbox, ReadAll, ToggleRead, Workspace,
    board::summary,
    panel::priority_label,
    planning::{date_text, day_at, today},
    sidebar::control,
    thread::{ago, now_ms},
};
use crate::{icons::Icon, theme, ui};

/// Which notifications the list shows.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Filter {
    All,
    Mentions,
    Assigned,
}

impl Filter {
    const ALL: [Self; 3] = [Self::All, Self::Mentions, Self::Assigned];

    fn name(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Mentions => "Mentions",
            Self::Assigned => "Assigned",
        }
    }

    fn keeps(self, kind: NotificationKind) -> bool {
        match self {
            Self::All => true,
            Self::Mentions => kind == NotificationKind::Mention,
            Self::Assigned => kind == NotificationKind::Assigned,
        }
    }

    /// What the list says when this filter leaves it empty.
    fn empty(self) -> &'static str {
        match self {
            Self::All => "You're all caught up. Mentions and assignments land here.",
            Self::Mentions => "No mentions here.",
            Self::Assigned => "No assignments here.",
        }
    }
}

pub(super) struct Inbox {
    /// The screen itself, focused while it has no rows, so its keys still work.
    focus: FocusHandle,
    rows: HashMap<NotificationId, FocusHandle>,
    filter: Filter,
    /// The notification the preview shows: the focused row, or the last one focused while the
    /// preview's own buttons hold focus.
    previewed: Option<NotificationId>,
    tabs: [FocusHandle; 3],
    open: FocusHandle,
    read: FocusHandle,
    /// Keeps the focused row in view in the virtualized list.
    scroll: UniformListScrollHandle,
    /// The search field, and what it holds: only notifications that mention it are shown.
    search: Entity<InputState>,
    query: String,
    _search: Subscription,
}

/// One notification as the screen shows it.
#[derive(Clone)]
struct Entry {
    id: NotificationId,
    issue: IssueId,
    kind: NotificationKind,
    read: bool,
    /// "Ada mentioned you on WEB-2 Fix login"
    text: String,
    when: String,
    day: Day,
    actor: String,
    /// "WEB-2"
    key: String,
    title: String,
    /// The mention's first line, or "Assigned you".
    preview: String,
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

/// Who acted: a member's name, "A former member", or "An integration".
fn actor_name(model: &client::Model, row: &NotificationRow) -> String {
    row.actor.map_or_else(
        || "An integration".to_owned(),
        |user| {
            model
                .member(user)
                .map_or_else(|| "A former member".to_owned(), |m| m.name.clone())
        },
    )
}

/// "Ada mentioned you on WEB-2 Fix login"; `None` while its issue is unknown here.
fn describe(model: &client::Model, row: &NotificationRow) -> Option<String> {
    entry(model, row).map(|entry| entry.text)
}

fn entry(model: &client::Model, row: &NotificationRow) -> Option<Entry> {
    let issue = model.issue(row.issue)?;
    let key = model.project(issue.project).map_or("", |p| p.key.as_str());
    let actor = actor_name(model, row);
    let named = format!("{key}-{} {}", issue.number, issue.title);
    let text = match row.kind {
        NotificationKind::Mention => format!("{actor} mentioned you on {named}"),
        NotificationKind::Assigned => format!("{actor} assigned {named} to you"),
        NotificationKind::Unknown => return None,
    };
    let preview = match row.kind {
        NotificationKind::Mention => row
            .comment
            .and_then(|id| model.comment(id))
            .and_then(|comment| summary(&comment.body_md))
            .map_or_else(|| "Mentioned you".to_owned(), |line| line.to_string()),
        NotificationKind::Assigned | NotificationKind::Unknown => "Assigned you".to_owned(),
    };
    Some(Entry {
        id: row.id,
        issue: row.issue,
        kind: row.kind,
        read: row.read,
        text,
        when: ago(row.created_ms),
        day: day_at(row.created_ms),
        actor,
        key: format!("{key}-{}", issue.number),
        title: issue.title.clone(),
        preview,
    })
}

impl Workspace {
    pub(super) fn open_inbox(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_people(window, cx);
        self.close_budget(window, cx);
        self.close_insights(window, cx);
        self.close_github(window, cx);
        self.close_docs(window, cx);
        self.close_sprints(window, cx);
        self.close_mine(window, cx);
        self.close_timesheet(window, cx);
        self.close_reports(window, cx);
        self.close_triage(window, cx);
        self.close_timeline(window, cx);
        if self.inbox.is_none() {
            self.close_picker(window, cx);
            let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search inbox"));
            let events = cx.subscribe_in(&search, window, |this, search, event, _, cx| {
                if let InputEvent::Change = event
                    && let Some(inbox) = &mut this.inbox
                {
                    inbox.query = search.read(cx).value().trim().to_lowercase();
                    inbox.previewed = None;
                    cx.notify();
                }
            });
            self.inbox = Some(Inbox {
                focus: cx.focus_handle(),
                rows: HashMap::new(),
                filter: Filter::All,
                previewed: None,
                tabs: [(); 3].map(|()| cx.focus_handle().tab_stop(true)),
                open: cx.focus_handle().tab_stop(true),
                read: cx.focus_handle().tab_stop(true),
                scroll: UniformListScrollHandle::new(),
                search,
                query: String::new(),
                _search: events,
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

    /// Every notification this client can describe, newest first.
    fn inbox_entries(&self) -> Vec<Entry> {
        let model = self.engine.model();
        model
            .inbox()
            .into_iter()
            .filter_map(|row| entry(&model, row))
            .collect()
    }

    /// The entries the filter keeps.
    /// One virtualized row per shown notification in `range`.
    fn inbox_rows(
        &mut self,
        range: std::ops::Range<usize>,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let p = theme::palette(cx);
        let shown = self.inbox_shown();
        let today = today();
        let Some(inbox) = self.inbox.as_mut() else {
            return Vec::new();
        };
        range
            .filter_map(|at| {
                let mut entry = shown.get(at)?.clone();
                // The day used to be a group heading; older rows name it instead.
                if entry.day < today {
                    entry.when = date_text(entry.day, today);
                }
                let focus = inbox
                    .rows
                    .entry(entry.id)
                    .or_insert_with(|| cx.focus_handle().tab_stop(true))
                    .clone();
                Some(row(entry, &focus, &p, cx))
            })
            .collect()
    }

    fn inbox_shown(&self) -> Vec<Entry> {
        let mut entries = self.inbox_entries();
        if let Some(inbox) = &self.inbox {
            entries.retain(|entry| inbox.shows(entry));
        }
        entries
    }

    fn set_filter(&mut self, filter: Filter, cx: &mut Context<Self>) {
        if let Some(inbox) = &mut self.inbox {
            inbox.filter = filter;
            // The preview starts over at the filter's first notification.
            inbox.previewed = None;
        }
        cx.notify();
    }

    /// The notification whose row has focus.
    fn focused_row(&self, window: &Window) -> Option<NotificationId> {
        self.inbox
            .as_ref()?
            .rows
            .iter()
            .find(|(_, focus)| focus.is_focused(window))
            .map(|(id, _)| *id)
    }

    /// The notification the keys act on: the focused row, else the one being previewed (while
    /// its Open and Mark buttons hold focus).
    fn focused_notification(&self, window: &Window) -> Option<NotificationId> {
        self.focused_row(window).or_else(|| {
            let previewed = self.inbox.as_ref()?.previewed?;
            let shown = self.inbox_shown();
            shown.iter().any(|e| e.id == previewed).then_some(previewed)
        })
    }

    pub(super) fn focus_notification(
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
        if let Some(scroll) = self.inbox.as_ref().map(|inbox| inbox.scroll.clone()) {
            scroll.scroll_to_item(next, ScrollStrategy::Nearest);
        }
    }

    /// Marks `ids` read or unread, in writes the server accepts; offline they wait like any other.
    fn mark(&mut self, ids: &[NotificationId], read: bool, cx: &mut Context<Self>) -> bool {
        if ids.is_empty() {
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

    /// `id` becomes unread if it was read, and read if it was not.
    fn flip_read(&mut self, id: NotificationId, cx: &mut Context<Self>) {
        let Some(read) = self.engine.model().notification(id).map(|row| row.read) else {
            return;
        };
        if !self.mark(&[id], !read, cx) {
            self.can_write(cx);
        }
    }

    /// U: the focused notification becomes unread again, or read.
    fn toggle_read(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.focused_notification(window) {
            Some(id) => self.flip_read(id, cx),
            None => self.show_toast("Pick a notification first: J and K move through them.", cx),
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

/// The Inbox in place of the issues, when open: the list, and the focused one's preview.
pub(super) fn render(
    this: &mut Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    this.inbox.as_ref()?;
    let p = theme::palette(cx);
    let all = this.inbox_entries();
    let focused = this.focused_row(window);
    let inbox = this.inbox.as_mut()?;
    if focused.is_some() {
        inbox.previewed = focused;
    }
    let (filter, previewed) = (inbox.filter, inbox.previewed);
    let mut shown = all.iter().filter(|entry| filter.keeps(entry.kind));
    let first = shown.clone().next();
    let preview = shown
        .find(|entry| Some(entry.id) == previewed)
        .or(first)
        .map(|entry| preview_pane(this, entry, &p, cx));
    let list = list_pane(this, all, &p, cx)?;
    let screen_focus = this.inbox.as_ref()?.focus.clone();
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
            .rounded(px(8.))
            .bg(p.surface)
            .border_1()
            .border_color(p.border)
            .overflow_hidden()
            .child(list)
            .child(
                div()
                    .id("inbox-preview")
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .overflow_y_scroll()
                    .map(|pane| match preview {
                        Some(preview) => pane.child(preview),
                        None => pane
                            .flex()
                            .flex_col()
                            .items_center()
                            .justify_center()
                            .gap(px(10.))
                            .child(ui::icon(Icon::Inbox, 28., p.text_faint))
                            .child(
                                div()
                                    .text_color(p.text_muted)
                                    .child("Pick a notification to see it here."),
                            ),
                    }),
            )
            .into_any_element(),
    )
}

/// The left pane: title, filters, and the notifications grouped by day.
fn list_pane(
    this: &mut Workspace,
    all: Vec<Entry>,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Option<Div> {
    let unread = all.iter().filter(|entry| !entry.read).count();
    let counts = Filter::ALL.map(|f| all.iter().filter(|e| f.keeps(e.kind)).count());
    let inbox = this.inbox.as_mut()?;
    let filter = inbox.filter;
    let shown: Vec<Entry> = all.into_iter().filter(|e| inbox.shows(e)).collect();
    // Rows that left the Inbox take their focus handles with them.
    inbox
        .rows
        .retain(|id, _| shown.iter().any(|entry| entry.id == *id));
    let tabs = filter_tabs(&inbox.tabs, filter, counts, p, cx);
    let inbox_search = inbox.search.clone();
    let scroll = inbox.scroll.clone();
    let count = shown.len();
    let searching = !inbox.query.is_empty();
    let empty = (count == 0).then(|| {
        if searching {
            "Nothing matches your search."
        } else {
            filter.empty()
        }
    });
    Some(
        div()
            .w(px(380.))
            .flex_none()
            .h_full()
            .flex()
            .flex_col()
            .border_r_1()
            .border_color(p.card_border)
            .child(header(unread, p))
            .child(
                div()
                    .px(px(16.))
                    .pb(px(10.))
                    .debug_selector(|| "inbox-search".to_owned())
                    .child(Input::new(&inbox_search).aria_label("Search inbox")),
            )
            .child(div().px(px(16.)).pb(px(12.)).child(tabs))
            .child(
                div()
                    .id("inbox-rows")
                    .role(Role::Group)
                    .aria_label("Notifications")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px(px(8.))
                    .pb(px(12.))
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .when_some(empty, |list, text| {
                        list.child(
                            div()
                                .id("inbox-empty")
                                .role(Role::Label)
                                .aria_label(text)
                                .px(px(12.))
                                .pt(px(8.))
                                .text_color(p.text_muted)
                                .child(text),
                        )
                    })
                    // Only the rows in view are drawn; 500 of them cost what 10 do.
                    .child(
                        div().flex_1().min_h_0().child(
                            uniform_list(
                                "inbox-list",
                                count,
                                cx.processor(|this, range, _, cx| this.inbox_rows(range, cx)),
                            )
                            .track_scroll(&scroll)
                            .size_full(),
                        ),
                    ),
            ),
    )
}

/// All, Mentions and Assigned, each with how many it holds.
fn filter_tabs(
    focus: &[FocusHandle; 3],
    filter: Filter,
    counts: [usize; 3],
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let tabs = Filter::ALL
        .into_iter()
        .zip(counts)
        .zip(focus)
        .map(|((f, count), focus)| {
            let name = f.name();
            segmented::tab(
                SharedString::from(format!("inbox-filter-{name}")),
                format!("{name}, {count}"),
                f == filter,
                focus,
                Size::Small,
                p.mode,
            )
            .flex_1()
            .px(px(6.))
            .on_click(cx.listener(move |this, _, _, cx| this.set_filter(f, cx)))
            .child(name)
            .child(
                div()
                    .font_family(theme::MONO)
                    .text_size(px(10.5))
                    .opacity(0.7)
                    .child(count.to_string()),
            )
        })
        .collect::<Vec<_>>();
    segmented::track("inbox-filter", "Show", Size::Small, p.mode).children(tabs)
}

/// The Inbox's title with its unread count, and Mark all read.
fn header(unread: usize, p: &theme::Palette) -> Div {
    let status = if unread == 0 {
        "All caught up".to_owned()
    } else {
        format!("{unread} unread")
    };
    div()
        .px(px(18.))
        .pt(px(18.))
        .pb(px(12.))
        .flex()
        .items_center()
        .gap(px(12.))
        .child(
            div()
                .size(px(36.))
                .flex_none()
                .rounded(px(10.))
                .bg(p.info_bg)
                .flex()
                .items_center()
                .justify_center()
                .child(ui::icon(Icon::Inbox, 18., p.accent_text)),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(
                    div()
                        .id("inbox-title")
                        .role(Role::Heading)
                        .aria_label("Inbox")
                        .text_size(px(19.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("Inbox"),
                )
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(if unread == 0 {
                            p.text_faint
                        } else {
                            p.accent_text
                        })
                        .child(status),
                ),
        )
        .child(
            ui::icon_button(
                "inbox-read-all",
                "Mark all read, Shift+U",
                Icon::CheckAll,
                p,
            )
            .on_click(|_, window, cx| window.dispatch_action(Box::new(ReadAll), cx)),
        )
}

/// One notification: an unread rail, who acted, what they did, the issue, and what they said.
fn row(
    entry: Entry,
    focus: &FocusHandle,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let id = entry.id;
    let strong = if entry.read { p.text_muted } else { p.text };
    control(
        SharedString::from(format!("notification-{id}")),
        Role::ListItem,
        entry.label(),
        focus,
        p,
    )
    .relative()
    .flex()
    .items_start()
    .gap(px(12.))
    .px(px(12.))
    .py(px(10.))
    .h(px(82.))
    .overflow_hidden()
    .rounded(px(10.))
    .when(!entry.read, |r| r.bg(p.info_bg))
    .hover(|r| r.bg(p.hover))
    // Enter on a focused row arrives here too, as a keyboard click.
    .on_click(cx.listener(move |this, _, window, cx| this.open_notification(id, window, cx)))
    .when(!entry.read, |r| r.child(rail(p)))
    .child(ui::avatar(&entry.actor, 34., false, p))
    .child(lines(entry, strong, p))
    .into_any_element()
}

/// The accent bar beside an unread notification.
fn rail(p: &theme::Palette) -> Div {
    div()
        .absolute()
        .left(px(0.))
        .top(px(14.))
        .bottom(px(14.))
        .w(px(3.))
        .rounded(px(2.))
        .bg(p.accent)
}

/// Who did what, the issue it was on, and what was said: one line each.
fn lines(entry: Entry, strong: gpui_kit::Rgba, p: &theme::Palette) -> Div {
    let verb = match entry.kind {
        NotificationKind::Mention => "mentioned you on",
        NotificationKind::Assigned | NotificationKind::Unknown => "assigned you",
    };
    let read = entry.read;
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(3.))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(13.))
                        .text_color(strong)
                        .when(!read, |name| name.font_weight(FontWeight::SEMIBOLD))
                        .child(format!("{} {verb}", entry.actor)),
                )
                .child(
                    div()
                        .flex_none()
                        .text_size(px(11.5))
                        .text_color(p.text_faint)
                        .child(entry.when),
                ),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(7.))
                .min_w_0()
                .child(
                    div()
                        .flex_none()
                        .px(px(5.))
                        .rounded(px(5.))
                        .bg(p.well)
                        .font_family(theme::MONO)
                        .text_size(px(11.))
                        .text_color(p.text_muted)
                        .child(entry.key),
                )
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_size(px(13.))
                        .text_color(strong)
                        .child(entry.title),
                ),
        )
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_size(px(12.))
                .text_color(p.text_muted)
                .child(entry.preview),
        )
}

/// The right pane: the issue behind `entry`, its details, what happened, and what to do next.
fn preview_pane(
    this: &Workspace,
    entry: &Entry,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let model = this.engine.model();
    let issue = model.issue(entry.issue);
    let project = issue.and_then(|issue| model.project(issue.project));
    let status = issue.and_then(|issue| model.states().find(|s| s.id == issue.state));
    let assignee = issue
        .and_then(|issue| issue.assignee)
        .and_then(|user| model.member(user))
        .map_or_else(|| "Unassigned".to_owned(), |m| m.name.clone());
    let priority = issue.map_or("No priority", |issue| priority_label(issue.priority));
    let due = issue
        .and_then(|issue| issue.due)
        .map_or_else(|| "No due date".to_owned(), |due| date_text(due, today()));
    let colour = theme::hex(project.map_or("", |p| p.color.as_str()), p.accent);
    let status = status.map_or_else(|| "No status".to_owned(), |s| s.name.clone());
    let place = project.map_or_else(String::new, |p| p.name.clone());
    let project_name = place.clone();
    drop(model);
    let Some(inbox) = this.inbox.as_ref() else {
        return div().id("inbox-preview-body");
    };
    let id = entry.id;
    let event = match entry.kind {
        NotificationKind::Mention => format!("{} mentioned you", entry.actor),
        NotificationKind::Assigned | NotificationKind::Unknown => {
            format!("{} assigned this to you", entry.actor)
        }
    };
    div()
        .id("inbox-preview-body")
        .role(Role::Group)
        .aria_label(format!("Preview, {} {}", entry.key, entry.title))
        .px(px(32.))
        .pt(px(26.))
        .pb(px(32.))
        .flex()
        .flex_col()
        .gap(px(22.))
        .child(titled(entry, colour, place, status, p))
        .child(
            div()
                .flex()
                .gap(px(8.))
                .child(
                    ui::primary("inbox-open", "Open issue, Enter", &inbox.open, p)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.open_notification(id, window, cx);
                        }))
                        .child("Open issue"),
                )
                .child(
                    ui::outlined(
                        "inbox-read",
                        if entry.read {
                            "Mark as unread, U"
                        } else {
                            "Mark as read, U"
                        },
                        &inbox.read,
                        p,
                    )
                    .px(px(14.))
                    .on_click(cx.listener(move |this, _, _, cx| this.flip_read(id, cx)))
                    .child(if entry.read {
                        "Mark as unread"
                    } else {
                        "Mark as read"
                    }),
                ),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(section_label("Details", p))
                .child(
                    div()
                        .rounded(px(12.))
                        .border_1()
                        .border_color(p.card_border)
                        .bg(p.card)
                        .p(px(12.))
                        .flex()
                        .flex_col()
                        .gap(px(10.))
                        .child(cell_pair(
                            ("Assignee", assignee),
                            ("Priority", priority.to_owned()),
                            p,
                        ))
                        .child(cell_pair(("Due", due), ("Project", project_name), p)),
                ),
        )
        .child(happened(entry, &event, p))
}

/// A small caption above a group of content.
fn section_label(text: &'static str, p: &theme::Palette) -> Div {
    div()
        .text_size(px(11.5))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(p.text_faint)
        .child(text)
}

/// The key, the title, and the project and status as chips.
fn titled(
    entry: &Entry,
    colour: gpui_kit::Rgba,
    place: String,
    status: String,
    p: &theme::Palette,
) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(10.))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(
                    div()
                        .px(px(7.))
                        .py(px(2.))
                        .rounded(px(6.))
                        .bg(p.well)
                        .font_family(theme::MONO)
                        .text_size(px(12.))
                        .text_color(p.text_muted)
                        .child(entry.key.clone()),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .text_size(px(12.5))
                        .text_color(p.text_muted)
                        .child(div().size(px(8.)).rounded_full().bg(colour))
                        .child(place),
                ),
        )
        .child(
            div()
                .text_size(px(22.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(entry.title.clone()),
        )
        .child(
            div().flex().child(
                div()
                    .px(px(10.))
                    .py(px(3.))
                    .rounded_full()
                    .border_1()
                    .border_color(p.card_border)
                    .bg(p.card)
                    .text_size(px(12.))
                    .font_weight(FontWeight::MEDIUM)
                    .child(status),
            ),
        )
}

/// Who did what and when, with what they wrote in a bubble beside their avatar.
fn happened(entry: &Entry, event: &str, p: &theme::Palette) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(8.))
        .child(section_label("Activity", p))
        .child(
            div()
                .flex()
                .items_start()
                .gap(px(10.))
                .child(ui::avatar(&entry.actor, 30., false, p))
                .child(
                    div()
                        .max_w(px(540.))
                        .flex()
                        .flex_col()
                        .gap(px(5.))
                        .child(
                            div()
                                .text_size(px(12.))
                                .text_color(p.text_muted)
                                .child(format!("{event} · {}", entry.when)),
                        )
                        .child(
                            div()
                                .id("inbox-said")
                                .role(Role::Label)
                                .aria_label(entry.preview.clone())
                                .px(px(14.))
                                .py(px(10.))
                                .rounded(px(12.))
                                .bg(p.well)
                                .border_1()
                                .border_color(p.card_border)
                                .text_size(px(13.5))
                                .child(entry.preview.clone()),
                        ),
                ),
        )
}

/// Two details side by side, each a caption over its value.
fn cell_pair(
    left: (&'static str, String),
    right: (&'static str, String),
    p: &theme::Palette,
) -> Div {
    div()
        .flex()
        .gap(px(12.))
        .child(detail_cell(left.0, left.1, p))
        .child(detail_cell(right.0, right.1, p))
}

fn detail_cell(name: &'static str, value: String, p: &theme::Palette) -> Div {
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(3.))
        .child(
            div()
                .text_size(px(11.5))
                .text_color(p.text_faint)
                .child(name),
        )
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_size(px(13.5))
                .font_weight(FontWeight::MEDIUM)
                .child(value),
        )
}

impl Inbox {
    /// Whether `entry` passes the filter tab and the search.
    fn shows(&self, entry: &Entry) -> bool {
        self.filter.keeps(entry.kind) && entry.mentions(&self.query)
    }
}

impl Entry {
    /// Whether `query` (lowercase) is in who acted, the issue's key or title, or the text.
    fn mentions(&self, query: &str) -> bool {
        query.is_empty()
            || [&self.actor, &self.key, &self.title, &self.text]
                .iter()
                .any(|field| field.to_lowercase().contains(query))
    }
}

/// A notification as Home's Activity shows it (`Dashboard.dc.html:130-136`).
pub(super) struct Recent {
    pub(super) id: NotificationId,
    pub(super) actor: Option<UserId>,
    /// "Ada Lovelace", "A former member", or "An integration".
    pub(super) name: String,
    /// "mentioned you on WEB-2: can you review…", "assigned you WEB-7 Timeline zoom".
    pub(super) text: String,
    /// "12m ago · Website relaunch", or "Dec 9 · Website relaunch" before today.
    pub(super) meta: String,
    pub(super) read: bool,
}

impl Workspace {
    /// The newest `count` notifications this client can describe, for Home.
    pub(super) fn recent_activity(&self, count: usize) -> Vec<Recent> {
        let model = self.engine.model();
        let today = today();
        model
            .inbox()
            .into_iter()
            .filter_map(|row| {
                let entry = entry(&model, row)?;
                let project = model
                    .issue(row.issue)
                    .and_then(|issue| model.project(issue.project))
                    .map_or(String::new(), |project| project.name.clone());
                let text = match row.kind {
                    // The comment's first line once this client has it, else the issue.
                    NotificationKind::Mention => match row
                        .comment
                        .and_then(|id| model.comment(id))
                        .and_then(|comment| summary(&comment.body_md))
                    {
                        Some(line) => format!("mentioned you on {}: {line}", entry.key),
                        None => format!("mentioned you on {} {}", entry.key, entry.title),
                    },
                    NotificationKind::Assigned => {
                        format!("assigned you {} {}", entry.key, entry.title)
                    }
                    NotificationKind::Unknown => return None,
                };
                let when = if entry.day < today {
                    date_text(entry.day, today)
                } else {
                    entry.when
                };
                Some(Recent {
                    id: entry.id,
                    actor: row.actor,
                    name: entry.actor,
                    text,
                    meta: if project.is_empty() {
                        when
                    } else {
                        format!("{when} · {project}")
                    },
                    read: entry.read,
                })
            })
            .take(count)
            .collect()
    }

    /// Opens the Inbox on `id`, from Home's Activity.
    pub(super) fn open_in_inbox(
        &mut self,
        id: NotificationId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_inbox(window, cx);
        self.focus_notification(id, window, cx);
    }
}
