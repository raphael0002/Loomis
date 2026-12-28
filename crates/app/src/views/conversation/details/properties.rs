//! The task's properties as rows. A row opens the picker the task's sheet uses, for those who may
//! change it; for others it only says what is set.
use domain::{IssueType, Priority, StatusCategory};
use gpui_kit::{
    AnyElement, Context, Div, Rgba, Role, SharedString, Stateful, div, prelude::*,
    transparent_black,
};
use protocol::IssueRow;

use super::{super::Conversation, Details, PLANNING, Person, Workspace, part, pressable};
use crate::{
    components::priority,
    icons::Icon,
    scale::px,
    theme,
    ui::{self, tokens},
    views::{
        panel::{Property, priority_label, type_label},
        planning::{
            date_text, day_and_minute, due_note, due_text, issue_key, points_text, sprint_text,
            today,
        },
    },
};

/// What the rows show, as text.
pub(super) struct Values {
    assignee: Option<Person>,
    priority: Priority,
    /// The date, how far off it is, and whether that is late.
    due: Option<(String, String, bool)>,
    /// Name and colour.
    labels: Vec<(String, String)>,
    sprint: Option<String>,
    milestone: Option<String>,
    release: Option<String>,
    estimate: Option<u16>,
    start: Option<String>,
    parent: Option<String>,
    kind: IssueType,
}

impl Values {
    pub(super) fn read(model: &client::Model, row: &IssueRow, talk: &Conversation) -> Self {
        let closed = talk.look.is_some_and(|look| {
            matches!(
                look.category,
                StatusCategory::Done | StatusCategory::Canceled
            )
        });
        let labels = row.labels.iter().filter_map(|id| model.label(*id));
        let sprint = row.cycle.and_then(|id| model.cycle(id));
        let milestone = row.milestone.and_then(|id| model.milestone(id));
        let release = row.release.and_then(|id| model.milestone(id));
        let parent = row.parent.and_then(|id| model.issue(id));
        Self {
            assignee: talk.assignee.clone(),
            priority: row.priority,
            due: row.due.map(|day| {
                let due = (day, row.due_minute);
                let (note, late) = due_note(due, day_and_minute(), closed);
                (due_text(due, today()), note, late)
            }),
            labels: labels
                .map(|label| (label.name.clone(), label.color.clone()))
                .collect(),
            sprint: sprint.filter(|sprint| !sprint.archived).map(sprint_text),
            milestone: milestone.map(|milestone| milestone.name.clone()),
            release: release.map(|release| release.name.clone()),
            estimate: row.estimate,
            start: row.start.map(|day| date_text(day, today())),
            parent: parent.map(|parent| format!("{} {}", issue_key(model, parent), parent.title)),
            kind: row.issue_type,
        }
    }
}

/// One property: which it is, its name and icon, what to say while it is empty, to those who may
/// change it and to those who may not, and its value.
struct Row {
    property: Property,
    name: &'static str,
    icon: Icon,
    empty: (&'static str, &'static str),
    /// The value in words, and how it looks.
    value: Option<(String, AnyElement)>,
}

fn words(text: &str) -> Div {
    div().min_w_0().truncate().child(text.to_owned())
}

/// Who has it, how much it matters, when it is due and its labels.
pub(super) fn everyday(
    this: &mut Workspace,
    details: &Details,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Div {
    let page = tokens::page(p.mode);
    let values = &details.properties;
    let lead = |mark: AnyElement, text: &str| {
        let line = div().min_w_0().flex().items_center().gap(px(7.));
        line.child(mark).child(words(text)).into_any_element()
    };
    let assignee = values.assignee.as_ref().map(|who| {
        let face = ui::avatar_on(&who.name, who.slot, 20., page.soft, p);
        (who.name.clone(), lead(face.into_any_element(), &who.name))
    });
    let flag = priority::flag("inbox-flag", values.priority, 14., p.mode);
    let priority = flag.map(|flag| {
        let text = priority_label(values.priority);
        (text.to_owned(), lead(flag.into_any_element(), text))
    });
    let rows = [
        Row {
            property: Property::Assignee,
            name: "Assignee",
            icon: Icon::User,
            empty: ("Assign someone", "Nobody"),
            value: assignee,
        },
        Row {
            property: Property::Priority,
            name: "Priority",
            icon: Icon::Flag,
            empty: ("Set priority", "No priority"),
            value: priority,
        },
        Row {
            property: Property::Due,
            name: "Due date",
            icon: Icon::Calendar,
            empty: ("Add due date", "No due date"),
            value: due(values, &page),
        },
        Row {
            property: Property::Labels,
            name: "Labels",
            icon: Icon::Tag,
            empty: ("Add labels", "No labels"),
            value: labels(values, &page),
        },
    ];
    let rows = rows.map(|shown| row(this, details, shown, p, cx));
    div().flex_none().p(px(8.)).flex().flex_col().children(rows)
}

/// The day and time, and how far off that is under or beside it.
fn due(values: &Values, page: &tokens::PageColors) -> Option<(String, AnyElement)> {
    let (date, note, late) = values.due.as_ref()?;
    let ink = if *late { page.late } else { page.mu };
    let shown = div()
        .min_w_0()
        .flex()
        .flex_wrap()
        .gap_x(px(7.))
        .child(date.clone())
        .child(div().text_color(ink).child(note.clone()));
    Some((format!("{date}, {note}"), shown.into_any_element()))
}

fn labels(values: &Values, page: &tokens::PageColors) -> Option<(String, AnyElement)> {
    if values.labels.is_empty() {
        return None;
    }
    let names: Vec<_> = values
        .labels
        .iter()
        .map(|(name, _)| name.as_str())
        .collect();
    let chips = values.labels.iter();
    let chips = chips.map(|(name, colour)| chip(name, theme::hex(colour, page.mu), page));
    let shown = div()
        .min_w_0()
        .flex()
        .flex_wrap()
        .gap(px(4.))
        .children(chips);
    Some((names.join(", "), shown.into_any_element()))
}

fn chip(name: &str, colour: Rgba, page: &tokens::PageColors) -> Div {
    div()
        .max_w_full()
        .h(px(20.))
        .px(px(7.))
        .rounded_full()
        .border_1()
        .border_color(page.b2)
        .bg(page.card)
        .flex()
        .items_center()
        .gap(px(5.))
        .text_size(px(11.5))
        .text_color(page.tx2)
        .child(div().flex_none().size(px(6.)).rounded_full().bg(colour))
        .child(words(name))
}

/// Where the task is in the plan. Those who may not change it see only what is set.
pub(super) fn more(
    this: &mut Workspace,
    details: &Details,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let values = &details.properties;
    let (sprint, milestone) = (values.sprint.clone(), values.milestone.clone());
    let release = values.release.clone();
    let (start, parent) = (values.start.clone(), values.parent.clone());
    let points = values.estimate.map(points_text);
    let kind = Some(type_label(values.kind).to_owned());
    let rows = [
        (
            Property::Cycle,
            "Sprint",
            Icon::Sprint,
            "Add to sprint",
            sprint,
        ),
        (
            Property::Milestone,
            "Milestone",
            Icon::Flag,
            "Add to milestone",
            milestone,
        ),
        (
            Property::Release,
            "Release",
            Icon::Release,
            "Add to release",
            release,
        ),
        (
            Property::Estimate,
            "Estimate",
            Icon::Bars,
            "Add estimate",
            points,
        ),
        (
            Property::Start,
            "Start date",
            Icon::Calendar,
            "Add start date",
            start,
        ),
        (
            Property::Parent,
            "Parent",
            Icon::GroupLines,
            "Add parent task",
            parent,
        ),
        (Property::Type, "Type", Icon::Tasks, "Set type", kind),
    ];
    let rows: Vec<_> = rows
        .into_iter()
        .filter(|(.., value)| details.may.edit || value.is_some())
        .map(|(property, name, icon, add, value)| Row {
            property,
            name,
            icon,
            empty: (add, ""),
            value: value.map(|text| {
                // A sprint's days stay whole; its name gives way.
                let sprint = text
                    .rsplit_once(" · ")
                    .filter(|_| property == Property::Cycle);
                let shown = match sprint {
                    Some((name, days)) => div()
                        .flex()
                        .child(words(name))
                        .child(div().flex_none().child(format!(" · {days}"))),
                    None => div().line_clamp(2).text_ellipsis().child(text.clone()),
                };
                let shown = shown.into_any_element();
                (text, shown)
            }),
        })
        .collect();
    part(this, PLANNING, (None, None), p, cx, |this, cx| {
        let rows = rows.into_iter();
        let rows: Vec<_> = rows.map(|shown| row(this, details, shown, p, cx)).collect();
        div().flex().flex_col().children(rows).into_any_element()
    })
}

fn row(
    this: &mut Workspace,
    details: &Details,
    shown: Row,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let page = tokens::page(p.mode);
    let Row {
        property,
        name,
        icon,
        empty: (add, none),
        value,
    } = shown;
    let id = SharedString::from(format!("inbox-property-{name}"));
    let ink = if value.is_some() { page.tx } else { page.mu };
    let (text, value) = match value {
        Some((text, value)) => (format!("{name}: {text}"), value),
        None if details.may.edit => (add.to_owned(), words(add).into_any_element()),
        None => (format!("{name}: {none}"), words(none).into_any_element()),
    };
    let shape = |row: Stateful<Div>| {
        row.min_h(px(32.))
            .py(px(4.))
            .px(px(7.))
            .flex()
            .items_center()
            .gap(px(8.))
            .text_size(px(13.))
            .child(ui::icon(icon, 15., page.mu))
            .child(div().w(px(72.)).flex_none().text_color(page.mu).child(name))
            .child(div().flex_1().min_w_0().text_color(ink).child(value))
    };
    if !details.may.edit {
        let row = div().id(id).role(Role::Label).aria_label(text);
        return shape(row.border_1().border_color(transparent_black())).into_any_element();
    }
    let (issue, focus) = (details.issue, this.sidebar.keyed(&id, cx));
    let group = SharedString::from(format!("inbox-row-{name}"));
    shape(pressable(id, Role::Button, text, &focus, page.seg))
        .group(group.clone())
        .child(
            div()
                .flex_none()
                .invisible()
                .group_hover(group, Styled::visible)
                .child(ui::icon(Icon::ChevronDown, 12., page.mu)),
        )
        .on_click(cx.listener(move |this, _, window, cx| {
            this.open_picker_on(vec![issue], property, window, cx);
        }))
        .into_any_element()
}
