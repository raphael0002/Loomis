//! One line of a conversation: a day, "New", or a message with what is on it
//! (`Inbox.dc.html:150-183`).
use crate::keys::hint;
use crate::ui::Clickable as _;
use std::{collections::HashMap, rc::Rc, sync::Arc, time::Duration};

use client::{Connection, Delivery, Replied};
use domain::{
    AttachmentId, ChannelId, Day, FileKind, IssueId, MessageId, PictureId,
    REACTIONS_PER_MESSAGE_MAX, Shout, StatusCategory, UserId,
};
use gpui_kit::{
    Animation, AnimationExt as _, AnyElement, App, Corners, Div, Entity, FontWeight, Image,
    MouseButton, MouseDownEvent, MouseUpEvent, Rgba, Role, SharedString, Stateful, Toggled, Window,
    component::input::TextareaState, div, prelude::*, relative, transparent_black,
};
use protocol::{CallState, IssueRow, MessageEvent, MessageFile, MessageRow, Op};

use super::{
    Chat, Side, Spot, Who, Workspace,
    compose::joins,
    conversation,
    menus::{Act, Kind},
    poll,
    read::Line,
    spoken, talk,
    text::{self, Drawn, Said},
    tool, who,
};
use crate::{
    icons::Icon,
    motion,
    scale::px,
    shell, spots,
    theme::{self, Palette, StatusLook},
    ui::{
        self,
        tokens::{self, PageColors},
    },
    views::{
        confirm::{self, Question},
        files::{self, From, Item, file_keys, more},
        mine,
        panel::Property,
        people::kit,
        planning::{
            clock_at, date_text, day_and_minute, day_at, day_heading, issue_key, size_text, today,
        },
    },
};

/// How long a message stands out after someone was sent to it.
pub(super) const FLASH: Duration = Duration::from_millis(1_800);

/// The task on a message.
struct Card {
    issue: IssueId,
    title: String,
    key: String,
    status: String,
    look: StatusLook,
    assignee: Option<Who>,
    due: String,
    late: bool,
}

struct Reaction {
    emoji: String,
    /// Of one of the workspace's own.
    picture: Option<PictureId>,
    count: usize,
    mine: bool,
    names: String,
}

/// What another message said, passed on.
struct Shared {
    id: MessageId,
    /// Who wrote it, where this person may read it, and when.
    from: String,
    /// They may read it where it was written.
    known: bool,
    files: Vec<Item>,
}

/// The message another one replies to, in a line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Original {
    Here {
        id: MessageId,
        who: Who,
        text: String,
    },
    Deleted,
    /// It is being asked for.
    Unknown(MessageId),
}

/// What a message says, read once for each state of the model.
pub(super) struct Reading {
    text: Said,
    shared: Option<Said>,
    original: Option<Original>,
}

/// A hidden part of a text someone opened: the message, whether it is in what the message passes
/// on, and its place there.
pub(super) type Opened = (MessageId, bool, usize);

/// Most names a list of who reacted says before it counts the rest.
const NAMES: usize = 12;

/// The status of a message that goes once there is a connection.
const WAITS: &str = "Waiting for a connection";

/// What was done to a message.
struct Marks {
    edited: bool,
    pinned: bool,
    decided: bool,
}

/// What this person may do with a message.
struct Rights {
    answer: bool,
    /// Write an answer to it in this place; a reaction needs less.
    reply: bool,
    mark: bool,
}

/// A message as it is drawn, read from the model in one go.
struct Shown {
    id: MessageId,
    who: Who,
    time: String,
    deleted: bool,
    marks: Marks,
    said: Rc<Reading>,
    /// The hidden parts that show, of the text and of what it passes on.
    opened: [Vec<usize>; 2],
    shared: Option<Shared>,
    files: Vec<Item>,
    card: Option<Card>,
    poll: Option<poll::Shown>,
    /// It has a card this person cannot see.
    hidden_card: bool,
    reactions: Vec<Reaction>,
    replies: u32,
    repliers: Vec<Who>,
    last_reply: String,
    /// How far it got, under this person's newest message and under those that wait.
    status: Option<&'static str>,
    sending: bool,
    may: Rights,
}

/// The text of a message with its people and tasks; `shout` when it tells the whole channel.
pub(super) fn rich(
    model: &client::Model,
    raw: &str,
    mentions: &[UserId],
    shout: Option<Shout>,
) -> Said {
    let person = |handle: &str| {
        if shout.is_some_and(|shout| shout_name(shout) == handle) {
            return Some((handle.to_owned(), true));
        }
        let mut people = mentions.iter().filter_map(|user| model.member(*user));
        let found = people.find(|m| domain::mention_handle(&m.email).as_deref() == Some(handle))?;
        let first = super::conversation::first_name(&found.name).to_owned();
        Some((first, found.user == model.me()))
    };
    text::read(
        raw,
        person,
        |key| task_named(model, key),
        |name| model.emoji_picture(name),
    )
}

/// What tells a whole channel, written after `@`.
pub(in crate::views) const fn shout_name(shout: Shout) -> &'static str {
    match shout {
        Shout::Everyone => "everyone",
        Shout::Here => "here",
    }
}

/// All a message says as text, with its hidden parts and the addresses its words lead to.
pub(super) fn whole_text(model: &client::Model, message: &MessageRow) -> String {
    own_text(model, message).whole()
}

/// What its author wrote in it.
pub(super) fn own_text(model: &client::Model, message: &MessageRow) -> Said {
    rich(model, &message.text, &message.mentions, message.shout)
}

/// The task behind a key like "WEB-102".
pub(super) fn task_named(model: &client::Model, key: &str) -> Option<IssueId> {
    let (project, number) = key.rsplit_once('-')?;
    let number: i64 = number.parse().ok()?;
    let project = model.projects().into_iter().find(|p| p.key == project)?.id;
    let mut issues = model.issues();
    let found = issues.find(|i| i.project == project && i64::from(i.number) == number)?;
    Some(found.id)
}

/// A message in one line, for lists and for screen readers.
pub(in crate::views) fn summary(model: &client::Model, message: &MessageRow) -> String {
    if message.deleted {
        return "This message was deleted".to_owned();
    }
    if message.event == Some(MessageEvent::Pin) {
        return "Pinned a message".to_owned();
    }
    if let Some(call) = call_line(model, message) {
        return call;
    }
    let text = one_line(&rich(
        model,
        &message.text,
        &message.mentions,
        message.shout,
    ));
    if !text.is_empty() {
        return text;
    }
    let shared = message.shared.as_ref();
    let text = shared.map(|shared| one_line(&rich(model, &shared.text, &[], None)));
    if let Some(text) = text.filter(|text| !text.is_empty()) {
        return text;
    }
    let files = shared.map_or(&[][..], |shared| &shared.files);
    if let [file, rest @ ..] = [&message.files, files].concat().as_slice() {
        return match rest.len() {
            0 if file.voice.is_some() => "Voice message".to_owned(),
            0 => file.name.clone(),
            more => format!("{} and {more} more", file.name),
        };
    }
    let card = message.card.and_then(|id| model.issue(id));
    match (card, shared) {
        (Some(issue), _) => issue.title.clone(),
        (None, Some(_)) => "Forwarded a message".to_owned(),
        (None, None) => String::new(),
    }
}

/// `said` in one line, without what its author hid.
fn one_line(said: &Said) -> String {
    let text = said.plain(|_| false);
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// What a reply to message `id` shows of it.
pub(super) fn replied_to(
    model: &client::Model,
    slots: &HashMap<UserId, ui::Face>,
    id: MessageId,
) -> Original {
    match model.message(id) {
        Some(first) if !first.deleted => quoted(model, slots, first),
        None if !model.is_absent(id) => Original::Unknown(id),
        _ => Original::Deleted,
    }
}

/// `first` in a line; without text it is called a photo or a file.
fn quoted(
    model: &client::Model,
    slots: &HashMap<UserId, ui::Face>,
    first: &MessageRow,
) -> Original {
    Original::Here {
        id: first.id,
        who: who(model, slots, first.author),
        text: match first.files.first() {
            Some(file) if first.text.is_empty() && is_picture(file) => "photo".to_owned(),
            Some(file) if file.voice.is_some() => "voice message".to_owned(),
            Some(_) if first.text.is_empty() => "file".to_owned(),
            _ => summary(model, first),
        },
    }
}

/// The message `message` replies to.
fn original(
    model: &client::Model,
    slots: &HashMap<UserId, ui::Face>,
    message: &MessageRow,
) -> Option<Original> {
    Some(match model.replied(message) {
        Replied::None => return None,
        Replied::Deleted => Original::Deleted,
        Replied::Unknown => Original::Unknown(message.reply_to?),
        Replied::Here(first) => quoted(model, slots, first),
    })
}

fn reading(
    model: &client::Model,
    slots: &HashMap<UserId, ui::Face>,
    message: &MessageRow,
) -> Reading {
    let shared = message.shared.as_ref();
    Reading {
        text: rich(model, &message.text, &message.mentions, message.shout),
        shared: shared.map(|shared| rich(model, &shared.text, &[], None)),
        original: original(model, slots, message),
    }
}

impl Chat {
    /// What `message` says, read again only when the model changed.
    fn read_message(
        &mut self,
        model: &client::Model,
        version: u64,
        message: &MessageRow,
    ) -> Rc<Reading> {
        let id = message.id;
        let before = self.readings.get(&id);
        if let Some((at, reading)) = before
            && *at == version
        {
            return Rc::clone(reading);
        }
        let now = Rc::new(reading(model, &self.slots, message));
        // Another text hides other words: they must not show at once.
        if before.is_some_and(|(_, was)| was.text != now.text) {
            self.opened.retain(|(of, ..)| *of != id);
        }
        self.readings.insert(id, (version, Rc::clone(&now)));
        now
    }
}

/// "Asha, Ravi and 3 more".
pub(super) fn names_of(names: Vec<String>) -> String {
    let more = names.len().saturating_sub(NAMES);
    let text = names.into_iter().take(NAMES).collect::<Vec<_>>().join(", ");
    match more {
        0 => text,
        more => format!("{text} and {more} more"),
    }
}

fn card(
    model: &client::Model,
    slots: &HashMap<UserId, ui::Face>,
    issue: &IssueRow,
) -> Option<Card> {
    let state = model.states().find(|state| state.id == issue.state)?;
    let done = matches!(
        state.category,
        StatusCategory::Done | StatusCategory::Canceled
    );
    let now = day_and_minute();
    Some(Card {
        issue: issue.id,
        title: issue.title.clone(),
        key: issue_key(model, issue),
        status: state.name.clone(),
        look: StatusLook::of(state),
        assignee: issue.assignee.map(|user| who(model, slots, user)),
        due: mine::task::due_label((issue.due, issue.due_minute), done, now),
        late: !done && (issue.due).is_some_and(|due| domain::is_late(due, issue.due_minute, now)),
    })
}

/// "9:42 am", or its day for one written earlier than today.
pub(super) fn when(ms: i64) -> String {
    let (day, today) = (day_at(ms), today());
    if day == today {
        clock_at(ms)
    } else {
        date_text(day, today)
    }
}

fn read(this: &mut Workspace, (side, id): Spot, last: bool) -> Option<Shown> {
    let status = *this.engine.watch().borrow();
    let model = this.engine.model();
    let message = model.message(id)?;
    let chat = this.chat.as_mut()?;
    let said = chat.read_message(&model, status.version, message);
    let opened = [false, true].map(|shared| {
        let opened = chat.opened.iter().filter(|o| (o.0, o.1) == (id, shared));
        opened.map(|(.., at)| *at).collect()
    });
    let slots = &chat.slots;
    let me = model.me();
    let room = model.room(message.channel)?;
    let actor = model.actor(None);
    let answer = actor.is_some_and(|actor| domain::can_post(&actor, room));
    let reply = answer && !actor.is_some_and(|actor| joins(&actor, room, side == Side::Thread));
    let mark = actor.is_some_and(|actor| domain::can_mark_message(&actor, room));
    let mine = message.author == me;
    let delivery = model.delivery(message);
    let sending = mine && delivery == Delivery::Sending;
    let offline = status.connection != Connection::Online;
    let newest = mine && last && !message.deleted;
    let status = match delivery {
        _ if sending && offline => Some(WAITS),
        _ if !newest => None,
        _ if sending => Some("Sending"),
        // What was read says nothing about threads.
        Delivery::Seen if message.thread.is_none() => Some("Seen"),
        _ => Some("Sent"),
    };
    let name = |user: &UserId| {
        if *user == me {
            "You".to_owned()
        } else {
            who(&model, slots, *user).name
        }
    };
    let reactions = message.reactions.iter().map(|reaction| Reaction {
        emoji: reaction.emoji.clone(),
        picture: domain::custom_emoji(&reaction.emoji).and_then(|name| model.emoji_picture(name)),
        count: reaction.users.len(),
        mine: reaction.users.contains(&me),
        names: names_of(reaction.users.iter().map(name).collect()),
    });
    let shared = message.shared.as_ref().map(|shared| {
        let author = who(&model, slots, shared.author);
        let known = model.channel(shared.channel).is_some();
        let mut from = if known {
            let place = super::place_name(&model, shared.channel);
            format!("{} {place}", author.first())
        } else {
            author.name
        };
        if let Some(at) = shared.created_ms {
            from.extend([" · ", &when(at)]);
        }
        Shared {
            id: shared.id,
            from,
            known,
            files: items(&shared.files, id, shared.author, shared.created_ms),
        }
    });
    let issue = message.card.and_then(|id| model.issue(id));
    let card = issue.and_then(|issue| card(&model, slots, issue));
    let in_thread = side == Side::Thread;
    Some(Shown {
        id,
        who: who(&model, slots, message.author),
        time: clock_at(message.created_ms),
        deleted: message.deleted,
        marks: Marks {
            edited: message.edited_ms.is_some(),
            pinned: message.pinned.is_some(),
            decided: message.decided.is_some(),
        },
        said,
        opened,
        shared,
        files: items(&message.files, id, message.author, Some(message.created_ms)),
        hidden_card: message.card.is_some() && card.is_none(),
        card,
        poll: poll::read(&model, slots, message),
        reactions: reactions.collect(),
        replies: if in_thread { 0 } else { message.replies },
        repliers: message
            .repliers
            .iter()
            .take(3)
            .map(|user| who(&model, slots, *user))
            .collect(),
        last_reply: message.last_reply_ms.map_or_default(when),
        status,
        sending,
        may: Rights {
            answer,
            reply,
            mark,
        },
    })
}

impl Shown {
    fn label(&self) -> String {
        let mut label = format!("{}, {}", self.who.name, self.time);
        match &self.said.original {
            Some(Original::Here { who, text, .. }) => {
                label.extend([", replying to ", &who.name, ", ", text]);
            }
            Some(Original::Deleted) => label.push_str(", replying to a deleted message"),
            Some(Original::Unknown(_)) => label.push_str(", a reply"),
            None => {}
        }
        if self.marks.edited {
            label.push_str(", edited");
        }
        let text = self.said.text.plain(|at| self.opened[0].contains(&at));
        if self.deleted {
            label.push_str(": this message was deleted");
        } else if !text.is_empty() {
            label.extend([": ", &text]);
        }
        if self.marks.decided {
            label.push_str(". Decision");
        }
        if self.marks.pinned {
            label.push_str(". Pinned");
        }
        if let Some(shared) = &self.shared {
            label.extend([". Forwarded from ", &shared.from]);
            if let Some(said) = &self.said.shared {
                let text = said.plain(|at| self.opened[1].contains(&at));
                label.extend([": ", &text]);
            }
            for file in &shared.files {
                label.extend([". File ", &file.name]);
            }
        }
        for file in &self.files {
            match &file.voice {
                Some(voice) => label.extend([". Voice message, ", &spoken::clock(voice.ms)]),
                None => label.extend([". File ", &file.name]),
            }
        }
        if let Some(card) = &self.card {
            label.extend([". Task ", &card.key, ", ", &card.title, ", ", &card.status]);
        }
        if let Some(poll) = &self.poll {
            label.extend([". ", &poll.label()]);
        }
        for reaction in &self.reactions {
            label.extend([". ", &reaction.emoji, " ", &reaction.names]);
        }
        if self.replies > 0 {
            label.extend([". ", &replies_text(self.replies)]);
        }
        if let Some(status) = self.status {
            label.extend([". ", status]);
        }
        label
    }
}

fn replies_text(count: u32) -> String {
    match count {
        1 => "1 reply".to_owned(),
        count => format!("{count} replies"),
    }
}

/// Line `at` of `side`, for its list.
pub(super) fn line(
    this: &mut Workspace,
    side: Side,
    at: usize,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let p = theme::palette(cx);
    let Some(log) = this.chat.as_ref().map(|chat| chat.log(side)) else {
        return div().into_any_element();
    };
    let Some(line) = log.lines.get(at).copied() else {
        return div().into_any_element();
    };
    let last = log.is_last(at);
    match line {
        Line::Start => div().child(talk::start(this, &p)).into_any_element(),
        Line::Day(day) => {
            let text = day_heading(day, today());
            divider(day, text, &tokens::page(p.mode)).into_any_element()
        }
        Line::New => new_line(&tokens::page(p.mode)).into_any_element(),
        Line::Replies(count) => {
            let text = match count {
                0 => "No replies yet".to_owned(),
                count => replies_text(u32::try_from(count).unwrap_or(u32::MAX)),
            };
            replies_line(text, &tokens::page(p.mode)).into_any_element()
        }
        Line::Message { id, head } => message(this, (side, id), (head, last), &p, window, cx),
        Line::Event(id) => event(this, (side, id), last, &p, window, cx),
    }
}

fn rule(ink: Rgba) -> Div {
    div().flex_1().h(px(1.)).bg(ink)
}

fn divider(day: Day, text: String, page: &PageColors) -> Stateful<Div> {
    div()
        .id(SharedString::from(format!("chat-day-{day}")))
        .w_full()
        .role(Role::Heading)
        .aria_label(text.clone())
        .pt(px(14.))
        .px(px(24.))
        .pb(px(8.))
        .flex()
        .items_center()
        .gap(px(12.))
        .text_size(px(12.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(page.mu)
        .child(rule(page.b1))
        .child(text)
        .child(rule(page.b1))
}

fn new_line(page: &PageColors) -> Stateful<Div> {
    div()
        .id("chat-new-line")
        .w_full()
        .debug_selector(|| "chat-new-line".to_owned())
        .role(Role::Label)
        .aria_label("New messages")
        .pt(px(8.))
        .px(px(24.))
        .flex()
        .items_center()
        .gap(px(10.))
        .text_size(px(11.5))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(page.bad_fg)
        .child(rule(page.bad_fg.opacity(0.4)))
        .child("New")
}

fn replies_line(text: String, page: &PageColors) -> Stateful<Div> {
    div()
        .id("chat-replies-line")
        .w_full()
        .role(Role::Label)
        .aria_label(text.clone())
        .pt(px(12.))
        .px(px(16.))
        .pb(px(4.))
        .flex()
        .items_center()
        .gap(px(10.))
        .text_size(px(12.))
        .text_color(page.mu)
        .child(text)
        .child(rule(page.b1))
}

/// A press on a task, a link, another message or a hidden part of a text; `of` says whose text it
/// is, and whether that message only passes it on.
fn opener(of: (MessageId, bool), cx: &mut Context<Workspace>) -> text::Open {
    let this = cx.weak_entity();
    Rc::new(move |mark, window, cx| {
        let mark = mark.clone();
        // The window may be on its way out; a press then does nothing.
        let _ = this.update(cx, |this, cx| {
            if let text::Mark::Hidden(at) = mark {
                this.open_hidden([(of.0, of.1, at)], cx);
            } else {
                this.follow_mark(mark, window, cx);
            }
        });
    })
}

/// The line over a reply: who wrote the message it answers, and what. Its height stays the same
/// while that message is on its way.
fn reply_line(
    original: &Original,
    (side, id): Spot,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Div {
    let page = tokens::page(p.mode);
    let face = side.face();
    let curve = div().w(px(face)).h_full().flex_none().relative().child(
        div()
            .absolute()
            .left(px(face / 2. - 1.))
            .right(px(-8.))
            .top(px(9.))
            .bottom(px(-1.))
            .border_l_2()
            .border_t_2()
            .border_color(page.b4)
            .rounded_tl(px(7.)),
    );
    let line = div()
        .h(px(20.))
        .mb(px(1.))
        .flex()
        .items_center()
        .gap(px(12.))
        .child(curve);
    let (first, who, text) = match original {
        Original::Unknown(_) => {
            return line.child(
                div()
                    .debug_selector(|| "chat-reply-waits".to_owned())
                    .w(px(190.))
                    .h(px(9.))
                    .rounded_full()
                    .bg(page.hov),
            );
        }
        Original::Deleted => {
            return line.child(
                div()
                    .text_size(px(12.5))
                    .italic()
                    .text_color(page.mu)
                    .child("This message was deleted"),
            );
        }
        Original::Here { id, who, text } => (*id, who, text),
    };
    let (hov, ink) = (page.hov, page.tx);
    line.child(
        div()
            .id(SharedString::from(format!(
                "chat-reply-to-{}-{id}",
                side.name()
            )))
            .debug_selector(|| "chat-reply-line".to_owned())
            .role(Role::Button)
            .aria_label(format!("Reply to {}: {text}. Go to it", who.name))
            .tab_index(0)
            .min_w_0()
            .h(px(20.))
            .pl(px(3.))
            .pr(px(6.))
            .rounded(px(6.))
            .border_1()
            .border_color(transparent_black())
            .flex()
            .items_center()
            .gap(px(6.))
            .text_size(px(12.5))
            .text_color(page.mu)
            .clickable()
            .hover(move |line| line.bg(hov).text_color(ink))
            .focus_visible(|line| line.border_color(tokens::FOCUS_RING))
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                this.jump_from((side, id), first, window, cx);
            }))
            .child(who.face(16., p))
            .child(
                div()
                    .flex_none()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(page.tx2)
                    .child(who.first().to_owned()),
            )
            .child(div().min_w_0().truncate().child(text.clone())),
    )
}

/// "24 minutes", for as long as a call was.
fn lasted(ms: i64) -> String {
    let minutes = ms.max(0) / 60_000;
    match (minutes / 60, minutes % 60) {
        (0, 0) => "less than a minute".to_owned(),
        (0, 1) => "1 minute".to_owned(),
        (0, minutes) => format!("{minutes} minutes"),
        (hours, 0) => format!("{hours} h"),
        (hours, minutes) => format!("{hours} h {minutes} min"),
    }
}

/// How it is, or was, with the call that `message` is the line of.
fn call_line(model: &client::Model, message: &MessageRow) -> Option<String> {
    let call = message.call.as_ref()?;
    let mine = message.author == model.me();
    let name = |user: UserId| {
        let member = model.member(user);
        member.map_or("Former member", |m| conversation::first_name(&m.name))
    };
    Some(match call.state {
        CallState::Runs => {
            let by = if mine { "You" } else { name(message.author) };
            match model.in_voice(message.channel).len() {
                0 | 1 => format!("{by} started a call"),
                count => format!("{by} started a call \u{b7} {count} people"),
            }
        }
        CallState::Over => {
            let from = call.met_ms.unwrap_or(call.began_ms);
            let long = lasted(call.ended_ms.unwrap_or(from) - from);
            let names: Vec<&str> = call.people.iter().take(3).map(|user| name(*user)).collect();
            let names = names.join(", ");
            match call.people.len().saturating_sub(3) {
                0 => format!("Call \u{b7} {long} \u{b7} {names}"),
                more => format!("Call \u{b7} {long} \u{b7} {names} and {more} more"),
            }
        }
        CallState::Missed if mine => "Nobody answered your call".to_owned(),
        CallState::Missed => format!("Missed call from {}", name(message.author)),
        CallState::Unknown => "Call".to_owned(),
    })
}

/// Something done in the channel.
struct Deed {
    done: String,
    time: String,
    /// The message it was done with.
    about: Option<MessageId>,
    /// What can be done about a call: its button, and whom to call; nobody for the call itself.
    call: Option<(&'static str, Option<UserId>)>,
    icon: Icon,
    /// A call that `me` did not take.
    missed: bool,
}

fn read_event(this: &Workspace, id: MessageId) -> Option<Deed> {
    let model = this.engine.model();
    let message = model.message(id)?;
    let by = if message.author == model.me() {
        "You".to_owned()
    } else {
        who(&model, &this.chat.as_ref()?.slots, message.author).name
    };
    let state = message.call.as_ref().map(|call| call.state);
    let done = match (message.event, call_line(&model, message)) {
        (Some(MessageEvent::Pin), _) => format!("{by} pinned a message"),
        (_, Some(line)) => line,
        _ => format!("{by}: {}", summary(&model, message)),
    };
    let time = clock_at(message.created_ms);
    let (channel, author) = (message.channel, message.author);
    let (about, mine) = (message.reply_to, author == model.me());
    let offered = model.voice_offered();
    drop(model);
    let call = match state {
        Some(CallState::Runs) if offered && !this.is_calling(channel) => Some(("Join", None)),
        Some(CallState::Missed) if !mine && this.may_call(author) => {
            Some(("Call back", Some(author)))
        }
        _ => None,
    };
    let icon = match state {
        Some(CallState::Missed) => Icon::HangUp,
        Some(_) => Icon::Phone,
        None => Icon::Pin,
    };
    let missed = state == Some(CallState::Missed) && !mine;
    Some(Deed {
        done,
        time,
        about,
        call,
        icon,
        missed,
    })
}

/// The button at the line of a call.
fn call_button(
    spot: Spot,
    (name, user): (&'static str, Option<UserId>),
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let (_, id) = spot;
    let press = move |this: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>| {
        if let Some(user) = user {
            return this.call_person(user, window, cx);
        }
        let channel = this.engine.model().message(id).map(|row| row.channel);
        if let Some(channel) = channel {
            this.go_in(channel, cx);
        }
    };
    let id = format!("chat-event-call-{}-{id}", spot.0.name());
    kit::button(id, name, page, press, cx)
        .flex_none()
        .h(px(26.))
        .px(px(9.))
        .rounded(px(8.))
        .text_size(px(12.5))
        .child(name)
}

/// "Ravi pinned a message": something done in the channel. Pressing it goes to that message.
fn event(
    this: &mut Workspace,
    spot: Spot,
    last: bool,
    p: &Palette,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let (side, id) = spot;
    let read = read_event(this, id);
    let (Some(deed), Some(chat)) = (read, &mut this.chat) else {
        return div().into_any_element();
    };
    let Deed {
        done,
        time,
        about,
        call,
        icon,
        missed,
    } = deed;
    let focus = chat.row(spot, cx).tab_stop(last);
    let menu = chat.menu_on() == Some(spot);
    let active = chat.hovered == Some(spot) || menu || focus.contains_focused(window, cx);
    let page = tokens::page(p.mode);
    let (hov, ink) = (page.hov, page.tx);
    let own = if missed { page.bad } else { page.mu };
    let text = div()
        .id(SharedString::from(format!(
            "chat-event-{}-{id}",
            side.name()
        )))
        .debug_selector(|| "chat-event".to_owned())
        .min_w_0()
        .h(px(24.))
        .px(px(6.))
        .rounded(px(6.))
        .border_1()
        .border_color(transparent_black())
        .flex()
        .items_center()
        .child(div().min_w_0().truncate().child(done.clone()))
        .when_some(about, |text, about| {
            text.role(Role::Button)
                .aria_label(format!("{done}. Go to it"))
                .tab_index(0)
                .clickable()
                .hover(move |text| text.bg(hov).text_color(ink))
                .focus_visible(|text| text.border_color(tokens::FOCUS_RING))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.jump_from(spot, about, window, cx);
                }))
        });
    div()
        .id(SharedString::from(format!("chat-{}-{id}", side.name())))
        .debug_selector(move || format!("message-{}-{id}", side.name()))
        .key_context("Comment Message")
        .role(Role::Article)
        .aria_label(format!("{done}, {time}"))
        .track_focus(&focus)
        .relative()
        .mt(px(6.))
        .py(px(1.))
        .px(px(side.pad() - 1.))
        .border_1()
        .border_color(transparent_black())
        .flex()
        .items_center()
        .gap(px(6.))
        .text_size(px(12.5))
        .text_color(page.mu)
        .when(active, |row| row.bg(page.row_hov))
        .focus_visible(|row| row.rounded(px(8.)).border_color(tokens::FOCUS_RING))
        .child(spots::spot(Some(&focus)))
        .on_hover(hovers(spot, cx))
        .on_mouse_down(MouseButton::Right, menu_on_right(spot, cx))
        .child(
            div()
                .w(px(side.face()))
                .flex_none()
                .flex()
                .justify_center()
                .child(ui::icon(icon, 13., own)),
        )
        .child(text.when(missed, |text| text.text_color(own)))
        .child(div().flex_none().text_size(px(11.5)).child(time))
        .children(call.map(|call| call_button(spot, call, &page, cx)))
        .into_any_element()
}

/// The pointer is on the message at `spot`.
fn hovers(spot: Spot, cx: &Context<Workspace>) -> impl Fn(&bool, &mut Window, &mut App) + use<> {
    let this = cx.weak_entity();
    move |over, _, cx| {
        let over = *over;
        // The window may be on its way out; nothing shows a hover then.
        let _ = this.update(cx, |this, cx| {
            if let Some(chat) = &mut this.chat
                && over
                && chat.hovered != Some(spot)
            {
                chat.hovered = Some(spot);
                cx.notify();
            }
        });
    }
}

fn menu_on_right(
    spot: Spot,
    cx: &Context<Workspace>,
) -> impl Fn(&MouseDownEvent, &mut Window, &mut App) + use<> {
    let this = cx.weak_entity();
    move |event, window, cx| {
        let at = event.position;
        // The window may be on its way out; no menu opens then.
        let _ = this.update(cx, |this, cx| {
            this.open_chat_menu(Kind::Message, Some(spot), window, cx);
            this.chat_menu_at(at);
        });
    }
}

fn message(
    this: &mut Workspace,
    spot: Spot,
    (head, last): (bool, bool),
    p: &Palette,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let (side, id) = spot;
    let Some(shown) = read(this, spot, last) else {
        return div().into_any_element();
    };
    if let Some(Original::Unknown(first)) = shown.said.original {
        this.ask_original(first, cx);
    }
    let Some(chat) = &mut this.chat else {
        return div().into_any_element();
    };
    let focus = chat.row(spot, cx).tab_stop(last);
    let menu = chat.menu_on() == Some(spot);
    let active = chat.hovered == Some(spot) || menu || focus.contains_focused(window, cx);
    let flashing = chat.flash.as_ref().is_some_and(|(lit, _)| *lit == id);
    let still = cx.reduce_motion();
    let rises = chat.log(side).rises(id, cx.background_executor().now());
    let editor = chat.editing.get(&spot).map(|edit| edit.input.clone());
    let forwarded = shown.shared.iter().flat_map(|shared| &shared.files);
    let mut media = Media::default();
    for file in shown.files.iter().chain(forwarded) {
        let here = this.message_art(file, cx);
        if !here.is_empty() {
            media.pictures.insert(file.id, here);
        }
        if let (Some(note), Some(chat)) = (&file.voice, &this.chat) {
            media
                .spoken
                .insert(file.id, chat.voice.shown(file.id, note));
        }
    }
    let key = SharedString::from(format!("chat-{}-{id}", side.name()));
    let answers = shown.may.reply && !shown.deleted && !shown.sending && editor.is_none();
    let row = {
        let page = tokens::page(p.mode);
        let above = shown.said.original.as_ref().filter(|_| !shown.deleted);
        let above = above.map(|first| reply_line(first, spot, p, cx));
        let body = body(&shown, spot, (head, active), editor, &media, p, window, cx);
        let row = div()
            .id(key.clone())
            .debug_selector(|| format!("message-{}-{id}", side.name()))
            .key_context("Comment Message")
            .role(Role::Article)
            .aria_label(shown.label())
            .track_focus(&focus)
            .relative()
            .pt(px(if head { 11. } else { 1. }))
            .pb(px(3.))
            // The frame that turns into the ring takes 1 px of the room at each side.
            .px(px(side.pad() - 1.))
            .border_1()
            .border_color(transparent_black())
            .when(active, |row| row.bg(page.row_hov))
            .when(flashing, |row| row.child(flash(&key, page.info_bg, still)))
            .child(spots::spot(Some(&focus)))
            .on_hover(hovers(spot, cx))
            .on_mouse_down(MouseButton::Right, menu_on_right(spot, cx))
            // What can be pressed in it keeps its own clicks.
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseUpEvent, window, cx| {
                    if event.click_count == 2 && answers {
                        this.act(spot, Act::Reply, window, cx);
                    }
                }),
            )
            .focus_visible(|row| row.rounded(px(8.)).border_color(tokens::FOCUS_RING))
            .children(above)
            .child(div().flex().gap(px(12.)).child(body.0).child(body.1));
        let tools = active && !shown.deleted && !shown.sending;
        let tools = tools.then(|| toolbar(&shown, this.engine.often_used(), spot, p, cx));
        div().child(row.children(tools))
    };
    if rises {
        motion::rise_over(SharedString::from(format!("{key}-in")), row, 0, 220).into_any_element()
    } else {
        row.into_any_element()
    }
}

/// The message's fill fading out after someone was sent to it; with Reduce motion it stays as it
/// is until it goes.
fn flash(key: &SharedString, fill: Rgba, still: bool) -> impl IntoElement + use<> {
    div().absolute().inset_0().bg(fill).with_animation(
        SharedString::from(format!("{key}-flash")),
        Animation::new(FLASH),
        move |fill, t| fill.opacity(if still { 1. } else { 1. - t }),
    )
}

/// The face or the time at the left, and everything said at its right.
#[expect(
    clippy::too_many_arguments,
    reason = "one row's parts, used in one place"
)]
fn body(
    shown: &Shown,
    spot: Spot,
    (head, active): (bool, bool),
    editor: Option<Entity<TextareaState>>,
    media: &Media,
    p: &Palette,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> (AnyElement, Div) {
    let page = tokens::page(p.mode);
    let face = spot.0.face();
    let left = if head {
        shown.who.face(face, p).into_any_element()
    } else {
        div()
            .w(px(face))
            .flex_none()
            .pt(px(4.))
            .text_size(px(10.5))
            .text_center()
            .whitespace_nowrap()
            .text_color(page.mu)
            .when(active, |time| {
                // "9:42", as there is no room for more.
                let clock = shown.time.split(' ').next().unwrap_or_default();
                time.child(clock.to_owned())
            })
            .into_any_element()
    };
    let column = div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(4.))
        .when(head, |column| column.child(heading(shown, &page)))
        .children(tag(shown, &page));
    if shown.deleted {
        let gone = div()
            .text_size(px(14.))
            .line_height(relative(1.55))
            .text_color(page.mu)
            .child("This message was deleted.");
        return (left, column.child(gone).children(answers(shown, p, cx)));
    }
    let text = match editor {
        Some(input) => Some(super::compose::editor(spot, &input, p, window, cx).into_any_element()),
        None => (!shown.said.text.is_empty()).then(|| {
            let ink = if shown.sending { page.mu } else { page.tx };
            let id = SharedString::from(format!("chat-text-{}-{}", spot.0.name(), shown.id));
            let drawn = Drawn {
                page: &page,
                shown: &|at| shown.opened[0].contains(&at),
                open: opener((shown.id, false), cx),
            };
            text::draw(&id, &shown.said.text, &drawn, p, cx)
                .text_size(px(14.))
                .line_height(relative(1.55))
                .text_color(ink)
                .into_any_element()
        }),
    };
    let (images, files) = attached(&shown.files, media, spot.0, p, cx);
    let column = column
        .children(text)
        .when(shown.marks.edited && !head, |column| {
            column.child(small("edited", &page))
        })
        .children(
            shown
                .shared
                .as_ref()
                .map(|shared| passed_on(shown, shared, spot, media, p, cx)),
        )
        .children(images)
        .children(files)
        .children(
            shown
                .poll
                .as_ref()
                .map(|poll| poll::card(poll, spot, p, cx)),
        )
        .children(shown.card.as_ref().map(|card| task_card(card, spot, p, cx)))
        .when(shown.hidden_card, |column| {
            column.child(small("It links a task you cannot see.", &page))
        })
        .children(reactions(shown, spot, active, p, cx))
        .children(answers(shown, p, cx))
        .children(shown.status.map(|status| {
            small(status, &page)
                .flex()
                .items_center()
                .gap(px(5.))
                .when(shown.status == Some(WAITS), |line| {
                    line.child(ui::icon(Icon::Clock, 11., page.mu))
                })
        }));
    (left, column)
}

/// Pictures under each other, then the other files side by side.
/// What of a message's files is ready to be drawn.
#[derive(Default)]
struct Media {
    pictures: HashMap<AttachmentId, Vec<Arc<Image>>>,
    spoken: HashMap<AttachmentId, spoken::Shown>,
}

fn attached(
    files: &[Item],
    media: &Media,
    side: Side,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> (Vec<Stateful<Div>>, Option<Div>) {
    let seen = |file: &&Item| file.kind == FileKind::Picture && file.has_art();
    let images = files.iter().filter(seen);
    let images =
        images.map(|file| picture((file, files), media.pictures.get(&file.id), side, p, cx));
    let images = images.collect();
    let others: Vec<_> = (files.iter())
        .filter(|file| !seen(file))
        .map(|file| match media.spoken.get(&file.id) {
            Some(shown) => spoken::card(shown, side, p, cx),
            None => file_button((file, files), media.pictures.get(&file.id), side, p, cx),
        })
        .collect();
    let others =
        (!others.is_empty()).then(|| div().flex().flex_wrap().gap(px(8.)).children(others));
    (images, others)
}

fn small(text: &'static str, page: &PageColors) -> Div {
    div().text_size(px(11.5)).text_color(page.mu).child(text)
}

fn heading(shown: &Shown, page: &PageColors) -> Div {
    let meta = if shown.marks.edited {
        format!("{} · edited", shown.time)
    } else {
        shown.time.clone()
    };
    div()
        .flex()
        .flex_wrap()
        .items_baseline()
        .gap_x(px(8.))
        .text_size(px(14.))
        .child(
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(page.tx)
                .child(shown.who.name.clone()),
        )
        .child(div().text_size(px(12.)).text_color(page.mu).child(meta))
}

/// "Decision" or "Pinned" over the text.
fn tag(shown: &Shown, page: &PageColors) -> Option<Div> {
    let (icon, text, ink) = if shown.marks.decided {
        (Icon::Check, "Decision", page.ok_fg)
    } else if shown.marks.pinned {
        (Icon::Pin, "Pinned", page.mu)
    } else {
        return None;
    };
    Some(
        div()
            .flex()
            .items_center()
            .gap(px(5.))
            .text_size(px(12.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(ink)
            .child(ui::icon(icon, 13., ink))
            .child(text),
    )
}

/// What another message said, passed on here with its files; pressing it goes to that message, for
/// someone who may read it there.
fn passed_on(
    shown: &Shown,
    shared: &Shared,
    (side, within): Spot,
    media: &Media,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Div {
    let page = tokens::page(p.mode);
    let id = shared.id;
    let hov = page.hov;
    let name = |part: &str| SharedString::from(format!("chat-{part}-{}-{within}", side.name()));
    let from = div()
        .text_size(px(12.))
        .text_color(page.mu)
        .child(shared.from.clone());
    let text = shown.said.shared.as_ref().filter(|said| !said.is_empty());
    let text = text.map(|said| {
        let drawn = Drawn {
            page: &page,
            shown: &|at| shown.opened[1].contains(&at),
            open: opener((within, true), cx),
        };
        text::draw(&name("shared-text"), said, &drawn, p, cx)
            .text_size(px(13.))
            .line_height(relative(1.5))
            .text_color(page.tx2)
    });
    let (images, files) = attached(&shared.files, media, side, p, cx);
    let block = div()
        .id(name("shared"))
        .debug_selector(|| "chat-forwarded".to_owned())
        .px(px(12.))
        .py(px(8.))
        .border_1()
        .border_color(transparent_black())
        .rounded_r(px(8.))
        .flex()
        .flex_col()
        .gap(px(4.))
        .child(from)
        .children(text)
        .children(images)
        .children(files);
    let block = if shared.known {
        block
            .role(Role::Button)
            .aria_label(format!("{}. Go to the message", shared.from))
            .tab_index(0)
            .clickable()
            .hover(move |block| block.bg(hov))
            .focus_visible(|block| block.border_color(tokens::FOCUS_RING))
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                this.go_to_message(id, window, cx);
            }))
    } else {
        block
            .role(Role::Group)
            .aria_label(format!("Forwarded from {}", shared.from))
    };
    div()
        .max_w(px(520.))
        .flex()
        .flex_col()
        .gap(px(3.))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(5.))
                .text_size(px(12.))
                .text_color(page.mu)
                .child(ui::icon(Icon::Share, 12., page.mu))
                .child("Forwarded"),
        )
        .child(div().border_l_3().border_color(page.b4).child(block))
}

fn is_picture(file: &MessageFile) -> bool {
    FileKind::of_type(&file.mime) == FileKind::Picture
}

fn items(files: &[MessageFile], on: MessageId, by: UserId, at_ms: Option<i64>) -> Vec<Item> {
    let files = files.iter();
    files.map(|file| Item::said(file, on, by, at_ms)).collect()
}

/// Opens `file` in the preview, with the others of its message beside it.
fn opens(
    file: &Item,
    all: &[Item],
) -> impl Fn(&mut Workspace, &mut Window, &mut Context<Workspace>) + Clone + use<> {
    let (file, all) = (file.clone(), all.to_vec());
    move |this, window, cx| this.preview_among(&file, From::Chat(all.clone()), window, cx)
}

/// Up to four letters of a file's ending: "PDF".
pub(super) fn ending(name: &str) -> String {
    let ending = name.rsplit_once('.').map_or("", |(_, ending)| ending);
    let ending: String = ending.chars().take(4).collect();
    if ending.is_empty() {
        "FILE".to_owned()
    } else {
        ending.to_uppercase()
    }
}

/// A file's coloured tile with its ending on it.
pub(in crate::views) fn file_tile(name: &str, side: f32, radius: f32, page: &PageColors) -> Div {
    let ending = ending(name);
    let (fill, ink) = tokens::file_tile(&ending).unwrap_or((page.hov, page.tx2));
    let most: f32 = if side > 32. { 10. } else { 9.5 };
    // A capital is some two thirds as wide as the text is high: "DOCX" stays inside a small tile.
    let letters = u8::try_from(ending.chars().count()).map_or(4., f32::from);
    let fits = (side - 3.) / (0.66 * letters.max(1.));
    div()
        .size(px(side))
        .flex_none()
        .rounded(px(radius))
        .bg(fill)
        .text_color(ink)
        .text_size(px(most.min(fits)))
        .font_weight(FontWeight::BOLD)
        .flex()
        .items_center()
        .justify_center()
        .child(ending)
}

fn file_button(
    (file, all): (&Item, &[Item]),
    images: Option<&Vec<Arc<Image>>>,
    side: Side,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let (id, name) = (file.id, file.name.clone());
    let weight = size_text(file.size);
    let shadow = ui::hovered(p);
    let open = opens(file, all);
    let tile = match images {
        Some(images) => {
            let picture = files::cover(images.clone(), Corners::all(px(9.)), file);
            div().size(px(34.)).flex_none().child(picture)
        }
        None => file_tile(&name, 34., 9., &page),
    };
    let button = div()
        .id(SharedString::from(format!(
            "chat-file-{}-{id}",
            side.name()
        )))
        .debug_selector(|| "chat-file".to_owned())
        .role(Role::Button)
        .aria_label(format!("Open {name}, {weight}"))
        .tab_index(0)
        .max_w(px(280.))
        .h(px(52.))
        .pl(px(9.))
        .pr(px(14.))
        .rounded(px(12.))
        .border_1()
        .border_color(page.b1)
        .bg(page.card)
        .flex()
        .items_center()
        .gap(px(10.))
        .clickable()
        .hover(move |button| button.border_color(page.b4).shadow(shadow))
        .focus_visible(|button| button.border_color(tokens::FOCUS_RING))
        .on_click(cx.listener(move |this, _, window, cx| {
            cx.stop_propagation();
            open(this, window, cx);
        }))
        .child(spots::spot(None))
        .child(tile)
        .child(
            div()
                .min_w_0()
                .flex()
                .flex_col()
                .line_height(relative(1.4))
                .child(
                    div()
                        .truncate()
                        .text_size(px(13.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(page.tx)
                        .child(name.clone()),
                )
                .child(div().text_size(px(12.)).text_color(page.mu).child(weight)),
        );
    file_keys(button, file, cx)
}

/// A picture, or a quiet stand-in until it is here; pressing it opens it.
fn picture(
    (file, all): (&Item, &[Item]),
    images: Option<&Vec<Arc<Image>>>,
    side: Side,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let (id, name) = (file.id, file.name.clone());
    let weight = size_text(file.size);
    let shadow = ui::hovered(p);
    let art = div()
        .rounded_t(px(11.))
        .overflow_hidden()
        .bg(page.info_bg)
        .flex()
        .justify_center();
    let top = Corners {
        top_left: px(11.),
        top_right: px(11.),
        ..Corners::default()
    };
    let art = match images {
        Some(images) => art
            .h(px(176.))
            .child(files::cover(images.clone(), top, file)),
        None => art
            .h(px(96.))
            .items_center()
            .child(ui::icon(Icon::Doc, 26., page.info_fg)),
    };
    let press = opens(file, all);
    let card = div()
        .id(SharedString::from(format!(
            "chat-picture-{}-{id}",
            side.name()
        )))
        .debug_selector(|| "chat-picture".to_owned())
        .role(Role::Button)
        .aria_label(format!("Open the picture {name}, {weight}"))
        .tab_index(0)
        .w_full()
        .max_w(px(420.))
        .rounded(px(12.))
        .border_1()
        .border_color(page.b1)
        .bg(page.card)
        .clickable()
        .hover(move |card| card.border_color(page.b4).shadow(shadow))
        .focus_visible(|card| card.border_color(tokens::FOCUS_RING))
        .on_click(cx.listener(move |this, _, window, cx| {
            cx.stop_propagation();
            press(this, window, cx);
        }))
        .child(spots::spot(None))
        .child(art)
        .child(
            div()
                .border_t_1()
                .border_color(page.b1)
                .pl(px(12.))
                .pr(px(6.))
                .py(px(8.))
                .flex()
                .items_center()
                .gap(px(8.))
                .text_size(px(12.5))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .gap(px(4.))
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_color(page.tx)
                                .child(name.clone()),
                        )
                        .child(
                            div()
                                .flex_none()
                                .text_color(page.mu)
                                .child(format!("· {weight}")),
                        ),
                )
                .child(more(file, &page, cx)),
        );
    file_keys(card, file, cx)
}

/// The status on a task's card, which opens the list to change it.
fn card_status(
    card: &Card,
    (side, message): Spot,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let issue = card.issue;
    let (fill, ink) = page.status_pills[card.look.slot()];
    div()
        .id(SharedString::from(format!(
            "chat-status-{}-{message}",
            side.name()
        )))
        .debug_selector(|| "chat-card-status".to_owned())
        .role(Role::Button)
        .aria_label(format!("Status, {}. Change", card.status))
        .tab_index(0)
        .relative()
        .h(px(24.))
        .px(px(8.))
        .rounded_full()
        .border_1()
        .border_color(transparent_black())
        .bg(fill)
        .text_color(ink)
        .text_size(px(12.))
        .font_weight(FontWeight::MEDIUM)
        .whitespace_nowrap()
        .flex()
        .items_center()
        .gap(px(6.))
        .clickable()
        .hover(|pill| pill.opacity(0.85))
        .focus_visible(|pill| pill.border_color(tokens::FOCUS_RING))
        .on_click(cx.listener(move |this, event, window, cx| {
            cx.stop_propagation();
            spots::click(event);
            this.open_picker_on(vec![issue], Property::Status, window, cx);
        }))
        .child(spots::spot(None))
        .child(div().size(px(6.)).rounded_full().bg(ink))
        .child(card.status.clone())
}

/// The task on a message; its status changes from here.
fn task_card(
    card: &Card,
    (side, message): Spot,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let issue = card.issue;
    let shadow = ui::hovered(p);
    let id = |part: &str| SharedString::from(format!("chat-{part}-{}-{message}", side.name()));
    let due = if card.late { page.late } else { page.mu };
    div()
        .id(id("card"))
        .debug_selector(|| "chat-card".to_owned())
        .role(Role::Button)
        .aria_label(format!("Open {}, {}", card.key, card.title))
        .tab_index(0)
        .w_full()
        .max_w(px(480.))
        .px(px(14.))
        .py(px(12.))
        .rounded(px(12.))
        .border_1()
        .border_color(page.b1)
        .bg(page.card)
        .flex()
        .flex_col()
        .gap(px(9.))
        .clickable()
        .hover(move |card| card.border_color(page.b4).shadow(shadow))
        .focus_visible(|card| card.border_color(tokens::FOCUS_RING))
        .on_click(cx.listener(move |this, _, window, cx| {
            cx.stop_propagation();
            this.open_task(issue, window, cx);
        }))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(theme::status_icon_sized(id("look"), card.look, 16., cx))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(13.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(page.tx)
                        .child(card.title.clone()),
                )
                .child(
                    div()
                        .flex_none()
                        .font_family(theme::MONO)
                        .text_size(px(12.))
                        .text_color(page.mu)
                        .child(card.key.clone()),
                ),
        )
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(8.))
                .text_size(px(12.5))
                .text_color(page.mu)
                .child(card_status(card, (side, message), &page, cx))
                .children(card.assignee.as_ref().map(|who| {
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .child(who.face(20., p))
                        .child(who.name.clone())
                }))
                .child(div().text_color(due).child(card.due.clone())),
        )
}

fn reactions(
    shown: &Shown,
    spot: Spot,
    active: bool,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Option<Div> {
    if shown.reactions.is_empty() {
        return None;
    }
    let page = tokens::page(p.mode);
    let (side, id) = spot;
    let pills = shown.reactions.iter().enumerate().map(|(at, reaction)| {
        let (edge, fill, ink) = if reaction.mine {
            (page.acc, page.info_bg, page.info_fg)
        } else {
            (page.b1, page.soft, page.tx2)
        };
        let emoji = reaction.emoji.clone();
        let label = format!("{} {}, {}", reaction.emoji, reaction.count, reaction.names);
        let names = SharedString::from(reaction.names.clone());
        div()
            .id(SharedString::from(format!(
                "chat-react-{}-{id}-{at}",
                side.name()
            )))
            .debug_selector(|| "chat-reaction".to_owned())
            .role(Role::Button)
            .aria_label(label)
            .aria_toggled(Toggled::from(reaction.mine))
            .tooltip(move |window, cx| {
                gpui_kit::component::tooltip::Tooltip::new(names.clone()).build(window, cx)
            })
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    this.open_chat_menu(Kind::Reacted, Some(spot), window, cx);
                    this.chat_menu_at(event.position);
                }),
            )
            .h(px(26.))
            .px(px(8.))
            .rounded_full()
            .border_1()
            .border_color(edge)
            .bg(fill)
            .text_color(ink)
            .text_size(px(12.))
            .font_weight(FontWeight::MEDIUM)
            .font_features(theme::tabular())
            .flex()
            .items_center()
            .gap(px(6.))
            .when(shown.may.answer, |pill| {
                pill.tab_index(0)
                    .clickable()
                    .hover(move |pill| pill.border_color(page.b4))
                    .focus_visible(|pill| pill.border_color(tokens::FOCUS_RING))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.toggle_emoji(id, emoji.clone(), cx);
                    }))
            })
            .child(crate::views::emoji::face(
                reaction.emoji.clone().into(),
                reaction.picture,
                13.,
            ))
            .child(reaction.count.to_string())
    });
    let pills: Vec<_> = pills.collect();
    Some(
        div()
            .pt(px(2.))
            .flex()
            .flex_wrap()
            .gap(px(5.))
            .children(pills)
            .when(shown.may.answer, |row| {
                // It keeps its place, so nothing moves as the pointer comes.
                row.child(
                    div().when(!active, |more| more.opacity(0.)).child(
                        tool(
                            SharedString::from(format!("chat-more-emoji-{}-{id}", side.name())),
                            "Add reaction",
                            (Icon::Emoji, 14.),
                            p,
                            move |this, window, cx| {
                                this.open_chat_menu(Kind::Emoji, Some(spot), window, cx);
                            },
                            cx,
                        )
                        .tab_stop(active)
                        .w(px(28.))
                        .h(px(26.))
                        .rounded_full()
                        .border_1()
                        .border_color(page.b1),
                    ),
                )
            }),
    )
}

/// "3 replies", which opens the thread.
fn answers(shown: &Shown, p: &Palette, cx: &mut Context<Workspace>) -> Option<Div> {
    if shown.replies == 0 {
        return None;
    }
    let page = tokens::page(p.mode);
    let id = shown.id;
    let text = replies_text(shown.replies);
    let faces = shown.repliers.iter().enumerate().map(|(at, person)| {
        div()
            .rounded_full()
            .border_2()
            .border_color(page.bg)
            .when(at > 0, |face| face.ml(px(-6.)))
            .child(person.face(20., p))
    });
    let button = div()
        .id(SharedString::from(format!("chat-replies-{id}")))
        .debug_selector(|| "chat-replies".to_owned())
        .role(Role::Button)
        .aria_label(format!(
            "{text}, last {}. Open the thread",
            shown.last_reply
        ))
        .tab_index(0)
        .h(px(30.))
        .ml(px(-8.))
        .pl(px(5.))
        .pr(px(7.))
        .rounded(px(8.))
        .border_1()
        .border_color(transparent_black())
        .flex()
        .items_center()
        .gap(px(8.))
        .text_size(px(12.5))
        .clickable()
        .hover(move |button| button.bg(page.hov))
        .focus_visible(|button| button.border_color(tokens::FOCUS_RING))
        .on_click(cx.listener(move |this, _, window, cx| {
            cx.stop_propagation();
            this.open_answers(id, window, cx);
        }))
        .child(div().flex().children(faces))
        .child(
            div()
                .font_weight(FontWeight::MEDIUM)
                .text_color(page.info_fg)
                .child(text),
        )
        .child(
            div()
                .text_color(page.mu)
                .child(format!("Last {}", shown.last_reply)),
        );
    Some(div().flex().child(button))
}

/// One of the reactions a click gives at once.
fn quick_emoji(
    (at, emoji): (usize, String),
    (side, id): Spot,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let hov = page.hov;
    div()
        .id(SharedString::from(format!(
            "chat-quick-{at}-{}-{id}",
            side.name()
        )))
        .debug_selector(move || format!("chat-quick-{at}"))
        .role(Role::Button)
        .aria_label(format!("React with {emoji}"))
        .size(px(28.))
        .rounded(px(7.))
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(14.))
        .clickable()
        .hover(move |button| button.bg(hov))
        .child(emoji.clone())
        .on_click(cx.listener(move |this, _, _, cx| {
            cx.stop_propagation();
            this.toggle_emoji(id, emoji.clone(), cx);
        }))
        .into_any_element()
}

/// What the pointer finds over a message: quick reactions, then the rest of what can be done.
fn toolbar(
    shown: &Shown,
    quick: Vec<String>,
    spot: Spot,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let (side, id) = spot;
    let name = |part: &str| SharedString::from(format!("chat-{part}-{}-{id}", side.name()));
    let mut parts: Vec<AnyElement> = Vec::new();
    if shown.may.answer {
        let quick = quick.into_iter().take(3).enumerate();
        parts.extend(quick.map(|quick| quick_emoji(quick, spot, &page, cx)));
        parts.push(
            tool(
                name("emoji"),
                hint("More reactions, Shift+R"),
                (Icon::Emoji, 15.),
                p,
                move |this, window, cx| {
                    this.open_chat_menu(Kind::Emoji, Some(spot), window, cx);
                },
                cx,
            )
            .size(px(28.))
            .into_any_element(),
        );
        let line = div().w(px(1.)).h(px(18.)).mx(px(3.)).my(px(5.));
        parts.push(line.bg(page.b1).into_any_element());
    }
    let mut act = |part: &str, label: &'static str, icon: Icon, act: Act| {
        tool(
            name(part),
            label,
            (icon, 15.),
            p,
            move |this, window, cx| this.act(spot, act, window, cx),
            cx,
        )
        .size(px(28.))
        .into_any_element()
    };
    if shown.may.reply {
        parts.push(act("reply", "Reply, R", Icon::Reply, Act::Reply));
    }
    parts.push(act(
        "forward",
        hint("Forward, Shift+S"),
        Icon::Share,
        Act::Share,
    ));
    if shown.may.mark && side == Side::Log {
        parts.push(act(
            "task",
            "Make a task from this, T",
            Icon::OpenTask,
            Act::Task,
        ));
    }
    parts.push(
        tool(
            name("more"),
            "More",
            (Icon::More, 15.),
            p,
            move |this, window, cx| this.open_chat_menu(Kind::Message, Some(spot), window, cx),
            cx,
        )
        .size(px(28.))
        .into_any_element(),
    );
    div()
        .id(name("tools"))
        .debug_selector(|| "chat-tools".to_owned())
        .role(Role::Toolbar)
        .aria_label("Message actions")
        .absolute()
        .right(px(14.))
        .top(px(-14.))
        .occlude()
        // The rows behind must not take the pointer from this one.
        .on_hover(hovers(spot, cx))
        .on_mouse_up(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .p(px(3.))
        .rounded(px(10.))
        .bg(page.menu)
        .border_1()
        .border_color(page.b2)
        .shadow(ui::hovered(p))
        .flex()
        .gap(px(1.))
        .children(parts)
}

impl Workspace {
    /// Answers `id` with `emoji`, or takes the answer back.
    pub(super) fn toggle_emoji(&mut self, id: MessageId, emoji: String, cx: &mut Context<Self>) {
        let (on, full) = {
            let model = self.engine.model();
            let me = model.me();
            let Some(message) = model.message(id) else {
                return;
            };
            let same = message.reactions.iter().find(|r| r.emoji == emoji);
            (
                same.is_none_or(|reaction| !reaction.users.contains(&me)),
                same.is_none() && message.reactions.len() >= REACTIONS_PER_MESSAGE_MAX,
            )
        };
        if full {
            let text = format!(
                "A message can have {REACTIONS_PER_MESSAGE_MAX} different reactions. Use one that \
                 is there."
            );
            return self.show_toast(text, cx);
        }
        if on {
            self.engine.used_emoji(&emoji);
        }
        self.edit(vec![Op::ReactToMessage { id, emoji, on }], cx);
    }

    /// Asks for the message a reply on the screen answers, together with the others of this draw.
    pub(super) fn ask_original(&mut self, id: MessageId, cx: &mut Context<Self>) {
        let online = self.engine.watch().borrow().connection == Connection::Online;
        let Some(chat) = &mut self.chat else {
            return;
        };
        if !online {
            // What was asked for may be lost: it is asked for again once they are back.
            chat.asked.clear();
            return;
        }
        if !chat.asked.insert(id) {
            return;
        }
        chat.asking.push(id);
        if chat.asking.len() > 1 {
            return;
        }
        let this = cx.weak_entity();
        cx.defer(move |cx| {
            // The window may be gone; nobody waits for them then.
            let _ = this.update(cx, |this, _| {
                if let Some(chat) = &mut this.chat {
                    let ids = std::mem::take(&mut chat.asking);
                    this.engine.load_messages(ids);
                }
            });
        });
    }

    /// Shows hidden parts of texts.
    pub(super) fn open_hidden(
        &mut self,
        parts: impl IntoIterator<Item = Opened>,
        cx: &mut Context<Self>,
    ) {
        if let Some(chat) = &mut self.chat {
            chat.opened.extend(parts);
        }
        cx.notify();
    }

    /// Goes where a part of a text leads. Words that may lie about it are asked about first.
    pub(super) fn follow_mark(
        &mut self,
        mark: text::Mark,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match mark {
            text::Mark::Task(issue) => self.open_task(issue, window, cx),
            text::Mark::Message(id) => self.go_to_message(id, window, cx),
            text::Mark::Link(url) if shell::browsable(&url) => cx.open_url(&url),
            text::Mark::Words(url) if shell::browsable(&url) => {
                let question = Question {
                    title: "Open this link?".to_owned(),
                    text: format!("It goes to {url}"),
                    verb: "Open link",
                    icon: Icon::Link,
                };
                let yes = move |_: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
                    cx.open_url(&url);
                };
                confirm::ask(question, yes, window, cx);
            }
            _ => {}
        }
    }

    /// The first link that shows in the text of message `id`, which is on the screen, and the hidden parts
    /// of it that are closed.
    pub(super) fn text_offers(&self, id: MessageId) -> (Option<text::Mark>, Vec<Opened>) {
        let read = self.chat.as_ref();
        let Some((chat, (_, said))) = read.and_then(|chat| Some((chat, chat.readings.get(&id)?)))
        else {
            return (None, Vec::new());
        };
        let mut link = None;
        let mut closed = Vec::new();
        for (shared, said) in [(false, Some(&said.text)), (true, said.shared.as_ref())] {
            let Some(said) = said else {
                continue;
            };
            let open = |at| chat.opened.contains(&(id, shared, at));
            link = link.or_else(|| said.first_link(open).cloned());
            let parts = (0..said.hidden()).map(|at| (id, shared, at));
            closed.extend(parts.filter(|part| !chat.opened.contains(part)));
        }
        (link, closed)
    }

    /// The channel a message was written in.
    pub(super) fn channel_of(&self, id: MessageId) -> Option<ChannelId> {
        Some(self.engine.model().message(id)?.channel)
    }
}
