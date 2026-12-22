//! My tasks as drawn: the workload, the toolbar, the compose bar and the grouped list, with the
//! bulk bar over it (`design/v3/source/MyTasks.dc.html:94-125`). `board.rs` draws the board.
use std::f32::consts::FRAC_PI_2;

use domain::logged_text;
use std::collections::HashSet;

use gpui_kit::{
    AnyElement, BoxShadow, Div, Focusable, FontWeight, Role, SharedString, Stateful,
    Transformation, Window,
    component::{input::Input, tooltip::Tooltip},
    div,
    prelude::*,
    radians, svg, transparent_black,
};

use super::{
    super::{
        ChooseAll, FoldAll, GroupBy, OpenFilter, ToggleChosen, ToggleLayout, Workspace,
        board::DraggedCard,
        home::{empty, fit, glow, heading, overdue_note, page_column, strip, tasks_text},
        panel::Property,
        planning::today,
    },
    Target, board,
    menu::{self, Kind, stage_icon},
    task::{Fit, Subs, lines, subs_of},
    work::{DAY_TARGET, Group, Key, Mark, Shown, Tab, Work},
};
use crate::{
    components::segmented::{self, Size},
    icons::Icon,
    motion,
    scale::px,
    spots, theme, ui,
    ui::tokens,
};

/// A button of the page: 36 px in the header and toolbar, 32 in the compose bar; `pri` when
/// `main`, else outlined. The caller adds its icon and text.
fn button(
    id: &'static str,
    label: impl Into<SharedString>,
    (height, main): (f32, bool),
    page: &tokens::PageColors,
) -> Stateful<Div> {
    let hov = page.hov;
    div()
        .id(id)
        .debug_selector(move || id.to_owned())
        .role(Role::Button)
        .aria_label(label)
        .tab_index(0)
        .flex_none()
        .h(px(height))
        .rounded(px(10.))
        .border_1()
        .focus_visible(|button| button.border_color(tokens::FOCUS_RING))
        .flex()
        .items_center()
        .gap(px(7.))
        .cursor_pointer()
        .whitespace_nowrap()
        .text_size(px(13.))
        .font_weight(FontWeight::MEDIUM)
        .map(|button| {
            if main {
                button
                    .px(px(13.))
                    .border_color(page.pri)
                    .bg(page.pri)
                    .text_color(page.onpri)
                    .hover(|button| button.opacity(0.88))
            } else {
                button
                    .px(px(12.))
                    .border_color(page.b2)
                    .bg(page.card)
                    .text_color(page.tx)
                    .hover(move |button| button.bg(hov))
            }
        })
}

/// A square button with one 15 px `mu` icon, `tx` under the pointer (`.ib`).
pub(super) fn square(
    id: impl Into<SharedString>,
    label: &'static str,
    size: f32,
    icon: Icon,
    page: &tokens::PageColors,
) -> Stateful<Div> {
    let id = id.into();
    let (hov, tx, selector) = (page.hov, page.tx, id.to_string());
    div()
        .id(id.clone())
        .group(id.clone())
        .debug_selector(move || selector.clone())
        .role(Role::Button)
        .aria_label(label)
        .tab_index(0)
        .flex_none()
        .size(px(size))
        .rounded(px(8.))
        .border_1()
        .border_color(transparent_black())
        .focus_visible(|button| button.border_color(tokens::FOCUS_RING))
        .hover(move |button| button.bg(hov))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .tooltip(move |window, cx| Tooltip::new(label).build(window, cx))
        .child(
            svg()
                .path(icon.path())
                .flex_none()
                .size(px(15.))
                .text_color(page.mu)
                .group_hover(id, move |icon| icon.text_color(tx)),
        )
}

/// "Workspace › My tasks", the title with what is open, and the way to the Inbox.
fn header(shown: &Shown, p: &theme::Palette, cx: &mut Context<Workspace>) -> Div {
    let page = tokens::page(p.mode);
    let tasks = if shown.load.open == 1 {
        "1 open task".to_owned()
    } else {
        format!("{} open tasks", shown.load.open)
    };
    let sub = if shown.projects == 1 {
        format!("{tasks} in 1 project")
    } else {
        format!("{tasks} in {} projects", shown.projects)
    };
    div()
        .flex()
        .flex_wrap()
        .items_end()
        .gap_x(px(16.))
        .gap_y(px(12.))
        .child(
            div()
                .flex_1()
                .min_w(px(240.))
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(ui::breadcrumb(
                    "work-path",
                    ["Workspace".into()],
                    "My tasks",
                    &page,
                ))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_x(px(10.))
                        .gap_y(px(8.))
                        .child(heading("My tasks".to_owned(), &page))
                        .child(
                            div()
                                .id("work-summary")
                                .role(Role::Label)
                                .aria_label(sub.clone())
                                .text_size(px(13.))
                                .text_color(page.mu)
                                .child(sub),
                        ),
                ),
        )
        .child(
            button("work-open-inbox", "Open inbox", (36., false), &page)
                .on_click(cx.listener(|this, _, window, cx| this.open_inbox(window, cx)))
                .child(ui::icon(Icon::Chat, 15., page.tx))
                .child("Open inbox"),
        )
}

/// "1 point", "5 points".
fn points_text(n: u32) -> String {
    if n == 1 {
        "1 point".to_owned()
    } else {
        format!("{n} points")
    }
}

/// The four figures (`MyTasks.dc.html:310`).
fn figures(shown: &Shown, p: &theme::Palette) -> Vec<Stateful<Div>> {
    let page = tokens::page(p.mode);
    let load = &shown.load;
    let of_six = |n: u32| ui::share(n.into(), 6);
    let of_all = |n: u32| ui::share(n.into(), load.points.into());
    let left = logged_text(DAY_TARGET.saturating_sub(shown.logged));
    vec![
        ui::stat(
            "Needs you now",
            tasks_text(load.overdue + load.today),
            overdue_note(load.overdue, &page),
            ui::meter(
                &[
                    (of_six(load.overdue), tokens::MARK_LATE),
                    (of_six(load.today), tokens::MARK_DOING),
                ],
                p,
            ),
            p,
        ),
        ui::stat(
            "Next 7 days",
            tasks_text(load.week),
            (points_text(load.week_points), page.mu),
            ui::meter(&[(of_six(load.week), page.acc)], p),
            p,
        ),
        ui::stat(
            "All open work",
            points_text(load.points),
            (
                format!("{} in progress, {} in review", load.doing, load.review),
                page.mu,
            ),
            ui::meter(
                &[
                    (of_all(load.review), tokens::MARK_REVIEW),
                    (of_all(load.doing), tokens::MARK_DOING),
                ],
                p,
            ),
            p,
        ),
        ui::stat(
            "Logged today",
            logged_text(shown.logged),
            (format!("{left} left"), page.mu),
            ui::meter(
                &[(
                    ui::share(shown.logged.into(), DAY_TARGET.into()),
                    tokens::MARK_DONE,
                )],
                p,
            ),
            p,
        ),
    ]
}

/// List or Board, as two pressed or raised icons.
fn views(
    work: &Work,
    page: &tokens::PageColors,
    mode: theme::Mode,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let views = [
        (false, "List", "work-view-list", Icon::ViewList),
        (true, "Board", "work-view-board", Icon::ViewBoard),
    ];
    segmented::track("work-views", "View", Size::Large, mode).children(
        views
            .into_iter()
            .zip(&work.views)
            .map(|((board, name, id, icon), focus)| {
                let on = work.board == board;
                segmented::tab(id.into(), name, on, focus, Size::Large, mode)
                    .w(px(32.))
                    .h(px(28.))
                    .px_0()
                    .tooltip(move |window, cx| Tooltip::new(name).build(window, cx))
                    .on_click(cx.listener(move |this, _, _, cx| this.show_board(board, cx)))
                    .child(ui::icon(icon, 15., if on { page.tx } else { page.mu }))
            }),
    )
}

/// Tabs, search, List or Board, Group and New task (`MyTasks.dc.html:107-116`).
fn toolbar(
    this: &Workspace,
    (counts, fit): ([usize; 2], Fit),
    p: &theme::Palette,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> Option<Div> {
    let page = tokens::page(p.mode);
    let work = this.work()?;
    let tabs = [
        (Tab::Assigned, "Assigned", "work-tab-assigned"),
        (Tab::Done, "Done", "work-tab-done"),
    ];
    let tabs = segmented::track("work-tabs", "My tasks", Size::Large, p.mode).children(
        tabs.into_iter()
            .zip(counts)
            .zip(&work.tabs)
            .map(|(((tab, name, id), count), focus)| {
                segmented::tab(
                    id.into(),
                    format!("{name}, {count}"),
                    work.tab == tab,
                    focus,
                    Size::Large,
                    p.mode,
                )
                .px(px(12.))
                .gap(px(7.))
                .on_click(cx.listener(move |this, _, _, cx| this.show_tab(tab, cx)))
                .child(name)
                .child(
                    div()
                        .font_features(theme::tabular())
                        .font_weight(FontWeight::NORMAL)
                        .text_size(px(12.))
                        .text_color(page.mu)
                        .child(count.to_string()),
                )
            }),
    );
    let searching = work.search.read(cx).focus_handle(cx).is_focused(window);
    let search = div()
        .flex_grow(if fit.snug { 0. } else { 1. })
        .flex_shrink(1.)
        .flex_basis(px(if fit.snug { 200. } else { 150. }))
        .min_w(px(150.))
        .h(px(36.))
        .px(px(12.))
        .rounded(px(10.))
        .border_1()
        .bg(page.card)
        .flex()
        .items_center()
        .gap(px(8.))
        .map(|field| glow(field, searching, page.b2, &page))
        .child(ui::icon(Icon::Search, 15., page.mu))
        .child(
            div().flex_1().min_w_0().child(
                Input::new(&work.search)
                    .aria_label("Search my tasks")
                    .appearance(false)
                    .p_0()
                    .text_size(px(13.)),
            ),
        );
    let by = format!("Group: {}", work.by.name());
    let group = div()
        .relative()
        .flex_none()
        .child(
            button("work-group", by.clone(), (36., false), &page)
                .track_focus(&work.buttons[Kind::Group.at()])
                .on_click(cx.listener(|this, _, window, cx| {
                    this.toggle_work_menu(Kind::Group, window, cx);
                }))
                .child(ui::icon(Icon::GroupLines, 15., page.tx))
                .child(by)
                .child(ui::icon(Icon::ChevronDown, 12., page.tx).opacity(0.6)),
        )
        .children(menu::render(this, Kind::Group, false, p, window, cx));
    let new = button("work-new", "New task", (36., true), &page)
        .on_click(cx.listener(|this, _, window, cx| {
            this.open_compose(None, Some(today()), window, cx);
        }))
        .child(ui::icon(Icon::Plus, 14., page.onpri))
        .child("New task");
    Some(
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(10.))
            .child(tabs)
            // Narrow, the gap is a row of its own, so the search starts the next one.
            .child(if fit.snug {
                div().flex_1()
            } else {
                div().w_full().h_0().my(px(-5.))
            })
            .child(search)
            .child(views(work, &page, p.mode, cx))
            .child(group)
            .child(new),
    )
}

/// The bar a new task is typed in, with its project and date (`MyTasks.dc.html:117`).
fn compose_bar(
    this: &Workspace,
    p: &theme::Palette,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> Option<Div> {
    let page = tokens::page(p.mode);
    let work = this.work()?;
    let compose = work.compose.as_ref()?;
    let (project, colour) = {
        let model = this.engine.model();
        let row = model.project(compose.project)?;
        (row.name.clone(), theme::hex(&row.color, p.accent))
    };
    let due = super::task::due_label(compose.due, false, today());
    let focused = compose.field.read(cx).focus_handle(cx).is_focused(window);
    let place = |kind: Kind, button: Stateful<Div>, cx: &mut Context<Workspace>| {
        div()
            .relative()
            .flex_none()
            .child(
                button
                    .track_focus(&work.buttons[kind.at()])
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.toggle_work_menu(kind, window, cx);
                    })),
            )
            .children(menu::render(this, kind, false, p, window, cx))
    };
    let project_button = button(
        "work-project",
        format!("Project: {project}"),
        (32., false),
        &page,
    )
    .child(div().size(px(8.)).rounded_full().bg(colour))
    .child(project);
    let due_button = button("work-due", format!("Due: {due}"), (32., false), &page)
        .child(ui::icon(Icon::Due, 14., page.tx))
        .child(due);
    Some(
        div()
            .py(px(8.))
            .pr(px(8.))
            .pl(px(16.))
            .rounded(px(14.))
            .border_1()
            .bg(page.card)
            .flex()
            .flex_wrap()
            .items_center()
            .gap_x(px(10.))
            .gap_y(px(8.))
            .map(|bar| glow(bar, focused, page.b1, &page))
            .child(ui::icon(Icon::PlusSmall, 16., page.mu))
            .child(
                div().flex_1().min_w(px(180.)).h(px(32.)).flex().child(
                    Input::new(&compose.field)
                        .aria_label("Task title")
                        .appearance(false)
                        .p_0()
                        .h_full()
                        .text_size(px(14.)),
                ),
            )
            .child(place(Kind::Project, project_button, cx))
            .child(place(Kind::Due, due_button, cx))
            .child(
                button("work-add", "Add task", (32., true), &page)
                    .on_click(cx.listener(|this, _, window, cx| this.send_compose(window, cx)))
                    .child("Add task"),
            )
            .child(
                square("work-cancel", "Cancel", 32., Icon::Cancel, &page)
                    .on_click(cx.listener(|this, _, window, cx| this.close_compose(window, cx))),
            ),
    )
}

/// A group's mark, name and count, for a list heading or a board column.
pub(super) fn group_name(group: &Group, p: &theme::Palette) -> [AnyElement; 3] {
    let page = tokens::page(p.mode);
    let late = group.key == Key::Due(domain::DueGroup::Overdue);
    let mark = match &group.mark {
        Mark::None => div().hidden().into_any_element(),
        Mark::Stage(at) => stage_icon(*at, p).into_any_element(),
        Mark::Dot(colour) => div()
            .flex_none()
            .size(px(8.))
            .rounded_full()
            .bg(theme::hex(colour, p.accent))
            .into_any_element(),
    };
    let name = div()
        .min_w_0()
        .truncate()
        .text_color(if late { page.bad_fg } else { page.tx })
        .child(group.name.clone())
        .into_any_element();
    let count = div()
        .font_weight(FontWeight::NORMAL)
        .font_features(theme::tabular())
        .text_color(page.mu)
        .child(group.ids.len().to_string())
        .into_any_element();
    [mark, name, count]
}

/// The + in a group's heading: the compose bar with the group's date or project.
pub(super) fn add_here(
    at: usize,
    group: &Group,
    size: f32,
    page: &tokens::PageColors,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let key = group.key;
    square(
        format!("work-add-{at}"),
        "Add a task here",
        size,
        Icon::PlusThin,
        page,
    )
    .on_click(cx.listener(move |this, _, window, cx| {
        let (project, due) = match key {
            Key::Due(group) => (None, group.date(today())),
            Key::Project(project) => (Some(project), Some(today())),
            Key::Stage(_) | Key::Priority(_) | Key::Finished => (None, Some(today())),
        };
        this.open_compose(project, due, window, cx);
    }))
}

/// Makes a group take dropped tasks, ringed in the accent while one is over it.
pub(super) fn takes_drops(
    element: Stateful<Div>,
    group: &Group,
    radius: f32,
    page: &tokens::PageColors,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let (key, acc) = (group.key, page.acc);
    if !key.takes() {
        return element;
    }
    let name = SharedString::from(format!("work-drop-{}", group.name));
    element
        .group(name.clone())
        .relative()
        .on_drop::<DraggedCard>(cx.listener(move |this, card: &DraggedCard, _, cx| {
            if let Some(work) = this.work_mut() {
                work.dragged = None;
            }
            this.put_in(&[card.id], key, cx);
            cx.notify();
        }))
        .child(
            div()
                .absolute()
                .inset_0()
                .rounded(px(radius))
                .border_2()
                .border_color(transparent_black())
                .group_drag_over::<DraggedCard>(name, move |ring| ring.border_color(acc)),
        )
}

/// One group of the list: its heading, which folds it, and its rows.
fn section(
    (at, last): (usize, bool),
    group: Group,
    folded: bool,
    (fit, subs): (Fit, Subs),
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let (key, count) = (group.key, group.ids.len());
    let toggle = div()
        .id(("work-fold", at))
        .debug_selector(move || format!("work-fold-{at}"))
        .role(Role::Button)
        .aria_label(format!("{}, {count}", group.name))
        .aria_expanded(!folded)
        .tab_index(0)
        .flex_1()
        .min_w_0()
        .h_full()
        .rounded(px(6.))
        .border_1()
        .border_color(transparent_black())
        .focus_visible(|button| button.border_color(tokens::FOCUS_RING))
        .flex()
        .items_center()
        .gap(px(8.))
        .cursor_pointer()
        .text_size(px(13.))
        .font_weight(FontWeight::SEMIBOLD)
        .on_click(cx.listener(move |this, _, _, cx| this.fold(key, cx)))
        .child(
            svg()
                .path(Icon::Fold.path())
                .flex_none()
                .size(px(13.))
                .text_color(page.mu)
                .with_transformation(Transformation::rotate(radians(if folded {
                    -FRAC_PI_2
                } else {
                    0.
                }))),
        )
        .children(group_name(&group, p));
    let head = div()
        .h(px(40.))
        .px(px(12.))
        .when(at == 0, |head| head.rounded_t(px(13.)))
        .when(last && folded, |head| head.rounded_b(px(13.)))
        .border_t_1()
        .border_color(page.line)
        .bg(page.thead)
        .flex()
        .items_center()
        .gap(px(8.))
        .child(toggle)
        .when(key != Key::Finished, |head| {
            head.child(add_here(at, &group, 28., &page, cx))
        });
    let base = div()
        .id(("work-group", at))
        .role(Role::List)
        .aria_label(format!("{}, {count}", group.name))
        .child(head);
    let base = takes_drops(base, &group, 0., &page, cx);
    base.when(!folded, |section| {
        section.child(lines(group.ids, fit, last, subs, cx))
    })
}

/// What the bulk bar changes: status, priority, assignee, due date and sprint.
fn bulk_actions(
    this: &Workspace,
    work: &Work,
    p: &theme::Palette,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> [Div; 5] {
    let page = tokens::page(p.mode);
    let hov = page.hov;
    [
        (
            "work-bulk-status",
            "Status",
            Icon::BulkStatus,
            Property::Status,
        ),
        (
            "work-bulk-priority",
            "Priority",
            Icon::BulkPriority,
            Property::Priority,
        ),
        (
            "work-bulk-assign",
            "Assign",
            Icon::BulkAssign,
            Property::Assignee,
        ),
        ("work-bulk-due", "Due date", Icon::Due, Property::Due),
        (
            "work-bulk-sprint",
            "Sprint",
            Icon::BulkSprint,
            Property::Cycle,
        ),
    ]
    .map(|(id, name, icon, property)| {
        let status = property == Property::Status;
        div()
            .relative()
            .flex_none()
            .child(
                div()
                    .id(id)
                    .debug_selector(move || id.to_owned())
                    .role(Role::Button)
                    .aria_label(name)
                    .tab_index(0)
                    .when(status, |button| {
                        button.track_focus(&work.buttons[Kind::Stage.at()])
                    })
                    .h(px(32.))
                    .px(px(9.))
                    .rounded(px(9.))
                    .border_1()
                    .border_color(transparent_black())
                    .focus_visible(|button| button.border_color(tokens::FOCUS_RING))
                    .hover(move |button| button.bg(hov))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .cursor_pointer()
                    .font_weight(FontWeight::MEDIUM)
                    .on_click(cx.listener(move |this, event, window, cx| {
                        spots::click(event);
                        let ids = this.aimed(window, cx);
                        this.change(ids, property, window, cx);
                    }))
                    .child(ui::icon(icon, 14., page.tx))
                    .child(name)
                    .child(spots::spot(None)),
            )
            .when(status, |place| {
                place.children(menu::render(this, Kind::Stage, true, p, window, cx))
            })
    })
}

/// "3 tasks selected", what can change them all, and the way out (`MyTasks.dc.html:153-155`).
fn bulk_bar(
    this: &Workspace,
    p: &theme::Palette,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> Option<Div> {
    let page = tokens::page(p.mode);
    let work = this.work().filter(|work| !work.chosen.is_empty())?;
    let text = format!("{} selected", work.chosen.len());
    let shadow = BoxShadow::new(px(0.), px(16.), page.pop_sh.into()).blur_radius(px(40.));
    let bar = div()
        .id("work-bulk")
        .role(Role::Toolbar)
        .aria_label("Selected tasks")
        .occlude()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(4.))
        .py(px(6.))
        .pr(px(6.))
        .pl(px(14.))
        .rounded(px(14.))
        .border_1()
        .border_color(page.b2)
        .bg(page.card)
        .shadow(vec![shadow])
        .text_size(px(13.))
        .text_color(page.tx)
        .child(
            div()
                .id("work-chosen")
                .role(Role::Status)
                .aria_label(text.clone())
                .pr(px(8.))
                .font_weight(FontWeight::MEDIUM)
                .whitespace_nowrap()
                .child(text),
        )
        .children(bulk_actions(this, work, p, window, cx))
        .child(
            square(
                "work-bulk-clear",
                "Clear selection",
                32.,
                Icon::Cancel,
                &page,
            )
            .on_click(cx.listener(|this, _, window, cx| this.clear_work(window, cx))),
        );
    Some(
        div()
            .absolute()
            .left(px(16.))
            .right(px(16.))
            .bottom(px(24.))
            .flex()
            .justify_center()
            .child(bar),
    )
}

/// My tasks inside the screen's region.
pub(super) fn render(
    this: &mut Workspace,
    p: &theme::Palette,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    let page = tokens::page(p.mode);
    let fit = fit(this, window);
    let shown = this.work_shown(cx)?;
    let order = this.work()?.order(&shown.groups);
    let screen = this.mine.as_mut()?;
    screen.settle(&order, window, cx);
    let scroll = screen.scroll.clone();
    let work = screen.work.as_mut()?;
    if !cx.has_active_drag() {
        work.dragged = None;
    }
    // A task that left the page, or was folded away, is no longer selected.
    if !work.chosen.is_empty() {
        let there: HashSet<Target> = order.iter().copied().collect();
        work.chosen.retain(|id| there.contains(&Target::Issue(*id)));
        // The bar's menu goes with the bar.
        if work.chosen.is_empty() {
            work.menu.take_if(|menu| menu.kind == Kind::Stage);
        }
    }
    let on_board = work.board;
    let folded = work.folded.clone();

    let head = header(&shown, p, cx);
    let figures = strip("work-load", "Your workload", figures(&shown, p), p);
    let toolbar = toolbar(this, (shown.counts, fit), p, window, cx)?;
    let compose = compose_bar(this, p, window, cx);
    let bulk = bulk_bar(this, p, window, cx);
    let none = shown.groups.is_empty();
    let body = if on_board && !none {
        board::render(this, &shown.groups, p, cx)?.into_any_element()
    } else {
        let last = shown.groups.len().saturating_sub(1);
        let subs = subs_of(&this.engine.model());
        let sections: Vec<Stateful<Div>> = shown
            .groups
            .into_iter()
            .enumerate()
            .map(|(at, group)| {
                let folded = folded.contains(&group.key);
                section((at, at == last), group, folded, (fit, subs.clone()), p, cx)
            })
            .collect();
        div()
            .id("work-list")
            .role(Role::Group)
            .aria_label("Tasks")
            .rounded(px(14.))
            .border_1()
            .border_color(page.b1)
            .bg(page.card)
            .children(sections)
            .when(none, |list| {
                list.child(empty(
                    "mine-empty",
                    "Nothing here",
                    "Try a different filter or search.",
                    &page,
                ))
            })
            .into_any_element()
    };
    Some(
        div()
            .relative()
            .size_full()
            .child(
                page_column("mine-page", fit)
                    .track_scroll(&scroll)
                    .child(head)
                    .child(motion::rise_over("work-in-load", figures, 0, 300))
                    .child(toolbar)
                    .children(compose)
                    .child(motion::rise_over("work-in-list", body, 60, 300)),
            )
            .children(bulk)
            .into_any_element(),
    )
}

/// The keys that work on My tasks alone: X and Ctrl+A select, Shift+G groups, Ctrl+B switches
/// List and Board, Z folds, F searches.
pub(super) fn keys(region: Stateful<Div>, cx: &mut Context<Workspace>) -> Stateful<Div> {
    region
        .on_action(cx.listener(|this, _: &ToggleChosen, window, cx| {
            if let Some(id) = this.focused_task(window) {
                this.choose(id, cx);
            }
        }))
        .on_action(cx.listener(|this, _: &ChooseAll, _, cx| this.choose_all_work(cx)))
        .on_action(cx.listener(|this, _: &GroupBy, window, cx| {
            this.toggle_work_menu(Kind::Group, window, cx);
        }))
        .on_action(cx.listener(|this, _: &ToggleLayout, _, cx| {
            let board = this.work().is_some_and(|work| work.board);
            this.show_board(!board, cx);
        }))
        .on_action(cx.listener(|this, _: &FoldAll, _, cx| this.fold_work(cx)))
        .on_action(cx.listener(|this, _: &OpenFilter, window, cx| {
            if let Some(search) = this.work().map(|work| work.search.clone()) {
                search.update(cx, |state, cx| state.focus(window, cx));
            }
        }))
}
