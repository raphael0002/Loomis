//! Inbox (G then I): what happened that is this person's business, newest first, beside a preview of
//! the one in focus. Enter opens the issue and marks it read, U toggles read, Shift+U marks
//! everything read. New ones also toast.
use crate::components::segmented::{self, Size};
use crate::ui::Clickable as _;
use std::{collections::HashMap, time::Duration};

use crate::{front, scale::px};
use client::now_ms;
use domain::{
    Approval, CommentId, Day, DomainError, IssueId, MessageId, NotificationId, READ_BATCH_MAX,
    UserId, comment_body, toast_worthy,
};
use gpui_kit::{
    AnyElement, ClickEvent, Div, Entity, FocusHandle, FontWeight, KeyboardButton,
    KeyboardClickEvent, ListAlignment, ListOffset, ListState, Pixels, Point, Role, SharedString,
    Stateful, Subscription, Task, Window,
    component::{
        Sizable as _,
        input::{InputEvent, InputState},
    },
    div,
    prelude::*,
    transparent_black,
};
use protocol::{
    ChatNoticeKind, ChatNoticeRow, NotificationKind, NotificationRow, Op, RenewalNoticeRow, Row,
    SubscriptionRow, WeekNoticeKind, WeekNoticeRow,
};
use tokio::sync::oneshot;
use uuid::Uuid;
#[cfg(windows)]
use {
    notify_rust::NotificationResponse,
    std::{
        sync::atomic::{AtomicUsize, Ordering},
        thread,
    },
};

use super::{
    OpenChat, OpenInbox, ReadAll, ToggleRead, Workspace,
    board::summary,
    chat::{self, Tab},
    conversation::{
        self,
        details::{self, Details},
    },
    mention, menu,
    planning::{date_text, day_at, today},
    project_header, scroll,
    thread::{NOT_IN_PROJECT, ago},
};
use crate::{icons::Icon, sound::Sound, theme, ui, ui::tokens};

/// The page's least width for the list, the conversation and the details side by side.
const ROOMY: f32 = 980.;
/// Under this the list stands over the conversation, not beside it.
const STACKS: f32 = 640.;
/// Long enough for the details to ease out.
const LEAVES: Duration = Duration::from_millis(300);

/// A notification's height with the 2 px under it.
pub(super) const ROW: f32 = 77.;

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

    fn keeps(self, sort: Sort) -> bool {
        match self {
            Self::All => true,
            Self::Mentions => sort == Sort::Mention,
            Self::Assigned => sort == Sort::Assigned,
        }
    }
}

/// What a notification is about, as its badge says.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Sort {
    Mention,
    Assigned,
    Comment,
    Moved,
    Pull,
    Week,
    Renewal,
}

impl Sort {
    const fn badge(self) -> (Icon, gpui_kit::Rgba) {
        match self {
            Self::Mention => (Icon::KindMention, tokens::KIND_MENTION),
            Self::Assigned => (Icon::KindAssigned, tokens::KIND_ASSIGNED),
            Self::Comment => (Icon::Chat, tokens::KIND_COMMENT),
            Self::Moved => (Icon::EventStatus, tokens::EVENT_STATUS),
            Self::Pull => (Icon::PullRequest, tokens::KIND_PULL),
            Self::Week => (Icon::Clock, tokens::KIND_WEEK),
            Self::Renewal => (Icon::Reset, tokens::KIND_WEEK),
        }
    }
}

pub(super) struct Inbox {
    /// The screen itself, focused while it has no rows, so its keys still work.
    pub(super) focus: FocusHandle,
    rows: HashMap<NotificationId, FocusHandle>,
    filter: Filter,
    /// The notification the preview shows: the focused row, or the last one focused while the
    /// preview's own buttons hold focus.
    previewed: Option<NotificationId>,
    tabs: [FocusHandle; 3],
    open: FocusHandle,
    /// The Details toggle, and whether the aside shows (`Inbox.dc.html:87`): until someone says,
    /// it does where it has room beside the conversation.
    details_toggle: FocusHandle,
    details: Option<bool>,
    /// The aside is easing out, so it is still drawn.
    leaving: Option<Task<()>>,
    /// Where the press beside the floating aside went down that closed it: on the toggle, that
    /// same press must not open it again.
    closed_at: Option<Point<Pixels>>,
    /// What the aside keeps between draws.
    pub(super) aside: details::State,
    /// The issue whose thread was last asked for, so it is asked for once.
    watching: Option<IssueId>,
    /// The composer under the conversation, whether it holds only spaces, and who its
    /// placeholder says it answers.
    composer: Entity<InputState>,
    blank: bool,
    reply_to: String,
    /// The task the composer's text is for, and the drafts left on other tasks.
    composer_for: Option<IssueId>,
    drafts: HashMap<IssueId, String>,
    send: FocusHandle,
    _composer: Subscription,
    /// The chosen notification, the one the right side shows.
    chosen: Option<NotificationId>,
    /// The rows' one Tab stop: the focused row, else the chosen one, else the first in view.
    stop: Option<NotificationId>,
    /// What the list shows, day headings among the rows; kept so the list only re-measures
    /// when they change.
    items: Vec<Item>,
    /// Keeps the focused row in view in the virtualized list.
    pub(super) scroll: ListState,
    /// The search field, and what it holds: only notifications that mention it are shown.
    search: Entity<InputState>,
    query: String,
    _search: Subscription,
}

/// One notification as the screen shows it.
#[derive(Clone)]
struct Entry {
    id: NotificationId,
    /// `None` for one about a message in the chat, or a timesheet week.
    issue: Option<IssueId>,
    sort: Sort,
    read: bool,
    /// "Ada mentioned you on WEB-2 Fix login"
    text: String,
    when: String,
    day: Day,
    actor: String,
    /// `None` for an integration.
    actor_id: Option<UserId>,
    /// The actor's avatar colours, by join order; set when the list groups the rows.
    slot: Option<ui::Face>,
    created_ms: i64,
    /// "WEB-2", or nothing for a message or a week.
    key: String,
    /// The task's title, where the message is ("in design"), or which week.
    title: String,
    /// The comment's first line, or what happened: "Assigned you".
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
        .on_action(cx.listener(|this, _: &OpenChat, window, cx| this.open_chat(window, cx)))
        .on_action(cx.listener(|this, _: &ToggleRead, window, cx| this.toggle_read(window, cx)))
        .on_action(cx.listener(|this, _: &ReadAll, _, cx| this.read_everything(cx)))
}

fn member_name(model: &client::Model, user: UserId) -> String {
    let member = model.member(user);
    member.map_or_else(|| "A former member".to_owned(), |m| m.name.clone())
}

/// "Ada mentioned you on WEB-2 Fix login", and when; `None` while its issue is unknown here.
fn describe(model: &client::Model, row: &Row) -> Option<(String, i64)> {
    let entry = match row {
        Row::Notification(row) => entry(model, row),
        Row::WeekNotice(row) => week_entry(model, row),
        Row::RenewalNotice(row) => renewal_entry(model, row, model.subscription(row.subscription)?),
        _ => None,
    }?;
    Some((entry.text, entry.created_ms))
}

fn entry(model: &client::Model, row: &NotificationRow) -> Option<Entry> {
    let issue = model.issue(row.issue)?;
    let key = model.project(issue.project).map_or("", |p| p.key.as_str());
    let named = format!("{key}-{} {}", issue.number, issue.title);
    let state = model.states().find(|state| state.id == issue.state);
    let state = state.map_or("another status", |state| state.name.as_str());
    let actor = match row.actor {
        Some(user) => member_name(model, user),
        None => "GitHub".to_owned(),
    };
    let said = (row.comment)
        .and_then(|id| model.comment(id))
        .and_then(|comment| summary(&comment.body_md))
        .map(|line| line.to_string());
    let (sort, text, preview) = match row.kind {
        NotificationKind::Mention => (
            Sort::Mention,
            format!("{actor} mentioned you on {named}"),
            said.unwrap_or_else(|| "Mentioned you".to_owned()),
        ),
        NotificationKind::Assigned => (
            Sort::Assigned,
            format!("{actor} assigned {named} to you"),
            "Assigned you".to_owned(),
        ),
        NotificationKind::Comment => (
            Sort::Comment,
            format!("{actor} commented on {named}"),
            said.unwrap_or_else(|| "Commented".to_owned()),
        ),
        NotificationKind::Moved => (
            Sort::Moved,
            format!("{actor} moved {named} to {state}"),
            format!("Moved to {state}"),
        ),
        NotificationKind::PullOpened
        | NotificationKind::PullMerged
        | NotificationKind::PullClosed => {
            let what = match row.kind {
                NotificationKind::PullOpened => "opened",
                NotificationKind::PullMerged => "merged",
                _ => "closed",
            };
            let text = format!("Pull request {what} for {named}");
            (Sort::Pull, text, format!("Pull request {what}"))
        }
        NotificationKind::Unknown => return None,
    };
    Some(Entry {
        id: row.id,
        issue: Some(row.issue),
        sort,
        read: row.read,
        text,
        when: ago(row.created_ms),
        day: day_at(row.created_ms),
        actor,
        actor_id: row.actor,
        slot: None,
        created_ms: row.created_ms,
        key: format!("{key}-{}", issue.number),
        title: issue.title.clone(),
        preview,
    })
}

/// A mention in the chat, or an answer there; `None` while its message is unknown here.
fn chat_entry(model: &client::Model, row: &ChatNoticeRow) -> Option<Entry> {
    let place = chat::place_name(model, row.channel);
    let actor = member_name(model, row.actor);
    let text = match row.kind {
        ChatNoticeKind::Mention => format!("{actor} mentioned you {place}"),
        ChatNoticeKind::Reply => format!("{actor} replied {place}"),
        ChatNoticeKind::Shout => format!("{actor} told everyone {place}"),
        ChatNoticeKind::Reminder => format!("You asked to be told of this {place}"),
        ChatNoticeKind::MissedCall => format!("{actor} called you {place}"),
        ChatNoticeKind::Unknown => return None,
    };
    let message = model.message(row.message);
    let preview = message.map_or_else(|| text.clone(), |message| chat::summary(model, message));
    Some(Entry {
        id: row.id,
        issue: None,
        sort: Sort::Mention,
        read: model.notice_read(row),
        text,
        when: ago(row.created_ms),
        day: day_at(row.created_ms),
        actor,
        actor_id: Some(row.actor),
        slot: None,
        created_ms: row.created_ms,
        key: String::new(),
        title: place,
        preview,
    })
}

/// A timesheet week handed in or decided; `None` for a kind from a newer server.
fn week_entry(model: &client::Model, row: &WeekNoticeRow) -> Option<Entry> {
    let actor = member_name(model, row.actor);
    let (text, preview) = match row.kind {
        WeekNoticeKind::Submitted => {
            let week = model.week_approval(row.owner, row.week_start);
            let now = match week.map(|week| week.status) {
                Some(Approval::Submitted) => "Waits for your decision",
                Some(Approval::Approved) => "Approved",
                Some(Approval::Rejected) => "Sent back",
                Some(Approval::Withdrawn) | None => "No decision needed any more",
            };
            ("handed in a week", now)
        }
        WeekNoticeKind::Approved => ("approved your week", "Approved"),
        WeekNoticeKind::Rejected => ("sent back your week", "Sent back to you"),
        WeekNoticeKind::Unknown => return None,
    };
    let week = format!("Week of {}", date_text(row.week_start, today()));
    Some(Entry {
        id: row.id,
        issue: None,
        sort: Sort::Week,
        read: row.read,
        text: format!("{actor} {text}: {week}"),
        when: ago(row.created_ms),
        day: day_at(row.created_ms),
        actor,
        actor_id: Some(row.actor),
        slot: None,
        created_ms: row.created_ms,
        key: String::new(),
        title: week,
        preview: preview.to_owned(),
    })
}

/// Something the project pays for renews soon, today or a while ago: never at what price.
fn renewal_entry(
    model: &client::Model,
    row: &RenewalNoticeRow,
    paid: &SubscriptionRow,
) -> Option<Entry> {
    let project = model.project(row.project)?.name.clone();
    let day = date_text(row.due, today());
    Some(Entry {
        id: row.id,
        issue: None,
        sort: Sort::Renewal,
        read: row.read,
        text: format!("{} renews on {day}", paid.name),
        when: ago(row.created_ms),
        day: day_at(row.created_ms),
        actor: paid.name.clone(),
        actor_id: None,
        slot: None,
        created_ms: row.created_ms,
        key: String::new(),
        title: format!("Renews on {day}"),
        preview: project,
    })
}

impl Workspace {
    /// The Inbox at Activity.
    pub(super) fn open_inbox(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_inbox_on(Tab::Activity, window, cx);
    }

    /// The channels and conversations.
    pub(super) fn open_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_inbox_on(Tab::Messages, window, cx);
    }

    fn open_inbox_on(&mut self, tab: Tab, window: &mut Window, cx: &mut Context<Self>) {
        // It would keep its own thread loaded behind this page.
        self.close_panel(window, cx);
        self.close_people(window, cx);
        self.close_work(window, cx);
        self.close_budget(window, cx);
        self.close_subscriptions(window, cx);
        self.close_insights(window, cx);
        self.close_github(window, cx);
        self.close_docs(window, cx);
        self.close_sprints(window, cx);
        self.close_milestones(window, cx);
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
                    inbox.scroll.scroll_to(ListOffset::default());
                    cx.notify();
                }
            });
            let composer = cx.new(|cx| InputState::new(window, cx).placeholder("Reply…"));
            let composing = cx.subscribe_in(
                &composer,
                window,
                |this, composer, event, window, cx| match event {
                    InputEvent::PressEnter {
                        secondary: false, ..
                    } => this.send_inbox_message(window, cx),
                    InputEvent::Change => {
                        this.mention_typed(composer.entity_id(), cx);
                        let blank = composer.read(cx).value().trim().is_empty();
                        if let Some(inbox) = &mut this.inbox
                            && inbox.blank != blank
                        {
                            inbox.blank = blank;
                            cx.notify();
                        }
                    }
                    // The card's border and glow follow focus.
                    InputEvent::Focus | InputEvent::Blur => cx.notify(),
                    InputEvent::PressEnter { .. } => {}
                },
            );
            self.inbox = Some(Inbox {
                focus: cx.focus_handle(),
                rows: HashMap::new(),
                filter: Filter::All,
                previewed: None,
                tabs: [(); 3].map(|()| cx.focus_handle().tab_stop(true)),
                open: cx.focus_handle().tab_stop(true),
                details_toggle: cx.focus_handle().tab_stop(true),
                details: None,
                leaving: None,
                closed_at: None,
                aside: details::State::new(cx),
                watching: None,
                composer,
                blank: true,
                reply_to: String::new(),
                composer_for: None,
                drafts: HashMap::new(),
                send: cx.focus_handle().tab_stop(true),
                _composer: composing,
                chosen: None,
                stop: None,
                items: Vec::new(),
                scroll: ListState::new(0, ListAlignment::Top, px(200.)),
                search,
                query: String::new(),
                _search: events,
            });
        }
        self.ready_chat(tab, window, cx);
        if self.chat_shown() {
            self.focus_chat(window, cx);
            return cx.notify();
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
        self.leave_chat();
        if self.panel.is_none() {
            self.engine.open_thread(None);
        }
        self.focus.focus(window, cx);
        true
    }

    /// Every notification this client can describe, newest first.
    fn inbox_entries(&self) -> Vec<Entry> {
        let model = self.engine.model();
        let tasks = model.inbox().into_iter();
        let chat = model.chat_notices().into_iter();
        let mut entries: Vec<Entry> = tasks
            .filter_map(|row| entry(&model, row))
            .chain(chat.filter_map(|row| chat_entry(&model, row)))
            .chain((model.week_notices()).filter_map(|row| week_entry(&model, row)))
            .chain(
                (model.renewal_notices())
                    .filter_map(|(row, paid)| renewal_entry(&model, row, paid)),
            )
            .collect();
        entries.sort_by_key(|entry| std::cmp::Reverse(entry.created_ms));
        entries
    }

    /// Line `index` of the list: a day heading or a notification.
    fn inbox_item(&mut self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let p = theme::palette(cx);
        let Some(inbox) = self.inbox.as_mut() else {
            return div().into_any_element();
        };
        match inbox.items.get(index).cloned() {
            Some(Item::Group(name)) => div()
                .child(group_label(name, &tokens::page(p.mode)))
                .into_any_element(),
            Some(Item::Row(entry)) => {
                let chosen = inbox.chosen == Some(entry.id);
                let focus = inbox
                    .rows
                    .entry(entry.id)
                    .or_insert_with(|| cx.focus_handle())
                    .clone()
                    .tab_stop(inbox.stop == Some(entry.id));
                // The design's 2 px under each row: the list measures an item without its margin.
                {
                    let row = row(&entry, index, chosen, &focus, &p, cx);
                    div().pb(px(2.)).child(row)
                }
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
            // The list and the preview start over at the filter's first notification.
            inbox.previewed = None;
            inbox.scroll.scroll_to(ListOffset::default());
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
                .or_insert_with(|| cx.focus_handle())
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
    pub(super) fn mark(
        &mut self,
        ids: &[NotificationId],
        read: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        if ids.is_empty() {
            return false;
        }
        ids.chunks(READ_BATCH_MAX).all(|ids| {
            let ids = ids.to_vec();
            self.mutate(Op::ReadNotifications { ids, read }, cx)
        })
    }

    /// The message a mention or an answer in the chat is about.
    fn noticed(&self, id: NotificationId) -> Option<(MessageId, bool)> {
        let model = self.engine.model();
        let row = model.chat_notices().into_iter().find(|row| row.id == id)?;
        Some((row.message, model.notice_read(row)))
    }

    /// Shows the message a notice is about where it was written, or its week in the timesheet;
    /// true if `id` is such a notice.
    fn open_notice(
        &mut self,
        id: NotificationId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let week = self.engine.model().week_notice(id).copied();
        if let Some(week) = week {
            if !week.read {
                self.mark(&[id], true, cx);
            }
            let decides = week.kind == WeekNoticeKind::Submitted;
            self.open_week(week.week_start, decides, window, cx);
            return true;
        }
        let renewal = self.engine.model().renewal_notice(id).copied();
        if let Some(renewal) = renewal {
            if !renewal.read {
                self.mark(&[id], true, cx);
            }
            self.show_subscription(renewal.project, renewal.subscription, window, cx);
            return true;
        }
        let Some((message, read)) = self.noticed(id) else {
            return false;
        };
        self.go_to(message, (!read).then_some(id), window, cx);
        true
    }

    /// Enter or Open task: the issue opens in its project, and the notification counts as read.
    pub(super) fn open_notification(
        &mut self,
        id: NotificationId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.open_notice(id, window, cx) {
            return;
        }
        let found = {
            let model = self.engine.model();
            let row = model.notification(id);
            row.filter(|row| model.issue(row.issue).is_some())
                .map(|row| (row.issue, row.read))
        };
        let Some((issue, read)) = found else {
            return;
        };
        if !read {
            self.mark(&[id], true, cx);
        }
        self.leave_inbox_for(issue, window, cx);
    }

    /// Opens `issue` in its project, in place of the Inbox.
    pub(super) fn leave_inbox_for(
        &mut self,
        issue: IssueId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let project = self.engine.model().issue(issue).map(|row| row.project);
        let Some(project) = project else {
            return;
        };
        self.close_inbox(window, cx);
        self.select_project(project, window, cx);
        self.open_panel(issue, window, cx);
    }

    /// Mention and Code: their text joins the message, and the cursor goes back to it.
    pub(super) fn add_to_message(
        &mut self,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(composer) = self.inbox.as_ref().map(|inbox| inbox.composer.clone()) else {
            return;
        };
        composer.update(cx, |state, cx| {
            let value = conversation::appended(&state.value(), text);
            state.set_value(value, window, cx);
            state.focus(window, cx);
        });
        self.mention_typed(composer.entity_id(), cx);
    }

    /// Enter or Send: the message joins the chosen task's thread, and the composer empties.
    pub(super) fn send_inbox_message(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(issue), Some(composer)) = (
            self.chosen_issue(),
            self.inbox.as_ref().map(|inbox| inbox.composer.clone()),
        ) else {
            return;
        };
        let raw = composer.read(cx).value();
        let body = match comment_body(&raw) {
            Ok(body) => body.to_owned(),
            Err(DomainError::EmptyComment) => return,
            Err(_) => return self.show_toast("A message can be at most 10,000 characters.", cx),
        };
        if !self.may_comment(issue) {
            return self.show_toast(NOT_IN_PROJECT, cx);
        }
        if !self.can_write(cx) {
            return;
        }
        let op = Op::CreateComment {
            id: CommentId::from_uuid(Uuid::now_v7()),
            issue,
            parent: None,
            body_md: body,
        };
        if self.mutate(op, cx) {
            self.mention = None;
            composer.update(cx, |state, cx| state.set_value("", window, cx));
        }
    }

    /// Log time: 15 minutes on the chosen task, today (`Inbox.dc.html:132`).
    pub(super) fn log_quarter_hour(&mut self, cx: &mut Context<Self>) {
        if let Some(issue) = self.chosen_issue() {
            self.logged_preset(issue, today(), 15, cx);
        }
    }

    /// The task behind the chosen notification.
    pub(super) fn chosen_issue(&self) -> Option<IssueId> {
        let id = self.inbox.as_ref()?.chosen?;
        self.engine.model().notification(id).map(|row| row.issue)
    }

    /// Whether the aside lies over the conversation, for want of room beside it.
    fn details_float(&self, window: &Window) -> bool {
        self.page_width(window) < ROOMY
    }

    fn details_open(&self, window: &Window) -> bool {
        let asked = self.inbox.as_ref().and_then(|inbox| inbox.details);
        asked.unwrap_or_else(|| !self.details_float(window))
    }

    /// The Details toggle: the aside beside the conversation comes and goes.
    pub(super) fn toggle_inbox_details(
        &mut self,
        event: &ClickEvent,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let open = self.details_open(window);
        let closed = (self.inbox.as_mut()).and_then(|inbox| inbox.closed_at.take());
        if !menu::same_press(closed, event) {
            self.show_details(!open, cx);
        }
    }

    fn show_details(&mut self, open: bool, cx: &mut Context<Self>) {
        let leaving = (!open && !cx.reduce_motion()).then(|| {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(LEAVES).await;
                this.update(cx, |this, cx| {
                    if let Some(inbox) = &mut this.inbox {
                        inbox.leaving = None;
                    }
                    cx.notify();
                })
                .ok();
            })
        });
        if let Some(inbox) = &mut self.inbox {
            inbox.details = Some(open);
            inbox.leaving = leaving;
        }
        cx.notify();
    }

    /// A press beside the floating aside closes it, unless a picker it opened takes the press.
    pub(super) fn press_beside_details(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        if self.picker.is_some() {
            return;
        }
        if let Some(inbox) = &mut self.inbox {
            inbox.closed_at = Some(at);
        }
        self.show_details(false, cx);
    }

    /// Esc: true if the aside lay over the conversation; focus goes back to its toggle.
    pub(super) fn leave_details(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.inbox.is_none() || !self.details_float(window) || !self.details_open(window) {
            return false;
        }
        self.put_details_away(window, cx);
        true
    }

    /// Closes the aside; focus goes back to its toggle.
    pub(super) fn put_details_away(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_details(false, cx);
        if let Some(inbox) = &self.inbox {
            inbox.details_toggle.focus(window, cx);
        }
    }

    /// A click or Space on a row: it is chosen, shown beside the list, and read.
    fn pick_notification(
        &mut self,
        id: NotificationId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.open_notice(id, window, cx) {
            return;
        }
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
    pub(super) fn flip_read(&mut self, id: NotificationId, cx: &mut Context<Self>) {
        let task = {
            let model = self.engine.model();
            let task = model.notification(id).map(|row| row.read);
            task.or_else(|| model.week_notice(id).map(|row| row.read))
                .or_else(|| model.renewal_notice(id).map(|row| row.read))
        };
        let Some(read) = task.or_else(|| self.noticed(id).map(|(_, read)| read)) else {
            return;
        };
        if !self.mark(&[id], !read, cx) {
            self.can_write(cx);
        }
    }

    /// U: the focused notification becomes unread again, or read.
    fn toggle_read(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.chat_shown() {
            return;
        }
        match self.focused_notification(window) {
            Some(id) => self.flip_read(id, cx),
            None => self.show_toast("Pick a notification first: J and K move through them.", cx),
        }
    }

    /// Tells about notifications that just arrived: in the window when it is in front, else
    /// with a Windows toast. Old ones (back from a night offline) only wait in the Inbox.
    pub(super) fn announce_arrivals(&mut self, window: &Window, cx: &mut Context<Self>) {
        let now = now_ms();
        // One for all that came together.
        let mut sound = None;
        while let Ok(row) = self.engine.arrivals().try_recv() {
            let told = describe(&self.engine.model(), &row);
            if let Some((text, at)) = told
                && toast_worthy(at, now)
            {
                let about = match &row {
                    Row::Notification(row) => Told::Notice(row.id),
                    Row::WeekNotice(row) => Told::Notice(row.id),
                    Row::RenewalNotice(row) => Told::Notice(row.id),
                    Row::ChatNotice(row) => Told::Notice(row.id),
                    _ => Told::Loomis,
                };
                self.tell(text, about, window, cx);
                let mention =
                    matches!(row, Row::Notification(row) if row.kind == NotificationKind::Mention);
                sound = sound.max(Some(if mention {
                    Sound::Mention
                } else {
                    Sound::Message
                }));
            }
        }
        while let Ok(row) = self.engine.rings().try_recv() {
            // What is on the screen needs no telling.
            if !toast_worthy(row.created_ms, now) || self.sees(&row, window) {
                continue;
            }
            let (text, mine) = {
                let model = self.engine.model();
                let author = model.member(row.author);
                let author = author.map_or("Someone", |m| conversation::first_name(&m.name));
                let place = chat::place_name(&model, row.channel);
                let text = format!("{author} {place}: {}", chat::summary(&model, &row));
                (text, row.mentions.contains(&model.me()))
            };
            self.tell(text, Told::Message(row.id), window, cx);
            sound = sound.max(Some(if mine { Sound::Mention } else { Sound::Message }));
        }
        if let Some(sound) = sound {
            self.hear(sound);
        }
    }

    fn tell(&mut self, text: String, about: Told, window: &Window, cx: &mut Context<Self>) {
        // It is in the Inbox, and counted there.
        if self.engine.model().is_not_disturbed() {
            return;
        }
        // The others in the call would read it.
        if self.screen_is_seen() {
            return;
        }
        let in_app = format!("{text}. G then I opens Notifications.");
        if window.is_window_active() {
            return self.show_toast(in_app, cx);
        }
        notify((text, in_app), about, window, cx);
    }

    /// The system's notification was clicked: Loomis comes forward with what it told of.
    pub(super) fn open_told(&mut self, about: Told, window: &mut Window, cx: &mut Context<Self>) {
        front::bring(window, cx);
        match about {
            Told::Notice(id) => {
                let open = move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                    this.open_notification(id, window, cx);
                };
                self.after_unsaved(open, window, cx);
            }
            Told::Message(id) => {
                let open = move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                    this.open_chat(window, cx);
                    this.go_to_message(id, window, cx);
                };
                self.after_unsaved(open, window, cx);
            }
            Told::Loomis => {}
        }
    }
}

/// What a notification of the system tells of.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Told {
    Notice(NotificationId),
    Message(MessageId),
    /// Something the window shows as it is.
    Loomis,
}

/// The system says `text`, and a click on it opens what it is about; where the system refuses,
/// the window says `in_app`.
pub(super) fn notify(
    (text, in_app): (String, String),
    about: Told,
    window: &Window,
    cx: &Context<Workspace>,
) {
    let (press, pressed) = oneshot::channel();
    // Off the UI thread: Windows may take a moment to show it.
    let shown = cx
        .background_executor()
        .spawn(async move { desktop_toast(&text, press) });
    cx.spawn_in(window, async move |this, cx| {
        // The window may be gone; nothing to tell or open then.
        if !shown.await {
            let _ = this.update(cx, |this, cx| this.show_toast(in_app, cx));
        } else if pressed.await.is_ok() {
            let _ = this.update_in(cx, |this, window, cx| this.open_told(about, window, cx));
        }
    })
    .detach();
}

/// The system's own notification; `false` when it refuses it, so the window says it instead. A
/// click on it brings Loomis forward, which macOS does by itself.
#[cfg(target_os = "macos")]
fn desktop_toast(text: &str, _: oneshot::Sender<()>) -> bool {
    // Names the sender (installer/macos/Info.plist). Outside its .app bundle macOS does not know
    // Loomis, and would drop the notification without a word.
    static KNOWN: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if !KNOWN.get_or_init(|| notify_rust::set_application("com.loomis.desktop").is_ok()) {
        return false;
    }
    let mut toast = notify_rust::Notification::new();
    toast.summary("Loomis").body(text).show().is_ok()
}

/// Notifications a click is waited for at a time. One that Windows puts away unseen may never say
/// that it is over, and each holds a thread.
#[cfg(windows)]
const WAITING_MAX: usize = 8;

/// The system's own notification; `false` when it refuses it, so the window says it instead.
/// `press` hears of a click on it.
#[cfg(windows)]
fn desktop_toast(text: &str, press: oneshot::Sender<()>) -> bool {
    static WAITING: AtomicUsize = AtomicUsize::new(0);
    let Some(id) = crate::sender::id() else {
        return false;
    };
    let mut toast = notify_rust::Notification::new();
    toast.summary("Loomis").body(text).app_id(id);
    let Ok(shown) = toast.show() else {
        return false;
    };
    if WAITING.fetch_add(1, Ordering::Relaxed) >= WAITING_MAX {
        WAITING.fetch_sub(1, Ordering::Relaxed);
        return true;
    }
    thread::spawn(move || {
        let mut clicked = false;
        // An error means that nothing more is heard of it.
        let _ = shown.wait_for_response(|answer: &NotificationResponse| {
            clicked = matches!(answer, NotificationResponse::Default);
        });
        WAITING.fetch_sub(1, Ordering::Relaxed);
        if clicked {
            // Loomis may be closing.
            let _ = press.send(());
        }
    });
    true
}

#[cfg(not(any(windows, target_os = "macos")))]
fn desktop_toast(_: &str, _: oneshot::Sender<()>) -> bool {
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
    if this.chat_shown() {
        return chat::render(this, &p, window, cx);
    }
    let all = this.inbox_entries();
    let focused = this.focused_row(window);
    let inbox = this.inbox.as_mut()?;
    if focused.is_some() {
        inbox.previewed = focused;
    }
    let (filter, previewed) = (inbox.filter, inbox.previewed);
    let mut shown = all.iter().filter(|entry| filter.keeps(entry.sort));
    let first = shown.clone().next();
    let chosen = shown
        .find(|entry| Some(entry.id) == previewed)
        .or(first)
        .map(|entry| (entry.id, entry.issue));
    inbox.chosen = chosen.map(|(id, _)| id);
    let task = chosen.and_then(|(id, issue)| Some((id, issue?)));
    // The panel keeps its own thread loaded; the Inbox asks for the chosen one's otherwise.
    let ask = task
        .map(|(_, issue)| issue)
        .filter(|issue| inbox.watching != Some(*issue));
    if let Some(issue) = ask
        && this.panel.is_none()
    {
        inbox.watching = Some(issue);
        this.watch_thread(issue);
    }
    let stacked = this.page_width(window) < STACKS;
    let right = task.and_then(|task| conversation_of(this, task, stacked, &p, window, cx));
    let said = chosen
        .filter(|(_, issue)| issue.is_none())
        .and_then(|(id, _)| all.iter().find(|entry| entry.id == id))
        .cloned();
    // Over nothing, the list has the page to itself.
    let alone = stacked && right.is_none();
    let list = list_pane(this, all, (stacked, alone), &p, window, cx)?;
    let screen_focus = this.inbox.as_ref()?.focus.clone();
    Some(
        div()
            .id("inbox")
            .key_context("Inbox")
            .track_focus(&screen_focus)
            .role(Role::Region)
            .aria_label("Notifications")
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .when(stacked, Styled::flex_col)
            .relative()
            .overflow_hidden()
            .child(list)
            .map(|row| match right {
                Some(panes) => row.children(panes),
                None if alone => row,
                None => row.child({
                    let page = tokens::page(p.mode);
                    match &said {
                        Some(said) => without_task(said, &page, cx),
                        None => beside().child("Select a notification to read it."),
                    }
                    .text_color(page.mu)
                }),
            })
            .into_any_element(),
    )
}

/// The chosen task as a conversation, and its details beside it.
fn conversation_of(
    this: &mut Workspace,
    (id, issue): (NotificationId, IssueId),
    stacked: bool,
    p: &theme::Palette,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Option<[AnyElement; 2]> {
    let said = this.mention_said(window, cx);
    let (shown, floating) = (this.details_open(window), this.details_float(window));
    let (conversation, me) = {
        let model = this.engine.model();
        let me = model
            .member(model.me())
            .map_or_else(String::new, |m| m.name.clone());
        (conversation::read(&model, issue, p.accent)?, me)
    };
    let reply = conversation::reply_to(&conversation, &me);
    let inbox = this.inbox.as_mut()?;
    if inbox.swap_drafts(issue, window, cx) {
        this.mention = None;
    }
    if inbox.reply_to != reply {
        inbox.composer.update(cx, |state, cx| {
            state.set_placeholder(reply.clone(), window, cx);
        });
        inbox.reply_to = reply;
    }
    let (leaving, toggle, open, send, state, blank) = (
        inbox.leaving.is_some(),
        inbox.details_toggle.clone(),
        inbox.open.clone(),
        inbox.send.clone(),
        inbox.composer.clone(),
        inbox.blank,
    );
    let label = mention::label("Message", state.entity_id(), said.as_ref());
    let look = (blank, stacked);
    let footer = conversation::composer(&state, label, look, &send, window, p, cx);
    // The aside has an Open task of its own.
    let open = (!shown || floating).then_some(&open);
    let talk = conversation::pane(&conversation, id, (shown, &toggle), open, footer, p, cx);
    let details = (shown || leaving)
        .then(|| Details::read(this, issue, id, &conversation))
        .flatten();
    let room = this.page_width(window);
    let aside = details::aside(this, details, (shown, floating), room, p, cx);
    Some([talk.into_any_element(), aside.into_any_element()])
}

/// The room beside the list when no task is chosen.
fn beside() -> Div {
    div()
        .flex_grow(999.)
        .flex_shrink(1.)
        .flex_basis(px(420.))
        .p(px(24.))
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(6.))
        .text_size(px(13.))
}

/// A notification about a message or a week: who did what, what was said, and the way there.
fn without_task(entry: &Entry, page: &tokens::PageColors, cx: &mut Context<Workspace>) -> Div {
    let id = entry.id;
    let (go, tip) = match entry.sort {
        Sort::Week => ("Open timesheet", "Open timesheet, Enter"),
        Sort::Renewal => ("Open subscriptions", "Open subscriptions, Enter"),
        _ => ("Open conversation", "Open conversation, Enter"),
    };
    beside()
        .child(
            div()
                .text_size(px(15.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(page.tx)
                .child(entry.text.clone()),
        )
        .child(
            div()
                .max_w(px(420.))
                .text_center()
                .line_height(gpui_kit::relative(1.5))
                .child(entry.preview.clone()),
        )
        .child(
            ui::text_button("inbox-go-to-message", go)
                .debug_selector(|| "inbox-go-to-message".to_owned())
                .outline()
                .small()
                .mt(px(8.))
                .tooltip(tip)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.open_notice(id, window, cx);
                })),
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
fn grouped(shown: Vec<Entry>, slots: &HashMap<UserId, ui::Face>, today: Day) -> Vec<Item> {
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
    (stacked, alone): (bool, bool),
    p: &theme::Palette,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> Option<Div> {
    let page = tokens::page(p.mode);
    let counts = Filter::ALL.map(|f| all.iter().filter(|e| f.keeps(e.sort)).count());
    let slots = project_header::avatar_slots(&this.engine.model());
    let search = this.inbox.as_ref()?.search.clone();
    let head = chat::head(this, &search, p, cx)?;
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
        let top = inbox.scroll.logical_scroll_top();
        inbox.scroll.reset_with_uniform_height(items.len(), px(ROW));
        // Further down, the notification at the top stays there when others come or go.
        if top.item_ix > 0 {
            // A day's heading has no id: the first notification under it stands in for it.
            let mut below = inbox.items.iter().skip(top.item_ix).enumerate();
            let kept = below.find_map(|(by, item)| Some((by, item.id()?)));
            let at = kept.and_then(|(by, id)| {
                let now = items.iter().position(|item| item.id() == Some(id))?;
                Some(now.saturating_sub(by))
            });
            inbox.scroll.scroll_to(ListOffset {
                item_ix: at.unwrap_or(top.item_ix.min(items.len().saturating_sub(1))),
                offset_in_item: top.offset_in_item,
            });
        }
    }
    let empty = items.is_empty();
    inbox.items = items;
    let focused = inbox.rows.iter().find(|(_, row)| row.is_focused(window));
    let wanted = focused.map(|(id, _)| *id).or(inbox.chosen);
    let line = |id| inbox.items.iter().position(|item| item.id() == Some(id));
    let stop = scroll::tab_line(&inbox.scroll, wanted.and_then(line), ROW, |line| {
        inbox.items[line].id().is_some()
    });
    inbox.stop = stop.and_then(|line| inbox.items[line].id());
    let scroll = inbox.scroll.clone();
    let filters = {
        let tabs = filter_tabs(&inbox.tabs, filter, counts, p, cx);
        div().px(px(16.)).pb(px(8.)).child(tabs)
    };
    Some(
        chat::frame(false, &page)
            .when(stacked, |pane| {
                pane.w_full().h(px(386.)).border_r_0().border_b_1()
            })
            .when(alone, |pane| pane.h_full().border_b_0())
            .child(head)
            .child(filters)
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
        .clickable()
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

/// Who acted, in their join-order colours. What kind of notification it is takes the corner that
/// elsewhere has their status.
fn avatar(entry: &Entry, page: &tokens::PageColors, p: &theme::Palette) -> Div {
    let face = ui::avatar_plain(&entry.actor, entry.slot, 32., p);
    let (badge, colour) = entry.sort.badge();
    div()
        .relative()
        .flex_none()
        .size(px(32.))
        .child(if entry.actor_id.is_some() {
            face
        } else {
            face.bg(page.seg).text_color(page.tx2)
        })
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
                .when(!entry.key.is_empty(), |line| {
                    line.child(
                        div()
                            .flex_none()
                            .font_family(theme::MONO)
                            .text_size(px(11.))
                            .text_color(page.mu)
                            .child(entry.key.clone()),
                    )
                })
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
                // Room for the dot.
                .when(!entry.read, |line| line.pr(px(16.)))
                .truncate()
                .text_size(px(12.5))
                .text_color(page.mu)
                .child(entry.preview.clone()),
        )
}

impl Inbox {
    pub(super) fn composer(&self) -> Entity<InputState> {
        self.composer.clone()
    }

    /// Puts away what was being written on another task and brings back `issue`'s; true if the
    /// composer changed tasks.
    fn swap_drafts(
        &mut self,
        issue: IssueId,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) -> bool {
        if self.composer_for == Some(issue) {
            return false;
        }
        let draft = self.composer.read(cx).value().to_string();
        let left = self.composer_for.replace(issue);
        let back = swap_draft(&mut self.drafts, left, draft, issue);
        self.blank = back.trim().is_empty();
        self.composer
            .update(cx, |state, cx| state.set_value(back, window, cx));
        true
    }

    /// The thread is gone (the panel let it go); the chosen one is asked for again.
    pub(super) const fn forget_thread(&mut self) {
        self.watching = None;
    }

    /// Whether `entry` passes the filter tab and the search.
    fn shows(&self, entry: &Entry) -> bool {
        self.filter.keeps(entry.sort) && entry.mentions(&self.query)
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

/// An unread notification as Home's Waiting on you shows it (`Dashboard.dc.html:130-133`).
pub(super) struct Waiting {
    pub(super) id: NotificationId,
    pub(super) issue: IssueId,
    /// "WEB-2".
    pub(super) key: String,
    pub(super) actor: Option<UserId>,
    /// "Ada", "A former member", or "An integration".
    pub(super) name: String,
    /// "mentioned you on WEB-2: can you review…", "assigned you WEB-7 Timeline zoom".
    pub(super) text: String,
    /// "12m ago", or "Dec 9" before today.
    pub(super) when: String,
    /// A comment to reply to, not an assignment.
    pub(super) mention: bool,
}

impl Workspace {
    /// The newest `count` unread notifications this client can describe, with `keep` whatever
    /// its place, and how many there are in all; for Home.
    pub(super) fn waiting(
        &self,
        count: usize,
        keep: Option<NotificationId>,
    ) -> (Vec<Waiting>, usize) {
        let model = self.engine.model();
        let today = today();
        let unread: Vec<_> = model
            .inbox()
            .into_iter()
            .filter(|row| row.kind != NotificationKind::Unknown)
            .filter(|row| !row.read || Some(row.id) == keep)
            .filter(|row| model.issue(row.issue).is_some())
            .collect();
        let shown = unread
            .iter()
            .enumerate()
            .filter(|(at, row)| *at < count || Some(row.id) == keep)
            .filter_map(|(_, row)| {
                let entry = entry(&model, row)?;
                let mention = entry.sort == Sort::Mention;
                let (key, title) = (&entry.key, &entry.title);
                // The comment's first line once this client has it, else the issue.
                let said = (row.comment).and_then(|id| model.comment(id));
                let about = match said.and_then(|comment| summary(&comment.body_md)) {
                    Some(line) => format!("{key}: {line}"),
                    None => format!("{key} {title}"),
                };
                let text = match entry.sort {
                    Sort::Mention => format!("mentioned you on {about}"),
                    Sort::Comment => format!("commented on {about}"),
                    // "Moved to Done" and "Pull request merged", with the task in them.
                    Sort::Moved => {
                        let to = entry.preview.trim_start_matches("Moved ");
                        format!("moved {key} {title} {to}")
                    }
                    Sort::Pull => {
                        let done = entry.preview.trim_start_matches("Pull request ");
                        format!("{done} a pull request for {key} {title}")
                    }
                    Sort::Assigned | Sort::Week | Sort::Renewal => {
                        format!("assigned you {key} {title}")
                    }
                };
                let known = row.actor.is_some_and(|user| model.member(user).is_some());
                let name = match entry.actor.split_whitespace().next() {
                    Some(first) if known => first.to_owned(),
                    _ => entry.actor,
                };
                Some(Waiting {
                    id: entry.id,
                    issue: row.issue,
                    key: entry.key,
                    actor: row.actor,
                    name,
                    text,
                    when: if entry.day < today {
                        date_text(entry.day, today)
                    } else {
                        entry.when
                    },
                    mention,
                })
            })
            .collect();
        (shown, unread.len())
    }
}

/// A draft stays with its task: moving from `left` to `to` sets `draft` aside (unless it is
/// only spaces) and gives back `to`'s own.
pub(super) fn swap_draft(
    drafts: &mut HashMap<IssueId, String>,
    left: Option<IssueId>,
    draft: String,
    to: IssueId,
) -> String {
    if let Some(left) = left {
        if draft.trim().is_empty() {
            drafts.remove(&left);
        } else {
            drafts.insert(left, draft);
        }
    }
    drafts.remove(&to).unwrap_or_default()
}
