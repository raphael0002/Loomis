//! The Arc-style sidebar: search, the current project and its views, pins, recent issues, all
//! projects, project dots (Ctrl+1…9) and the account. Ctrl+\ hides it; the left edge then peeks
//! it over the content. Its right edge drags between `MIN_WIDTH` and `MAX_WIDTH`.
use std::collections::HashMap;

use client::PinTarget;
use domain::{ProjectId, ViewId};
use gpui_kit::{
    AnyElement, Div, ElementId, FocusHandle, FontWeight, MouseButton, Role, SharedString, Stateful,
    Window, assets::IconName, div, prelude::*, px, svg, transparent_black,
};

use super::{
    CreateProject, OpenHome, OpenInbox, OpenMyIssues, OpenPalette, Workspace, mine::Kind, pins,
};
use crate::theme;

pub(super) const WIDTH: f32 = 240.;
const MIN_WIDTH: f32 = 210.;
const MAX_WIDTH: f32 = 320.;
/// How close to the left edge the pointer must come to peek a hidden sidebar.
const EDGE: f32 = 6.;
/// Projects that get a Ctrl+digit shortcut.
const SHORTCUTS: usize = 9;

pub(super) struct Focus {
    search: FocusHandle,
    inbox: FocusHandle,
    home: FocusHandle,
    my_issues: FocusHandle,
    new_project: FocusHandle,
    sign_out: FocusHandle,
    /// The running timer chip.
    pub(super) timer: FocusHandle,
    projects: HashMap<ProjectId, FocusHandle>,
    dots: HashMap<ProjectId, FocusHandle>,
    views: HashMap<ViewId, FocusHandle>,
    /// Pinned and Recent rows, by section and target.
    pub(super) entries: HashMap<(String, PinTarget), FocusHandle>,
}

impl Focus {
    pub(super) fn new(cx: &mut Context<Workspace>) -> Self {
        Self {
            search: cx.focus_handle().tab_stop(true),
            inbox: cx.focus_handle().tab_stop(true),
            home: cx.focus_handle().tab_stop(true),
            my_issues: cx.focus_handle().tab_stop(true),
            new_project: cx.focus_handle().tab_stop(true),
            sign_out: cx.focus_handle().tab_stop(true),
            timer: cx.focus_handle().tab_stop(true),
            projects: HashMap::new(),
            dots: HashMap::new(),
            views: HashMap::new(),
            entries: HashMap::new(),
        }
    }
}

pub(super) fn clamp(width: f32) -> f32 {
    width.clamp(MIN_WIDTH, MAX_WIDTH)
}

/// A focusable control with a role, a label and the accent focus ring.
pub(super) fn control(
    id: impl Into<ElementId>,
    role: Role,
    label: impl Into<SharedString>,
    focus: &FocusHandle,
    p: &theme::Palette,
) -> Stateful<Div> {
    div()
        .id(id)
        .role(role)
        .aria_label(label)
        .track_focus(focus)
        .tab_stop(true)
        .cursor_pointer()
        .rounded(px(6.))
        .border_1()
        .border_color(transparent_black())
        .hover(move |style| style.bg(p.raised))
        .focus_visible(move |style| style.border_color(p.accent_text))
}

/// Live projects in sidebar order (by name): id, name, colour.
fn projects(this: &Workspace) -> Vec<(ProjectId, SharedString, SharedString)> {
    let mut projects: Vec<_> = this
        .engine
        .model()
        .projects()
        .filter(|p| !p.archived)
        .map(|p| (p.id, p.name.clone().into(), p.color.clone().into()))
        .collect();
    projects.sort_by(|a: &(ProjectId, SharedString, SharedString), b| a.1.cmp(&b.1));
    projects
}

impl Workspace {
    /// Ctrl+1…9: the nth project in the sidebar; nothing when there is none.
    pub(super) fn go_to_project(
        &mut self,
        nth: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some((id, ..)) = projects(self).get(nth.saturating_sub(1)) {
            self.close_palette(window, cx);
            self.close_filing();
            self.list.close_input();
            self.select_project(*id, window, cx);
        }
    }

    /// Ctrl+Alt+← and →: the previous or next project, wrapping around.
    pub(super) fn step_project(
        &mut self,
        delta: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let all = projects(self);
        let Some(last) = all.len().checked_sub(1) else {
            return;
        };
        let at = all.iter().position(|(id, ..)| Some(*id) == self.selected);
        let next = match (at, delta.is_negative()) {
            (None | Some(0), true) => last,
            (Some(at), true) => at - 1,
            (None, false) => 0,
            (Some(at), false) if at == last => 0,
            (Some(at), false) => at + 1,
        };
        self.go_to_project(next + 1, window, cx);
    }

    /// Ctrl+\: hides or shows the sidebar on this device.
    pub(super) fn toggle_sidebar(&mut self, cx: &mut Context<Self>) {
        let hidden = !self.prefs.hidden();
        if let Err(error) = self.prefs.set_hidden(hidden) {
            self.show_toast(
                format!("Loomis could not save the sidebar setting: {error}"),
                cx,
            );
        }
        self.peek = false;
        cx.notify();
    }

    /// The pointer moved to `x`: drags the edge while resizing, else peeks a hidden sidebar
    /// near the left edge and hides it again once the pointer leaves. A drag whose button came
    /// up outside the window ends here.
    pub(super) fn pointer_moved(&mut self, x: f32, pressed: bool, cx: &mut Context<Self>) {
        if self.resizing && !pressed {
            self.end_resize(cx);
        }
        if self.resizing {
            self.width = clamp(x);
            cx.notify();
        } else if self.prefs.hidden() {
            let peek = x < if self.peek { self.width } else { EDGE };
            if peek != self.peek {
                self.peek = peek;
                cx.notify();
            }
        }
    }

    /// The button came up: a resize ends and its width is kept.
    pub(super) fn end_resize(&mut self, cx: &mut Context<Self>) {
        if !std::mem::take(&mut self.resizing) {
            return;
        }
        if let Err(error) = self.prefs.set_width(self.width) {
            self.show_toast(
                format!("Loomis could not save the sidebar width: {error}"),
                cx,
            );
        }
    }
}

/// The sidebar in its column, or, hidden, the edge strip and the peeked sidebar over the content.
pub(super) fn place(
    this: &mut Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> (Option<AnyElement>, Option<AnyElement>) {
    if !this.prefs.hidden() {
        return (Some(render(this, window, cx).into_any_element()), None);
    }
    if !this.peek {
        return (None, None);
    }
    let p = theme::palette(cx);
    let peeked = div()
        .id("peek")
        .absolute()
        .left_0()
        .top(px(crate::chrome::HEIGHT))
        .bottom_0()
        .bg(p.canvas)
        .border_r_1()
        .border_color(p.border)
        .shadow_lg()
        // Leaving the window through its edge sends no move to the root.
        .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
            if !*hovered && !this.resizing {
                this.peek = false;
                cx.notify();
            }
        }))
        .child(render(this, window, cx));
    (None, Some(peeked.into_any_element()))
}

fn render(
    this: &mut Workspace,
    _window: &mut Window,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    let p = theme::palette(cx);
    let all = projects(this);
    let total = all.len();
    let tint = this
        .selected
        .and_then(|id| all.iter().find(|(project, ..)| *project == id))
        .map_or(p.accent, |(.., color)| theme::hex(color, p.accent));
    let rows: Vec<_> = all
        .iter()
        .enumerate()
        .map(|(position, (id, name, color))| {
            let id = *id;
            let focus = this
                .sidebar
                .projects
                .entry(id)
                .or_insert_with(|| cx.focus_handle().tab_stop(true))
                .clone();
            let selected = this.selected == Some(id);
            control(
                SharedString::from(format!("project-{id}")),
                Role::ListItem,
                name.clone(),
                &focus,
                &p,
            )
            .aria_selected(selected)
            .aria_position_in_set(position + 1)
            .aria_size_of_set(total)
            .h(px(28.))
            .px_2()
            .flex()
            .items_center()
            .gap_2()
            .when(selected, |row| row.bg(p.raised))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.list.close_input();
                this.select_project(id, window, cx);
            }))
            .child(
                div()
                    .size(px(8.))
                    .rounded_full()
                    .bg(theme::hex(color, p.accent)),
            )
            .child(div().truncate().child(name.clone()))
        })
        .collect();
    let empty = rows.is_empty();
    let current = current_project(this, tint, cx);
    let dots = dots(this, &all, tint, cx);

    div()
        .id("sidebar")
        .debug_selector(|| "sidebar".to_owned())
        .relative()
        .w(px(this.width))
        .h_full()
        .flex_none()
        .flex()
        .flex_col()
        .gap_1()
        .p_2()
        .child(workspace_name(this, cx))
        .child(search(this, cx))
        .child(inbox(this, cx))
        .child(screen_entry(this, Kind::Home, cx))
        .child(screen_entry(this, Kind::MyIssues, cx))
        .when_some(current, ParentElement::child)
        .child(pins::render(this, cx))
        .child(projects_heading(&this.sidebar.new_project, &p))
        .child(
            div()
                .id("projects")
                .role(Role::List)
                .aria_label("Projects")
                .flex()
                .flex_col()
                .gap_0p5()
                .children(rows),
        )
        .when(empty, |sidebar| {
            let text = "No projects yet. Press Ctrl+Shift+N to create one.";
            sidebar.child(
                div()
                    .id("no-projects")
                    .role(Role::Label)
                    .aria_label(text)
                    .px_2()
                    .text_color(p.text_muted)
                    .child(text),
            )
        })
        .child(div().flex_1())
        .when_some(dots, ParentElement::child)
        .children(super::time::chip(this, &p, cx))
        .child(footer(this, cx))
        .child(resize_edge(cx))
}

/// Opens Ctrl+K; the shortcut is on the button.
fn search(this: &Workspace, cx: &mut Context<Workspace>) -> impl IntoElement {
    let p = theme::palette(cx);
    control(
        "search",
        Role::Button,
        "Search, Ctrl+K",
        &this.sidebar.search,
        &p,
    )
    .debug_selector(|| "search".to_owned())
    .aria_keyshortcuts("Control+K")
    .h(px(28.))
    .px_2()
    .flex()
    .items_center()
    .gap_2()
    .bg(p.raised)
    .text_color(p.text_muted)
    .on_click(|_, window, cx| window.dispatch_action(Box::new(OpenPalette), cx))
    .child(
        svg()
            .path(IconName::Search.path())
            .size(px(14.))
            .flex_none()
            .text_color(p.text_muted),
    )
    .child(div().flex_1().child("Search…"))
    .child("Ctrl+K")
}

/// Home or My issues, under the Inbox.
fn screen_entry(this: &Workspace, kind: Kind, cx: &mut Context<Workspace>) -> impl IntoElement {
    let p = theme::palette(cx);
    let (id, name, keys, icon, focus) = match kind {
        Kind::Home => (
            "home-entry",
            "Home",
            "G then H",
            IconName::House,
            &this.sidebar.home,
        ),
        Kind::MyIssues => (
            "my-issues-entry",
            "My issues",
            "G then M",
            IconName::CircleUser,
            &this.sidebar.my_issues,
        ),
    };
    let open = this.showing(kind);
    control(id, Role::Button, format!("{name}, {keys}"), focus, &p)
        .aria_selected(open)
        .h(px(28.))
        .px_2()
        .flex()
        .items_center()
        .gap_2()
        .when(open, |row| row.bg(p.raised))
        .on_click(move |_, window, cx| match kind {
            Kind::Home => window.dispatch_action(Box::new(OpenHome), cx),
            Kind::MyIssues => window.dispatch_action(Box::new(OpenMyIssues), cx),
        })
        .child(
            svg()
                .path(icon.path())
                .size(px(14.))
                .flex_none()
                .text_color(p.text_muted),
        )
        .child(div().flex_1().child(name))
}

/// Opens the Inbox; the unread count shows beside it, and in its name.
fn inbox(this: &Workspace, cx: &mut Context<Workspace>) -> impl IntoElement {
    let p = theme::palette(cx);
    let unread = this.engine.model().unread();
    let label = match unread {
        0 => "Inbox, G then I".to_owned(),
        n => format!("Inbox, {n} unread, G then I"),
    };
    control("inbox-entry", Role::Button, label, &this.sidebar.inbox, &p)
        .aria_selected(this.inbox.is_some())
        .h(px(28.))
        .px_2()
        .flex()
        .items_center()
        .gap_2()
        .when(this.inbox.is_some(), |row| row.bg(p.raised))
        .on_click(|_, window, cx| window.dispatch_action(Box::new(OpenInbox), cx))
        .child(
            svg()
                .path(IconName::Inbox.path())
                .size(px(14.))
                .flex_none()
                .text_color(p.text_muted),
        )
        .child(div().flex_1().child("Inbox"))
        .when(unread > 0, |row| {
            row.child(
                div()
                    .px_1p5()
                    .rounded(px(8.))
                    .bg(p.accent)
                    .text_color(p.on_accent)
                    .text_size(px(11.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(if unread > 99 {
                        "99+".to_owned()
                    } else {
                        unread.to_string()
                    }),
            )
        })
}

/// The selected project's name in its colour, over its saved views.
fn current_project(
    this: &mut Workspace,
    tint: gpui_kit::Rgba,
    cx: &mut Context<Workspace>,
) -> Option<impl IntoElement + use<>> {
    let name = this
        .engine
        .model()
        .project(this.selected?)
        .map(|p| SharedString::from(p.name.clone()))?;
    let views = saved_views(this, cx);
    Some(
        div()
            .flex()
            .flex_col()
            .gap_0p5()
            .pt_2()
            .child(
                div()
                    .id("current-project")
                    .role(Role::Label)
                    .aria_label(name.clone())
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_2()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(div().size(px(10.)).rounded(px(3.)).bg(tint))
                    .child(div().truncate().child(name)),
            )
            .when_some(views, ParentElement::child),
    )
}

/// One dot per project; the first nine name their Ctrl+digit.
fn dots(
    this: &mut Workspace,
    all: &[(ProjectId, SharedString, SharedString)],
    tint: gpui_kit::Rgba,
    cx: &mut Context<Workspace>,
) -> Option<impl IntoElement + use<>> {
    if all.len() < 2 {
        return None;
    }
    let p = theme::palette(cx);
    let buttons: Vec<_> = all
        .iter()
        .enumerate()
        .map(|(at, (id, name, color))| {
            let id = *id;
            let focus = this
                .sidebar
                .dots
                .entry(id)
                .or_insert_with(|| cx.focus_handle().tab_stop(true))
                .clone();
            let label = if at < SHORTCUTS {
                format!("{name}, Ctrl+{}", at + 1)
            } else {
                name.to_string()
            };
            let selector = format!("dot-{name}");
            let selected = this.selected == Some(id);
            control(
                SharedString::from(format!("dot-{id}")),
                Role::Tab,
                label,
                &focus,
                &p,
            )
            .debug_selector(move || selector.clone())
            .when(at < SHORTCUTS, |dot| {
                dot.aria_keyshortcuts(format!("Control+{}", at + 1))
            })
            .aria_selected(selected)
            .size(px(22.))
            .flex()
            .items_center()
            .justify_center()
            .when(selected, |dot| dot.border_color(tint))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.list.close_input();
                this.select_project(id, window, cx);
            }))
            .child(
                div()
                    .size(px(10.))
                    .rounded_full()
                    .bg(theme::hex(color, p.accent)),
            )
        })
        .collect();
    Some(
        div()
            .id("dots")
            .role(Role::TabList)
            .aria_label("Projects by shortcut")
            .flex()
            .flex_wrap()
            .gap_1()
            .px_1()
            .children(buttons),
    )
}

/// The right edge: drag to resize.
fn resize_edge(cx: &mut Context<Workspace>) -> impl IntoElement {
    div()
        .id("sidebar-resize")
        .debug_selector(|| "sidebar-resize".to_owned())
        .role(Role::Splitter)
        .aria_label("Resize sidebar")
        .absolute()
        .top_0()
        .bottom_0()
        .right(px(-3.))
        .w(px(6.))
        .cursor_col_resize()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _, _, cx| {
                this.resizing = true;
                cx.stop_propagation();
            }),
        )
}

/// The selected project's saved views, by name; opening one restores its filter, grouping,
/// order and layout.
fn saved_views(
    this: &mut Workspace,
    cx: &mut Context<Workspace>,
) -> Option<impl IntoElement + use<>> {
    let p = theme::palette(cx);
    let project = this.selected?;
    let mut views: Vec<(ViewId, SharedString)> = this
        .engine
        .model()
        .views()
        .filter(|v| v.project == project && !v.archived)
        .map(|v| (v.id, v.name.clone().into()))
        .collect();
    if views.is_empty() {
        return None;
    }
    views.sort_by(|a, b| a.1.cmp(&b.1));
    let open_id = this.open_view().map(|(id, _)| id);
    let total = views.len();
    let rows: Vec<_> = views
        .into_iter()
        .enumerate()
        .map(|(position, (id, name))| {
            let focus = this
                .sidebar
                .views
                .entry(id)
                .or_insert_with(|| cx.focus_handle().tab_stop(true))
                .clone();
            let open = open_id == Some(id);
            control(id.as_uuid(), Role::ListItem, name.clone(), &focus, &p)
                .debug_selector({
                    let name = name.clone();
                    move || format!("view-{name}")
                })
                .aria_selected(open)
                .aria_position_in_set(position + 1)
                .aria_size_of_set(total)
                .h(px(28.))
                .pl_6()
                .pr_2()
                .flex()
                .items_center()
                .gap_2()
                .when(open, |row| row.bg(p.raised))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.open_saved_view(id, window, cx);
                }))
                .child(
                    svg()
                        .path(IconName::Bookmark.path())
                        .size(px(14.))
                        .flex_none()
                        .text_color(p.text_muted),
                )
                .child(div().truncate().child(name))
        })
        .collect();
    Some(
        div()
            .id("views")
            .role(Role::List)
            .aria_label("Saved views")
            .flex()
            .flex_col()
            .gap_0p5()
            .children(rows),
    )
}

fn workspace_name(this: &Workspace, cx: &mut Context<Workspace>) -> impl IntoElement + use<> {
    div()
        .id("workspace-name")
        .role(Role::Heading)
        .aria_label(this.title.clone())
        .flex()
        .items_center()
        .gap_2()
        .px_2()
        .py_1()
        .text_size(px(14.))
        .font_weight(FontWeight::SEMIBOLD)
        .child(theme::logo(px(18.), &theme::palette(cx)))
        .child(this.title.clone())
}

fn projects_heading(new_project: &FocusHandle, p: &theme::Palette) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .justify_between()
        .pl_2()
        .pt_3()
        .text_color(p.text_muted)
        .child("Projects")
        .child(
            control("new-project", Role::Button, "New project", new_project, p)
                .aria_keyshortcuts("Control+Shift+N")
                .size(px(24.))
                .flex()
                .items_center()
                .justify_center()
                .on_click(|_, window, cx| window.dispatch_action(Box::new(CreateProject), cx))
                .child("+"),
        )
}

fn footer(this: &Workspace, cx: &mut Context<Workspace>) -> impl IntoElement {
    let p = theme::palette(cx);
    div()
        .flex()
        .items_center()
        .justify_between()
        .px_2()
        .child(div().truncate().child(this.user_name.clone()))
        .child(
            control(
                "sign-out",
                Role::Button,
                "Sign out",
                &this.sidebar.sign_out,
                &p,
            )
            .debug_selector(|| "sign-out".to_owned())
            .px_2()
            .py_1()
            .text_color(p.text_muted)
            .on_click(cx.listener(|this, _, _, cx| this.sign_out(cx)))
            .child("Sign out"),
        )
}
