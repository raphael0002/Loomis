//! The sidebar, as in the reference: Create task and collapse, the main pages, the workspace's
//! projects as a tree (each opens to its pages and milestones), the timer card, the workspace
//! switcher and the account. Ctrl+\ collapses it to a 68 px rail; the left edge then peeks the
//! whole sidebar over the content. Its right edge drags between `MIN_WIDTH` and `MAX_WIDTH`.
use crate::keys::hint;
use crate::ui::Clickable as _;
use crate::ui::tokens;
use std::{
    collections::{HashMap, HashSet},
    rc::Rc,
    time::Instant,
};

use crate::{scale::px, spots};
use domain::{ProjectId, progress_step};
use gpui_kit::{
    AnimationExt, AnyElement, App, BoxShadow, ClickEvent, Div, ElementId, FocusHandle, FontWeight,
    MouseButton, Pixels, Rgba, Role, ScrollHandle, SharedString, Stateful, Toggled, Window,
    actions, component::tooltip::Tooltip, div, point, prelude::*, transparent_black,
};

use super::{
    ColumnLeft, ColumnRight, CreateIssue, CreateWorkspace, OpenChat, OpenHome, OpenInbox,
    OpenInsights, OpenMyIssues, OpenPeople, OpenReports, OpenTimesheet, OpenWork, ToggleSidebar,
    Workspace,
    mine::Kind,
    status,
    title_bar::{self, Menu},
    workspaces::Space,
};
use crate::{icons::Icon, motion, theme, ui};

actions!(sidebar, [Up, Down]);

pub(super) const CONTEXT: &str = "SidebarRows";

mod rail;
mod tree;

pub(super) const WIDTH: f32 = 264.;
/// The collapsed rail's width.
pub(super) const RAIL: f32 = 68.;
/// The narrowest window that has room for the whole sidebar (`breakpoints_px`, `tokens.json`).
pub(super) const WHOLE: f32 = 1100.;
/// Where People stands among the pages.
const PEOPLE_PAGE: usize = 7;
/// Home, Inbox, Chat and My tasks are always in view, however low the window.
const FIXED_PAGES: usize = 4;
const MIN_WIDTH: f32 = 210.;
const MAX_WIDTH: f32 = 320.;
/// How close to the left edge the pointer must come to peek a collapsed sidebar.
const EDGE: f32 = 6.;
/// A row of the pages or the tree, 1 px from the next.
const ROW: f32 = 32.;
/// The space under the tree.
const BODY_END: f32 = 12.;
/// How far one arrow key moves the sidebar edge.
const RESIZE_STEP: f32 = 8.;

/// The sidebar folding between the rail and its full width after Ctrl+\.
pub(super) struct Fold {
    pub(super) from: f32,
    pub(super) to: f32,
    pub(super) started: Instant,
}

/// Focus for every sidebar control, and which projects the tree shows open.
pub(super) struct Focus {
    create: FocusHandle,
    collapse: FocusHandle,
    /// Home, Inbox, Chat, My tasks, Timesheet, Reports, Insights, People and Settings, from the top.
    pages: [FocusHandle; 9],
    /// The same pages on the rail, which a peek shows beside the whole sidebar.
    rail_pages: [FocusHandle; 9],
    /// The rail's projects as last drawn.
    rail_projects: Vec<FocusHandle>,
    rail_scroll: ScrollHandle,
    new_project: FocusHandle,
    /// The workspace switcher's Create a workspace button.
    create_workspace: FocusHandle,
    /// The profile row, which opens the account menu.
    pub(super) account: FocusHandle,
    /// The timer card's Start or Stop, Pause or Resume, and Timesheet buttons.
    pub(super) timer: FocusHandle,
    pub(super) timer_pause: FocusHandle,
    pub(super) timer_timesheet: FocusHandle,
    /// The right edge, which resizes with the arrow keys.
    splitter: FocusHandle,
    /// Tree rows, project shortcuts and rail buttons, by element id.
    // ponytail: never pruned; a few bytes per project or view ever shown this run.
    keyed: HashMap<SharedString, FocusHandle>,
    scroll: ScrollHandle,
    /// The tree's rows as last drawn, from the top.
    tree: Vec<FocusHandle>,
    /// Projects other than the selected one that are open in the tree.
    opened: HashSet<ProjectId>,
    /// Selected projects their person closed in the tree.
    closed: HashSet<ProjectId>,
    /// The selected project's row in the tree and those of its pages, as last drawn.
    own_rows: std::ops::Range<usize>,
    /// The project and page last scrolled into view.
    brought: Option<(ProjectId, tree::Page)>,
    /// The open tasks counted for the engine state being drawn.
    counts: Option<(client::Status, Rc<OpenCounts>)>,
}

/// Open issues per project, and this person's open issues.
type OpenCounts = (HashMap<ProjectId, usize>, usize);

impl Focus {
    pub(super) fn new(cx: &mut Context<Workspace>) -> Self {
        let stop = || cx.focus_handle().tab_stop(true);
        Self {
            create: stop(),
            collapse: stop(),
            pages: std::array::from_fn(|_| cx.focus_handle()),
            rail_pages: std::array::from_fn(|_| cx.focus_handle()),
            rail_projects: Vec::new(),
            rail_scroll: ScrollHandle::new(),
            new_project: stop(),
            create_workspace: stop(),
            account: stop(),
            timer: stop(),
            timer_pause: stop(),
            timer_timesheet: stop(),
            splitter: stop(),
            keyed: HashMap::new(),
            scroll: ScrollHandle::new(),
            tree: Vec::new(),
            opened: HashSet::new(),
            closed: HashSet::new(),
            own_rows: 0..0,
            brought: None,
            counts: None,
        }
    }

    /// The focus handle for the control `id`, made on first use.
    pub(super) fn keyed(&mut self, id: &SharedString, cx: &mut Context<Workspace>) -> FocusHandle {
        self.keyed
            .entry(id.clone())
            .or_insert_with(|| cx.focus_handle().tab_stop(true))
            .clone()
    }

    /// Whether `project` shows its pages in the tree: the selected one does until closed.
    fn is_open(&self, project: ProjectId, selected: Option<ProjectId>) -> bool {
        if selected == Some(project) {
            !self.closed.contains(&project)
        } else {
            self.opened.contains(&project)
        }
    }

    fn set_open(&mut self, project: ProjectId, selected: Option<ProjectId>, open: bool) {
        self.opened.remove(&project);
        self.closed.remove(&project);
        match (selected == Some(project), open) {
            (true, false) => {
                self.closed.insert(project);
            }
            (false, true) => {
                self.opened.insert(project);
            }
            _ => {}
        }
    }

    /// The first pages stand still; the others start the scrolled part of the sidebar.
    fn show_page(&self, at: usize, window: &Window) {
        if let Some(at) = at.checked_sub(FIXED_PAGES) {
            let pitch = pitch(window.scale_factor());
            self.show(pitch * at, pitch);
        }
    }

    /// The tree ends it.
    fn show_row(&self, at: usize, window: &Window) {
        self.show_rows(&(at..at + 1), window);
    }

    fn show_rows(&self, rows: &std::ops::Range<usize>, window: &Window) {
        let pitch = pitch(window.scale_factor());
        let all = self.scroll.bounds().size.height + self.scroll.max_offset().y;
        let top = all - px(BODY_END) - pitch * self.tree.len().saturating_sub(rows.start);
        self.show(top, pitch * rows.len());
    }

    /// Scrolls to where the person went: all pages of a project they came to, and in any case
    /// the page they opened.
    fn bring(&self, project: bool, page: &SharedString, window: &Window) {
        if project {
            let mut rows = self.own_rows.clone();
            let tall = pitch(window.scale_factor()) * rows.len();
            if tall > self.scroll.bounds().size.height {
                // A low window has no room for the project's own row above its pages.
                rows.start += 1;
            }
            self.show_rows(&rows, window);
        }
        let row = self.keyed.get(page);
        if let Some(at) = row.and_then(|row| self.tree.iter().position(|at| at == row)) {
            self.show_row(at, window);
        }
    }

    /// Scrolls just enough for the row from `top`, `height` tall, to be in view.
    fn show(&self, top: Pixels, height: Pixels) {
        let (view, most) = (self.scroll.bounds().size.height, self.scroll.max_offset().y);
        let now = self.scroll.offset();
        let y = now.y.min(view - top - height).max(-top);
        self.scroll
            .set_offset(point(now.x, y.clamp(-most, Pixels::ZERO)));
    }

    /// A project chosen from anywhere shows its pages again.
    pub(super) fn reveal(&mut self, project: ProjectId) {
        self.closed.remove(&project);
    }
}

/// From one row's top to the next: the row and the gap, each on whole device pixels as layout
/// puts them, a half rounded down.
fn pitch(scale: f32) -> Pixels {
    let whole = |length: f32| (px(length) * scale - gpui_kit::px(0.5)).ceil() / scale;
    whole(ROW) + whole(1.)
}

/// Up and Down move inside `group`, which is one Tab stop; J and K still walk the tasks. `show`
/// scrolls the row at a place into view.
fn walked(
    group: Stateful<Div>,
    rows: fn(&Workspace) -> Vec<FocusHandle>,
    show: fn(&Focus, usize, &Window),
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let step = move |this: &Workspace, by: isize, window: &mut Window, cx: &mut App| {
        let rows = rows(this);
        let at = rows.iter().position(|row| row.is_focused(window));
        let next = at.and_then(|at| at.checked_add_signed(by));
        if let Some((next, row)) = next.and_then(|next| Some((next, rows.get(next)?))) {
            row.focus(window, cx);
            show(&this.sidebar, next, window);
        }
    };
    group
        .key_context(CONTEXT)
        .on_action(cx.listener(move |this, _: &Down, window, cx| step(this, 1, window, cx)))
        .on_action(cx.listener(move |this, _: &Up, window, cx| step(this, -1, window, cx)))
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
    let id = id.into();
    div()
        .id(id.clone())
        .role(role)
        .aria_label(label)
        // The handle decides whether this is a Tab stop.
        .track_focus(focus)
        .clickable()
        .rounded(px(6.))
        .border_1()
        .border_color(transparent_black())
        .relative()
        .child(ui::hover_fill((id, "fill"), 6., tokens::sidebar(p.mode).ctl_hov.opacity(0.), tokens::sidebar(p.mode).ctl_hov))
        .child(spots::spot(Some(focus)))
        .focus_visible(move |style| style.border_color(crate::ui::tokens::FOCUS_RING))
}

/// A sidebar row: 32 px, the open one filled, the others filled under the pointer.
pub(super) fn row(
    id: impl Into<ElementId>,
    role: Role,
    label: impl Into<SharedString>,
    focus: &FocusHandle,
    current: bool,
    p: &theme::Palette,
) -> Stateful<Div> {
    let id = id.into();
    let (fill, ring) = (
        if current {
            tokens::sidebar(p.mode).act
        } else {
            tokens::sidebar(p.mode).hov
        },
        crate::ui::tokens::FOCUS_RING,
    );
    div()
        .id(id.clone())
        .role(role)
        .aria_label(label)
        // A selected state makes a button unpressable for screen readers (accesskit counts it
        // as a selection control), so a page button says it is the open one instead.
        .map(|row| {
            if role == Role::Button {
                row.when(current, |row| row.aria_description("Current page"))
            } else {
                row.aria_selected(current)
            }
        })
        .track_focus(focus)
        .h(px(ROW))
        .flex_none()
        .rounded(px(8.))
        .border_1()
        .border_color(transparent_black())
        .flex()
        .items_center()
        .clickable()
        .relative()
        .when(current, |row| row.child(current_mark(id.clone(), p)))
        .child(ui::hover_fill((id, "fill"), 8., fill.opacity(0.), fill))
        .focus_visible(move |style| style.border_color(ring))
}

/// The open row's `act` fill (`Sidebar.dc.html:207`, no accent mark): it eases in when a row
/// becomes the open one, so the eye follows the change.
fn current_mark(id: ElementId, p: &theme::Palette) -> impl IntoElement {
    div()
        .absolute()
        .inset_0()
        .rounded(px(8.))
        .bg(tokens::sidebar(p.mode).act)
        .with_animation(
            (id, "current"),
            gpui_kit::Animation::new(motion::QUICK).with_easing(motion::ease_standard),
            Styled::opacity,
        )
}

/// Shows `text` beside the pointer after a moment.
pub(super) fn tip(control: Stateful<Div>, text: impl Into<SharedString>) -> Stateful<Div> {
    let text = text.into();
    control.tooltip(move |window, cx| Tooltip::new(text.clone()).build(window, cx))
}

/// A project's id, name and colour.
type Project = (ProjectId, SharedString, Rgba);

/// Live projects in sidebar order (by name).
fn projects(this: &Workspace, p: &theme::Palette) -> Vec<Project> {
    let mut projects: Vec<_> = this
        .engine
        .model()
        .projects()
        .filter(|project| !project.archived)
        .map(|project| {
            (
                project.id,
                SharedString::from(project.name.clone()),
                theme::hex(&project.color, tokens::sidebar(p.mode).accent),
            )
        })
        .collect();
    projects.sort_by(|a: &Project, b| a.1.cmp(&b.1));
    projects
}

/// Work left, canceled excluded; counted again only when the engine's state changes.
fn open_counts(this: &mut Workspace) -> Rc<OpenCounts> {
    if let Some((status, counts)) = &this.sidebar.counts
        && this.drawn == Some(*status)
    {
        return counts.clone();
    }
    let counts = Rc::new(count_open(this));
    this.sidebar.counts = this.drawn.map(|status| (status, counts.clone()));
    counts
}

fn count_open(this: &Workspace) -> OpenCounts {
    let model = this.engine.model();
    let category: HashMap<_, _> = model.states().map(|s| (s.id, s.category)).collect();
    let open = |issue: &protocol::IssueRow| {
        category.get(&issue.state).is_some_and(|c| {
            let (done, total) = progress_step(*c);
            total > done
        })
    };
    let mut per_project = HashMap::new();
    for issue in model
        .issues()
        .filter(|issue| !issue.archived && open(issue))
    {
        *per_project.entry(issue.project).or_insert(0) += 1;
    }
    let mine = model.mine().filter(|issue| open(issue)).count();
    (per_project, mine)
}

impl Workspace {
    /// Ctrl+1…9: the nth project in the sidebar; nothing when there is none.
    pub(super) fn go_to_project(
        &mut self,
        nth: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let p = theme::palette(cx);
        if let Some((id, ..)) = projects(self, &p).get(nth.saturating_sub(1)) {
            self.close_palette(window, cx);
            self.issue_dialog = None;
            self.select_project(*id, window, cx);
        }
    }

    /// After a click the arrows walk the tasks; the keyboard stays in the sidebar.
    fn leave_sidebar(&self, event: &ClickEvent, window: &mut Window, cx: &mut App) {
        if !matches!(event, ClickEvent::Keyboard(_)) {
            self.focus.focus(window, cx);
        }
    }

    /// Ctrl+Alt+← and →: the previous or next project, wrapping around.
    pub(super) fn step_project(
        &mut self,
        delta: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let all = projects(self, &theme::palette(cx));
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

    /// Before each draw: a window too narrow for the sidebar gets its rail.
    pub(super) fn fit_sidebar(&mut self, window: &Window) {
        self.narrow = crate::scale::design(window.viewport_size().width) < WHOLE;
        self.peek &= self.folded();
    }

    /// Whether the rail stands in for the sidebar: by choice, or for want of room.
    pub(super) fn folded(&self) -> bool {
        self.prefs.hidden() || self.narrow
    }

    /// Ctrl+\: collapses the sidebar to its rail, or expands it, on this device. A narrow window
    /// shows it over the page instead.
    pub(super) fn toggle_sidebar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.narrow {
            self.peek = !self.peek;
            return cx.notify();
        }
        let hidden = !self.prefs.hidden();
        let now = self.fold_frame().unwrap_or(if self.prefs.hidden() {
            RAIL
        } else {
            self.width
        });
        self.fold = Some(Fold {
            from: now,
            to: if hidden { RAIL } else { self.width },
            started: Instant::now(),
        });
        let expand = self.sidebar.keyed(&SharedString::from("rail-expand"), cx);
        let collapse = self.sidebar.collapse.clone();
        let (from, to) = if hidden {
            (collapse, expand)
        } else {
            (expand, collapse)
        };
        if from.is_focused(window) {
            to.focus(window, cx);
        }
        if let Err(error) = self.prefs.set_hidden(hidden) {
            self.show_toast(
                format!("Loomis could not save the sidebar setting: {error}"),
                cx,
            );
        }
        self.peek = false;
        cx.notify();
    }

    /// The pointer moved to `x`: drags the edge while resizing, else peeks a collapsed sidebar
    /// near the left edge and hides it again once the pointer leaves. A drag whose button came
    /// up outside the window ends here.
    pub(super) fn pointer_moved(&mut self, x: f32, pressed: bool, cx: &mut Context<Self>) {
        if self.resizing && !pressed {
            self.end_resize(cx);
        }
        if self.resizing {
            self.fold = None;
            self.width = clamp(x);
            cx.notify();
        } else if self.folded() {
            let peek = x < if self.peek { self.width } else { EDGE };
            if peek != self.peek {
                // Asking for the peek ends a fold in progress; the peek shows the sidebar.
                if peek {
                    self.fold = None;
                }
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

    /// Left or Right on the focused edge: a step narrower or wider, kept.
    fn nudge_width(&mut self, delta: f32, cx: &mut Context<Self>) {
        self.width = clamp(self.width + delta);
        if let Err(error) = self.prefs.set_width(self.width) {
            self.show_toast(
                format!("Loomis could not save the sidebar width: {error}"),
                cx,
            );
        }
        cx.notify();
    }

    /// Opens or closes `project` in the tree.
    fn show_project_pages(&mut self, project: ProjectId, open: bool, cx: &mut Context<Self>) {
        self.sidebar.set_open(project, self.selected, open);
        cx.notify();
    }
}

impl Workspace {
    /// The sidebar's width this frame while it folds to or from the rail; None once it has
    /// landed (or never started).
    pub(super) fn fold_frame(&mut self) -> Option<f32> {
        let fold = self.fold.as_ref()?;
        let progress = fold.started.elapsed().as_secs_f32() / motion::SIDEBAR.as_secs_f32();
        if progress >= 1.0 {
            self.fold = None;
            return None;
        }
        Some(motion::lerp(
            fold.from,
            fold.to,
            motion::ease_standard(progress),
        ))
    }
}

/// The sidebar in its column, or, collapsed, the rail there and the peeked sidebar over the
/// content.
pub(super) fn place(
    this: &mut Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> (Option<AnyElement>, Option<AnyElement>) {
    if let Some(width) = this.fold_frame() {
        window.request_animation_frame();
        let p = theme::palette(cx);
        // The state being folded to, so the tree never holds both sidebars at once.
        let shown: AnyElement = if this.folded() {
            rail::render(this, window, cx).into_any_element()
        } else {
            div()
                .w(px(this.width))
                .h_full()
                .flex_none()
                .child(render(this, window, cx))
                .into_any_element()
        };
        // Without an id: one would rename every control inside once the fold ends, and a press
        // begun before that would never become a click.
        let column = div()
            .debug_selector(|| "sidebar-fold".to_owned())
            .w(px(width))
            .h_full()
            .flex_none()
            .overflow_hidden()
            .bg(tokens::sidebar(p.mode).bg)
            .child(shown);
        return (Some(column.into_any_element()), None);
    }
    if !this.folded() {
        return (Some(render(this, window, cx).into_any_element()), None);
    }
    let rail = rail::render(this, window, cx).into_any_element();
    if !this.peek {
        return (Some(rail), None);
    }
    let p = theme::palette(cx);
    let peeked = motion::enter(
        "peek-in",
        div()
            .id("peek")
            .absolute()
            .left_0()
            .top(px(crate::chrome::HEIGHT))
            .bottom_0()
            .border_r_1()
            .border_color(tokens::sidebar(p.mode).bd)
            .shadow(ui::lifted(&p))
            // Leaving the window through its edge sends no move to the root.
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                if !*hovered && !this.resizing {
                    this.peek = false;
                    cx.notify();
                }
            })),
        |el, t| el.opacity(t).left(px(-10.0 * (1.0 - t))),
    )
    .child(render(this, window, cx));
    (Some(rail), Some(peeked.into_any_element()))
}

fn render(this: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>) -> Stateful<Div> {
    let p = theme::palette(cx);
    let all = projects(this, &p);
    let open = open_counts(this);
    let (counts, mine) = &*open;
    let stops = page_stops(this, &this.sidebar.pages, window);
    let more = div()
        .id("sidebar-more-pages")
        .flex()
        .flex_col()
        .gap(px(1.))
        .children(plain_pages(this, &stops, &p));
    // A line says that some pages are scrolled away under the fixed ones.
    let line = if this.sidebar.scroll.offset().y < Pixels::ZERO {
        tokens::sidebar(p.mode).ctl_bd
    } else {
        gpui_kit::transparent_black().into()
    };
    let body = div()
        .id("sidebar-body")
        .debug_selector(|| "sidebar-body".to_owned())
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .track_scroll(&this.sidebar.scroll)
        .flex()
        .flex_col()
        .gap(px(14.))
        .px(px(10.))
        .pb(px(BODY_END))
        .child(page_rows(more, cx))
        .child(tree::render(this, &all, counts, &p, window, cx));
    // The design's body ends with the timer card (gap 14 above, padding 12 below), then the
    // workspace switcher. Here the card stays put while the list above it scrolls.
    let bottom = div()
        .flex_none()
        .flex()
        .flex_col()
        .children(super::updates::card(this, &p, cx))
        .children(super::call::bar(this, &p, cx))
        .child(
            div()
                .pt(px(2.))
                .pb(px(12.))
                .child(div().child(super::time::chip(this, &p, window, cx))),
        )
        .child(workspaces(this, &p, window, cx));
    div()
        .id("sidebar")
        .debug_selector(|| "sidebar".to_owned())
        .role(Role::Navigation)
        .aria_label("Sidebar")
        .on_action(cx.listener(|this, _: &ColumnLeft, window, cx| {
            if this.sidebar.splitter.is_focused(window) {
                this.nudge_width(-RESIZE_STEP, cx);
            }
        }))
        .on_action(cx.listener(|this, _: &ColumnRight, window, cx| {
            if this.sidebar.splitter.is_focused(window) {
                this.nudge_width(RESIZE_STEP, cx);
            }
        }))
        .relative()
        .w(px(this.width))
        .h_full()
        .flex_none()
        .flex()
        .flex_col()
        .bg(tokens::sidebar(p.mode).bg)
        .text_size(px(13.5))
        .text_color(tokens::sidebar(p.mode).tx)
        .child(top(this, &p))
        .child(
            nav(this, *mine, &stops, &p, cx)
                .border_b_1()
                .border_color(line),
        )
        .child(body)
        .child(bottom)
        .child(account(this, &p, cx))
        .child(resize_edge(&this.sidebar.splitter, cx))
}

/// Create task, and the button that collapses the sidebar.
fn top(this: &Workspace, p: &theme::Palette) -> Div {
    let (over, ring) = (
        tokens::sidebar(p.mode).ctl_hov,
        crate::ui::tokens::FOCUS_RING,
    );
    let outlined = |button: Stateful<Div>, id: &'static str| {
        button
            .h(px(34.))
            .rounded(px(9.))
            .border_1()
            .border_color(tokens::sidebar(p.mode).ctl_bd)
            .relative()
            .flex()
            .items_center()
            .justify_center()
            .clickable()
            .child(ui::hover_fill(
                (ElementId::from(id), "fill"),
                9.,
                tokens::sidebar(p.mode).ctl,
                over,
            ))
            .focus_visible(move |style| style.border_color(ring))
    };
    let create = div()
        .id("create-issue")
        .debug_selector(|| "create-issue".to_owned())
        .role(Role::Button)
        .aria_label("Create task, C")
        .aria_keyshortcuts("C")
        .track_focus(&this.sidebar.create);
    let collapse = div()
        .id("collapse-sidebar")
        .debug_selector(|| "collapse-sidebar".to_owned())
        .role(Role::Button)
        .aria_label(hint("Collapse sidebar, Ctrl+\\"))
        .aria_keyshortcuts(crate::keys::aria("Control+\\"))
        .track_focus(&this.sidebar.collapse);
    div()
        .flex_none()
        .flex()
        .gap(px(6.))
        .pt(px(14.))
        .pb(px(14.))
        .px(px(12.))
        .child(
            outlined(create, "create-issue")
                .flex_1()
                .gap(px(7.))
                .text_size(px(13.))
                .font_weight(FontWeight::MEDIUM)
                .on_click(|_, window, cx| window.dispatch_action(Box::new(CreateIssue), cx))
                .child(ui::icon(Icon::Plus, 14., tokens::sidebar(p.mode).tx))
                .child(ui::words("Create task")),
        )
        .child(tip(
            outlined(collapse, "collapse-sidebar")
                .w(px(34.))
                .on_click(|_, window, cx| window.dispatch_action(Box::new(ToggleSidebar), cx))
                .child(ui::icon(
                    Icon::SidebarCollapse,
                    16.,
                    tokens::sidebar(p.mode).mu,
                )),
            hint("Collapse sidebar  Ctrl+\\"),
        ))
}

/// One page in the nav: its icon and name, marked when it is the one open.
fn nav_page(
    id: &'static str,
    name: &'static str,
    label: String,
    (glyph, current): (Icon, bool),
    focus: &FocusHandle,
    p: &theme::Palette,
) -> Stateful<Div> {
    row(id, Role::Button, label, focus, current, p)
        .debug_selector(move || id.to_owned())
        .gap(px(10.))
        .px(px(10.))
        .text_color(if current {
            tokens::sidebar(p.mode).tx
        } else {
            tokens::sidebar(p.mode).tx2
        })
        .when(current, |row| row.font_weight(FontWeight::MEDIUM))
        .child(ui::icon(
            glyph,
            16.,
            if current {
                tokens::sidebar(p.mode).tx
            } else {
                tokens::sidebar(p.mode).mu
            },
        ))
        .child(div().flex_1().child(name))
}

/// The pages with a count, in the design's order: Home, Inbox, Chat and My tasks. They stand
/// still; Timesheet, Reports, Insights, People and Settings follow in the part that scrolls.
fn nav(
    this: &Workspace,
    mine: usize,
    stops: &[FocusHandle; 9],
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let t = tokens::sidebar(p.mode);
    let counts = this.waiting_counts();
    let page = |id, name, label, glyph, current, focus: &FocusHandle| {
        nav_page(id, name, label, (glyph, current), focus, p)
    };
    let waits = |name: &str, unread: usize, key: &str| match unread {
        0 => format!("{name}, {key}"),
        n => format!("{name}, {n} unread, {key}"),
    };
    let badge = |row: Stateful<Div>, unread: usize| {
        row.when(unread > 0, |row| {
            row.child(ui::badge(
                count(unread),
                theme::UNREAD_FILL,
                gpui_kit::white().into(),
            ))
        })
    };
    let mine_label = match mine {
        0 => "My tasks, G then M".to_owned(),
        n => format!("My tasks, {n} open, G then M"),
    };
    let group = div()
        .id("sidebar-pages")
        .flex_none()
        .px(px(10.))
        .pb(px(1.))
        .flex()
        .flex_col()
        .gap(px(1.))
        .child(
            page(
                "home-entry",
                "Home",
                "Home, G then H".to_owned(),
                Icon::Home,
                this.showing(Kind::Home),
                &stops[0],
            )
            .on_click(|_, window, cx| window.dispatch_action(Box::new(OpenHome), cx)),
        )
        .child(badge(
            page(
                "inbox-entry",
                "Notifications",
                waits("Notifications", counts.activity, "G then I"),
                Icon::Inbox,
                this.on_inbox(),
                &stops[1],
            )
            .on_click(|_, window, cx| window.dispatch_action(Box::new(OpenInbox), cx)),
            counts.activity,
        ))
        .child(badge(
            page(
                "chat-entry",
                "Chat",
                waits("Chat", counts.to_me, "G then C"),
                Icon::Chat,
                this.on_chat(),
                &stops[2],
            )
            .on_click(|_, window, cx| window.dispatch_action(Box::new(OpenChat), cx)),
            counts.to_me,
        ))
        .child(
            page(
                "my-issues-entry",
                "My tasks",
                mine_label,
                Icon::Tasks,
                this.showing(Kind::MyIssues),
                &stops[3],
            )
            .on_click(|_, window, cx| window.dispatch_action(Box::new(OpenMyIssues), cx))
            .when(mine > 0, |row| {
                row.child(ui::badge(count(mine), t.ctl_bd, t.tx2))
            }),
        );
    page_rows(group, cx)
}

/// `rows`, some of the pages: Up and Down walk all of them as one.
fn page_rows(rows: Stateful<Div>, cx: &mut Context<Workspace>) -> Stateful<Div> {
    walked(
        rows,
        |this| this.shown_pages(&this.sidebar.pages),
        Focus::show_page,
        cx,
    )
}

impl Workspace {
    /// The handles of the pages this person has, from the top: a guest has none under People.
    fn shown_pages(&self, pages: &[FocusHandle; 9]) -> Vec<FocusHandle> {
        let mut shown = pages.to_vec();
        if !self.has_work_page() {
            shown.remove(PEOPLE_PAGE);
        }
        shown
    }
}

/// The pages' handles, one of them a Tab stop: the focused one, else the open page, else Home.
fn page_stops(this: &Workspace, pages: &[FocusHandle; 9], window: &Window) -> [FocusHandle; 9] {
    let open = [
        this.showing(Kind::Home),
        this.on_inbox(),
        this.on_chat(),
        this.showing(Kind::MyIssues),
        this.timesheet.is_some(),
        this.reports.is_some(),
        this.insights.is_some(),
        this.work.is_some(),
        this.people.is_some(),
    ];
    let stop = pages
        .iter()
        .position(|page| page.is_focused(window))
        .or_else(|| open.iter().position(|open| *open))
        .unwrap_or(0);
    std::array::from_fn(|at| pages[at].clone().tab_stop(at == stop))
}

/// The nav's pages with no count: Timesheet, Reports, Insights, People for those with a page
/// there, and Settings.
fn plain_pages(
    this: &Workspace,
    stops: &[FocusHandle; 9],
    p: &theme::Palette,
) -> impl Iterator<Item = Stateful<Div>> {
    let page = |id, name, label, glyph, current, focus: &FocusHandle| {
        nav_page(id, name, label, (glyph, current), focus, p)
    };
    let people = this.has_work_page().then(|| {
        page(
            "people-entry",
            "People",
            "People, G then P".to_owned(),
            Icon::NavMembers,
            this.work.is_some(),
            &stops[PEOPLE_PAGE],
        )
        .on_click(|_, window, cx| window.dispatch_action(Box::new(OpenWork), cx))
    });
    [
        page(
            "timesheet-entry",
            "Timesheet",
            "Timesheet, G then T".to_owned(),
            Icon::Clock,
            this.timesheet.is_some(),
            &stops[4],
        )
        .on_click(|_, window, cx| window.dispatch_action(Box::new(OpenTimesheet), cx)),
        page(
            "reports-entry",
            "Reports",
            "Reports, G then R".to_owned(),
            Icon::Reports,
            this.reports.is_some(),
            &stops[5],
        )
        .on_click(|_, window, cx| window.dispatch_action(Box::new(OpenReports), cx)),
        page(
            "insights-entry",
            "Insights",
            hint("Insights, Ctrl+Shift+I").to_owned(),
            Icon::Insights,
            this.insights.is_some(),
            &stops[6],
        )
        .on_click(|_, window, cx| window.dispatch_action(Box::new(OpenInsights), cx)),
    ]
    .into_iter()
    .chain(people)
    .chain([page(
        "settings-entry",
        "Settings",
        hint("Settings, Ctrl+Shift+M").to_owned(),
        Icon::Settings,
        this.people.is_some(),
        &stops[8],
    )
    .on_click(|_, window, cx| window.dispatch_action(Box::new(OpenPeople), cx))])
}

/// A workspace's radio. The chosen one is raised, with the design's drop shadow and top highlight (`Sidebar.dc.html:226`).
fn workspace_radio(
    space: &Space,
    side: &str,
    t: &tokens::Sidebar,
    this: &mut Workspace,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let (id, hov) = (space.id, t.hov);
    let element = SharedString::from(format!("{side}-{id}"));
    let selector = if space.current {
        format!("{side}-current")
    } else {
        element.to_string()
    };
    let focus = this.sidebar.keyed(&element, cx);
    div()
        .id(element)
        .debug_selector(move || selector)
        .role(Role::RadioButton)
        .aria_label(space.name.clone())
        .aria_toggled(Toggled::from(space.current))
        .track_focus(&focus)
        .relative()
        .flex_none()
        .h(px(28.))
        .border_1()
        .border_color(transparent_black())
        .map(|radio| {
            if space.current {
                radio.bg(t.card).border_color(t.card_bd).shadow(vec![
                    BoxShadow::new(px(0.), px(1.), t.sw_sh.into()).blur_radius(px(2.)),
                    BoxShadow::new(px(0.), px(1.), t.sw_hi.into()).inset(),
                ])
            } else {
                radio.clickable().hover(move |style| style.bg(hov))
            }
        })
        .flex()
        .items_center()
        .justify_center()
        .focus_visible(|style| style.border_color(tokens::FOCUS_RING))
        .on_click(cx.listener(move |this, _, window, cx| this.go_to_workspace(id, window, cx)))
}

/// The workspace switcher (`Sidebar.dc.html:105`): the workspaces as radios, each one's name in a
/// tip above while pointed at or focused, then Create a workspace for those who may.
fn workspaces(
    this: &mut Workspace,
    p: &theme::Palette,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> Div {
    let t = tokens::sidebar(p.mode);
    let radios: Vec<_> = (this.spaces().into_iter())
        .map(|space| {
            let group = SharedString::from(format!("space-{}", space.id));
            let radio = workspace_radio(&space, "workspace", &t, this, cx);
            let key = SharedString::from(format!("workspace-{}", space.id));
            let focused = this.sidebar.keyed(&key, cx).is_focused(window);
            // 6 px above the radio, centred on it, as the design's tip at `bottom: 46px`.
            let name = div()
                .absolute()
                .left_0()
                .right_0()
                .bottom(px(34.))
                .flex()
                .justify_center()
                .opacity(if focused { 1. } else { 0. })
                .group_hover(group.clone(), |style| style.opacity(1.))
                .child(
                    div()
                        .flex_none()
                        .whitespace_nowrap()
                        .px(px(9.))
                        .py(px(4.))
                        .rounded(px(7.))
                        .bg(t.pri)
                        .text_color(t.on_pri)
                        .text_size(px(12.))
                        .font_weight(FontWeight::MEDIUM)
                        .child(space.name.clone()),
                );
            radio
                .group(group)
                .flex_1()
                .rounded(px(8.))
                .child(space.mark(18., 5.))
                .child(name)
        })
        .collect();
    let (hov, ring) = (t.hov, tokens::FOCUS_RING);
    let create = this.may_create_workspace().then(|| {
        let create = div()
            .id("create-workspace")
            .debug_selector(|| "create-workspace".to_owned())
            .role(Role::Button)
            .aria_label("Create a workspace")
            .track_focus(&this.sidebar.create_workspace)
            .flex_none()
            .size(px(28.))
            .rounded(px(8.))
            .border_1()
            .border_color(transparent_black())
            .flex()
            .items_center()
            .justify_center()
            .clickable()
            .hover(move |style| style.bg(hov))
            .focus_visible(move |style| style.border_color(ring))
            .on_click(|_, window, cx| window.dispatch_action(Box::new(CreateWorkspace), cx))
            .child(ui::icon(Icon::PlusSmall, 13., t.mu));
        tip(create, "Create a workspace")
    });
    div().px(px(12.)).pb(px(8.)).child(
        div()
            .id("workspaces")
            .role(Role::RadioGroup)
            .aria_label("Switch workspace")
            .flex()
            .gap(px(2.))
            .p(px(3.))
            .rounded(px(11.))
            .bg(t.sw_bg)
            .border_1()
            .border_color(t.sw_bd)
            .children(radios)
            .children(create),
    )
}

/// A count badge's text: 99 and under as written, more as "99+".
fn count(n: usize) -> String {
    if n > 99 {
        "99+".to_owned()
    } else {
        n.to_string()
    }
}

/// The profile footer (`Sidebar.dc.html:112`): avatar with its presence dot, name and email,
/// and ⋯. The whole row opens the account menu: Settings and Sign out.
fn account(this: &Workspace, p: &theme::Palette, cx: &mut Context<Workspace>) -> Div {
    let t = tokens::sidebar(p.mode);
    let open = this.title_menu.is_open(Menu::Account);
    let (hov, ring) = (t.hov, tokens::FOCUS_RING);
    let avatar = profile_avatar(this, 30., t.bg, p);
    let label = account_label(this);
    // The 1 px focus border comes out of the design's 7 x 8 padding, so the row stays 44 px.
    let row = div()
        .id("account")
        .debug_selector(|| "account".to_owned())
        .role(Role::Button)
        .aria_label(label)
        .track_focus(&this.sidebar.account)
        .flex()
        .items_center()
        .gap(px(10.))
        .px(px(7.))
        .py(px(6.))
        .rounded(px(10.))
        .border_1()
        .border_color(transparent_black())
        .clickable()
        .when(open, |row| row.bg(hov))
        .hover(move |style| style.bg(hov))
        .focus_visible(move |style| style.border_color(ring))
        .aria_expanded(open)
        .on_click(title_bar::opens(Menu::Account, cx))
        .child(avatar)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(1.))
                .child(
                    div()
                        .truncate()
                        .text_size(px(13.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(t.tx)
                        .child(this.user_name.clone()),
                )
                .when_some(my_email(this), |who, email| {
                    who.child(
                        div()
                            .truncate()
                            .text_size(px(12.))
                            .text_color(t.mu)
                            .child(email),
                    )
                }),
        )
        .child(ui::icon(Icon::More, 16., t.mu));
    div()
        .relative()
        .flex_none()
        .border_t_1()
        .border_color(t.bd)
        .p(px(8.))
        .child(
            div()
                .relative()
                .child(row)
                .when(open, |row| row.child(account_menu(this, p, cx))),
        )
}

/// The signed-in person's avatar in the design's `av` and `avFg`, on `behind`.
fn profile_avatar(this: &Workspace, size: f32, behind: Rgba, p: &theme::Palette) -> Div {
    let t = tokens::sidebar(p.mode);
    let face = {
        let model = this.engine.model();
        ui::Face {
            slot: 0,
            presence: model.presence(model.me()),
            picture: model.member(model.me()).and_then(|me| me.picture),
        }
    };
    ui::avatar_on(&this.user_name, Some(face), size, behind, p)
        .bg(t.av)
        .text_color(t.av_fg)
        .child(spots::name("own-picture"))
}

/// Says what the avatar's sign shows, for those who cannot see it.
fn account_label(this: &Workspace) -> String {
    format!(
        "Account menu for {}, {}",
        this.user_name,
        status::own_words(this)
    )
}

/// The signed-in person's email, once their row is here.
fn my_email(this: &Workspace) -> Option<SharedString> {
    let model = this.engine.model();
    let me = model.member(model.actor(None)?.user)?;
    Some(me.email.clone().into())
}

/// The card over this person's own picture.
fn account_menu(this: &Workspace, p: &theme::Palette, cx: &Context<Workspace>) -> Div {
    let face = profile_avatar(this, 36., tokens::page(p.mode).menu, p);
    status::card(this, face, p, cx)
}

/// The right edge: drag to resize, or focus it and use Left and Right.
fn resize_edge(focus: &FocusHandle, cx: &mut Context<Workspace>) -> impl IntoElement {
    div()
        .id("sidebar-resize")
        .track_focus(focus)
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

#[cfg(test)]
mod tests;
