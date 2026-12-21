//! The collapsed sidebar: a 68 px rail of icons, each named in a tooltip.
use crate::scale::px;
use crate::ui::tokens;
use gpui_kit::{Div, ElementId, FocusHandle, Role, SharedString, Stateful, div, prelude::*};

use super::{Workspace, projects, tip};
use crate::{
    icons::Icon,
    theme::{self, Palette},
    ui,
    views::{
        ColumnLeft, ColumnRight, CreateIssue, OpenHome, OpenInbox, OpenMyIssues, OpenPeople,
        OpenReports, OpenTimesheet, ToggleSidebar, mine::Kind,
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
        .cursor_pointer()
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

/// The primary Create issue button.
fn create_button(focus: &FocusHandle, p: &Palette) -> Stateful<Div> {
    let ring = crate::ui::tokens::FOCUS_RING;
    tip(
        div()
            .id("rail-create")
            .debug_selector(|| "rail-create".to_owned())
            .role(Role::Button)
            .aria_label("Create issue, C")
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
            .cursor_pointer()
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
        "Create issue",
    )
}

/// Expand, Create issue and the main pages.
fn pages(this: &mut Workspace, p: &Palette, cx: &mut Context<Workspace>) -> Vec<Stateful<Div>> {
    let mut focus = |id: &'static str| this.sidebar.keyed(&SharedString::from(id), cx);
    let (expand, create, home, inbox, mine, timesheet, reports, settings) = (
        focus("rail-expand"),
        focus("rail-create"),
        focus("rail-home"),
        focus("rail-inbox"),
        focus("rail-my-issues"),
        focus("rail-timesheet"),
        focus("rail-reports"),
        focus("rail-settings"),
    );
    let unread = this.engine.model().unread() > 0;
    let expand = button(
        "expand-sidebar",
        "Expand sidebar, Ctrl+\\",
        Icon::SidebarExpand,
        false,
        &expand,
        p,
    )
    .border_color(tokens::sidebar(p.mode).ctl_bd)
    .bg(tokens::sidebar(p.mode).ctl)
    .on_click(|_, window, cx| window.dispatch_action(Box::new(ToggleSidebar), cx));
    let create = create_button(&create, p);
    let nav = [
        button(
            "rail-home",
            "Home, G then H",
            Icon::Home,
            this.showing(Kind::Home),
            &home,
            p,
        )
        .on_click(|_, window, cx| window.dispatch_action(Box::new(OpenHome), cx)),
        button(
            "rail-inbox",
            if unread {
                "Inbox, unread, G then I"
            } else {
                "Inbox, G then I"
            },
            Icon::Inbox,
            this.inbox.is_some(),
            &inbox,
            p,
        )
        .on_click(|_, window, cx| window.dispatch_action(Box::new(OpenInbox), cx))
        .when(unread, |b| {
            b.child(
                div()
                    .absolute()
                    .top(px(6.))
                    .right(px(8.))
                    .size(px(7.))
                    .rounded_full()
                    .bg(theme::UNREAD)
                    .border(px(1.5))
                    .border_color(tokens::sidebar(p.mode).bg),
            )
        }),
        button(
            "rail-my-issues",
            "My issues, G then M",
            Icon::Tasks,
            this.showing(Kind::MyIssues),
            &mine,
            p,
        )
        .on_click(|_, window, cx| window.dispatch_action(Box::new(OpenMyIssues), cx)),
        button(
            "rail-timesheet",
            "Timesheet, G then T",
            Icon::Clock,
            this.timesheet.is_some(),
            &timesheet,
            p,
        )
        .on_click(|_, window, cx| window.dispatch_action(Box::new(OpenTimesheet), cx)),
        button(
            "rail-reports",
            "Reports, G then R",
            Icon::Reports,
            this.reports.is_some(),
            &reports,
            p,
        )
        .on_click(|_, window, cx| window.dispatch_action(Box::new(OpenReports), cx)),
        button(
            "rail-settings",
            "Settings, Ctrl+Shift+M",
            Icon::Settings,
            this.people.is_some(),
            &settings,
            p,
        )
        .on_click(|_, window, cx| window.dispatch_action(Box::new(OpenPeople), cx)),
    ];
    let mut all = vec![expand, create];
    all.extend(nav);
    all
}

/// One button per project.
fn shortcuts(this: &mut Workspace, p: &Palette, cx: &mut Context<Workspace>) -> Vec<Stateful<Div>> {
    let screen = this.screen_open();
    projects(this, p)
        .into_iter()
        .map(|(id, name, color)| {
            let element = SharedString::from(format!("rail-project-{id}"));
            let focus = this.sidebar.keyed(&element, cx);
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
                .cursor_pointer()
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
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.issue_dialog = None;
                    this.select_project(id, window, cx);
                }))
                .child(ui::icon(Icon::Project, 16., color));
            tip(control, name)
        })
        .collect()
}

/// The running timer's clock.
fn timer(this: &mut Workspace, p: &Palette, cx: &mut Context<Workspace>) -> Option<Stateful<Div>> {
    let (key, _, clock) = this.timer_text()?;
    let focus = this.sidebar.keyed(&SharedString::from("rail-timer"), cx);
    let ring = crate::ui::tokens::FOCUS_RING;
    Some(tip(
        div()
            .id("rail-timer")
            .debug_selector(|| "rail-timer".to_owned())
            .role(Role::Button)
            .aria_label(format!("Stop timer on {key}, {clock}"))
            .track_focus(&focus)
            .cursor_pointer()
            .focus_visible(move |style| style.border_color(ring))
            .on_click(cx.listener(|this, _, _, cx| this.stop_running_timer(cx)))
            .flex_none()
            .w(px(48.))
            .h(px(44.))
            .mb(px(6.))
            .rounded(px(10.))
            .border_1()
            .border_color(tokens::sidebar(p.mode).ctl_bd)
            .bg(tokens::sidebar(p.mode).card)
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(3.))
            .child(div().size(px(7.)).rounded_full().bg(theme::LIVE))
            .child(
                div()
                    .font_family(theme::MONO)
                    .text_size(px(10.5))
                    .font_weight(gpui_kit::FontWeight::MEDIUM)
                    .font_features(theme::tabular())
                    .child(clock),
            ),
        format!("Stop timer on {key}"),
    ))
}

pub(super) fn render(this: &mut Workspace, cx: &mut Context<Workspace>) -> Stateful<Div> {
    let p = theme::palette(cx);
    let pages = pages(this, &p, cx);
    let shortcuts = shortcuts(this, &p, cx);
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
        .children(pages)
        .child(
            div()
                .flex_none()
                .w(px(24.))
                .h(px(1.))
                .my(px(8.))
                .bg(tokens::sidebar(p.mode).ctl_bd),
        )
        .child(
            div()
                .id("rail-projects")
                .flex_1()
                .min_h_0()
                .w_full()
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(4.))
                .children(shortcuts),
        )
        .children(timer)
        .child(
            div()
                .id("rail-account")
                .role(Role::Label)
                .aria_label(this.user_name.clone())
                .child(ui::avatar(&this.user_name, 32., true, &p)),
        )
}
