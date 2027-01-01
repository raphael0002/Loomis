//! The workspace's projects as a tree (`Sidebar.dc.html:37`): each opens to its pages, then its
//! milestones. Right opens
//! a project from the keyboard, Left closes it.
use crate::keys::hint;
use crate::ui::Clickable as _;
use crate::ui::tokens;
use std::collections::HashMap;

use crate::scale::px;
use domain::{Action, MilestoneId, ProjectId};
use gpui_kit::{
    AnimationExt, AnyElement, ClickEvent, Div, FocusHandle, FontWeight, Rgba, Role, SharedString,
    Window, div, prelude::*,
};

use super::{Focus, Project, Workspace, row, tip, walked};
use crate::{
    icons::Icon,
    motion,
    theme::{self, Palette},
    ui,
    views::{
        ColumnLeft, ColumnRight, CreateProject,
        planning::{date_text, today},
        project_menu::with_project_menu,
    },
};

/// The pages every project has.
const PAGES: usize = 10;

/// A page of a project, as the tree lists it.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Page {
    /// The board or list, whichever the tabs last chose.
    Board,
    Timeline,
    Backlog,
    Sprints,
    /// The milestones and releases.
    Planned,
    Docs,
    Github,
    Budget,
    /// Only for those who see money.
    Subscriptions,
    Reports,
    /// Opens on the milestones page.
    Milestone(MilestoneId),
}

impl Page {
    /// Selector key and icon.
    fn parts(self) -> (&'static str, Icon) {
        match self {
            Self::Board => ("board", Icon::Board),
            Self::Timeline => ("timeline", Icon::Timeline),
            Self::Sprints => ("sprints", Icon::Sprint),
            Self::Backlog => ("backlog", Icon::Backlog),
            Self::Planned => ("milestones", Icon::Flag),
            Self::Docs => ("docs", Icon::Doc),
            Self::Github => ("github", Icon::Github),
            Self::Budget => ("budget", Icon::NavRates),
            Self::Subscriptions => ("subscriptions", Icon::Reset),
            Self::Reports => ("reports", Icon::Reports),
            Self::Milestone(_) => ("milestone", Icon::Due),
        }
    }
}

/// The page the selected project shows; `None` when a page the tree does not list is open.
fn current_page(this: &Workspace) -> Option<Page> {
    if this.github.is_some() {
        Some(Page::Github)
    } else if this.docs.is_some() {
        Some(Page::Docs)
    } else if this.sprints.is_some() {
        Some(Page::Sprints)
    } else if this.milestones.is_some() {
        Some(Page::Planned)
    } else if this.backlog.is_some() {
        Some(Page::Backlog)
    } else if this.timeline.is_some() {
        Some(Page::Timeline)
    } else if this.budget.is_some() {
        Some(Page::Budget)
    } else if this.subscriptions.is_some() {
        Some(Page::Subscriptions)
    } else if this.screen_open() {
        None
    } else {
        Some(Page::Board)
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
        self.select_project(project, window, cx);
        match page {
            // Every issue of the project: a saved view that was open steps aside.
            Page::Board => {
                if self.view.saved.is_some() {
                    self.reset_view();
                }
                self.focus.focus(window, cx);
                cx.notify();
            }
            Page::Sprints => self.open_sprints(window, cx),
            Page::Backlog => self.open_backlog(window, cx),
            Page::Docs => self.open_docs(window, cx),
            Page::Github => self.open_github(window, cx),
            Page::Budget => self.open_budget(window, cx),
            Page::Subscriptions => self.open_subscriptions(window, cx),
            Page::Reports => self.open_reports(window, cx),
            Page::Timeline => self.open_timeline(window, cx),
            Page::Planned => self.open_milestones(window, cx),
            Page::Milestone(id) => self.show_milestone(id, window, cx),
        }
    }
}

pub(super) fn render(
    this: &mut Workspace,
    all: &[Project],
    counts: &HashMap<ProjectId, usize>,
    p: &Palette,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> Div {
    let total = all.len();
    let stop = tab_stop(this, all, window, cx);
    let items: Vec<AnyElement> = all
        .iter()
        .enumerate()
        .map(|(at, project)| {
            let count = counts.get(&project.0).copied().unwrap_or(0);
            item(this, (at, total), project, (count, stop.as_ref()), p, cx)
        })
        .collect();
    // The focused row just left the tree: draw again, now with another stop.
    if stop.is_some_and(|stop| !this.sidebar.tree.contains(&stop)) {
        let workspace = cx.entity_id();
        cx.defer(move |cx| cx.notify(workspace));
    }
    // The pages of a project are reached from here only, so the open one is always in view.
    let here = this.selected.zip(current_page(this));
    if here.is_none() {
        this.sidebar.brought = None;
    }
    if let Some(here) = here
        && this.sidebar.brought != Some(here)
    {
        let came = this
            .sidebar
            .brought
            .is_none_or(|(project, _)| project != here.0);
        this.sidebar.brought = Some(here);
        let page = page_key(here.0, here.1);
        let workspace = cx.weak_entity();
        window.on_next_frame(move |window, cx| {
            // Gone with its window.
            let _ = workspace.update(cx, |this, cx| {
                this.sidebar.bring(came, &page, window);
                cx.notify();
            });
        });
    }
    let projects = match total {
        1 => "1 project".to_owned(),
        n => format!("{n} projects"),
    };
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
        .children(this.may_create_project().then(|| new_project(this, p)));
    let empty = items.is_empty();
    div()
        .flex()
        .flex_col()
        .gap(px(1.))
        .child(header)
        .child(walked(
            div()
                .id("tree")
                .role(Role::Tree)
                .aria_label("Projects")
                .flex()
                .flex_col()
                .gap(px(1.))
                .children(items),
            |this| this.sidebar.tree.clone(),
            Focus::show_row,
            cx,
        ))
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

/// The + beside the projects' count.
fn new_project(this: &Workspace, p: &Palette) -> gpui_kit::Stateful<Div> {
    let (over, ring) = (tokens::sidebar(p.mode).hov, crate::ui::tokens::FOCUS_RING);
    let button = div()
        .id("new-project")
        .role(Role::Button)
        .aria_label("New project")
        .aria_keyshortcuts(crate::keys::aria("Control+Shift+N"))
        .track_focus(&this.sidebar.new_project)
        .size(px(22.))
        .rounded(px(6.))
        .border_1()
        .border_color(gpui_kit::transparent_black())
        .relative()
        .flex()
        .items_center()
        .justify_center()
        .clickable()
        .focus_visible(move |style| style.border_color(ring))
        .on_click(|_, window, cx| window.dispatch_action(Box::new(CreateProject), cx))
        .child(ui::hover_fill(
            "new-project-fill",
            6.,
            over.opacity(0.),
            over,
        ))
        .child(ui::icon(Icon::Plus, 13., tokens::sidebar(p.mode).mu));
    tip(button, hint("New project  Ctrl+Shift+N"))
}

/// The tree's one Tab stop: the focused row, else the selected project, else the first. The rows
/// then line up again as they are drawn.
fn tab_stop(
    this: &mut Workspace,
    all: &[Project],
    window: &Window,
    cx: &mut Context<Workspace>,
) -> Option<FocusHandle> {
    let selected = this.selected;
    let drawn = std::mem::take(&mut this.sidebar.tree);
    drawn
        .into_iter()
        .find(|row| row.is_focused(window))
        .or_else(|| {
            let first = all.iter().find(|(id, ..)| selected == Some(*id));
            let (id, ..) = first.or_else(|| all.first())?;
            Some(this.sidebar.keyed(&project_key(*id), cx))
        })
}

/// The element id of the row of `page`, one of the pages every project has.
fn page_key(project: ProjectId, page: Page) -> SharedString {
    SharedString::from(format!("page-{project}-{}", page.parts().0))
}

fn project_key(id: ProjectId) -> SharedString {
    format!("project-{id}").into()
}

/// The handle of the tree's next row, `id`.
fn tree_row(
    this: &mut Workspace,
    id: &SharedString,
    stop: Option<&FocusHandle>,
    cx: &mut Context<Workspace>,
) -> FocusHandle {
    let focus = this.sidebar.keyed(id, cx);
    this.sidebar.tree.push(focus.clone());
    let at = stop == Some(&focus);
    focus.tab_stop(at)
}

/// A project's row and, while it is open, its pages under a guide line.
fn item(
    this: &mut Workspace,
    (at, total): (usize, usize),
    (id, name, color): &Project,
    (count, stop): (usize, Option<&FocusHandle>),
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let (id, name, color) = (*id, name.clone(), *color);
    let selected = this.selected == Some(id);
    let open = this.sidebar.is_open(id, this.selected);
    let key = project_key(id);
    let first = this.sidebar.tree.len();
    let focus = tree_row(this, &key, stop, cx);
    if selected {
        this.sidebar.own_rows = first..first + 1;
    }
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
            .clickable()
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
                            std::f32::consts::FRAC_PI_2 * turn,
                        )))
                    },
                ),
            )
    };
    let selector = key.to_string();
    let head = row(
        key,
        Role::TreeItem,
        name.clone(),
        &focus,
        selected && !open,
        p,
    )
    .debug_selector(move || selector.clone())
    .aria_selected(selected)
    .aria_expanded(open)
    .aria_level(1)
    .aria_position_in_set(at + 1)
    .aria_size_of_set(total)
    .gap(px(6.))
    .pl(px(2.))
    .pr(px(8.))
    .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
        this.issue_dialog = None;
        this.select_project(id, window, cx);
        this.show_project_pages(id, true, cx);
        this.leave_sidebar(event, window, cx);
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
    let head = with_project_menu(this, head, id, &focus, cx);
    let item = div().flex().flex_col().gap(px(1.)).child(head);
    if !open {
        return item.into_any_element();
    }
    let current = if selected { current_page(this) } else { None };
    let item = item.child(pages(this, (id, &name), current, stop, p, cx));
    if selected {
        // Its milestones follow; they may stay below the fold.
        this.sidebar.own_rows.end = this.sidebar.tree.len().min(first + 1 + PAGES);
    }
    item.into_any_element()
}

/// The pages of an open project, then its milestones, each with its target date in the
/// design's `date` colour (Geist Mono 11/600).
fn pages(
    this: &mut Workspace,
    (project, name): (ProjectId, &SharedString),
    current: Option<Page>,
    stop: Option<&FocusHandle>,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> gpui_kit::Stateful<Div> {
    let t = tokens::sidebar(p.mode);
    let today = today();
    let milestones: Vec<(MilestoneId, SharedString, Option<String>)> = this
        .engine
        .model()
        .milestones(project)
        .into_iter()
        // Dated milestones only: undated ones group the list (UX-06 D11).
        .filter_map(|m| Some((m, m.target?)))
        .filter(|(m, _)| !m.archived)
        .map(|(m, day)| {
            let date = Some(date_text(day, today));
            (m.id, m.name.clone().into(), date)
        })
        .collect();
    let money = this.may_on(project, Action::ViewFinancials);
    let list: [_; PAGES] = [
        (Page::Board, "Board"),
        (Page::Timeline, "Timeline"),
        (Page::Backlog, "Backlog"),
        (Page::Sprints, "Sprints"),
        (Page::Planned, "Milestones & releases"),
        (Page::Docs, "Documents"),
        (Page::Github, "GitHub"),
        (Page::Budget, "Time & budget"),
        (Page::Subscriptions, "Subscriptions"),
        (Page::Reports, "Reports"),
    ];
    let list: Vec<_> = (list.into_iter())
        .filter(|(page, _)| money || *page != Page::Subscriptions)
        .collect();
    let total = list.len() + milestones.len();
    let mut at = 0;
    let mut page = |page: Page, label: SharedString, date: Option<String>| {
        at += 1;
        let (key, glyph) = page.parts();
        let (element, selector) = match page {
            Page::Milestone(milestone) => (
                SharedString::from(format!("milestone-{}", milestone.as_uuid())),
                format!("tree-{name}-milestone-{label}"),
            ),
            _ => (page_key(project, page), format!("tree-{name}-{key}")),
        };
        let focus = tree_row(this, &element, stop, cx);
        let on = current == Some(page);
        let aria = match &date {
            Some(date) => format!("{label}, {date}"),
            None => label.to_string(),
        };
        let t = tokens::sidebar(p.mode);
        let ink: Rgba = if on { t.tx } else { t.mu };
        row(element, Role::TreeItem, aria, &focus, on, p)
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
            .when_some(date, |row, date| {
                row.child(
                    div()
                        .flex_none()
                        .font_family(theme::MONO)
                        .text_size(px(11.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .font_features(theme::tabular())
                        .text_color(t.date)
                        .child(date),
                )
            })
    };
    let mut rows: Vec<_> = list
        .into_iter()
        .map(|(at, label)| page(at, label.into(), None))
        .collect();
    rows.extend(
        milestones
            .into_iter()
            .map(|(id, label, date)| page(Page::Milestone(id), label, date)),
    );
    div()
        .id(SharedString::from(format!("pages-{project}")))
        .role(Role::Group)
        .aria_label(format!("{name} pages"))
        .ml(px(10.))
        .pl(px(6.))
        .border_l_1()
        // The design's `guide`, equal to `ctlBd` in both themes.
        .border_color(t.ctl_bd)
        .flex()
        .flex_col()
        .gap(px(1.))
        .children(rows)
}
