//! What stands beside the conversation: a thread, or the channel's details
//! (`Inbox.dc.html:200-231`).
use std::rc::Rc;

use domain::{ChannelId, ChannelKind, IssueId, MessageId, UserId};
use gpui_kit::{
    AnyElement, BoxShadow, Div, FontWeight, MouseButton, Rgba, Role, SharedString, Stateful,
    Window, component::tooltip::Tooltip, div, prelude::*, relative, transparent_black,
};
use protocol::Op;

use super::{
    Room, Side, Who, Workspace, channel_label, channel_title,
    menus::{Kind, heard_name},
    message, talk, tool, who,
};
use crate::{
    icons::Icon,
    motion,
    scale::px,
    spots,
    theme::{self, Palette, StatusLook},
    ui::{
        self,
        tokens::{self, PageColors},
    },
    views::{
        confirm::{self, Question},
        files::{From, Item, file_keys, tile},
        people::{forms::Step, kit},
        planning::{date_text, day_at, issue_key, today},
        status,
    },
};

pub(super) const WIDTH: f32 = 340.;
/// Most tasks and files listed.
const LISTED: usize = 20;

/// A pinned message or a decision.
struct Kept {
    id: MessageId,
    decided: bool,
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

/// A channel's details, read once for each state of the model.
pub(super) struct Details {
    title: String,
    topic: String,
    made: String,
    kind: ChannelKind,
    /// What is heard of it, for someone in it.
    heard: Option<String>,
    /// Whether calls into it ring here, where it can have some.
    rings: Option<bool>,
    kept: Vec<Kept>,
    tasks: Vec<Task>,
    files: Vec<File>,
    people: Vec<Person>,
    banned: Vec<Banned>,
    manages: bool,
    adds: bool,
    leaves: bool,
}

fn date(ms: i64) -> String {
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

fn read(this: &Workspace, channel: ChannelId) -> Option<Details> {
    let slots = &this.chat.as_ref()?.slots;
    let model = this.engine.model();
    let (row, room, actor) = (
        model.channel(channel)?,
        model.room(channel)?,
        model.actor(None)?,
    );
    let me = model.me();
    let kept = model.marked_messages(channel).into_iter();
    let kept = kept.map(|message| Kept {
        id: message.id,
        decided: message.decided.is_some(),
        text: message::summary(&model, message),
        by: format!(
            "{} · {}",
            who(&model, slots, message.author).first(),
            date(message.created_ms)
        ),
    });
    let files = model.channel_files(channel).into_iter().take(LISTED);
    let files = files.map(|(message, file)| File {
        item: Item::said(file, message.id, message.author, Some(message.created_ms)),
        line: format!(
            "{} · {}",
            who(&model, slots, message.author).first(),
            date(message.created_ms)
        ),
    });
    let managers = model.channel_managers(channel);
    let mut people: Vec<Person> = model
        .channel_members(channel)
        .into_iter()
        .map(|user| {
            let member = model.member(user);
            let job = member.map_or("", |m| m.title.as_str());
            let here = if user == me {
                "You".to_owned()
            } else {
                status::line(&model.status(user))
            };
            let here = if Some(user) == row.creator || managers.contains(&user) {
                format!("{here} · Moderator")
            } else {
                here
            };
            Person {
                user,
                who: who(&model, slots, user),
                line: if job.is_empty() {
                    here
                } else {
                    format!("{job} · {here}")
                },
                menu: user != me && row.kind != ChannelKind::Direct,
                writes: user != me
                    && (model.channel(domain::direct_channel(me, user)).is_some()
                        || member.is_some_and(|m| domain::can_open_direct(&actor, user, m.status))),
            }
        })
        .collect();
    people.sort_by(|a, b| (a.user != me, &a.who.name).cmp(&(b.user != me, &b.who.name)));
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
    Some(Details {
        title: channel_title(&model, row),
        topic: row.topic.clone(),
        made,
        kind: row.kind,
        heard: room.member.then(|| heard_name(&model, channel)),
        rings: (model.voice_offered() && model.has_calls(channel))
            .then(|| model.channel_rings(channel)),
        kept: kept.collect(),
        tasks: tasks(&model, channel),
        files: files.collect(),
        people,
        banned: banned.collect(),
        manages: domain::can_manage_channel(&actor, room, row.creator),
        adds: domain::can_add_people(&actor, room),
        leaves: room.member && domain::can_remove_from_channel(&actor, room, row.creator, me),
    })
}

/// The box beside the conversation: over it where there is no room, and the whole page in the
/// narrowest window.
fn frame(
    id: &'static str,
    label: &'static str,
    room: Room,
    inside: Div,
    p: &Palette,
) -> AnyElement {
    let page = tokens::page(p.mode);
    let panel = div()
        .id(id)
        .debug_selector(move || id.to_owned())
        .role(Role::Complementary)
        .aria_label(label)
        .h_full()
        .flex()
        .flex_col()
        .child(inside.flex_1().min_h_0().flex().flex_col());
    if !room.floats {
        return panel
            .w(px(WIDTH))
            .flex_none()
            .border_l_1()
            .border_color(page.b1)
            .into_any_element();
    }
    let ground = div().bg(tokens::page(p.mode).bg);
    let ground = ground.absolute().inset_0();
    let panel = panel.relative().occlude();
    let place = div().absolute().top_0().bottom_0().right_0();
    if room.single {
        return place
            .left_0()
            .child(ground)
            .child(panel.w_full())
            .into_any_element();
    }
    let shadow = BoxShadow::new(px(-12.), px(0.), page.sheet_sh.into()).blur_radius(px(32.));
    let panel = div()
        .relative()
        .h_full()
        .w(px(WIDTH))
        .border_l_1()
        .border_color(page.b2)
        .shadow(vec![shadow])
        .child(ground)
        .child(panel.w_full());
    place.child(motion::sheet_in(id, panel)).into_any_element()
}

fn header(
    title: &'static str,
    line: String,
    press: impl kit::Press,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Div {
    let page = tokens::page(p.mode);
    div()
        .flex_none()
        .h(px(68.))
        .pl(px(16.))
        .pr(px(12.))
        .flex()
        .items_center()
        .gap(px(8.))
        .border_b_1()
        .border_color(page.b1)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(
                    div()
                        .id("chat-side-title")
                        .role(Role::Heading)
                        .aria_label(title)
                        .text_size(px(15.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(page.tx)
                        .child(title),
                )
                .child(
                    div()
                        .truncate()
                        .text_size(px(12.5))
                        .text_color(page.mu)
                        .child(line),
                ),
        )
        .child(
            tool(
                "chat-side-close",
                format!("Close {}", title.to_lowercase()),
                (Icon::Remove, 16.),
                p,
                press,
                cx,
            )
            .size(px(32.)),
        )
}

/// The channel's name as the side's second line.
fn place_line(this: &Workspace, channel: ChannelId) -> Option<String> {
    let model = this.engine.model();
    let row = model.channel(channel)?;
    Some(channel_label(&model, row))
}

/// The thread under `first`, with its own composer.
pub(super) fn thread(
    this: &mut Workspace,
    channel: ChannelId,
    first: MessageId,
    room: Room,
    p: &Palette,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    this.engine.model().message(first)?;
    let line = place_line(this, channel)?;
    let head = header("Thread", line, Workspace::close_answers, p, cx);
    let log = talk::log(this, Side::Thread, p, cx)?;
    let typing = talk::typing(this, Side::Thread, p);
    let composer = this.writing(Side::Thread, true, p, window, cx);
    let inside = div()
        .child(head)
        .child(log)
        .child(typing)
        .children(composer);
    Some(frame("chat-thread", "Thread", room, inside, p))
}

pub(super) fn details(
    this: &mut Workspace,
    channel: ChannelId,
    room: Room,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    let version = this.engine.watch().borrow().version;
    let chat = this.chat.as_ref()?;
    let known = chat
        .aside
        .as_ref()
        .filter(|known| (known.0, known.1) == (version, channel));
    let details = if let Some((_, _, details)) = known {
        Rc::clone(details)
    } else {
        let details = Rc::new(read(this, channel)?);
        if let Some(chat) = &mut this.chat {
            chat.aside = Some((version, channel, Rc::clone(&details)));
        }
        details
    };
    let line = place_line(this, channel)?;
    let head = header("Details", line, Workspace::toggle_details, p, cx);
    let parts = [
        about(channel, &details, p, cx),
        (details.heard.as_ref()).map(|now| heard(channel, now, details.rings, p, cx)),
        kept(&details, p, cx),
        mentioned_tasks(&details, p, cx),
        files(this, &details, p, cx),
        Some(people(channel, &details, p, cx)),
        banned(channel, &details, p, cx),
        ending(channel, &details, p, cx),
    ];
    let body = div()
        .id("chat-details-body")
        .debug_selector(|| "chat-details-body".to_owned())
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .p(px(16.))
        .flex()
        .flex_col()
        .gap(px(22.))
        .children(parts.into_iter().flatten());
    let inside = div().child(head).child(body);
    Some(frame("chat-details-pane", "Details", room, inside, p))
}

fn section(title: impl Into<SharedString>, page: &PageColors) -> Div {
    let title = title.into();
    div().flex_none().flex().flex_col().gap(px(8.)).child(
        div()
            .id(title.clone())
            .role(Role::Heading)
            .aria_label(title.clone())
            .text_size(px(13.))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(page.tx)
            .child(title),
    )
}

fn about(
    channel: ChannelId,
    details: &Details,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Option<Div> {
    if details.kind == ChannelKind::Direct {
        return None;
    }
    let who_reads = match details.kind {
        ChannelKind::Public => "Everyone but guests can read this channel.",
        ChannelKind::Private => "Only its people can find and read this channel.",
        ChannelKind::Client | ChannelKind::Direct => {
            "A client reads this channel. Keep internal talk out of it."
        }
    };
    Some({
        let page = tokens::page(p.mode);
        let line = |text: String, ink: Rgba| {
            div()
                .text_size(px(12.5))
                .line_height(relative(1.5))
                .text_color(ink)
                .child(text)
        };
        let edit = move |this: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>| {
            this.edit_channel(channel, window, cx);
        };
        let client = details.kind == ChannelKind::Client;
        section("About", &page)
            .relative()
            .when(details.manages, |part| {
                part.child(
                    div().absolute().right_0().top(px(-5.)).child(
                        tool(
                            "chat-edit-channel",
                            "Change the name and topic",
                            (Icon::Edit, 14.),
                            p,
                            edit,
                            cx,
                        )
                        .size(px(26.)),
                    ),
                )
            })
            .when(!details.topic.is_empty(), |part| {
                part.child(
                    div()
                        .text_size(px(13.))
                        .line_height(relative(1.5))
                        .text_color(page.tx)
                        .child(details.topic.clone()),
                )
            })
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(line(
                        who_reads.to_owned(),
                        if client { page.warn_fg } else { page.mu },
                    ))
                    .child(line(details.made.clone(), page.mu)),
            )
    })
}

fn heard(
    channel: ChannelId,
    now: &str,
    rings: Option<bool>,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Div {
    let page = tokens::page(p.mode);
    let rings = rings.map(|on| {
        let press = move |this: &mut Workspace, _: &mut Window, cx: &mut Context<Workspace>| {
            this.edit(vec![Op::SetChannelRings { channel, on: !on }], cx);
        };
        div()
            .pt(px(10.))
            .flex()
            .items_center()
            .justify_between()
            .text_size(px(13.))
            .child("Calls ring")
            .child(kit::switch(
                "chat-rings",
                "Calls ring",
                on,
                &page,
                press,
                cx,
            ))
    });
    let press = |this: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>| {
        this.open_chat_menu(Kind::Notify, None, window, cx);
    };
    section("Notifications", &page)
        .child(
            kit::select(
                "chat-notify-about",
                "Notify me about",
                now.to_owned(),
                &page,
                press,
                cx,
            )
            .w_full(),
        )
        .children(rings)
}

fn kept(details: &Details, p: &Palette, cx: &mut Context<Workspace>) -> Option<Div> {
    if details.kept.is_empty() {
        return None;
    }
    Some({
        let page = tokens::page(p.mode);
        let cards = details.kept.iter().map(|kept| {
            let id = kept.id;
            let (kind, ink) = if kept.decided {
                ("Decision", page.ok_fg)
            } else {
                ("Pinned", page.mu)
            };
            let shadow = ui::hovered(p);
            div()
                .id(SharedString::from(format!("chat-kept-{id}")))
                .debug_selector(|| "chat-kept".to_owned())
                .role(Role::Button)
                .aria_label(format!("{kind}, {}, {}", kept.by, kept.text))
                .tab_index(0)
                .px(px(12.))
                .py(px(10.))
                .rounded(px(11.))
                .border_1()
                .border_color(page.b1)
                .bg(page.card)
                .flex()
                .flex_col()
                .gap(px(4.))
                .cursor_pointer()
                .hover(move |card| card.border_color(page.b4).shadow(shadow))
                .focus_visible(|card| card.border_color(tokens::FOCUS_RING))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.go_to_message(id, window, cx);
                }))
                .child(
                    div()
                        .text_size(px(12.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(ink)
                        .child(kind),
                )
                .child(
                    div()
                        .text_size(px(13.))
                        .line_height(relative(1.5))
                        .line_clamp(2)
                        .text_ellipsis()
                        .text_color(page.tx)
                        .child(kept.text.clone()),
                )
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(page.mu)
                        .child(kept.by.clone()),
                )
        });
        let cards: Vec<_> = cards.collect();
        section("Pinned and decided", &page).children(cards)
    })
}

/// A row that reaches 8 px past the section at both sides, as its hover does.
fn row(id: SharedString, label: String, tall: f32, page: &PageColors) -> Stateful<Div> {
    let hov = page.hov;
    div()
        .id(id)
        .role(Role::Button)
        .aria_label(label)
        .tab_index(0)
        .mx(px(-8.))
        .px(px(7.))
        .min_h(px(tall))
        .rounded(px(9.))
        .border_1()
        .border_color(transparent_black())
        .flex()
        .items_center()
        .gap(px(10.))
        .text_size(px(13.))
        .text_color(page.tx)
        .cursor_pointer()
        .hover(move |row| row.bg(hov))
        .focus_visible(|row| row.border_color(tokens::FOCUS_RING))
}

fn two_lines(name: impl IntoElement, line: String, page: &PageColors) -> Div {
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .line_height(relative(1.4))
        .child(div().truncate().child(name))
        .child(
            div()
                .truncate()
                .text_size(px(12.))
                .text_color(page.mu)
                .child(line),
        )
}

fn mentioned_tasks(details: &Details, p: &Palette, cx: &mut Context<Workspace>) -> Option<Div> {
    if details.tasks.is_empty() {
        return None;
    }
    Some({
        let page = tokens::page(p.mode);
        let mut list = div();
        for task in &details.tasks {
            let id = task.id;
            let look = task.look.map(|look| {
                theme::status_icon_sized(
                    SharedString::from(format!("chat-look-{id}")),
                    look,
                    15.,
                    cx,
                )
            });
            list = list.child(
                row(
                    format!("chat-task-{id}").into(),
                    format!("Open {}, {}", task.key, task.title),
                    36.,
                    &page,
                )
                .debug_selector(|| "chat-task".to_owned())
                .on_click(cx.listener(move |this, _, window, cx| this.open_task(id, window, cx)))
                .children(look)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(task.title.clone()),
                )
                .child(
                    div()
                        .flex_none()
                        .font_family(theme::MONO)
                        .text_size(px(11.5))
                        .text_color(page.mu)
                        .child(task.key.clone()),
                ),
            );
        }
        section("Tasks mentioned here", &page).child(list)
    })
}

fn files(
    this: &mut Workspace,
    details: &Details,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Option<Div> {
    if details.files.is_empty() {
        return None;
    }
    let page = tokens::page(p.mode);
    let all: Rc<[Item]> = details.files.iter().map(|file| file.item.clone()).collect();
    let rows = details.files.iter().map(|File { item, line }| {
        let art = tile(this, item, (30., 8.), &page, cx);
        let (open, all) = (item.clone(), Rc::clone(&all));
        let row = row(
            format!("chat-listed-{}", item.id).into(),
            format!("Open {}, {line}", item.name),
            44.,
            &page,
        )
        .on_click(cx.listener(move |this, _, window, cx| {
            this.preview_among(&open, From::Chat(all.to_vec()), window, cx);
        }))
        .child(spots::spot(None))
        .child(art)
        .child(two_lines(item.name.clone(), line.clone(), &page));
        file_keys(row, item, cx)
    });
    let rows: Vec<_> = rows.collect();
    Some(section("Files", &page).child(div().children(rows)))
}

fn people(channel: ChannelId, details: &Details, p: &Palette, cx: &mut Context<Workspace>) -> Div {
    let title = match (details.kind, details.people.len()) {
        (ChannelKind::Direct, _) => "People".to_owned(),
        (_, 1) => "1 member".to_owned(),
        (_, count) => format!("{count} members"),
    };
    let page = tokens::page(p.mode);
    let rows = details.people.iter().map(|person| {
        let user = person.user;
        let name = person.who.name.clone();
        let label = if person.writes {
            format!("Message {name}, {}", person.line)
        } else {
            format!("{name}, {}", person.line)
        };
        let face = person.who.face_on(28., page.bg, p);
        let tip = SharedString::from(person.line.clone());
        let more = format!("What to do about {name}");
        let writes = person.writes;
        let menu = move |this: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>| {
            this.open_talker_menu(user, channel, window, cx);
        };
        row(format!("chat-person-{user}").into(), label, 44., &page)
            .debug_selector(|| "chat-person".to_owned())
            .when(!writes, Styled::cursor_default)
            .on_click(cx.listener(move |this, _, window, cx| {
                if writes {
                    this.message_person(user, window, cx);
                }
            }))
            .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
            .child(face)
            .child(two_lines(name, person.line.clone(), &page))
            .when(person.menu, |row| {
                let id = SharedString::from(format!("chat-more-{user}"));
                row.on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        menu(this, window, cx);
                    }),
                )
                .child(tool(id, more, (Icon::More, 14.), p, menu, cx).size(px(26.)))
            })
    });
    let rows: Vec<_> = rows.collect();
    let add = move |this: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>| {
        this.add_people(channel, window, cx);
    };
    section(title, &page)
        .relative()
        .when(details.adds, |part| {
            part.child(
                div().absolute().right_0().top(px(-5.)).child(
                    tool(
                        "chat-add-people",
                        "Add people",
                        (Icon::PlusThin, 14.),
                        p,
                        add,
                        cx,
                    )
                    .size(px(26.)),
                ),
            )
        })
        .child(div().children(rows))
}

/// Who is kept out, and the way to let them back in.
fn banned(
    channel: ChannelId,
    details: &Details,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Option<Div> {
    if details.banned.is_empty() {
        return None;
    }
    let page = tokens::page(p.mode);
    let rows = details.banned.iter().map(|ban| {
        let user = ban.user;
        let name = ban.who.name.clone();
        let lift = move |this: &mut Workspace, _: &mut Window, cx: &mut Context<Workspace>| {
            this.lift(Step::BanFromChannel(channel), user, cx);
        };
        div()
            .min_h(px(44.))
            .flex()
            .items_center()
            .gap(px(10.))
            .text_size(px(13.))
            .text_color(page.tx)
            .child(ban.who.face_on(28., page.bg, p))
            .child(two_lines(name.clone(), ban.line.clone(), &page))
            .child(
                kit::button(
                    SharedString::from(format!("chat-lift-{user}")),
                    format!("Lift the ban of {name}"),
                    &page,
                    lift,
                    cx,
                )
                .child("Lift"),
            )
    });
    let rows: Vec<_> = rows.collect();
    Some(section("Banned", &page).children(rows))
}

/// Leaving and archiving.
fn ending(
    channel: ChannelId,
    details: &Details,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Option<Div> {
    if !details.leaves && !details.manages {
        return None;
    }
    let name = details.title.clone();
    Some({
        let page = tokens::page(p.mode);
        let leave =
            move |this: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>| {
                this.ask_to_leave(channel, window, cx);
            };
        let archive = move |this: &mut Workspace, window: &mut Window, cx: &mut Context<_>| {
            this.ask_to_archive(channel, window, cx);
        };
        div()
            .flex_none()
            .pt(px(16.))
            .border_t_1()
            .border_color(page.b1)
            .flex()
            .flex_wrap()
            .gap(px(8.))
            .when(details.leaves, |row| {
                row.child(
                    kit::button("chat-leave", format!("Leave {name}"), &page, leave, cx)
                        .text_color(page.tx)
                        .child("Leave channel"),
                )
            })
            .when(details.manages, |row| {
                row.child(
                    kit::button(
                        "chat-archive",
                        format!("Archive {name}"),
                        &page,
                        archive,
                        cx,
                    )
                    .text_color(page.bad_fg)
                    .child("Archive channel"),
                )
            })
    })
}

impl Workspace {
    fn ask_to_leave(&mut self, channel: ChannelId, window: &mut Window, cx: &mut Context<Self>) {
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
        let yes = move |this: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
            let op = Op::SetChannelMember {
                channel,
                user,
                on: false,
            };
            // No Undo: out of a private channel, one cannot let oneself back in.
            if this.send(vec![op], cx) {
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
        let yes = move |this: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
            let op = Op::UpdateChannel {
                id: channel,
                name: None,
                topic: None,
                archived: Some(true),
            };
            if let Some(step) = this.edit(vec![op], cx) {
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
