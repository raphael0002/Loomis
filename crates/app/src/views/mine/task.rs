//! A task as a row of Home's Up next and of My tasks, and what its buttons and keys change
//! where it stands (`Dashboard.dc.html:117`, `MyTasks.dc.html:121`).
use std::{collections::HashMap, time::Duration};

use domain::{
    Action, AutoTimer, Day, DomainError, IssueId, IssueType, Priority, ProjectId, StatusCategory,
    TITLE_MAX, Target, WorkflowStateId, can, issue_title,
};
use gpui_kit::{
    AnyElement, ClickEvent, Div, Easing, FocusHandle, FontWeight, KeyboardButton,
    KeyboardClickEvent, Rgba, Role, SharedString, Stateful, TimedTransformation, Transformation,
    Window, component::tooltip::Tooltip, div, prelude::*, size, svg, transparent_black,
};
use protocol::{IssuePatch, IssueRow, Op, ProjectRow, Set, StateRow};
use uuid::Uuid;

use super::{
    super::{
        LogTime, PickAssignee, PickCycle, PickDue, PickEstimate, PickLabels, PickMilestone,
        PickParent, PickPriority, PickStatus, ToggleDone, ToggleTimer, Workspace,
        panel::{Property, priority_label},
        picker::Value,
        planning::{date_text, issue_key, today},
    },
    Target as Line,
};
use crate::{
    components::priority::bar_colours, icons::Icon, scale::px, spots, theme, theme::StatusLook,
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
pub(in crate::views) struct Task {
    pub(in crate::views) id: IssueId,
    key: String,
    title: String,
    project: String,
    colour: String,
    status: String,
    look: StatusLook,
    priority: Priority,
    due: Option<Day>,
    done: bool,
    /// My timer runs on it.
    running: bool,
}

impl Task {
    pub(in crate::views) fn of(model: &client::Model, mine: &Mine) -> Self {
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
            done: !mine.is_open(),
            running: model
                .running_timer()
                .is_some_and(|entry| entry.issue == mine.issue.id),
        }
    }

    /// "WEB-2 Soon, Website, Today, tracking", as a screen reader says the row.
    fn label(&self, today: Day) -> String {
        let mut parts = vec![format!("{} {}", self.key, self.title), self.project.clone()];
        if self.done {
            parts.push("done".to_owned());
        } else if self.due.is_some() {
            parts.push(due_label(self.due, self.done, today));
        }
        if self.running {
            parts.push("tracking".to_owned());
        }
        parts.join(", ")
    }
}

/// "Overdue", "Today", "Tomorrow", "Dec 18" or "No date"; a done task says its date
/// (`dueL`, `Dashboard.dc.html:200`).
pub(in crate::views) fn due_label(due: Option<Day>, done: bool, today: Day) -> String {
    match due {
        None => "No date".to_owned(),
        Some(due) if done => date_text(due, today),
        Some(due) if due < today => "Overdue".to_owned(),
        Some(due) if due == today => "Today".to_owned(),
        Some(due) if due == today.plus(1) => "Tomorrow".to_owned(),
        Some(due) => date_text(due, today),
    }
}

/// A due date's colour and weight (`dueFg`, `dueW`; `Dashboard.dc.html:276`).
fn due_tone(task: &Task, today: Day, page: &tokens::PageColors) -> (Rgba, FontWeight) {
    match task.due {
        Some(due) if !task.done && due < today => (page.bad_fg, FontWeight::MEDIUM),
        Some(due) if !task.done && due == today => (page.warn_fg, FontWeight::MEDIUM),
        Some(_) if !task.done => (page.tx3, FontWeight::NORMAL),
        _ => (page.mu, FontWeight::NORMAL),
    }
}

/// Three bars, 4, 7 and 11 px tall; all faint without a priority.
fn bars(priority: Priority, page: &tokens::PageColors, mode: theme::Mode) -> Div {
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
        .cursor_pointer()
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
fn due(
    task: &Task,
    today: Day,
    page: &tokens::PageColors,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let (ink, weight) = due_tone(task, today, page);
    let text = due_label(task.due, task.done, today);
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

/// One task: priority, key, status, title, project, due and timer. Enter or a click opens it;
/// Space marks it done or puts it back.
pub(in crate::views) fn row(
    task: &Task,
    focus: &FocusHandle,
    fit: Fit,
    p: &theme::Palette,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let (page, today, id) = (tokens::page(p.mode), today(), task.id);
    let group = SharedString::from(format!("task-row-{id}"));
    let priority = match task.priority {
        Priority::None => priority_label(Priority::None).to_owned(),
        level => format!("{} priority", priority_label(level)),
    };
    let status = task.status.clone();
    let priority_button = pick(
        "priority",
        task,
        format!("{priority}. Change priority"),
        Property::Priority,
        &page,
        cx,
    )
    .tooltip(move |window, cx| Tooltip::new(priority.clone()).build(window, cx))
    .child(bars(task.priority, &page, p.mode));
    let status_button = pick(
        "status",
        task,
        format!("{status}. Change status"),
        Property::Status,
        &page,
        cx,
    )
    .mx(px(-4.))
    .tooltip(move |window, cx| Tooltip::new(status.clone()).build(window, cx))
    .child(theme::status_icon_sized(
        SharedString::from(format!("row-status-icon-{id}")),
        task.look,
        17.,
        cx,
    ));
    let inner = div()
        .id(SharedString::from(format!("mine-issue-{id}")))
        .role(Role::ListItem)
        .aria_label(task.label(today))
        .track_focus(focus)
        // 43 px under the 1 px rule above: the design's 44 px row. The clear frame turns into
        // the focus ring.
        .h(px(43.))
        .px(px(13.))
        .border_1()
        .border_color(transparent_black())
        .focus_visible(|row| row.border_color(tokens::FOCUS_RING))
        .hover(move |row| row.bg(page.row_hov_card))
        .flex()
        .items_center()
        .gap(px(10.))
        .cursor_pointer()
        .on_click(
            cx.listener(move |this, event: &ClickEvent, window, cx| match event {
                ClickEvent::Keyboard(KeyboardClickEvent {
                    button: KeyboardButton::Space,
                    ..
                }) => this.toggle_task_done(id, cx),
                _ => this.open_line(Line::Issue(id), window, cx),
            }),
        )
        .child(spots::spot(Some(focus)))
        .child(priority_button)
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
        .child(status_button)
        .child(title(task, &page))
        .when(fit.wide, |row| row.child(project(task, &page, p.accent)))
        .child(due(task, today, &page, cx))
        .child(timer(task, &group, focus.is_focused(window), &page, cx));
    div()
        .group(group)
        .border_t_1()
        .border_color(page.line)
        .child(inner)
        .into_any_element()
}

/// `A` opens the picker for `property` on the focused row.
fn picks<A: gpui_kit::Action>(
    region: Stateful<Div>,
    property: Property,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    on_row::<A>(region, cx, move |this, id, window, cx| {
        this.open_picker_on(vec![id], property, window, cx);
    })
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

/// The usual keys on the focused row: a screen has no selected issue of its own, so without
/// these they would do nothing here.
pub(in crate::views) fn row_actions(
    region: Stateful<Div>,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let region = picks::<PickStatus>(region, Property::Status, cx);
    let region = picks::<PickPriority>(region, Property::Priority, cx);
    let region = picks::<PickAssignee>(region, Property::Assignee, cx);
    let region = picks::<PickLabels>(region, Property::Labels, cx);
    let region = picks::<PickDue>(region, Property::Due, cx);
    let region = picks::<PickEstimate>(region, Property::Estimate, cx);
    let region = picks::<PickParent>(region, Property::Parent, cx);
    let region = picks::<PickMilestone>(region, Property::Milestone, cx);
    let region = picks::<PickCycle>(region, Property::Cycle, cx);
    let region = on_row::<ToggleTimer>(region, cx, |this, id, _, cx| this.toggle_timer_on(id, cx));
    let region = on_row::<ToggleDone>(region, cx, |this, id, _, cx| this.toggle_task_done(id, cx));
    on_row::<LogTime>(region, cx, |this, id, window, cx| {
        this.log_time_on(id, today(), window, cx);
    })
}

/// `project`'s statuses in board order, with what each counts as.
fn statuses(model: &client::Model, project: ProjectId) -> Vec<(WorkflowStateId, StatusCategory)> {
    let mut states: Vec<_> = model.states().filter(|s| s.project == project).collect();
    states.sort_by(|a, b| a.sort_key.cmp(&b.sort_key));
    states.iter().map(|s| (s.id, s.category)).collect()
}

impl Workspace {
    /// The task whose row has focus.
    fn focused_task(&self, window: &Window) -> Option<IssueId> {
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
    fn toggle_task_done(&mut self, id: IssueId, cx: &mut Context<Self>) {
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
            "Create a project first: press Ctrl+Shift+N."
        } else {
            "You can't add tasks to any of these projects."
        };
        self.show_toast(why, cx);
    }

    /// Where a task typed on Home or My tasks goes: the project last open, else the first by
    /// name, of those where I may add tasks.
    pub(in crate::views) fn task_project(&self) -> Option<ProjectId> {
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
            .find(|project| Some(project.id) == self.selected)
            .or(open.first())
            .map(|project| project.id)
    }

    /// Adds the task `typed` to `project`, mine and due on `due`; gives its title once sent. A
    /// refusal says why and gives `None`, so what was typed stays.
    pub(in crate::views) fn add_task(
        &mut self,
        typed: &str,
        project: ProjectId,
        due: Option<Day>,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        let title = match issue_title(typed) {
            Ok(title) => title.to_owned(),
            Err(DomainError::TitleTooLong) => {
                self.show_toast(format!("Titles can be at most {TITLE_MAX} characters."), cx);
                return None;
            }
            Err(_) => return None,
        };
        let (me, start) = {
            let model = self.engine.model();
            (model.me(), domain::start_state(&statuses(&model, project)))
        };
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
            assignee: Some(me),
            sort_key,
        };
        if !self.mutate(made, cx) {
            return None;
        }
        if let Some(due) = due {
            let patch = IssuePatch {
                due: Some(Set::To(due)),
                ..IssuePatch::default()
            };
            self.mutate(Op::UpdateIssue { id, patch }, cx);
        }
        Some(title)
    }
}
