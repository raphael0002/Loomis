//! One milestone or release: how far it is, its date and its menu, and once open its tasks.
use std::collections::HashMap;

use domain::{Day, IssueId, MilestoneId, MilestoneKind, Priority, Reach, StatusCategory, UserId};
use gpui_kit::{
    AnyElement, ClickEvent, Div, FontWeight, Rgba, Role, SharedString, Stateful, Toggled, Window,
    canvas, div, prelude::*, transparent_black,
};
use protocol::IssueRow;

use super::{Planned, Workspace, words};
use crate::{
    icons::Icon,
    scale::px,
    theme::{self, Palette, StatusLook},
    ui::{self, Band, tokens},
    views::{
        people::kit as form,
        planning::{date_text, issue_key, today},
        sprints::{
            kit::{self, Person},
            lines::{Line, Rows, lines},
            menu::{self, Look, Mark, Row},
        },
    },
};

pub(super) struct Task {
    pub(super) id: IssueId,
    key: String,
    title: String,
    priority: Priority,
    status: String,
    /// The status's place in the pills' colours.
    slot: usize,
    closed: bool,
    due: Option<Day>,
    who: Option<Person>,
}

/// `rows` as the page lists them: open ones first.
pub(super) fn tasks(
    model: &client::Model,
    rows: &[&IssueRow],
    slots: &HashMap<UserId, ui::Face>,
) -> Vec<Task> {
    let states: HashMap<_, _> = model.states().map(|state| (state.id, state)).collect();
    let mut tasks: Vec<_> = rows
        .iter()
        .filter_map(|issue| {
            let state = states.get(&issue.state)?;
            let who = issue.assignee.and_then(|user| model.member(user));
            Some(Task {
                id: issue.id,
                key: issue_key(model, issue),
                title: issue.title.clone(),
                priority: issue.priority,
                status: state.name.clone(),
                slot: StatusLook::of(state).slot(),
                closed: matches!(
                    state.category,
                    StatusCategory::Done | StatusCategory::Canceled
                ),
                due: issue.due,
                who: who.map(|member| Person {
                    user: member.user,
                    name: member.name.clone(),
                    slot: slots.get(&member.user).copied(),
                }),
            })
        })
        .collect();
    tasks.sort_by_key(|task| task.closed);
    tasks
}

/// "Jan 5 · in 8 days", "Jan 5 · 3 days late", "Released Jan 5", and its ink.
fn when(one: &Planned, page: &tokens::PageColors) -> (String, Rgba) {
    let now = today();
    if let Some(day) = one.row.released {
        return (format!("Released {}", date_text(day, now)), page.ok_fg);
    }
    let Some(day) = one.row.target else {
        return ("No date".to_owned(), page.mu);
    };
    let date = date_text(day, now);
    if one.reach == Reach::Reached {
        return (date, page.mu);
    }
    let days = |count: i32| match count {
        1 => "1 day".to_owned(),
        count => format!("{count} days"),
    };
    match day.days() - now.days() {
        0 => (format!("{date} · today"), page.warn_fg),
        left if left < 0 => (format!("{date} · {} late", days(-left)), page.bad_fg),
        left => (format!("{date} · in {}", days(left)), page.tx3),
    }
}

/// "6 of 10 tasks done", "No tasks yet".
fn count(one: &Planned) -> String {
    match (one.done, one.total) {
        (_, 0) if one.row.released.is_some() => "No tasks".to_owned(),
        (_, 0) => "No tasks yet".to_owned(),
        (done, 1) => format!("{done} of 1 task done"),
        (done, total) => format!("{done} of {total} tasks done"),
    }
}

/// How much is done, as a ring; a tick once it is reached.
fn progress(one: &Planned, page: &tokens::PageColors) -> Div {
    let part = |count: u32| f32::from(u16::try_from(count).unwrap_or(u16::MAX));
    let share = part(one.done) / part(one.total.max(1));
    let reached = one.reach == Reach::Reached;
    let ink = if reached { page.ok_fg } else { page.acc };
    let (arcs, track) = ([(share, ink)], page.track);
    let band = Band {
        radius: 14.,
        width: 3.5,
        round: true,
    };
    div()
        .relative()
        .flex_none()
        .size(px(34.))
        .flex()
        .items_center()
        .justify_center()
        .child(
            canvas(
                |_, _, _| {},
                move |bounds, (), window, _| ui::ring(&arcs, track, band, bounds, window),
            )
            .absolute()
            .inset_0(),
        )
        .when(reached, |ring| ring.child(ui::icon(Icon::Check, 13., ink)))
}

pub(super) fn draw(
    this: &mut Workspace,
    one: Planned,
    may: bool,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let page = tokens::page(p.mode);
    let id = one.row.id;
    let Some(screen) = &mut this.milestones else {
        return div().into_any_element();
    };
    let open = screen.open.contains(&id);
    let focus = screen.walk.focus(id, cx);
    let menu = menu(this, &one, may, p, cx);
    // An empty one asks for its first tasks where it stands.
    let first = (may && one.tasks.is_empty() && !open && one.row.released.is_none())
        .then(|| add_button(&one, "first", &page, cx));
    let (when, ink) = when(&one, &page);
    let count = count(&one);
    let about = one.row.description.clone();
    let name = SharedString::from(one.row.name.clone());
    let says = [name.to_string(), count.clone(), when.clone(), about.clone()];
    let says: Vec<_> = says.into_iter().filter(|part| !part.is_empty()).collect();
    let selector = format!("planned-{name}");
    let hov = page.row_hov_card;
    let head = div()
        .id(SharedString::from(format!("planned-{}", id.as_uuid())))
        .debug_selector(move || selector)
        .role(Role::Button)
        .aria_label(says.join(". "))
        .aria_expanded(open)
        .track_focus(&focus)
        .min_h(px(64.))
        .py(px(12.))
        .pl(px(16.))
        .pr(px(if first.is_some() { 172. } else { 56. }))
        .flex()
        .items_center()
        .gap(px(14.))
        .rounded(px(13.))
        .border_1()
        .border_color(transparent_black())
        .cursor_pointer()
        .hover(move |head| head.bg(hov))
        .focus_visible(|head| head.border_color(tokens::FOCUS_RING))
        .on_click(cx.listener(move |this, _, _, cx| this.fold_planned(id, cx)))
        .child(progress(&one, &page))
        .child(names(name, (&count, &about), &page))
        .child(
            div()
                .flex_none()
                .flex()
                .items_center()
                .gap(px(6.))
                .text_size(px(12.5))
                .font_features(theme::tabular())
                .text_color(ink)
                .child(ui::icon(Icon::Due, 14., ink))
                .child(when),
        )
        .child(ui::icon(
            if open {
                Icon::ChevronDown
            } else {
                Icon::Chevron
            },
            14.,
            page.mu,
        ));
    let inside = open.then(|| inside(one, may, &page, cx));
    let more = div()
        .absolute()
        .top_0()
        .h(px(64.))
        .right(px(14.))
        .flex()
        .items_center()
        .gap(px(8.))
        .children(first)
        .child(menu);
    kit::card(&page)
        .child(div().relative().child(head).child(more))
        .children(inside)
        .into_any_element()
}

/// The name over how much is done and what it is for.
fn names(name: SharedString, (count, about): (&str, &str), page: &tokens::PageColors) -> Div {
    let line = if about.is_empty() {
        count.to_owned()
    } else {
        format!("{count} · {about}")
    };
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(3.))
        .child(
            div()
                .truncate()
                .text_size(px(14.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(page.tx)
                .child(name),
        )
        .child(
            div()
                .truncate()
                .text_size(px(12.5))
                .text_color(page.mu)
                .child(line),
        )
}

fn add_button(
    one: &Planned,
    part: &'static str,
    page: &tokens::PageColors,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let id = one.row.id;
    form::button(
        format!("planned-{part}-{}", id.as_uuid()),
        format!("Add tasks to {}", one.row.name),
        page,
        move |this: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>| {
            this.add_tasks_to(id, window, cx);
        },
        cx,
    )
    .child(ui::icon(Icon::Plus, 14., page.tx3))
    .child("Add tasks")
}

/// The tasks of an open one, and the button that adds more.
fn inside(one: Planned, may: bool, page: &tokens::PageColors, cx: &mut Context<Workspace>) -> Div {
    let (id, kind) = (one.row.id, one.row.kind);
    let words = words(kind);
    let ship = may && kind == MilestoneKind::Release && one.row.released.is_none();
    let none = one.tasks.is_empty();
    let add = add_button(&one, "add", page, cx);
    let ship = ship.then(|| {
        form::button(
            format!("planned-ship-{}", id.as_uuid()),
            format!("Mark {} as released", one.row.name),
            page,
            move |this: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>| {
                this.ship(id, window, cx);
            },
            cx,
        )
        .child(ui::icon(Icon::Release, 14., page.tx3))
        .child("Mark as released")
    });
    let rows = lines(
        Rows {
            items: one.tasks,
            height: kit::ROW,
            id: |task| task.id,
            walk: |this| this.milestones.as_mut().map(|screen| &mut screen.tasks),
        },
        task_row,
        cx,
    );
    let hint = format!(
        "Nothing is in this {} yet. Add tasks here, or pick it in a task’s {} field.",
        words.one, words.field
    );
    let hint = div()
        .px(px(12.))
        .pt(px(10.))
        .text_size(px(13.))
        .text_color(page.mu)
        .child(hint);
    div()
        .border_t_1()
        .border_color(page.b1)
        .p(px(8.))
        .flex()
        .flex_col()
        .gap(px(8.))
        .child(if none { hint } else { div().child(rows) })
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap(px(8.))
                .px(px(8.))
                .pb(px(8.))
                .child(add)
                .children(ship),
        )
}

fn task_row(
    _: &mut Workspace,
    task: &Task,
    line: &Line,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let page = tokens::page(line.p.mode);
    let id = task.id;
    let at = (id, task.key.as_str());
    let (middle, look) = (line.width > 620., page.status_pills[task.slot]);
    let says = format!("{} {}, {}", task.key, task.title, task.status);
    let selector = format!("planned-task-{}", task.key);
    kit::row(
        format!("planned-task-{id}").into(),
        (Role::Button, says),
        line,
        (12., false),
    )
    .debug_selector(move || selector)
    .on_click(cx.listener(move |this, _, window, cx| this.open_panel(id, window, cx)))
    .child(kit::priority(at, task.priority, line.p, cx))
    .when(middle, |row| row.child(kit::key(&task.key, &page)))
    .child(kit::task_title(&task.title, (task.closed, false), &page))
    .child(kit::status(at, &task.status, look, cx))
    .when(middle, |row| {
        let due = (task.due, task.closed, today());
        row.child(kit::due(at, due, &page, cx))
    })
    .child(kit::assignee(at, task.who.as_ref(), line.p, cx))
    .into_any_element()
}

/// The "…" button and what it offers.
fn menu(
    this: &mut Workspace,
    one: &Planned,
    may: bool,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Div {
    let page = tokens::page(p.mode);
    let id = SharedString::from(format!("planned-more-{}", one.row.id.as_uuid()));
    let look = Look {
        title: one.row.name.clone().into(),
        width: 230.,
        right: true,
        under: 30.,
    };
    let (row, dated) = (one.row.id, one.row.target.is_some());
    let (kind, shipped) = (one.row.kind, one.row.released.is_some());
    let menu = menu::under(
        this,
        &id,
        &look,
        |_| choices(row, kind, (may, dated, shipped)),
        p,
        cx,
    );
    let selector = format!("planned-more-{}", one.row.name);
    let open = menu.is_some();
    let hov = page.hov;
    let button: Stateful<Div> = div()
        .id(id.clone())
        .debug_selector(move || selector)
        .role(Role::Button)
        .aria_label(format!("More for {}", one.row.name))
        .aria_toggled(Toggled::from(open))
        .tab_index(0)
        .size(px(30.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(8.))
        .border_1()
        .border_color(transparent_black())
        .cursor_pointer()
        .hover(move |button| button.bg(hov))
        .focus_visible(|button| button.border_color(tokens::FOCUS_RING))
        .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
            this.press_menu(&id, event, window, cx);
        }))
        .child(ui::icon(Icon::More, 16., page.mu));
    div().relative().child(button).children(menu)
}

fn choices(
    id: MilestoneId,
    kind: MilestoneKind,
    (may, dated, shipped): (bool, bool, bool),
) -> Vec<Row> {
    let word = words(kind).one;
    let release = kind == MilestoneKind::Release;
    let add = Row::new("Add tasks…", move |this, window, cx| {
        this.add_tasks_to(id, window, cx);
    });
    let mut rows = vec![add.mark(Mark::Icon(Icon::Plus))];
    if may {
        let edit = Row::new(format!("Edit {word}…"), move |this, window, cx| {
            this.edit_planned(id, window, cx);
        });
        rows.push(edit.mark(Mark::Icon(Icon::Edit)));
    }
    if dated && !release {
        let show = Row::new("Show on the timeline", |this, window, cx| {
            this.open_timeline(window, cx);
        });
        rows.push(show.mark(Mark::Icon(Icon::Timeline)));
    }
    if release {
        if may && shipped {
            let back = Row::new("Not released after all", move |this, _, cx| {
                this.unship(id, cx);
            });
            rows.push(back.mark(Mark::Icon(Icon::Undo)));
        } else if may {
            let ship = Row::new("Mark as released", move |this, window, cx| {
                this.ship(id, window, cx);
            });
            rows.push(ship.mark(Mark::Icon(Icon::Release)));
        }
        let copy = Row::new("Copy release notes", move |this, _, cx| {
            this.copy_notes(id, cx);
        });
        rows.push(copy.mark(Mark::Icon(Icon::Copy)));
    }
    if may {
        let remove = Row::new(format!("Remove {word}…"), move |this, window, cx| {
            this.ask_to_remove_planned(id, window, cx);
        });
        rows.push(remove.mark(Mark::Icon(Icon::Trash)).ruled().danger());
    }
    rows
}
