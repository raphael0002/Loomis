//! The collapsed sidebar: a 68 px rail of icons, each named in a tooltip.
use crate::keys::hint;
use crate::scale::px;
use crate::ui::Clickable as _;
use crate::ui::tokens;
use gpui_kit::{
    Div, ElementId, FocusHandle, Role, SharedString, Stateful, Window, div, prelude::*,
};

use domain::{clock_text, seconds_clock_text};

use super::{
    PEOPLE_PAGE, Workspace, page_stops, projects, tip,
    title_bar::{self, Menu},
    walked,
};
use crate::{
    icons::Icon,
    theme::{self, Palette},
    ui,
    views::{
        ColumnLeft, ColumnRight, CreateIssue, OpenChat, OpenHome, OpenInbox, OpenInsights,
        OpenMyIssues, OpenPeople, OpenReports, OpenTimesheet, OpenWork, ToggleSidebar, mine::Kind,
        planning::issue_key, time::Run,
    },
};

/// A 40 × 36 icon button; the open page is filled.
fn button(
    id: &'static str,
    label: &'static str,
    glyph: Icon,
    current: bool,
    focus: &FocusHandle,
    p: &Palette,
) -> Stateful<Div> {
    let (fill, ring) = (
        if current {
            tokens::sidebar(p.mode).act
        } else {
            tokens::sidebar(p.mode).hov
        },
        crate::ui::tokens::FOCUS_RING,
    );
    let control = div()
        .id(id)
        .debug_selector(move || id.to_owned())
        .role(Role::Button)
        .aria_label(label)
        .when(current, |control| control.aria_description("Current page"))
        .track_focus(focus)
        .relative()
        .flex_none()
        .w(px(40.))
        .h(px(36.))
        .rounded(px(9.))
        .border_1()
        .border_color(gpui_kit::transparent_black())
        .flex()
        .items_center()
        .justify_center()
        .clickable()
        .when(current, |b| b.bg(tokens::sidebar(p.mode).act))
        .child(ui::hover_fill(
            (ElementId::from(id), "fill"),
            9.,
            fill.opacity(0.),
            fill,
        ))
        .focus_visible(move |style| style.border_color(ring))
        .child(ui::icon(
            glyph,
            16.,
            if current {
                tokens::sidebar(p.mode).tx
            } else {
                tokens::sidebar(p.mode).mu
            },
        ));
    let name = label.split(',').next().unwrap_or(label);
    tip(control, name.to_owned())
}

/// The primary Create task button.
fn create_button(focus: &FocusHandle, p: &Palette) -> Stateful<Div> {
    let ring = crate::ui::tokens::FOCUS_RING;
    tip(
        div()
            .id("rail-create")
            .debug_selector(|| "rail-create".to_owned())
            .role(Role::Button)
            .aria_label("Create task, C")
            .track_focus(focus)
            .flex_none()
            .w(px(40.))
            .h(px(36.))
            .mb(px(10.))
            .rounded(px(9.))
            .border_1()
            .border_color(gpui_kit::transparent_black())
            .relative()
            .flex()
            .items_center()
            .justify_center()
            .clickable()
            .focus_visible(move |style| style.border_color(ring))
            .on_click(|_, window, cx| window.dispatch_action(Box::new(CreateIssue), cx))
            .child(ui::hover_fill(
                "rail-create-fill",
                9.,
                tokens::sidebar(p.mode).pri,
                crate::motion::lerp_color(
                    tokens::sidebar(p.mode).pri,
                    tokens::sidebar(p.mode).on_pri,
                    0.12,
                ),
            ))
            .child(ui::icon(Icon::Plus, 16., tokens::sidebar(p.mode).on_pri)),
        "Create task",
    )
}

/// The bordered button that opens the full sidebar.
fn expand_button(focus: &FocusHandle, p: &Palette) -> Stateful<Div> {
    button(
        "expand-sidebar",
        hint("Expand sidebar, Ctrl+\\"),
        Icon::SidebarExpand,
        false,
        focus,
        p,
    )
    .border_color(tokens::sidebar(p.mode).ctl_bd)
    .bg(tokens::sidebar(p.mode).ctl)
    .on_click(|_, window, cx| window.dispatch_action(Box::new(ToggleSidebar), cx))
}

/// The unread dot of Inbox and Chat, ringed in the rail's background.
fn unread_dot(p: &Palette) -> Div {
    div()
        .absolute()
        .top(px(6.))
        .right(px(8.))
        .size(px(7.))
        .rounded_full()
        .bg(theme::UNREAD)
        .border(px(1.5))
        .border_color(tokens::sidebar(p.mode).bg)
}

/// How the Inbox and the Chat are named, by whether something is unread there.
const fn told(inbox: bool, chat: bool) -> [&'static str; 2] {
    [
        if inbox {
            "Notifications, unread, G then I"
        } else {
            "Notifications, G then I"
        },
        if chat {
            "Chat, unread, G then C"
        } else {
            "Chat, G then C"
        },
    ]
}

fn people(on: bool, stop: &FocusHandle, p: &Palette) -> Stateful<Div> {
    let button = button(
        "rail-people",
        "People, G then P",
        Icon::NavMembers,
        on,
        stop,
        p,
    );
    button.on_click(|_, window, cx| window.dispatch_action(Box::new(OpenWork), cx))
}

/// The main pages, one Tab stop.
fn pages(
    this: &Workspace,
    p: &Palette,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let stops = page_stops(this, &this.sidebar.rail_pages, window);
    let counts = this.waiting_counts();
    let (unread, to_me) = (counts.activity > 0, counts.to_me > 0);
    let told = told(unread, to_me);
    let people = this
        .has_work_page()
        .then(|| people(this.work.is_some(), &stops[PEOPLE_PAGE], p));
    let nav = [
        button(
            "rail-home",
            "Home, G then H",
            Icon::Home,
            this.showing(Kind::Home),
            &stops[0],
            p,
        )
        .on_click(|_, window, cx| window.dispatch_action(Box::new(OpenHome), cx)),
        button(
            "rail-inbox",
            told[0],
            Icon::Inbox,
            this.on_inbox(),
            &stops[1],
            p,
        )
        .on_click(|_, window, cx| window.dispatch_action(Box::new(OpenInbox), cx))
        .when(unread, |b| b.child(unread_dot(p))),
        button(
            "rail-chat",
            told[1],
            Icon::Chat,
            this.on_chat(),
            &stops[2],
            p,
        )
        .on_click(|_, window, cx| window.dispatch_action(Box::new(OpenChat), cx))
        .when(to_me, |b| b.child(unread_dot(p))),
        button(
            "rail-my-issues",
            "My tasks, G then M",
            Icon::Tasks,
            this.showing(Kind::MyIssues),
            &stops[3],
            p,
        )
        .on_click(|_, window, cx| window.dispatch_action(Box::new(OpenMyIssues), cx)),
        button(
            "rail-timesheet",
            "Timesheet, G then T",
            Icon::Clock,
            this.timesheet.is_some(),
            &stops[4],
            p,
        )
        .on_click(|_, window, cx| window.dispatch_action(Box::new(OpenTimesheet), cx)),
        button(
            "rail-reports",
            "Reports, G then R",
            Icon::Reports,
            this.reports.is_some(),
            &stops[5],
            p,
        )
        .on_click(|_, window, cx| window.dispatch_action(Box::new(OpenReports), cx)),
        button(
            "rail-insights",
            hint("Insights, Ctrl+Shift+I"),
            Icon::Insights,
            this.insights.is_some(),
            &stops[6],
            p,
        )
        .on_click(|_, window, cx| window.dispatch_action(Box::new(OpenInsights), cx)),
    ]
    .into_iter()
    .chain(people)
    .chain([button(
        "rail-settings",
        hint("Settings, Ctrl+Shift+M"),
        Icon::Settings,
        this.people.is_some(),
        &stops[8],
        p,
    )
    .on_click(|_, window, cx| window.dispatch_action(Box::new(OpenPeople), cx))]);
    let group = div()
        .id("rail-pages")
        .flex_none()
        .flex()
        .flex_col()
        .items_center()
        .gap(px(4.))
        .children(nav);
    walked(
        group,
        |this| this.shown_pages(&this.sidebar.rail_pages),
        |_, _, _| {},
        cx,
    )
}

/// One button per project, all of them one Tab stop: the focused one, else the selected project,
/// else the first.
fn shortcuts(
    this: &mut Workspace,
    p: &Palette,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> Vec<Stateful<Div>> {
    let screen = this.screen_open();
    let all = projects(this, p);
    let rows: Vec<FocusHandle> = all
        .iter()
        .map(|(id, ..)| {
            let element = SharedString::from(format!("rail-project-{id}"));
            this.sidebar.keyed(&element, cx)
        })
        .collect();
    let stop = rows
        .iter()
        .position(|row| row.is_focused(window))
        .or_else(|| all.iter().position(|(id, ..)| this.selected == Some(*id)))
        .unwrap_or(0);
    this.sidebar.rail_projects.clone_from(&rows);
    all.into_iter()
        .zip(rows)
        .enumerate()
        .map(|(at, ((id, name, color), focus))| {
            let element = SharedString::from(format!("rail-project-{id}"));
            let focus = focus.tab_stop(at == stop);
            let current = this.selected == Some(id) && !screen;
            let (fill, ring) = (
                if current {
                    tokens::sidebar(p.mode).act
                } else {
                    tokens::sidebar(p.mode).hov
                },
                crate::ui::tokens::FOCUS_RING,
            );
            let selector = format!("rail-project-{name}");
            let control = div()
                .id(element)
                .debug_selector(move || selector.clone())
                .role(Role::Button)
                .aria_label(name.clone())
                .when(current, |control| {
                    control.aria_description("Current project")
                })
                .track_focus(&focus)
                .flex_none()
                .w(px(40.))
                .h(px(34.))
                .rounded(px(9.))
                .border_1()
                .border_color(gpui_kit::transparent_black())
                .flex()
                .items_center()
                .justify_center()
                .clickable()
                .when(current, |b| b.bg(tokens::sidebar(p.mode).act))
                .child(ui::hover_fill(
                    (
                        ElementId::from(SharedString::from(format!("rail-project-{id}"))),
                        "fill",
                    ),
                    9.,
                    fill.opacity(0.),
                    fill,
                ))
                .focus_visible(move |style| style.border_color(ring))
                .on_click(cx.listener(move |this, event, window, cx| {
                    this.issue_dialog = None;
                    this.select_project(id, window, cx);
                    this.leave_sidebar(event, window, cx);
                }))
                .child(ui::icon(Icon::Project, 16., color));
            tip(control, name)
        })
        .collect()
}

/// The timer's clock (h:mm); opens the Timesheet.
fn timer(this: &mut Workspace, p: &Palette, cx: &mut Context<Workspace>) -> Stateful<Div> {
    let t = tokens::sidebar(p.mode);
    let card = this.timer_card();
    let key = {
        let model = this.engine.model();
        card.issue
            .and_then(|id| model.issue(id))
            .map(|issue| issue_key(&model, issue))
    };
    let (label, clock) = match key {
        Some(key) if card.run != Run::Off => (
            format!("Timer {} on {key}", seconds_clock_text(card.seconds)),
            clock_text(u32::try_from(card.seconds / 60).unwrap_or(u32::MAX)),
        ),
        _ => ("No timer running".to_owned(), "0:00".to_owned()),
    };
    let dot = match card.run {
        Run::On => t.live,
        Run::Paused => t.paused,
        Run::Off => t.idle,
    };
    let focus = this.sidebar.keyed(&SharedString::from("rail-timer"), cx);
    let ring = crate::ui::tokens::FOCUS_RING;
    tip(
        div()
            .id("rail-timer")
            .debug_selector(|| "rail-timer".to_owned())
            .role(Role::Link)
            .aria_label(label.clone())
            .track_focus(&focus)
            .clickable()
            .focus_visible(move |style| style.border_color(ring))
            .on_click(|_, window, cx| window.dispatch_action(Box::new(OpenTimesheet), cx))
            .flex_none()
            .w(px(48.))
            .h(px(44.))
            .mb(px(6.))
            .rounded(px(10.))
            .border_1()
            .border_color(t.ctl_bd)
            .bg(t.card)
            .text_color(t.tx)
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(3.))
            .child(div().size(px(7.)).rounded_full().bg(dot))
            .child(
                div()
                    .font_family(theme::MONO)
                    .text_size(px(10.5))
                    .font_weight(gpui_kit::FontWeight::MEDIUM)
                    .font_features(theme::tabular())
                    .child(clock),
            ),
        label,
    )
}

pub(super) fn render(
    this: &mut Workspace,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let p = theme::palette(cx);
    let expand = this.sidebar.keyed(&"rail-expand".into(), cx);
    let create = this.sidebar.keyed(&"rail-create".into(), cx);
    let pages = pages(this, &p, window, cx);
    let shortcuts = shortcuts(this, &p, window, cx);
    let update = super::super::updates::rail(this, &p, cx);
    let call = super::super::call::rail(this, &p, cx);
    let timer = timer(this, &p, cx);
    div()
        .id("rail")
        .role(Role::Navigation)
        .aria_label("Sidebar, collapsed")
        .on_action(|_: &ColumnLeft, _, _| {})
        .on_action(|_: &ColumnRight, _, _| {})
        .w(px(68.))
        .h_full()
        .flex_none()
        .flex()
        .flex_col()
        .items_center()
        .gap(px(4.))
        .pt(px(14.))
        .pb(px(10.))
        .bg(tokens::sidebar(p.mode).bg)
        .text_color(tokens::sidebar(p.mode).tx)
        .child(expand_button(&expand, &p))
        .child(create_button(&create, &p))
        .child(pages)
        .child(
            div()
                .flex_none()
                .w(px(24.))
                .h(px(1.))
                .my(px(8.))
                .bg(tokens::sidebar(p.mode).ctl_bd),
        )
        .child(walked(
            div()
                .id("rail-projects")
                .flex_1()
                .min_h_0()
                .w_full()
                .overflow_y_scroll()
                .track_scroll(&this.sidebar.rail_scroll)
                .flex()
                .flex_col()
                .items_center()
                .gap(px(4.))
                .children(shortcuts),
            |this| this.sidebar.rail_projects.clone(),
            |focus, at, _| focus.rail_scroll.scroll_to_item(at),
            cx,
        ))
        .child(workspaces(this, &p, cx))
        .children(update)
        .children(call)
        .child(timer)
        .child(account(this, &p, cx))
}

/// The workspace switcher as a column (`Sidebar.dc.html:136`): 32 × 28 radios, each named in a
/// tip.
fn workspaces(this: &mut Workspace, p: &Palette, cx: &mut Context<Workspace>) -> Stateful<Div> {
    let t = tokens::sidebar(p.mode);
    let radios: Vec<_> = (this.spaces().into_iter())
        .map(|space| {
            let radio = super::workspace_radio(&space, "rail-workspace", &t, this, cx)
                .w(px(32.))
                .rounded(px(7.))
                .child(space.mark(18., 5.));
            tip(radio, space.name)
        })
        .collect();
    div()
        .id("rail-workspaces")
        .role(Role::RadioGroup)
        .aria_label("Switch workspace")
        .flex_none()
        .flex()
        .flex_col()
        .gap(px(2.))
        .p(px(3.))
        // With the rail's 4 px gap, the design's 8 px below.
        .mb(px(4.))
        .rounded(px(10.))
        .bg(t.sw_bg)
        .border_1()
        .border_color(t.sw_bd)
        .children(radios)
}

/// The 32 px avatar that opens the account menu, as the full sidebar's profile row does.
fn account(this: &Workspace, p: &Palette, cx: &mut Context<Workspace>) -> Div {
    // A peek draws the whole sidebar too, and the menu once: there.
    let open = this.title_menu.is_open(Menu::Account) && !this.peek;
    let ring = tokens::FOCUS_RING;
    let button = div()
        .id("rail-account")
        .debug_selector(|| "rail-account".to_owned())
        .role(Role::Button)
        .aria_label(super::account_label(this))
        .track_focus(&this.sidebar.account)
        .rounded_full()
        .border_1()
        .border_color(gpui_kit::transparent_black())
        .clickable()
        .focus_visible(move |style| style.border_color(ring))
        .aria_expanded(open)
        .on_click(title_bar::opens(Menu::Account, cx))
        .child(super::profile_avatar(
            this,
            32.,
            tokens::sidebar(p.mode).bg,
            p,
        ));
    div()
        .relative()
        .flex_none()
        .child(tip(button, this.user_name.clone()))
        .when(open, |wrap| wrap.child(super::account_menu(this, p, cx)))
}
