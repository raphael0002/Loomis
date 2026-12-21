//! The workspace's projects as a tree: each opens to its List, Board, saved views, Insights,
//! Time & budget and GitHub. Right opens a project from the keyboard, Left closes it.
use crate::ui::tokens;
use std::collections::HashMap;

use crate::scale::px;
use domain::{ProjectId, ViewId};
use gpui_kit::{
    AnimationExt, AnyElement, Div, FontWeight, Rgba, Role, SharedString, Window, div, prelude::*,
};

use super::{Project, Workspace, row, tip};
use crate::{
    icons::Icon,
    motion,
    theme::{self, Palette},
    ui,
    views::{ColumnLeft, ColumnRight, CreateProject},
};

/// A page of a project, as the tree lists it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    /// The board or list, whichever the header's tab last chose.
    Issues,
    View(ViewId),
    Sprints,
    Timeline,
    Insights,
    Budget,
    Docs,
    Github,
    Triage,
}

impl Page {
    /// Selector key and icon.
    fn parts(self) -> (&'static str, Icon) {
        match self {
            Self::Issues => ("issues", Icon::Board),
            Self::View(_) => ("view", Icon::Bookmark),
            Self::Sprints => ("sprints", Icon::Sprint),
            Self::Timeline => ("timeline", Icon::Timeline),
            Self::Insights => ("insights", Icon::Reports),
            Self::Budget => ("budget", Icon::Clock),
            Self::Docs => ("docs", Icon::Doc),
            Self::Github => ("github", Icon::Github),
            Self::Triage => ("triage", Icon::Inbox),
        }
    }
}

/// The page the selected project shows; `None` when a workspace page is open instead.
fn current_page(this: &Workspace) -> Option<Page> {
    if this.insights.is_some() {
        Some(Page::Insights)
    } else if this.budget.is_some() {
        Some(Page::Budget)
    } else if this.github.is_some() {
        Some(Page::Github)
    } else if this.docs.is_some() {
        Some(Page::Docs)
    } else if this.sprints.is_some() {
        Some(Page::Sprints)
    } else if this.triage.is_some() {
        Some(Page::Triage)
    } else if this.timeline.is_some() {
        Some(Page::Timeline)
    } else if this.screen_open() {
        None
    } else if let Some((view, _)) = this.open_view() {
        Some(Page::View(view))
    } else {
        Some(Page::Issues)
    }
}

impl Workspace {
    fn open_page(
        &mut self,
        project: ProjectId,
        page: Page,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.issue_dialog = None;
        if let Page::View(view) = page {
            return self.open_saved_view(view, window, cx);
        }
        self.select_project(project, window, cx);
        match page {
            // Every issue of the project: a saved view that was open steps aside.
            Page::Issues => {
                if self.view.saved.is_some() {
                    self.reset_view();
                }
                self.focus.focus(window, cx);
                cx.notify();
            }
            Page::Sprints => self.open_sprints(window, cx),
            Page::Insights => self.open_insights(window, cx),
            Page::Budget => self.open_budget(window, cx),
            Page::Docs => self.open_docs(window, cx),
            Page::Github => self.open_github(window, cx),
            Page::Triage => self.open_triage(window, cx),
            Page::Timeline => self.open_timeline(window, cx),
            Page::View(_) => {}
        }
    }
}

pub(super) fn render(
    this: &mut Workspace,
    all: &[Project],
    counts: &HashMap<ProjectId, usize>,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Div {
    let total = all.len();
    let items: Vec<AnyElement> = all
        .iter()
        .enumerate()
        .map(|(at, project)| {
            let count = counts.get(&project.0).copied().unwrap_or(0);
            item(this, (at, total), project, count, p, cx)
        })
        .collect();
    let projects = match total {
        1 => "1 project".to_owned(),
        n => format!("{n} projects"),
    };
    let (over, ring) = (tokens::sidebar(p.mode).hov, crate::ui::tokens::FOCUS_RING);
    let new_project = div()
        .id("new-project")
        .role(Role::Button)
        .aria_label("New project")
        .aria_keyshortcuts("Control+Shift+N")
        .track_focus(&this.sidebar.new_project)
        .size(px(22.))
        .rounded(px(6.))
        .border_1()
        .border_color(gpui_kit::transparent_black())
        .relative()
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .focus_visible(move |style| style.border_color(ring))
        .on_click(|_, window, cx| window.dispatch_action(Box::new(CreateProject), cx))
        .child(ui::hover_fill(
            "new-project-fill",
            6.,
            over.opacity(0.),
            over,
        ))
        .child(ui::icon(Icon::Plus, 13., tokens::sidebar(p.mode).mu));
    let header = div()
        .flex()
        .items_center()
        .gap(px(6.))
        .h(px(26.))
        .pl(px(10.))
        .pr(px(2.))
        .child(
            div()
                .flex_1()
                .truncate()
                .text_size(px(12.))
                .text_color(tokens::sidebar(p.mode).mu)
                .child(this.title.clone()),
        )
        .child(
            div()
                .id("project-count")
                .role(Role::Label)
                .aria_label(projects.clone())
                .font_family(theme::MONO)
                .text_size(px(11.))
                .text_color(tokens::sidebar(p.mode).mu2)
                .child(projects),
        )
        .child(tip(new_project, "New project  Ctrl+Shift+N"));
    let empty = items.is_empty();
    div()
        .flex()
        .flex_col()
        .gap(px(1.))
        .child(header)
        .child(
            div()
                .id("tree")
                .role(Role::Tree)
                .aria_label("Projects")
                .flex()
                .flex_col()
                .gap(px(1.))
                .children(items),
        )
        .when(empty, |tree| {
            let text = "No projects yet.";
            tree.child(
                div()
                    .id("no-projects")
                    .role(Role::Label)
                    .aria_label(text)
                    .px(px(10.))
                    .py(px(4.))
                    .text_size(px(12.5))
                    .text_color(tokens::sidebar(p.mode).mu)
                    .child(text),
            )
        })
}

/// A project's row and, while it is open, its pages under a guide line.
fn item(
    this: &mut Workspace,
    (at, total): (usize, usize),
    (id, name, color): &Project,
    count: usize,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let (id, name, color) = (*id, name.clone(), *color);
    let selected = this.selected == Some(id);
    let open = this.sidebar.is_open(id, this.selected);
    let key = SharedString::from(format!("project-{id}"));
    let focus = this.sidebar.keyed(&key, cx);
    let toggle = {
        let selector = format!("toggle-{name}");
        div()
            .id(SharedString::from(format!("toggle-{id}")))
            .debug_selector(move || selector.clone())
            .w(px(18.))
            .h(px(22.))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.show_project_pages(id, !open, cx);
            }))
            .child(
                ui::icon(Icon::Chevron, 14., tokens::sidebar(p.mode).mu2).with_animation(
                    if open {
                        "chevron-open"
                    } else {
                        "chevron-closed"
                    },
                    gpui_kit::Animation::new(motion::QUICK).with_easing(motion::ease_standard),
                    move |el, t| {
                        let turn = if open { t } else { 1.0 - t };
                        el.with_transformation(gpui_kit::Transformation::rotate(gpui_kit::radians(
                            90.0 * turn,
                        )))
                    },
                ),
            )
    };
    let head = row(
        key,
        Role::TreeItem,
        name.clone(),
        &focus,
        selected && !open,
        p,
    )
    .aria_selected(selected)
    .aria_expanded(open)
    .aria_level(1)
    .aria_position_in_set(at + 1)
    .aria_size_of_set(total)
    .gap(px(6.))
    .pl(px(2.))
    .pr(px(8.))
    .on_click(cx.listener(move |this, _, window, cx| {
        this.issue_dialog = None;
        this.select_project(id, window, cx);
        this.show_project_pages(id, true, cx);
    }))
    .on_action(cx.listener(move |this, _: &ColumnRight, _, cx| {
        this.show_project_pages(id, true, cx);
    }))
    .on_action(cx.listener(move |this, _: &ColumnLeft, _, cx| {
        this.show_project_pages(id, false, cx);
    }))
    .child(toggle)
    .child(ui::icon(Icon::Project, 15., color))
    .child(
        div()
            .flex_1()
            .min_w_0()
            .truncate()
            .pl(px(3.))
            .when(selected, |name| name.font_weight(FontWeight::SEMIBOLD))
            .child(name.clone()),
    )
    .child(ui::count(count, p));
    let item = div().flex().flex_col().gap(px(1.)).child(head);
    if !open {
        return item.into_any_element();
    }
    let current = if selected { current_page(this) } else { None };
    item.child(pages(this, id, &name, current, p, cx))
        .into_any_element()
}

/// The pages of an open project; its saved views sit in their own group, by name.
fn pages(
    this: &mut Workspace,
    project: ProjectId,
    name: &SharedString,
    current: Option<Page>,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> gpui_kit::Stateful<Div> {
    let mut views: Vec<(ViewId, SharedString)> = this
        .engine
        .model()
        .views()
        .filter(|v| v.project == project && !v.archived)
        .map(|v| (v.id, v.name.clone().into()))
        .collect();
    views.sort_by(|a, b| a.1.cmp(&b.1));
    // Triage is a page only while something waits in it, or while it is the one open.
    let triaged = this
        .engine
        .model()
        .issues()
        .any(|issue| issue.project == project && issue.triage && !issue.archived)
        || current == Some(Page::Triage);
    let total = views.len() + 7 + usize::from(triaged);
    let mut at = 0;
    let mut page = |page: Page, label: SharedString| {
        at += 1;
        let (key, glyph) = page.parts();
        let (element, selector) = match page {
            Page::View(view) => (
                SharedString::from(format!("view-{}", view.as_uuid())),
                format!("view-{label}"),
            ),
            _ => (
                SharedString::from(format!("page-{project}-{key}")),
                format!("tree-{name}-{key}"),
            ),
        };
        let focus = this.sidebar.keyed(&element, cx);
        let on = current == Some(page);
        let ink: Rgba = if on {
            tokens::sidebar(p.mode).tx
        } else {
            tokens::sidebar(p.mode).mu
        };
        row(element, Role::TreeItem, label.clone(), &focus, on, p)
            .debug_selector(move || selector.clone())
            .aria_level(2)
            .aria_position_in_set(at)
            .aria_size_of_set(total)
            .gap(px(9.))
            .pl(px(10.))
            .pr(px(8.))
            .text_color(ink)
            .when(on, |row| row.font_weight(FontWeight::MEDIUM))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.open_page(project, page, window, cx);
            }))
            .child(ui::icon(glyph, 15., ink))
            .child(div().flex_1().min_w_0().truncate().child(label))
    };
    let issues = page(Page::Issues, "Issues".into());
    let saved: Vec<_> = views
        .into_iter()
        .map(|(view, label)| page(Page::View(view), label))
        .collect();
    let sprints = page(Page::Sprints, "Sprints".into());
    let timeline = page(Page::Timeline, "Timeline".into());
    let insights = page(Page::Insights, "Insights".into());
    let budget = page(Page::Budget, "Time".into());
    let docs = page(Page::Docs, "Docs".into());
    let github = page(Page::Github, "GitHub".into());
    let triage = triaged.then(|| page(Page::Triage, "Triage".into()));
    div()
        .id(SharedString::from(format!("pages-{project}")))
        .role(Role::Group)
        .aria_label(format!("{name} pages"))
        .ml(px(10.))
        .pl(px(6.))
        .border_l_1()
        .border_color(tokens::sidebar(p.mode).ctl_bd)
        .flex()
        .flex_col()
        .gap(px(1.))
        .child(issues)
        .when(!saved.is_empty(), |pages| {
            pages.child(
                div()
                    .id(SharedString::from(format!("views-{project}")))
                    .role(Role::Group)
                    .aria_label("Saved views")
                    .flex()
                    .flex_col()
                    .gap(px(1.))
                    .children(saved),
            )
        })
        .child(sprints)
        .child(timeline)
        .child(insights)
        .child(budget)
        .child(docs)
        .child(github)
        .children(triage)
}
