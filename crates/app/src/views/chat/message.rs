//! One line of a conversation: a day, "New", or a message with what is on it
//! (`Inbox.dc.html:150-183`).
use std::{collections::HashMap, rc::Rc, sync::Arc, time::Duration};

use client::Delivery;
use domain::{
    AttachmentId, ChannelId, Day, IssueId, MESSAGE_EMOJI, MessageId, StatusCategory, UserId,
};
use gpui_kit::{
    Animation, AnimationExt as _, AnyElement, Div, Entity, FontWeight, Image, ObjectFit, Rgba,
    Role, SharedString, Stateful, Toggled, Window, component::input::TextareaState, div, img,
    prelude::*, relative, transparent_black,
};
use protocol::{IssueRow, MessageFile, MessageRow, Op};

use super::{
    Chat, Side, Spot, Who, Workspace,
    menus::{Act, Kind},
    read::Line,
    talk,
    text::{self, Rich},
    tool, who,
};
use crate::{
    icons::Icon,
    motion,
    scale::px,
    shell, spots,
    theme::{self, Palette, StatusLook, wave::zone},
    ui::{
        self,
        tokens::{self, PageColors},
    },
    views::{
        mine,
        panel::Property,
        planning::{chat_clock_at, date_text, day_at, day_heading, issue_key, size_text, today},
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
    count: usize,
    mine: bool,
    names: String,
}

struct Shared {
    id: MessageId,
    from: String,
    text: Rich,
}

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
    mark: bool,
}

/// A message as it is drawn, read from the model in one go.
struct Shown {
    id: MessageId,
    who: Who,
    time: String,
    deleted: bool,
    marks: Marks,
    text: Rich,
    shared: Option<Shared>,
    files: Vec<MessageFile>,
    card: Option<Card>,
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

/// The text of `message` with its people and tasks.
pub(super) fn rich(model: &client::Model, raw: &str, mentions: &[UserId]) -> Rich {
    let person = |handle: &str| {
        let mut people = mentions.iter().filter_map(|user| model.member(*user));
        let found = people.find(|m| domain::mention_handle(&m.email).as_deref() == Some(handle))?;
        let first = super::conversation::first_name(&found.name).to_owned();
        Some((first, found.user == model.me()))
    };
    text::read(raw, person, |key| task_named(model, key))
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
    let text = rich(model, &message.text, &message.mentions).plain();
    if !text.is_empty() {
        return text.split_whitespace().collect::<Vec<_>>().join(" ");
    }
    if let Some(shared) = &message.shared {
        return rich(model, &shared.text, &[]).plain();
    }
    if let [file, rest @ ..] = message.files.as_slice() {
        return match rest.len() {
            0 => file.name.clone(),
            more => format!("{} and {more} more", file.name),
        };
    }
    let card = message.card.and_then(|id| model.issue(id));
    card.map_or_else(String::new, |issue| issue.title.clone())
}

fn card(model: &client::Model, slots: &HashMap<UserId, usize>, issue: &IssueRow) -> Option<Card> {
    let state = model.states().find(|state| state.id == issue.state)?;
    let done = matches!(
        state.category,
        StatusCategory::Done | StatusCategory::Canceled
    );
    let today = today();
    Some(Card {
        issue: issue.id,
        title: issue.title.clone(),
        key: issue_key(model, issue),
        status: state.name.clone(),
        look: StatusLook::of(state),
        assignee: issue.assignee.map(|user| who(model, slots, user)),
        due: mine::task::due_label(issue.due, done, today),
        late: !done && issue.due.is_some_and(|due| due < today),
    })
}

/// "9:42 am", or its day for one written earlier than today.
fn when(ms: i64) -> String {
    let (day, today) = (day_at(ms), today());
    if day == today {
        chat_clock_at(ms)
    } else {
        date_text(day, today)
    }
}

fn read(this: &Workspace, chat: &Chat, side: Side, id: MessageId, last: bool) -> Option<Shown> {
    let model = this.engine.model();
    let message = model.message(id)?;
    let slots = &chat.slots;
    let me = model.me();
    let room = model.room(message.channel)?;
    let actor = model.actor(None);
    let answer = actor.is_some_and(|actor| domain::can_post(&actor, room));
    let mark = actor.is_some_and(|actor| domain::can_mark_message(&actor, room));
    let mine = message.author == me;
    let delivery = model.delivery(message);
    let sending = mine && delivery == Delivery::Sending && !cfg!(feature = "demo");
    let offline = this.engine.watch().borrow().connection != client::Connection::Online;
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
        count: reaction.users.len(),
        mine: reaction.users.contains(&me),
        names: reaction
            .users
            .iter()
            .map(name)
            .collect::<Vec<_>>()
            .join(", "),
    });
    let shared = message.shared.as_ref().map(|shared| {
        let author = who(&model, slots, shared.author);
        let from = match model.channel(shared.channel) {
            Some(_) => format!(
                "{} {}",
                author.first(),
                super::place_name(&model, shared.channel)
            ),
            None => author.name,
        };
        Shared {
            id: shared.id,
            from,
            text: rich(&model, &shared.text, &[]),
        }
    });
    let issue = message.card.and_then(|id| model.issue(id));
    let card = issue.and_then(|issue| card(&model, slots, issue));
    let in_thread = side == Side::Thread;
    Some(Shown {
        id,
        who: who(&model, slots, message.author),
        time: chat_clock_at(message.created_ms),
        deleted: message.deleted,
        marks: Marks {
            edited: message.edited_ms.is_some(),
            pinned: message.pinned.is_some(),
            decided: message.decided.is_some(),
        },
        text: rich(&model, &message.text, &message.mentions),
        shared,
        files: message.files.clone(),
        hidden_card: message.card.is_some() && card.is_none(),
        card,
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
        may: Rights { answer, mark },
    })
}

impl Shown {
    fn label(&self) -> String {
        let mut label = format!("{}, {}", self.who.name, self.time);
        if self.marks.edited {
            label.push_str(", edited");
        }
        let text = self.text.plain();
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
            label.extend([". Shared from ", &shared.from, ": ", &shared.text.plain()]);
        }
        for file in &self.files {
            label.extend([". File ", &file.name]);
        }
        if let Some(card) = &self.card {
            label.extend([". Task ", &card.key, ", ", &card.title, ", ", &card.status]);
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
    let key = SharedString::from(format!("chat-{}-line-{at}", side.name()));
    match line {
        Line::Start => zone(key, &p, |p| div().child(talk::start(this, p))).into_any_element(),
        Line::Day(day) => {
            let text = day_heading(day, today());
            zone(key, &p, |p| divider(day, text, &tokens::page(p.mode))).into_any_element()
        }
        Line::New => zone(key, &p, |p| new_line(&tokens::page(p.mode))).into_any_element(),
        Line::Replies(count) => {
            let text = match count {
                0 => "No replies yet".to_owned(),
                count => replies_text(u32::try_from(count).unwrap_or(u32::MAX)),
            };
            zone(key, &p, |p| replies_line(text, &tokens::page(p.mode))).into_any_element()
        }
        Line::Message { id, head } => message(this, (side, id), (head, last), &p, window, cx),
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

/// A press on a task, a link or another message in a text.
pub(super) fn opener(cx: &mut Context<Workspace>) -> text::Open {
    let this = cx.weak_entity();
    Rc::new(move |mark, window, cx| {
        let mark = mark.clone();
        // The window may be on its way out; a press then does nothing.
        let _ = this.update(cx, |this, cx| match mark {
            text::Mark::Task(issue) => this.open_task(issue, window, cx),
            text::Mark::Message(id) => this.go_to_message(id, window, cx),
            text::Mark::Link(url) if shell::browsable(&url) => cx.open_url(&url),
            _ => {}
        });
    })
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
    let shown = (this.chat.as_ref()).and_then(|chat| read(this, chat, side, id, last));
    let (Some(shown), Some(chat)) = (shown, &mut this.chat) else {
        return div().into_any_element();
    };
    let focus = chat.row(spot, cx).tab_stop(last);
    let menu = chat.menu_on() == Some(spot);
    let active = chat.hovered == Some(spot) || menu || focus.contains_focused(window, cx);
    let flashing = chat.flash.as_ref().is_some_and(|(lit, _)| *lit == id);
    let still = cx.reduce_motion();
    let rises = chat.log(side).rises(id, cx.background_executor().now());
    let edited = chat.editing.as_ref().filter(|edit| edit.spot == spot);
    let editor = edited.map(|edit| edit.input.clone());
    let pictures: HashMap<AttachmentId, Arc<Image>> = shown
        .files
        .iter()
        .filter_map(|file| Some((file.id, Arc::clone(chat.pictures.get(&file.id)?))))
        .collect();
    let key = SharedString::from(format!("chat-{}-{id}", side.name()));
    let row = zone(key.clone(), p, |p| {
        let page = tokens::page(p.mode);
        let pad = match side {
            Side::Log => 24.,
            Side::Thread => 16.,
        };
        let body = body(
            &shown,
            spot,
            (head, active),
            editor,
            &pictures,
            p,
            window,
            cx,
        );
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
            .px(px(pad - 1.))
            .border_1()
            .border_color(transparent_black())
            .flex()
            .gap(px(12.))
            .when(active, |row| row.bg(page.row_hov))
            .when(flashing, |row| row.child(flash(&key, page.info_bg, still)))
            .child(spots::spot(Some(&focus)))
            .on_hover(cx.listener(move |this, over: &bool, _, cx| {
                if let Some(chat) = &mut this.chat
                    && *over
                    && chat.hovered != Some(spot)
                {
                    chat.hovered = Some(spot);
                    cx.notify();
                }
            }))
            .on_mouse_down(
                gpui_kit::MouseButton::Right,
                cx.listener(move |this, event: &gpui_kit::MouseDownEvent, window, cx| {
                    this.open_chat_menu(Kind::Message, Some(spot), window, cx);
                    this.chat_menu_at(event.position);
                }),
            )
            .focus_visible(|row| row.rounded(px(8.)).border_color(tokens::FOCUS_RING))
            .child(body.0)
            .child(body.1);
        let tools = active && !shown.deleted && !shown.sending;
        div().child(row.when(tools, |row| row.child(toolbar(&shown, spot, p, cx))))
    });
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
    pictures: &HashMap<AttachmentId, Arc<Image>>,
    p: &Palette,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> (AnyElement, Div) {
    let page = tokens::page(p.mode);
    let (face, face_text) = match spot.0 {
        Side::Log => (36., 12.),
        Side::Thread => (30., 10.5),
    };
    let left = if head {
        shown.who.face(face, face_text, p).into_any_element()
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
        Some(input) => Some(super::compose::editor(&input, p, window, cx).into_any_element()),
        None => (!shown.text.text.is_empty()).then(|| {
            let ink = if shown.sending { page.mu } else { page.tx };
            let id = SharedString::from(format!("chat-text-{}-{}", spot.0.name(), shown.id));
            text::draw(id, &shown.text, &page, opener(cx))
                .text_size(px(14.))
                .line_height(relative(1.55))
                .text_color(ink)
                .into_any_element()
        }),
    };
    let images = shown.files.iter().filter(|file| is_picture(file));
    let images: Vec<_> = images
        .map(|file| picture(file, pictures.get(&file.id), spot.0, p, cx))
        .collect();
    let files: Vec<_> = (shown.files.iter())
        .filter(|file| !is_picture(file))
        .map(|file| file_button(file, spot.0, p, cx))
        .collect();
    let column = column
        .children(text)
        .when(shown.marks.edited && !head, |column| {
            column.child(small("edited", &page))
        })
        .children(
            shown
                .shared
                .as_ref()
                .map(|shared| passed_on(shared, spot, &page, cx)),
        )
        .children(images)
        .when(!files.is_empty(), |column| {
            column.child(div().flex().flex_wrap().gap(px(8.)).children(files))
        })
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

/// What another message said, passed on here; pressing it goes to that message.
fn passed_on(
    shared: &Shared,
    (side, within): Spot,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let id = shared.id;
    let hov = page.hov;
    div()
        .id(SharedString::from(format!(
            "chat-shared-{}-{within}",
            side.name()
        )))
        .role(Role::Button)
        .aria_label(format!("{}. Go to the message", shared.from))
        .max_w(px(520.))
        .px(px(12.))
        .py(px(8.))
        .border_l_3()
        .border_color(page.b4)
        .rounded_r(px(8.))
        .flex()
        .flex_col()
        .gap(px(3.))
        .cursor_pointer()
        .hover(move |block| block.bg(hov))
        .on_click(cx.listener(move |this, _, window, cx| this.go_to_message(id, window, cx)))
        .child(
            div()
                .text_size(px(12.))
                .text_color(page.mu)
                .child(shared.from.clone()),
        )
        .child(
            text::draw(
                SharedString::from(format!("chat-shared-text-{}-{within}", side.name())),
                &shared.text,
                page,
                opener(cx),
            )
            .text_size(px(13.))
            .line_height(relative(1.5))
            .text_color(page.tx2),
        )
}

fn is_picture(file: &MessageFile) -> bool {
    super::compose::picture_format(&file.name).is_some() && file.mime.starts_with("image/")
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
pub(super) fn file_tile(name: &str, side: f32, radius: f32, page: &PageColors) -> Div {
    let ending = ending(name);
    let (fill, ink) = tokens::file_tile(&ending).unwrap_or((page.hov, page.tx2));
    div()
        .size(px(side))
        .flex_none()
        .rounded(px(radius))
        .bg(fill)
        .text_color(ink)
        .text_size(px(if side > 32. { 10. } else { 9.5 }))
        .font_weight(FontWeight::BOLD)
        .flex()
        .items_center()
        .justify_center()
        .child(ending)
}

fn file_button(
    file: &MessageFile,
    side: Side,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let (id, name) = (file.id, SharedString::from(file.name.clone()));
    let weight = size_text(file.size);
    let shadow = ui::hovered(p);
    div()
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
        .cursor_pointer()
        .hover(move |button| button.border_color(page.b4).shadow(shadow))
        .focus_visible(|button| button.border_color(tokens::FOCUS_RING))
        .on_click({
            let name = name.clone();
            cx.listener(move |this, _, window, cx| {
                this.open_attachment(id, name.clone(), window, cx);
            })
        })
        .child(file_tile(&name, 34., 9., &page))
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
        )
}

/// A picture: itself when this device sent it, else a quiet stand-in; pressing it opens it.
// ponytail: the client cannot fetch a file's bytes, only a link for the browser; draw every
// picture here once it can.
fn picture(
    file: &MessageFile,
    image: Option<&Arc<Image>>,
    side: Side,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let (id, name) = (file.id, SharedString::from(file.name.clone()));
    let weight = size_text(file.size);
    let shadow = ui::hovered(p);
    let art = div()
        .rounded_t(px(11.))
        .overflow_hidden()
        .bg(page.info_bg)
        .flex()
        .justify_center();
    let art = match image {
        Some(image) => art.h(px(176.)).child(
            img(Arc::clone(image))
                .size_full()
                .rounded_t(px(11.))
                .object_fit(ObjectFit::Cover),
        ),
        None if cfg!(feature = "demo") => art.h(px(176.)).child(sample(&page)),
        None => art
            .h(px(96.))
            .items_center()
            .child(ui::icon(Icon::Doc, 26., page.info_fg)),
    };
    let open = {
        let name = name.clone();
        move |this: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>| {
            this.open_attachment(id, name.clone(), window, cx);
        }
    };
    let press = open.clone();
    div()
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
        .cursor_pointer()
        .hover(move |card| card.border_color(page.b4).shadow(shadow))
        .focus_visible(|card| card.border_color(tokens::FOCUS_RING))
        .on_click(cx.listener(move |this, _, window, cx| press(this, window, cx)))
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
                .child(
                    tool(
                        SharedString::from(format!("chat-download-{}-{id}", side.name())),
                        format!("Download {name}"),
                        (Icon::Export, 15.),
                        p,
                        open,
                        cx,
                    )
                    .size(px(28.)),
                ),
        )
}

/// The sample workspace's picture: three columns of a pricing page.
fn sample(page: &PageColors) -> Div {
    let column = |tall: f32, main: bool| {
        let (fill, strong, soft) = if main {
            (page.acc_fill, page.onpri, page.onpri.opacity(0.5))
        } else {
            (page.card, page.b4, page.b2)
        };
        let bar = |wide: f32, tall: f32, ink: Rgba| {
            div().w(relative(wide)).h(px(tall)).rounded(px(3.)).bg(ink)
        };
        div()
            .flex_1()
            .h(px(tall))
            .rounded_t(px(9.))
            .bg(fill)
            .p(px(12.))
            .flex()
            .flex_col()
            .gap(px(7.))
            .child(bar(0.46, 6., strong))
            .child(bar(0.7, 12., strong))
            .child(bar(1., 5., soft))
            .child(bar(0.82, 5., soft))
    };
    div()
        .size_full()
        .pt(px(22.))
        .px(px(24.))
        .flex()
        .items_end()
        .gap(px(12.))
        .child(column(118., false))
        .child(column(146., true))
        .child(column(118., false))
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
        .cursor_pointer()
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
        .cursor_pointer()
        .hover(move |card| card.border_color(page.b4).shadow(shadow))
        .focus_visible(|card| card.border_color(tokens::FOCUS_RING))
        .on_click(cx.listener(move |this, _, window, cx| this.open_task(issue, window, cx)))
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
                        .child(who.face(20., 8., p))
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
                    .cursor_pointer()
                    .hover(move |pill| pill.border_color(page.b4))
                    .focus_visible(|pill| pill.border_color(tokens::FOCUS_RING))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.toggle_emoji(id, emoji.clone(), cx);
                    }))
            })
            .child(div().text_size(px(13.)).child(reaction.emoji.clone()))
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
            .child(person.face(20., 8., p))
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
        .cursor_pointer()
        .hover(move |button| button.bg(page.hov))
        .focus_visible(|button| button.border_color(tokens::FOCUS_RING))
        .on_click(cx.listener(move |this, _, window, cx| this.open_answers(id, window, cx)))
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
    (at, emoji): (usize, &'static str),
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
        .cursor_pointer()
        .hover(move |button| button.bg(hov))
        .on_click(cx.listener(move |this, _, _, cx| {
            this.toggle_emoji(id, emoji.to_owned(), cx);
        }))
        .child(emoji)
        .into_any_element()
}

/// What the pointer finds over a message: quick reactions, then the rest of what can be done.
fn toolbar(shown: &Shown, spot: Spot, p: &Palette, cx: &mut Context<Workspace>) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let (side, id) = spot;
    let name = |part: &str| SharedString::from(format!("chat-{part}-{}-{id}", side.name()));
    let mut parts: Vec<AnyElement> = Vec::new();
    if shown.may.answer {
        let quick = MESSAGE_EMOJI.iter().take(3).enumerate();
        parts.extend(quick.map(|(at, emoji)| quick_emoji((at, emoji), spot, &page, cx)));
        parts.push(
            tool(
                name("emoji"),
                "More reactions, Shift+R",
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
    if shown.may.answer && side == Side::Log {
        parts.push(act("reply", "Reply in thread, R", Icon::Reply, Act::Reply));
    }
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
        .on_hover(cx.listener(move |this, over: &bool, _, cx| {
            if let Some(chat) = &mut this.chat
                && *over
                && chat.hovered != Some(spot)
            {
                chat.hovered = Some(spot);
                cx.notify();
            }
        }))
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
        let on = {
            let model = self.engine.model();
            let me = model.me();
            let reactions = model.message(id).map(|message| &message.reactions);
            !reactions.is_some_and(|all| {
                all.iter()
                    .any(|r| r.emoji == emoji && r.users.contains(&me))
            })
        };
        self.edit(vec![Op::ReactToMessage { id, emoji, on }], cx);
    }

    /// The channel a message was written in.
    pub(super) fn channel_of(&self, id: MessageId) -> Option<ChannelId> {
        Some(self.engine.model().message(id)?.channel)
    }
}
