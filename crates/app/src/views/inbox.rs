//! Inbox (G then I): this person's mentions and assignments, newest first, beside a preview of
//! the one in focus. Enter opens the issue and marks it read, U toggles read, Shift+U marks
//! everything read. New ones also toast.
use std::collections::HashMap;

use crate::scale::px;
use domain::{Day, IssueId, NotificationId, READ_BATCH_MAX, toast_worthy};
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
            ui::tab(
                SharedString::from(format!("inbox-filter-{name}")),
                format!("{name}, {count}"),
                f == filter,
                focus,
                p,
            )
            .flex_1()
            .on_click(cx.listener(move |this, _, _, cx| this.set_filter(f, cx)))
            .child(name)
            .child(
                div()
                    .text_size(px(11.5))
                    .text_color(p.text_faint)
                    .child(count.to_string()),
            )
        })
        .collect::<Vec<_>>();
    ui::tab_list("inbox-filter", "Show", p).children(tabs)
}

/// "Inbox", how many are new, and Mark all read.
fn header(unread: usize, p: &theme::Palette) -> Div {
    div()
        .px(px(20.))
        .pt(px(18.))
        .pb(px(14.))
        .flex()
        .items_center()
        .gap(px(10.))
        .child(
            div()
                .id("inbox-title")
                .role(Role::Heading)
                .aria_label("Inbox")
                .text_size(px(20.))
                .font_weight(FontWeight::SEMIBOLD)
                .child("Inbox"),
        )
        .when(unread > 0, |row| {
            row.child(
                div()
                    .px(px(8.))
                    .py(px(1.))
                    .rounded(px(6.))
                    .bg(p.info_bg)
                    .text_color(p.accent_text)
                    .font_family(theme::MONO)
                    .text_size(px(11.5))
                    .child(format!("{unread} new")),
            )
        })
        .child(div().flex_1())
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
    .flex()
    .items_start()
    .gap(px(12.))
    .px(px(12.))
    .py(px(10.))
    .h(px(60.))
    .overflow_hidden()
    .rounded(px(10.))
    // Enter on a focused row arrives here too, as a keyboard click.
    .on_click(cx.listener(move |this, _, window, cx| this.open_notification(id, window, cx)))
    .child(ui::avatar(&entry.actor, 32., false, p))
    .child(
        div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(2.))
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
                            .text_color(strong)
                            .when(!entry.read, |name| name.font_weight(FontWeight::SEMIBOLD))
                            .child(entry.actor),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_size(px(12.))
                            .text_color(p.text_faint)
                            .child(entry.when),
                    ),
            )
            .child(
                div()
                    .flex()
                    .gap(px(6.))
                    .text_size(px(13.))
                    .child(
                        div()
                            .flex_none()
                            .font_family(theme::MONO)
                            .text_size(px(11.5))
                            .text_color(p.text_faint)
                            .child(entry.key),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_color(strong)
                            .child(entry.title),
                    ),
            )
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
                            .text_size(px(12.5))
                            .text_color(p.text_muted)
                            .child(entry.preview),
                    )
                    .when(!entry.read, |line| {
                        line.child(div().size(px(7.)).flex_none().rounded_full().bg(p.accent))
                    }),
            ),
    )
    .into_any_element()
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
    let status = status.map_or_else(String::new, |s| s.name.clone());
    let place = format!("{} · {status}", project.map_or("", |p| p.name.as_str()));
    drop(model);
    let Some(inbox) = this.inbox.as_ref() else {
        return div().id("inbox-preview-body");
    };
    let id = entry.id;
    let read_label = if entry.read {
        "Mark as unread, U"
    } else {
        "Mark as read, U"
    };
    let event = match entry.kind {
        NotificationKind::Mention => format!("{} mentioned you · {}", entry.actor, entry.when),
        NotificationKind::Assigned | NotificationKind::Unknown => {
            format!("{} assigned this to you · {}", entry.actor, entry.when)
        }
    };
    div()
        .id("inbox-preview-body")
        .role(Role::Group)
        .aria_label(format!("Preview, {} {}", entry.key, entry.title))
        .px(px(28.))
        .pt(px(22.))
        .pb(px(28.))
        .flex()
        .flex_col()
        .gap(px(18.))
        .child(titled(entry, colour, place, p))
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
                    ui::outlined("inbox-read", read_label, &inbox.read, p)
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
                .rounded(px(12.))
                .border_1()
                .border_color(p.card_border)
                .bg(p.card)
                .px(px(16.))
                .py(px(8.))
                .children(
                    [
                        ("Status", status),
                        ("Assignee", assignee),
                        ("Priority", priority.to_owned()),
                        ("Due", due),
                    ]
                    .map(|(name, value)| detail(name, value, p)),
                ),
        )
        .child(happened(entry, event, p))
}

/// The key, the title, and "Website · In progress".
fn titled(entry: &Entry, colour: gpui_kit::Rgba, place: String, p: &theme::Palette) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(6.))
        .child(
            div()
                .font_family(theme::MONO)
                .text_size(px(12.))
                .text_color(p.text_faint)
                .child(entry.key.clone()),
        )
        .child(
            div()
                .text_size(px(20.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(entry.title.clone()),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .text_size(px(12.5))
                .text_color(p.text_muted)
                .child(div().size(px(7.)).rounded_full().bg(colour))
                .child(place),
        )
}

/// Who did what and when, with what they wrote.
fn happened(entry: &Entry, event: String, p: &theme::Palette) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(8.))
        .child(
            div()
                .text_size(px(12.5))
                .text_color(p.text_muted)
                .child(event),
        )
        .child(
            div()
                .flex()
                .items_start()
                .gap(px(10.))
                .child(ui::avatar(&entry.actor, 28., false, p))
                .child(
                    div()
                        .id("inbox-said")
                        .role(Role::Label)
                        .aria_label(entry.preview.clone())
                        .max_w(px(520.))
                        .px(px(14.))
                        .py(px(10.))
                        .rounded(px(12.))
                        .bg(p.well)
                        .border_1()
                        .border_color(p.card_border)
                        .text_size(px(13.5))
                        .child(entry.preview.clone()),
                ),
        )
}

/// One "Status   In progress" line of the details card.
fn detail(name: &'static str, value: String, p: &theme::Palette) -> Div {
    div()
        .h(px(34.))
        .flex()
        .items_center()
        .text_size(px(13.))
        .child(
            div()
                .w(px(104.))
                .flex_none()
                .text_color(p.text_muted)
                .child(name),
        )
        .child(div().flex_1().min_w_0().truncate().child(value))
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
