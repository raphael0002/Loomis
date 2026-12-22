//! Inbox (G then I): this person's mentions and assignments, newest first, beside a preview of
//! the one in focus. Enter opens the issue and marks it read, U toggles read, Shift+U marks
//! everything read. New ones also toast.
use crate::components::segmented::{self, Size};
use std::collections::HashMap;

use crate::scale::px;
use domain::{Day, IssueId, NotificationId, READ_BATCH_MAX, UserId, toast_worthy};
use gpui_kit::{
    AnyElement, ClickEvent, Div, Entity, FocusHandle, FontWeight, KeyboardButton,
    KeyboardClickEvent, ListAlignment, ListState, Role, SharedString, Stateful, Subscription,
    Window,
    component::input::{Input, InputEvent, InputState},
    div,
    prelude::*,
    transparent_black,
};
use protocol::{NotificationKind, NotificationRow, Op};

use super::{
    OpenInbox, ReadAll, ToggleRead, Workspace,
    board::summary,
    panel::priority_label,
    planning::{date_text, day_at, today},
    project_header,
    thread::{ago, now_ms},
};
use crate::{icons::Icon, theme, ui, ui::tokens};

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
    /// The chosen notification, the one the right side shows.
    chosen: Option<NotificationId>,
    /// What the list shows, day headings among the rows; kept so the list only re-measures
    /// when they change.
    items: Vec<Item>,
    /// Keeps the focused row in view in the virtualized list.
    scroll: ListState,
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
    /// `None` for an integration.
    actor_id: Option<UserId>,
    /// The actor's avatar colours, by join order; set when the list groups the rows.
    slot: Option<usize>,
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
        actor_id: row.actor,
        slot: None,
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
                chosen: None,
                items: Vec::new(),
                scroll: ListState::new(0, ListAlignment::Top, px(200.)),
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

    /// Line `index` of the list: a day heading or a notification.
    fn inbox_item(&mut self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let p = theme::palette(cx);
        let Some(inbox) = self.inbox.as_mut() else {
            return div().into_any_element();
        };
        match inbox.items.get(index).cloned() {
            Some(Item::Group(name)) => group_label(name, &tokens::page(p.mode)),
            Some(Item::Row(entry)) => {
                let chosen = inbox.chosen == Some(entry.id);
                let focus = inbox
                    .rows
                    .entry(entry.id)
                    .or_insert_with(|| cx.focus_handle().tab_stop(true))
                    .clone();
                // The design's 2 px under each row: the list measures an item without its margin.
                div()
                    .pb(px(2.))
                    .child(row(&entry, index, chosen, &focus, &p, cx))
                    .into_any_element()
            }
            None => div().into_any_element(),
        }
    }

    /// The entries the filter keeps.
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
        let Some(id) = shown.get(next).map(|entry| entry.id) else {
            return;
        };
        // In view first, so the row is drawn when it takes focus; a group's first row brings
        // its heading along.
        if let Some(inbox) = &self.inbox
            && let Some(line) = inbox.items.iter().position(|item| item.id() == Some(id))
        {
            let heading = line
                .checked_sub(1)
                .and_then(|above| inbox.items.get(above))
                .is_some_and(|item| item.id().is_none());
            inbox
                .scroll
                .scroll_to_reveal_item(line - usize::from(heading));
        }
        self.focus_notification(id, window, cx);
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

    /// A click or Space on a row: it is chosen, shown beside the list, and read.
    fn pick_notification(
        &mut self,
        id: NotificationId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.focus_notification(id, window, cx);
        if let Some(inbox) = &mut self.inbox {
            inbox.previewed = Some(id);
        }
        let unread = self
            .engine
            .model()
            .notification(id)
            .is_some_and(|row| !row.read);
        if unread {
            self.mark(&[id], true, cx);
        }
        cx.notify();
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
        // `Inbox.dc.html:302`: the same word with nothing left unread.
        if unread.is_empty() || self.mark(&unread, true, cx) {
            self.show_toast("All caught up", cx);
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

/// The Inbox in place of the issues, when open: the list, and the chosen one beside it
/// (`Inbox.dc.html:33-173`).
pub(super) fn render(
    this: &mut Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    this.inbox.as_ref()?;
    let p = theme::palette(cx);
    let page = tokens::page(p.mode);
    let all = this.inbox_entries();
    let focused = this.focused_row(window);
    let inbox = this.inbox.as_mut()?;
    if focused.is_some() {
        inbox.previewed = focused;
    }
    let (filter, previewed) = (inbox.filter, inbox.previewed);
    let mut shown = all.iter().filter(|entry| filter.keeps(entry.kind));
    let first = shown.clone().next();
    let chosen = shown.find(|entry| Some(entry.id) == previewed).or(first);
    inbox.chosen = chosen.map(|entry| entry.id);
    let preview = chosen.map(|entry| preview_pane(this, entry, &p, cx));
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
            .bg(page.bg)
            .child(list)
            .child(
                div()
                    .id("inbox-preview")
                    .flex_grow(999.)
                    .flex_shrink(1.)
                    .flex_basis(px(420.))
                    .min_w_0()
                    .h_full()
                    .overflow_y_scroll()
                    .map(|pane| match preview {
                        Some(preview) => pane.child(preview),
                        None => pane
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(13.))
                            .text_color(page.mu)
                            .child("Select a notification to read it."),
                    }),
            )
            .into_any_element(),
    )
}

/// One line of the list: a day heading, or a notification.
#[derive(Clone)]
enum Item {
    Group(&'static str),
    Row(Box<Entry>),
}

impl Item {
    fn id(&self) -> Option<NotificationId> {
        match self {
            Self::Group(_) => None,
            Self::Row(entry) => Some(entry.id),
        }
    }
}

/// `shown` under `Today` and `Earlier`, each heading only when it has rows; earlier rows name
/// their day (`Inbox.dc.html:56-75`).
fn grouped(shown: Vec<Entry>, slots: &HashMap<UserId, usize>, today: Day) -> Vec<Item> {
    let (mut recent, mut earlier): (Vec<Item>, Vec<Item>) = (Vec::new(), Vec::new());
    for mut entry in shown {
        entry.slot = entry.actor_id.and_then(|user| slots.get(&user).copied());
        if entry.day < today {
            entry.when = date_text(entry.day, today);
            earlier.push(Item::Row(Box::new(entry)));
        } else {
            recent.push(Item::Row(Box::new(entry)));
        }
    }
    let mut items = Vec::with_capacity(recent.len() + earlier.len() + 2);
    if !recent.is_empty() {
        items.push(Item::Group("Today"));
        items.append(&mut recent);
    }
    if !earlier.is_empty() {
        items.push(Item::Group("Earlier"));
        items.append(&mut earlier);
    }
    items
}

/// The left pane: the title with Mark all, search, the filter tabs, and the notifications
/// (`Inbox.dc.html:40-75`).
fn list_pane(
    this: &mut Workspace,
    all: Vec<Entry>,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Option<Div> {
    let page = tokens::page(p.mode);
    let unread = all.iter().filter(|entry| !entry.read).count();
    let counts = Filter::ALL.map(|f| all.iter().filter(|e| f.keeps(e.kind)).count());
    let slots = project_header::avatar_slots(&this.engine.model());
    let inbox = this.inbox.as_mut()?;
    let filter = inbox.filter;
    let shown: Vec<Entry> = all.into_iter().filter(|e| inbox.shows(e)).collect();
    // Rows that left the Inbox take their focus handles with them.
    inbox
        .rows
        .retain(|id, _| shown.iter().any(|entry| entry.id == *id));
    let items = grouped(shown, &slots, today());
    if inbox
        .items
        .iter()
        .map(Item::id)
        .ne(items.iter().map(Item::id))
    {
        inbox.scroll.reset(items.len());
    }
    let empty = items.is_empty();
    inbox.items = items;
    let tabs = filter_tabs(&inbox.tabs, filter, counts, p, cx);
    let search = inbox.search.clone();
    let scroll = inbox.scroll.clone();
    Some(
        div()
            .flex_grow(1.)
            .flex_shrink(1.)
            .flex_basis(px(320.))
            .max_w(px(350.))
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .border_r_1()
            .border_color(page.b1)
            .child(
                div()
                    .pt(px(18.))
                    .px(px(16.))
                    .pb(px(12.))
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .child(header(unread, &page, p))
                    .child(search_field(&search, &page))
                    .child(tabs),
            )
            .child(
                div()
                    .id("inbox-rows")
                    .role(Role::List)
                    .aria_label("Notifications")
                    .flex_1()
                    .min_h_0()
                    .px(px(8.))
                    .pb(px(12.))
                    .map(|list| {
                        if empty {
                            list.child(
                                div()
                                    .id("inbox-empty")
                                    .role(Role::Label)
                                    .aria_label("You're all caught up.")
                                    .py(px(40.))
                                    .px(px(16.))
                                    .flex()
                                    .justify_center()
                                    .text_size(px(13.))
                                    .text_color(page.mu)
                                    .child("You're all caught up."),
                            )
                        } else {
                            // Only the rows in view are drawn; 500 of them cost what 10 do.
                            list.child(
                                gpui_kit::list(
                                    scroll,
                                    cx.processor(|this, index: usize, _, cx| {
                                        this.inbox_item(index, cx)
                                    }),
                                )
                                .size_full(),
                            )
                        }
                    }),
            ),
    )
}

/// The search field: a 14 px glass beside the text (`Inbox.dc.html:47-51`).
fn search_field(search: &Entity<InputState>, page: &tokens::PageColors) -> Div {
    div()
        .debug_selector(|| "inbox-search".to_owned())
        .h(px(34.))
        .px(px(10.))
        .flex()
        .items_center()
        .gap(px(8.))
        .rounded(px(9.))
        .border_1()
        .border_color(page.b2)
        .bg(page.card)
        .child(ui::icon(Icon::Search, 14., page.mu))
        .child(
            div().flex_1().min_w_0().text_size(px(13.)).child(
                Input::new(search)
                    .aria_label("Search inbox")
                    .appearance(false),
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
            .gap(px(5.))
            .on_click(cx.listener(move |this, _, _, cx| this.set_filter(f, cx)))
            .child(name)
            .child(
                div()
                    .font_family(theme::MONO)
                    .font_features(theme::tabular())
                    .text_size(px(10.5))
                    .opacity(0.7)
                    .child(count.to_string()),
            )
        })
        .collect::<Vec<_>>();
    segmented::track("inbox-filter", "Filter", Size::Small, p.mode).children(tabs)
}

/// The Inbox's title, how many are new, and Mark all as read.
fn header(unread: usize, page: &tokens::PageColors, p: &theme::Palette) -> Div {
    let new = format!("{unread} new");
    div()
        .flex()
        .items_center()
        .gap(px(8.))
        .child(
            div()
                .id("inbox-title")
                .role(Role::Heading)
                .aria_label("Inbox")
                .text_size(px(20.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(page.tx)
                .child("Inbox"),
        )
        .child(
            div()
                .id("inbox-new")
                .role(Role::Label)
                .aria_label(new.clone())
                .h(px(20.))
                .px(px(7.))
                .rounded_full()
                .bg(page.info_bg)
                .text_color(page.info_fg)
                .font_family(theme::MONO)
                .font_features(theme::tabular())
                .text_size(px(11.))
                .font_weight(FontWeight::MEDIUM)
                .flex()
                .items_center()
                .child(new),
        )
        .child(div().flex_1())
        .child(
            ui::icon_button(
                "inbox-read-all",
                "Mark all as read, Shift+U",
                Icon::ReadAll,
                p,
            )
            .rounded(px(8.))
            .on_click(|_, window, cx| window.dispatch_action(Box::new(ReadAll), cx)),
        )
}

/// A day heading over its notifications.
fn group_label(name: &'static str, page: &tokens::PageColors) -> AnyElement {
    div()
        .id(name)
        .role(Role::Heading)
        .aria_label(name)
        .pt(px(10.))
        .px(px(8.))
        .pb(px(6.))
        .text_size(px(12.))
        .text_color(page.mu)
        .child(name)
        .into_any_element()
}

/// One notification: who acted with the kind on their avatar, the task, what was said, and a
/// dot while unread (`Inbox.dc.html:59-72`). A click or Space chooses it; Enter opens the task.
fn row(
    entry: &Entry,
    index: usize,
    chosen: bool,
    focus: &FocusHandle,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let page = tokens::page(p.mode);
    let id = entry.id;
    let selector = format!("inbox-item-{index}");
    div()
        .id(SharedString::from(format!("notification-{id}")))
        .debug_selector(move || selector.clone())
        .role(Role::ListItem)
        .aria_label(entry.label())
        .track_focus(focus)
        .relative()
        .w_full()
        .flex()
        .gap(px(11.))
        // 9 inside a 1 px frame: the design's 10 px padding, the frame turning into the ring.
        .p(px(9.))
        .rounded(px(10.))
        .border_1()
        .border_color(transparent_black())
        .cursor_pointer()
        .when(chosen, |row| row.bg(page.sel))
        .hover(move |row| row.bg(page.hov))
        .focus_visible(|row| row.border_color(tokens::FOCUS_RING))
        .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
            if let ClickEvent::Keyboard(KeyboardClickEvent {
                button: KeyboardButton::Enter,
                ..
            }) = event
            {
                this.open_notification(id, window, cx);
            } else {
                this.pick_notification(id, window, cx);
            }
        }))
        .child(avatar(entry, &page, p))
        .child(lines(entry, &page))
        .child(
            div()
                .absolute()
                .right(px(10.))
                .bottom(px(14.))
                .size(px(7.))
                .rounded_full()
                .when(!entry.read, |dot| dot.bg(page.acc)),
        )
        .into_any_element()
}

/// Who acted, in their join-order colours, with what kind of notification on a badge.
fn avatar(entry: &Entry, page: &tokens::PageColors, p: &theme::Palette) -> Div {
    let (fill, ink) = match (entry.actor_id, entry.slot) {
        (None, _) => (page.seg, page.tx2),
        (Some(_), Some(slot)) => tokens::avatar(slot, p.mode),
        (Some(_), None) => (p.avatar, p.avatar_text),
    };
    let (badge, colour) = match entry.kind {
        NotificationKind::Mention => (Icon::KindMention, tokens::KIND_MENTION),
        NotificationKind::Assigned | NotificationKind::Unknown => {
            (Icon::KindAssigned, tokens::KIND_ASSIGNED)
        }
    };
    div()
        .relative()
        .flex_none()
        .size(px(32.))
        .child(
            div()
                .size_full()
                .rounded_full()
                .bg(fill)
                .text_color(ink)
                .text_size(px(11.))
                .font_weight(FontWeight::SEMIBOLD)
                .flex()
                .items_center()
                .justify_center()
                .child(theme::initials(&entry.actor)),
        )
        .child(
            div()
                .absolute()
                .right(px(-3.))
                .bottom(px(-3.))
                .size(px(17.))
                .rounded_full()
                .border_1()
                .border_color(page.b2)
                .bg(page.card)
                .flex()
                .items_center()
                .justify_center()
                .child(ui::icon(badge, 9., colour)),
        )
}

/// Who acted and when, the task, and what was said: one line each.
fn lines(entry: &Entry, page: &tokens::PageColors) -> Div {
    // The design's "12m", "3h": the row has no room for "ago".
    let when = entry.when.trim_end_matches(" ago").to_owned();
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(3.))
        .child(
            div()
                .flex()
                .items_baseline()
                .gap(px(8.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(13.))
                        .text_color(page.tx)
                        .font_weight(if entry.read {
                            FontWeight::MEDIUM
                        } else {
                            FontWeight::SEMIBOLD
                        })
                        .child(entry.actor.clone()),
                )
                .child(
                    div()
                        .flex_none()
                        .text_size(px(11.5))
                        .text_color(page.mu)
                        .child(when),
                ),
        )
        .child(
            div()
                .flex()
                .items_baseline()
                .gap(px(4.))
                .min_w_0()
                .child(
                    div()
                        .flex_none()
                        .font_family(theme::MONO)
                        .text_size(px(11.))
                        .text_color(page.mu)
                        .child(entry.key.clone()),
                )
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_size(px(12.5))
                        .text_color(page.tx2)
                        .child(entry.title.clone()),
                ),
        )
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_size(px(12.5))
                .text_color(page.mu)
                .child(entry.preview.clone()),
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
