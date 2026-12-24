//! My tasks as drawn: a project's page with this person's tasks from every project in it. The
//! header, toolbar, board and table are the project page's own; the workload, the compose bar and
//! what the bulk bar adds are here.
use domain::{Layout, logged_text};
use gpui_kit::{
    AnyElement, Div, Focusable, FontWeight, Role, SharedString, Stateful, Window,
    component::{input::Input, tooltip::Tooltip},
    div,
    prelude::*,
    svg, transparent_black,
};

use super::{
    super::{
        GroupBy, OpenFilter, OrderBy, ToggleLayout, Workspace, board,
        home::{empty, glow, overdue_note, strip, tasks_text},
        list,
        panel::Property,
        planning::today,
        project_header::{self, Fit},
        view_bar,
    },
    charts,
    menu::{self, Kind},
    work::{DAY_TARGET, Shown, Tab, stage_name},
};
use crate::{
    components::{
        charts::card,
        segmented::{self, Size},
    },
    icons::Icon,
    scale::px,
    spots,
    theme::{self, wave::zone},
    ui,
    ui::tokens,
};

/// A 32 px button of the compose bar; `pri` when `main`, else outlined. The caller adds its icon
/// and text.
fn button(
    id: &'static str,
    label: impl Into<SharedString>,
    main: bool,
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
        .h(px(32.))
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
fn square(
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

/// Where the page sits, its name with what is open, and the way to the Inbox, as a project's
/// header has its health and Invite. What is open goes when there is no room beside the name.
fn header(
    this: &mut Workspace,
    room: bool,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Option<Div> {
    let page = tokens::page(p.mode);
    let shown = this.work()?.shown();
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
    let summary = div()
        .id("work-summary")
        .role(Role::Label)
        .aria_label(sub.clone())
        .min_w_0()
        .truncate()
        .text_size(px(13.))
        .text_color(page.mu)
        .child(sub);
    let focus = this
        .sidebar
        .keyed(&SharedString::from("work-open-inbox"), cx);
    let inbox = project_header::end_button("work-open-inbox", "Open inbox", &focus, p)
        .on_click(cx.listener(|this, _, window, cx| this.open_inbox(window, cx)))
        .child(ui::icon(Icon::Chat, 15., p.text))
        .child(ui::words("Open inbox"));
    Some(project_header::heading(
        this.title.clone(),
        "My tasks".into(),
        room.then(|| summary.into_any_element())
            .into_iter()
            .collect(),
        vec![inbox.into_any_element()],
        &page,
    ))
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
    let (overdue, ink) = overdue_note(load.overdue, &page);
    let left = logged_text(DAY_TARGET.saturating_sub(shown.logged));
    vec![
        ui::figure_in(
            "Needs you now",
            tasks_text(load.overdue + load.today),
            Some(overdue),
            ink,
            ui::meter(
                &[
                    (of_six(load.overdue), tokens::MARK_LATE),
                    (of_six(load.today), tokens::MARK_DOING),
                ],
                p,
            ),
            p,
        ),
        ui::figure(
            "Next 7 days",
            tasks_text(load.week),
            Some(points_text(load.week_points)),
            ui::meter(&[(of_six(load.week), page.acc)], p),
            p,
        ),
        ui::figure(
            "Open",
            points_text(load.points),
            Some(format!("{} doing, {} review", load.doing, load.review)),
            ui::meter(
                &[
                    (of_all(load.review), tokens::MARK_REVIEW),
                    (of_all(load.doing), tokens::MARK_DOING),
                ],
                p,
            ),
            p,
        ),
        ui::figure(
            "Logged today",
            logged_text(shown.logged),
            Some(format!("{left} left")),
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

/// Board and List, the tabs of the list, then search, Group and New task, laid out as a project's
/// toolbar.
fn toolbar(
    this: &Workspace,
    fit: Fit,
    p: &theme::Palette,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> Option<Div> {
    let page = tokens::page(p.mode);
    let work = this.work()?;
    let layouts = [Layout::Board, Layout::List].into_iter().zip(&work.layouts);
    let layouts = segmented::track("layout", "Layout", Size::Large, p.mode).children(layouts.map(
        |(layout, focus)| {
            project_header::layout_tab(layout, work.layout == layout, focus, p).on_click(
                cx.listener(move |this, _, window, cx| this.show_layout(layout, window, cx)),
            )
        },
    ));
    let tabs = [
        (Tab::Assigned, "Assigned", "work-tab-assigned"),
        (Tab::Done, "Done", "work-tab-done"),
    ];
    let tabs = segmented::track("work-tabs", "My tasks", Size::Large, p.mode).children(
        tabs.into_iter()
            .zip(work.shown().counts)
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
    // The board has a column for what is done.
    let tabs = (work.layout == Layout::List).then_some(tabs);
    let by = match work.layout {
        Layout::List => ("Group: ", work.by.name()),
        Layout::Board => ("Sort: ", work.sort.name()),
    };
    let focus = &work.buttons[Kind::Group.at()];
    let icon = SharedString::from(Icon::GroupLines.path());
    let named = format!("{}{}", by.0, by.1);
    let shown = if fit == Fit::Tight {
        by.1.to_owned()
    } else {
        named.clone()
    };
    let group = view_bar::menu_button("work-group", shown, icon, focus, &page)
        .accessibility_label(named)
        .aria_expanded(work.menu.is_open(Kind::Group))
        .on_click(cx.listener(|this, _, window, cx| {
            this.toggle_work_menu(Kind::Group, window, cx);
        }));
    let (charted, focus) = &work.charts;
    let toggle =
        card::toggle("work-charts", *charted, focus, p).on_click(cx.listener(|this, _, _, cx| {
            if let Some(work) = this.work_mut() {
                work.charts.0 = !work.charts.0;
                cx.notify();
            }
        }));
    let bar = view_bar::frame("View")
        .child(view_bar::search_field(&work.search, &page))
        .child(toggle)
        .child(
            div()
                .relative()
                .flex_none()
                .child(group)
                .children(menu::render(this, Kind::Group, p, window, cx)),
        );
    let new = project_header::new_task("work-new", &this.list.new_issue, fit, p)
        .on_click(cx.listener(|this, _, window, cx| this.open_compose(None, window, cx)));
    let row = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(10.))
        .child(layouts)
        .children(tabs);
    Some(project_header::tool_rows(row, bar, Some(new), fit))
}

/// The bar a new task is typed in, with its project, its date and, from a board column, its status
/// (`MyTasks.dc.html:117`).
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
            .children(menu::render(this, kind, p, window, cx))
    };
    let project_button = button("work-project", format!("Project: {project}"), false, &page)
        .child(div().size(px(8.)).rounded_full().bg(colour))
        .child(project);
    let due_button = button("work-due", format!("Due: {due}"), false, &page)
        .child(ui::icon(Icon::Due, 14., page.tx))
        .child(due);
    let stage = compose.stage.map(|stage| {
        let name = stage_name(stage);
        div()
            .id("work-stage")
            .role(Role::Label)
            .aria_label(format!("Status: {name}"))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(7.))
            .text_size(px(13.))
            .text_color(page.tx2)
            .child(theme::status_icon("work-stage-icon", stage, cx))
            .child(name)
    });
    Some(
        div()
            .mx(px(28.))
            .mb(px(14.))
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
            .children(stage)
            .child(place(Kind::Project, project_button, cx))
            .child(place(Kind::Due, due_button, cx))
            .child(
                button("work-add", "Add task", true, &page)
                    .on_click(cx.listener(|this, _, window, cx| this.send_compose(window, cx)))
                    .child("Add task"),
            )
            .child(
                square("work-cancel", "Cancel", 32., Icon::Cancel, &page)
                    .on_click(cx.listener(|this, _, window, cx| this.close_compose(window, cx))),
            ),
    )
}

/// What My tasks adds to the bulk bar: status, priority, assignee, due date and sprint.
fn bulk_actions(
    this: &Workspace,
    p: &theme::Palette,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> Option<Vec<AnyElement>> {
    let page = tokens::page(p.mode);
    let work = this.work()?;
    let actions = [
        ("work-bulk-status", "Status", Property::Status),
        ("work-bulk-priority", "Priority", Property::Priority),
        ("work-bulk-assign", "Assign", Property::Assignee),
        ("work-bulk-due", "Due date", Property::Due),
        ("work-bulk-sprint", "Sprint", Property::Cycle),
    ];
    let action = |(id, name, property)| {
        let status = property == Property::Status;
        let button = list::bulk_action(id, name, &page)
            .when(status, |button| {
                button.track_focus(&work.buttons[Kind::Stage.at()])
            })
            .on_click(cx.listener(move |this, event, window, cx| {
                spots::click(event);
                let ids = this.aimed(window);
                this.change(ids, property, window, cx);
            }));
        div()
            .relative()
            .flex_none()
            .child(button)
            .child(spots::spot(None))
            .when(status, |place| {
                place.children(menu::render(this, Kind::Stage, p, window, cx))
            })
            .into_any_element()
    };
    Some(actions.map(action).into())
}

/// My tasks inside the screen's region.
pub(super) fn render(
    this: &mut Workspace,
    p: &theme::Palette,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    let page = tokens::page(p.mode);
    this.list.settle_drag(cx.has_active_drag());
    let held = this.active_row().is_some_and(|row| row.is_focused(window));
    this.refresh_work(cx);
    // A row that left (done, reassigned, folded away) takes its focus along; the page keeps the
    // keys.
    if held && this.selection().is_none() {
        this.focus_mine(window, cx);
    }
    let picked = this.list.chosen.len();
    let work = this.mine.as_mut()?.work.as_mut()?;
    let layout = work.layout;
    // The bulk bar's menu goes with the bar.
    if picked == 0 && work.menu.is_open(Kind::Stage) {
        work.menu.close();
    }
    let nothing = work.is_empty();
    let width = list::page_width(this, window);
    let cards = this
        .work()
        .and_then(|work| charts::render(work, (today(), width), p, window, cx));
    let top = project_header::frame()
        .child(zone("work-title", p, |p| {
            div().children(header(this, width >= 560., p, cx))
        }))
        .child(zone("work-load", p, |p| {
            div().children(
                (this.work())
                    .map(|work| strip("work-load", "Your workload", figures(work.shown(), p), p)),
            )
        }))
        .children(cards)
        .child(zone("work-toolbar", p, |p| {
            div().children(toolbar(this, Fit::of(width, 900.), p, window, cx))
        }));
    let compose = zone("work-compose", p, |p| {
        div().children(compose_bar(this, p, window, cx))
    });
    let main = list::frame().size_full().child(top).child(compose);
    let main = if layout == Layout::Board {
        main.child(board::body(this, cx))
    } else {
        let bulk = if picked > 0 {
            let more = bulk_actions(this, p, window, cx)?;
            Some(list::bulk_bar(picked, more, p, cx))
        } else {
            None
        };
        let empty = nothing.then(|| {
            let text = "Try a different filter or search.";
            empty("mine-empty", "Nothing here", text, &page).into_any_element()
        });
        main.children(bulk).child(list::table(this, empty, p, cx))
    };
    Some(main.into_any_element())
}

/// The keys that differ on My tasks: Shift+G groups and Shift+O sorts its list, Ctrl+B switches
/// List and Board, F searches.
pub(super) fn keys(region: Stateful<Div>, cx: &mut Context<Workspace>) -> Stateful<Div> {
    region
        .on_action(cx.listener(|this, _: &GroupBy, window, cx| this.open_group_menu(window, cx)))
        .on_action(cx.listener(|this, _: &OrderBy, window, cx| this.open_sort_menu(window, cx)))
        .on_action(cx.listener(|this, _: &ToggleLayout, window, cx| {
            let other = match this.work_layout() {
                Some(Layout::Board) => Layout::List,
                _ => Layout::Board,
            };
            this.show_layout(other, window, cx);
        }))
        .on_action(cx.listener(|this, _: &OpenFilter, window, cx| {
            if let Some(search) = this.work().map(|work| work.search.clone()) {
                search.update(cx, |state, cx| state.focus(window, cx));
            }
        }))
}
