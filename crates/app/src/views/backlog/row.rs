//! One task on the Backlog page. It can be ticked, dragged to another place or group, and sent to
//! the next sprint or back with its button.
use std::rc::Rc;

use domain::{CycleId, IssueId};
use gpui_kit::{AnyElement, Div, Role, SharedString, Stateful, div, prelude::*, transparent_black};

use super::{Item, Kind, act::Place};
use crate::{
    components::priority::edge,
    icons::Icon,
    scale::px,
    ui::{self, tokens},
    views::{
        Workspace,
        board::DraggedCard,
        panel::type_label,
        planning::today,
        sprints::{
            kit,
            lines::{Line, Rows, lines},
            picks::{check, glyph},
        },
    },
};

/// Where a row stands: the page's width, its group, and the sprint its button plans it into.
type Spot = (f32, Option<CycleId>, Option<(CycleId, String)>);

/// The rows of one group, and which they are.
pub(super) fn rows(
    items: Vec<Rc<Item>>,
    spot: Spot,
    may_plan: bool,
    cx: &mut Context<Workspace>,
) -> (Vec<IssueId>, AnyElement) {
    let ids = items.iter().map(|item| item.id).collect();
    let rows = Rows {
        items,
        height: kit::ROW,
        id: |item: &Rc<Item>| item.id,
        walk: |this| this.backlog.as_mut().map(|screen| &mut screen.walk),
    };
    let drawn = lines(
        rows,
        move |this, item, line, cx| row(this, item, line, (&spot, may_plan), cx),
        cx,
    );
    (ids, drawn)
}

/// The type's tile: star, bug or wrench.
fn type_tile(item: &Item, page: &tokens::PageColors) -> Stateful<Div> {
    let (icon, fill, ink) = match Kind::of(item.kind) {
        Kind::Bug => (Icon::TypeBug, page.bad_bg, page.bad_fg),
        Kind::Chore => (Icon::TypeChore, page.seg, page.tx3),
        Kind::Feature | Kind::All => (Icon::TypeFeature, page.info_bg, page.info_fg),
    };
    div()
        .id(SharedString::from(format!("type-{}", item.key)))
        .role(Role::Image)
        .aria_label(type_label(item.kind))
        .flex_none()
        .size(px(24.))
        .rounded(px(7.))
        .bg(fill)
        .flex()
        .items_center()
        .justify_center()
        .child(ui::icon(icon, 13., ink))
}

/// Plan in the next sprint, or move back to the backlog.
fn move_button(
    item: &Item,
    to: Option<(CycleId, String)>,
    page: &tokens::PageColors,
    cx: &mut Context<Workspace>,
) -> ui::Button {
    let (id, key) = (item.id, &item.key);
    let sprint = to.as_ref().map(|(sprint, _)| *sprint);
    let (selector, label, icon) = to.map_or_else(
        || {
            let label = "Move back to the backlog".to_owned();
            (format!("unplan-{key}"), label, Icon::ArrowLeft)
        },
        |(_, name)| (format!("plan-{key}"), format!("Plan in {name}"), Icon::Send),
    );
    glyph(selector.into(), label, icon, page)
        .tab_stop(false)
        .border_1()
        .border_color(page.b2)
        .bg(page.card)
        .on_click(cx.listener(move |this, _, _, cx| {
            cx.stop_propagation();
            let to = Place {
                sprint,
                before: None,
            };
            this.move_items(&[id], to, cx);
        }))
}

fn row(
    this: &mut Workspace,
    item: &Rc<Item>,
    line: &Line,
    ((width, group, target), may_plan): (&Spot, bool),
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let page = tokens::page(line.p.mode);
    let (id, group) = (item.id, *group);
    let at = (id, item.key.as_str());
    let (picked, lifted) = this.backlog.as_ref().map_or((false, false), |screen| {
        let dragged = screen.drag.filter(|_| cx.has_active_drag());
        let picked = screen.walk.picked.contains(&id);
        let along = dragged.is_some_and(|drag| picked && screen.walk.picked.contains(&drag));
        (picked, along || dragged == Some(id))
    });
    let tracking = {
        let model = this.engine.model();
        model.running_timer().is_some_and(|timer| timer.issue == id)
    };
    let (middle, wide) = (*width > 720., *width >= 1100.);
    let movable = may_plan && !item.done;
    let button = (movable && (group.is_some() || target.is_some()))
        .then(|| move_button(item, target.clone(), &page, cx));
    let label = item.label.as_ref().filter(|_| wide);
    let row = kit::row(
        format!("plan-row-{id}").into(),
        (Role::ListItem, format!("{} {}", item.key, item.title)),
        line,
        (12., picked),
    )
    .debug_selector({
        let key = item.key.clone();
        move || format!("backlog-{key}")
    })
    .on_click(cx.listener(move |this, _, window, cx| this.open_panel(id, window, cx)))
    .children(edge(
        "row-edge",
        domain::urgency(item.priority, item.done, item.due, today()),
        0.,
        line.p.mode,
    ))
    .when(middle, |row| {
        row.child(kit::grip(line.focused && movable, &page))
    })
    .child(check(at, picked, line.focused, &page, cx))
    .child(kit::priority(at, item.priority, line.p, cx))
    .child(type_tile(item, &page))
    .when(middle, |row| row.child(kit::key(&item.key, &page)))
    .child(kit::task_title(&item.title, (item.done, tracking), &page))
    .children(label.map(|label| kit::chip(label, &page)))
    .when(middle && group.is_some(), |row| {
        let look = page.status_pills[item.status.1];
        row.child(kit::status(at, &item.status.0, look, cx))
    })
    .when(middle, |row| {
        row.child(kit::estimate(at, item.points, &page, cx))
    })
    .child(kit::assignee(at, item.who.as_ref(), line.p, cx))
    // Keeps the columns in line where a row has no button.
    .child(div().flex_none().w(px(28.)).children(button))
    .when(lifted, |row| row.opacity(0.4));
    let row = if may_plan {
        lands(row, (id, group), &page, cx)
    } else {
        row
    };
    if !movable {
        return row.into_any_element();
    }
    let moving = this.backlog.as_ref().map_or(1, |screen| {
        let picked = &screen.walk.picked;
        if picked.contains(&id) {
            picked.len()
        } else {
            1
        }
    });
    // Says how many come along with it.
    let title = match moving {
        1 => item.title.clone(),
        n => format!("{} and {} more", item.title, n - 1),
    };
    let dragged = DraggedCard::new(id, &item.key.clone().into(), &title.into());
    let workspace = cx.entity();
    row.on_drag(dragged.in_row(), move |card, _, _, cx| {
        workspace.update(cx, |this, _| {
            if let Some(screen) = &mut this.backlog {
                screen.drag = Some(id);
            }
        });
        cx.new(|_| card.clone())
    })
    .into_any_element()
}

/// A task dropped on the row goes before it; a line over the row shows where.
fn lands(
    row: Stateful<Div>,
    (id, group): (IssueId, Option<CycleId>),
    page: &tokens::PageColors,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let ink = page.acc;
    row.child(
        div()
            .absolute()
            .inset_0()
            .border_t_2()
            .border_color(transparent_black())
            .drag_over::<DraggedCard>(move |line, card, _, _| {
                if card.id == id {
                    line
                } else {
                    line.border_color(ink)
                }
            }),
    )
    .on_drop::<DraggedCard>(cx.listener(move |this, card, _, cx| {
        let to = Place {
            sprint: group,
            before: Some(id),
        };
        this.drop_items(card, to, cx);
    }))
}
