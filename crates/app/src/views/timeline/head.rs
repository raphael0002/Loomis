//! The top of the Timeline: the project's name and people, then the tabs, zoom, search and menus
//! (`Timeline.dc.html:121-134`).
use domain::{Layout, ProjectId};
use gpui_kit::{
    Div, SharedString, Window,
    base::A11yDisabledExt as _,
    component::{button::Button, tooltip::Tooltip},
    div,
    prelude::*,
};

use super::{
    super::{
        CreateIssue, Workspace,
        project_header::{health_pill, milestones_tab, project_health},
        sprints::{
            kit,
            menu::{self, Look, Row},
        },
        team,
    },
    ZOOMS, menus,
    plan::{Plan, Show},
};
use crate::{
    components::segmented::{self, Size},
    icons::Icon,
    scale::px,
    theme::Palette,
    ui::{self, tokens},
};

pub(super) fn render(
    this: &mut Workspace,
    project: ProjectId,
    plan: &Plan,
    window: &Window,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Div {
    div()
        .flex_none()
        .flex()
        .flex_col()
        .gap(px(18.))
        .px(px(28.))
        .pt(px(22.))
        .pb(px(16.))
        .child(title(this, project, p, cx))
        .child(toolbar(this, plan, window, p, cx))
}

fn title(
    this: &mut Workspace,
    project: ProjectId,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Div {
    let page = tokens::page(p.mode);
    let stack = team::stack(this, project, "timeline-team", p, cx);
    let (name, health) = {
        let model = this.engine.model();
        let name = model.project(project).map(|row| row.name.clone());
        (name.unwrap_or_default(), project_health(&model, project))
    };
    let new_task = this.list.can_create().then(|| {
        ui::primary("new-issue", "New task", &this.list.new_issue, p)
            .on_click(|_, window, cx| window.dispatch_action(Box::new(CreateIssue), cx))
            .child(ui::icon(Icon::Plus, 14., p.on_primary))
            .child(ui::words("New task"))
    });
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
                    "timeline-crumbs",
                    [this.title.clone()],
                    name.clone(),
                    &page,
                ))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_x(px(10.))
                        .gap_y(px(8.))
                        .child(kit::title("timeline-title", name, &page))
                        .children(health.map(|health| health_pill(health, p))),
                ),
        )
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(10.))
                .child(stack)
                .children(new_task),
        )
}

fn toolbar(
    this: &mut Workspace,
    plan: &Plan,
    window: &Window,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Div {
    let page = tokens::page(p.mode);
    let search = this.timeline.as_ref().map(|screen| {
        kit::search_field(
            ("timeline-search", "Search tasks"),
            (&screen.search, 200.),
            window,
            &page,
            cx,
        )
    });
    // Under 780 px of page the row breaks before the search, which takes the room left
    // (`.sp` and `.sf`, `Timeline.dc.html`).
    let two_rows = this.page_width(window) <= 780.;
    let search = search.map(|field| field.when(two_rows, |field| field.flex_1().min_w(px(150.))));
    let space = if two_rows {
        div().w_full().h_0().my(px(-5.))
    } else {
        div().flex_1()
    };
    let active = [Show::OnlyMine, Show::HideDone]
        .into_iter()
        .filter(|show| this.shows(*show))
        .count();
    let filter = if active == 0 {
        "Filter".to_owned()
    } else {
        format!("Filter · {active}")
    };
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(10.))
        .child(tabs(this, p, cx))
        .child(zoom(this, p, cx))
        .children(conflicts(this, plan, p, cx))
        .child(space)
        .children(search)
        .child(menu_button(
            this,
            Drop {
                id: "timeline-filter",
                label: "Filter",
                text: filter,
                icon: Icon::Lines,
                title: "Show",
                width: 220.,
            },
            menus::filters,
            p,
            cx,
        ))
        .child(menu_button(
            this,
            Drop {
                id: "timeline-display",
                label: "Display",
                text: "Display".to_owned(),
                icon: Icon::Sort,
                title: "Show on the timeline",
                width: 290.,
            },
            menus::display,
            p,
            cx,
        ))
}

/// Board and List are the project's own page; Timeline is this one.
fn tabs(this: &Workspace, p: &Palette, cx: &mut Context<Workspace>) -> gpui_kit::Stateful<Div> {
    let tab = |name: &'static str, at: usize| {
        let id = SharedString::from(format!("layout-{name}"));
        let focus = &this.layout_tabs[at];
        segmented::tab(id, name, name == "Timeline", focus, Size::Large, p.mode)
            .min_w(px(84.))
            .child(name)
    };
    let to = |layout: Layout| {
        cx.listener(move |this, _, window, cx| {
            this.close_timeline(window, cx);
            this.set_layout(layout, window, cx);
            cx.notify();
        })
    };
    segmented::track("layout", "Layout", Size::Large, p.mode)
        .child(tab("Board", 1).on_click(to(Layout::Board)))
        .child(tab("List", 0).on_click(to(Layout::List)))
        .child(tab("Timeline", 2))
        .child(milestones_tab(&this.layout_tabs[3], p, cx).min_w(px(84.)))
}

fn zoom(this: &mut Workspace, p: &Palette, cx: &mut Context<Workspace>) -> gpui_kit::Stateful<Div> {
    let page = tokens::page(p.mode);
    let zoom = this.timeline.as_ref().map_or(0, |screen| screen.zoom);
    let mut step = |name: &'static str, icon: Icon, to: Option<usize>| {
        let id = SharedString::from(name.to_lowercase().replace(' ', "-"));
        let focus = this.sidebar.keyed(&id, cx);
        let ink = if to.is_some() { page.mu } else { page.b4 };
        segmented::tab(id, name, false, &focus, Size::Large, p.mode)
            .role(gpui_kit::Role::Button)
            .w(px(32.))
            .px_0()
            .tooltip(move |window, cx| Tooltip::new(name).build(window, cx))
            .child(ui::icon(icon, 15., ink))
            .map(|button| match to {
                Some(to) => button
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.zoom_timeline(to, None, cx);
                    }))
                    .into_any_element(),
                None => button
                    .cursor_default()
                    .a11y_disabled(true)
                    .into_any_element(),
            })
    };
    let out = step("Zoom out", Icon::ZoomOut, zoom.checked_sub(1));
    let into = Some(zoom + 1).filter(|zoom| *zoom < ZOOMS.len());
    let into = step("Zoom in", Icon::ZoomIn, into);
    let focus = this.sidebar.keyed(&"timeline-today".into(), cx);
    let today = segmented::tab(
        "timeline-today".into(),
        "Today",
        true,
        &focus,
        Size::Large,
        p.mode,
    )
    .role(gpui_kit::Role::Button)
    .px(px(12.))
    .on_click(cx.listener(move |this, _, _, cx| this.zoom_timeline(zoom, None, cx)))
    .child("Today");
    segmented::track("timeline-zoom", "Zoom", Size::Large, p.mode)
        .role(gpui_kit::Role::Group)
        .child(out)
        .child(today)
        .child(into)
}

/// The red button that counts the links the dates break.
fn conflicts(
    this: &mut Workspace,
    plan: &Plan,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Option<Div> {
    let count = i32::try_from(plan.conflicts.len()).unwrap_or(i32::MAX);
    if count == 0 {
        return None;
    }
    let page = tokens::page(p.mode);
    let id = "timeline-conflicts";
    let focus = this.sidebar.keyed(&id.into(), cx);
    let button = opener(ui::outlined(id, "Date conflicts", &focus, p), id, cx)
        .border_color(gpui_kit::transparent_black())
        .bg(page.bad_bg)
        .text_color(page.bad_fg)
        .child(ui::icon(Icon::Conflict, 15., page.bad_fg))
        .child(ui::words(super::plan::count(count, "conflict")))
        .child(ui::icon(Icon::ChevronDown, 12., page.bad_fg));
    let look = Look {
        title: "These dates break a link".into(),
        width: 400.,
        right: false,
        under: 36.,
    };
    let menu = menu::under(
        this,
        id,
        &look,
        |_| menus::conflicts(&plan.conflicts),
        p,
        cx,
    );
    Some(div().relative().child(button).children(menu))
}

fn opener(button: Button, id: &'static str, cx: &mut Context<Workspace>) -> Button {
    button
        .px(px(12.))
        .rounded(px(10.))
        .gap(px(7.))
        .on_click(cx.listener(move |this, event, window, cx| {
            this.press_menu(&id.into(), event, window, cx);
        }))
}

struct Drop {
    id: &'static str,
    label: &'static str,
    text: String,
    icon: Icon,
    title: &'static str,
    width: f32,
}

fn menu_button(
    this: &mut Workspace,
    drop: Drop,
    rows: fn(&Workspace) -> Vec<Row>,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Div {
    let page = tokens::page(p.mode);
    let id = drop.id;
    let focus = this.sidebar.keyed(&id.into(), cx);
    let button = opener(ui::outlined(id, drop.label, &focus, p), id, cx)
        .bg(page.card)
        .border_color(page.b2)
        .child(ui::icon(drop.icon, 15., page.tx))
        .child(ui::words(drop.text))
        .child(ui::icon(Icon::ChevronDown, 12., page.tx.opacity(0.6)));
    let look = Look {
        title: drop.title.into(),
        width: drop.width,
        right: true,
        under: 36.,
    };
    let menu = menu::under(this, id, &look, rows, p, cx);
    div().relative().child(button).children(menu)
}
