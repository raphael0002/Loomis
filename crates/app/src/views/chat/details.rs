//! A channel's details beside its conversation, or a person's beside a direct one: what it is,
//! what is heard of it, what is kept in it and who is there. Each thing one may do is one press
//! away.
use std::{collections::HashMap, rc::Rc};

use domain::{ChannelId, ChannelKind, IssueId, MessageId, Notify, UserId, day_clock_text};
use gpui_kit::{
    AnyElement, ClipboardItem, Div, Role, Stateful, Window,
    component::input::{InputEvent, InputState},
    div,
    prelude::*,
};
use protocol::{ChannelRow, MessageRow, Op};

use super::{Room, Who, Workspace, channel_label, may_message, menus::Kind, message, side, who};
use crate::{
    icons::Icon,
    links,
    scale::px,
    spots,
    theme::{Palette, StatusLook},
    ui::{self, tokens},
    views::{
        aside::{self, icon_button, pressable},
        confirm::{self, Question},
        files::Item,
        planning::{date_text, day_at, issue_key, today},
        scroll, status,
    },
};

mod parts;
pub(super) mod settings;

/// Most tasks listed, and most files before one looks at all of them.
const LISTED: usize = 20;

/// A pinned message or a decision.
struct Marked {
    id: MessageId,
    text: String,
    by: String,
}

struct Task {
    id: IssueId,
    key: String,
    title: String,
    look: Option<StatusLook>,
}

struct File {
    item: Item,
    line: String,
}

struct Person {
    user: UserId,
    who: Who,
    line: String,
    /// There is something this person may do about them.
    menu: bool,
    /// A direct conversation with them can open.
    writes: bool,
}

/// Someone who may not come back until the ban is lifted.
struct Banned {
    user: UserId,
    who: Who,
    line: String,
}

/// The other person of a direct conversation.
struct Other {
    who: Who,
    /// What they do and their role: "Designer · Admin".
    role: String,
    status: String,
    email: String,
    /// "9:00 am – 5:00 pm"
    day: Option<String>,
}

/// What this person may do to the channel.
struct May {
    /// Change its name and topic, and archive it.
    manage: bool,
    add: bool,
    leave: bool,
}

/// What this person hears of the channel.
struct Heard {
    notify: Notify,
    muted: Option<i64>,
    /// Whether calls into it ring here, where it can have some.
    rings: Option<bool>,
}

/// A channel's details, read once for each state of the model.
pub(super) struct Details {
    title: String,
    topic: String,
    made: String,
    kind: ChannelKind,
    voice: bool,
    /// How many fit in a call there, where that is limited.
    places: Option<usize>,
    other: Option<Other>,
    /// For someone in it.
    heard: Option<Heard>,
    /// Who can be called here.
    calls: Option<UserId>,
    /// This person reads it and is not in it.
    joins: bool,
    /// They may pin a message, and take a pin off.
    marks: bool,
    pins: Vec<Marked>,
    decisions: Vec<Marked>,
    tasks: Vec<Task>,
    files: Vec<File>,
    /// Files in all; `files` has the newest.
    all_files: usize,
    people: Vec<Person>,
    banned: Vec<Banned>,
    may: May,
}

pub(super) fn date(ms: i64) -> String {
    let (day, today) = (day_at(ms), today());
    if day == today {
        "Today".to_owned()
    } else if day == today.plus(-1) {
        "Yesterday".to_owned()
    } else {
        date_text(day, today)
    }
}

/// The tasks on and in the messages of `channel` that are here, the newest first.
fn tasks(model: &client::Model, channel: ChannelId) -> Vec<Task> {
    let mut found: Vec<IssueId> = Vec::new();
    for message in model.messages(channel).into_iter().rev() {
        if found.len() >= LISTED {
            break;
        }
        if message.deleted {
            continue;
        }
        let mut named: Vec<IssueId> = message.card.into_iter().collect();
        // Reading every text is slow; a key has a dash in it.
        if message.text.contains('-') {
            let said = message::rich(model, &message.text, &message.mentions, None);
            named.extend(said.marks().filter_map(|mark| match mark {
                super::text::Mark::Task(id) => Some(*id),
                _ => None,
            }));
        }
        for id in named {
            if !found.contains(&id) {
                found.push(id);
            }
        }
    }
    found.truncate(LISTED);
    let row = |id: IssueId| {
        let issue = model.issue(id)?;
        let state = model.states().find(|state| state.id == issue.state);
        Some(Task {
            id,
            key: issue_key(model, issue),
            title: issue.title.clone(),
            look: state.map(StatusLook::of),
        })
    };
    found.into_iter().filter_map(row).collect()
}

/// The people of `row`, me first, then by name.
fn people(
    model: &client::Model,
    slots: &HashMap<UserId, ui::Face>,
    row: &ChannelRow,
) -> Vec<Person> {
    let me = model.me();
    let managers = model.channel_managers(row.id);
    let mut people: Vec<Person> = model
        .channel_members(row.id)
        .into_iter()
        .map(|user| {
            let moderates = Some(user) == row.creator || managers.contains(&user);
            let here = if user == me {
                "You".to_owned()
            } else {
                status::line(&model.status(user))
            };
            let moderates = if moderates { "Moderator" } else { "" };
            Person {
                user,
                who: who(model, slots, user),
                line: joined(&[&role(model, user), moderates, &here]),
                menu: user != me && row.kind != ChannelKind::Direct,
                writes: user != me && may_message(model, user),
            }
        })
        .collect();
    people.sort_by(|a, b| (a.user != me, &a.who.name).cmp(&(b.user != me, &b.who.name)));
    people
}

fn read(this: &Workspace, channel: ChannelId) -> Option<Details> {
    let slots = &this.chat.as_ref()?.slots;
    let model = this.engine.model();
    let (row, room, actor) = (
        model.channel(channel)?,
        model.room(channel)?,
        model.actor(None)?,
    );
    let me = model.me();
    let marked = |message: &MessageRow| Marked {
        id: message.id,
        text: message::summary(&model, message),
        by: format!(
            "{} · {}",
            who(&model, slots, message.author).first(),
            date(message.created_ms)
        ),
    };
    let decisions = model.marked_messages(channel).into_iter();
    let decisions = decisions.filter(|message| message.decided.is_some() && !message.deleted);
    let sent = model.channel_files(channel);
    let all_files = sent.len();
    let files = sent.into_iter().take(LISTED).map(|(message, file)| File {
        item: Item::said(file, message.id, message.author, Some(message.created_ms)),
        line: format!(
            "{} · {}",
            who(&model, slots, message.author).first(),
            date(message.created_ms)
        ),
    });
    let banned = model.channel_bans(channel).into_iter().map(|ban| Banned {
        user: ban.user,
        who: who(&model, slots, ban.user),
        line: if ban.reason.is_empty() {
            format!(
                "By {} · {}",
                who(&model, slots, ban.by).first(),
                date(ban.at_ms)
            )
        } else {
            format!("{} · {}", ban.reason, date(ban.at_ms))
        },
    });
    let creator = row.creator.map(|user| who(&model, slots, user));
    let made = match creator {
        Some(creator) => format!("Made by {} · {}", creator.name, date(row.created_ms)),
        None => format!("Made {}", date(row.created_ms)),
    };
    let other = model.direct_with(channel);
    let calls = other.filter(|user| model.voice_offered() && model.may_ring(channel, *user));
    let rings = model.voice_offered() && model.has_calls(channel);
    let limited = row.voice && row.call_places.is_some();
    Some(Details {
        title: channel_label(&model, row),
        topic: row.topic.clone(),
        made,
        kind: row.kind,
        voice: row.voice,
        places: limited.then(|| domain::call_places(row.call_places)),
        other: other.map(|user| other_of(&model, slots, user)),
        heard: room.member.then(|| Heard {
            notify: model.channel_notify(channel),
            muted: model.muted_until(channel),
            rings: rings.then(|| model.channel_rings(channel)),
        }),
        calls,
        joins: !room.member && row.kind == ChannelKind::Public,
        marks: domain::can_mark_message(&actor, room),
        pins: model.pins(channel).into_iter().map(marked).collect(),
        decisions: decisions.map(marked).collect(),
        tasks: tasks(&model, channel),
        files: files.collect(),
        all_files,
        people: people(&model, slots, row),
        banned: banned.collect(),
        may: May {
            manage: domain::can_manage_channel(&actor, room, row.creator),
            add: domain::can_add_people(&actor, room),
            leave: room.member && domain::can_remove_from_channel(&actor, room, row.creator, me),
        },
    })
}

/// The parts that are not empty, in one line.
fn joined(parts: &[&str]) -> String {
    let parts: Vec<&str> = (parts.iter().copied())
        .filter(|part| !part.is_empty())
        .collect();
    parts.join(" · ")
}

/// What `user` does and their role: "Designer · Admin".
fn role(model: &client::Model, user: UserId) -> String {
    let Some(member) = model.member(user) else {
        return String::new();
    };
    let role = model.role_of(member).map_or("", |role| role.name.as_str());
    joined(&[&member.title, role])
}

fn other_of(model: &client::Model, slots: &HashMap<UserId, ui::Face>, user: UserId) -> Other {
    let member = model.member(user);
    let day = member.and_then(|member| member.starts.zip(member.ends));
    Other {
        who: who(model, slots, user),
        role: role(model, user),
        status: member.map_or_else(String::new, |_| status::line(&model.status(user))),
        email: member.map_or_else(String::new, |member| member.email.clone()),
        day: day.map(|(from, to)| format!("{} – {}", day_clock_text(from), day_clock_text(to))),
    }
}

/// The details of `channel`, read again only when the model moved on.
fn known(this: &mut Workspace, channel: ChannelId) -> Option<Rc<Details>> {
    let version = this.engine.watch().borrow().version;
    let chat = this.chat.as_ref()?;
    let known = chat
        .aside
        .as_ref()
        .filter(|known| (known.0, known.1) == (version, channel));
    if let Some((_, _, details)) = known {
        return Some(Rc::clone(details));
    }
    let details = Rc::new(read(this, channel)?);
    if let Some(chat) = &mut this.chat {
        chat.aside = Some((version, channel, Rc::clone(&details)));
    }
    Some(details)
}

/// The panel.
pub(super) fn details(
    this: &mut Workspace,
    channel: ChannelId,
    room: Room,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    let details = known(this, channel)?;
    let head = head(this, channel, &details, p, cx);
    let parts = parts::all(this, channel, &details, p, cx);
    let foot = foot(this, channel, &details, p, cx);
    let page = tokens::page(p.mode);
    let kept = this.chat.as_ref()?.details_kept();
    let body = kept.scrolled("chat-details-body", parts, page.soft);
    let inside = div().id("chat-details-inside").child(head).child(body);
    let inside = inside.children(foot);
    let inside = scroll::keys(inside, kept.scroll(), cx);
    let names = ("chat-details-pane", "Details");
    Some(side::frame(names, room, inside, page.soft, p))
}

/// What it is, its name or the person, and the one thing to do with it.
fn head(
    this: &mut Workspace,
    channel: ChannelId,
    details: &Details,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Div {
    let page = tokens::page(p.mode);
    let name = details.title.clone();
    let named = div()
        .id("chat-details-title")
        .role(Role::Heading)
        .aria_label(name.clone())
        .child(aside::title(name, &page));
    let about = match &details.other {
        Some(other) => {
            let lines = [(&other.role, page.mu), (&other.status, page.tx2)];
            let lines = lines.into_iter().filter(|(text, _)| !text.is_empty());
            let lines = lines.map(|(text, ink)| {
                let line = div().text_size(px(12.5)).text_color(ink);
                line.line_clamp(2).text_ellipsis().child(text.clone())
            });
            let words = div().flex_1().min_w_0().child(named).children(lines);
            div()
                .py(px(4.))
                .flex()
                .items_center()
                .gap(px(12.))
                .child(other.who.face_on(48., page.soft, p))
                .child(words)
        }
        None => div().child(named),
    };
    aside::head(&page)
        .child(place(this, channel, details, p, cx))
        .child(about)
        .children(join(this, channel, details, p, cx))
        .child(actions(this, channel, details, p, cx))
}

/// The kind of channel, the way to its settings, and Close.
fn place(
    this: &mut Workspace,
    channel: ChannelId,
    details: &Details,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Div {
    let page = tokens::page(p.mode);
    let [edit, close] =
        ["chat-edit-channel", "chat-side-close"].map(|id| this.sidebar.keyed(&id.into(), cx));
    let (kind, sign) = match details.kind {
        ChannelKind::Direct => ("Direct message", Icon::Chat),
        _ if details.voice => ("Voice channel", Icon::Voice),
        ChannelKind::Public => ("Public channel", Icon::Hash),
        ChannelKind::Private => ("Private channel", Icon::DatesLocked),
        ChannelKind::Client => ("Client channel", Icon::Hash),
    };
    let edit = details.other.is_none().then(|| {
        let (id, name) = ("chat-edit-channel", "Channel settings");
        icon_button(id, name, Icon::Settings, &edit, p)
            .size(px(28.))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.edit_channel(channel, window, cx);
            }))
    });
    div()
        .flex()
        .items_center()
        .gap(px(6.))
        .text_size(px(12.5))
        .text_color(page.mu)
        .child(ui::icon(sign, 13., page.mu))
        .child(div().flex_1().min_w_0().child(kind))
        .children(edit)
        .child(
            icon_button("chat-side-close", "Close details", Icon::X, &close, p)
                .size(px(28.))
                .mr(px(-6.))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.toggle_details(window, cx);
                    this.focus_chat(window, cx);
                })),
        )
}

/// The way into a channel one only reads.
fn join(
    this: &mut Workspace,
    channel: ChannelId,
    details: &Details,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Option<ui::Button> {
    if !details.joins {
        return None;
    }
    let focus = this.sidebar.keyed(&"chat-side-join".into(), cx);
    let join = ui::primary("chat-side-join", "Join channel", &focus, p)
        .mt(px(4.))
        .h(px(32.))
        .w_full()
        .rounded(px(9.))
        .on_click(cx.listener(move |this, _, _, cx| this.join_channel(channel, cx)));
    Some(join.child(ui::words("Join channel")))
}

/// What is done with it most: each is one press.
fn actions(
    this: &mut Workspace,
    channel: ChannelId,
    details: &Details,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Div {
    let call = details.calls.map(|user| {
        let label = format!("Call {}", details.title);
        action(this, "chat-side-call", (label, Icon::Phone, "Call"), p, cx).on_click(cx.listener(
            move |this, _, window, cx| {
                this.call_person(user, window, cx);
            },
        ))
    });
    let mute = details.heard.as_ref().map(|heard| {
        let muted = heard.muted.is_some();
        let (label, name) = if muted {
            ("Unmute", "Unmute")
        } else {
            ("Mute, or choose what you hear", "Mute")
        };
        action(
            this,
            "chat-side-mute",
            (label.to_owned(), Icon::Bell, name),
            p,
            cx,
        )
        .on_click(cx.listener(move |this, event, window, cx| {
            if muted {
                return this.mute_channel(channel, None, cx);
            }
            spots::click(event);
            this.open_chat_menu(Kind::Notify, None, window, cx);
        }))
    });
    let search = action(
        this,
        "chat-side-search",
        ("Search messages".to_owned(), Icon::Search, "Search"),
        p,
        cx,
    )
    .on_click(cx.listener(|this, _, window, cx| this.search_this_channel(window, cx)));
    let invite = details.may.add.then(|| {
        action(
            this,
            "chat-invite",
            ("Add people".to_owned(), Icon::UserPlus, "Invite"),
            p,
            cx,
        )
        .on_click(cx.listener(move |this, _, window, cx| this.add_people(channel, window, cx)))
    });
    let link = details.other.is_none().then(|| {
        action(
            this,
            "chat-copy-link",
            (
                "Copy link to this channel".to_owned(),
                Icon::Link,
                "Copy link",
            ),
            p,
            cx,
        )
        .on_click(cx.listener(move |this, _, _, cx| this.copy_channel_link(channel, cx)))
    });
    div()
        .mt(px(6.))
        .mb(px(2.))
        .flex()
        .gap(px(6.))
        .children(call)
        .children(mute)
        .child(search)
        .children(invite)
        .children(link)
}

fn action(
    this: &mut Workspace,
    id: &'static str,
    (label, icon, name): (String, Icon, &'static str),
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let focus = this.sidebar.keyed(&id.into(), cx);
    pressable(id, Role::Button, label, &focus, page.seg)
        .flex_1()
        .min_w_0()
        .h(px(50.))
        .border_color(page.b2)
        .bg(page.card)
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(4.))
        .text_size(px(11.5))
        .text_color(page.tx2)
        .child(ui::icon(icon, 15., page.tx2))
        .child(name)
}

/// Archiving and leaving, always in reach under the part that scrolls. Both ask first.
fn foot(
    this: &mut Workspace,
    channel: ChannelId,
    details: &Details,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Option<Div> {
    if !details.may.leave && !details.may.manage {
        return None;
    }
    let page = tokens::page(p.mode);
    let [leave, archive] =
        ["chat-leave", "chat-archive"].map(|id| this.sidebar.keyed(&id.into(), cx));
    let button = |id, (label, name): (&'static str, &'static str), (icon, ink, hov), focus| {
        pressable(id, Role::Button, label, focus, hov)
            .flex_1()
            .min_w_0()
            .h(px(34.))
            .flex()
            .items_center()
            .justify_center()
            .gap(px(8.))
            .text_size(px(13.))
            .text_color(ink)
            .child(ui::icon(icon, 14., ink))
            .child(name)
    };
    let archive = details.may.manage.then(|| {
        let names = ("Archive channel", "Archive");
        button(
            "chat-archive",
            names,
            (Icon::Bin, page.tx2, page.seg),
            &archive,
        )
        .border_color(page.b2)
        .bg(page.card)
        .on_click(cx.listener(move |this, _, window, cx| {
            this.ask_to_archive(channel, window, cx);
        }))
    });
    let leave = details.may.leave.then(|| {
        let names = ("Leave channel", "Leave");
        let look = (Icon::LogOut, page.bad_fg, page.bad_fg.opacity(0.2));
        button("chat-leave", names, look, &leave)
            .bg(page.bad_bg)
            .on_click(cx.listener(move |this, _, window, cx| {
                this.ask_to_leave(channel, window, cx);
            }))
    });
    let foot = div()
        .flex_none()
        .px(px(16.))
        .py(px(10.))
        .border_t_1()
        .border_color(page.b1);
    Some(foot.flex().gap(px(8.)).children(archive).children(leave))
}

impl Workspace {
    pub(super) fn copy_channel_link(&mut self, channel: ChannelId, cx: &mut Context<Self>) {
        let link = links::channel(self.engine.workspace(), channel);
        cx.write_to_clipboard(ClipboardItem::new_string(link));
        self.show_toast("Channel link copied", cx);
    }

    pub(super) fn ask_to_leave(
        &mut self,
        channel: ChannelId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (name, kind, user) = {
            let model = self.engine.model();
            let Some(row) = model.channel(channel) else {
                return;
            };
            (row.name.clone(), row.kind, model.me())
        };
        let text = match kind {
            ChannelKind::Public => "You stop hearing what is new there. You can join again.",
            _ => "You stop seeing it. Someone in the channel has to add you again.",
        };
        let question = Question {
            title: format!("Leave #{name}?"),
            text: text.to_owned(),
            verb: "Leave",
            icon: Icon::LogOut,
        };
        let yes = move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            let op = Op::SetChannelMember {
                channel,
                user,
                on: false,
            };
            // No Undo: out of a private channel, one cannot let oneself back in.
            if this.send(vec![op], cx) {
                this.close_chat_popup(window, cx);
                this.show_toast(format!("You left #{name}"), cx);
            }
        };
        confirm::ask(question, yes, window, cx);
    }

    fn ask_to_archive(&mut self, channel: ChannelId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(name) = self.engine.model().channel(channel).map(|c| c.name.clone()) else {
            return;
        };
        let question = Question {
            title: format!("Archive #{name}?"),
            text: "It leaves everyone's list and nobody can write in it. Its messages are kept."
                .to_owned(),
            verb: "Archive",
            icon: Icon::Trash,
        };
        let yes = move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            let op = Op::UpdateChannel {
                id: channel,
                name: None,
                topic: None,
                archived: Some(true),
            };
            if let Some(step) = this.edit(vec![op], cx) {
                this.close_chat_popup(window, cx);
                this.show_undo(format!("Archived #{name}"), step, cx);
            }
        };
        confirm::ask(question, yes, window, cx);
    }

    pub(in crate::views) fn ask_to_remove(
        &mut self,
        channel: ChannelId,
        user: UserId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (name, person) = {
            let model = self.engine.model();
            let (Some(row), Some(member)) = (model.channel(channel), model.member(user)) else {
                return;
            };
            (row.name.clone(), member.name.clone())
        };
        let question = Question {
            title: format!("Take {person} out of #{name}?"),
            text: "They stop hearing what is new there. You can add them again.".to_owned(),
            verb: "Take out",
            icon: Icon::User,
        };
        let yes = move |this: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
            let op = Op::SetChannelMember {
                channel,
                user,
                on: false,
            };
            if let Some(step) = this.edit(vec![op], cx) {
                this.show_undo(format!("{person} is out of #{name}"), step, cx);
            }
        };
        confirm::ask(question, yes, window, cx);
    }
}

/// The topic, changed in place.
impl Workspace {
    /// Opens the field over the topic. Enter keeps what it says, and so does going elsewhere; Esc
    /// does not.
    fn write_topic(&mut self, channel: ChannelId, window: &mut Window, cx: &mut Context<Self>) {
        let topic = (self.engine.model().channel(channel)).map(|row| row.topic.clone());
        let Some(topic) = topic else {
            return;
        };
        let field = cx.new(|cx| {
            let field = InputState::new(window, cx).placeholder("What is this channel for?");
            field.default_value(topic)
        });
        cx.subscribe_in(&field, window, |this, _, event, window, cx| match event {
            InputEvent::PressEnter { .. } => {
                if this.keep_topic(cx) {
                    this.focus_topic(window, cx);
                }
            }
            InputEvent::Blur => {
                this.keep_topic(cx);
            }
            InputEvent::Change | InputEvent::Focus => {}
        })
        .detach();
        field.update(cx, |field, cx| field.focus(window, cx));
        if let Some(chat) = &mut self.chat {
            chat.topic = Some((channel, field));
        }
        cx.notify();
    }

    fn focus_topic(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let back = self.sidebar.keyed(&"chat-topic".into(), cx);
        back.focus(window, cx);
    }

    /// Keeps the topic that is being written and closes its field; false while it is too long, or
    /// when there is none.
    pub(super) fn keep_topic(&mut self, cx: &mut Context<Self>) -> bool {
        let written = self.chat.as_ref().and_then(|chat| chat.topic.clone());
        let Some((channel, field)) = written else {
            return false;
        };
        let typed = field.read(cx).value();
        let Ok(topic) = domain::channel_topic(&typed).map(str::to_owned) else {
            let most = domain::CHANNEL_TOPIC_MAX;
            self.show_toast(format!("A topic can have at most {most} letters"), cx);
            return false;
        };
        if let Some(chat) = &mut self.chat {
            chat.topic = None;
        }
        let now = (self.engine.model().channel(channel)).map(|row| row.topic.clone());
        if now.is_some_and(|now| now != topic) {
            let op = Op::UpdateChannel {
                id: channel,
                name: None,
                topic: Some(topic),
                archived: None,
            };
            self.edit(vec![op], cx);
        }
        cx.notify();
        true
    }

    /// Esc in the topic's field: it closes and the topic stays as it was.
    pub(super) fn leave_topic(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(chat) = &mut self.chat else {
            return false;
        };
        if chat.topic.take().is_none() {
            return false;
        }
        self.focus_topic(window, cx);
        cx.notify();
        true
    }
}
