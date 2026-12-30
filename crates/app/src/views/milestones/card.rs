//! The parts of one milestone or release: its line in the list, how far it is, its day, its menu
//! and the lines of its tasks.
use crate::ui::Clickable as _;
use std::{collections::HashMap, rc::Rc};

use domain::{Day, IssueId, MilestoneId, MilestoneKind, Priority, Reach, StatusCategory, UserId};
use gpui_kit::{
    AnyElement, ClickEvent, Div, FontWeight, MouseButton, MouseDownEvent, Rgba, Role, SharedString,
    Stateful, Toggled, Window, canvas, div, prelude::*, transparent_black,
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
            lines::Line,
            menu::{self, Look, Mark, Row},
        },
    },
};

/// How tall a line of the list is.
pub(super) const ROW: f32 = 60.;

/// The menu a right press opens.
const RIGHT_MENU: &str = "planned-menu";

pub(super) struct Task {
    pub(super) id: IssueId,
    key: String,
    title: String,
    priority: Priority,
    status: String,
    /// The status's place in the pills' colours.
    pub(super) slot: usize,
    pub(super) closed: bool,
    due: Option<Day>,
    pub(super) who: Option<Person>,
}

/// `rows` as the page lists them: open ones first.
pub(super) fn tasks(
    model: &client::Model,
    rows: &[&IssueRow],
    slots: &HashMap<UserId, ui::Face>,
) -> Vec<Rc<Task>> {
    let states: HashMap<_, _> = model.states().map(|state| (state.id, state)).collect();
    let mut tasks: Vec<_> = rows
        .iter()
        .filter_map(|issue| {
            let state = states.get(&issue.state)?;
            let who = issue.assignee.and_then(|user| model.member(user));
            Some(Rc::new(Task {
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
            }))
        })
        .collect();
    tasks.sort_by_key(|task| task.closed);
    tasks
}

/// "Jan 5 · in 8 days", "Jan 5 · 3 days late", "Released Jan 5", and its ink.
pub(super) fn when(one: &Planned, page: &tokens::PageColors) -> (String, Rgba) {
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

/// "6 of 10 tasks done", "No tasks yet", for the screen reader.
fn count(one: &Planned) -> String {
    match (one.done, one.total) {
        (_, 0) if one.row.released.is_some() => "No tasks".to_owned(),
        (_, 0) => "No tasks yet".to_owned(),
        (done, 1) => format!("{done} of 1 task done"),
        (done, total) => format!("{done} of {total} tasks done"),
    }
}

/// How much is done, as a ring; a tick once it is reached.
pub(super) fn ring(one: &Planned, size: f32, page: &tokens::PageColors) -> Div {
    let part = |count: u32| f32::from(u16::try_from(count).unwrap_or(u16::MAX));
    let reached = one.reach == Reach::Reached;
    let share = if reached {
        1.
    } else {
        part(one.done) / part(one.total.max(1))
    };
    let ink = match one.reach {
        Reach::Reached => page.ok_fg,
        Reach::Late => page.bad_fg,
        Reach::Upcoming | Reach::Undated => page.acc,
    };
    let (arcs, track) = ([(share, ink)], page.track);
    let band = Band {
        radius: size.mul_add(0.5, -2.),
        width: 3.,
        round: true,
    };
    div()
        .relative()
        .flex_none()
        .size(px(size))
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
        .when(reached, |ring| {
            ring.child(ui::icon(Icon::Check, size * 0.46, ink))
        })
}

/// One line of the list: its name, its day and how far it is. A press shows it beside the list, a
/// right press its menu.
pub(super) fn draw(
    this: &mut Workspace,
    one: &Rc<Planned>,
    line: &Line,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let page = tokens::page(line.p.mode);
    let id = one.row.id;
    let on = (this.milestones.as_ref()).is_some_and(|screen| screen.shown == Some(id));
    let (when, ink) = when(one, &page);
    let name = SharedString::from(one.row.name.clone());
    let about = one.row.description.clone();
    let says = [name.to_string(), count(one), when.clone(), about];
    let says: Vec<_> = says.into_iter().filter(|part| !part.is_empty()).collect();
    let selector = format!("planned-{name}");
    let hov = page.row_hov_card;
    let bar = div()
        .absolute()
        .left_0()
        .top(px(16.))
        .bottom(px(16.))
        .w(px(3.))
        .rounded_full()
        .bg(page.acc);
    let figures = (one.total > 0).then(|| {
        div()
            .flex_none()
            .text_size(px(12.5))
            .font_features(theme::tabular())
            .text_color(page.tx3)
            .child(format!("{}/{}", one.done, one.total))
    });
    div()
        .id(SharedString::from(format!("planned-{}", id.as_uuid())))
        .debug_selector(move || selector)
        .role(Role::Button)
        .aria_label(says.join(". "))
        .aria_selected(on)
        .track_focus(line.focus)
        .relative()
        .w_full()
        .h(px(ROW))
        .px(px(12.))
        .flex()
        .items_center()
        .gap(px(12.))
        .rounded(px(10.))
        .border_1()
        .border_color(transparent_black())
        .clickable()
        .map(|row| {
            if on {
                row.bg(page.row_sel).child(bar)
            } else {
                row.hover(move |row| row.bg(hov))
            }
        })
        .focus_visible(|row| row.border_color(tokens::FOCUS_RING))
        .on_click(cx.listener(move |this, _, _, cx| this.choose_planned(Some(id), cx)))
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                cx.stop_propagation();
                if let Some(screen) = &mut this.milestones {
                    screen.aim = Some((id, event.position));
                }
                this.open_page_menu(&RIGHT_MENU.into(), window, cx);
            }),
        )
        .child(ring(one, 24., &page))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(3.))
                .child(
                    div()
                        .truncate()
                        .text_size(px(14.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(page.tx)
                        .child(name),
                )
                .child(
                    div()
                        .truncate()
                        .text_size(px(12.5))
                        .font_features(theme::tabular())
                        .text_color(ink)
                        .child(when),
                ),
        )
        .children(figures)
        .into_any_element()
}

pub(super) fn add_button(
    one: &Planned,
    page: &tokens::PageColors,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let id = one.row.id;
    form::button(
        format!("planned-add-{}", id.as_uuid()),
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

pub(super) fn task_row(
    _: &mut Workspace,
    task: &Rc<Task>,
    line: &Line,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let page = tokens::page(line.p.mode);
    let id = task.id;
    let at = (id, task.key.as_str());
    let (middle, look) = (line.width > 560., page.status_pills[task.slot]);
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

/// The menu of the one that was pressed with the right button.
pub(super) fn right_menu(
    this: &mut Workspace,
    all: &[Rc<Planned>],
    may: bool,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    let (id, at) = this.milestones.as_ref()?.aim?;
    let row = &all.iter().find(|one| one.row.id == id)?.row;
    let look = Look {
        title: row.name.clone().into(),
        width: 230.,
        right: false,
        under: 0.,
    };
    let state = (may, row.target.is_some(), row.released.is_some());
    let kind = row.kind;
    let rows = |_: &Workspace| choices(id, kind, state);
    menu::at(this, (RIGHT_MENU, at), &look, None, rows, p, cx)
}

/// The "…" button and what it offers.
pub(super) fn menu(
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
        .clickable()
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
