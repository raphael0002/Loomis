//! The parts of the panel that fold: what the channel is for, what is heard of it, pinned
//! messages and decisions, tasks, files and people. An empty one says what would be there.
use std::rc::Rc;

use domain::{ChannelId, ChannelKind};
use gpui_kit::{
    AnyElement, ClipboardItem, Context, Div, MouseButton, Rgba, Role, SharedString, Stateful,
    Toggled, Window,
    component::{input::Input, tooltip::Tooltip},
    div,
    prelude::*,
    relative, transparent_black,
};
use protocol::Op;

use super::{
    super::{menus, tool},
    Banned, Details, File, Heard, LISTED, Marked, Other, Person, Task, Workspace,
};
use crate::{
    components::scroller::Scroller,
    icons::Icon,
    scale::px,
    theme::{self, Palette},
    ui::{
        self,
        tokens::{self, PageColors},
    },
    views::{
        aside::{
            Fold, Panel, faced, icon_button, is_whole, part, pressable, quiet_button, show_more,
        },
        files::{From, Item, file_keys, tile},
        people::{forms::Step, kit},
        status,
    },
};

/// Pins and tasks shown before "Show all".
const FIRST: usize = 4;
/// People listed before it, and how tall their list and that of the files get: a part of the last
/// row shows, so one sees that there are more.
const PEOPLE: usize = 60;
const PEOPLE_HEIGHT: f32 = 268.;
const FILES_HEIGHT: f32 = 214.;

/// Where rows stand: the start of their names, and what is behind them.
#[derive(Clone, Copy)]
pub(super) struct Place {
    pub(super) prefix: &'static str,
    pub(super) ground: Rgba,
}

fn beside(p: &Palette) -> Place {
    Place {
        prefix: "chat",
        ground: tokens::page(p.mode).soft,
    }
}

pub(super) fn all(
    this: &mut Workspace,
    channel: ChannelId,
    details: &Details,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Vec<AnyElement> {
    let about = match &details.other {
        Some(other) => contact(this, other, p, cx),
        None => Some(about(this, channel, details, p, cx)),
    };
    let pins = pins(this, details, p, cx);
    let decisions = decisions(this, &details.decisions, p, cx);
    let tasks = tasks(this, &details.tasks, p, cx);
    let files = files(this, channel, details, p, cx);
    let people = (details.other.is_none()).then(|| people(this, channel, details, p, cx));
    let banned = banned(this, channel, &details.banned, p, cx);
    let heard = (details.heard.as_ref()).map(|now| heard(this, channel, now, p, cx));
    [
        about,
        Some(pins),
        decisions,
        Some(tasks),
        Some(files),
        people,
        banned,
        heard,
    ]
    .into_iter()
    .flatten()
    .collect()
}

fn column(rows: impl IntoIterator<Item = AnyElement>) -> AnyElement {
    div().flex().flex_col().children(rows).into_any_element()
}

/// A line of text among the rows.
pub(super) fn line(text: impl Into<SharedString>, ink: Rgba) -> AnyElement {
    let text = text.into();
    div()
        .id(text.clone())
        .role(Role::Label)
        .aria_label(text.clone())
        .px(px(8.))
        .py(px(1.))
        .text_size(px(12.5))
        .line_height(relative(1.5))
        .text_color(ink)
        .child(text)
        .into_any_element()
}

/// The first of `rows`, and all of them once "Show all" is pressed.
fn listed<T>(
    this: &mut Workspace,
    (fold, first): (Fold, usize),
    rows: &[T],
    p: &Palette,
    cx: &mut Context<Workspace>,
    mut row: impl FnMut(&mut Workspace, &T, &mut Context<Workspace>) -> AnyElement,
) -> Vec<AnyElement> {
    let shown = if is_whole(this, fold) {
        rows.len()
    } else {
        first
    };
    let mut drawn: Vec<_> = (rows.iter().take(shown))
        .map(|item| row(this, item, cx))
        .collect();
    if rows.len() > first {
        // Of a long list only the newest are here, so it does not say "all".
        let count = (rows.len() != LISTED).then_some(rows.len());
        drawn.push(show_more(this, fold, count, p, cx));
    }
    drawn
}

pub(super) const fn readers(kind: ChannelKind) -> &'static str {
    match kind {
        ChannelKind::Public => "Everyone but guests can read this channel.",
        ChannelKind::Private => "Only its people can find and read this channel.",
        ChannelKind::Client | ChannelKind::Direct => {
            "A client reads this channel. Keep internal talk out of it."
        }
    }
}

/// What the channel is for, which those who may change it change in place, and who reads it.
fn about(
    this: &mut Workspace,
    channel: ChannelId,
    details: &Details,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let reads = readers(details.kind);
    let list = |this: &mut Workspace, cx: &mut Context<Workspace>| {
        let page = tokens::page(p.mode);
        let client = details.kind == ChannelKind::Client;
        let places = details.places;
        let places =
            places.map(|most| line(format!("Up to {most} people fit in a call."), page.mu));
        let mut rows: Vec<_> = topic(this, channel, details, p, cx).into_iter().collect();
        rows.push(line(reads, if client { page.warn_fg } else { page.mu }));
        rows.extend(places);
        rows.push(line(details.made.clone(), page.mu));
        column(rows)
    };
    part(this, (Panel::Chat, "About"), (None, None), p, cx, list)
}

fn topic(
    this: &mut Workspace,
    channel: ChannelId,
    details: &Details,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    let page = tokens::page(p.mode);
    let writing = this.chat.as_ref().and_then(|chat| chat.topic.as_ref());
    if let Some((_, field)) = writing.filter(|(of, _)| *of == channel) {
        let field = Input::new(field)
            .aria_label("Topic")
            .appearance(false)
            .h(px(30.))
            .text_size(px(13.))
            .text_color(page.tx);
        return Some(
            div()
                .mb(px(4.))
                .px(px(8.))
                .rounded(px(8.))
                .border_1()
                .border_color(tokens::FOCUS_RING)
                .bg(page.card)
                .debug_selector(|| "chat-topic-field".to_owned())
                .child(field)
                .into_any_element(),
        );
    }
    let text = details.topic.clone();
    let shape = |row: Stateful<Div>| {
        row.mb(px(2.))
            .px(px(7.))
            .py(px(4.))
            .text_size(px(13.))
            .line_height(relative(1.5))
            .text_color(page.tx)
            .child(text.clone())
    };
    if !details.may.manage {
        let row = div().id("chat-topic").role(Role::Label);
        let row = row.border_1().border_color(transparent_black());
        let row = shape(row.aria_label(text.clone()));
        return (!text.is_empty()).then(|| row.into_any_element());
    }
    let row = if text.is_empty() {
        let add = Some(Icon::PlusSmall);
        quiet_button(this, "chat-topic", "Add a topic", add, p, cx)
    } else {
        let focus = this.sidebar.keyed(&"chat-topic".into(), cx);
        let label = format!("Change the topic: {text}");
        shape(pressable(
            "chat-topic",
            Role::Button,
            label,
            &focus,
            page.seg,
        ))
    };
    let row = row.on_click(cx.listener(move |this, _, window, cx| {
        this.write_topic(channel, window, cx);
    }));
    Some(row.into_any_element())
}

/// How to reach the other person of a direct conversation, and when they work.
fn contact(
    this: &mut Workspace,
    other: &Other,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    if other.email.is_empty() && other.day.is_none() {
        return None;
    }
    let list = |this: &mut Workspace, cx: &mut Context<Workspace>| {
        let page = tokens::page(p.mode);
        let shape = |row: Stateful<Div>, icon: Icon, name: &'static str, value: String| {
            let value = div().flex_1().min_w_0().truncate().child(value);
            row.min_h(px(32.))
                .px(px(7.))
                .flex()
                .items_center()
                .gap(px(8.))
                .text_size(px(13.))
                .child(ui::icon(icon, 15., page.mu))
                .child(div().w(px(72.)).flex_none().text_color(page.mu).child(name))
                .child(value.text_color(page.tx))
        };
        let email = (!other.email.is_empty()).then(|| {
            let email = other.email.clone();
            let focus = this.sidebar.keyed(&"chat-email".into(), cx);
            let label = format!("Copy email {email}");
            let row = pressable("chat-email", Role::Button, label, &focus, page.seg);
            shape(row, Icon::AtSign, "Email", email.clone())
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(email.clone()));
                    this.show_toast("Email copied", cx);
                }))
                .into_any_element()
        });
        let day = other.day.clone().map(|day| {
            let row = div().id("chat-day").role(Role::Label);
            let row = row.aria_label(format!("Usual day: {day}"));
            let row = row.border_1().border_color(transparent_black());
            shape(row, Icon::Clock, "Usual day", day).into_any_element()
        });
        column(email.into_iter().chain(day))
    };
    let fold = (Panel::Chat, "About");
    Some(part(this, fold, (None, None), p, cx, list))
}

fn heard(
    this: &mut Workspace,
    channel: ChannelId,
    now: &Heard,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let list = |this: &mut Workspace, cx: &mut Context<Workspace>| {
        heard_rows(this, channel, now, beside(p), p, cx)
    };
    let fold = (Panel::Chat, "Notifications");
    part(this, fold, (None, None), p, cx, list)
}

/// What is heard of the channel, as a choice of three, how long it is muted for, and whether calls
/// ring.
pub(super) fn heard_rows(
    this: &mut Workspace,
    channel: ChannelId,
    now: &Heard,
    place: Place,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let page = tokens::page(p.mode);
    let prefix = place.prefix;
    let choices = menus::NOTIFY.map(|(notify, name)| {
        let id = SharedString::from(format!("{prefix}-hear-{name}"));
        let (on, focus) = (notify == now.notify, this.sidebar.keyed(&id, cx));
        let mark = div()
            .flex_none()
            .size(px(16.))
            .rounded_full()
            .border(px(if on { 5. } else { 1.5 }))
            .border_color(if on { page.acc_fill } else { page.b4 })
            .bg(page.card);
        pressable(id, Role::RadioButton, name, &focus, page.seg)
            .aria_toggled(Toggled::from(on))
            .h(px(30.))
            .px(px(7.))
            .flex()
            .items_center()
            .gap(px(9.))
            .text_size(px(13.))
            .text_color(if on { page.tx } else { page.tx2 })
            .child(mark)
            .child(name)
            .on_click(cx.listener(move |this, _, _, cx| {
                this.set_channel_notify(channel, notify, cx);
            }))
    });
    let choices = div()
        .id(SharedString::from(format!("{prefix}-hear")))
        .role(Role::RadioGroup)
        .aria_label("Notify me about")
        .flex()
        .flex_col()
        .children(choices);
    let quiet = quiet_for(this, channel, now.muted, place, p, cx);
    let rings = now.rings.map(|on| rings(channel, on, place, &page, cx));
    column([choices.into_any_element(), quiet].into_iter().chain(rings))
}

/// Mute for a while; or until when it is muted, and the way out of that.
fn quiet_for(
    this: &mut Workspace,
    channel: ChannelId,
    muted: Option<i64>,
    place: Place,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let page = tokens::page(p.mode);
    let (says, choices) = if let Some(until) = muted {
        let says = format!("Muted until {}", status::until_text(until));
        (says, vec![("Unmute", None)])
    } else {
        let choices = menus::mutes(client::now_ms()).map(|(name, until)| (name, Some(until)));
        ("Mute".to_owned(), choices.to_vec())
    };
    let chips = choices.into_iter().map(|(name, until)| {
        let id = SharedString::from(format!("{}-quiet-{name}", place.prefix));
        let focus = this.sidebar.keyed(&id, cx);
        pressable(id, Role::Button, name, &focus, page.seg)
            .h(px(26.))
            .px(px(8.))
            .border_color(page.b2)
            .bg(page.card)
            .flex()
            .items_center()
            .text_size(px(12.))
            .text_color(page.tx2)
            .child(name.strip_prefix("Mute ").unwrap_or(name))
            .on_click(cx.listener(move |this, _, _, cx| this.mute_channel(channel, until, cx)))
    });
    let chips: Vec<_> = chips.collect();
    div()
        .px(px(8.))
        .pt(px(6.))
        .pb(px(4.))
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(6.))
        .text_size(px(12.5))
        .text_color(page.mu)
        .child(says)
        .children(chips)
        .into_any_element()
}

fn rings(
    channel: ChannelId,
    on: bool,
    place: Place,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let press = move |this: &mut Workspace, _: &mut Window, cx: &mut Context<Workspace>| {
        this.edit(vec![Op::SetChannelRings { channel, on: !on }], cx);
    };
    let id = format!("{}-rings", place.prefix);
    let switch = kit::switch(id, "Calls ring", on, page, press, cx);
    div()
        .min_h(px(32.))
        .px(px(8.))
        .flex()
        .items_center()
        .justify_between()
        .text_size(px(13.))
        .text_color(page.tx)
        .child("Calls ring")
        .child(switch)
        .into_any_element()
}

/// Each opens where it was said, and can be unpinned here.
fn pins(
    this: &mut Workspace,
    details: &Details,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let fold = (Panel::Chat, "Pins");
    let pins = &details.pins;
    let list = |this: &mut Workspace, cx: &mut Context<Workspace>| {
        if pins.is_empty() {
            let ink = tokens::page(p.mode).mu;
            return line("Messages pinned here stay easy to find.", ink);
        }
        column(listed(this, (fold, FIRST), pins, p, cx, |this, pin, cx| {
            let (id, text) = (pin.id, format!("Unpin {}", pin.text));
            let press = move |this: &mut Workspace, _: &mut Window, cx: &mut Context<Workspace>| {
                this.mark_message(Op::PinMessage { id, on: false }, "Unpinned", cx);
            };
            let off = details.marks.then(|| {
                let id = SharedString::from(format!("chat-details-unpin-{id}"));
                tool(id, text, (Icon::Remove, 13.), p, press, cx).size(px(26.))
            });
            let row = marked(this, pin, ("Pinned", Icon::Pin), p, cx);
            row.children(off).into_any_element()
        }))
    };
    let figure = (!pins.is_empty()).then(|| pins.len().to_string());
    part(this, fold, (figure, None), p, cx, list)
}

fn decisions(
    this: &mut Workspace,
    decisions: &[Marked],
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    if decisions.is_empty() {
        return None;
    }
    let fold = (Panel::Chat, "Decisions");
    let list = |this: &mut Workspace, cx: &mut Context<Workspace>| {
        let row = |this: &mut Workspace, decision: &Marked, cx: &mut Context<Workspace>| {
            let row = marked(this, decision, ("Decision", Icon::Check), p, cx);
            row.into_any_element()
        };
        column(listed(this, (fold, FIRST), decisions, p, cx, row))
    };
    let figure = Some(decisions.len().to_string());
    Some(part(this, fold, (figure, None), p, cx, list))
}

fn marked(
    this: &mut Workspace,
    said: &Marked,
    (kind, sign): (&'static str, Icon),
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let id = said.id;
    let key = SharedString::from(format!("chat-{kind}-{id}").to_lowercase());
    let focus = this.sidebar.keyed(&key, cx);
    let ink = if sign == Icon::Check {
        page.ok_fg
    } else {
        page.mu
    };
    let label = format!("{kind}, {}, {}", said.by, said.text);
    let text = div()
        .line_height(relative(1.45))
        .line_clamp(2)
        .text_ellipsis()
        .text_color(page.tx)
        .child(said.text.clone());
    let by = div()
        .text_size(px(12.))
        .text_color(page.mu)
        .child(said.by.clone());
    pressable(key, Role::Button, label, &focus, page.seg)
        .px(px(7.))
        .py(px(6.))
        .flex()
        .gap(px(10.))
        .text_size(px(13.))
        .child(div().pt(px(2.)).child(ui::icon(sign, 14., ink)))
        .child(div().flex_1().min_w_0().child(text).child(by))
        .on_click(cx.listener(move |this, _, window, cx| {
            this.go_to_message(id, window, cx);
        }))
}

fn tasks(
    this: &mut Workspace,
    tasks: &[Task],
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let fold = (Panel::Chat, "Tasks");
    let may = {
        let model = this.engine.model();
        let open = this.selected;
        (menus::task_projects(&model).iter()).any(|(project, _)| Some(*project) == open)
    };
    let new = may.then(|| {
        let focus = this.sidebar.keyed(&"chat-new-task".into(), cx);
        icon_button("chat-new-task", "New task", Icon::PlusSmall, &focus, p)
            .size(px(28.))
            .on_click(cx.listener(|this, _, window, cx| {
                if this.can_write(cx) && !this.open_new_issue("", None, window, cx) {
                    this.show_toast(
                        "This project is still being set up. Try again in a moment.",
                        cx,
                    );
                }
            }))
            .into_any_element()
    });
    let list = |this: &mut Workspace, cx: &mut Context<Workspace>| {
        if tasks.is_empty() {
            let ink = tokens::page(p.mode).mu;
            return line("Tasks that messages here name or carry.", ink);
        }
        let row = |this: &mut Workspace, task: &Task, cx: &mut Context<Workspace>| {
            task_row(this, task, p, cx)
        };
        column(listed(this, (fold, FIRST), tasks, p, cx, row))
    };
    let figure = match tasks.len() {
        0 => None,
        // The reading stops there.
        LISTED => Some(format!("{LISTED}+")),
        count => Some(count.to_string()),
    };
    part(this, fold, (figure, new), p, cx, list)
}

fn task_row(
    this: &mut Workspace,
    task: &Task,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let page = tokens::page(p.mode);
    let id = task.id;
    let row = SharedString::from(format!("chat-task-{id}"));
    let focus = this.sidebar.keyed(&row, cx);
    let look = task.look.map(|look| {
        let mark = SharedString::from(format!("chat-look-{id}"));
        theme::status_icon_sized(mark, look, 15., cx)
    });
    let label = format!("Open {}, {}", task.key, task.title);
    let title = div().flex_1().min_w_0().truncate();
    let key = div()
        .flex_none()
        .font_family(theme::MONO)
        .text_size(px(11.5))
        .text_color(page.mu);
    pressable(row, Role::Button, label, &focus, page.seg)
        .h(px(32.))
        .px(px(7.))
        .flex()
        .items_center()
        .gap(px(10.))
        .text_size(px(13.))
        .text_color(page.tx)
        .children(look)
        .child(title.child(task.title.clone()))
        .child(key.child(task.key.clone()))
        .on_click(cx.listener(move |this, _, window, cx| this.open_task(id, window, cx)))
        .into_any_element()
}

/// The newest: each opens the viewer, whose arrows go through the others. All of them are one press
/// away.
fn files(
    this: &mut Workspace,
    channel: ChannelId,
    details: &Details,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let fold = (Panel::Chat, "Files");
    let files = &details.files;
    let list = |this: &mut Workspace, cx: &mut Context<Workspace>| {
        let page = tokens::page(p.mode);
        if files.is_empty() {
            return line("Files sent in a message show here.", page.mu);
        }
        let all: Rc<[Item]> = files.iter().map(|file| file.item.clone()).collect();
        let row = |this: &mut Workspace, File { item, line }: &File, cx: &mut Context<_>| {
            let art = tile(this, item, (28., 7.), &page, cx);
            let (open, all) = (item.clone(), Rc::clone(&all));
            let key = SharedString::from(format!("chat-listed-{}", item.id));
            let focus = this.sidebar.keyed(&key, cx);
            let label = format!("Open {}, {line}", item.name);
            let row = pressable(key, Role::Button, label, &focus, page.seg);
            let row = faced(row, art, (item.name.to_string(), line.clone()), &page);
            let row = row.on_click(cx.listener(move |this, _, window, cx| {
                this.preview_among(&open, From::Chat(all.to_vec()), window, cx);
            }));
            file_keys(row, item, cx).into_any_element()
        };
        let rows: Vec<_> = files.iter().map(|file| row(this, file, cx)).collect();
        let rows = Scroller::new("chat-files", Role::List, "Files", page.soft)
            .most(px(FILES_HEIGHT))
            .children(rows);
        let name = format!("View all ({})", details.all_files);
        let view = quiet_button(this, "chat-files-view", name, None, p, cx);
        let view = view.on_click(cx.listener(move |this, _, window, cx| {
            this.open_files(channel, window, cx);
        }));
        column([
            rows.into_any_element(),
            div().flex().child(view).into_any_element(),
        ])
    };
    let figure = (details.all_files > 0).then(|| details.all_files.to_string());
    part(this, fold, (figure, None), p, cx, list)
}

fn people(
    this: &mut Workspace,
    channel: ChannelId,
    details: &Details,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let fold = (Panel::Chat, "People");
    let people = &details.people;
    let add = details.may.add.then(|| {
        let focus = this.sidebar.keyed(&"chat-add-people".into(), cx);
        icon_button("chat-add-people", "Add people", Icon::UserPlus, &focus, p)
            .size(px(28.))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.add_people(channel, window, cx);
            }))
            .into_any_element()
    });
    let list = |this: &mut Workspace, cx: &mut Context<Workspace>| {
        let row = |this: &mut Workspace, person: &Person, cx: &mut Context<Workspace>| {
            member(this, channel, person, beside(p), p, cx)
        };
        let rows = listed(this, (fold, PEOPLE), people, p, cx, row);
        let ground = tokens::page(p.mode).soft;
        Scroller::new("chat-people", Role::List, "People", ground)
            .most(px(PEOPLE_HEIGHT))
            .children(rows)
            .into_any_element()
    };
    let figure = Some(people.len().to_string());
    part(this, fold, (figure, add), p, cx, list)
}

/// A press writes to them; what else can be done about them is in the menu.
pub(super) fn member(
    this: &mut Workspace,
    channel: ChannelId,
    person: &Person,
    place: Place,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let page = tokens::page(p.mode);
    let user = person.user;
    let (name, about) = (person.who.name.clone(), person.line.clone());
    let prefix = place.prefix;
    let id = SharedString::from(format!("{prefix}-person-{user}"));
    let row = if person.writes {
        let focus = this.sidebar.keyed(&id, cx);
        let label = format!("Message {name}, {about}");
        let row = pressable(id, Role::Button, label, &focus, page.seg);
        row.on_click(cx.listener(move |this, _, window, cx| {
            this.message_person(user, window, cx);
        }))
    } else {
        let row = div().id(id).role(Role::Label);
        row.aria_label(format!("{name}, {about}"))
            .border_1()
            .border_color(transparent_black())
    };
    let tip = SharedString::from(about.clone());
    let menu = move |this: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>| {
        this.open_talker_menu(user, channel, window, cx);
    };
    let more = format!("What to do about {name}");
    let face = person.who.face_on(28., place.ground, p);
    faced(row, face, (name, about), &page)
        .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
        .when(person.menu, |row| {
            let id = SharedString::from(format!("{prefix}-more-{user}"));
            row.on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    menu(this, window, cx);
                }),
            )
            .child(tool(id, more, (Icon::More, 14.), p, menu, cx).size(px(26.)))
        })
        .into_any_element()
}

fn banned(
    this: &mut Workspace,
    channel: ChannelId,
    banned: &[Banned],
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    if banned.is_empty() {
        return None;
    }
    let list = |_: &mut Workspace, cx: &mut Context<Workspace>| {
        column(banned_rows(channel, banned, beside(p), p, cx))
    };
    let figure = Some(banned.len().to_string());
    let fold = (Panel::Chat, "Banned");
    Some(part(this, fold, (figure, None), p, cx, list))
}

/// Who is kept out, and the way to let them back in.
pub(super) fn banned_rows(
    channel: ChannelId,
    banned: &[Banned],
    place: Place,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Vec<AnyElement> {
    let page = tokens::page(p.mode);
    let prefix = place.prefix;
    let rows = banned.iter().map(|ban| {
        let user = ban.user;
        let name = ban.who.name.clone();
        let lift = move |this: &mut Workspace, _: &mut Window, cx: &mut Context<Workspace>| {
            this.lift(Step::BanFromChannel(channel), user, cx);
        };
        let id = SharedString::from(format!("{prefix}-lift-{user}"));
        let lift = kit::button(id, format!("Lift the ban of {name}"), &page, lift, cx);
        let row = div().id(SharedString::from(format!("{prefix}-ban-{user}")));
        let face = ban.who.face_on(28., place.ground, p);
        faced(row, face, (name, ban.line.clone()), &page)
            .child(lift.child("Lift"))
            .into_any_element()
    });
    rows.collect()
}
