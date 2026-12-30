//! A task as a row of Home's Up next and of My tasks, and what its buttons and keys change
//! where it stands (`Dashboard.dc.html:117`, `MyTasks.dc.html:121`).
use crate::ui::Clickable as _;
use std::{collections::HashMap, time::Duration};

use domain::{
    Action, AutoTimer, Day, DomainError, IssueId, IssueType, Priority, ProjectId, StatusCategory,
    TITLE_MAX, Target, UserId, WorkflowStateId, can, day_clock_text, is_late, issue_title,
};
use gpui_kit::{
    AnyElement, ClickEvent, Div, Easing, FocusHandle, FontWeight, KeyboardButton,
    KeyboardClickEvent, Rgba, Role, SharedString, Stateful, TimedTransformation, Transformation,
    Window, canvas, component::tooltip::Tooltip, div, point, prelude::*, size, svg,
    transparent_black,
};
use protocol::{IssuePatch, IssueRow, Op, ProjectRow, Set, StateRow};
use uuid::Uuid;

use super::{
    super::{
        LogTime, PickAssignee, PickCycle, PickDue, PickEstimate, PickLabels, PickMilestone,
        PickParent, PickPriority, PickRelease, PickStart, PickStatus, ToggleDone, ToggleTimer,
        Workspace,
        panel::{Property, priority_label},
        picker::Value,
        planning::{date_text, day_and_minute, issue_key, today},
    },
    Kind, Target as Line,
};
use crate::{
    components::priority::{bar_colours, edge},
    icons::Icon,
    scale::px,
    spots, theme,
    theme::StatusLook,
    ui::tokens,
};

/// How much of a row fits: the project's name goes first, then the key
/// (`Dashboard.dc.html:85-86`).
#[derive(Clone, Copy)]
pub(in crate::views) struct Fit {
    /// Over 900 px of page: two columns, and rows name their project.
    pub(in crate::views) wide: bool,
    /// Over 720 px of page: full padding, and rows show their key.
    pub(in crate::views) full: bool,
}

/// One of my issues with its project and status.
pub(in crate::views) struct Mine<'a> {
    pub(in crate::views) issue: &'a IssueRow,
    pub(in crate::views) project: &'a ProjectRow,
    pub(in crate::views) state: &'a StateRow,
}

impl Mine<'_> {
    /// Not done or canceled.
    pub(in crate::views) fn is_open(&self) -> bool {
        !matches!(
            self.state.category,
            StatusCategory::Done | StatusCategory::Canceled
        )
    }
}

/// My live issues in live projects, whatever their status.
pub(in crate::views) fn mine(model: &client::Model) -> Vec<Mine<'_>> {
    let states: HashMap<_, _> = model.states().map(|state| (state.id, state)).collect();
    model
        .mine()
        .filter_map(|issue| {
            Some(Mine {
                issue,
                project: model.project(issue.project).filter(|p| !p.archived)?,
                state: states.get(&issue.state)?,
            })
        })
        .collect()
}

/// What one row shows.
pub(super) struct Task {
    pub(super) id: IssueId,
    pub(super) key: String,
    pub(super) title: String,
    pub(super) project: String,
    /// The project's colour, as stored.
    pub(super) colour: String,
    status: String,
    look: StatusLook,
    pub(super) priority: Priority,
    due: Option<Day>,
    /// The time it is due on that day, in minutes after midnight.
    minute: Option<u16>,
    pub(super) done: bool,
    /// My timer runs on it.
    running: bool,
}

impl Task {
    fn of(model: &client::Model, mine: &Mine) -> Self {
        Self {
            id: mine.issue.id,
            key: issue_key(model, mine.issue),
            title: mine.issue.title.clone(),
            project: mine.project.name.clone(),
            colour: mine.project.color.clone(),
            status: mine.state.name.clone(),
            look: StatusLook::of(mine.state),
            priority: mine.issue.priority,
            due: mine.issue.due,
            minute: mine.issue.due_minute,
            done: !mine.is_open(),
            running: model
                .running_timer()
                .is_some_and(|entry| entry.issue == mine.issue.id),
        }
    }

    /// "WEB-2 Soon, Website, Today, tracking", as a screen reader says the row.
    pub(super) fn label(&self, now: (Day, u16)) -> String {
        let mut parts = vec![format!("{} {}", self.key, self.title), self.project.clone()];
        if self.done {
            parts.push("done".to_owned());
        } else if self.due.is_some() {
            parts.push(due_label((self.due, self.minute), self.done, now));
        }
        if self.running {
            parts.push("tracking".to_owned());
        }
        parts.join(", ")
    }

    /// "High priority", or "No priority".
    pub(super) fn priority_name(&self) -> String {
        match self.priority {
            Priority::None => priority_label(Priority::None).to_owned(),
            level => format!("{} priority", priority_label(level)),
        }
    }
}

/// "Overdue", "Today", "Tomorrow", "Dec 18" or "No date"; a done task says its date
/// (`dueL`, `Dashboard.dc.html:200`). Due at a time today, it says that: "5:00 pm".
pub(in crate::views) fn due_label(
    (due, minute): (Option<Day>, Option<u16>),
    done: bool,
    now: (Day, u16),
) -> String {
    let today = now.0;
    match due {
        None => "No date".to_owned(),
        Some(due) if done => date_text(due, today),
        Some(due) if is_late(due, minute, now) => "Overdue".to_owned(),
        Some(due) if due == today => minute.map_or_else(|| "Today".to_owned(), day_clock_text),
        Some(due) if due == today.plus(1) => "Tomorrow".to_owned(),
        Some(due) => date_text(due, today),
    }
}

/// A due date's colour and weight (`dueFg`, `dueW`; `Dashboard.dc.html:276`).
fn due_tone(task: &Task, now: (Day, u16), page: &tokens::PageColors) -> (Rgba, FontWeight) {
    match task.due {
        Some(due) if !task.done && is_late(due, task.minute, now) => {
            (page.bad_fg, FontWeight::MEDIUM)
        }
        Some(due) if !task.done && due == now.0 => (page.warn_fg, FontWeight::MEDIUM),
        Some(_) if !task.done => (page.tx3, FontWeight::NORMAL),
        _ => (page.mu, FontWeight::NORMAL),
    }
}

/// Three bars, 4, 7 and 11 px tall; all faint without a priority.
pub(super) fn bars(priority: Priority, page: &tokens::PageColors, mode: theme::Mode) -> Div {
    div().flex().items_end().gap(px(1.5)).h(px(11.)).children(
        bar_colours(priority, mode)
            .unwrap_or([page.b4; 3])
            .into_iter()
            .zip([4., 7., 11.])
            .map(|(colour, height)| div().w(px(3.)).h(px(height)).rounded(px(1.)).bg(colour)),
    )
}

/// A button inside a row (`.ib`): pressing it leaves the row closed. The row is the one tab
/// stop, so its keys do the same from there.
fn cell(
    name: &'static str,
    task: &Task,
    label: String,
    page: &tokens::PageColors,
    cx: &mut Context<Workspace>,
    press: impl Fn(&mut Workspace, IssueId, &mut Window, &mut Context<Workspace>) + 'static,
) -> Stateful<Div> {
    let (id, hov) = (task.id, page.hov);
    let selector = format!("row-{name}-{}", task.key);
    div()
        .id(SharedString::from(format!("row-{name}-{id}")))
        .debug_selector(move || selector.clone())
        .role(Role::Button)
        .aria_label(label)
        .flex_none()
        .size(px(26.))
        .rounded(px(7.))
        .flex()
        .items_center()
        .justify_center()
        .clickable()
        .hover(move |button| button.bg(hov))
        .on_click(cx.listener(move |this, _, window, cx| {
            cx.stop_propagation();
            press(this, id, window, cx);
        }))
        .child(spots::spot(None))
}

/// A cell that opens the picker for `property`.
fn pick(
    name: &'static str,
    task: &Task,
    label: String,
    property: Property,
    page: &tokens::PageColors,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    cell(name, task, label, page, cx, move |this, id, window, cx| {
        this.open_picker_on(vec![id], property, window, cx);
    })
}

/// "Tracking" beside the title while my timer runs there; its dot breathes (`.live`).
fn tracking(page: &tokens::PageColors) -> Div {
    div()
        .flex_none()
        .flex()
        .items_center()
        .gap(px(5.))
        .text_size(px(12.))
        .text_color(page.ok_fg)
        .child(
            svg()
                .path(Icon::Dot.path())
                .flex_none()
                .size(px(7.))
                .text_color(tokens::MARK_DONE)
                .with_timed_transformation(
                    TimedTransformation::new(Duration::from_millis(800))
                        .from(Transformation::scale(size(1., 1.)))
                        .to(Transformation::scale(size(1., 1.)).with_alpha(0.35))
                        .with_easing(Easing::EaseInOut)
                        .alternate()
                        .with_max_fps(30.),
                ),
        )
        .child("Tracking")
}

/// The timer button, there under the pointer or while the row has focus.
fn timer(
    task: &Task,
    group: &SharedString,
    shown: bool,
    page: &tokens::PageColors,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let (icon, label) = if task.running {
        (Icon::Stop, "Stop timer")
    } else {
        (Icon::Play, "Start timer")
    };
    let own = SharedString::from(format!("row-timer-icon-{}", task.id));
    let tx = page.tx;
    cell(
        "timer",
        task,
        label.to_owned(),
        page,
        cx,
        |this, id, _, cx| {
            this.toggle_timer_on(id, cx);
        },
    )
    .size(px(28.))
    .rounded(px(8.))
    .group(own.clone())
    .tooltip(move |window, cx| Tooltip::new(label).build(window, cx))
    .opacity(if shown { 1. } else { 0. })
    .group_hover(group.clone(), |button| button.opacity(1.))
    .child(
        svg()
            .path(icon.path())
            .flex_none()
            .size(px(11.))
            .text_color(page.mu)
            .group_hover(own, move |icon| icon.text_color(tx)),
    )
}

/// The project's dot and name, 136 px wide.
fn project(task: &Task, page: &tokens::PageColors, accent: Rgba) -> Div {
    div()
        .w(px(136.))
        .flex_none()
        .flex()
        .items_center()
        .gap(px(7.))
        .text_size(px(12.5))
        .text_color(page.tx3)
        .child(
            div()
                .flex_none()
                .size(px(7.))
                .rounded_full()
                .bg(theme::hex(&task.colour, accent)),
        )
        .child(div().min_w_0().truncate().child(task.project.clone()))
}

/// The title, and "Tracking" after it while my timer runs there.
fn title(task: &Task, page: &tokens::PageColors) -> Div {
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .items_center()
        .gap(px(8.))
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_size(px(13.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(if task.done { page.mu } else { page.tx })
                .child(task.title.clone()),
        )
        .when(task.running, |title| title.child(tracking(page)))
}

/// The due date, right-aligned in 86 px; it opens the due picker.
pub(super) fn due(
    task: &Task,
    now: (Day, u16),
    page: &tokens::PageColors,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let (ink, weight) = due_tone(task, now, page);
    let text = due_label((task.due, task.minute), task.done, now);
    let label = format!("Due {text}. Change due date");
    pick("due", task, label, Property::Due, page, cx)
        .w(px(86.))
        .px(px(6.))
        .justify_end()
        .whitespace_nowrap()
        .text_size(px(12.5))
        .font_weight(weight)
        .font_features(theme::tabular())
        .text_color(ink)
        .child(text)
}

/// Whether a click came from Space, which marks a task done, not from Enter or the pointer.
pub(super) fn is_space(event: &ClickEvent) -> bool {
    matches!(
        event,
        ClickEvent::Keyboard(KeyboardClickEvent {
            button: KeyboardButton::Space,
            ..
        })
    )
}

/// The priority bars, which open the priority picker.
fn priority(
    task: &Task,
    page: &tokens::PageColors,
    mode: theme::Mode,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let name = task.priority_name();
    let label = format!("{name}. Change priority");
    pick("priority", task, label, Property::Priority, page, cx)
        .tooltip(move |window, cx| Tooltip::new(name.clone()).build(window, cx))
        .child(bars(task.priority, page, mode))
}

/// The status glyph, which opens the status picker.
fn status(task: &Task, page: &tokens::PageColors, cx: &mut Context<Workspace>) -> Stateful<Div> {
    let name = task.status.clone();
    let label = format!("{name}. Change status");
    let glyph = theme::status_icon_sized(
        SharedString::from(format!("row-status-icon-{}", task.id)),
        task.look,
        17.,
        cx,
    )
    .into_any_element();
    pick("status", task, label, Property::Status, page, cx)
        .mx(px(-4.))
        .tooltip(move |window, cx| Tooltip::new(name.clone()).build(window, cx))
        .child(glyph)
}

/// One task: priority, key, status, title, project, due and timer. Enter or a click opens it; Space marks it done or puts it back.
fn row(
    task: &Task,
    focus: &FocusHandle,
    (fit, round): (Fit, bool),
    p: &theme::Palette,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let (page, now, id) = (tokens::page(p.mode), day_and_minute(), task.id);
    let group = SharedString::from(format!("task-row-{id}"));
    let inner = div()
        .id(SharedString::from(format!("mine-issue-{id}")))
        .role(Role::ListItem)
        .aria_label(task.label(now))
        .track_focus(focus)
        .size_full()
        // The clear frame turns into the focus ring.
        .px(px(13.))
        .border_1()
        .border_color(transparent_black())
        .when(round, |row| row.rounded_b(px(13.)))
        .focus_visible(|row| row.border_color(tokens::FOCUS_RING))
        .hover(move |row| row.bg(page.row_hov_card))
        .flex()
        .items_center()
        .gap(px(10.))
        .clickable()
        .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
            this.press_task(id, event, window, cx);
        }))
        .relative()
        .children(edge(
            "row-edge",
            domain::urgency(task.priority, task.done, task.due, now.0),
            0.,
            p.mode,
        ))
        .child(spots::spot(Some(focus)))
        .child(priority(task, &page, p.mode, cx))
        .when(fit.full, |row| {
            row.child(
                div()
                    .w(px(62.))
                    .flex_none()
                    .font_family(theme::MONO)
                    .font_features(theme::tabular())
                    .text_size(px(12.))
                    .text_color(page.mu)
                    .child(task.key.clone()),
            )
        })
        .child(status(task, &page, cx))
        .child(title(task, &page))
        .when(fit.wide, |row| row.child(project(task, &page, p.accent)))
        .child(due(task, now, &page, cx).when(!fit.wide, Styled::w_auto))
        .child(timer(task, &group, focus.is_focused(window), &page, cx));
    div()
        .group(group)
        .size_full()
        .border_t_1()
        .border_color(page.line)
        .child(inner)
        .into_any_element()
}

/// The tasks of `ids` as this client has them now.
pub(super) fn tasks_of(this: &Workspace, ids: impl Iterator<Item = IssueId>) -> Vec<Task> {
    let model = this.engine.model();
    let states: HashMap<_, _> = model.states().map(|state| (state.id, state)).collect();
    ids.filter_map(|id| {
        let issue = model.issue(id)?;
        let mine = Mine {
            issue,
            project: model.project(issue.project)?,
            state: states.get(&issue.state)?,
        };
        Some(Task::of(&model, &mine))
    })
    .collect()
}

/// A row, its 1 px rule above included.
const ROW: f32 = 44.;
/// How many rows are drawn past each edge of the view.
const SPARE: f32 = 4.;

/// The rows of `ids`. Only those in view are drawn, with both ends and the focused row's
/// neighbours, so that Tab and J/K always find one. `round` ends a card.
pub(in crate::views) fn lines(
    ids: Vec<IssueId>,
    fit: Fit,
    round: bool,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let (count, height) = (ids.len(), px(ROW));
    let workspace = cx.entity();
    canvas(
        move |bounds, window, cx| {
            let seen = window.content_mask().bounds;
            let (from, to) = (seen.top() - height * SPARE, seen.bottom() + height * SPARE);
            let mut rows = workspace.update(cx, |this, cx| {
                let focused = this
                    .mine
                    .as_mut()
                    .and_then(|screen| screen.follow(&ids, bounds, height, window, cx));
                let near = |at: usize| {
                    at == 0
                        || at + 1 == count
                        || focused.is_some_and(|focused| focused.abs_diff(at) <= 1)
                        || (from..to).contains(&(bounds.top() + height * at))
                };
                let drawn = ids.iter().enumerate().filter(|(at, _)| near(*at));
                let drawn: Vec<(usize, IssueId)> = drawn.map(|(at, id)| (at, *id)).collect();
                let tasks = tasks_of(this, drawn.iter().map(|(_, id)| *id));
                let p = theme::palette(cx);
                let mut rows = Vec::with_capacity(tasks.len());
                for task in &tasks {
                    let at = drawn.iter().find(|(_, id)| *id == task.id);
                    let (Some((at, _)), Some(screen)) = (at, &mut this.mine) else {
                        continue;
                    };
                    let focus = screen.row_focus(Line::Issue(task.id), cx);
                    let look = (fit, round && at + 1 == count);
                    let top = bounds.top() + height * *at;
                    rows.push((top, row(task, &focus, look, &p, window, cx)));
                }
                rows
            });
            for (top, row) in &mut rows {
                let space = size(bounds.size.width.into(), height.into());
                row.layout_as_root(space, window, cx);
                row.prepaint_at(point(bounds.left(), *top), window, cx);
            }
            rows
        },
        |_, mut rows, window, cx| {
            for (_, row) in &mut rows {
                row.paint(window, cx);
            }
        },
    )
    .w_full()
    .h(height * count)
    .into_any_element()
}

/// `A` opens the picker for `property` on what the keys aim at.
fn picks<A: gpui_kit::Action>(
    region: Stateful<Div>,
    property: Property,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    region.on_action(cx.listener(move |this, _: &A, window, cx| {
        let ids = this.aimed(window);
        if ids.is_empty() {
            cx.propagate();
        } else {
            this.change(ids, property, window, cx);
        }
    }))
}

/// `A` runs `act` on the focused row's task, or goes on up when no row has focus.
fn on_row<A: gpui_kit::Action>(
    region: Stateful<Div>,
    cx: &mut Context<Workspace>,
    act: impl Fn(&mut Workspace, IssueId, &mut Window, &mut Context<Workspace>) + 'static,
) -> Stateful<Div> {
    region.on_action(cx.listener(
        move |this, _: &A, window, cx| match this.focused_task(window) {
            Some(id) => act(this, id, window, cx),
            None => cx.propagate(),
        },
    ))
}

/// The usual keys on Home's focused row, or on My tasks' ticked or selected ones, whichever
/// projects they come from.
pub(in crate::views) fn row_actions(
    region: Stateful<Div>,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let region = picks::<PickStatus>(region, Property::Status, cx);
    let region = picks::<PickPriority>(region, Property::Priority, cx);
    let region = picks::<PickAssignee>(region, Property::Assignee, cx);
    let region = picks::<PickLabels>(region, Property::Labels, cx);
    let region = picks::<PickStart>(region, Property::Start, cx);
    let region = picks::<PickDue>(region, Property::Due, cx);
    let region = picks::<PickEstimate>(region, Property::Estimate, cx);
    let region = picks::<PickParent>(region, Property::Parent, cx);
    let region = picks::<PickMilestone>(region, Property::Milestone, cx);
    let region = picks::<PickRelease>(region, Property::Release, cx);
    let region = picks::<PickCycle>(region, Property::Cycle, cx);
    let region = on_row::<ToggleTimer>(region, cx, |this, id, _, cx| this.toggle_timer_on(id, cx));
    let region = on_row::<ToggleDone>(region, cx, |this, id, _, cx| this.toggle_task_done(id, cx));
    on_row::<LogTime>(region, cx, |this, id, window, cx| {
        this.log_time_on(id, today(), window, cx);
    })
}

/// `project`'s statuses in board order, with what each counts as.
pub(super) fn statuses(
    model: &client::Model,
    project: ProjectId,
) -> Vec<(WorkflowStateId, StatusCategory)> {
    let mut states: Vec<_> = model.states().filter(|s| s.project == project).collect();
    states.sort_by(|a, b| a.sort_key.cmp(&b.sort_key));
    states.iter().map(|s| (s.id, s.category)).collect()
}

impl Workspace {
    /// Enter or a click on a task opens it; Space, on Home and My tasks, marks it done or puts it
    /// back.
    pub(in crate::views) fn press_task(
        &mut self,
        id: IssueId,
        event: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.mine.is_none() {
            self.open_panel(id, window, cx);
        } else if is_space(event) {
            self.toggle_task_done(id, cx);
        } else {
            self.open_line(Line::Issue(id), window, cx);
        }
    }

    /// The task whose row has focus on Home, or the selected one on My tasks.
    pub(super) fn focused_task(&self, window: &Window) -> Option<IssueId> {
        if self.showing(Kind::MyIssues) {
            return self.selection();
        }
        match self.focused_line(window)? {
            Line::Issue(id) => Some(id),
            Line::Project(_) => None,
        }
    }

    /// Starts my timer on `id`, or stops it when it runs there.
    fn toggle_timer_on(&mut self, id: IssueId, cx: &mut Context<Self>) {
        let here = self
            .engine
            .model()
            .running_timer()
            .is_some_and(|entry| entry.issue == id);
        let todo = if here {
            AutoTimer::Stop
        } else {
            AutoTimer::Start
        };
        self.run_auto_timer(todo, id, cx);
    }

    /// Closes `id`, or puts it back in the status it had when Home first listed it; both come
    /// with Undo.
    pub(super) fn toggle_task_done(&mut self, id: IssueId, cx: &mut Context<Self>) {
        let found = {
            let model = self.engine.model();
            mine(&model)
                .iter()
                .find(|mine| mine.issue.id == id)
                .map(|mine| {
                    let done = !mine.is_open();
                    let to = done.then(|| self.listed_as(id)).flatten().or_else(|| {
                        domain::done_toggle(&statuses(&model, mine.project.id), mine.state.id)
                    });
                    (issue_key(&model, mine.issue), done, to)
                })
        };
        let Some((key, done, to)) = found else {
            return;
        };
        let Some(to) = to else {
            return self.show_toast("This project has no status to move it to.", cx);
        };
        let Some(op) = self.pick_op(id, Value::State(to)) else {
            return;
        };
        if let Some(step) = self.edit(vec![op], cx) {
            let did = if done { "reopened" } else { "marked done" };
            self.show_undo(format!("{key} {did}."), step, cx);
        }
    }

    /// Says why there is no project to add a task to.
    pub(in crate::views) fn no_task_project(&mut self, cx: &mut Context<Self>) {
        let none = !self.engine.model().projects().any(|p| !p.archived);
        let why = if none {
            self.no_project_yet()
        } else {
            "You can't add tasks to any of these projects."
        };
        self.show_toast(why, cx);
    }

    /// The live projects where I may add tasks, by name, each with its colour as stored.
    pub(super) fn task_projects(&self) -> Vec<(ProjectId, String, String)> {
        let model = self.engine.model();
        let mut open: Vec<_> = model
            .projects()
            .filter(|project| !project.archived)
            .filter(|project| {
                let target = Target {
                    visibility: project.visibility,
                    assignee: None,
                };
                model
                    .actor(Some(project.id))
                    .is_some_and(|actor| can(&actor, Action::CreateIssue, &target))
            })
            .collect();
        open.sort_by(|a, b| a.name.cmp(&b.name).then(a.key.cmp(&b.key)));
        open.iter()
            .map(|project| (project.id, project.name.clone(), project.color.clone()))
            .collect()
    }

    /// Where a task typed on Home or My tasks goes: the project last open, else the first by
    /// name, of those where I may add tasks.
    pub(in crate::views) fn task_project(&self) -> Option<ProjectId> {
        let open = self.task_projects();
        open.iter()
            .find(|(id, ..)| Some(*id) == self.selected)
            .or(open.first())
            .map(|(id, ..)| *id)
    }

    /// Adds the task `typed` to `project`, in `state` or where its tasks start, mine and due on
    /// `due`; gives its title once sent. A refusal says why and gives `None`, so what was typed stays.
    pub(in crate::views) fn add_task(
        &mut self,
        typed: &str,
        (project, state): (ProjectId, Option<WorkflowStateId>),
        due: Option<Day>,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        let me = self.engine.model().me();
        let (id, title) = self.new_task(typed, (project, state), Some(me), cx)?;
        if let Some(due) = due {
            let patch = IssuePatch {
                due: Some(Set::To(due)),
                ..IssuePatch::default()
            };
            self.mutate(Op::UpdateIssue { id, patch }, cx);
        }
        Some(title)
    }

    /// The same for anyone, or nobody, and with no due date; gives its id and title.
    pub(in crate::views) fn new_task(
        &mut self,
        typed: &str,
        (project, state): (ProjectId, Option<WorkflowStateId>),
        assignee: Option<UserId>,
        cx: &mut Context<Self>,
    ) -> Option<(IssueId, String)> {
        let title = match issue_title(typed) {
            Ok(title) => title.to_owned(),
            Err(DomainError::TitleTooLong) => {
                self.show_toast(format!("Titles can be at most {TITLE_MAX} characters."), cx);
                return None;
            }
            Err(_) => return None,
        };
        let start = state.or_else(|| {
            let model = self.engine.model();
            domain::start_state(&statuses(&model, project))
        });
        let Some((state, sort_key)) = start.and_then(|s| Some((s, self.end_of(project, s)?)))
        else {
            self.show_toast(
                "This project is still being set up. Try again in a moment.",
                cx,
            );
            return None;
        };
        if !self.can_write(cx) {
            return None;
        }
        let id = IssueId::from_uuid(Uuid::now_v7());
        let made = Op::CreateIssue {
            id,
            project,
            title: title.clone(),
            description_md: String::new(),
            state,
            issue_type: IssueType::Task,
            priority: Priority::None,
            assignee,
            sort_key,
        };
        self.mutate(made, cx).then_some((id, title))
    }
}
