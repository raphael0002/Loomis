//! The chosen task's details beside the conversation: what it is, its properties, which open the
//! same pickers as the task's sheet, its time, sub-tasks and GitHub links, and who is in the thread.
use std::collections::HashMap;

use domain::{
    Action, IssueId, NotificationId, Priority, StatusCategory, UserId, logged_text, progress_step,
};
use gpui_kit::{
    AnimationExt, AnyElement, BoxShadow, ClipboardItem, Context, Div, FocusHandle, FontWeight,
    MouseDownEvent, Rgba, Role, SharedString, SpringAnimation, Stateful, div, prelude::*,
    transparent_black,
};
use uuid::Uuid;

use super::{
    super::{
        Workspace, github,
        panel::{Property, priority_label},
        planning::{date_text, day_and_minute, due_note, due_text, today},
        sidebar::control,
        team,
        thread::ago,
    },
    Person,
};
use crate::{
    components::priority,
    icons::Icon,
    motion,
    scale::px,
    theme::{self, StatusLook},
    ui::{self, tokens},
};

const WIDTH: f32 = 312.;

/// The focus of each GitHub link, by its id.
pub(in crate::views) type Links = HashMap<Uuid, FocusHandle>;

/// Someone who wrote in the thread, or has the task.
struct Speaker {
    who: Person,
    /// "Lead", "Member · Assignee"
    role: String,
    /// When they last wrote.
    said: Option<i64>,
}

pub(in crate::views) struct Details {
    issue: IssueId,
    notification: NotificationId,
    read: bool,
    may_edit: bool,
    key: String,
    title: String,
    project: String,
    colour: Rgba,
    status: String,
    look: Option<StatusLook>,
    done: bool,
    assignee: Option<Person>,
    /// The date, how far off it is, and whether that is late.
    start: Option<String>,
    due: Option<(String, String, bool)>,
    priority: Priority,
    /// Story points.
    estimate: Option<u16>,
    logged: u32,
    /// The part of `logged` that is this person's.
    mine: u32,
    /// Sub-tasks done, and how many count.
    subs: (u32, u32),
    links: Vec<github::Line>,
    people: Vec<Speaker>,
}

impl Details {
    /// `None` while the issue is unknown here.
    pub(in crate::views) fn read(
        this: &Workspace,
        issue: IssueId,
        notification: NotificationId,
        talk: &super::Conversation,
    ) -> Option<Self> {
        let may_edit = this.may(issue, Action::EditIssue);
        let model = this.engine.model();
        let row = model.issue(issue)?;
        let category = (model.states().find(|s| s.id == row.state)).map(|state| state.category);
        let done = category == Some(StatusCategory::Done);
        let closed = done || category == Some(StatusCategory::Canceled);
        let mut said: Vec<(UserId, Option<i64>)> = Vec::new();
        for comment in model.comments(issue).into_iter().filter(|c| !c.archived) {
            match said.iter_mut().find(|(user, _)| *user == comment.author) {
                Some((_, last)) => *last = (*last).max(Some(comment.created_ms)),
                None => said.push((comment.author, Some(comment.created_ms))),
            }
        }
        if let Some(user) = row.assignee
            && !said.iter().any(|(who, _)| *who == user)
        {
            said.push((user, None));
        }
        let slots = super::avatar_slots(&model);
        let people = said
            .into_iter()
            .map(|(user, said)| {
                let role = model.project_role(row.project, user).map(team::role_name);
                let assignee = (row.assignee == Some(user)).then_some("Assignee");
                let roles: Vec<_> = role.into_iter().chain(assignee).collect();
                Speaker {
                    who: super::person(&model, &slots, user),
                    role: roles.join(" · "),
                    said,
                }
            })
            .collect();
        Some(Self {
            issue,
            notification,
            read: model.notification(notification).is_none_or(|row| row.read),
            may_edit,
            key: talk.key.clone(),
            title: talk.title.clone(),
            project: talk.project.clone(),
            colour: talk.colour,
            status: talk.status.clone(),
            look: talk.look,
            done,
            assignee: talk.assignee.clone(),
            start: row.start.map(|day| date_text(day, today())),
            due: row.due.map(|due| {
                let due = (due, row.due_minute);
                let (note, late) = due_note(due, day_and_minute(), closed);
                (due_text(due, today()), note, late)
            }),
            priority: row.priority,
            estimate: row.estimate,
            logged: row.logged_minutes,
            mine: (model.time_entries(issue).iter())
                .map(|entry| u32::from(entry.minutes))
                .sum(),
            subs: subs_of(&model, issue),
            links: github::section(&model, row),
            people,
        })
    }
}

/// The aside, easing in and out. `floating` lays it over the conversation, where a press beside
/// it closes it; otherwise it makes room for itself.
pub(in crate::views) fn aside(
    this: &mut Workspace,
    details: Option<Details>,
    (open, floating): (bool, bool),
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement + use<> {
    let page = tokens::page(p.mode);
    let panel = details.map(|details| {
        panel(this, details, floating, p, cx).when(floating, |panel| {
            panel
                .occlude()
                .shadow(vec![
                    BoxShadow::new(px(-24.), px(0.), page.sheet_sh.into()).blur_radius(px(48.)),
                ])
                .on_mouse_down_out(cx.listener(|this, event: &MouseDownEvent, _, cx| {
                    this.press_beside_details(event.position, cx);
                }))
        })
    });
    let shown = if open { 1. } else { 0. };
    let spring = SpringAnimation::new(motion::EXPAND_SPRING)
        .to(shown)
        .from(shown)
        .with_epsilon(0.001);
    div()
        .flex_none()
        .h_full()
        .when(!floating, gpui_kit::Styled::overflow_hidden)
        .children(panel)
        .with_spring("inbox-aside-room", spring, move |room, t| {
            if floating {
                let off = px(WIDTH * (t - 1.));
                room.absolute().top_0().bottom_0().right(off)
            } else {
                room.w(px(WIDTH * t))
            }
        })
}

fn panel(
    this: &mut Workspace,
    details: Details,
    floating: bool,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let head = head(this, &details, floating, p, cx);
    let properties = properties(this, &details, p, cx);
    let time = time(&details, p);
    let subs = (details.subs.1 > 0).then(|| {
        let (done, all) = details.subs;
        let share = ui::share(done.into(), all.into());
        section(&page)
            .child(heading(
                "Sub-tasks",
                &format!("{done} of {all} done"),
                &page,
            ))
            .child(meter("inbox-subs", &[(share, tokens::MARK_DONE)], p))
    });
    let people = people(&details.people, p);
    let links = (this.inbox.as_mut())
        .filter(|_| !details.links.is_empty())
        .map(|inbox| {
            let links = github::render_section(details.links, &mut inbox.links, p, cx);
            section(&page).child(links)
        });
    div()
        .id("inbox-aside")
        .debug_selector(|| "inbox-aside".to_owned())
        .role(Role::Complementary)
        .aria_label("Task details")
        .w(px(WIDTH))
        .h_full()
        .overflow_y_scroll()
        .border_l_1()
        .border_color(page.b1)
        .bg(page.soft)
        .flex()
        .flex_col()
        .child(head)
        .child(properties)
        .child(time)
        .children(subs)
        .children(links)
        .child(people)
}

/// One part of the panel, under a hairline.
fn section(page: &tokens::PageColors) -> Div {
    div()
        .flex_none()
        .p(px(16.))
        .border_t_1()
        .border_color(page.b1)
        .flex()
        .flex_col()
        .gap(px(10.))
}

/// A part's name, and a figure at its right end.
fn heading(name: &'static str, figure: &str, page: &tokens::PageColors) -> Stateful<Div> {
    div()
        .id(name)
        .role(Role::Heading)
        .aria_label(format!("{name}, {figure}"))
        .flex()
        .items_center()
        .justify_between()
        .gap(px(10.))
        .text_size(px(13.))
        .child(
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(page.tx)
                .child(name),
        )
        .child(
            div()
                .font_features(theme::tabular())
                .text_size(px(12.5))
                .text_color(page.tx2)
                .child(figure.to_owned()),
        )
}

/// A thin bar. Its id keeps its parts' springs apart from the other bars'.
fn meter(id: &'static str, parts: &[(f32, Rgba)], p: &theme::Palette) -> Stateful<Div> {
    div().id(id).child(ui::meter(parts, p))
}

/// The quiet line under a bar, or in place of what is not there.
fn note(text: impl Into<SharedString>, page: &tokens::PageColors) -> Stateful<Div> {
    let text = text.into();
    div()
        .id(text.clone())
        .role(Role::Label)
        .aria_label(text.clone())
        .text_size(px(12.5))
        .text_color(page.mu)
        .child(text)
}

/// The project and key. A floating aside covers its toggle, so it has a Close of its own here.
fn place(
    this: &mut Workspace,
    details: &Details,
    floating: bool,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Div {
    let page = tokens::page(p.mode);
    let close = this.sidebar.keyed(&"inbox-aside-close".into(), cx);
    div()
        .flex()
        .items_center()
        .gap(px(7.))
        .text_size(px(12.5))
        .text_color(page.mu)
        .child(
            div()
                .flex_none()
                .size(px(8.))
                .rounded_full()
                .bg(details.colour),
        )
        .child(div().min_w_0().truncate().child(details.project.clone()))
        .child(ui::icon(Icon::Chevron, 11., page.mu))
        .child(
            div()
                .flex_none()
                .font_family(theme::MONO)
                .text_size(px(12.))
                .child(details.key.clone()),
        )
        .when(floating, |place| {
            place.child(div().flex_1()).child(
                ui::icon_button_sized("inbox-aside-close", "Close, Esc", Icon::X, 15., p)
                    .debug_selector(|| "inbox-aside-close".to_owned())
                    .track_focus(&close)
                    .size(px(28.))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.leave_details(window, cx);
                    })),
            )
        })
}

/// The project and key, the title, and what can be done with the task from here.
fn head(
    this: &mut Workspace,
    details: &Details,
    floating: bool,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Div {
    let page = tokens::page(p.mode);
    let (issue, notification, key) = (details.issue, details.notification, details.key.clone());
    let [done, open, copy, mark] = ["inbox-done", "inbox-task", "inbox-copy", "inbox-mark"]
        .map(|id| this.sidebar.keyed(&id.into(), cx));
    let icon = |id: &'static str, label, glyph, focus: &FocusHandle| {
        ui::icon_button_sized(id, label, glyph, 15., p)
            .debug_selector(move || id.to_owned())
            .track_focus(focus)
            .size(px(32.))
            .rounded(px(9.))
            .border_1()
            .border_color(page.b2)
            .bg(page.card)
    };
    let done = details.may_edit.then(|| {
        let label = if details.done { "Reopen" } else { "Mark done" };
        ui::outlined("inbox-done", label, &done, p)
            .h(px(32.))
            .flex_1()
            .border_color(page.b2)
            .bg(page.card)
            .gap(px(6.))
            .text_size(px(12.5))
            .on_click(cx.listener(move |this, _, _, cx| this.toggle_done_of(issue, cx)))
            .child(ui::icon(Icon::MarkDone, 13., page.tx))
            .child(ui::words(label))
    });
    let (mark_label, mark_icon) = if details.read {
        ("Mark unread, U", Icon::Bell)
    } else {
        ("Mark read, U", Icon::ReadAll)
    };
    let title = div()
        .text_size(px(15.))
        .line_height(px(21.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(page.tx)
        .line_clamp(3)
        .text_ellipsis()
        .child(details.title.clone());
    let actions = div()
        .flex()
        .gap(px(6.))
        .children(done)
        .child(
            icon("inbox-task", "Open task, Enter", Icon::OpenTask, &open).on_click(cx.listener(
                move |this, _, window, cx| {
                    this.open_notification(notification, window, cx);
                },
            )),
        )
        .child(
            icon("inbox-copy", "Copy task ID", Icon::Copy, &copy).on_click(cx.listener(
                move |this, _, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(key.clone()));
                    this.show_toast(format!("{key} copied"), cx);
                },
            )),
        )
        .child(
            icon("inbox-mark", mark_label, mark_icon, &mark)
                .on_click(cx.listener(move |this, _, _, cx| this.flip_read(notification, cx))),
        );
    div()
        .flex_none()
        .p(px(16.))
        .flex()
        .flex_col()
        .gap(px(6.))
        .child(place(this, details, floating, p, cx))
        .child(title)
        .child(actions.mt(px(6.)))
}

/// A value: what stands before its text, then the text, quiet when nothing is set.
fn value(lead: Option<AnyElement>, text: &str, set: bool, page: &tokens::PageColors) -> Div {
    div()
        .min_w_0()
        .flex()
        .items_center()
        .gap(px(7.))
        .children(lead)
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_color(if set { page.tx } else { page.mu })
                .child(text.to_owned()),
        )
}

/// Status, assignee, due date, priority and estimate. Each opens its picker for those who may
/// change it.
fn properties(
    this: &mut Workspace,
    details: &Details,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Div {
    let page = tokens::page(p.mode);
    let status = details.look.map(|look| {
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
            .child(details.status.clone())
    });
    let assignee = details.assignee.as_ref();
    let who = assignee.map_or("Unassigned", |who| who.name.as_str());
    let face = assignee.map(|who| ui::avatar(&who.name, who.slot, 22., p).into_any_element());
    let (due, when) = match &details.due {
        None => ("No date".to_owned(), value(None, "No date", false, &page)),
        Some((date, note, late)) => (
            format!("{date}, {note}"),
            value(None, date, true, &page).child(
                div()
                    .flex_none()
                    .text_size(px(12.))
                    .text_color(if *late { page.late } else { page.mu })
                    .child(note.clone()),
            ),
        ),
    };
    let priority = priority_label(details.priority);
    let flag = priority::flag("inbox-flag", details.priority, 14., p.mode);
    let flag = flag.map(IntoElement::into_any_element);
    let points = match details.estimate {
        None => "No estimate".to_owned(),
        Some(1) => "1 point".to_owned(),
        Some(points) => format!("{points} points"),
    };
    let ranked = details.priority != Priority::None;
    let sized = details.estimate.is_some();
    let start = details.start.as_deref().unwrap_or("No start date");
    let rows = [
        (
            (Property::Status, "Status", Icon::BulkStatus),
            details.status.as_str(),
            div().flex().children(status),
        ),
        (
            (Property::Assignee, "Assignee", Icon::User),
            who,
            value(face, who, assignee.is_some(), &page),
        ),
        (
            (Property::Start, "Start", Icon::Calendar),
            start,
            value(None, start, details.start.is_some(), &page),
        ),
        ((Property::Due, "Due", Icon::Calendar), due.as_str(), when),
        (
            (Property::Priority, "Priority", Icon::Flag),
            priority,
            value(flag, priority, ranked, &page),
        ),
        (
            (Property::Estimate, "Estimate", Icon::Sprint),
            points.as_str(),
            value(None, &points, sized, &page),
        ),
    ];
    let edits = details.may_edit.then_some(details.issue);
    let rows: Vec<AnyElement> = rows
        .into_iter()
        .map(|(property, label, value)| property_row(this, edits, property, label, value, p, cx))
        .collect();
    section(&page).p(px(8.)).gap(px(0.)).children(rows)
}

fn property_row(
    this: &mut Workspace,
    edits: Option<IssueId>,
    (property, name, icon): (Property, &'static str, Icon),
    label: &str,
    value: Div,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let page = tokens::page(p.mode);
    let id = SharedString::from(format!("inbox-property-{name}"));
    let label = format!("{name}: {label}");
    let shape = |row: Stateful<Div>| {
        row.min_h(px(36.))
            .px(px(8.))
            .flex()
            .items_center()
            .gap(px(9.))
            .rounded(px(8.))
            .text_size(px(13.))
            .child(ui::icon(icon, 15., page.mu))
            .child(div().w(px(70.)).flex_none().text_color(page.mu).child(name))
            .child(value.flex_1())
    };
    let Some(issue) = edits else {
        let row = div().id(id).role(Role::Label).aria_label(label);
        return shape(row.border_1().border_color(transparent_black())).into_any_element();
    };
    let focus = this.sidebar.keyed(&id, cx);
    let selector = id.to_string();
    shape(control(id, Role::Button, label, &focus, p))
        .debug_selector(move || selector)
        .child(ui::icon(Icon::ChevronDown, 13., page.mu))
        .on_click(cx.listener(move |this, _, window, cx| {
            this.open_picker_on(vec![issue], property, window, cx);
        }))
        .into_any_element()
}

/// All the time on the task, this person's part of it first.
fn time(details: &Details, p: &theme::Palette) -> Div {
    let page = tokens::page(p.mode);
    let (all, mine) = (details.logged, details.mine.min(details.logged));
    let share = ui::share(mine.into(), all.into());
    let text = match (all, mine) {
        (0, _) => "No time logged yet".to_owned(),
        (_, 0) => "All of it by others".to_owned(),
        _ if all == mine => "All of it by you".to_owned(),
        _ => format!("{} of it by you", logged_text(mine)),
    };
    section(&page)
        .child(heading("Time logged", &logged_text(all), &page))
        .when(all > 0, |time| {
            let parts = [(share, page.acc), (1. - share, page.b4)];
            time.child(meter("inbox-time", &parts, p))
        })
        .child(note(text, &page))
}

fn people(people: &[Speaker], p: &theme::Palette) -> Div {
    let page = tokens::page(p.mode);
    let count = match people.len() {
        1 => "1 person".to_owned(),
        count => format!("{count} people"),
    };
    let head = section(&page).child(heading("In this thread", &count, &page));
    if people.is_empty() {
        return head.child(note("Nobody has written here yet", &page));
    }
    let rows = people.iter().enumerate().map(|(at, speaker)| {
        let said = speaker.said.map_or_else(|| "No messages".to_owned(), ago);
        let role = speaker.role.clone();
        let label = [speaker.who.name.as_str(), &role, &said];
        let label: Vec<_> = label.into_iter().filter(|part| !part.is_empty()).collect();
        let words = |text: String| div().truncate().child(text);
        div()
            .id(("inbox-speaker", at))
            .role(Role::ListItem)
            .aria_label(label.join(", "))
            .flex()
            .items_center()
            .gap(px(10.))
            .text_size(px(12.))
            .text_color(page.mu)
            .child(ui::avatar(&speaker.who.name, speaker.who.slot, 28., p))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        words(speaker.who.name.clone())
                            .text_size(px(13.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(page.tx),
                    )
                    .when(!role.is_empty(), |lines| lines.child(words(role))),
            )
            .child(div().flex_none().child(said))
    });
    head.child(
        div()
            .id("inbox-speakers")
            .role(Role::List)
            .aria_label("In this thread")
            .flex()
            .flex_col()
            .gap(px(10.))
            .children(rows),
    )
}

/// How many of `issue`'s sub-tasks are done, and how many count.
fn subs_of(model: &client::Model, issue: IssueId) -> (u32, u32) {
    let states: HashMap<_, _> = model.states().map(|state| (state.id, state)).collect();
    let subs = model.issues().filter(|sub| sub.parent == Some(issue));
    subs.filter_map(|sub| states.get(&sub.state))
        .map(|state| progress_step(state.category))
        .fold((0, 0), |sum, sub| (sum.0 + sub.0, sum.1 + sub.1))
}
