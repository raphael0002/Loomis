//! The Inbox's right side: the chosen notification's task as a conversation, its comments and
//! status and assignee changes in time order, and its details in an aside
//! (`Inbox.dc.html:79-165`).
use domain::{Day, IssueId, NotificationId, Priority, UserId, logged_text};
use gpui_kit::{
    AnyElement, BoxShadow, Div, Entity, FocusHandle, Focusable, FontWeight, HighlightStyle, Rgba,
    Role, SharedString, Stateful, StyledText, Toggled, Window,
    component::{
        Disableable,
        button::{Button, ButtonVariants},
        input::{Input, InputState},
        tooltip::Tooltip,
    },
    div,
    prelude::*,
    relative, transparent_black,
};
use protocol::{ActivityField, ActivityRow, CommentRow};

use super::{
    Workspace,
    panel::priority_label,
    planning::{chat_clock_at, date_text, day_at, day_heading, today},
    project_header::avatar_slots,
};
use crate::{
    components::priority,
    icons::Icon,
    motion,
    scale::px,
    theme::{self, StatusLook},
    ui::{self, tokens},
};

/// Someone in the conversation, in their join-order avatar colours.
#[derive(Clone, PartialEq, Eq)]
struct Person {
    name: String,
    slot: Option<usize>,
}

/// One message: who said it, when, and where it sits in a run of messages by the same person.
struct Said {
    id: String,
    author: UserId,
    mine: bool,
    who: Person,
    time: String,
    body: String,
    /// The first of its run: shows the name and time, a little apart from the one above.
    first: bool,
    /// The last of its run: shows the avatar.
    last: bool,
}

/// One line of the conversation.
enum Line {
    Day(String),
    Event {
        icon: Icon,
        colour: Rgba,
        text: String,
        time: String,
    },
    Said(Said),
}

impl Line {
    const fn author(&self) -> Option<UserId> {
        match self {
            Self::Said(said) => Some(said.author),
            Self::Day(_) | Self::Event { .. } => None,
        }
    }
}

/// The chosen task as the right side shows it.
pub(super) struct Conversation {
    key: String,
    title: String,
    project: String,
    colour: Rgba,
    look: Option<StatusLook>,
    status: String,
    assignee: Option<Person>,
    due: Option<Day>,
    priority: Priority,
    logged: u32,
    people: Vec<Person>,
    lines: Vec<Line>,
    /// Whether the thread has loaded: until then the log stays empty rather than say so.
    loaded: bool,
}

/// Something that happened on the task, in time order.
enum Happened<'a> {
    Comment(&'a CommentRow),
    Change(&'a ActivityRow),
}

impl Happened<'_> {
    const fn at(&self) -> i64 {
        match self {
            Self::Comment(comment) => comment.created_ms,
            Self::Change(row) => row.at_ms,
        }
    }
}

fn first_name(name: &str) -> &str {
    name.split_whitespace().next().unwrap_or(name)
}

/// Reads `issue`'s conversation from `model`; `None` while the issue is unknown here.
pub(super) fn read(model: &client::Model, issue: IssueId, accent: Rgba) -> Option<Conversation> {
    let row = model.issue(issue)?;
    let project = model.project(row.project);
    let state = model.states().find(|s| s.id == row.state);
    let slots = avatar_slots(model);
    let me = model.me();
    let person = |user: UserId| Person {
        name: model
            .member(user)
            .map_or_else(|| "Former member".to_owned(), |m| m.name.clone()),
        slot: slots.get(&user).copied(),
    };
    let comments: Vec<&CommentRow> = model
        .comments(issue)
        .into_iter()
        .filter(|comment| !comment.archived)
        .collect();
    let mut happened: Vec<Happened> = comments.iter().map(|c| Happened::Comment(c)).collect();
    if let Some(history) = model.history(issue) {
        happened.extend(
            history
                .activity
                .iter()
                .filter(|row| matches!(row.field, ActivityField::State | ActivityField::Assignee))
                .map(Happened::Change),
        );
    }
    happened.sort_by_key(Happened::at);
    let today = today();
    let mut lines = Vec::with_capacity(happened.len() + 2);
    let mut day = None;
    for event in happened {
        // A message still on its way has no server time yet: it is today's, just now.
        let sending = event.at() == i64::MAX;
        let at = if sending { today } else { day_at(event.at()) };
        if day != Some(at) {
            day = Some(at);
            lines.push(Line::Day(day_heading(at, today)));
        }
        let time = if sending {
            "Just now".to_owned()
        } else {
            chat_clock_at(event.at())
        };
        lines.extend(match event {
            Happened::Comment(comment) => Some(Line::Said(Said {
                id: comment.id.to_string(),
                author: comment.author,
                mine: comment.author == me,
                who: person(comment.author),
                time,
                body: comment.body_md.clone(),
                first: false,
                last: false,
            })),
            Happened::Change(row) => change(model, row, me, time),
        });
    }
    let authors: Vec<Option<UserId>> = lines.iter().map(Line::author).collect();
    for (at, line) in lines.iter_mut().enumerate() {
        if let Line::Said(said) = line {
            let before = at.checked_sub(1).and_then(|i| authors.get(i)).copied();
            said.first = before.flatten() != Some(said.author);
            said.last = authors.get(at + 1).copied().flatten() != Some(said.author);
        }
    }
    let assignee = row.assignee.map(person);
    let mut people: Vec<Person> = Vec::new();
    for who in comments
        .iter()
        .map(|comment| person(comment.author))
        .chain(assignee.clone())
    {
        if !people.contains(&who) {
            people.push(who);
        }
    }
    Some(Conversation {
        key: format!("{}-{}", project.map_or("", |p| p.key.as_str()), row.number),
        title: row.title.clone(),
        project: project.map_or_else(String::new, |p| p.name.clone()),
        colour: theme::hex(project.map_or("", |p| p.color.as_str()), accent),
        look: state.map(StatusLook::of),
        status: state.map_or_else(|| "No status".to_owned(), |s| s.name.clone()),
        assignee,
        due: row.due,
        priority: row.priority,
        logged: row.logged_minutes,
        people,
        lines,
        loaded: model.history(issue).is_some(),
    })
}

/// A status or assignee change as the conversation tells it (`Inbox.dc.html:100-106`).
fn change(model: &client::Model, row: &ActivityRow, me: UserId, time: String) -> Option<Line> {
    let name = |user: Option<&str>| {
        user.and_then(|id| id.parse().ok())
            .and_then(|user| model.member(user))
            .map(|m| m.name.clone())
    };
    let actor = row
        .actor
        .and_then(|user| model.member(user))
        .map_or("An integration", |m| first_name(&m.name))
        .to_owned();
    let (icon, colour, text) = match row.field {
        ActivityField::State => {
            let state = model
                .states()
                .find(|s| Some(s.id.to_string().as_str()) == row.new.as_deref())?;
            (
                Icon::EventStatus,
                tokens::EVENT_STATUS,
                format!("Status changed to {}", state.name),
            )
        }
        ActivityField::Assignee => {
            let to_me = row.new.as_deref() == Some(me.to_string().as_str());
            let text = match row.new.as_deref() {
                None => format!("{actor} unassigned this task"),
                Some(_) if to_me => format!("{actor} assigned this task to you"),
                Some(to) => {
                    let to = name(Some(to)).unwrap_or_else(|| "a former member".to_owned());
                    format!("{actor} assigned this task to {to}")
                }
            };
            (Icon::EventAssign, tokens::KIND_ASSIGNED, text)
        }
        _ => return None,
    };
    Some(Line::Event {
        icon,
        colour,
        text,
        time,
    })
}

/// The conversation pane: the task's header, its messages, then `composer` (`Inbox.dc.html:79-138`).
pub(super) fn pane(
    conversation: &Conversation,
    notification: NotificationId,
    details: (bool, &FocusHandle),
    open: &FocusHandle,
    composer: Div,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let lines: Vec<AnyElement> = if !conversation.loaded {
        Vec::new()
    } else if conversation.lines.is_empty() {
        vec![
            div()
                .py(px(40.))
                .flex()
                .justify_center()
                .text_size(px(13.))
                .text_color(page.mu)
                .child("No messages yet.")
                .into_any_element(),
        ]
    } else {
        conversation
            .lines
            .iter()
            .map(|line| line_element(line, &page, p))
            .collect()
    };
    div()
        .id("inbox-conversation")
        .role(Role::Group)
        .aria_label(format!(
            "Conversation, {} {}",
            conversation.key, conversation.title
        ))
        .flex_grow(999.)
        .flex_shrink(1.)
        .flex_basis(px(420.))
        .min_w_0()
        .h_full()
        .flex()
        .flex_col()
        .child(header(conversation, notification, details, open, p, cx))
        .child(
            div()
                .id("inbox-log")
                .role(Role::Log)
                .aria_label("Messages")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .pt(px(16.))
                .px(px(24.))
                .pb(px(8.))
                .flex()
                .flex_col()
                .gap(px(3.))
                .children(lines),
        )
        .child(composer)
}

/// Status, the task and its project, the Details toggle and Open task (`Inbox.dc.html:80-90`).
fn header(
    conversation: &Conversation,
    notification: NotificationId,
    (details, toggle): (bool, &FocusHandle),
    open: &FocusHandle,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Div {
    let page = tokens::page(p.mode);
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_x(px(12.))
        .gap_y(px(10.))
        .min_h(px(64.))
        .px(px(20.))
        .py(px(12.))
        .border_b_1()
        .border_color(page.b1)
        .when_some(conversation.look, |row, look| {
            row.child(theme::status_icon_sized("inbox-status", look, 18., cx))
        })
        .child(title(conversation, &page))
        .child(
            div()
                .id("inbox-details")
                .debug_selector(|| "inbox-details".to_owned())
                .role(Role::Button)
                .aria_label("Task details")
                .aria_toggled(Toggled::from(details))
                .track_focus(toggle)
                .size(px(32.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(9.))
                .border_1()
                .border_color(page.b2)
                .bg(if details { page.seg } else { page.card })
                .cursor_pointer()
                .hover(move |button| button.bg(page.hov))
                .focus_visible(|button| button.border_color(tokens::FOCUS_RING))
                .tooltip(|window, cx| Tooltip::new("Task details").build(window, cx))
                .on_click(cx.listener(|this, _, _, cx| this.toggle_inbox_details(cx)))
                .child(ui::icon(Icon::TaskDetails, 15., page.tx2)),
        )
        .child(
            div()
                .id("inbox-open")
                .role(Role::Button)
                .aria_label("Open task, Enter")
                .track_focus(open)
                .h(px(32.))
                .px(px(12.))
                .flex()
                .items_center()
                .rounded(px(9.))
                .border_1()
                .border_color(transparent_black())
                .bg(page.pri)
                .text_color(page.onpri)
                .text_size(px(12.5))
                .font_weight(FontWeight::MEDIUM)
                .cursor_pointer()
                .focus_visible(|button| button.border_color(tokens::FOCUS_RING))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.open_notification(notification, window, cx);
                }))
                .child("Open task"),
        )
}

/// The key and title, and the project and status under them.
fn title(conversation: &Conversation, page: &tokens::PageColors) -> Div {
    div()
        .flex_1()
        .min_w(px(200.))
        .flex()
        .flex_col()
        .gap(px(2.))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .min_w_0()
                .child(
                    div()
                        .flex_none()
                        .font_family(theme::MONO)
                        .text_size(px(12.))
                        .text_color(page.mu)
                        .child(conversation.key.clone()),
                )
                .child(
                    div()
                        .id("inbox-task")
                        .role(Role::Heading)
                        .aria_label(conversation.title.clone())
                        .min_w_0()
                        .truncate()
                        .text_size(px(15.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(page.tx)
                        .child(conversation.title.clone()),
                ),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .text_size(px(12.5))
                .text_color(page.mu)
                .child(div().size(px(7.)).rounded_full().bg(conversation.colour))
                .child(format!(
                    "{} · {}",
                    conversation.project, conversation.status
                )),
        )
}

fn line_element(line: &Line, page: &tokens::PageColors, p: &theme::Palette) -> AnyElement {
    match line {
        Line::Day(label) => {
            let rule = || div().flex_1().h(px(1.)).bg(page.b1);
            div()
                .mt(px(14.))
                .mb(px(8.))
                .flex()
                .items_center()
                .gap(px(12.))
                .text_size(px(12.))
                .text_color(page.mu)
                .child(rule())
                .child(label.clone())
                .child(rule())
                .into_any_element()
        }
        Line::Event {
            icon,
            colour,
            text,
            time,
        } => div()
            .my(px(6.))
            .pl(px(4.))
            .flex()
            .items_center()
            .gap(px(10.))
            .text_size(px(12.5))
            .text_color(page.tx3)
            .child(
                div()
                    .size(px(24.))
                    .flex_none()
                    .rounded_full()
                    .bg(page.seg)
                    .border_1()
                    .border_color(page.b1)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(ui::icon(*icon, 12., *colour)),
            )
            .child(div().flex_1().child(text.clone()))
            .child(
                div()
                    .text_size(px(11.5))
                    .text_color(page.mu)
                    .child(time.clone()),
            )
            .into_any_element(),
        Line::Said(said) => {
            let id = SharedString::from(format!("said-{}", said.id));
            let message = if said.mine {
                mine(said, page)
            } else {
                theirs(said, page, p)
            };
            // `.in`: each message fades in while rising 6 px over .3 s (`Inbox.dc.html:28`).
            // 78% of the log's width, so a long message wraps there (`Inbox.dc.html:96`).
            div()
                .flex()
                .when(said.mine, Div::justify_end)
                .child(
                    div()
                        .max_w(relative(0.78))
                        .flex()
                        .when(said.mine, Div::justify_end)
                        .child(motion::rise_over(id, message, 0, 300)),
                )
                .into_any_element()
        }
    }
}

/// "Rohan Shrestha · 4:10 pm" with the name stressed, or "4:10 pm · You" for mine.
fn name_line(said: &Said, page: &tokens::PageColors) -> StyledText {
    let (text, name) = if said.mine {
        let text = format!("{} · You", said.time);
        let from = text.len() - "You".len();
        (text, from..from + "You".len())
    } else {
        let text = format!("{} · {}", said.who.name, said.time);
        (text, 0..said.who.name.len())
    };
    StyledText::new(text).with_highlights([(
        name,
        HighlightStyle {
            color: Some(page.tx2.into()),
            font_weight: Some(FontWeight::SEMIBOLD),
            ..HighlightStyle::default()
        },
    )])
}

/// The text in its bubble: 16 px corners, 5 where it joins the rest of its run.
fn bubble(said: &Said, fill: Rgba, ink: Rgba) -> Stateful<Div> {
    let (big, small) = (px(16.), px(5.));
    let bubble = div()
        .id(SharedString::from(format!("bubble-{}", said.id)))
        .role(Role::Label)
        .aria_label(said.body.clone())
        .px(px(13.))
        .py(px(9.))
        .bg(fill)
        .text_color(ink)
        .text_size(px(13.5))
        .line_height(relative(1.55))
        .child(said.body.clone());
    match (said.mine, said.first) {
        (false, true) => bubble
            .rounded_tl(big)
            .rounded_tr(big)
            .rounded_br(big)
            .rounded_bl(small),
        (false, false) => bubble
            .rounded_tl(small)
            .rounded_tr(big)
            .rounded_br(big)
            .rounded_bl(small),
        (true, true) => bubble
            .rounded_tl(big)
            .rounded_tr(big)
            .rounded_br(small)
            .rounded_bl(big),
        (true, false) => bubble
            .rounded_tl(big)
            .rounded_tr(small)
            .rounded_br(small)
            .rounded_bl(big),
    }
}

/// Someone else's message: their avatar on the last of a run, the name over the first.
fn theirs(said: &Said, page: &tokens::PageColors, p: &theme::Palette) -> Div {
    div()
        .flex()
        .items_end()
        .gap(px(10.))
        .when(said.first, |row| row.mt(px(10.)))
        .child(
            div()
                .size(px(28.))
                .flex_none()
                .when(said.last, |slot| slot.child(avatar(&said.who, 28., 10., p))),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .min_w_0()
                .when(said.first, |column| {
                    column.child(
                        div()
                            .pl(px(2.))
                            .text_size(px(12.))
                            .text_color(page.mu)
                            .child(name_line(said, page)),
                    )
                })
                .child(bubble(said, page.bub, page.tx)),
        )
}

/// My message, on the right in the primary colour.
fn mine(said: &Said, page: &tokens::PageColors) -> Div {
    div()
        .flex()
        .flex_col()
        .items_end()
        .gap(px(4.))
        .when(said.first, |column| {
            column.mt(px(10.)).child(
                div()
                    .pr(px(2.))
                    .text_size(px(12.))
                    .text_color(page.mu)
                    .child(name_line(said, page)),
            )
        })
        .child(bubble(said, page.pri, page.onpri))
}

/// A round avatar in `who`'s join-order colours.
fn avatar(who: &Person, size: f32, text: f32, p: &theme::Palette) -> Div {
    initials(&who.name, who.slot, size, text, p)
}

/// A round avatar with `name`'s initials in its join-order colours (`slot`), or the plain ones.
pub(super) fn initials(
    name: &str,
    slot: Option<usize>,
    size: f32,
    text: f32,
    p: &theme::Palette,
) -> Div {
    let (fill, ink) = slot.map_or((p.avatar, p.avatar_text), |slot| {
        tokens::avatar(slot, p.mode)
    });
    div()
        .size(px(size))
        .flex_none()
        .rounded_full()
        .bg(fill)
        .text_color(ink)
        .text_size(px(text))
        .font_weight(FontWeight::SEMIBOLD)
        .flex()
        .items_center()
        .justify_center()
        .child(theme::initials(name))
}

/// The task's details beside the conversation (`Inbox.dc.html:140-165`).
pub(super) fn aside(conversation: &Conversation, p: &theme::Palette) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let status = conversation.look.map(|look| {
        let (fill, ink) = page.status_pills[look.slot()];
        div()
            .h(px(24.))
            .px(px(9.))
            .rounded_full()
            .bg(fill)
            .text_color(ink)
            .text_size(px(12.))
            .font_weight(FontWeight::MEDIUM)
            .flex()
            .items_center()
            .child(conversation.status.clone())
    });
    let assignee = conversation.assignee.as_ref().map_or_else(
        || div().text_color(page.mu).child("Unassigned"),
        |who| person_row(who, p),
    );
    let due = conversation
        .due
        .map_or_else(|| "No date".to_owned(), |due| date_text(due, today()));
    let flag = priority::flag("inbox-flag", conversation.priority, 14., p.mode);
    div()
        .id("inbox-aside")
        .role(Role::Complementary)
        .aria_label("Task details")
        .flex_none()
        .w(px(272.))
        .h_full()
        .overflow_y_scroll()
        .border_l_1()
        .border_color(page.b1)
        .bg(page.soft)
        .py(px(18.))
        .px(px(16.))
        .flex()
        .flex_col()
        .gap(px(18.))
        .child(
            div()
                .text_size(px(13.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(page.tx)
                .child("Details"),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(12.))
                .text_size(px(13.))
                .text_color(page.tx)
                .child(term("Status", div().flex().children(status), &page))
                .child(term("Assignee", assignee, &page))
                .child(term("Due", div().child(due), &page))
                .child(term(
                    "Priority",
                    div()
                        .flex()
                        .items_center()
                        .gap(px(7.))
                        .children(flag)
                        .child(priority_label(conversation.priority)),
                    &page,
                ))
                .child(term(
                    "Logged",
                    div()
                        .font_family(theme::MONO)
                        .font_features(theme::tabular())
                        .child(logged_text(conversation.logged)),
                    &page,
                )),
        )
        .when(!conversation.people.is_empty(), |aside| {
            aside.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(page.mu)
                            .child("In this thread"),
                    )
                    .children(
                        conversation
                            .people
                            .iter()
                            .map(|who| person_row(who, p).text_size(px(13.))),
                    ),
            )
        })
}

/// One row of the details: an 86 px name, then its value (`Inbox.dc.html:143`).
fn term(name: &'static str, value: Div, page: &tokens::PageColors) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(10.))
        .child(div().w(px(86.)).flex_none().text_color(page.mu).child(name))
        .child(value.flex_1().min_w_0())
}

/// A 22 px avatar and the full name.
fn person_row(who: &Person, p: &theme::Palette) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(8.))
        .min_w_0()
        .child(avatar(who, 22., 9., p))
        .child(div().min_w_0().truncate().child(who.name.clone()))
}

/// What the composer says it answers: "Reply to Rohan, Dev…", everyone but me by first name
/// (`Inbox.dc.html:210`).
pub(super) fn reply_to(conversation: &Conversation, me: &str) -> String {
    let names: Vec<&str> = conversation
        .people
        .iter()
        .filter(|who| who.name != me)
        .map(|who| first_name(&who.name))
        .collect();
    if names.is_empty() {
        "Reply…".to_owned()
    } else {
        format!("Reply to {}…", names.join(", "))
    }
}

/// `text` added to `draft` as the design's Mention and Code buttons add it: after one space,
/// with the draft's trailing spaces dropped (`Inbox.dc.html:238`).
pub(super) fn appended(draft: &str, text: &str) -> String {
    let kept = draft.trim_end();
    if kept.is_empty() {
        text.to_owned()
    } else {
        format!("{kept} {text}")
    }
}

/// The composer under the conversation: the field, then Mention, Code, Log time and Send
/// (`Inbox.dc.html:122-137`).
pub(super) fn composer(
    state: &Entity<InputState>,
    label: SharedString,
    blank: bool,
    send: &FocusHandle,
    window: &Window,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Div {
    let page = tokens::page(p.mode);
    let typing = state.read(cx).focus_handle(cx).is_focused(window);
    let glow = BoxShadow::new(px(0.), px(0.), tokens::FOCUS_RING.opacity(0.15).into())
        .spread_radius(px(3.));
    div().pt(px(10.)).px(px(20.)).pb(px(18.)).child(
        div()
            .rounded(px(14.))
            .border_1()
            .border_color(if typing { page.acc } else { page.b2 })
            .bg(page.card)
            .shadow(if typing { vec![glow] } else { ui::resting(p) })
            .child(
                div()
                    .h(px(46.))
                    .px(px(14.))
                    .flex()
                    .items_center()
                    .debug_selector(|| "inbox-composer".to_owned())
                    .child(
                        Input::new(state)
                            .aria_label(label)
                            .appearance(false)
                            .p_0()
                            .text_size(px(13.5))
                            .text_color(page.tx),
                    ),
            )
            .child(
                div()
                    .px(px(8.))
                    .pb(px(8.))
                    .flex()
                    .items_center()
                    .gap(px(2.))
                    .child(
                        ui::icon_button_sized(
                            "inbox-attach",
                            "Attach a file",
                            Icon::Attach,
                            16.,
                            p,
                        )
                        .on_click(cx.listener(|this, _, window, cx| {
                            if let Some(issue) = this.chosen_issue() {
                                this.attach_to(issue, window, cx);
                            }
                        })),
                    )
                    .child(
                        ui::icon_button_sized(
                            "inbox-mention",
                            "Mention someone",
                            Icon::AtSign,
                            16.,
                            p,
                        )
                        .debug_selector(|| "inbox-mention".to_owned())
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.add_to_message("@", window, cx);
                        })),
                    )
                    .child(
                        ui::icon_button_sized("inbox-code", "Insert code", Icon::Code, 16., p)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.add_to_message("`code`", window, cx);
                            })),
                    )
                    .child(div().w(px(1.)).h(px(18.)).mx(px(6.)).bg(page.b2))
                    .child(
                        Button::new("inbox-log-time")
                            .debug_selector(|| "inbox-log-time".to_owned())
                            .ghost()
                            .accessibility_label("Log 15 minutes")
                            .h(px(30.))
                            .px(px(9.))
                            .gap(px(6.))
                            .rounded(px(8.))
                            .text_size(px(12.5))
                            .text_color(page.mu)
                            .on_click(cx.listener(|this, _, _, cx| this.log_quarter_hour(cx)))
                            .child(ui::icon(Icon::Clock, 15., page.mu))
                            .child(div().text_size(px(12.5)).child("Log time")),
                    )
                    .child(div().flex_1())
                    .child(
                        div()
                            .pr(px(8.))
                            .text_size(px(11.5))
                            .text_color(page.mu)
                            .child("Enter to send"),
                    )
                    .child(send_button(blank, send, p, cx)),
            ),
    )
}

/// Send: faded and off while the message is only spaces (`Inbox.dc.html:135-136`).
fn send_button(
    blank: bool,
    send: &FocusHandle,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Button {
    let page = tokens::page(p.mode);
    ui::primary("inbox-send", "Send, Enter", send, p)
        .h(px(32.))
        .px(px(13.))
        .gap(px(6.))
        .rounded(px(9.))
        // The kit keeps these over its disabled look; the design only fades it.
        .bg(page.pri)
        .text_color(page.onpri)
        .disabled(blank)
        .when(blank, |button| button.opacity(0.4))
        .on_click(cx.listener(|this, _, window, cx| {
            this.send_inbox_message(window, cx);
        }))
        .child(ui::words("Send"))
        .child(ui::icon(Icon::Send, 13., page.onpri))
}
