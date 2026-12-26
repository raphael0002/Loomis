//! What can be done with a message, and the chat's small menus: the message's own, the emoji, what
//! goes on a message, what is heard of a channel, and New.
use crate::keys::hint;
use std::time::Duration;

use domain::{
    Action, ChannelId, ChannelKind, IssueId, IssueType, MESSAGE_EMOJI, MessageId, Notify, Priority,
    ProjectId, TITLE_MAX, Target, can,
};
use gpui_kit::{
    AnyElement, ClipboardItem, FocusHandle, Pixels, Point, Role, Stateful, TimedTransformation,
    Transformation, Window, div, prelude::*, size, transparent_black,
};
use protocol::Op;
use uuid::Uuid;

use super::{Side, Spot, Workspace, channel_title, create::Pick, message, text::MESSAGE_LINK};
use crate::{
    icons::Icon,
    scale::px,
    spots,
    theme::{self, StatusLook},
    ui::{
        self,
        tokens::{self, PageColors},
    },
    views::{
        ColumnLeft, ColumnRight,
        confirm::{self, Question},
        menu,
        panel::Aim,
        picker::{Picker, Value},
        planning::plain,
    },
};

/// One turn of the arc.
const SPIN: Duration = Duration::from_millis(900);
/// Emoji in a row of the menu.
const COLUMNS: usize = 8;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Kind {
    /// New message, New channel.
    New,
    Notify,
    Message,
    /// The answers to a message.
    Emoji,
    /// Emoji for the composer under one side.
    Write(Side),
    Attach(Side),
}

/// What can be done with a message.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Act {
    Reply,
    React,
    Task,
    Save,
    Share,
    Decide,
    Pin,
    CopyLink,
    CopyText,
    Edit,
    Delete,
}

const NOTIFY: [(Notify, &str); 3] = [
    (Notify::All, "Every message"),
    (Notify::Mentions, "Mentions and replies"),
    (Notify::Nothing, "Nothing (muted)"),
];

pub(super) const fn notify_name(notify: Notify) -> &'static str {
    match notify {
        Notify::All => "Every message",
        Notify::Mentions => "Mentions and replies",
        Notify::Nothing => "Nothing (muted)",
    }
}

/// An arc that turns while something is on its way; still with Reduce motion.
pub(super) fn spinner(page: &PageColors) -> impl IntoElement + use<> {
    ui::icon(Icon::Spinner, 16., page.mu).with_timed_transformation(
        TimedTransformation::rotation(SPIN, Transformation::default()).with_max_fps(60.),
    )
}

impl super::Chat {
    /// The message whose menu or emoji are open.
    pub(super) fn menu_on(&self) -> Option<Spot> {
        self.menu.kind().and(self.target)
    }
}

impl Workspace {
    /// Opens `kind` at the control that was pressed, or at the message with the keyboard.
    pub(super) fn open_chat_menu(
        &mut self,
        kind: Kind,
        target: Option<Spot>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let acts = target.map_or_else(Vec::new, |(side, id)| self.acts(side, id));
        let (count, focused) = match kind {
            Kind::New | Kind::Attach(_) => (2, 0),
            Kind::Notify => {
                let chat = self.chat.as_ref().and_then(|chat| chat.open);
                let now = chat.map(|open| self.engine.model().channel_notify(open));
                let at = NOTIFY.iter().position(|(notify, _)| Some(*notify) == now);
                (NOTIFY.len(), at.unwrap_or(0))
            }
            Kind::Message => (acts.len(), 0),
            Kind::Emoji if !acts.contains(&Act::React) => return,
            Kind::Emoji | Kind::Write(_) => (MESSAGE_EMOJI.len(), 0),
        };
        if count == 0 {
            return;
        }
        let back = window.focused(cx);
        let held = back.as_ref().and_then(spots::held);
        let at = spots::pressed(window).or(held).unwrap_or_default();
        if let Some(chat) = &mut self.chat {
            chat.menu_at = at;
            chat.target = target;
            chat.back = back;
            chat.menu.open(kind, count, focused, window, cx);
        }
        cx.notify();
    }

    /// The open menu goes to `at`, where the right button was pressed.
    pub(super) fn chat_menu_at(&mut self, at: Point<Pixels>) {
        if let Some(chat) = &mut self.chat {
            chat.menu_at = gpui_kit::Bounds::new(at, size(px(0.), px(0.)));
        }
    }

    /// True if a menu or the New channel dialog was open; what had the keyboard gets it back.
    pub(in crate::views) fn close_chat_popup(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(chat) = &mut self.chat else {
            return false;
        };
        let open = chat.menu.close().is_some() || chat.dialog.take().is_some();
        if open {
            chat.target = None;
            if let Some(back) = chat.back.take() {
                back.focus(window, cx);
            }
            cx.notify();
        }
        open
    }

    /// What this person can do with message `id`, in the menu's order.
    fn acts(&self, side: Side, id: MessageId) -> Vec<Act> {
        let model = self.engine.model();
        let allowed = || {
            let message = model.message(id)?;
            let (actor, room) = (model.actor(None)?, model.room(message.channel)?);
            let mut acts = Vec::new();
            if message.deleted {
                return Some(acts);
            }
            let post = domain::can_post(&actor, room);
            let marks = domain::can_mark_message(&actor, room);
            if post && side == Side::Log {
                acts.push(Act::Reply);
            }
            if post {
                acts.push(Act::React);
            }
            if marks && message.card.is_none() && !task_projects(&model).is_empty() {
                acts.push(Act::Task);
            }
            acts.push(Act::Save);
            acts.push(Act::Share);
            if marks {
                acts.extend([Act::Decide, Act::Pin]);
            }
            acts.push(Act::CopyLink);
            if !message.text.is_empty() {
                acts.push(Act::CopyText);
                if domain::can_edit_message(&actor, room, message.author) {
                    acts.push(Act::Edit);
                }
            }
            if domain::can_delete_message(&actor, room, message.author) {
                acts.push(Act::Delete);
            }
            Some(acts)
        };
        allowed().unwrap_or_default()
    }

    /// Does `act` with the message the keyboard is on.
    pub(super) fn act_on_focused(&mut self, act: Act, window: &mut Window, cx: &mut Context<Self>) {
        let chat = self.chat.as_ref();
        if let Some(spot) = chat.and_then(|chat| chat.focused_message(window, cx)) {
            self.act(spot, act, window, cx);
        }
    }

    pub(super) fn open_message_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chat = self.chat.as_ref();
        if let Some(spot) = chat.and_then(|chat| chat.focused_message(window, cx)) {
            self.open_chat_menu(Kind::Message, Some(spot), window, cx);
        }
    }

    pub(super) fn act(
        &mut self,
        spot: Spot,
        act: Act,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (side, id) = spot;
        if !self.acts(side, id).contains(&act) {
            let text = match act {
                Act::Task => "You cannot make a task from this message.",
                Act::Edit => "You can only change your own messages.",
                Act::Delete => "You can only delete your own messages.",
                _ => return,
            };
            return self.show_toast(text, cx);
        }
        let (saved, pinned, decided, text) = {
            let model = self.engine.model();
            let Some(message) = model.message(id) else {
                return;
            };
            (
                model.is_saved(id),
                message.pinned.is_some(),
                message.decided.is_some(),
                message::rich(&model, &message.text, &message.mentions).plain(),
            )
        };
        match act {
            Act::Reply => self.open_answers(id, window, cx),
            Act::React => self.open_chat_menu(Kind::Emoji, Some(spot), window, cx),
            Act::Task => self.ask_task_project(id, window, cx),
            Act::Save => {
                let said = if saved {
                    "Removed from saved"
                } else {
                    "Saved for later"
                };
                self.mark_message(Op::SaveMessage { id, on: !saved }, said, cx);
            }
            Act::Share => self.ask_where_to_share(id, window, cx),
            Act::Decide => {
                let said = if decided {
                    "Removed from decisions"
                } else {
                    "Added to the decision log"
                };
                self.mark_message(Op::DecideMessage { id, on: !decided }, said, cx);
            }
            Act::Pin => {
                let said = if pinned { "Unpinned" } else { "Pinned" };
                self.mark_message(Op::PinMessage { id, on: !pinned }, said, cx);
            }
            Act::CopyLink => {
                cx.write_to_clipboard(ClipboardItem::new_string(format!("{MESSAGE_LINK}{id}")));
                self.show_toast("Message link copied", cx);
            }
            Act::CopyText => {
                cx.write_to_clipboard(ClipboardItem::new_string(text));
                self.show_toast("Text copied", cx);
            }
            Act::Edit => self.edit_message(spot, window, cx),
            Act::Delete => self.ask_to_delete(spot, window, cx),
        }
    }

    /// Sends `op` and says what it did, with Undo.
    fn mark_message(&mut self, op: Op, said: &'static str, cx: &mut Context<Self>) {
        if let Some(step) = self.edit(vec![op], cx) {
            self.show_undo(said, step, cx);
        }
    }

    fn ask_to_delete(&mut self, (side, id): Spot, window: &mut Window, cx: &mut Context<Self>) {
        let answered = {
            let model = self.engine.model();
            model.message(id).is_some_and(|message| message.replies > 0)
        };
        let text = if answered {
            "Everyone here stops seeing it. Its replies stay."
        } else {
            "Everyone here stops seeing it."
        };
        let question = Question {
            title: "Delete this message?".to_owned(),
            text: text.to_owned(),
            verb: "Delete",
            icon: Icon::Trash,
        };
        let yes = move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            let op = Op::DeleteMessage { id, deleted: true };
            if let Some(step) = this.edit(vec![op], cx) {
                this.show_undo("Message deleted", step, cx);
                // Its row leaves the page and would take the keyboard with it.
                this.write_message(side, window, cx);
            }
        };
        confirm::ask(question, yes, window, cx);
    }

    /// Where message `id` is passed on to: the channels and people this person may write to.
    fn ask_where_to_share(&mut self, id: MessageId, window: &mut Window, cx: &mut Context<Self>) {
        let choices = {
            let model = self.engine.model();
            let Some(actor) = model.actor(None) else {
                return;
            };
            let from = model.message(id).map(|message| message.channel);
            let directs = model.directs().into_iter().map(|(row, _)| row);
            let all = model.channels().into_iter().chain(directs);
            let open = all.filter(|row| {
                let room = model.room(row.id);
                Some(row.id) != from && room.is_some_and(|room| domain::can_post(&actor, room))
            });
            let choice = |row: &protocol::ChannelRow| {
                let name = channel_title(&model, row);
                let name = match row.kind {
                    ChannelKind::Direct => name,
                    _ => format!("#{name}"),
                };
                let mut choice = plain(name, Value::Channel(row.id));
                if row.kind == ChannelKind::Client {
                    choice.detail = Some("A client reads it");
                }
                choice
            };
            open.map(choice).collect::<Vec<_>>()
        };
        if choices.is_empty() {
            return self.show_toast("There is nowhere else to share it yet.", cx);
        }
        self.show_picker(Aim::Chat(Pick::Share(id)), window, cx, |window, cx| {
            Picker::new("Share to", choices, None, window, cx)
        });
    }

    /// Passes message `id` on to `channel`; asks first when a client reads it there.
    pub(super) fn share(
        &mut self,
        id: MessageId,
        channel: ChannelId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (name, client) = {
            let model = self.engine.model();
            let Some(row) = model.channel(channel) else {
                return;
            };
            (channel_title(&model, row), row.kind == ChannelKind::Client)
        };
        let send = move |this: &mut Self, _: &mut Window, cx: &mut Context<Self>, name: String| {
            let op = Op::PostMessage {
                id: super::message_id(),
                channel,
                thread: None,
                text: String::new(),
                mentions: Vec::new(),
                files: Vec::new(),
                card: None,
                share: Some(id),
            };
            if this.send(vec![op], cx) {
                this.show_toast(format!("Shared to {name}"), cx);
            }
        };
        if !client {
            return send(self, window, cx, name);
        }
        let question = Question {
            title: format!("Share to #{name}?"),
            text: "A client can see this channel. They will read the whole message and who wrote \
                   it."
            .to_owned(),
            verb: "Share",
            icon: Icon::Share,
        };
        let yes = move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            send(this, window, cx, name);
        };
        confirm::ask(question, yes, window, cx);
    }

    /// Which project the task from message `id` goes to; with one project there is no question.
    fn ask_task_project(&mut self, id: MessageId, window: &mut Window, cx: &mut Context<Self>) {
        let projects = task_projects(&self.engine.model());
        if let [(only, _)] = projects.as_slice() {
            return self.ask_to_make_task(id, *only, window, cx);
        }
        let now = self.selected.map(Value::Project);
        let choices = projects
            .into_iter()
            .map(|(id, name)| plain(name, Value::Project(id)))
            .collect();
        self.show_picker(Aim::Chat(Pick::Task(id)), window, cx, |window, cx| {
            Picker::new("Make the task in", choices, now, window, cx)
        });
    }

    /// Makes the task, asking first when message `id` is not for everyone: the project's people
    /// will read what it says.
    pub(super) fn ask_to_make_task(
        &mut self,
        id: MessageId,
        project: ProjectId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let from = {
            let model = self.engine.model();
            let channel = model.message(id).map(|message| message.channel);
            let channel = channel.and_then(|channel| model.channel(channel));
            let closed = channel.filter(|row| row.kind != ChannelKind::Public);
            let project = model.project(project).map(|project| project.name.clone());
            closed
                .map(|row| super::place_name(&model, row.id))
                .zip(project)
        };
        let Some((place, name)) = from else {
            return self.make_task(id, project, cx);
        };
        let question = Question {
            title: format!("Make a task in {name}?"),
            text: format!(
                "This was written {place}, which not everyone can read. The task shows what it \
                 says to everyone in {name}."
            ),
            verb: "Make task",
            icon: Icon::OpenTask,
        };
        let yes = move |this: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
            this.make_task(id, project, cx);
        };
        confirm::ask(question, yes, window, cx);
    }

    /// A task named by the first line of message `id`, with all it says as its description; its
    /// card goes on the message.
    fn make_task(&mut self, id: MessageId, project: ProjectId, cx: &mut Context<Self>) {
        let made = {
            let model = self.engine.model();
            let mut states: Vec<_> = model.states().filter(|s| s.project == project).collect();
            states.sort_by(|a, b| a.sort_key.cmp(&b.sort_key));
            let order: Vec<_> = states.iter().map(|s| (s.id, s.category)).collect();
            let message = model.message(id);
            message
                .zip(domain::start_state(&order))
                .map(|(message, state)| (message::summary(&model, message), message, state))
                .map(|(said, message, state)| {
                    let text = message::rich(&model, &message.text, &message.mentions).plain();
                    let shared = message.shared.as_ref().map(|shared| shared.text.clone());
                    let text = if text.is_empty() {
                        shared.unwrap_or_default()
                    } else {
                        text
                    };
                    let first = text.lines().find(|line| !line.trim().is_empty());
                    let title: String = first.map_or(said, |line| line.trim().to_owned());
                    let title: String = title.chars().take(TITLE_MAX).collect();
                    (title, text, state)
                })
        };
        let place = made.and_then(|(title, text, state)| {
            let sort_key = self.end_of(project, state)?;
            Some((title, text, state, sort_key))
        });
        let Some((title, text, state, sort_key)) = place else {
            return self.show_toast("The task could not be placed. Try again.", cx);
        };
        let issue = IssueId::from_uuid(Uuid::now_v7());
        let ops = vec![
            Op::CreateIssue {
                id: issue,
                project,
                title: title.clone(),
                description_md: text,
                state,
                issue_type: IssueType::Task,
                priority: Priority::None,
                assignee: None,
                sort_key,
            },
            Op::SetMessageCard {
                id,
                card: Some(issue),
            },
        ];
        if self.send(ops, cx) {
            self.show_toast(format!("“{title}” created from this message"), cx);
        }
    }

    /// The task that goes on the message being written under `side`.
    fn ask_card(&mut self, side: Side, window: &mut Window, cx: &mut Context<Self>) {
        let Some(place) = self.writing_place(side) else {
            return;
        };
        let choices = {
            let model = self.engine.model();
            let mut issues: Vec<_> = model
                .issues()
                .filter(|issue| !issue.archived && issue.number > 0)
                .collect();
            issues.sort_by_key(|issue| std::cmp::Reverse(issue.id));
            let looks: std::collections::HashMap<_, _> = model
                .states()
                .map(|state| (state.id, StatusLook::of(state)))
                .collect();
            let choices = issues.into_iter().map(|issue| {
                let key = crate::views::planning::issue_key(&model, issue);
                let name = format!("{key} {}", issue.title);
                let mut choice = plain(name, Value::Parent(Some(issue.id)));
                choice.icon = looks.get(&issue.state).copied();
                choice
            });
            choices.collect::<Vec<_>>()
        };
        self.show_picker(Aim::Chat(Pick::Card(place)), window, cx, |window, cx| {
            Picker::new("Add a task", choices, None, window, cx)
        });
    }

    fn step_chat_menu(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        match self.chat.as_ref().and_then(|chat| chat.menu.kind()) {
            Some(Kind::Emoji | Kind::Write(_)) => {
                let by = isize::try_from(COLUMNS).unwrap_or(1);
                self.step_emoji(if forward { by } else { -by }, window, cx);
            }
            _ => {
                if let Some(chat) = &self.chat {
                    chat.menu.step(forward, window, cx);
                }
            }
        }
    }

    fn step_emoji(&mut self, by: isize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(chat) = &self.chat else {
            return;
        };
        let rows = chat.menu.rows();
        let now = rows.iter().position(|row| row.is_focused(window));
        let next = now.map_or(Some(0), |now| now.checked_add_signed(by));
        if let Some(row) = next.and_then(|next| rows.get(next)) {
            row.focus(window, cx);
        }
    }

    /// Closes the open menu, then does `pick`.
    fn pick_in_menu(
        &mut self,
        pick: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_chat_popup(window, cx);
        pick(self, window, cx);
    }
}

/// The projects this person may add a task to, by name.
fn task_projects(model: &client::Model) -> Vec<(ProjectId, String)> {
    let may = |project: &protocol::ProjectRow| {
        let target = Target {
            visibility: project.visibility,
            assignee: None,
        };
        let actor = model.actor(Some(project.id));
        actor.is_some_and(|actor| can(&actor, Action::CreateIssue, &target))
    };
    let projects = model.projects().filter(|p| !p.archived && may(p));
    let mut projects: Vec<_> = projects.map(|p| (p.id, p.name.clone())).collect();
    projects.sort_by(|a, b| a.1.cmp(&b.1));
    projects
}

/// The open menu, over the page.
fn layer(
    this: &mut Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    let chat = this.chat.as_ref()?;
    let (kind, at, target) = (chat.menu.kind()?, chat.menu_at, chat.target);
    let rows = chat.menu.rows().to_vec();
    let page = tokens::page(theme::palette(cx).mode);
    let (width, panel) = match kind {
        Kind::New => (200., new_menu(&rows, &page, cx)),
        Kind::Notify => (220., notify_menu(this, &rows, &page, cx)?),
        Kind::Message => (228., message_menu(this, target?, &rows, &page, cx)),
        Kind::Emoji | Kind::Write(_) => (288., emoji_menu(kind, target, &rows, &page, cx)),
        Kind::Attach(side) => (240., attach_menu(side, &rows, &page, cx)),
    };
    let panel = panel
        .debug_selector(|| "chat-menu".to_owned())
        .on_mouse_down_out(cx.listener(|this, _, window, cx| {
            this.close_chat_popup(window, cx);
        }));
    let popup = spots::popup(at, width, panel, window);
    Some(
        gpui_kit::deferred(popup)
            .with_priority(1)
            .into_any_element(),
    )
}

type Panel = Stateful<gpui_kit::Div>;

fn surface(label: &'static str, width: f32, page: &PageColors, cx: &Context<Workspace>) -> Panel {
    menu::surface(label, label, width, page, Workspace::step_chat_menu, cx)
}

fn entry(name: impl Into<String>, icon: Icon, key: &str) -> menu::Text {
    menu::Text {
        name: name.into(),
        hint: key.to_owned(),
        mark: menu::Mark::Icon(icon),
        ..menu::Text::default()
    }
}

fn new_menu(rows: &[FocusHandle], page: &PageColors, cx: &mut Context<Workspace>) -> Panel {
    surface("New", 224., page, cx)
        .child(
            menu::item(
                "chat-menu-message",
                rows.first(),
                entry("New message", Icon::Chat, "N"),
                false,
                page,
            )
            .on_click(cx.listener(|this, _, window, cx| {
                this.pick_in_menu(Workspace::new_message, window, cx);
            })),
        )
        .child(
            menu::item(
                "chat-menu-channel",
                rows.get(1),
                entry("New channel", Icon::Hash, hint("Shift+N")),
                false,
                page,
            )
            .on_click(cx.listener(|this, _, window, cx| {
                this.pick_in_menu(Workspace::new_channel, window, cx);
            })),
        )
}

fn notify_menu(
    this: &Workspace,
    rows: &[FocusHandle],
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Option<Panel> {
    let open = this.chat.as_ref()?.open?;
    let now = this.engine.model().channel_notify(open);
    let items = NOTIFY.iter().enumerate().map(|(at, (notify, name))| {
        let notify = *notify;
        let text = menu::Text {
            name: (*name).to_owned(),
            ..menu::Text::default()
        };
        let id = format!("chat-notify-{at}");
        menu::item(id, rows.get(at), text, notify == now, page).on_click(cx.listener(
            move |this, _, window, cx| {
                this.close_chat_popup(window, cx);
                this.set_channel_notify(open, notify, cx);
            },
        ))
    });
    let items: Vec<_> = items.collect();
    let panel = surface("Notify me about", 220., page, cx);
    Some(
        panel
            .child(menu::title("Notify me about", page))
            .children(items),
    )
}

fn attach_menu(
    side: Side,
    rows: &[FocusHandle],
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Panel {
    surface("Attach", 240., page, cx)
        .child(
            menu::item(
                "chat-attach-file",
                rows.first(),
                entry("Upload from this computer", Icon::Upload, ""),
                false,
                page,
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                this.close_chat_popup(window, cx);
                if let Some(place) = this.writing_place(side) {
                    Workspace::pick_files(place, window, cx);
                }
            })),
        )
        .child(
            menu::item(
                "chat-attach-task",
                rows.get(1),
                entry("A task", Icon::OpenTask, ""),
                false,
                page,
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                this.pick_in_menu(
                    |this, window, cx| this.ask_card(side, window, cx),
                    window,
                    cx,
                );
            })),
        )
}

fn message_menu(
    this: &Workspace,
    spot: Spot,
    rows: &[FocusHandle],
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Panel {
    let (saved, pinned, decided) = {
        let model = this.engine.model();
        let message = model.message(spot.1);
        (
            model.is_saved(spot.1),
            message.is_some_and(|message| message.pinned.is_some()),
            message.is_some_and(|message| message.decided.is_some()),
        )
    };
    let acts = this.acts(spot.0, spot.1);
    let mut panel = surface("Message", 228., page, cx);
    let mut parted = false;
    for (at, act) in acts.into_iter().enumerate() {
        let (name, icon, key) = match act {
            Act::Reply => ("Reply in thread", Icon::Reply, "R"),
            Act::React => ("Add reaction", Icon::Emoji, hint("Shift+R")),
            Act::Task => ("Make a task from this", Icon::OpenTask, "T"),
            Act::Save if saved => ("Remove from saved", Icon::Bookmark, "S"),
            Act::Save => ("Save for later", Icon::Bookmark, "S"),
            Act::Share => ("Share to…", Icon::Share, hint("Shift+S")),
            Act::Decide if decided => ("Not a decision any more", Icon::Check, "D"),
            Act::Decide => ("Mark as a decision", Icon::Check, "D"),
            Act::Pin if pinned => ("Unpin", Icon::Pin, "P"),
            Act::Pin => ("Pin to channel", Icon::Pin, "P"),
            Act::CopyLink => ("Copy link", Icon::Link, hint("Ctrl+Shift+C")),
            Act::CopyText => ("Copy text", Icon::Copy, ""),
            Act::Edit => ("Edit", Icon::Edit, "E"),
            Act::Delete => ("Delete", Icon::Trash, hint("Shift+Del")),
        };
        if matches!(act, Act::Edit | Act::Delete) && !std::mem::replace(&mut parted, true) {
            panel = panel.child(div().h(px(1.)).mx(px(8.)).my(px(5.)).bg(page.b1));
        }
        let text = menu::Text {
            danger: act == Act::Delete,
            ..entry(name, icon, key)
        };
        let id = format!("chat-act-{act:?}").to_lowercase();
        let pick = move |this: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>| {
            this.act(spot, act, window, cx);
        };
        panel =
            panel.child(menu::item(id, rows.get(at), text, false, page).on_click(
                cx.listener(move |this, _, window, cx| this.pick_in_menu(pick, window, cx)),
            ));
    }
    panel
}

fn emoji_menu(
    kind: Kind,
    target: Option<Spot>,
    rows: &[FocusHandle],
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Panel {
    let hov = page.hov;
    let cells = MESSAGE_EMOJI.iter().enumerate().map(|(at, emoji)| {
        div()
            .id(("chat-emoji", at))
            .debug_selector(move || format!("chat-emoji-{at}"))
            .role(Role::MenuItem)
            .aria_label(*emoji)
            .when_some(rows.get(at), InteractiveElement::track_focus)
            .size(px(32.))
            .rounded(px(8.))
            .border_1()
            .border_color(transparent_black())
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(18.))
            .cursor_pointer()
            .hover(move |cell| cell.bg(hov))
            .focus(move |cell| cell.bg(hov))
            .focus_visible(|cell| cell.border_color(tokens::FOCUS_RING))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.close_chat_popup(window, cx);
                match (kind, target) {
                    (Kind::Write(side), _) => {
                        if let Some(place) = this.writing_place(side) {
                            this.add_to_composer(place, emoji, false, window, cx);
                        }
                    }
                    (_, Some((_, id))) => this.toggle_emoji(id, (*emoji).to_owned(), cx),
                    _ => {}
                }
            }))
            .child(*emoji)
    });
    let cells: Vec<_> = cells.collect();
    surface("Emoji", 288., page, cx)
        .p(px(8.))
        .flex()
        .flex_wrap()
        .gap(px(2.))
        .on_action(cx.listener(|this, _: &ColumnLeft, window, cx| this.step_emoji(-1, window, cx)))
        .on_action(cx.listener(|this, _: &ColumnRight, window, cx| this.step_emoji(1, window, cx)))
        .children(cells)
}

/// What a menu or dialog of the chat draws over the page.
pub(in crate::views) fn popups(
    this: &mut Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> [Option<AnyElement>; 2] {
    [
        layer(this, window, cx),
        super::create::layer(this, window, cx),
    ]
}
