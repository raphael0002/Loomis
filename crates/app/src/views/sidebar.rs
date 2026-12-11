//! Sidebar v0: workspace name, projects, new project, sign out.
use std::collections::HashMap;

use domain::{ProjectId, ViewId};
use gpui_kit::{
    Div, ElementId, FocusHandle, FontWeight, Role, SharedString, Stateful, Window,
    assets::IconName, div, prelude::*, px, svg, transparent_black,
};

use super::{CreateProject, Workspace, WorkspaceEvent};
use crate::theme;

pub(super) struct Focus {
    new_project: FocusHandle,
    sign_out: FocusHandle,
    projects: HashMap<ProjectId, FocusHandle>,
    views: HashMap<ViewId, FocusHandle>,
}

impl Focus {
    pub(super) fn new(cx: &mut Context<Workspace>) -> Self {
        Self {
            new_project: cx.focus_handle().tab_stop(true),
            sign_out: cx.focus_handle().tab_stop(true),
            projects: HashMap::new(),
            views: HashMap::new(),
        }
    }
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

pub(super) fn render(
    this: &mut Workspace,
    _window: &mut Window,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    let p = theme::palette(cx);
    let mut projects: Vec<(ProjectId, SharedString, SharedString)> = this
        .engine
        .model()
        .projects()
        .filter(|p| !p.archived)
        .map(|p| (p.id, p.name.clone().into(), p.color.clone().into()))
        .collect();
    projects.sort_by(|a, b| a.1.cmp(&b.1));
    let total = projects.len();
    let rows: Vec<_> = projects
        .into_iter()
        .enumerate()
        .map(|(position, (id, name, color))| {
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
                    .bg(theme::hex(&color, p.accent)),
            )
            .child(div().truncate().child(name))
        })
        .collect();
    let empty = rows.is_empty();
    let views = saved_views(this, cx);

    div()
        .w(px(240.))
        .h_full()
        .flex_none()
        .flex()
        .flex_col()
        .gap_1()
        .p_2()
        .child(workspace_name(this, cx))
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
        .when_some(views, ParentElement::child)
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
        .child(footer(this, cx))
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
        .child(theme::logo(px(18.), cx))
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
            .px_2()
            .py_1()
            .text_color(p.text_muted)
            .on_click(cx.listener(|_, _, _, cx| cx.emit(WorkspaceEvent::SignOut)))
            .child("Sign out"),
        )
}
